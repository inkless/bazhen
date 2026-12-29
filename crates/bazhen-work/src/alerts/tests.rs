use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bazhen_daemon::testing::{Daemon, try_runtime};
use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_store::{AppendError, Asked};
use tokio::sync::Semaphore;
use tokio_util::task::TaskTracker;

use super::*;
use crate::testing::{daemon, system};

fn request(event: u64) -> Unanswered {
    Unanswered {
        id: AttentionId::parse(&format!(
            "attn_0190000000007000{:016x}",
            (8_u64 << 60) + event
        ))
        .unwrap(),
        event,
        opened_ms: Some(0),
        kind: AttentionKind::Approval,
        project: Some("proj".to_owned()),
    }
}

/// What waits once `events` opened at `now` in a daemon past its start.
fn waiting(events: &[u64], now: Instant) -> Waiting {
    let mut waiting = Waiting::new(now.checked_sub(SETTLES).unwrap());
    waiting.look(Vec::new(), 0, 0, now);
    look(&mut waiting, events, now);
    waiting
}

/// A look at `now` that finds `events` open.
fn look(waiting: &mut Waiting, events: &[u64], now: Instant) {
    let latest = events.iter().copied().max().unwrap_or(0);
    let open = events.iter().map(|event| request(*event)).collect();
    waiting.look(open, latest, 0, now);
}

#[test]
fn a_page_in_sight_holds_a_request_back_for_five_minutes_and_no_longer() {
    let now = Instant::now() + SETTLES;
    let waiting = waiting(&[1], now);
    let just_before = now + Duration::from_mins(5) - Duration::from_millis(1);
    assert_eq!(
        [
            waiting.due(false, now),
            waiting.due(true, now),
            waiting.due(true, just_before),
            waiting.due(true, now + Duration::from_mins(5)),
        ],
        [vec![1], vec![], vec![], vec![1]]
    );
}

#[test]
fn a_daemon_that_starts_tells_of_what_opened_in_the_last_ten_minutes_once_pages_are_back() {
    let now = Instant::now();
    let mut waiting = Waiting::new(now);
    let opened = |event: u64, opened_ms: i64| Unanswered {
        opened_ms: Some(opened_ms),
        ..request(event)
    };
    let open = vec![opened(1, 999), opened(2, 1000)];
    waiting.look(open.clone(), 5, 1000, now);
    waiting.look(open, 5, 1000, now);
    let settled = now + Duration::from_secs(10);
    assert_eq!(
        [
            waiting.due(false, settled - Duration::from_millis(1)),
            waiting.due(false, settled),
        ],
        [vec![], vec![2]]
    );
}

#[test]
fn a_request_told_of_or_closed_waits_no_more_though_it_opens_again() {
    let now = Instant::now() + SETTLES;
    let mut waiting = waiting(&[1, 2, 3], now);
    waiting.told(&[1]);
    look(&mut waiting, &[1, 3], now);
    let left = waiting.due(false, now);
    look(&mut waiting, &[1, 2, 3], now);
    assert_eq!((left, waiting.due(false, now)), (vec![3], vec![3]));
}

#[test]
fn a_request_read_past_the_newest_event_is_taken_in_once() {
    let now = Instant::now() + SETTLES;
    let mut waiting = waiting(&[], now);
    waiting.look(vec![request(7)], 6, 0, now);
    waiting.told(&[7]);
    waiting.look(vec![request(7)], 7, 0, now);
    assert_eq!(waiting.due(false, now), Vec::<u64>::new());
}

#[test]
fn a_request_goes_with_three_failed_runs_and_is_then_given_up_on_alone() {
    let now = Instant::now() + SETTLES;
    let mut waiting = waiting(&[1], now);
    let mut gave_up = vec![waiting.failed(&[1])];
    look(&mut waiting, &[1, 2], now);
    for _ in 0..2 {
        let due = waiting.due(false, now);
        gave_up.push(waiting.failed(&due));
    }
    assert_eq!(
        (gave_up, waiting.due(false, now)),
        (vec![false, false, true], vec![2])
    );
}

