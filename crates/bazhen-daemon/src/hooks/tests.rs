use std::sync::Mutex as StdMutex;

use bazhen_harness::{BoxFuture, HookOutput, UNTRACKED};
use bazhen_protocol::agents::{
    ExternalRefKind, LaunchAgentRequest, LaunchAgentResponse, RelaunchAgentRequest,
};
use bazhen_store::{AgentChange, NewEvent};
use rustix::process::Pid;
use serde_json::{Value, json};
use tokio_util::task::TaskTracker;

use super::*;
use crate::agents::{Agents, AgentsDeps, prompts};
use crate::budget::Budget;
use crate::budget::{Machine, roomy};
use crate::routes::{Shared, Stop};
use crate::terminals::fake::Fake;
use crate::testing::fake::Acts as _;
use crate::testing::stub_harness::{production_for_test, production_with_cli_for_test};
use crate::testing::{TempDir, runtime};
use crate::tokens::AgentTokens;
use crate::writer::Thread;

/// The root process the fake runtime records for an agent's first terminal.
pub(super) const ROOT: i32 = crate::terminals::fake::FIRST_CHILD_PID;

/// A Claude Code agent launched on the fake runtime, on the session `session-1`.
struct Fixture {
    shared: Shared,
    agent: AgentId,
    /// What runs its terminal.
    fake: Fake,
    dir: TempDir,
    thread: Option<Thread>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

fn fixture() -> Fixture {
    fixture_waiting(Duration::from_millis(50))
}

/// The fixture, its hooks waiting at most `start_wait` on a start still being recorded.
fn fixture_waiting(start_wait: Duration) -> Fixture {
    launched_as(start_wait, &launch())
}

/// The same, its agent launched as `asked`.
fn launched_as(start_wait: Duration, asked: &LaunchAgentRequest) -> Fixture {
    let fake = Fake::default();
    let (shared, agents, dir, thread) = unlaunched(start_wait, fake.clone(), None);
    let launched = runtime().block_on(agents.launch(asked)).unwrap();
    Fixture {
        shared,
        agent: launched.agent_id,
        fake,
        dir,
        thread: Some(thread),
    }
}

/// The fixture's daemon on `fake`, its hooks waiting at most `start_wait` on a start still being
/// recorded, before anything is launched, its worktrees made by `worktrees` if given: its agents, its home and its writer's thread.
fn unlaunched(
    start_wait: Duration,
    fake: Fake,
    worktrees: Option<crate::worktrees::Worktrees>,
) -> (Shared, Arc<Agents>, TempDir, Thread) {
    let dir = TempDir::new("hooks");
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("repo")).unwrap();
    let run = dir.path().join("run");
    let uid = rustix::process::getuid().as_raw();
    let budget = Budget::new(
        100,
        Arc::new(Machine(StdMutex::new(roomy()))),
        Box::new(|_| {}),
    );
    let hooks = Arc::new(Hooks::waiting(start_wait));
    let agents = Arc::new(Agents::new(AgentsDeps {
        store: store.clone(),
        terminals: Arc::new(fake),
        budget: Arc::new(budget),
        home: home.to_string_lossy().into_owned(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        told: crate::testing::told(),
        folders: bazhen_folders::Folders::default(),
        also_told: crate::promised::AlsoTold::default(),
        places: crate::promised::Places::default(),
        harnesses: Arc::new(production_with_cli_for_test()),
        run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
        worktrees: worktrees
            .unwrap_or_else(|| crate::worktrees::Worktrees::for_test(&home.to_string_lossy())),
        live: crate::in_force::Live::new(crate::in_force::InForce {
            launchers: crate::agents::tests::gateway(&["wrapper", "claude"]),
            ..Default::default()
        }),
        no_hook: None,
        turns: Arc::default(),
        tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
        prompts: prompts::daemon_prompts(&run, uid),
        login_shell: None,
        hooks: Arc::clone(&hooks),
        handing: tokio::sync::mpsc::unbounded_channel().0,
        on_close: crate::promised::OnCloses::default(),
    }));
    let shared = Shared::new(&"f".repeat(64), Stop::default(), store)
        .with_hooks(hooks)
        .with_agents(Arc::clone(&agents));
    (shared, agents, dir, thread)
}

/// The fixture's launch of a Claude Code agent.
fn launch() -> LaunchAgentRequest {
    LaunchAgentRequest {
        idempotency_key: "k-1".to_owned(),
        harness: HarnessId::ClaudeCode,
        cwd: "~/repo".to_owned(),
        project: None,
        cols: None,
        rows: None,
        name: None,
        compact_window_tokens: None,
        model: None,
        effort: None,
        permission_mode: None,
        session: None,
        instructions: None,
        launcher: None,
        launcher_digest: None,

        remote: None,
    }
}

/// A hook client whose parent runs from `line`, each process by its pid and name, nearest first.
pub(super) fn caller(line: &[(i32, &str)]) -> PeerRead {
    PeerRead::Read(peer_on(line))
}

fn peer_on(line: &[(i32, &str)]) -> Peer {
    let pid = |pid: i32| Pid::from_raw(pid).unwrap();
    Peer {
        pid: pid(9000),
        name: String::new(),
        session: None,
        codex_server: None,
        codex_server_session: None,
        environment_withheld: false,
        ancestors: line.iter().map(|(at, _)| pid(*at)).collect(),
        names: line.iter().map(|(_, name)| (*name).to_owned()).collect(),
    }
}

/// The TUI the agent's terminal runs.
pub(super) fn its_tui() -> PeerRead {
    caller(&[(ROOT, "claude")])
}

/// A TUI a shell in the agent's terminal runs.
fn nested_tui() -> PeerRead {
    caller(&[(6000, "claude"), (6001, "zsh"), (ROOT, "claude")])
}

impl Fixture {
    fn request(&self, version: &str, event: &str, payload: &Value) -> HookRequest {
        let body = json!({
            "protocolVersion": version, "agentId": self.agent.as_str(), "event": event,
            "pid": 77, "ppid": ROOT, "payload": payload,
        });
        edge::<HookRequest>(body.to_string().as_bytes()).unwrap()
    }

    fn post(&self, version: &str, event: &str, payload: &Value, peer: PeerRead) -> Response {
        let hook = self.request(version, event, payload);
        runtime().block_on(taken(
            &self.shared,
            hook,
            None,
            Some(peer),
            Connection::default(),
            Instant::now(),
        ))
    }

    /// Posts a waiter's hook, and says whether it is held; once it is, its client goes. A hook
    /// neither answered nor held by the deadline fails the test rather than hang it.
    fn wait(&self, payload: &Value, peer: PeerRead) -> bool {
        let hook = self.request(HOOK_PROTOCOL_VERSION, "wait", payload);
        let held = runtime().block_on(async {
            tokio::time::timeout(DEADLINE, async {
                let answered = taken(
                    &self.shared,
                    hook,
                    None,
                    Some(peer),
                    Connection::default(),
                    Instant::now(),
                );
                let mut answered = std::pin::pin!(answered);
                loop {
                    tokio::select! {
                        biased;
                        _ = &mut answered => return false,
                        () = tokio::time::sleep(POLL) => {
                            if self.shared.hooks.waiters.holds(&self.agent) {
                                return true;
                            }
                        }
                    }
                }
            })
            .await
        });
        held.expect("the waiter's hook was neither answered nor held by the deadline")
    }

    fn hook(&self, event: &str, payload: &Value, peer: PeerRead) -> Response {
        self.post(HOOK_PROTOCOL_VERSION, event, payload, peer)
    }

    /// Each event recorded after the launch, by its type and payload.
    fn since_launch(&self) -> Vec<(String, Value)> {
        let reader = self.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        let after = events
            .iter()
            .position(|e| e.kind == "agent.running")
            .map_or(0, |at| at + 1);
        events
            .into_iter()
            .skip(after)
            .map(|e| (e.kind, serde_json::from_str(&e.payload).unwrap()))
            .collect()
    }

