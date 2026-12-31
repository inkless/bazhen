//! What the agents' own tests share, beyond what `agents_testing` gives every crate's, and those
//! under names that fail as a panic.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) use bazhen_channel::testing::Server;
use bazhen_channel::testing::{try_accepted, try_heard, try_say};
use serde_json::Value;
use tokio::net::UnixListener;

use super::{Store, TempDir, try_paused, try_runtime};
use crate::agents_shared::AgentsShared;
use crate::attention::Inbox;

/// Makes every later write to `store` that appends an event of `kind` fail at that append.
pub(crate) async fn failing_appends(store: &crate::writer::Writer, kind: &str) {
    Store::of(store.clone())
        .fail_appends_of(kind)
        .await
        .unwrap();
}

/// A public key of a device that never signs, another each time.
pub(crate) fn a_key() -> [u8; 65] {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let mut key = [0; 65];
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    key[..8].copy_from_slice(&made.to_be_bytes());
    key
}

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        Self::try_new(name).unwrap()
    }

    pub(crate) fn short(name: &str) -> Self {
        Self::try_short(name).unwrap()
    }
}

pub(crate) fn runtime() -> super::Runtime {
    try_runtime().unwrap()
}

pub(crate) fn paused() -> super::Runtime {
    try_paused().unwrap()
}

/// `test` within `limit`, so a test that would wait forever on a reply fails instead.
pub(crate) async fn within<T>(limit: Duration, test: impl Future<Output = T>) -> T {
    tokio::time::timeout(limit, test)
        .await
        .unwrap_or_else(|_| panic!("the test still waits after {limit:?}"))
}

pub(crate) async fn bounded<T>(test: impl Future<Output = T>) -> T {
    within(Duration::from_secs(5), test).await
}

pub(crate) async fn accepted(listener: &UnixListener) -> Server {
    try_accepted(listener).await.unwrap()
}

/// The next message the client sent, once any ask before it for what a thread runs in the
/// background is answered with nothing: one follows every pickup of a thread.
pub(crate) async fn heard(server: &mut Server) -> Value {
    loop {
        let heard = message(server).await;
        if heard["method"] != LEFT_RUNNING {
            return heard;
        }
        runs_nothing(server, &heard).await;
    }
}

const LEFT_RUNNING: &str = "thread/backgroundTerminals/list";

async fn message(server: &mut Server) -> Value {
    try_heard(server).await.unwrap()
}

async fn runs_nothing(server: &mut Server, asked: &Value) {
    let result = serde_json::json!({ "data": [], "nextCursor": null });
    let id = &asked["id"];
    say(server, serde_json::json!({ "id": id, "result": result })).await;
}

/// Answers the client's next message, its ask for what the thread it just picked up runs in the
/// background, with nothing.
pub(crate) async fn left_nothing(server: &mut Server) {
    let asked = message(server).await;
    assert_eq!(asked["method"], LEFT_RUNNING, "{asked}");
    runs_nothing(server, &asked).await;
}

pub(crate) async fn say(server: &mut Server, value: Value) {
    try_say(server, &value).await.unwrap();
}

/// The open items of `agent` that a reader could see before `approvals` held what answers them,
/// while `done` is false: after each step a task on this current-thread runtime takes, a job on
/// the writer, queued behind the one that step waits on, reads them. Waiting on that job blocks
/// the runtime's one thread, so no task takes its next step until the job has read.
pub(crate) async fn seen_unheld(
    store: &crate::writer::Writer,
    approvals: &std::sync::Arc<crate::hooks::approvals::Approvals>,
    agent: &bazhen_protocol::ids::AgentId,
    mut done: impl FnMut() -> bool,
) -> Vec<bazhen_protocol::ids::AttentionId> {
    let start = std::time::Instant::now();
    let mut seen = Vec::new();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "not done by the deadline"
        );
        tokio::task::yield_now().await;
        let (read, unheld) = std::sync::mpsc::channel();
        let (approvals, agent) = (std::sync::Arc::clone(approvals), agent.clone());
        store
            .queue(move |store| {
                let open = store.reads().open_attention(agent.as_str()).unwrap();
                let ids = open.into_iter().map(|item| item.id);
                drop(read.send(ids.filter(|id| !approvals.held(id)).collect::<Vec<_>>()));
            })
            .unwrap();
        for id in unheld.recv().unwrap() {
            if !seen.contains(&id) {
                seen.push(id);
            }
        }
    }
    seen
}

/// The settings in force, an agent's memory nearly full `at`.
pub(crate) fn in_force(at: crate::config::RemindAt) -> crate::in_force::InForce {
    crate::in_force::InForce {
        remind_at: at,
        ..Default::default()
    }
}

/// The same, for an apply to replace.
pub(crate) fn reminding(at: crate::config::RemindAt) -> crate::in_force::Live {
    crate::in_force::Live::new(in_force(at))
}

/// Reminders that send every agent words of their own at each moment, its memory nearly full as
/// `live` says.
pub(crate) fn reminders(live: crate::in_force::Live) -> crate::reminders::Reminders {
    use crate::promised::{MemoryMoment, Reminder, Reminds};
    let words = |moment| {
        let (text, name) = match moment {
            MemoryMoment::NearlyFull => ("write it down", "nearly.md"),
            MemoryMoment::Shortened => ("read it again", "shortened.md"),
        };
        let text = text.to_owned();
        Some(Reminder { text, name })
    };
    crate::reminders::Reminders::new(live, Reminds::new(words))
}

/// What the store is told of a daemon that runs no shells, for what it reads of agents.
pub(crate) fn no_shells() -> bazhen_store::SnapshotView {
    bazhen_store::SnapshotView {
        host: "testhost".to_owned(),
        restart_holders: std::collections::HashMap::default(),
        shells_report: false,
        opening_give_up: None,
    }
}