#[test]
fn gives_the_script_the_project_and_the_kind_or_how_many_there_are_and_no_link() {
    let now = Instant::now() + SETTLES;
    let mut waiting = waiting(&[1, 2], now);
    let in_none = Unanswered {
        kind: AttentionKind::Question,
        project: None,
        ..request(3)
    };
    let odd = Unanswered {
        project: Some("pr\noj\u{202e}".to_owned()),
        ..request(4)
    };
    waiting.look(vec![request(1), request(2), in_none, odd], 4, 0, now);
    assert_eq!(
        [
            waiting.words(&[1]),
            waiting.words(&[1, 2]),
            waiting.words(&[3]),
            waiting.words(&[4]),
        ],
        [
            "proj\nA tool call needs your approval\n",
            "Bazhen\n2 requests need you\n",
            "Bazhen\nThe agent asks you a question\n",
            "proj\nA tool call needs your approval\n",
        ]
    );
}

/// What records what it is told and when, each time waiting for a permit when `held`, and ending
/// as `outcomes` says, then `Sent`.
#[derive(Default)]
struct Fake {
    told: Mutex<Vec<(Instant, String)>>,
    outcomes: Mutex<VecDeque<Ran>>,
    held: Option<Semaphore>,
    turn: Arc<tokio::sync::Mutex<()>>,
    /// Whether a page is in sight.
    seen: AtomicBool,
    /// The plugin that sends, whose turn is `plugins_turn`; none for the program.
    plugin: Mutex<Option<&'static str>>,
    plugins_turn: Arc<tokio::sync::Mutex<()>>,
    /// Whether who sends can't be said.
    unsaid: AtomicBool,
    /// Who told what `told` holds.
    by: Mutex<Vec<String>>,
}

impl Tell for Fake {
    fn seen(&self, _: Instant) -> bool {
        self.seen.load(Ordering::Relaxed)
    }

    fn who(&self) -> Answering<'_, Result<Sender, String>> {
        let plugin = self.plugin.lock().unwrap().map(str::to_owned);
        let who = plugin.map_or(Sender::Program, Sender::Plugin);
        let unsaid = self.unsaid.load(Ordering::Relaxed);
        Box::pin(std::future::ready(if unsaid {
            Err("the store is away".to_owned())
        } else {
            Ok(who)
        }))
    }

    fn turn<'a>(&'a self, who: &'a Sender) -> Answering<'a, Turn> {
        Box::pin(Arc::clone(self.turn_of(who)).lock_owned())
    }

    fn tell<'a>(&'a self, who: &'a Sender, words: &'a str, turn: Turn) -> Answering<'a, Ran> {
        Box::pin(async move {
            let own = Arc::ptr_eq(
                tokio::sync::OwnedMutexGuard::mutex(&turn),
                self.turn_of(who),
            );
            assert!(own, "{who} runs in a turn of its own");
            let _turn = turn;
            self.by.lock().unwrap().push(who.to_string());
            let what = words.lines().nth(1).unwrap_or_default().to_owned();
            self.told.lock().unwrap().push((Instant::now(), what));
            if let Some(held) = &self.held {
                held.acquire().await.unwrap().forget();
            }
            let next = self.outcomes.lock().unwrap().pop_front();
            next.unwrap_or(Ran::Sent)
        })
    }
}

impl Fake {
    fn ending(outcomes: impl IntoIterator<Item = Ran>) -> Self {
        Self {
            outcomes: Mutex::new(outcomes.into_iter().collect()),
            ..Self::default()
        }
    }

    fn turn_of(&self, who: &Sender) -> &Arc<tokio::sync::Mutex<()>> {
        match who {
            Sender::Plugin(_) => &self.plugins_turn,
            Sender::Program => &self.turn,
        }
    }

    /// Has the plugin `name` send from now on, or the program.
    fn sends(&self, name: Option<&'static str>) {
        *self.plugin.lock().unwrap() = name;
    }

    fn by(&self) -> Vec<String> {
        self.by.lock().unwrap().clone()
    }

    fn told(&self) -> Vec<String> {
        let told = self.told.lock().unwrap();
        told.iter().map(|(_, what)| what.clone()).collect()
    }

    /// The seconds from each run's start to the next's.
    fn apart(&self) -> Vec<u64> {
        let told = self.told.lock().unwrap();
        told.windows(2)
            .map(|pair| (pair[1].0 - pair[0].0).as_secs())
            .collect()
    }
}

/// The daemon with an agent, and the alert following it through `fake`, on a clock that moves as
/// timers come due.
struct Followed {
    name: &'static str,
    daemon: Daemon,
    stop: CancellationToken,
    tracker: TaskTracker,
}

impl Followed {
    fn new(name: &'static str, fake: &Arc<Fake>) -> Self {
        let followed = Self::unfollowed(name);
        followed.follow(fake);
        // Past the start, with nothing open.
        followed.pass(SETTLES);
        followed
    }

