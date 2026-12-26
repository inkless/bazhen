use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use bazhen_protocol::mail_events::ApprovalDecision;
use bazhen_store::AppendError;
use serde_json::json;
use tokio::sync::Semaphore;

use super::*;
use crate::in_force::InForce;
use crate::shells::tests::Said;
use crate::testing::{TempDir, runtime};

/// How long a test waits for what it waits on before it fails: well inside the time a test is
/// given, so a notification never shown fails the test here, with what was shown.
const DEADLINE: Duration = Duration::from_secs(2);

/// A desktop that records what it is shown, each show waiting for a permit when `held`, and ending
/// as `outcomes` says, then `Ok`.
#[derive(Default)]
struct Fake {
    shown: Mutex<Vec<(String, String)>>,
    outcomes: Mutex<VecDeque<Shown>>,
    held: Option<Semaphore>,
}

impl Show for Fake {
    fn show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Shown> + Send + 'a>> {
        Box::pin(async move {
            self.shown
                .lock()
                .unwrap()
                .push((title.to_owned(), body.to_owned()));
            if let Some(held) = &self.held {
                held.acquire().await.unwrap().forget();
            }
            self.outcomes
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Shown::Ok)
        })
    }
}

impl Fake {
    fn shown(&self) -> Vec<(String, String)> {
        self.shown.lock().unwrap().clone()
    }

    /// Waits until `count` notifications have been shown, or have started to be.
    async fn showing(&self, count: usize) {
        tokio::time::timeout(DEADLINE, async {
            while self.shown.lock().unwrap().len() < count {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{:?} shown, not {count}", self.shown()));
    }
}

fn said(title: &str, body: &str) -> (String, String) {
    (title.to_owned(), body.to_owned())
}

fn tell(desktop: &Desktop, title: &str, body: &str) {
    desktop.notify(title.to_owned(), body.to_owned());
}

/// Lets what is under way run on.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

#[test]
fn gathers_what_arrives_while_one_shows_into_one_line_saying_how_many() {
    let fake = Arc::new(Fake {
        held: Some(Semaphore::new(0)),
        ..Fake::default()
    });
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    runtime().block_on(async {
        let desktop = Desktop::start(Arc::clone(&fake) as Arc<dyn Show>, &tracker, stop.clone());
        let release = || fake.held.as_ref().unwrap().add_permits(1);
        tell(&desktop, "p", "first");
        fake.showing(1).await;
        for body in ["b", "c", "d"] {
            tell(&desktop, "p", body);
        }
        release();
        fake.showing(2).await;
        release();
        settle().await;
        tell(&desktop, "p", "alone");
        fake.showing(3).await;
        tell(&desktop, "p", "while it shows");
        release();
        fake.showing(4).await;
        release();
        settle().await;
        stop.cancel();
    });
    assert_eq!(
        fake.shown(),
        [
            said("p", "first"),
            said("Bazhen", "3 items need you"),
            said("p", "alone"),
            said("Bazhen", "1 item needs you"),
        ]
    );
}

#[test]
fn shows_nothing_more_once_the_notifier_is_missing_and_says_so_once() {
    let fake = Arc::new(Fake::default());
    fake.outcomes.lock().unwrap().push_back(Shown::Missing);
    let said_log = Said::default();
    let _logging = said_log.logging_everything();
    let tracker = TaskTracker::new();
    runtime().block_on(async {
        let desktop = Desktop::start(
            Arc::clone(&fake) as Arc<dyn Show>,
            &tracker,
            CancellationToken::new(),
        );
        tell(&desktop, "p", "first");
        fake.showing(1).await;
        settle().await;
        tell(&desktop, "p", "after");
        tell(&desktop, "p", "and after");
        settle().await;
    });
    assert_eq!(
        (
            fake.shown(),
            said_log.times("desktop notifications are off")
        ),
        (vec![said("p", "first")], 1)
    );
}

#[test]
fn shows_on_after_one_fails_saying_so_once() {
    let fake = Arc::new(Fake::default());
    fake.outcomes.lock().unwrap().extend([
        Shown::Failed("it exited 1".to_owned()),
        Shown::Failed("it exited 2".to_owned()),
    ]);
    let said_log = Said::default();
    let _logging = said_log.logging_everything();
    let tracker = TaskTracker::new();
    runtime().block_on(async {
        let desktop = Desktop::start(
            Arc::clone(&fake) as Arc<dyn Show>,
            &tracker,
            CancellationToken::new(),
        );
        for (n, body) in ["one", "two", "three"].into_iter().enumerate() {
            tell(&desktop, "p", body);
            fake.showing(n + 1).await;
            settle().await;
        }
    });
    assert_eq!(
        (
            fake.shown().len(),
            said_log.times("desktop notifications failed")
        ),
        (3, 1)
    );
}

const AGENT: &str = "agent_01900000000070008000000000000001";
const NULLED: &str = "agent_01900000000070008000000000000002";
const IN_NONE: &str = "agent_01900000000070008000000000000004";

/// A store with an agent in project `proj`, one whose project holds a NUL, and one in none.
fn store(dir: &TempDir) -> (Writer, crate::writer::Thread) {
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    commit(&store, move |w| {
        w.connection().execute_batch(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
             INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);",
        )?;
        for (id, project) in [(AGENT, "proj"), (NULLED, "pr\0oj"), (IN_NONE, "")] {
            w.connection().execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   created_event_id, updated_event_id)
                 VALUES (?1, 'env_local', 'claude-code', ?2, '/', 'running', 1, 1)",
                (id, project),
            )?;
        }
        Ok(())
    });
    (store, thread)
}