/// What the hooks of `shared` hold of each item for the human.
pub(crate) fn inbox(shared: &AgentsShared) -> Inbox {
    Inbox(Arc::clone(&shared.hooks.approvals), shared.store.kinds())
}

/// The items for the human as the state lists them, the closed ones too, oldest first.
pub(crate) fn items(shared: &AgentsShared) -> Vec<bazhen_protocol::mail::Attention> {
    let agents = shared.agents.as_ref().unwrap().view();
    let snapshot = shared.store.reader().unwrap().snapshot_with_layers(
        &no_shells(),
        Some(&agents),
        Some(&inbox(shared)),
        &mut |_, _| Ok(()),
    );
    snapshot.unwrap().attention
}

/// What the daemon logs while it is set as the thread's subscriber.
#[derive(Debug, Clone, Default)]
pub(crate) struct Said(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Said {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Said {
    /// Captures what this thread logs until the guard drops, and what the threads of a
    /// `testing` runtime built meanwhile log.
    pub(crate) fn logging(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// As `logging`, at every level, the most verbose included.
    pub(crate) fn logging_everything(&self) -> tracing::subscriber::DefaultGuard {
        let said = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || said.clone())
            .finish();
        tracing::subscriber::set_default(subscriber)
    }

    /// Everything logged so far.
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    pub(crate) fn times(&self, text: &str) -> usize {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .matches(text)
            .count()
    }
}

/// Whether `future` is still waiting after one poll.
pub(crate) async fn waits<F: Future + Unpin>(future: &mut F) -> bool {
    tokio::select! {
        biased;
        _ = future => false,
        () = std::future::ready(()) => true,
    }
}

/// The fake terminals of the daemon's tests, each mistake of a test's a panic.
pub(crate) mod fake {
    use bazhen_protocol::ids::AgentId;
    use bazhen_terminals::terminals::fake::{Fake, try_recorded_at};

    use crate::terminals::{Kind, NewTerminal, Recorded};

    /// The incarnation of `terminal_id` at `generation`, as the store records it.
    pub(crate) fn recorded_at(terminal_id: &str, generation: u64) -> Recorded {
        marked_recorded_at(terminal_id, generation, None)
    }

    /// The same, with its holder's `mark` where it has one.
    pub(crate) fn marked_recorded_at(
        terminal_id: &str,
        generation: u64,
        mark: Option<u64>,
    ) -> Recorded {
        try_recorded_at(terminal_id, generation, mark).unwrap()
    }

    /// What a test has the fake's terminals do, or panics where it runs none of that name.
    pub(crate) trait Acts {
        fn spec_of(&self, terminal_id: &str) -> NewTerminal;
        fn run_in_foreground(&self, terminal_id: &str, program: &str);
        /// Its process ends, and the exit is told to every listener.
        fn exit(&self, terminal_id: &str);
        /// Its process ends, told to no one, as one that ended before anything watched it.
        fn exit_unseen(&self, terminal_id: &str);
        /// What ran it ends, told to no one, as a holder that died: its process is gone with it.
        fn gone(&self, terminal_id: &str);
        /// Its process sets its title to `title`, which is told to every listener.
        fn title(&self, terminal_id: &str, title: &str);
        /// The same, told to no one, as one set while events were missed.
        fn title_unseen(&self, terminal_id: &str, title: &str);
        /// A holder runs agent `agent_id` at `terminal_id`, at `generation`, told to no one, as
        /// one a create the daemon never saw answer started.
        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64);
        /// Its holder is tagged with the harness session `session` its process was started on.
        fn tag_session(&self, terminal_id: &str, session: &str);
        /// A process started outside the daemon runs in it, at the next generation, told to no
        /// one, as one started while the daemon was down.
        fn respawn_unseen(&self, terminal_id: &str) -> u64;
    }

    impl Acts for Fake {
        fn spec_of(&self, terminal_id: &str) -> NewTerminal {
            self.try_spec_of(terminal_id).unwrap()
        }

        fn run_in_foreground(&self, terminal_id: &str, program: &str) {
            self.try_change(terminal_id, |running| {
                running.foreground = Some(program.to_owned());
            })
            .unwrap();
        }

        fn exit(&self, terminal_id: &str) {
            self.try_exit(terminal_id).unwrap();
        }

        fn exit_unseen(&self, terminal_id: &str) {
            self.try_change(terminal_id, |running| running.exited = true)
                .unwrap();
        }

        fn gone(&self, terminal_id: &str) {
            self.try_change(terminal_id, |running| running.gone = true)
                .unwrap();
        }

        fn title(&self, terminal_id: &str, title: &str) {
            self.try_title(terminal_id, title).unwrap();
        }

        fn title_unseen(&self, terminal_id: &str, title: &str) {
            self.try_change(terminal_id, |running| running.title = title.to_owned())
                .unwrap();
        }

        fn start_unseen(&self, terminal_id: &str, agent_id: &AgentId, generation: u64) {
            self.try_start_unseen(terminal_id, agent_id, generation)
                .unwrap();
        }

        fn tag_session(&self, terminal_id: &str, session: &str) {
            self.try_change(terminal_id, |running| {
                if let Kind::Agent {
                    harness_session, ..
                } = &mut running.spec.kind
                {
                    *harness_session = Some(session.to_owned());
                }
            })
            .unwrap();
        }

        fn respawn_unseen(&self, terminal_id: &str) -> u64 {
            let mut generation = 0;
            self.try_change(terminal_id, |running| {
                running.exited = false;
                running.generation += 1;
                running.title.clear();
                generation = running.generation;
            })
            .unwrap();
            generation
        }
    }
}