    fn unfollowed(name: &'static str) -> Self {
        Self {
            name,
            daemon: daemon(),
            stop: CancellationToken::new(),
            tracker: TaskTracker::new(),
        }
    }

    fn follow(&self, fake: &Arc<Fake>) {
        let tell = Arc::clone(fake) as Arc<dyn Tell>;
        self.tracker.spawn_on(
            follow(system(&self.daemon), tell, self.stop.clone()),
            self.daemon.runtime.handle(),
        );
    }

    /// Runs `write` in a write of its own, from outside the paused runtime.
    fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&bazhen_store::Writer<'_>) -> Result<T, AppendError> + Send + 'static,
    ) -> T {
        let store = self.daemon.store();
        let done = store.run(move |store| store.write(write));
        try_runtime().unwrap().block_on(done).unwrap().unwrap()
    }

    fn asks(&self, kind: AttentionKind) -> AttentionId {
        let agent = self.daemon.to.clone();
        self.write(move |w| {
            let asked = Asked {
                kind,
                summary: "rm -rf TOKEN",
                detail: None,
                asks: Vec::new(),
                tool_use_id: None,
                main_agent: true,
            };
            w.ask_attention(&agent, asked)
        })
        .unwrap()
    }

    fn answered(&self, id: AttentionId) {
        self.write(move |w| w.close_attention(&id, AttentionClosedReason::AnsweredInTui, "system"));
    }

    fn pass(&self, time: Duration) {
        self.daemon
            .runtime
            .block_on(async { tokio::time::sleep(time).await });
    }

    /// The notices open, each its kind and summary.
    fn notices(&self) -> Vec<String> {
        self.write(|w| {
            let mut read = w
                .connection()
                .prepare("SELECT kind || ': ' || summary FROM notices WHERE state = 'open'")?;
            let rows = read.query_map((), |row| row.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
    }

    fn end(self) {
        self.stop.cancel();
        self.tracker.close();
        let ended = self.daemon.runtime.block_on(async {
            tokio::time::timeout(Duration::from_mins(1), self.tracker.wait()).await
        });
        let name = self.name;
        assert!(ended.is_ok(), "{name}: a stop ends it, a run under way too");
    }
}

#[test]
fn tells_of_the_first_at_once_and_of_what_opens_in_the_next_minute_in_one_run_after_it() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-burst", &fake);
    followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_secs(1));
    let first = fake.told();
    for _ in 0..3 {
        followed.asks(AttentionKind::Approval);
    }
    let answered = followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(30));
    followed.answered(answered);
    let within = fake.told().len();
    followed.pass(Duration::from_mins(3));
    followed.end();
    assert_eq!(first, ["The agent asks you a question"]);
    assert_eq!(
        (within, fake.told()),
        (
            1,
            vec![
                "The agent asks you a question".to_owned(),
                "3 requests need you".to_owned()
            ]
        )
    );
    assert!((60..66).contains(&fake.apart()[0]), "{:?}", fake.apart());
}

#[test]
fn a_page_in_sight_holds_the_run_back_until_it_goes_and_an_answer_before_that_ends_it() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-seen", &fake);
    let see = |visible: bool| fake.seen.store(visible, Ordering::Relaxed);
    see(true);
    let answered = followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_secs(20));
    followed.answered(answered);
    followed.asks(AttentionKind::Approval);
    see(true);
    followed.pass(Duration::from_secs(20));
    let seen = fake.told();
    see(false);
    followed.pass(Duration::from_secs(6));
    let gone = fake.told();
    followed.end();
    assert_eq!(
        (seen, gone),
        (vec![], vec!["A tool call needs your approval".to_owned()])
    );
}

#[test]
fn a_run_that_fails_is_made_up_for_a_minute_later_and_after_three_a_notice_says_how() {
    let failed = |code: u8| Ran::Failed(format!("it exited with {code}"));
    let fake = Arc::new(Fake::ending([
        failed(1),
        Ran::Sent,
        failed(2),
        failed(3),
        failed(4),
    ]));
    let followed = Followed::new("alert-fails", &fake);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_mins(4));
    let after_one = (fake.told().len(), followed.notices());
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(100));
    let after_two_more = (fake.told().len(), followed.notices());
    followed.pass(Duration::from_mins(5));
    let given_up = (fake.told().len(), followed.notices());
    followed.end();
    assert_eq!(after_one, (2, vec![]));
    assert_eq!(after_two_more, (4, vec![]));
    assert_eq!(
        given_up,
        (
            5,
            vec!["program_failed: The program notify fails: it exited with 4".to_owned()]
        )
    );
}

