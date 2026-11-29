use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use bazhen_store::AppendError;
use serde_json::json;
use tokio::sync::Semaphore;

use super::*;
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

/// A store with an agent in project `proj`, and one whose project holds a NUL.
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
        for (id, project) in [(AGENT, "proj"), (NULLED, "pr\0oj")] {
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

fn notice(summary: &str, device_name: &str) -> String {
    json!({
        "kind": "device_paired",
        "summary": summary,
        "device": {
            "id": "dev_01900000000070008000000000000003",
            "name": device_name,
            "origin": "https://x",
            "address": "10.0.0.2",
        },
    })
    .to_string()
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
            Arc::clone(&presence),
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
    // A page in sight shows the item; a notice still shows, and no device's own words with it.
    view.report(true, Instant::now());
    opens(
        &store,
        "attention.opened",
        item(AGENT, "escalation", secret),
    );
    opens(
        &store,
        "notice.opened",
        notice("A new device paired", "secret-device"),
    );
    rt.block_on(async {
        fake.showing(5).await;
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