/// Runs `write` in a write of its own on `store`, from outside any runtime.
fn commit(
    store: &Writer,
    write: impl FnOnce(&bazhen_store::Writer<'_>) -> Result<(), AppendError> + Send + 'static,
) {
    let store = store.clone();
    std::thread::spawn(move || {
        runtime()
            .block_on(store.run(move |store| store.write(write)))
            .unwrap()
            .unwrap();
    })
    .join()
    .unwrap();
}

/// Records an event of `kind` with `payload` as its text.
fn opens(store: &Writer, kind: &'static str, payload: String) {
    commit(store, move |w| {
        w.connection().execute(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-11-20T00:00:00.000Z', ?1, 'x', 'x', 'system', ?2 FROM host",
            (kind, payload),
        )?;
        Ok(())
    });
}

fn item(agent: &str, kind: &str, summary: &str) -> String {
    json!({
        "agentId": agent, "summary": summary, "kind": kind, "toolUseId": null, "mainAgent": true,
    })
    .to_string()
}

fn notice(summary: &str) -> String {
    json!({ "kind": "update", "summary": summary, "device": null }).to_string()
}

#[test]
fn tells_the_desktop_what_opens_after_it_starts_never_an_items_own_words_and_none_while_a_page_shows_it()
 {
    let dir = TempDir::new("notify-watch");
    let (store, thread) = store(&dir);
    // Before the watch starts: not news.
    opens(
        &store,
        "attention.opened",
        item(AGENT, "approval", "before"),
    );
    let cursor = store.reader().unwrap().reads().latest_event_id().unwrap();
    let fake = Arc::new(Fake::default());
    let presence = Arc::new(Presence::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let rt = runtime();
    let view = presence.view();
    rt.block_on(async {
        let desktop = Desktop::start(Arc::clone(&fake) as Arc<dyn Show>, &tracker, stop.clone());
        let mut committed = store.committed();
        committed.mark_unchanged();
        tracker.spawn(watch(
            store.clone(),
            committed,
            cursor,
            (Arc::clone(&presence), notifying(true)),
            desktop,
            stop.clone(),
        ));
        settle().await;
    });
    let secret = "rm -rf ~ TOKEN-1";
    // One at a time, each shown before the next opens: what opens while one shows is gathered.
    opens(&store, "attention.opened", item(AGENT, "approval", secret));
    rt.block_on(fake.showing(1));
    opens(
        &store,
        "attention.opened",
        item(AGENT, "a-kind-TOKEN-2", secret),
    );
    rt.block_on(fake.showing(2));
    opens(&store, "attention.opened", "{ not an item".to_owned());
    opens(&store, "attention.opened", item(NULLED, "question", secret));
    rt.block_on(fake.showing(3));
    opens(&store, "attention.opened", item(NULLED, "failed", secret));
    rt.block_on(fake.showing(4));
    // A page in sight shows the item; a device paired and a notice still show, and no device's own
    // words with them.
    view.report(true, Instant::now());
    opens(
        &store,
        "attention.opened",
        item(AGENT, "escalation", secret),
    );
    opens(
        &store,
        "device.paired",
        json!({ "name": "secret-device" }).to_string(),
    );
    rt.block_on(fake.showing(5));
    opens(
        &store,
        "notice.opened",
        json!({
            "kind": "program_confirmed",
            "summary": "The program notify was confirmed on secret-device",
            "device": null,
        })
        .to_string(),
    );
    rt.block_on(async {
        fake.showing(6).await;
        settle().await;
        stop.cancel();
    });
    thread.finish();
    let shown = fake.shown();
    assert_eq!(
        shown,
        [
            said("proj", "A tool call needs your approval"),
            said("proj", "Something needs you"),
            said("pr\0oj", "The agent asks you a question"),
            said("pr\0oj", "A turn failed"),
            said("Bazhen", "A new device paired"),
            said("Bazhen", "A paired device confirmed a program"),
        ]
    );
    let all = shown
        .iter()
        .map(|(title, body)| format!("{title} {body}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        !all.contains("TOKEN") && !all.contains("secret") && !all.contains("before"),
        "{all}"
    );
}

#[test]
fn opens_an_item_of_an_agent_in_no_project_with_none_to_title_it() {
    let dir = TempDir::new("notify-in-none");
    let (store, thread) = store(&dir);
    for agent in [AGENT, IN_NONE] {
        opens(&store, "attention.opened", item(agent, "approval", "x"));
    }
    let (_, read) = runtime()
        .block_on(page(store.reader().unwrap(), 1))
        .unwrap();
    thread.finish();
    let titles: Vec<_> = read
        .unwrap()
        .into_iter()
        .map(|(_, opened)| match opened {
            Some(Opened::Item { project, .. }) => project,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(titles, [Some("proj".to_owned()), None]);
}

#[test]
fn keeps_one_next_and_a_count_however_many_arrive_while_one_shows() {
    let fake = Arc::new(Fake {
        held: Some(Semaphore::new(0)),
        ..Fake::default()
    });
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let kept = runtime().block_on(async {
        let desktop = Desktop::start(Arc::clone(&fake) as Arc<dyn Show>, &tracker, stop.clone());
        tell(&desktop, "p", "first");
        fake.showing(1).await;
        for n in 0..1000 {
            desktop.notify("p".to_owned(), format!("burst {n}"));
        }
        let kept = {
            let queue = desktop.0.lock();
            (queue.next.clone(), queue.waiting)
        };
        fake.held.as_ref().unwrap().add_permits(2);
        fake.showing(2).await;
        settle().await;
        stop.cancel();
        kept
    });
    assert_eq!(
        (kept, fake.shown()),
        (
            (None, 1000),
            vec![said("p", "first"), said("Bazhen", "1000 items need you")]
        )
    );
}

/// A connection of the test's own on `dir`'s store, beside the daemon's.
fn beside(dir: &TempDir) -> rusqlite::Connection {
    let connection = rusqlite::Connection::open(dir.path().join("bazhen.db")).unwrap();
    connection.busy_timeout(DEADLINE).unwrap();
    connection
}

/// Moves the log out of reads' way, so each read of it fails, or back.
fn hide_log(dir: &TempDir, hidden: bool) {
    let (from, to) = if hidden {
        ("events", "events_hidden")
    } else {
        ("events_hidden", "events")
    };
    beside(dir)
        .execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
        .unwrap();
}

#[test]
fn tells_the_desktop_from_its_start_on_through_what_shows_it() {
    let dir = TempDir::new("notify-start");
    let (store, thread) = store(&dir);
    opens(&store, "notice.opened", notice("before"));
    let fake = Arc::new(Fake::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let rt = runtime();
    let on = rt.block_on(start(
        Arc::clone(&fake) as Arc<dyn Show>,
        &store,
        Arc::new(Presence::default()),
        notifying(true),
        &tracker,
        stop.clone(),
    ));
    opens(&store, "notice.opened", notice("after"));
    rt.block_on(async {
        fake.showing(1).await;
        settle().await;
        stop.cancel();
    });
    thread.finish();
    assert_eq!((on, fake.shown()), (true, vec![said("Bazhen", "after")]));
}

#[test]
fn tells_the_desktop_only_of_what_opens_while_notifications_are_on() {
    let dir = TempDir::new("notify-off");
    let (store, thread) = store(&dir);
    let fake = Arc::new(Fake::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let live = notifying(false);
    let rt = runtime();
    rt.block_on(start(
        Arc::clone(&fake) as Arc<dyn Show>,
        &store,
        Arc::new(Presence::default()),
        live.clone(),
        &tracker,
        stop.clone(),
    ));
    let turn = |on| live.replace(notified(on));
    turn(true);
    opens(&store, "notice.opened", notice("while on"));
    rt.block_on(fake.showing(1));
    turn(false);
    opens(&store, "notice.opened", notice("while off"));
    rt.block_on(settle());
    stop.cancel();
    thread.finish();
    assert_eq!(fake.shown(), vec![said("Bazhen", "while on")]);
}

#[test]
fn tells_the_desktop_once_of_a_device_as_it_pairs() {
    let dir = TempDir::new("notify-paired");
    let (store, thread) = store(&dir);
    let fake = Arc::new(Fake::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let rt = runtime();
    rt.block_on(async {
        let live = notifying(true);
        let show = Arc::clone(&fake) as Arc<dyn Show>;
        let presence = Arc::new(Presence::default());
        start(show, &store, presence, live, &tracker, stop.clone()).await;
        let device = bazhen_store::NewDevice {
            name: "secret-device".to_owned(),
            token_hash: "a".repeat(64),
            secure: true,
            origin: "https://x".to_owned(),
            forwarded: false,
        };
        let paired = store.run(move |store| store.pair_device(&device)).await;
        paired.unwrap().unwrap();
        fake.showing(1).await;
        settle().await;
        stop.cancel();
    });
    thread.finish();
    assert_eq!(fake.shown(), [said("Bazhen", "A new device paired")]);
}

/// The desktop app pairs by itself, so its person has nothing to look into.
#[test]
fn tells_the_desktop_nothing_of_the_desktop_app_as_it_pairs() {
    let dir = TempDir::new("notify-desktop-app");
    let (store, thread) = store(&dir);
    let fake = Arc::new(Fake::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    runtime().block_on(async {
        let live = notifying(true);
        let show = Arc::clone(&fake) as Arc<dyn Show>;
        let presence = Arc::new(Presence::default());
        start(show, &store, presence, live, &tracker, stop.clone()).await;
        let paired = store.run(|store| store.pair_desktop(&"a".repeat(64))).await;
        paired.unwrap().unwrap();
        // What comes after it is shown, so its own event was read by then.
        opens(
            &store,
            "attention.opened",
            item(NULLED, "question", "secret"),
        );
        fake.showing(1).await;
        settle().await;
        stop.cancel();
    });
    thread.finish();
    let bodies: Vec<_> = fake.shown().into_iter().map(|(_, body)| body).collect();
    assert_eq!(bodies, ["The agent asks you a question"]);
}

/// The settings in force with desktop notifications `on`.
fn notified(on: bool) -> InForce {
    InForce {
        desktop_notifications: on,
        ..InForce::default()
    }
}

fn notifying(on: bool) -> Live {
    Live::new(notified(on))
}

#[test]
fn tells_the_desktop_nothing_and_says_so_where_the_log_cant_be_read_at_start() {
    let dir = TempDir::new("notify-start-unread");
    let (store, thread) = store(&dir);
    hide_log(&dir, true);
    let said_log = Said::default();
    let _logging = said_log.logging_everything();
    let on = runtime().block_on(start(
        Arc::new(Fake::default()) as Arc<dyn Show>,
        &store,
        Arc::new(Presence::default()),
        notifying(true),
        &TaskTracker::new(),
        CancellationToken::new(),
    ));
    hide_log(&dir, false);
    thread.finish();
    assert_eq!(
        (on, said_log.times("desktop notifications are off")),
        (false, 1)
    );
}

/// The watch from `cursor`, woken as the test says rather than by the store's commits.
fn watching(
    store: &Writer,
    cursor: u64,
    fake: &Arc<Fake>,
    tracker: &TaskTracker,
    stop: &CancellationToken,
) -> watch::Sender<u64> {
    let (commit, committed) = watch::channel(0);
    let desktop = Desktop::start(Arc::clone(fake) as Arc<dyn Show>, tracker, stop.clone());
    tracker.spawn(watch(
        store.clone(),
        committed,
        cursor,
        (Arc::new(Presence::default()), notifying(true)),
        desktop,
        stop.clone(),
    ));
    commit
}

/// Waits until `said` logged `text` `count` times.
async fn saying(said: &Said, text: &str, count: usize) {
    tokio::time::timeout(DEADLINE, async {
        while said.times(text) < count {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{text:?} not said {count} times in: {}", said.text()));
}

#[test]
fn reads_again_from_where_it_was_on_the_next_commit_after_a_read_fails() {
    let dir = TempDir::new("notify-unread");
    let (store, thread) = store(&dir);
    let cursor = store.reader().unwrap().reads().latest_event_id().unwrap();
    opens(&store, "notice.opened", notice("kept"));
    hide_log(&dir, true);
    let fake = Arc::new(Fake::default());
    let said_log = Said::default();
    let _logging = said_log.logging_everything();
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let rt = runtime();
    let warning = "what opened can't be read to notify of";
    let commit = rt.block_on(async {
        let commit = watching(&store, cursor, &fake, &tracker, &stop);
        saying(&said_log, warning, 1).await;
        commit.send_replace(1);
        saying(&said_log, "a read failed again", 1).await;
        commit
    });
    let while_hidden = fake.shown();
    hide_log(&dir, false);
    rt.block_on(async {
        commit.send_replace(2);
        fake.showing(1).await;
        settle().await;
        stop.cancel();
    });
    thread.finish();
    assert_eq!(
        (while_hidden, fake.shown(), said_log.times(warning)),
        (vec![], vec![said("Bazhen", "kept")], 1)
    );
}

/// How many arrivals what was shown stands for: one each, but a gathered line its count.
fn stands_for(shown: &[(String, String)]) -> usize {
    shown
        .iter()
        .map(|(title, body)| {
            body.split_once(" item")
                .filter(|_| title == "Bazhen")
                .and_then(|(count, _)| count.parse().ok())
                .unwrap_or(1)
        })
        .sum()
}

#[test]
fn tells_the_desktop_of_each_of_more_than_a_page_opened_in_one_commit() {
    let dir = TempDir::new("notify-pages");
    let (store, thread) = store(&dir);
    let cursor = store.reader().unwrap().reads().latest_event_id().unwrap();
    let fake = Arc::new(Fake::default());
    let tracker = TaskTracker::new();
    let stop = CancellationToken::new();
    let rt = runtime();
    let commit = rt.block_on(async {
        let commit = watching(&store, cursor, &fake, &tracker, &stop);
        settle().await;
        commit
    });
    let opened = usize::try_from(PAGE).unwrap() + 2;
    let notices = (0..opened)
        .map(|n| notice(&format!("notice {n}")))
        .collect::<Vec<_>>();
    commit_all(&store, notices);
    let told = rt.block_on(async {
        commit.send_replace(1);
        let told = tokio::time::timeout(DEADLINE, async {
            while stands_for(&fake.shown()) < opened {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
        settle().await;
        stop.cancel();
        told
    });
    thread.finish();
    assert!(
        told.is_ok() && stands_for(&fake.shown()) == opened,
        "{opened} opened, {} told: {:?}",
        stands_for(&fake.shown()),
        fake.shown()
    );
}

/// Records each notice in `payloads`, all in one commit.
fn commit_all(store: &Writer, payloads: Vec<String>) {
    commit(store, move |w| {
        for payload in &payloads {
            w.connection().execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'notice.opened', 'x', 'x', 'system', ?1
                   FROM host",
                [payload],
            )?;
        }
        Ok(())
    });
}

#[test]
fn opens_nothing_for_an_item_the_approver_answered_as_it_opened() {
    let dir = TempDir::new("notify-answered");
    let (store, thread) = store(&dir);
    commit(&store, |w| {
        let agent = bazhen_protocol::ids::AgentId::parse(AGENT).unwrap();
        for answered in [true, true, false] {
            let id = bazhen_store::mint_attention()?;
            let asked = bazhen_store::Asked {
                kind: bazhen_protocol::mail::AttentionKind::Approval,
                summary: "x",
                detail: None,
                tool_use_id: None,
                main_agent: true,
            };
            assert!(w.ask_attention_as(&id, &agent, asked)?);
            if answered {
                w.answer_attention(
                    &id,
                    ApprovalDecision::Allow,
                    None,
                    "approver",
                    Some(&bazhen_store::Because {
                        words: "it reads".to_owned(),
                        rules: "bazhen".to_owned(),
                    }),
                )?;
            }
        }
        Ok(())
    });
    let (_, read) = runtime()
        .block_on(page(store.reader().unwrap(), 0))
        .unwrap();
    thread.finish();
    let told: Vec<_> = read
        .unwrap()
        .into_iter()
        .filter_map(|(_, opened)| opened)
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
}
