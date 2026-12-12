//! The usage an agent's status line reports while its start is being recorded: kept for that
//! start, and recorded once the start is, for the session the start binds alone.

use std::sync::atomic::Ordering;

use bazhen_protocol::agent_events::{AgentRespawnRejected, AgentRestarted, RespawnRejectedReason};
use bazhen_protocol::events::RuntimeRefPayload;
use bazhen_store::{AgentChange, NewEvent};
use serde_json::{Value, json};

use super::readiness::{Following, LATER, Progress, Watched, eventually, following, now, raw};
use super::*;

/// How long a status line's client waits for its answer.
const STATUS_LINE_CLIENT: Duration = Duration::from_millis(200);

fn statusline(session: &str, model: &str) -> Value {
    json!({ "session_id": session, "model": { "display_name": model } })
}

impl Fixture {
    /// The status line the agent's own TUI reports from `session`, showing `model`, with the
    /// agent's token as its client presents it: before the start is recorded, its terminal's
    /// processes can't be read as the agent's. Whether it was answered within its client's
    /// deadline.
    async fn reported(&self, session: &str, model: &str) -> bool {
        let hook = self.request(
            HOOK_PROTOCOL_VERSION,
            "statusline",
            &statusline(session, model),
        );
        let token = Some(self.token());
        let answered = taken(&self.shared, &hook, token, Some(its_tui()), None);
        tokio::time::timeout(STATUS_LINE_CLIENT, answered)
            .await
            .is_ok()
    }

    /// The model the agent's usage shows.
    fn model(&self) -> Option<String> {
        let reader = self.shared.store.reader().unwrap();
        let usage = reader.reads().agent_usage(self.agent.as_str()).unwrap();
        usage.and_then(|usage| usage.model)
    }

    /// Whether a status line is kept for the agent's start.
    fn keeps(&self) -> bool {
        self.shared.hooks.reports.holds(&self.agent)
    }

    /// Records `change` of the agent, as the daemon would.
    async fn changed(&self, change: AgentChange) {
        let agent = self.agent.clone();
        write(&self.shared.store, move |w| {
            w.append(&NewEvent::Agent {
                agent,
                actor: "system".to_owned(),
                change,
            })
        })
        .await
        .unwrap();
    }

    /// Waits until the follower that has made `progress` has taken every event committed so far.
    /// It reads past an event only once a later one is committed, so this commits two: one it
    /// reads, wherever it booted, then one that moves it past the first.
    async fn followed(&self, progress: &Progress) {
        let marked = self.marked().await;
        assert!(eventually(|| progress.read.load(Ordering::SeqCst) >= marked).await);
        self.marked().await;
        assert!(eventually(|| progress.taken.load(Ordering::SeqCst) >= marked).await);
    }

    /// Commits an event of the agent that changes nothing; its id.
    async fn marked(&self) -> u64 {
        self.exec(raw(self.agent.as_str(), "agent.activity", &now()))
            .await;
        self.shared
            .store
            .reader()
            .unwrap()
            .reads()
            .latest_event_id()
            .unwrap()
    }

    /// The respawn's start is recorded, as the daemon records it, back on `session-1`.
    async fn respawned_on_its_session(&self) {
        let reader = self.shared.store.reader().unwrap();
        let binding = reader
            .reads()
            .agent_binding(self.agent.as_str())
            .unwrap()
            .unwrap();
        let change = AgentChange::Respawned(AgentRestarted {
            external_ref: binding.session,
            runtime_ref: RuntimeRefPayload {
                runtime: crate::shells::RUNTIME.to_owned(),
                locator: serde_json::from_str(&binding.locator.unwrap()).unwrap(),
            },
            theme: None,
            harness_name: None,
            prompt_hash: None,
        });
        self.changed(change).await;
    }
}

/// A follower of the fixture's log, booted, and how far it has gone.
async fn watched(f: &Fixture) -> (Following, Progress) {
    let source = Watched::new(f, 0);
    let (booted, progress) = (Arc::clone(&source.booted), source.progress());
    let following = following(f, source, LATER);
    assert!(eventually(|| booted.load(Ordering::SeqCst)).await);
    (following, progress)
}

