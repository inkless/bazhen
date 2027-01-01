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
/// How long a test waits for what the hooks do once the store is let go: far past what that takes,
/// and short enough that a test the change's break fails, fails on its own assertion within
/// falsify's 10 s limit for a mutant.
const SETTLES: Duration = Duration::from_secs(5);

/// Whether `done` holds within [`SETTLES`].
async fn settled(mut done: impl FnMut() -> bool) -> bool {
    tokio::time::timeout(SETTLES, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok()
}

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
        let answered = taken(
            &self.shared,
            hook,
            token,
            Some(its_tui()),
            Connection::default(),
            Instant::now(),
        );
        tokio::time::timeout(STATUS_LINE_CLIENT, answered)
            .await
            .is_ok()
    }

    /// The status line the agent's own TUI reports from `session`, showing `model`, as the route
    /// handles it, its client hanging up once its deadline passes. Whether it was answered by then.
    async fn hung_up(&self, session: &str, model: &str) -> bool {
        self.hung_up_read(session, model, async { Some(its_tui()) })
            .await
    }

    /// As [`Fixture::hung_up`], its caller read once `reading` has.
    async fn hung_up_read(
        &self,
        session: &str,
        model: &str,
        reading: impl Future<Output = Option<PeerRead>> + Send + 'static,
    ) -> bool {
        let hook = self.request(
            HOOK_PROTOCOL_VERSION,
            STATUS_LINE,
            &statusline(session, model),
        );
        let token = Some(self.token());
        let answered = status_line(&self.shared, hook, token, reading, Instant::now(), None);
        tokio::time::timeout(STATUS_LINE_CLIENT, answered)
            .await
            .is_ok()
    }

    /// Holds the store's writer, once it has started the hold, until what is answered is sent.
    async fn held_store(&self) -> std::sync::mpsc::Sender<()> {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let (holding, held) = tokio::sync::oneshot::channel();
        let blocking = move |_: &mut bazhen_store::Store| {
            let _ = holding.send(());
            let _ = gate.recv();
        };
        self.shared.store.queue(blocking).unwrap();
        held.await.unwrap();
        release
    }

    /// Whether the status line that waits to be handled after the agent's current one shows
    /// `model`.
    fn waits_showing(&self, model: &str) -> bool {
        let shows = |line: &Line| line.hook.payload.get().contains(model);
        self.shared.hooks.lines.waiting(&self.agent, shows)
    }

    /// The model each usage recorded since the launch shows, oldest first.
    fn models(&self) -> Vec<Value> {
        self.of("agent.usage")
            .into_iter()
            .map(|usage| usage["model"].clone())
            .collect()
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
            launcher_digest: None,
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

#[test]
fn shows_the_status_line_its_tui_gave_though_its_client_hung_up_before_the_store_took_it() {
    let f = fixture();
    runtime().block_on(async {
        let release = f.held_store().await;
        let answered = f.hung_up("session-1", "Opus").await;
        release.send(()).unwrap();
        assert!(settled(|| f.model().is_some()).await, "no model shown");
        assert_eq!((answered, f.model().as_deref()), (false, Some("Opus")));
    });
}

#[test]
fn shows_the_status_line_its_tui_gave_before_the_launch_recorded_its_start_though_it_hung_up() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    rt.block_on(async {
        let (following, progress) = watched(&f).await;
        let release = f.held_store().await;
        let answered = f.hung_up("session-1", "Opus").await;
        release.send(()).unwrap();
        assert!(settled(|| f.keeps()).await, "nothing kept for the start");
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        f.followed(&progress).await;
        assert_eq!((answered, f.model().as_deref()), (false, Some("Opus")));
        assert!(following.stopped().await);
    });
}

/// Of the status lines given while one is handled, only the newest is recorded after it: a slow
/// store holds no more than one report of the agent's in handling and one waiting.
#[test]
fn records_of_the_status_lines_given_while_one_is_handled_only_the_newest() {
    let f = fixture();
    runtime().block_on(async {
        let release = f.held_store().await;
        f.hung_up("session-1", "Opus").await;
        let lines = &f.shared.hooks.lines;
        assert!(settled(|| lines.handles(&f.agent)).await, "none handled");
        for model in ["Sonnet", "Haiku"] {
            f.hung_up("session-1", model).await;
            assert!(
                settled(|| f.waits_showing(model)).await,
                "{model} doesn't wait"
            );
        }
        release.send(()).unwrap();
        assert!(settled(|| !lines.handles(&f.agent)).await, "still handled");
        assert_eq!(f.models(), [json!("Opus"), json!("Haiku")]);
    });
}