    fn of(&self, kind: &str) -> Vec<Value> {
        self.since_launch()
            .into_iter()
            .filter(|(k, _)| k == kind)
            .map(|(_, payload)| payload)
            .collect()
    }
}

fn prompt(session: &str) -> Value {
    json!({ "hook_event_name": "UserPromptSubmit", "session_id": session, "prompt": "go" })
}

fn session_start(session: &str, source: &str) -> Value {
    json!({
        "hook_event_name": "SessionStart", "session_id": session, "source": source,
        "transcript_path": format!("/t/{session}.jsonl"),
    })
}

#[test]
fn answers_a_report_at_once_with_all_its_harness_says_to_it() {
    let f = fixture();
    let said = Reply::Now(HookOutput {
        exit_code: 2,
        stdout: "out".to_owned(),
        stderr: "err".to_owned(),
        carried: Vec::new(),
    });
    let hooks = &f.shared.hooks;
    let answered = runtime().block_on(hooks.reply(&f.shared, &f.agent, &said, None, None));
    let Ok(Answering::Now(reply)) = answered else {
        panic!("not answered at once: {answered:?}");
    };
    let expected = HookReply {
        exit_code: 2,
        stdout: "out".to_owned(),
        stderr: "err".to_owned(),
        offered: Vec::new(),
    };
    assert_eq!(reply, expected);
}

#[test]
fn records_what_the_agents_own_session_says_it_is_doing_and_not_another_sessions() {
    let f = fixture();
    let stop = |session: &str| json!({ "hook_event_name": "Stop", "session_id": session });
    f.hook("UserPromptSubmit", &prompt("session-1"), its_tui());
    f.hook("Stop", &stop("other"), its_tui());
    f.hook("UserPromptSubmit", &prompt("session-1"), its_tui());
    let values: Vec<Value> = f
        .of("agent.activity")
        .into_iter()
        .map(|a| json!([a["value"], a["source"], a["confidence"]]))
        .collect();
    assert_eq!(values, [json!(["working", "native", 1])]);
}

/// A hook client orphaned out of the agent's pane, still in its session, handed to a subreaper,
/// pid 700, beneath a Codex app-server, pid 900, that runs above the whole terminal in a session of
/// its own: the agent's, not a Codex tool call that names no thread.
#[test]
fn takes_a_hook_orphaned_under_an_app_server_above_the_terminal_for_the_agents() {
    let f = fixture();
    let pid = |raw| Pid::from_raw(raw).unwrap();
    let orphan = PeerRead::Read(Peer {
        session: Some(pid(ROOT)),
        codex_server: Some(pid(900)),
        codex_server_session: Some(pid(900)),
        ..peer_on(&[(700, "bazhen-capped"), (900, "codex"), (1, "")])
    });
    f.hook("UserPromptSubmit", &prompt("session-1"), orphan);
    assert_eq!(f.of("agent.activity").len(), 1);
}

impl Fixture {
    /// What the agent was recorded doing since its launch: value, source, confidence, detail.
    fn doing(&self) -> Vec<Value> {
        self.of("agent.activity")
            .into_iter()
            .map(|a| json!([a["value"], a["source"], a["confidence"], a["detail"]]))
            .collect()
    }
}

/// What the daemon records of an agent it started under.
fn restart_mark() -> Value {
    json!(["unknown", "heuristic", 1, RESTARTED])
}

#[test]
fn marks_each_agent_running_or_starting_on_a_harness_whose_hooks_report_as_the_daemon_restarted() {
    use crate::testing::stub_harness::{StubHarness, pull};
    let marked = |state: &'static str, harnesses: Harnesses| {
        let f = fixture();
        f.set_state(state);
        runtime()
            .block_on(f.shared.hooks.restarted(&f.shared.store, &harnesses))
            .unwrap();
        f.doing()
    };
    let by_channel = StubHarness::new(bazhen_harness::Capabilities {
        activity: bazhen_harness::ActivitySource::Channel,
        ..pull()
    })
    .served_as(HarnessId::ClaudeCode);
    let mark = vec![restart_mark()];
    assert_eq!(
        [
            marked("running", production_for_test()),
            marked("starting", production_for_test()),
            marked("unknown", production_for_test()),
            marked("running", by_channel),
            marked("running", Harnesses::new(Vec::new())),
        ],
        [mark.clone(), mark, vec![], vec![], vec![]]
    );
}

#[test]
fn marks_an_agent_idle_as_the_daemon_restarted_only_where_it_last_said_so_itself() {
    let last_mark = |said: &[Value], restarts: usize| {
        let f = fixture();
        for body in said {
            let kind = body["hook_event_name"].as_str().unwrap();
            f.hook(kind, body, its_tui());
        }
        for _ in 0..restarts {
            runtime()
                .block_on(
                    f.shared
                        .hooks
                        .restarted(&f.shared.store, &production_for_test()),
                )
                .unwrap();
        }
        f.doing().pop()
    };
    let (working, ended) = (prompt("session-1"), stop_in("session-1"));
    let idle = json!(["idle", "heuristic", 1, RESTARTED]);
    assert_eq!(
        [
            last_mark(&[working.clone(), ended.clone()], 1),
            last_mark(&[working.clone(), ended.clone()], 2),
            last_mark(&[working.clone(), ended, working], 1),
        ],
        [Some(idle.clone()), Some(idle), Some(restart_mark())]
    );
}

/// A subagent's hook in the agent's session.
fn subagent_in(session: &str, event: &str) -> Value {
    json!({ "hook_event_name": event, "session_id": session, "agent_id": "s-1" })
}

#[test]
fn keeps_what_the_restart_marked_an_agent_through_a_subagents_end_and_a_second_restart() {
    let after = |said: &[Value], events: &[&str]| {
        let f = fixture();
        let restart = || {
            let harnesses = production_for_test();
            runtime()
                .block_on(f.shared.hooks.restarted(&f.shared.store, &harnesses))
                .unwrap();
            f.doing().pop()
        };
        for body in said {
            let kind = body["hook_event_name"].as_str().unwrap();
            f.hook(kind, body, its_tui());
        }
        restart();
        for event in events {
            f.hook(event, &subagent_in("session-1", event), its_tui());
        }
        (f.doing().pop(), restart())
    };
    let (working, ended) = (prompt("session-1"), stop_in("session-1"));
    let idle = Some(json!(["idle", "heuristic", 1, RESTARTED]));
    let unknown = Some(restart_mark());
    let turn = [working.clone(), ended];
    assert_eq!(
        [
            after(&turn, &["SubagentStop"]),
            after(&turn, &["SubagentStart", "SubagentStop"]),
            after(&[working], &["SubagentStart", "SubagentStop"]),
        ],
        [
            (idle.clone(), idle.clone()),
            (idle.clone(), idle),
            (unknown.clone(), unknown),
        ]
    );
}

#[test]
fn takes_a_waiters_word_again_once_the_agent_the_daemon_restarted_under_is_replaced() {
    let f = fixture();
    let harnesses = production_for_test();
    runtime()
        .block_on(f.shared.hooks.restarted(&f.shared.store, &harnesses))
        .unwrap();
    f.wait(&stop_in("session-1"), its_tui());
    let passed_over = f.doing();
    let mut waiting = f.shared.hooks.waiter(&f.agent);
    runtime().block_on(replaced(&f.shared, &f.agent));
    let answered = (
        waiting.try_answered(),
        f.shared.hooks.waiters.holds(&f.agent),
    );
    f.wait(&stop_in("session-1"), its_tui());
    let idle = json!(["idle", "native", 1, null]);
    assert_eq!(
        (passed_over, answered, f.doing()),
        (
            vec![restart_mark()],
            (Some(quiet()), false),
            vec![restart_mark(), idle]
        )
    );
}

#[test]
fn answers_the_old_waiter_quiet_and_holds_the_new_one_when_the_agents_session_starts_over() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (start, peer) = (f.session_started("session-1"), peer_on(&[(ROOT, "claude")]));
    let (old, held) = runtime().block_on(async {
        let mut old = hooks.waiter(&agent);
        let ingested = hooks.ingest(&f.shared, &agent, &start, Some(&peer)).await;
        let held = matches!(ingested, Ok(Answering::Held(_))) && hooks.holds_waiter(&agent);
        (old.try_answered(), held)
    });
    assert_eq!((old, held), (Some(quiet()), true));
}

#[test]
fn answers_the_old_waiter_quiet_and_fails_a_session_start_whose_transcript_cant_be_recorded() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (start, peer) = (f.session_started("session-1"), peer_on(&[(ROOT, "claude")]));
    let (failed, old, held) = runtime().block_on(async {
        let mut old = hooks.waiter(&agent);
        crate::testing::failing_appends(&f.shared.store, "agent.transcript_recorded").await;
        let ingested = hooks.ingest(&f.shared, &agent, &start, Some(&peer)).await;
        (
            ingested.err(),
            old.try_answered(),
            hooks.holds_waiter(&agent),
        )
    });
    assert_eq!(
        (failed, old, held),
        (
            Some("an append this test fails".to_owned()),
            Some(quiet()),
            false
        )
    );
}

#[test]
fn moves_the_agent_to_a_session_its_own_tui_started_and_records_its_transcript() {
    let f = fixture();
    f.wait(&session_start("session-3", "clear"), nested_tui());
    f.wait(&session_start("session-2", "clear"), its_tui());
    assert_eq!(
        (
            f.of("agent.external_ref_updated"),
            f.of("agent.transcript_recorded")
        ),
        (
            vec![json!({ "externalRef": {
                "environmentId": f.of_env(), "kind": "claude-session", "id": "session-2" } })],
            vec![json!({ "sessionId": "session-2", "path": "/t/session-2.jsonl" })]
        )
    );
}

impl Fixture {
    fn of_env(&self) -> Value {
        let reader = self.shared.store.reader().unwrap();
        let binding = reader.reads().agent_binding(self.agent.as_str()).unwrap();
        json!(binding.unwrap().environment)
    }
}

#[test]
fn records_a_compaction_of_the_agents_session_with_the_hook_that_reported_it() {
    let f = fixture();
    f.wait(&session_start("session-1", "compact"), its_tui());
    f.wait(&session_start("session-1", "compact"), its_tui());
    assert_eq!(
        f.of("agent.compacted"),
        [json!({ "sign": "claude_hook", "hook": { "sessionId": "session-1", "pid": 77 } })]
    );
}

/// A response's status, its framing headers and its body.
fn reply_of(response: Response) -> (u16, Vec<String>, Vec<u8>) {
    let status = response.status().as_u16();
    let headers = [
        "content-type",
        "bazhen-exit-code",
        "bazhen-offered",
        "bazhen-stdout-bytes",
    ]
    .map(|name| {
        let value = response.headers().get(name);
        value.map_or("-".to_owned(), |v| v.to_str().unwrap().to_owned())
    })
    .to_vec();
    let body = runtime().block_on(axum::body::to_bytes(response.into_body(), 1 << 20));
    (status, headers, body.unwrap().to_vec())
}