#[test]
fn shows_the_status_line_its_tui_gave_before_the_launch_recorded_its_start_once_it_has() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    rt.block_on(async {
        let (following, progress) = watched(&f).await;
        let answered = f.reported("session-1", "Opus").await;
        let before = f.model();
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        f.followed(&progress).await;
        assert_eq!(
            (answered, before, f.model().as_deref()),
            (true, None, Some("Opus"))
        );
        assert!(following.stopped().await);
    });
}

#[test]
fn shows_the_status_line_its_tui_gave_before_a_respawn_recorded_its_start_once_it_has() {
    let f = fixture();
    runtime().block_on(async {
        let (following, progress) = watched(&f).await;
        f.reported("session-1", "Sonnet").await;
        f.starting().await;
        let answered = f.reported("session-1", "Opus").await;
        f.respawned_on_its_session().await;
        f.followed(&progress).await;
        assert_eq!((answered, f.model().as_deref()), (true, Some("Opus")));
        assert!(following.stopped().await);
    });
}

#[test]
fn keeps_no_status_line_for_a_start_that_binds_the_agent_to_another_session() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    rt.block_on(async {
        let (following, progress) = watched(&f).await;
        f.reported("session-9", "Opus").await;
        let kept = f.keeps();
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        f.followed(&progress).await;
        assert_eq!((kept, f.keeps(), f.model()), (true, false, None));
        assert!(following.stopped().await);
    });
}

#[test]
fn shows_the_status_line_reported_once_the_start_is_recorded_over_one_kept_before_it() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    rt.block_on(async {
        f.reported("session-1", "Opus").await;
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        f.reported("session-1", "Sonnet").await;
        // The follower arms the start only now, as it boots.
        let (following, progress) = watched(&f).await;
        f.followed(&progress).await;
        assert_eq!(f.model().as_deref(), Some("Sonnet"));
        assert!(following.stopped().await);
    });
}

#[test]
fn forgets_a_status_line_kept_for_a_start_once_the_agent_closes() {
    let f = fixture();
    runtime().block_on(async {
        let (following, progress) = watched(&f).await;
        f.starting().await;
        f.reported("session-1", "Opus").await;
        let kept = f.keeps();
        f.changed(AgentChange::Closing).await;
        f.followed(&progress).await;
        assert_eq!((kept, f.keeps(), f.model()), (true, false, None));
        assert!(following.stopped().await);
    });
}

/// Whether what the agent's TUI gave while its start was being recorded was kept, and whether
/// any of it still is once `end` has ended that start without its running. Its TUI gives a status
/// line and, with `prompts`, a ready sign: a prompt waits on a launch's start rather than leave one.
async fn kept_past<E: Future<Output = ()>>(
    f: &Fixture,
    prompts: bool,
    end: impl FnOnce() -> E,
) -> (bool, bool) {
    let (following, progress) = watched(f).await;
    if prompts {
        f.prompted(its_tui()).await;
    }
    f.reported("session-1", "Opus").await;
    let signs = &f.shared.hooks.signs;
    let kept = signs.holds(&f.agent) == prompts && f.keeps();
    end().await;
    f.followed(&progress).await;
    let still = signs.holds(&f.agent) || f.keeps();
    assert!(following.stopped().await);
    (kept, still)
}

#[test]
fn forgets_what_was_kept_for_a_launch_that_failed() {
    let Launching {
        rt,
        held,
        launch,
        f,
        fake,
    } = launching(DEADLINE);
    let failed = rt.block_on(kept_past(&f, false, || async {
        fake.set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
        held.go.add_permits(1);
        assert!(launch.await.unwrap().is_err());
        assert_eq!(f.of("agent.failed").len(), 1);
    }));
    assert_eq!(failed, (true, false));
}

#[test]
fn forgets_what_was_kept_for_a_respawn_that_was_refused() {
    let f = fixture();
    let refused = runtime().block_on(async {
        f.starting().await;
        kept_past(&f, true, || {
            f.changed(AgentChange::RespawnRejected(AgentRespawnRejected {
                reason: RespawnRejectedReason::TerminalChanged,
                detail: None,
            }))
        })
        .await
    });
    assert_eq!(refused, (true, false));
}