#[test]
fn a_run_under_way_is_never_joined_by_another_and_what_waited_for_it_goes_next() {
    let fake = Arc::new(Fake {
        held: Some(Semaphore::new(0)),
        ..Fake::default()
    });
    let followed = Followed::new("alert-hangs", &fake);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(1));
    followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_mins(2));
    let hanging = fake.told().len();
    fake.held.as_ref().unwrap().add_permits(2);
    followed.pass(Duration::from_secs(1));
    followed.end();
    assert_eq!(
        (hanging, fake.told()),
        (
            1,
            vec![
                "A tool call needs your approval".to_owned(),
                "The agent asks you a question".to_owned()
            ]
        )
    );
}

#[test]
fn a_stop_ends_a_run_under_way() {
    let fake = Arc::new(Fake {
        held: Some(Semaphore::new(0)),
        ..Fake::default()
    });
    let followed = Followed::new("alert-stops", &fake);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(1));
    assert_eq!(fake.told().len(), 1);
    followed.end();
}

#[test]
fn what_is_answered_while_a_try_of_the_program_runs_is_not_told() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-try", &fake);
    let trying = Arc::clone(&fake.turn).try_lock_owned().unwrap();
    let answered = followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_secs(20));
    followed.answered(answered);
    followed.asks(AttentionKind::Approval);
    drop(trying);
    followed.pass(Duration::from_secs(1));
    followed.end();
    assert_eq!(fake.told(), ["A tool call needs your approval"]);
}

#[test]
fn the_turn_got_for_what_was_answered_meanwhile_is_given_back() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-given-back", &fake);
    let trying = Arc::clone(&fake.turn).try_lock_owned().unwrap();
    let answered = followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_secs(20));
    followed.answered(answered);
    drop(trying);
    followed.pass(Duration::from_secs(1));
    let is_free = fake.turn.try_lock().is_ok();
    followed.end();
    assert_eq!((is_free, fake.told()), (true, Vec::new()));
}

#[test]
fn a_request_that_could_not_be_read_is_told_once_it_can_be_though_nothing_else_happens() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::unfollowed("alert-unread");
    followed.asks(AttentionKind::Approval);
    let path = followed.daemon.config().with_file_name("bazhen.db");
    let away = path.with_file_name("away.db");
    std::fs::rename(&path, &away).unwrap();
    followed.follow(&fake);
    followed.pass(Duration::from_secs(20));
    let unread = fake.told().len();
    std::fs::rename(&away, &path).unwrap();
    followed.pass(Duration::from_secs(6));
    let read = fake.told().len();
    followed.end();
    assert_eq!((unread, read), (0, 1));
}

#[test]
fn with_no_program_confirmed_a_request_is_let_go_with_no_notice() {
    let fake = Arc::new(Fake::ending([Ran::Off]));
    let followed = Followed::new("alert-off", &fake);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_mins(3));
    let off = (fake.told().len(), followed.notices());
    followed.asks(AttentionKind::Question);
    followed.pass(Duration::from_secs(1));
    let on = fake.told().len();
    followed.end();
    assert_eq!((off, on), ((1, vec![]), 2));
}

const NOTIFY: &str = "the program notify";
const PHONE: &str = "the plugin phone";

fn exits(code: u8) -> Ran {
    Ran::Failed(format!("it exited with {code}"))
}

#[test]
fn the_first_by_name_of_the_plugins_with_alerts_sends_and_the_program_where_there_is_none() {
    let part = |plugin: &str| ConfirmedPart {
        plugin: plugin.to_owned(),
        fingerprint: String::new(),
        table: toml::Table::new(),
    };
    assert_eq!(
        [
            Sender::of(vec![part("pager"), part("phone")]).to_string(),
            Sender::of(Vec::new()).to_string(),
        ],
        ["the plugin pager", NOTIFY]
    );
}

#[test]
fn a_plugin_confirmed_between_two_alerts_sends_the_next_and_once_stopped_notify_does() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-plugin", &fake);
    for sends in [None, Some("phone"), None] {
        fake.sends(sends);
        followed.asks(AttentionKind::Approval);
        followed.pass(Duration::from_mins(2));
    }
    followed.end();
    assert_eq!(fake.by(), [NOTIFY, PHONE, NOTIFY]);
}