#[test]
fn answers_quiet_a_hook_of_another_major_and_tells_a_late_caller_to_try_again() {
    let f = fixture();
    let quiet = (
        200,
        vec![
            HOOK_REPLY_TYPE.to_owned(),
            "0".to_owned(),
            String::new(),
            "0".to_owned(),
        ],
        Vec::new(),
    );
    assert_eq!(
        [
            reply_of(f.post("2.0", "UserPromptSubmit", &prompt("session-1"), its_tui())),
            reply_of(f.post("1.9", "UserPromptSubmit", &prompt("other"), its_tui())),
        ],
        [quiet.clone(), quiet]
    );
    let late = f.hook("wait", &prompt("session-1"), PeerRead::Late);
    let retry = late.headers().get("retry-after").cloned();
    let (status, ..) = reply_of(late);
    assert_eq!(
        (status, retry, f.of("agent.activity")),
        (503, Some(axum::http::HeaderValue::from_static("1")), vec![])
    );
}

impl Fixture {
    /// Posts an ack of no offers, as the agent `said`, whose caller the daemon read as `peer`.
    fn ack(&self, said: &str, peer: PeerRead) -> Response {
        let body = json!({ "agentId": said, "offered": [] });
        let ack = edge::<HookAck>(body.to_string().as_bytes()).unwrap();
        runtime().block_on(acked(&self.shared, &ack, None, Some(peer)))
    }
}

/// A response's status, its `retry-after` and its body as text.
fn ack_reply_of(response: Response) -> (u16, Option<String>, String) {
    let status = response.status().as_u16();
    let retry = response
        .headers()
        .get("retry-after")
        .map(|value| value.to_str().unwrap().to_owned());
    let body = runtime().block_on(axum::body::to_bytes(response.into_body(), 1 << 20));
    (
        status,
        retry,
        String::from_utf8(body.unwrap().to_vec()).unwrap(),
    )
}

#[test]
fn tells_an_acking_client_to_try_again_when_its_caller_was_read_late_or_changed() {
    let f = fixture();
    let said = f.agent.as_str();
    let late = ack_reply_of(f.ack(said, PeerRead::Late));
    let changed = ack_reply_of(f.ack(said, PeerRead::Retry("its process changed".to_owned())));
    let asked = [
        bazhen_access::identity::LATE_REASON,
        bazhen_access::identity::RACED_REASON,
    ]
    .map(|why| {
        let body = json!({ "error": "unavailable", "message": why });
        (503, Some("1".to_owned()), body.to_string())
    });
    assert_eq!([late, changed], asked);
}

#[test]
fn answers_an_ack_with_nothing_unless_its_caller_was_read_late() {
    let f = fixture();
    let said = f.agent.as_str();
    let nothing = (200, None, "{}".to_owned());
    let router = |body: &str| {
        use tower::ServiceExt as _;
        let request = axum::http::Request::post("/v1/hooks/ack")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_owned()))
            .unwrap();
        let router = crate::routes::socket_router(f.shared.clone());
        ack_reply_of(runtime().block_on(router.oneshot(request)).unwrap())
    };
    assert_eq!(
        [
            // Its own TUI's, which the agent is identified by.
            ack_reply_of(f.ack(said, its_tui())),
            // Another process than the agent's, refused.
            ack_reply_of(f.ack(said, caller(&[(6000, "claude")]))),
            // One no reading could be made of.
            ack_reply_of(f.ack(said, PeerRead::Unread("no reading".to_owned()))),
            // An agent that doesn't exist.
            ack_reply_of(f.ack("agent_0190a1b2c3d47abc8def0123456789a9", its_tui())),
            // A body that isn't an ack, which is answered before anyone is identified.
            router("not json"),
            router(r#"{"offered":[]}"#),
        ],
        std::array::from_fn(|_| nothing.clone())
    );
}

#[test]
fn frames_a_reply_as_the_hook_client_reads_it() {
    let reply = HookReply {
        exit_code: 2,
        stdout: "é\n".to_owned(),
        stderr: "no".to_owned(),
        offered: [
            "msg_0190000000007000800000000000000a-1",
            "msg_0190000000007000800000000000000b-2",
        ]
        .map(|token| OfferToken::parse(token).unwrap())
        .to_vec(),
    };
    assert_eq!(
        reply_of(framed(&reply)),
        (
            200,
            vec![
                HOOK_REPLY_TYPE.to_owned(),
                "2".to_owned(),
                "msg_0190000000007000800000000000000a-1,msg_0190000000007000800000000000000b-2"
                    .to_owned(),
                "3".to_owned()
            ],
            "é\nno".as_bytes().to_vec()
        )
    );
}

#[test]
fn takes_only_a_version_whose_major_is_this_ones_as_text() {
    assert_eq!(
        ["1.0", "1.7", "01.0", "2.0", "0.9", "99999999999999999999.0"].map(compatible),
        [true, true, false, false, false, false]
    );
}

impl Fixture {
    /// The token the agent's process reads from its token file.
    fn token(&self) -> String {
        let dir = self.dir.path().join("run/agents");
        let mut files = std::fs::read_dir(dir).unwrap();
        let file = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none(), "the agent has more than one token");
        std::fs::read_to_string(file).unwrap()
    }
}

/// A hook past axum's default body limit, as the agent's token alone presents it: the hook
/// routes have no limit, and what the agent did is recorded.
#[test]
fn ingests_a_hook_past_axums_default_body_limit_as_the_typescript_daemon_does() {
    use tower::ServiceExt as _;
    let f = fixture();
    let token = f.token();
    // A `PostToolUse` for an edit carries the whole file it wrote.
    let file = "x".repeat(3 << 20);
    let payload = json!({
        "hook_event_name": "PostToolUse", "session_id": "session-1", "tool_use_id": "toolu_1",
        "prompt_id": "prompt-1", "tool_name": "Write", "tool_input": { "content": file },
        "tool_response": { "type": "create" },
    });
    let post = |path: &str, body: &Value| {
        let request = axum::http::Request::post(path)
            .header("content-type", "application/json")
            .header("bazhen-agent-token", &token)
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let router = crate::routes::socket_router(f.shared.clone());
        runtime().block_on(router.oneshot(request)).unwrap()
    };
    let body = json!({
        "protocolVersion": HOOK_PROTOCOL_VERSION, "agentId": f.agent.as_str(),
        "event": "PostToolUse", "pid": 77, "ppid": ROOT, "payload": payload,
    });
    let hooked = post("/v1/hooks", &body);
    assert_eq!(
        (reply_of(hooked).0, f.doing()),
        (200, vec![json!(["working", "native", 1, null])])
    );
}

