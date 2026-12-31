//! A launch that names an effort while the harness's server takes long to start, as one that is
//! installed first does: the effort is checked against what the server lists once it is up.

use super::*;
use bazhen_harness::{Output, RunError};
use bazhen_protocol::names::Effort;

/// The command that starts the server, held until the test lets it end with this code.
struct Held {
    ends: Semaphore,
    code: i32,
    ran: StdMutex<usize>,
}

impl RunPort for Held {
    fn run<'a>(
        &'a self,
        _argv: &'a [String],
        _timeout: Duration,
    ) -> futures_util::future::BoxFuture<'a, Result<Output, RunError>> {
        *self.ran.lock().unwrap() += 1;
        Box::pin(async {
            self.ends.acquire().await.unwrap().forget();
            Ok(Output {
                code: Some(self.code),
                stdout: String::new(),
                stderr: "it broke".to_owned(),
            })
        })
    }
}

/// A fixture serving no agent, its channel to a server that nothing has started yet, and the
/// command that starts it, which ends with `code`.
fn unstarted(code: i32) -> (Fixture, Arc<Held>) {
    let f = fixture();
    f.set("state = 'closed'");
    let held = Arc::new(Held {
        ends: Semaphore::new(0),
        code,
        ran: StdMutex::default(),
    });
    (f, held)
}

/// Starts the channels, and a launch at `effort` that waits on the server's start.
async fn launched_at(
    f: &Fixture,
    held: &Arc<Held>,
    effort: &str,
) -> JoinHandle<Result<LaunchAgentResponse, AgentError>> {
    let run = Arc::clone(held) as Arc<dyn RunPort>;
    start_retrying(&f.shared, &run, &f.tracker, &f.stop, NEVER);
    let launched = f.launching_at("k-2", Effort::parse(effort));
    until("the server's start ran", || *held.ran.lock().unwrap() == 1).await;
    launched
}