#[test]
fn what_a_plugin_failed_to_send_goes_with_notify_once_it_is_stopped_and_both_count_its_three_runs()
{
    let fake = Arc::new(Fake::ending([exits(1), exits(2), exits(3)]));
    let followed = Followed::new("alert-handed-over", &fake);
    fake.sends(Some("phone"));
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(1));
    fake.sends(None);
    followed.pass(Duration::from_mins(5));
    let notices = followed.notices();
    followed.end();
    assert_eq!(fake.by(), [PHONE, NOTIFY, NOTIFY]);
    assert_eq!(fake.told(), ["A tool call needs your approval"; 3]);
    assert_eq!(
        notices,
        ["program_failed: The program notify fails: it exited with 3"]
    );
}

/// Who sends once `first` had to wait for its turn and `then` was to send meanwhile, and whether
/// both turns are free after it.
fn changed_while_it_waits(
    name: &'static str,
    first: Option<&'static str>,
    then: Option<&'static str>,
) -> (Vec<String>, bool) {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new(name, &fake);
    let waits_for = first.map_or(&fake.turn, |_| &fake.plugins_turn);
    let runs = Arc::clone(waits_for).try_lock_owned().unwrap();
    fake.sends(first);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(20));
    fake.sends(then);
    drop(runs);
    followed.pass(Duration::from_secs(1));
    let free = [&fake.turn, &fake.plugins_turn].map(|turn| turn.try_lock().is_ok());
    followed.end();
    (fake.by(), free == [true, true])
}

#[test]
fn one_confirmed_while_the_loop_waits_for_notifys_turn_sends_and_the_turn_is_given_back() {
    let ended = changed_while_it_waits("alert-confirmed-meanwhile", None, Some("phone"));
    assert_eq!(ended, (vec![PHONE.to_owned()], true));
}

#[test]
fn notify_sends_for_one_stopped_while_the_loop_waits_for_its_turn_which_is_given_back() {
    let ended = changed_while_it_waits("alert-stopped-meanwhile", Some("phone"), None);
    assert_eq!(ended, (vec![NOTIFY.to_owned()], true));
}

#[test]
fn one_stopped_just_before_its_run_costs_no_run_and_no_minute() {
    let fake = Arc::new(Fake::ending([Ran::Gone, exits(1), exits(2)]));
    let followed = Followed::new("alert-gone", &fake);
    fake.sends(Some("phone"));
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(1));
    fake.sends(None);
    followed.pass(Duration::from_mins(4));
    let notices = followed.notices();
    followed.end();
    assert_eq!(fake.by(), [PHONE, NOTIFY, NOTIFY, NOTIFY]);
    assert_eq!(
        notices,
        Vec::<String>::new(),
        "two failed runs, then a good one"
    );
    assert!(fake.apart()[0] < 10, "{:?}", fake.apart());
}

#[test]
fn a_sender_that_is_always_gone_is_tried_at_most_a_dozen_times_a_minute() {
    let fake = Arc::new(Fake::ending(vec![Ran::Gone; 1000]));
    let followed = Followed::new("alert-always-gone", &fake);
    fake.sends(Some("phone"));
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_mins(1));
    let tried = fake.told().len();
    let notices = followed.notices();
    followed.end();
    assert!((2..=12).contains(&tried), "{tried} times");
    assert_eq!(notices, Vec::<String>::new());
}

#[test]
fn after_three_failed_runs_of_a_plugin_the_notice_names_it() {
    let fake = Arc::new(Fake::ending([exits(1), exits(2), exits(3)]));
    let followed = Followed::new("alert-plugin-fails", &fake);
    fake.sends(Some("phone"));
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_mins(5));
    let notices = followed.notices();
    followed.end();
    assert_eq!(fake.by(), [PHONE; 3]);
    assert_eq!(
        notices,
        ["plugin_failed: The plugin phone fails: it exited with 3"]
    );
}

#[test]
fn who_sends_is_asked_again_when_the_store_did_not_say() {
    let fake = Arc::new(Fake::default());
    let followed = Followed::new("alert-unsaid", &fake);
    fake.unsaid.store(true, Ordering::Relaxed);
    followed.asks(AttentionKind::Approval);
    followed.pass(Duration::from_secs(20));
    let unsaid = fake.told().len();
    fake.unsaid.store(false, Ordering::Relaxed);
    followed.pass(Duration::from_secs(6));
    followed.end();
    assert_eq!((unsaid, fake.by()), (0, vec![NOTIFY.to_owned()]));
}