#[test]
fn logs_a_hook_request_it_cant_read_by_its_field_where_and_its_size_never_a_value_it_held() {
    use tower::ServiceExt as _;
    let said = crate::testing::Said::default();
    let _logging = said.logging();
    let f = fixture();
    let head = format!(
        r#"{{"protocolVersion":"{HOOK_PROTOCOL_VERSION}","agentId":"{}","event":"UserPromptSubmit","#,
        f.agent.as_str()
    );
    let typed = format!(r#"{head}"pid":"s3cret","ppid":1,"payload":{{"prompt":"s3cret"}}}}"#);
    let unsafe_pid = format!(r#"{head}"pid":{},"ppid":1,"payload":{{}}}}"#, 1_u64 << 60);
    let column = typed.find(r#""pid":"s3cret""#).unwrap() + r#""pid":"s3cret""#.len();
    for body in [&typed, &unsafe_pid, &"[]".to_owned()] {
        let request = axum::http::Request::post("/v1/hooks")
            .header("content-type", "application/json")
            .header("bazhen-agent-token", f.token())
            .body(axum::body::Body::from(body.clone()))
            .unwrap();
        let router = crate::routes::socket_router(f.shared.clone());
        let hooked = runtime().block_on(router.oneshot(request)).unwrap();
        assert_eq!(hooked.status(), 200);
    }
    let logged = said.text();
    assert!(!logged.contains("s3cret"), "{logged}");
    let told = [
        format!(
            "field pid: a value it can't read, at line 1 column {column} ({} bytes)",
            typed.len()
        ),
        format!("pid is a safe integer ({} bytes)", unsafe_pid.len()),
        "the body is not a JSON object (2 bytes)".to_owned(),
    ]
    .map(|why| said.times(&format!("dropped a hook request it can't read: {why}")));
    assert_eq!(told, [1, 1, 1], "{logged}");
}

/// An ack of no offers changes nothing a test can read, so this proves only that its body is
/// taken and answered, not that it is acted on.
#[test]
fn answers_an_ack_past_axums_default_body_limit() {
    use tower::ServiceExt as _;
    let f = fixture();
    let ack = json!({ "agentId": f.agent.as_str(), "offered": [], "pad": "x".repeat(3 << 20) });
    let request = axum::http::Request::post("/v1/hooks/ack")
        .header("content-type", "application/json")
        .header("bazhen-agent-token", f.token())
        .body(axum::body::Body::from(ack.to_string()))
        .unwrap();
    let router = crate::routes::socket_router(f.shared.clone());
    let acked = runtime().block_on(router.oneshot(request)).unwrap();
    assert_eq!(ack_reply_of(acked), (200, None, "{}".to_owned()));
}

fn stop_in(session: &str) -> Value {
    json!({ "hook_event_name": "Stop", "session_id": session })
}

impl Fixture {
    /// Sets the agent's state as its row records it, as a close would.
    fn set_state(&self, state: &'static str) {
        let agent = self.agent.clone();
        runtime()
            .block_on(write(&self.shared.store, move |w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET state = ? WHERE id = ?",
                    (state, agent.as_str()),
                )?;
                Ok(())
            }))
            .unwrap();
    }
}

#[test]
fn records_the_harness_up_once_and_only_from_the_tui_its_terminal_started() {
    let f = fixture();
    f.hook("UserPromptSubmit", &prompt("session-1"), nested_tui());
    let nested = f.of("agent.ready").len();
    f.hook("UserPromptSubmit", &prompt("session-1"), its_tui());
    f.hook("UserPromptSubmit", &prompt("session-1"), its_tui());
    assert_eq!(
        (nested, f.of("agent.ready")),
        (0, vec![json!({ "sign": "claude_hook" })])
    );
}

#[test]
fn holds_the_waiter_of_the_agents_own_session_and_answers_a_closed_agents_at_once() {
    let f = fixture();
    let (own, other) = (
        f.wait(&stop_in("session-1"), its_tui()),
        f.wait(&stop_in("other"), its_tui()),
    );
    f.set_state("closed");
    let closed = f.wait(&stop_in("session-1"), its_tui());
    assert_eq!((own, other, closed), (true, false, false));
}

/// The fixture's daemon, served on a real socket through `accept::serve_on`, its caller read as
/// the agent's own TUI.
struct Served {
    f: Fixture,
    path: std::path::PathBuf,
    stop: tokio_util::sync::CancellationToken,
    tracker: TaskTracker,
    runtime: crate::testing::Runtime,
}

fn served() -> Served {
    let mut f = fixture();
    f.shared.peers = crate::peer::Peers::with(Duration::from_secs(5), |_, _| {
        Ok(peer_on(&[(ROOT, "claude")]))
    });
    let path = f.dir.path().join("hooks.sock");
    let stop = tokio_util::sync::CancellationToken::new();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map(crate::testing::Runtime::from)
        .unwrap();
    let router = crate::routes::socket_router(f.shared.clone());
    let listener = runtime.block_on(async { tokio::net::UnixListener::bind(&path).unwrap() });
    let tracker = TaskTracker::new();
    runtime.spawn(crate::accept::serve_on(
        listener,
        router,
        crate::accept::SOCKET,
        stop.clone(),
        tracker.clone(),
        || {},
    ));
    Served {
        f,
        path,
        stop,
        tracker,
        runtime,
    }
}

/// How long a proof waits for what it polls for.
const DEADLINE: Duration = Duration::from_secs(10);

/// How long a proof sleeps between checks of what it polls for, so that it doesn't spin a worker.
const POLL: Duration = Duration::from_millis(10);

impl Served {
    /// Opens a connection and sends a waiter's hook from the agent's own session on it.
    fn wait(&self) -> tokio::net::UnixStream {
        use tokio::io::AsyncWriteExt as _;
        let body = json!({
            "protocolVersion": HOOK_PROTOCOL_VERSION, "agentId": self.f.agent.as_str(),
            "event": "wait", "pid": 77, "ppid": ROOT, "payload": stop_in("session-1"),
        })
        .to_string();
        let request = format!(
            "POST /v1/hooks HTTP/1.1\r\nhost: x\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        self.runtime.block_on(async {
            let mut stream = tokio::net::UnixStream::connect(&self.path).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            stream
        })
    }

    /// Whether the agent holds a waiter by the deadline, or no longer holds one, as `held` asks.
    fn holds_by_deadline(&self, held: bool) -> bool {
        let waiters = Arc::clone(&self.f.shared.hooks);
        let agent = self.f.agent.clone();
        self.runtime.block_on(async move {
            tokio::time::timeout(DEADLINE, async {
                while waiters.waiters.holds(&agent) != held {
                    tokio::time::sleep(POLL).await;
                }
            })
            .await
            .is_ok()
        })
    }

    /// The head of the reply on `stream`, or none by the deadline.
    fn reply_head(&self, stream: &mut tokio::net::UnixStream) -> Option<String> {
        use tokio::io::AsyncReadExt as _;
        self.runtime.block_on(async {
            let mut sent = Vec::new();
            tokio::time::timeout(DEADLINE, async {
                while !sent.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut chunk = [0; 1024];
                    let read = stream.read(&mut chunk).await.unwrap();
                    if read == 0 {
                        break;
                    }
                    sent.extend_from_slice(chunk.get(..read).unwrap_or_default());
                }
            })
            .await
            .ok()
            .map(|()| String::from_utf8_lossy(&sent).into_owned())
        })
    }

    /// What the daemon sent on `stream` before it closed it, or none by the deadline.
    fn read_to_close(&self, stream: &mut tokio::net::UnixStream) -> Option<Vec<u8>> {
        use tokio::io::AsyncReadExt as _;
        self.runtime.block_on(async {
            let mut sent = Vec::new();
            tokio::time::timeout(DEADLINE, stream.read_to_end(&mut sent))
                .await
                .ok()
                .map(|read| {
                    read.unwrap();
                    sent
                })
        })
    }
}

#[test]
fn forgets_a_waiter_whose_client_closed_its_connection() {
    let s = served();
    let client = s.wait();
    let registered = s.holds_by_deadline(true);
    drop(client);
    assert_eq!((registered, s.holds_by_deadline(false)), (true, true));
}

#[test]
fn keeps_the_newer_waiter_when_the_older_it_answered_goes() {
    let s = served();
    let mut older = s.wait();
    let registered = s.holds_by_deadline(true);
    let _newer = s.wait();
    let head = s.reply_head(&mut older).unwrap_or_default();
    drop(older);
    assert_eq!(
        (
            registered,
            head.starts_with("HTTP/1.1 200"),
            head.contains("bazhen-exit-code: 0")
        ),
        (true, true, true)
    );
    // Answered, the older's handler has gone, its wait with it; the newer stays.
    assert!(s.f.shared.hooks.waiters.holds(&s.f.agent));
}

#[test]
fn drops_a_held_waiters_connection_unanswered_when_the_daemon_stops() {
    let s = served();
    let mut client = s.wait();
    let registered = s.holds_by_deadline(true);
    s.stop.cancel();
    let closed = s.read_to_close(&mut client);
    s.tracker.close();
    let drained = s.runtime.block_on(async {
        tokio::time::timeout(DEADLINE, s.tracker.wait())
            .await
            .is_ok()
    });
    assert_eq!(
        (registered, closed, drained),
        (true, Some(Vec::new()), true)
    );
}

#[test]
fn answers_the_waiter_a_hook_registers_after_the_close_it_read_the_agent_open_before() {
    let f = fixture();
    let (hooks, store, agent) = (&f.shared.hooks, &f.shared.store, f.agent.clone());
    let answered = runtime().block_on(async {
        // A hook has read the agent open, and holds its turn.
        let held = hooks.turn(&agent).await;
        let closing = agent.clone();
        write(store, move |w| {
            w.connection().execute(
                "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
                [closing.as_str()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        let mut closed = std::pin::pin!(hooks.closed(store, &agent));
        let ran = tokio::time::timeout(Duration::from_millis(50), &mut closed)
            .await
            .is_ok();
        // The hook registers its waiter, as it read the agent open, then gives up its turn.
        let mut waiting = hooks.waiters.wait(&agent);
        drop(held);
        if !ran {
            closed.await;
        }
        tokio::time::timeout(Duration::from_secs(2), waiting.answered())
            .await
            .ok()
    });
    assert_eq!(answered, Some(quiet()));
}

/// Polls `ingesting` until `n` of `agent`'s hooks wait on its start.
async fn until_on_start<F: Future + Unpin>(
    hooks: &Hooks,
    agent: &AgentId,
    n: usize,
    ingesting: &mut F,
) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while hooks.start_waits(agent) < Some(n) {
            tokio::select! {
                biased;
                _ = &mut *ingesting => panic!("the hook ended without waiting on the start"),
                () = tokio::time::sleep(Duration::from_millis(1)) => {}
            }
        }
    })
    .await
    .expect("the hook never waited on the agent's start");
}

/// Polls `ingesting` until it waits on `agent`'s turn beside the test's own hold.
async fn until_waiting<F: Future + Unpin>(hooks: &Hooks, agent: &AgentId, ingesting: &mut F) {
    until_at_turn(hooks, agent, 2, ingesting).await;
}

/// Polls `ingesting` until `n` claims hold or wait on `agent`'s turn.
pub(super) async fn until_at_turn<F: Future + Unpin>(
    hooks: &Hooks,
    agent: &AgentId,
    n: usize,
    ingesting: &mut F,
) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while hooks.turn_claims(agent) < Some(n) {
            tokio::select! {
                biased;
                _ = &mut *ingesting => panic!("the hook ended without waiting for the turn"),
                () = tokio::time::sleep(Duration::from_millis(1)) => {}
            }
        }
    })
    .await
    .expect("the hook never waited for the agent's turn");
}