/// Of two status lines whose callers are read out of the order they came in, the one that came
/// last is recorded, and the other dropped, saying so: the older would overwrite the newer.
#[test]
fn records_of_two_status_lines_read_out_of_order_the_one_that_came_last() {
    let f = fixture();
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging_everything();
    runtime().block_on(async {
        let (read, slow) = tokio::sync::oneshot::channel::<()>();
        let slow_read = async move {
            let _ = slow.await;
            Some(its_tui())
        };
        f.hung_up_read("session-1", "Opus", slow_read).await;
        f.hung_up("session-1", "Haiku").await;
        assert!(settled(|| f.model().is_some()).await, "no model shown");
        read.send(()).unwrap();
        let older = "one that came after it was handed on first";
        assert!(
            settled(|| said.text().contains(older) || f.models().len() > 1).await,
            "the slow report never ended"
        );
        assert_eq!(
            (f.models(), said.text().contains(older)),
            (vec![json!("Haiku")], true)
        );
    });
}

#[test]
fn says_at_debug_why_it_dropped_a_status_line() {
    let f = fixture();
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging_everything();
    runtime().block_on(async {
        f.reported("session-9", "Opus").await;
    });
    let hook = f.request(
        HOOK_PROTOCOL_VERSION,
        STATUS_LINE,
        &statusline("session-1", "Opus"),
    );
    let unread = PeerRead::Unread("its caller left".to_owned());
    runtime().block_on(taken(
        &f.shared,
        hook,
        Some(f.token()),
        Some(unread),
        Connection::default(),
        Instant::now(),
    ));
    let text = said.text();
    assert_eq!(
        (
            text.contains("DEBUG") && text.contains("a session the agent isn't on"),
            text.contains("dropped a status line of agent"),
            f.model()
        ),
        (true, true, None)
    );
}

impl Fixture {
    /// The status line the agent's own TUI reports from `session`, which has cost `dollars`.
    async fn cost(&self, session: &str, dollars: f64) {
        let mut payload = statusline(session, "Opus");
        payload["cost"] = json!({ "total_cost_usd": dollars });
        let hook = self.request(HOOK_PROTOCOL_VERSION, STATUS_LINE, &payload);
        taken(
            &self.shared,
            hook,
            Some(self.token()),
            Some(its_tui()),
            Connection::default(),
            Instant::now(),
        )
        .await;
    }

    /// Each day counted, and its dollars in millionths.
    fn days(&self) -> Vec<(String, i64)> {
        rusqlite::Connection::open(self.dir.path().join("bazhen.db"))
            .unwrap()
            .prepare("SELECT day, usd_micros FROM agent_costs ORDER BY day")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn dollars(&self) -> i64 {
        self.days().iter().map(|(_, dollars)| dollars).sum()
    }
}

#[test]
fn counts_what_the_agents_session_costs_to_the_machines_day_and_no_other_sessions() {
    let f = fixture();
    let today = || jiff::Zoned::now().date().to_string();
    let before = today();
    runtime().block_on(async {
        for (session, dollars) in [
            ("session-1", 0.0),
            ("session-1", 0.25),
            ("session-9", 0.0),
            ("session-9", 7.0),
            ("session-1", 0.25),
            ("session-1", 0.5),
        ] {
            f.cost(session, dollars).await;
        }
    });
    let after = today();
    let days = f.days();
    assert_eq!(f.dollars(), 500_000);
    // A run over midnight may count on both.
    assert!(
        days.iter().all(|(day, _)| *day == before || *day == after),
        "{days:?}"
    );
}

#[test]
fn counts_from_the_total_its_tui_gave_while_its_respawn_was_being_recorded() {
    let f = fixture();
    runtime().block_on(async {
        let (following, progress) = watched(&f).await;
        f.cost("session-1", 0.0).await;
        f.cost("session-1", 5.0).await;
        f.starting().await;
        f.cost("session-1", 6.0).await;
        let kept = f.dollars();
        f.respawned_on_its_session().await;
        f.followed(&progress).await;
        assert_eq!((kept, f.dollars()), (5_000_000, 6_000_000));
        assert!(following.stopped().await);
    });
}

/// Has every count of what an agent spent fail.
async fn uncountable(f: &Fixture) {
    f.exec("DROP TABLE session_totals;".to_owned()).await;
}

#[test]
fn records_the_usage_of_a_status_line_whose_dollars_it_cant_count() {
    let f = fixture();
    runtime().block_on(async {
        uncountable(&f).await;
        f.cost("session-1", 1.0).await;
    });
    assert_eq!(f.model().as_deref(), Some("Opus"));
}

#[test]
fn takes_the_ready_sign_kept_for_a_respawn_whose_dollars_it_cant_count() {
    let f = fixture();
    runtime().block_on(async {
        let (following, progress) = watched(&f).await;
        uncountable(&f).await;
        f.starting().await;
        f.prompted(its_tui()).await;
        f.cost("session-1", 1.0).await;
        let kept = f.shared.hooks.signs.holds(&f.agent) && f.keeps();
        f.respawned_on_its_session().await;
        f.followed(&progress).await;
        assert_eq!(
            (kept, f.of("agent.ready").len(), f.model().as_deref()),
            (true, 1, Some("Opus"))
        );
        assert!(following.stopped().await);
    });
}
