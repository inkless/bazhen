use std::collections::VecDeque;
use std::sync::Mutex;

use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_store::{AppendError, Asked};
use tokio::sync::Semaphore;
use tokio_util::task::TaskTracker;

use super::*;
use crate::testing::{TempDir, paused, runtime};

const AGENT: &str = "agent_01900000000070008000000000000001";
const ORIGIN: &str = "https://bazhen.example.com";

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
fn gives_the_script_the_project_the_kind_and_a_link_to_the_card_or_to_the_list_for_several() {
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
    let id = |event: u64| request(event).id.as_str().to_owned();
    assert_eq!(
        [
            waiting.words(&[1], Some(ORIGIN)),
            waiting.words(&[1, 2], Some(ORIGIN)),
            waiting.words(&[3], None),
            waiting.words(&[4], Some(ORIGIN)),
        ],
        [
            format!(
                "proj\nA tool call needs your approval\n{ORIGIN}/needs-you#{}\n",
                id(1)
            ),
            format!("Bazhen\n2 requests need you\n{ORIGIN}/needs-you\n"),
            "Bazhen\nThe agent asks you a question\n\n".to_owned(),
            format!(
                "proj\nA tool call needs your approval\n{ORIGIN}/needs-you#{}\n",
                id(4)
            ),
        ]
    );
}

#[test]
fn a_try_gives_the_approver_a_request_that_changes_nothing() {
    let given: serde_json::Value = serde_json::from_str(&sample("approver", None)).unwrap();
    assert_eq!(
        given,
        serde_json::json!({
            "project": null, "lastNote": null, "tool": "Bash", "command": "ls",
            "path": null, "cwd": "/tmp", "files": null, "input": null, "cut": [],
        })
    );
}

#[test]
fn the_sample_alert_says_it_is_a_test_and_no_other_program_is_given_one() {
    assert_eq!(
        [
            sample("notify", Some(ORIGIN)),
            sample("notify", None),
            sample("backup", Some(ORIGIN)),
        ],
        [
            format!("Bazhen\nThis is a test alert\n{ORIGIN}/needs-you\n"),
            "Bazhen\nThis is a test alert\n\n".to_owned(),
            String::new(),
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
}

impl Tell for Fake {
    fn turn(&self) -> Answering<'_, Turn> {
        Box::pin(Arc::clone(&self.turn).lock_owned())
    }

    fn tell<'a>(&'a self, words: &'a str, turn: Turn) -> Answering<'a, Ran> {
        Box::pin(async move {
            let _turn = turn;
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

/// A store with one agent, and the alert following it through `fake`, on a clock that moves as
/// timers come due.
struct Followed {
    store: Writer,
    thread: Option<crate::writer::Thread>,
    presence: Arc<Presence>,
    stop: CancellationToken,
    tracker: TaskTracker,
    rt: tokio::runtime::Runtime,
    dir: TempDir,
}

impl Followed {
    fn new(name: &str, fake: &Arc<Fake>) -> Self {
        let followed = Self::unfollowed(name);
        followed.follow(fake);
        // Past the start, with nothing open.
        followed.pass(SETTLES);
        followed
    }

    fn unfollowed(name: &str) -> Self {
        let dir = TempDir::new(name);
        let path = dir.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let followed = Self {
            store,
            thread: Some(thread),
            presence: Arc::new(Presence::default()),
            stop: CancellationToken::new(),
            tracker: TaskTracker::new(),
            rt: paused(),
            dir,
        };
        followed.write(|w| {
            w.connection().execute_batch(&format!(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id)
                   VALUES ('env_local', 'local', 1);
                 INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                 VALUES ('{AGENT}', 'env_local', 'claude-code', 'proj', '/', 'running', 1, 1)"
            ))?;
            Ok(())
        });
        followed
    }

    fn follow(&self, fake: &Arc<Fake>) {
        self.tracker.spawn_on(
            follow(
                self.store.clone(),
                Arc::clone(&self.presence),
                Arc::clone(fake) as Arc<dyn Tell>,
                Some(ORIGIN.to_owned()),
                self.stop.clone(),
            ),
            self.rt.handle(),
        );
    }

    /// Runs `write` in a write of its own, from outside the paused runtime.
    fn write<T: Send + 'static>(
        &self,
        write: impl FnOnce(&bazhen_store::Writer<'_>) -> Result<T, AppendError> + Send + 'static,
    ) -> T {
        runtime()
            .block_on(self.store.run(move |store| store.write(write)))
            .unwrap()
            .unwrap()
    }

    fn asks(&self, kind: AttentionKind) -> AttentionId {
        self.write(move |w| {
            let asked = Asked {
                kind,
                summary: "rm -rf TOKEN",
                detail: None,
                tool_use_id: None,
                main_agent: true,
            };
            w.ask_attention(&AgentId::parse(AGENT).unwrap(), asked)
        })
        .unwrap()
    }

    fn answered(&self, id: AttentionId) {
        self.write(move |w| w.close_attention(&id, AttentionClosedReason::AnsweredInTui, "system"));
    }

    fn pass(&self, time: Duration) {
        self.rt.block_on(async { tokio::time::sleep(time).await });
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

    fn end(mut self) {
        self.stop.cancel();
        self.tracker.close();
        let ended = self.rt.block_on(async {
            tokio::time::timeout(Duration::from_mins(1), self.tracker.wait()).await
        });
        assert!(ended.is_ok(), "a stop ends it, a run under way too");
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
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
    let view = followed.presence.view();
    let see = |visible: bool| {
        followed
            .rt
            .block_on(async { view.report(visible, Instant::now()) });
    };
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
    drop(view);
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
    let (path, away) = (
        followed.dir.path().join("bazhen.db"),
        followed.dir.path().join("away.db"),
    );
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