#[test]
fn forgets_the_agents_turn_when_its_hook_fails_inside_it() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.request(
        HOOK_PROTOCOL_VERSION,
        "UserPromptSubmit",
        &prompt("session-1"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let failed = runtime().block_on(async {
        let held = hooks.turn(&agent).await;
        let mut ingesting = std::pin::pin!(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        until_waiting(hooks, &agent, &mut ingesting).await;
        // Read once it has the turn, the agent's binding can't be read.
        write(&f.shared.store, |w| {
            w.connection().execute(
                "ALTER TABLE agent_sessions RENAME TO agent_sessions_gone",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
        drop(held);
        ingesting.await.is_err()
    });
    assert_eq!((failed, hooks.turn_claims(&agent)), (true, None));
}

#[test]
fn forgets_the_agents_turn_when_a_hook_waiting_on_it_is_dropped() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.request(
        HOOK_PROTOCOL_VERSION,
        "UserPromptSubmit",
        &prompt("session-1"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    runtime().block_on(async {
        let held = hooks.turn(&agent).await;
        let mut ingesting = Box::pin(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        until_waiting(hooks, &agent, &mut ingesting).await;
        drop(held);
        // Its client gone, the hook is dropped before it takes the turn it was given.
        drop(ingesting);
    });
    assert_eq!(hooks.turn_claims(&agent), None);
}

impl Fixture {
    /// The agent's start is asked for, and is being recorded until [`Fixture::respawned`].
    async fn starting(&self) {
        self.respawn_asked().await;
        self.exec(self.terminal("exited")).await;
    }

    /// The agent's own TUI starting `session`.
    fn session_started(&self, session: &str) -> HookRequest {
        let payload = session_start(session, "clear");
        self.request(HOOK_PROTOCOL_VERSION, "wait", &payload)
    }

    /// The session the agent is on.
    fn session(&self) -> Option<String> {
        let reader = self.shared.store.reader().unwrap();
        let binding = reader.reads().agent_binding(self.agent.as_str()).unwrap();
        binding
            .and_then(|binding| binding.session)
            .map(|session| session.id)
    }
}

#[test]
fn keeps_the_agent_on_the_session_its_tui_started_last_when_an_earlier_start_is_taken_after_it() {
    let f = fixture_waiting(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (first, second) = (
        f.session_started("session-2"),
        f.session_started("session-3"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let ingested = runtime().block_on(async {
        f.starting().await;
        let mut first = std::pin::pin!(hooks.ingest(&f.shared, &agent, &first, Some(&peer)));
        let mut second = std::pin::pin!(hooks.ingest(&f.shared, &agent, &second, Some(&peer)));
        until_on_start(hooks, &agent, 1, &mut first).await;
        until_on_start(hooks, &agent, 2, &mut second).await;
        f.respawned().await;
        // Both wake once the start is recorded, and the later is taken first.
        let second = second.await;
        (first.await.is_ok(), second.is_ok())
    });
    let moved: Vec<Value> = f
        .of("agent.external_ref_updated")
        .into_iter()
        .map(|updated| updated["externalRef"]["id"].clone())
        .collect();
    assert_eq!(
        (ingested, moved, f.session()),
        (
            (false, true),
            vec![json!("session-3")],
            Some("session-3".to_owned())
        )
    );
}

#[test]
fn moves_the_agent_back_to_the_session_its_tui_resumed_after_an_earlier_start_moved_it_away() {
    let f = fixture_waiting(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (away, back) = (
        f.session_started("session-2"),
        f.session_started("session-1"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let ingested = runtime().block_on(async {
        let held = hooks.turn(&agent).await;
        let mut away = std::pin::pin!(hooks.ingest(&f.shared, &agent, &away, Some(&peer)));
        until_at_turn(hooks, &agent, 2, &mut away).await;
        // The agent is on session-1 when the resume is read, so nothing but its turn holds it.
        let mut back = std::pin::pin!(hooks.ingest(&f.shared, &agent, &back, Some(&peer)));
        until_at_turn(hooks, &agent, 3, &mut back).await;
        drop(held);
        let away = away.await;
        (away.is_ok(), back.await.is_ok())
    });
    let moved: Vec<Value> = f
        .of("agent.external_ref_updated")
        .into_iter()
        .map(|updated| updated["externalRef"]["id"].clone())
        .collect();
    assert_eq!(
        (ingested, moved, f.session()),
        (
            (true, true),
            vec![json!("session-2"), json!("session-1")],
            Some("session-1".to_owned())
        )
    );
}

#[test]
fn keeps_the_agent_on_the_session_its_tui_resumed_while_an_earlier_start_waits_on_its_start() {
    let f = fixture_waiting(DEADLINE * 60);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (away, back) = (
        f.session_started("session-2"),
        f.session_started("session-1"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let ingested = runtime().block_on(async {
        f.starting().await;
        let mut away = std::pin::pin!(hooks.ingest(&f.shared, &agent, &away, Some(&peer)));
        until_on_start(hooks, &agent, 1, &mut away).await;
        // The resume of the session the agent is on is taken while the start is still pending.
        let back = hooks.ingest(&f.shared, &agent, &back, Some(&peer));
        let back = tokio::time::timeout(DEADLINE, back).await;
        f.respawned().await;
        let away = away.await;
        (away.is_ok(), back.is_ok_and(|back| back.is_ok()))
    });
    let moved = f.of("agent.external_ref_updated");
    assert_eq!(
        (ingested, moved, f.session()),
        ((false, true), vec![], Some("session-1".to_owned()))
    );
}

#[test]
fn takes_another_hook_of_the_agent_while_a_session_start_waits_on_its_start() {
    let f = fixture_waiting(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let start = f.session_started("session-2");
    let tool = json!({
        "hook_event_name": "PreToolUse", "session_id": "session-1", "tool_use_id": "toolu_1",
        "tool_name": "Bash", "tool_input": { "command": "ls" },
    });
    let tool = f.request(HOOK_PROTOCOL_VERSION, "PreToolUse", &tool);
    let peer = peer_on(&[(ROOT, "claude")]);
    let taken = runtime().block_on(async {
        f.starting().await;
        let mut starting = std::pin::pin!(hooks.ingest(&f.shared, &agent, &start, Some(&peer)));
        until_on_start(hooks, &agent, 1, &mut starting).await;
        let using = hooks.ingest(&f.shared, &agent, &tool, Some(&peer));
        tokio::select! {
            biased;
            used = using => used.is_ok(),
            _ = &mut starting => false,
        }
    });
    let working = json!(["working", "native", 1, null]);
    assert_eq!((taken, f.doing()), (true, vec![working]));
}

/// A launch whose create the fake runtime holds until the test lets it go: the launch is
/// recorded, and its start, which binds the agent to its session, isn't yet.
struct Launching {
    rt: crate::testing::Runtime,
    held: crate::terminals::fake::Held,
    launch: tokio::task::JoinHandle<Result<LaunchAgentResponse, crate::agents::AgentError>>,
    f: Fixture,
    /// The runtime the launch creates its terminal on.
    fake: Fake,
}

/// The fixture's launch, held at its create, its hooks waiting at most `start_wait` on a start.
fn launching(start_wait: Duration) -> Launching {
    let held = crate::terminals::fake::Held::shut();
    let fake = Fake::default();
    fake.set(|state| state.hold_creates = Some(held.clone()));
    let (shared, agents, dir, thread) = unlaunched(start_wait, fake.clone(), None);
    let rt = runtime();
    let launch = rt.spawn(async move { agents.launch(&launch()).await });
    let agent = rt.block_on(async {
        held.reached().await;
        let reader = shared.store.reader().unwrap();
        let agents = reader.reads().recoverable_agents().unwrap();
        agents.last().unwrap().agent_id.clone()
    });
    let f = Fixture {
        shared,
        agent,
        fake: fake.clone(),
        dir,
        thread: Some(thread),
    };
    Launching {
        rt,
        held,
        launch,
        f,
        fake,
    }
}

/// Polls `ingesting` until it waits on `agent`'s start, or ends: what it ended with, if it did.
async fn until_on_start_or_taken<F: Future + Unpin>(
    hooks: &Hooks,
    agent: &AgentId,
    ingesting: &mut F,
) -> Option<F::Output> {
    tokio::time::timeout(DEADLINE, async {
        loop {
            if hooks.start_waits(agent) >= Some(1) {
                return None;
            }
            tokio::select! {
                biased;
                ingested = &mut *ingesting => return Some(ingested),
                () = tokio::time::sleep(POLL) => {}
            }
        }
    })
    .await
    .expect("the hook was neither taken nor waiting on the start by the deadline")
}

#[test]
fn makes_a_first_launch_ready_on_a_prompt_its_tui_gave_before_the_launch_recorded_its_start() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.request(
        HOOK_PROTOCOL_VERSION,
        "UserPromptSubmit",
        &prompt("session-1"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let (waited, ingested) = rt.block_on(async {
        let mut ingesting = std::pin::pin!(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        let early = until_on_start_or_taken(hooks, &agent, &mut ingesting).await;
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        let waited = early.is_none();
        let ingested = match early {
            Some(ingested) => ingested,
            None => ingesting.await,
        };
        (waited, ingested.is_ok())
    });
    assert_eq!(
        (waited, ingested, f.of("agent.ready")),
        (true, true, vec![json!({ "sign": "claude_hook" })])
    );
}

/// The token of each start of the fixture's one agent.
fn tokens_of(f: &Fixture) -> Vec<String> {
    std::fs::read_dir(f.dir.path().join("run/agents"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "token"))
        .map(|path| std::fs::read_to_string(path).unwrap().trim().to_owned())
        .collect()
}

/// The token the fixture's one agent was started with.
fn token_of(f: &Fixture) -> String {
    tokens_of(f).pop().unwrap()
}

/// How the waiter of the TUI's start of `session-1` is answered: see [`answered`].
async fn waiter_answered(f: &Fixture, token: &str) -> Option<u16> {
    answered(f, token, 77, &session_start("session-1", "startup")).await
}

/// How a waiter its TUI runs as the process `pid` is answered, presenting `token` as the hook
/// client does: its status, or none once it is held.
async fn answered(f: &Fixture, token: &str, pid: i64, payload: &Value) -> Option<u16> {
    let mut hook = f.request(HOOK_PROTOCOL_VERSION, "wait", payload);
    hook.pid = pid;
    let mut answered = std::pin::pin!(taken(
        &f.shared,
        hook,
        Some(token.to_owned()),
        Some(its_tui()),
        Connection::default(),
        Instant::now(),
    ));
    tokio::time::timeout(DEADLINE, async {
        loop {
            tokio::select! {
                biased;
                reply = &mut answered => return Some(reply.status().as_u16()),
                () = tokio::time::sleep(POLL) => {}
            }
            if f.shared.hooks.holds_waiter(&f.agent) {
                return None;
            }
        }
    })
    .await
    .expect("the waiter was neither answered nor held by the deadline")
}

#[test]
fn asks_a_waiter_again_while_its_launch_is_unrecorded_and_holds_it_once_it_is_recorded() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(Duration::from_millis(50));
    let token = token_of(&f);
    let answers = rt.block_on(async {
        let first = waiter_answered(&f, &token).await;
        let still = waiter_answered(&f, &token).await;
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        (first, still, waiter_answered(&f, &token).await)
    });
    assert_eq!(
        (answers, f.of("agent.ready")),
        (
            (Some(503), Some(503), None),
            vec![json!({ "sign": "claude_hook" })]
        )
    );
}

#[test]
fn keeps_the_agent_on_the_session_its_tui_cleared_to_while_a_waiter_was_to_ask_again() {
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(Duration::from_millis(50));
    let token = token_of(&f);
    let answers = rt.block_on(async {
        let early = waiter_answered(&f, &token).await;
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        // Its first waiter is yet to ask again as the TUI goes on to another session.
        let cleared = answered(&f, &token, 78, &session_start("session-2", "clear")).await;
        (early, cleared, waiter_answered(&f, &token).await)
    });
    assert_eq!(
        (answers, f.session()),
        ((Some(503), None, Some(200)), Some("session-2".to_owned()))
    );
}

#[test]
fn forgets_a_waiter_that_was_to_ask_again_once_its_agent_has_closed() {
    let Launching { rt, f, .. } = launching(Duration::from_millis(50));
    let token = token_of(&f);
    let hooks = &f.shared.hooks;
    let early = rt.block_on(waiter_answered(&f, &token));
    let kept = hooks.turn_claims(&f.agent);
    hooks.forget_asks(&f.agent);
    assert_eq!(
        (early, kept, hooks.turn_claims(&f.agent)),
        (Some(503), Some(0), None)
    );
}

#[test]
fn has_a_hook_ask_again_only_while_the_agent_starts_or_once_it_is_on_the_hooks_session() {
    use super::binding::tests::{binding, origin};
    let from = origin(Some("s-1"));
    let of = |state, terminal, session| {
        let read = unowned(Some(&binding(state, Some(terminal), session)), &from);
        (read.why, read.unbound, read.unrecorded)
    };
    let not_its = || "session \"s-1\" isn't the agent's".to_owned();
    assert_eq!(
        [
            of("running", "running", Some("s-1")),
            of("running", "running", Some("s-2")),
            of("starting", "starting", Some("s-2")),
            of("starting", "starting", None),
            of("running", "running", None),
        ],
        [
            (not_its(), false, true),
            (not_its(), false, false),
            (not_its(), false, true),
            (UNBOUND.to_owned(), true, true),
            (UNBOUND.to_owned(), true, false),
        ]
    );
}

#[test]
fn asks_the_waiter_of_a_fresh_relaunch_again_until_it_is_recorded() {
    let Launching {
        rt,
        held,
        launch,
        f,
        fake,
    } = launching(Duration::from_millis(50));
    let answers = rt.block_on(async {
        held.go.add_permits(1);
        let launched = launch.await.unwrap().unwrap();
        let before = tokens_of(&f);
        // Lost on another session than the one its relaunch starts.
        let agent = f.agent.clone();
        write(&f.shared.store, move |w| {
            w.bind_session(&agent, ExternalRefKind::ClaudeSession, "session-0")?;
            w.append(&NewEvent::Agent {
                agent,
                actor: "system".to_owned(),
                change: AgentChange::Lost,
            })
        })
        .await
        .unwrap();
        fake.gone(launched.terminal_id.unwrap().as_str());
        let gate = crate::terminals::fake::Held::shut();
        fake.set(|state| state.hold_creates = Some(gate.clone()));
        let (agents, id) = (f.shared.agents.clone().unwrap(), f.agent.clone());
        let relaunch = TaskTracker::new().spawn(async move {
            let req = RelaunchAgentRequest {
                idempotency_key: "r-1".to_owned(),
                generation: 0,
                fresh: Some(true),
                launcher_digest: None,
            };
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(std::future::ready(())) };
            agents.relaunch(id.as_str(), &req, None, replaced).await
        });
        gate.reached().await;
        let mut minted = tokens_of(&f);
        minted.retain(|token| !before.contains(token));
        let token = minted.pop().unwrap();
        let early = waiter_answered(&f, &token).await;
        gate.go.add_permits(1);
        relaunch.await.unwrap().unwrap();
        (early, waiter_answered(&f, &token).await)
    });
    assert_eq!(
        (answers, f.session()),
        ((Some(503), None), Some("session-1".to_owned()))
    );
}

#[test]
fn ends_a_waiter_once_its_launch_has_failed() {
    let Launching {
        rt,
        held,
        launch,
        f,
        fake,
    } = launching(Duration::from_millis(50));
    let token = token_of(&f);
    let answers = rt.block_on(async {
        let pending = waiter_answered(&f, &token).await;
        fake.set(|state| {
            state.creates_refused = Some(crate::terminals::TerminalError::ProcessState(
                "refused".to_owned(),
            ));
        });
        held.go.add_permits(1);
        let _ = launch.await.unwrap();
        (pending, waiter_answered(&f, &token).await)
    });
    assert_eq!(
        (answers, f.of("agent.failed").len()),
        ((Some(503), Some(200)), 1)
    );
}

#[test]
fn logs_a_prompt_its_tui_gave_that_an_agent_on_no_session_refused_and_none_from_another_session() {
    let said = crate::testing::Said::default();
    let _logging = said.logging();
    let Launching { rt, launch, f, .. } = launching(Duration::from_millis(50));
    let peer = peer_on(&[(ROOT, "claude")]);
    let prompted = |f: &Fixture, session: &str| {
        let hook = f.request(HOOK_PROTOCOL_VERSION, "UserPromptSubmit", &prompt(session));
        rt.block_on(
            f.shared
                .hooks
                .ingest(&f.shared, &f.agent, &hook, Some(&peer)),
        )
        .is_ok()
    };
    // Its start never recorded, the prompt waits it out and can't speak for the agent.
    let unbound = prompted(&f, "session-1");
    let logged = said.times("dropped the \"UserPromptSubmit\" hook");
    let bound = fixture();
    let nested = prompted(&bound, "session-9");
    assert_eq!(
        (unbound, nested, logged, said.times("dropped the")),
        (true, true, 1, 1),
        "{}",
        said.text()
    );
    // The launch, still held at its create, ends before the fixture closes its writer.
    launch.abort();
    assert!(rt.block_on(launch).is_err_and(|e| e.is_cancelled()));
}

#[test]
fn refuses_a_prompt_from_another_session_that_waited_on_the_start_once_the_agent_is_on_its_own() {
    let said = crate::testing::Said::default();
    let _logging = said.logging();
    let Launching {
        rt,
        held,
        launch,
        f,
        ..
    } = launching(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.request(
        HOOK_PROTOCOL_VERSION,
        "UserPromptSubmit",
        &prompt("session-9"),
    );
    let peer = peer_on(&[(ROOT, "claude")]);
    let (waited, ingested) = rt.block_on(async {
        let mut ingesting = std::pin::pin!(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        let early = until_on_start_or_taken(hooks, &agent, &mut ingesting).await;
        // The start binds the agent to its own session, session-1.
        held.go.add_permits(1);
        launch.await.unwrap().unwrap();
        let waited = early.is_none();
        let ingested = match early {
            Some(ingested) => ingested,
            None => ingesting.await,
        };
        (waited, ingested.is_ok())
    });
    assert_eq!(
        (
            waited,
            ingested,
            f.of("agent.ready"),
            said.times("dropped the")
        ),
        (true, true, vec![], 0),
        "{}",
        said.text()
    );
}

#[test]
fn stops_waiting_on_a_start_before_the_hook_s_client_gives_up_on_it() {
    let Launching { rt, launch, f, .. } = launching(START_WAIT);
    let fold = json!({
        "hook_event_name": "PostToolUse", "session_id": "session-1", "tool_use_id": "toolu_1",
        "prompt_id": "prompt-1", "tool_name": "Bash", "tool_input": { "command": "ls" },
        "tool_response": { "stdout": "" },
    });
    let fold = f.request(HOOK_PROTOCOL_VERSION, "PostToolUse", &fold);
    let peer = peer_on(&[(ROOT, "claude")]);
    let began = std::time::Instant::now();
    let ingested = rt.block_on(
        f.shared
            .hooks
            .ingest(&f.shared, &f.agent, &fold, Some(&peer)),
    );
    let took = began.elapsed();
    launch.abort();
    assert!(rt.block_on(launch).is_err_and(|e| e.is_cancelled()));
    // Claude Code's harness bounds a fold's wait at 1 s, a second short of bazhen-hook's 2 s:
    // its client is still there to be refused, which the caller logs.
    assert_eq!(
        (
            took >= Duration::from_secs(1),
            took < DEADLINE,
            ingested.err().as_deref(),
        ),
        (true, true, Some(UNBOUND)),
        "took {took:?}"
    );
}

#[test]
fn forgets_the_agent_once_a_hook_waiting_on_its_start_fails() {
    let f = fixture_waiting(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.session_started("session-2");
    let peer = peer_on(&[(ROOT, "claude")]);
    let (kept, failed) = runtime().block_on(async {
        f.starting().await;
        let mut ingesting = std::pin::pin!(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        until_on_start(hooks, &agent, 1, &mut ingesting).await;
        let kept = hooks.turn_claims(&agent);
        let gone = "ALTER TABLE agent_sessions RENAME TO agent_sessions_gone;";
        f.exec(gone.to_owned()).await;
        f.exec(readiness::raw(
            agent.as_str(),
            "agent.respawned",
            &readiness::now(),
        ))
        .await;
        (kept, ingesting.await.is_err())
    });
    assert_eq!(
        (kept, failed, hooks.turn_claims(&agent)),
        (Some(0), true, None)
    );
}

#[test]
fn forgets_the_agent_once_a_hook_waiting_on_its_start_is_dropped() {
    let f = fixture_waiting(DEADLINE);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let hook = f.session_started("session-2");
    let peer = peer_on(&[(ROOT, "claude")]);
    let kept = runtime().block_on(async {
        f.starting().await;
        let mut ingesting = Box::pin(hooks.ingest(&f.shared, &agent, &hook, Some(&peer)));
        until_on_start(hooks, &agent, 1, &mut ingesting).await;
        let kept = hooks.turn_claims(&agent);
        // Its client gone, the hook is dropped while it waits on the start.
        drop(ingesting);
        kept
    });
    assert_eq!((kept, hooks.turn_claims(&agent)), (Some(0), None));
}

#[test]
fn answers_a_fold_from_the_agents_own_tui_while_its_start_is_being_recorded() {
    let f = fixture_waiting(DEADLINE * 60);
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let fold = json!({
        "hook_event_name": "PostToolUse", "session_id": "session-1", "tool_use_id": "toolu_1",
        "prompt_id": "prompt-1", "tool_name": "Bash", "tool_input": { "command": "ls" },
        "tool_response": { "stdout": "" },
    });
    let fold = f.request(HOOK_PROTOCOL_VERSION, "PostToolUse", &fold);
    let peer = peer_on(&[(ROOT, "claude")]);
    let answered = runtime().block_on(async {
        f.starting().await;
        let folding = hooks.ingest(&f.shared, &agent, &fold, Some(&peer));
        tokio::time::timeout(DEADLINE, folding)
            .await
            .is_ok_and(|folded| folded.is_ok())
    });
    let working = json!(["working", "native", 1, null]);
    assert_eq!((answered, f.doing()), (true, vec![working]));
}

/// The agent's own `SendMessage` to `to`, by the tool call `use_id`.
fn sent_to(to: &str, use_id: &str) -> Value {
    json!({
        "hook_event_name": "PostToolUse", "session_id": "session-1", "tool_use_id": use_id,
        "tool_name": "SendMessage", "tool_response": { "success": true },
        "tool_input": { "to": to, "message": "\u{202e}lunch?\nat noon\u{7}", "summary": "" },
    })
}

/// Launches Bob beside the fixture's agent, as the hooks' caller's alone.
fn with_bob(f: &Fixture) -> AgentId {
    let agents = f.shared.agents.clone().unwrap();
    let bob = runtime()
        .block_on(agents.launch(&LaunchAgentRequest {
            idempotency_key: "k-2".to_owned(),
            harness: HarnessId::ClaudeCode,
            cwd: "~/repo".to_owned(),
            project: None,
            cols: None,
            rows: None,
            name: Some(bazhen_protocol::names::AgentName::parse("Bob").unwrap()),
            compact_window_tokens: None,
            model: None,
            effort: None,
            permission_mode: None,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,
            remote: None,
        }))
        .unwrap()
        .agent_id;
    // The fake starts every terminal's process as the same pid: Bob's moves, so that the hooks'
    // caller is the first agent's alone.
    rusqlite::Connection::open(f.dir.path().join("bazhen.db"))
        .unwrap()
        .execute(
            "UPDATE terminals SET locator = json_set(locator, '$.childPid', '6000')
             WHERE id = (SELECT terminal_id FROM agent_sessions WHERE id = ?)",
            [bob.as_str()],
        )
        .unwrap();
    bob
}

#[test]
fn records_the_agents_send_once_to_the_agent_its_harness_started_as_the_name_it_sent_to() {
    let f = fixture();
    let bob = with_bob(&f);
    f.hook("PostToolUse", &sent_to("bob", "toolu_1"), its_tui());
    f.hook("PostToolUse", &sent_to("bob", "toolu_1"), its_tui());
    f.hook("PostToolUse", &sent_to("carol", "toolu_2"), its_tui());
    assert_eq!(
        f.of("message.observed"),
        [json!({
            "from": f.agent.as_str(), "to": bob.as_str(), "summary": "lunch?",
            "text": "lunch?\nat noon", "cut": false, "accepted": true, "toolUseId": "toolu_1",
        })]
    );
}

#[test]
fn records_that_a_sends_text_was_cut_only_where_it_is_longer_than_is_kept() {
    let f = fixture();
    with_bob(&f);
    let most = crate::mail::MAIL_LIMIT;
    for (use_id, length) in [("toolu_1", most), ("toolu_2", most + 1)] {
        let mut sent = sent_to("bob", use_id);
        sent["tool_input"]["message"] = json!("x".repeat(length));
        f.hook("PostToolUse", &sent, its_tui());
    }
    let kept: Vec<_> = f
        .of("message.observed")
        .iter()
        .map(|e| (e["text"].as_str().map(str::len), e["cut"].clone()))
        .collect();
    assert_eq!(
        kept,
        [(Some(most), json!(false)), (Some(most), json!(true))]
    );
}

#[test]
fn records_no_send_by_a_tool_call_id_too_long_to_keep() {
    let f = fixture();
    with_bob(&f);
    let longest = "t".repeat(super::observed::USE_ID_MAX);
    f.hook(
        "PostToolUse",
        &sent_to("bob", &format!("{longest}t")),
        its_tui(),
    );
    f.hook("PostToolUse", &sent_to("bob", &longest), its_tui());
    let ids: Vec<Value> = f
        .of("message.observed")
        .iter()
        .map(|e| e["toolUseId"].clone())
        .collect();
    assert_eq!(ids, [json!(longest)]);
}

#[test]
fn answers_what_an_observed_message_said_by_its_id_and_knows_no_other() {
    let f = fixture();
    with_bob(&f);
    f.hook("PostToolUse", &sent_to("bob", "toolu_1"), its_tui());
    let id: String = rusqlite::Connection::open(f.dir.path().join("bazhen.db"))
        .unwrap()
        .query_row("SELECT id FROM observed_messages", (), |row| row.get(0))
        .unwrap();
    let ask = |id: &str| {
        let (shared, id) = (
            f.shared.for_agents.clone(),
            crate::routes::PathId(id.to_owned()),
        );
        runtime().block_on(async {
            let response = super::observed::text(axum::extract::State(shared), id).await;
            let status = response.status().as_u16();
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                .await
                .unwrap();
            (status, serde_json::from_slice::<Value>(&bytes).unwrap())
        })
    };
    let unknown = ask("obs_9");
    assert_eq!(
        (ask(&id), (unknown.0, unknown.1["message"].clone())),
        (
            (200, json!({ "text": "lunch?\nat noon", "cut": false })),
            (404, json!("no message obs_9"))
        )
    );
}

fn failure(session: &str, error: &str) -> Value {
    json!({ "hook_event_name": "StopFailure", "session_id": session, "error": error })
}

#[test]
fn opens_one_item_while_the_agents_own_turns_fail_and_closes_it_when_it_starts_another() {
    let f = fixture();
    f.hook("StopFailure", &failure("other", "overloaded"), its_tui());
    f.hook(
        "StopFailure",
        &failure("session-1", "rate_limit"),
        its_tui(),
    );
    f.hook(
        "StopFailure",
        &failure("session-1", "rate_limit"),
        its_tui(),
    );
    let failing = f.of("attention.closed").len();
    f.hook("UserPromptSubmit", &prompt("session-1"), its_tui());
    let opened: Vec<Value> = f
        .of("attention.opened")
        .into_iter()
        .map(|o| json!([o["kind"], o["summary"]]))
        .collect();
    assert_eq!(
        (opened, failing, f.of("attention.closed")),
        (
            vec![json!(["failed", "rate_limit"])],
            0,
            vec![json!({ "reason": "superseded" })]
        )
    );
}

fn activity(value: ActivityValue, detail: Option<&str>) -> Activity {
    Activity {
        value,
        source: ActivitySource::Native,
        confidence: 1.0,
        observed_at: "2026-12-03T00:00:00.000Z".to_owned(),
        detail: detail.map(str::to_owned),
        resets_at: None,
    }
}

#[test]
fn keeps_an_untracked_agent_untracked_over_an_activity_that_says_only_what_it_already_does() {
    let untracked = activity(ActivityValue::Idle, Some(UNTRACKED));
    let shown =
        |latest: Option<&Activity>, value, detail| restated(latest, activity(value, detail)).detail;
    assert_eq!(
        [
            shown(Some(&untracked), ActivityValue::Idle, None),
            shown(Some(&untracked), ActivityValue::Working, None),
            shown(Some(&untracked), ActivityValue::Idle, Some("interrupted")),
            shown(
                Some(&activity(ActivityValue::Idle, Some("other"))),
                ActivityValue::Idle,
                None
            ),
            shown(None, ActivityValue::Idle, None),
        ],
        [
            Some(UNTRACKED.to_owned()),
            None,
            Some("interrupted".to_owned()),
            None,
            None,
        ]
    );
}

#[test]
fn keeps_naming_the_agent_that_holds_the_thread_over_an_activity_that_says_only_what_it_already_does()
 {
    let held = "thread switches are not being tracked: thread t-1 is held by bob (agent_1), \
                which is lost; closing it frees the thread";
    let restating = activity(ActivityValue::Idle, None);
    assert_eq!(
        restated(Some(&activity(ActivityValue::Idle, Some(held))), restating)
            .detail
            .as_deref(),
        Some(held)
    );
}

#[test]
fn says_which_launcher_an_agent_whose_hooks_nothing_takes_was_started_through() {
    let through = |launcher: Option<&str>| {
        not_served(&AgentBinding {
            state: "running".to_owned(),
            harness: "codex".to_owned(),
            launcher: launcher.map(str::to_owned),
            compact_window_tokens: None,
            environment: None,
            session: None,
            transcript: None,
            terminal_state: None,
            locator: None,
            elsewhere: false,
        })
    };
    assert_eq!(
        [through(Some("gateway")), through(None)],
        [
            "config.toml names no launcher \"gateway\" for \"codex\": add it there, then restart \
             the daemon",
            "its harness \"codex\" isn't served"
        ]
    );
}

mod approvals;
mod limits;
mod readiness;
mod respawn;
mod usage;

/// A hook of `event` from the agent's session, from its subagent `subagent` or, with none, its own.
fn session_hook(event: &str, subagent: Option<&str>) -> (String, Value) {
    let mut payload = json!({
        "hook_event_name": event, "session_id": "session-1", "prompt": "go", "prompt_id": "p-1",
        "tool_name": "WebFetch", "tool_input": {}, "tool_use_id": "t-1",
    });
    if let Some(id) = subagent {
        payload["agent_id"] = json!(id);
    }
    (event.to_owned(), payload)
}

/// The end of a turn that leaves the background tasks `left`, each a type and an id, running.
fn stop_leaving(left: &[(&str, &str)]) -> (String, Value) {
    let (event, mut payload) = session_hook("Stop", None);
    let tasks = left
        .iter()
        .map(|(kind, id)| json!({ "id": id, "type": kind }));
    payload["background_tasks"] = tasks.collect();
    (event, payload)
}

/// What the agent is doing after `hooks`, by its value and detail.
fn doing_after(hooks: &[(String, Value)]) -> (Value, Value) {
    let f = fixture();
    for (event, payload) in hooks {
        f.hook(event, payload, its_tui());
    }
    let last = f.doing().pop().unwrap();
    (last[0].clone(), last[3].clone())
}

fn idle() -> (Value, Value) {
    (json!("idle"), Value::Null)
}

fn subagent_running() -> (Value, Value) {
    (json!("working"), json!("subagent running"))
}

/// A turn in which a subagent whose start and end no hook tells reads a page, as Claude Code's own
/// does, up to the turn's end.
fn page_read() -> Vec<(String, Value)> {
    vec![
        session_hook("UserPromptSubmit", None),
        session_hook("PreToolUse", None),
        session_hook("PreToolUse", Some("reader")),
        session_hook("PostToolUse", Some("reader")),
        session_hook("PostToolUse", None),
    ]
}

#[test]
fn reads_an_agent_idle_once_the_turn_ends_in_which_a_subagent_that_tells_no_end_worked() {
    let after = |last: &[(String, Value)]| doing_after(&[page_read(), last.to_vec()].concat());
    assert_eq!(
        [
            after(&[stop_leaving(&[])]),
            after(&[stop_leaving(&[("shell", "sh-1")])]),
            // As from a Claude Code whose turn's end lists nothing.
            after(&[session_hook("Stop", None)]),
        ],
        [idle(), idle(), idle()]
    );
}

#[test]
fn reads_an_agent_failed_whose_turn_fails_after_a_subagent_that_tells_no_end_worked() {
    let (event, mut failed) = session_hook("StopFailure", None);
    failed["error"] = json!("server_error");
    let hooks = [page_read(), vec![(event, failed)]].concat();
    assert_eq!(
        doing_after(&hooks),
        (json!("failed"), json!("server_error"))
    );
}

#[test]
fn opens_no_subagent_that_is_over_for_a_tool_hook_of_its_own_that_comes_late() {
    let late = |event: &str| session_hook(event, Some("reader"));
    let after = |last: &[(String, Value)]| doing_after(&[page_read(), last.to_vec()].concat());
    let ended = session_hook("SubagentStop", Some("reader"));
    assert_eq!(
        [
            after(&[stop_leaving(&[]), late("PostToolUse")]),
            after(&[stop_leaving(&[]), late("PostToolUseFailure")]),
            after(&[stop_leaving(&[]), ended, late("PostToolUseFailure")]),
        ],
        [idle(), idle(), idle()]
    );
}

#[test]
fn reads_an_agent_idle_after_a_turns_end_that_lists_a_subagent_whose_end_overtook_it() {
    let hooks = [
        session_hook("UserPromptSubmit", None),
        session_hook("SubagentStart", Some("s-1")),
        session_hook("SubagentStop", Some("s-1")),
        stop_leaving(&[("subagent", "s-1")]),
    ];
    assert_eq!(doing_after(&hooks), idle());
}

#[test]
fn reads_an_agent_idle_after_a_turn_that_leaves_nothing_of_a_subagent_stopped_by_hand() {
    let hooks = [
        session_hook("UserPromptSubmit", None),
        session_hook("SubagentStart", Some("s-1")),
        stop_leaving(&[("subagent", "s-1")]),
        session_hook("UserPromptSubmit", None),
        stop_leaving(&[]),
    ];
    assert_eq!(doing_after(&hooks), idle());
}

#[test]
fn reads_an_agent_working_while_a_subagent_its_turn_left_works_though_no_hook_told_its_start() {
    let listed = stop_leaving(&[("subagent", "reader")]);
    let after =
        |last: &[(String, Value)]| doing_after(&[std::slice::from_ref(&listed), last].concat());
    let again = session_hook("PreToolUse", Some("reader"));
    let next_turn = [session_hook("UserPromptSubmit", None), stop_leaving(&[])];
    assert_eq!(
        [after(&[]), after(&[again]), after(&next_turn)],
        [subagent_running(), subagent_running(), idle()]
    );
}

#[test]
fn reads_an_agent_working_while_subagents_the_turns_end_does_not_name_work() {
    let after = |stop: (String, Value)| {
        let started = session_hook("SubagentStart", Some("inner"));
        let ended = session_hook("SubagentStop", Some("inner"));
        let turn = [session_hook("UserPromptSubmit", None), started, stop];
        (
            doing_after(&turn),
            doing_after(&[&turn[..], &[ended]].concat()),
        )
    };
    assert_eq!(
        [
            after(stop_leaving(&[("workflow", "w-1")])),
            after(session_hook("Stop", None)),
        ],
        [(subagent_running(), idle()), (subagent_running(), idle())]
    );
}

#[test]
fn reads_an_agent_working_again_whose_subagent_that_was_over_starts_again() {
    let hooks = [
        session_hook("SubagentStart", Some("s-1")),
        session_hook("SubagentStop", Some("s-1")),
        stop_leaving(&[]),
        session_hook("SubagentStart", Some("s-1")),
        session_hook("PreToolUse", Some("s-1")),
    ];
    assert_eq!(doing_after(&hooks), subagent_running());
}

#[test]
fn asks_for_a_subagent_that_was_over_and_asks_again() {
    let ask = session_hook("PermissionRequest", Some("reader"));
    let hooks = [page_read(), vec![stop_leaving(&[]), ask]].concat();
    let f = fixture();
    let (last, before) = hooks.split_last().unwrap();
    for (event, payload) in before {
        f.hook(event, payload, its_tui());
    }
    let hook = f.request(HOOK_PROTOCOL_VERSION, &last.0, &last.1);
    let gone = || true;
    runtime()
        .block_on(f.shared.hooks.ingest_since(
            &f.shared,
            &f.agent,
            &hook,
            None,
            Instant::now(),
            &gone,
        ))
        .unwrap();
    assert_eq!(f.doing().pop().unwrap()[0], json!("needs_approval"));
}

/// The end of a turn that leaves a shell whose command holds a secret, as Claude Code reports it.
fn stop_leaving_a_shell() -> Value {
    let (_, mut stop) = session_hook("Stop", None);
    stop["background_tasks"] = json!([{
        "id": "b1", "type": "shell", "description": "Wait", "command": "TOKEN=s3cret make",
    }]);
    stop
}

fn commands(f: &Fixture) -> Vec<Option<String>> {
    let background = f.shared.hooks.background(&f.agent);
    let items = background.map_or_else(Vec::new, |all| all.items);
    items.into_iter().map(|item| item.command).collect()
}

#[test]
fn holds_the_command_a_turn_left_running_until_a_prompt_says_it_ended_and_records_it_nowhere() {
    let f = fixture();
    f.hook("Stop", &stop_leaving_a_shell(), its_tui());
    let left = commands(&f);
    let recorded = format!("{:?}", f.since_launch());
    // The turn its end starts fails, and a turn that fails gives no list.
    let (event, mut ended) = session_hook("UserPromptSubmit", None);
    ended["prompt"] = json!(
        "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>"
    );
    f.hook(&event, &ended, its_tui());
    let (event, failed) = session_hook("StopFailure", None);
    f.hook(&event, &failed, its_tui());
    assert_eq!(
        (left, commands(&f)),
        (vec![Some("TOKEN=s3cret make".to_owned())], Vec::new())
    );
    assert!(
        recorded.contains("idle") && !recorded.contains("s3cret"),
        "{recorded}"
    );
}

#[test]
fn takes_what_is_in_the_background_from_the_waiter_that_asks_again_after_a_restart_and_from_no_other_session()
 {
    let f = fixture();
    f.hook("Stop", &stop_leaving_a_shell(), its_tui());
    let restart = || {
        let harnesses = production_for_test();
        runtime()
            .block_on(f.shared.hooks.restarted(&f.shared.store, &harnesses))
            .unwrap();
    };
    restart();
    let forgotten = commands(&f);
    let mut stop = stop_leaving_a_shell();
    stop["session_id"] = json!("session-2");
    f.hook("Stop", &stop, its_tui());
    let of_another = commands(&f);
    f.wait(&stop_leaving_a_shell(), its_tui());
    assert_eq!(
        (forgotten, of_another, commands(&f)),
        (
            Vec::new(),
            Vec::new(),
            vec![Some("TOKEN=s3cret make".to_owned())]
        )
    );
}