async fn passes(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

/// The start ends with the server up: where it listens.
fn up(f: &Fixture, held: &Held) -> UnixListener {
    let socket = f
        .codex_home
        .join("app-server-control/app-server-control.sock");
    let listener = UnixListener::bind(socket).unwrap();
    held.ends.add_permits(1);
    listener
}

/// Answers the question for the server's models: one, which takes low and high.
async fn lists_models(server: &mut Server) {
    let asked = heard(server).await;
    assert_eq!(asked["method"], "model/list", "{asked}");
    let efforts = json!([{ "reasoningEffort": "low" }, { "reasoningEffort": "high" }]);
    let model = json!({ "model": "m", "displayName": "M", "supportedReasoningEfforts": efforts });
    let listed = json!({ "data": [model], "nextCursor": null });
    say(server, json!({ "id": asked["id"], "result": listed })).await;
}

/// What each terminal that was created runs.
fn argvs(f: &Fixture) -> Vec<String> {
    let mut argvs = Vec::new();
    f.fake.set(|state| {
        let running = state.running.values();
        argvs.extend(running.map(|terminal| terminal.spec.argv.join(" ")));
    });
    argvs
}

/// Waits until `launched` has recorded its agent beside the `before` there were, failing once it has
/// ended with none.
async fn recorded(
    f: &Fixture,
    before: usize,
    launched: &JoinHandle<Result<LaunchAgentResponse, AgentError>>,
) {
    let count = || f.of("agent.launched").len();
    until("the launch recorded its agent or ended", || {
        launched.is_finished() || count() > before
    })
    .await;
    assert_eq!(count(), before + 1, "the launch ended with no agent");
}

#[test]
fn starts_an_agent_at_its_effort_though_its_server_took_longer_to_start_than_a_list_may() {
    let (f, held) = unstarted(0);
    let before = f.of("agent.launched").len();
    let (early, bound, argv) = runtime().block_on(async {
        let launched = launched_at(&f, &held, "high").await;
        let early = f.of("agent.launched").len();
        passes(Duration::from_secs(11)).await;
        recorded(&f, before, &launched).await;
        let mut server = f.handshaken(&up(&f, &held)).await;
        lists_models(&mut server).await;
        started_thread(&mut server, "t-new").await;
        let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
        (early, f.bound_to(&agent), argvs(&f))
    });
    assert_eq!((early, bound.as_deref()), (before, Some("t-new")));
    assert_eq!(argv.len(), 1);
    assert!(argv[0].contains("model_reasoning_effort"), "{argv:?}");
}

#[test]
fn fails_the_agent_whose_effort_its_server_doesnt_take_once_that_is_up_starting_nothing() {
    let (f, held) = unstarted(0);
    let before = f.of("agent.launched").len();
    let (refused, failed) = runtime().block_on(async {
        let launched = launched_at(&f, &held, "max").await;
        passes(Duration::from_secs(11)).await;
        recorded(&f, before, &launched).await;
        let mut server = f.handshaken(&up(&f, &held)).await;
        lists_models(&mut server).await;
        let refused = within(LIMIT, launched).await.unwrap().unwrap_err();
        (refused, f.of("agent.failed"))
    });
    let why = "codex has no effort max: it takes low, high";
    let said = matches!(&refused, AgentError::LaunchFailed { why: said, .. } if said == why);
    assert!(said, "{refused:?}");
    assert_eq!((failed.len(), argvs(&f).len()), (1, 0));
}

#[test]
fn gives_a_server_that_was_long_in_starting_its_whole_time_to_list_its_models() {
    let (f, held) = unstarted(0);
    let before = f.of("agent.launched").len();
    let (unlisted, launched) = runtime().block_on(async {
        let launched = launched_at(&f, &held, "high").await;
        passes(Duration::from_secs(8)).await;
        let mut server = f.handshaken(&up(&f, &held)).await;
        let asked = crate::agents_testing::heard(&mut server).await;
        passes(Duration::from_secs(8)).await;
        let unlisted = f.of("agent.launched").len();
        let listed = json!({ "data": [], "nextCursor": null });
        say(&mut server, json!({ "id": asked["id"], "result": listed })).await;
        (unlisted, within(LIMIT, launched).await.unwrap())
    });
    assert_eq!(
        (unlisted, launched.map(|r| r.agent_id)),
        (
            before,
            Err(AgentError::Invalid("codex takes no effort".to_owned()))
        )
    );
}

#[test]
fn refuses_an_effort_recording_nothing_when_the_server_that_would_list_it_cant_start() {
    let (f, held) = unstarted(3);
    let before = f.events();
    let refused = runtime().block_on(async {
        let launched = launched_at(&f, &held, "high").await;
        held.ends.add_permits(1);
        within(LIMIT, launched).await.unwrap().unwrap_err()
    });
    let AgentError::Unavailable(why) = &refused else {
        panic!("{refused:?}");
    };
    assert!(
        why.starts_with("no agent was started, as its effort can't be checked: ")
            && why.ends_with("it broke"),
        "{why}"
    );
    assert_eq!(f.events(), before);
}

#[test]
fn starts_nothing_for_an_effort_still_unchecked_when_the_daemon_stops() {
    let (f, held) = unstarted(0);
    let before = f.of("agent.launched").len();
    let refused = runtime().block_on(async {
        let launched = launched_at(&f, &held, "high").await;
        passes(Duration::from_secs(11)).await;
        recorded(&f, before, &launched).await;
        f.stop.cancel();
        within(LIMIT, launched).await.unwrap().unwrap_err()
    });
    let said = matches!(&refused, AgentError::LaunchFailed { why, .. } if why.contains("the daemon is stopping"));
    assert!(said, "{refused:?}");
    assert_eq!(argvs(&f).len(), 0);
}

#[test]
fn says_a_harness_is_installing_its_server_when_that_keeps_it_from_listing_its_models() {
    let (f, held) = unstarted(0);
    let said = runtime().block_on(async {
        let run = Arc::clone(&held) as Arc<dyn RunPort>;
        start_retrying(&f.shared, &run, &f.tracker, &f.stop, NEVER);
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let asking = {
            let run = Arc::clone(&held);
            f.tracker
                .spawn(async move { agents.models(HarnessId::Codex, run.as_ref()).await })
        };
        until("the server's start ran", || *held.ran.lock().unwrap() == 1).await;
        passes(Duration::from_secs(11)).await;
        within(LIMIT, asking).await.unwrap()
    });
    assert_eq!(
        said,
        Err(AgentError::Unavailable(
            "codex is installing Codex's server into its home, which it does once: ask for its \
             models again when that is done"
                .to_owned()
        ))
    );
}

/// The agent launched last.
fn starting(f: &Fixture) -> String {
    let reader = f.shared.store.reader().unwrap();
    let events = reader.reads().events(0, 1000).unwrap();
    let launched = events.into_iter().rfind(|e| e.kind == "agent.launched");
    launched.unwrap().entity_id
}

/// No client is offered a close before the first start is answered; one sent all the same waits
/// for that answer.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_nothing_running_of_an_agent_closed_while_its_effort_waits_to_be_checked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (f, held) = unstarted(0);
    let before = f.of("agent.launched").len();
    let closed = runtime().block_on(async {
        let launched = launched_at(&f, &held, "high").await;
        passes(Duration::from_secs(11)).await;
        recorded(&f, before, &launched).await;
        let starting = starting(&f);
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let close = CloseAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation: 0,
            force: None,
            keep_shells: None,
            confirm_busy: None,
            confirmed_busy: None,
        };
        let mut closing = f
            .tracker
            .spawn(async move { agents.close(starting.as_str(), &close, None).await });
        let mut server = f.handshaken(&up(&f, &held)).await;
        lists_models(&mut server).await;
        started_thread(&mut server, "t-new").await;
        within(LIMIT, launched).await.unwrap().unwrap();
        // What the agent left on its server is asked after before the close is recorded.
        let closed = async {
            loop {
                tokio::select! {
                    closed = &mut closing => return closed.unwrap().map(|_| ()),
                    asked = crate::agents_testing::heard(&mut server) => {
                        replied(&mut server, &asked, &[]).await;
                    }
                }
            }
        };
        within(LIMIT, closed).await
    });
    assert_eq!(
        (closed, f.of("agent.closed").len(), argvs(&f).len()),
        (Ok(()), 1, 0)
    );
}
