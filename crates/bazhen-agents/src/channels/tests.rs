use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use bazhen_core::cost::{Spend, Spent};
use bazhen_harness::{
    BoxFuture, Gate, HarnessDeps, Harnesses, Key, Keyed, Observed, SessionKey, Settled, ToolKey,
    codex_on, compiled,
};
use bazhen_protocol::agent_events::{
    AgentExited, AgentProcessAdopted, AgentRelaunchRejected, AgentRelaunchRequested,
    AgentRespawnRejected, RelaunchRejectedReason, RespawnRejectedReason,
};
use bazhen_protocol::agents::{
    ActivityValue, AgentCommandResponse, CloseAgentRequest, ExitStatus, LaunchAgentRequest,
    LaunchAgentResponse, RelaunchAgentRequest, RespawnAgentRequest, UsageLimit,
};
use bazhen_protocol::ids::{AttentionId, MessageId, TerminalId};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::mail_events::MailAccepted;
use bazhen_store::{AgentChange, AppendError, MailChange, NewEvent};
use serde_json::{Value, json};
use tokio::net::UnixListener;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio_util::task::TaskTracker;

use super::*;
use crate::agents::{AgentError, Agents, AgentsDeps, NO_CHANNEL, prompts};
use crate::agents_shared::AgentsShared;
use crate::agents_testing::fake::Acts as _;
use crate::agents_testing::stub_harness::{STUB_SESSION, StubHarness, pull};
use crate::agents_testing::{
    Server, TempDir, accepted, bounded, left_nothing, runtime, say, within,
};
use crate::budget::Budget;
use crate::budget::{Machine, roomy};
use crate::channel::rpc::{REQUEST_TIMEOUT, RequestId};
use crate::config::RemindAt;
use crate::hooks::Hooks;
use crate::hooks::approvals::Responder;
use crate::terminals::fake::Fake;
use crate::tokens::AgentTokens;
use crate::writer::Thread;
use bazhen_answers::PathId;

mod denials;
mod servers;
mod slow_starts;

/// Long enough for any step here, which comes at once or never.
const LIMIT: Duration = Duration::from_secs(10);

/// A first wait to connect again longer than any here, so a channel connects again in a test
/// only when asked to.
const NEVER: Duration = Duration::from_secs(600);

/// A Codex agent, running on the session `STUB_SESSION`, whose launch named it `rev` and set its
/// compaction window; the daemon serving it with the Codex adapter, on a Codex home of the test's.
struct Fixture {
    shared: AgentsShared,
    agent: AgentId,
    /// The terminals the Codex agents start in.
    fake: Arc<Fake>,
    codex_home: PathBuf,
    /// The Codex home of the server the agents started through `gateway` are on.
    gateway_home: PathBuf,
    home: String,
    tracker: TaskTracker,
    stop: CancellationToken,
    dir: TempDir,
    _codex: [TempDir; 2],
    thread: Option<Thread>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

fn agents_over(
    store: &Writer,
    dir: &TempDir,
    harnesses: Harnesses,
    hooks: &Arc<Hooks>,
    terminals: Arc<Fake>,
) -> Agents {
    let run = dir.path().join("run");
    let uid = rustix::process::getuid().as_raw();
    Agents::new(AgentsDeps {
        store: store.clone(),
        terminals,
        budget: Arc::new(Budget::new(
            100,
            Arc::new(Machine(StdMutex::new(roomy()))),
            Box::new(|_| {}),
        )),
        home: dir.path().join("home").to_string_lossy().into_owned(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        told: crate::agents_testing::told(),
        folders: bazhen_folders::Folders::default(),
        also_told: crate::promised::AlsoTold::default(),
        skills: crate::skills::GivenSkills::default(),
        places: crate::promised::Places::default(),
        harnesses: Arc::new(harnesses),
        run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
        worktrees: crate::worktrees::Worktrees::for_test(
            &dir.path().join("home").to_string_lossy(),
        ),
        live: crate::in_force::Live::default(),
        no_hook: None,
        turns: Arc::default(),
        tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
        prompts: prompts::daemon_prompts(&run, uid),
        login_shell: None,
        hooks: Arc::clone(hooks),
        handing: tokio::sync::mpsc::unbounded_channel().0,
        on_close: crate::promised::OnCloses::default(),
    })
}

/// What Codex takes of the world on the Codex home `codex_home`.
fn deps(codex_home: &std::path::Path, home: &std::path::Path) -> HarnessDeps {
    let codex_text = codex_home.to_string_lossy().into_owned();
    HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(move |name| (name == "CODEX_HOME").then(|| codex_text.clone())),
        home: home.to_string_lossy().into_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|path| Some(path.to_owned())),
        agent_cli: None,
    }
}

/// The server of the agents started through the launcher `gateway`.
fn gateway() -> ServerId {
    ServerId::of(
        HarnessId::Codex,
        bazhen_protocol::names::LauncherName::parse("gateway"),
    )
}

fn fixture() -> Fixture {
    fixture_with(Hooks::default())
}

/// The same, with `hooks`.
fn fixture_with(hooks: Hooks) -> Fixture {
    fixture_launched(hooks, None, None)
}

/// The same, its agent launched on `model` in `mode`.
fn fixture_launched(
    hooks: Hooks,
    model: Option<&str>,
    mode: Option<bazhen_protocol::agents::PermissionMode>,
) -> Fixture {
    fixture_serving(hooks, model, mode, false)
}

/// The same, with a second Codex server for the agents of [`gateway`] when `through_gateway`.
fn fixture_serving(
    hooks: Hooks,
    model: Option<&str>,
    mode: Option<bazhen_protocol::agents::PermissionMode>,
    through_gateway: bool,
) -> Fixture {
    let dir = TempDir::new("channels");
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("repo")).unwrap();
    let codex = [TempDir::short("cx"), TempDir::short("gw")];
    let [codex_home, gateway_home] = codex.each_ref().map(|home| home.path().to_path_buf());
    for home in [&codex_home, &gateway_home] {
        std::fs::create_dir_all(home.join("app-server-control")).unwrap();
    }
    let hooks = Arc::new(hooks);
    // Launched by a harness of the test's under Codex's id, as Codex launches only over its server.
    let launcher = agents_over(
        &store,
        &dir,
        StubHarness::new(pull()).served_as(HarnessId::Codex),
        &hooks,
        Arc::new(Fake::default()),
    );
    let agent = runtime()
        .block_on(launcher.launch(&LaunchAgentRequest {
            idempotency_key: "k-1".to_owned(),
            harness: HarnessId::Codex,
            cwd: "~/repo".to_owned(),
            project: None,
            cols: None,
            rows: None,
            name: Some(bazhen_protocol::names::AgentName::parse("rev").unwrap()),
            compact_window_tokens: Some(200_000),
            model: model.and_then(bazhen_protocol::names::ModelName::parse),
            effort: None,
            permission_mode: mode,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,
            remote: None,
        }))
        .unwrap()
        .agent_id;
    let served = compiled(deps(&codex_home, &home));
    let served = if through_gateway {
        served.and(gateway(), codex_on(&deps(&gateway_home, &home)))
    } else {
        served
    };
    let fake = Arc::new(Fake::default());
    let agents = Arc::new(agents_over(&store, &dir, served, &hooks, Arc::clone(&fake)));
    let shared = crate::agents_testing::serving(store, agents);
    let f = Fixture {
        shared,
        agent,
        fake,
        codex_home,
        gateway_home,
        home: home.to_string_lossy().into_owned(),
        tracker: TaskTracker::new(),
        stop: CancellationToken::new(),
        dir,
        _codex: codex,
        thread: Some(thread),
    };
    f.set_running();
    f
}

impl Fixture {
    /// Reload clocks for Codex's sessions, on the fixture's tracker until its stop.
    fn clocks(&self) -> Arc<super::Clocks> {
        Arc::new(super::Clocks::new(
            ServerId::own(HarnessId::Codex),
            self.tracker.clone(),
            self.stop.clone(),
        ))
    }

    fn set_running(&self) {
        self.set("state = 'running'");
    }

    /// Sets the agent's row as `assignment` says, as an older daemon may have left it.
    fn set(&self, assignment: &str) {
        self.set_on(&self.agent, assignment);
    }

    /// Sets `agent`'s row as `assignment` says.
    fn set_on(&self, agent: &AgentId, assignment: &str) {
        let (agent, sql) = (
            agent.clone(),
            format!("UPDATE agent_sessions SET {assignment} WHERE id = ?"),
        );
        runtime()
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| {
                    w.connection().execute(&sql, [agent.as_str()])?;
                    Ok::<_, AppendError>(())
                })
            }))
            .unwrap()
            .unwrap();
    }

    /// Another agent, launched as the fixture's was, on the same session, and running. The store
    /// binds no second live agent to a Codex thread, so it is launched bound by another kind of
    /// ref, and then made a Codex thread's.
    fn launched(&self, key: &str, name: &str) -> AgentId {
        let launcher = agents_over(
            &self.shared.store,
            &self.dir,
            StubHarness::new(pull())
                .binding(bazhen_protocol::agents::ExternalRefKind::ClaudeSession)
                .served_as(HarnessId::Codex),
            &self.shared.hooks,
            Arc::new(Fake::default()),
        );
        let agent = runtime()
            .block_on(launcher.launch(&LaunchAgentRequest {
                idempotency_key: key.to_owned(),
                harness: HarnessId::Codex,
                cwd: "~/repo".to_owned(),
                project: None,
                cols: None,
                rows: None,
                name: Some(bazhen_protocol::names::AgentName::parse(name).unwrap()),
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
        self.set_on(
            &agent,
            "state = 'running', external_ref = json_set(external_ref, '$.kind', 'codex-thread')",
        );
        agent
    }

    /// A message queued for `agent`, which Codex holds already when `in_codex`.
    fn queued(&self, agent: &AgentId, in_codex: bool) -> MessageId {
        let agent = agent.clone();
        runtime()
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| {
                    let (message, _) =
                        w.queue_mail(&agent, bazhen_store::NewMail::human("hello"))?;
                    if in_codex {
                        let accepted = MailAccepted { offline: false };
                        w.mail_step(&message, MailChange::Accepted(accepted))?;
                    }
                    Ok::<_, AppendError>(message)
                })
            }))
            .unwrap()
            .unwrap()
    }

    fn state_of(&self, message: &MessageId) -> MailboxState {
        let reader = self.shared.store.reader().unwrap();
        let message = reader.reads().message(message.as_str()).unwrap();
        message.unwrap().state
    }

    /// The usage limits `agent`'s usage holds.
    fn limits_of(&self, agent: &AgentId) -> Option<Vec<UsageLimit>> {
        let reader = self.shared.store.reader().unwrap();
        let usage = reader.reads().agent_usage(agent.as_str()).unwrap();
        usage.and_then(|usage| usage.limits)
    }

    /// Applies `told` as one report of the Codex server's, routed as `routed` says.
    fn told(&self, told: Vec<Keyed>, routed: Option<(&SessionKey, Option<&AgentId>)>) {
        self.try_told(told, routed).unwrap();
    }

    fn try_told(
        &self,
        told: Vec<Keyed>,
        routed: Option<(&SessionKey, Option<&AgentId>)>,
    ) -> Result<(), String> {
        runtime()
            .block_on(self.shared.hooks.channel(
                &self.shared,
                &ServerId::own(HarnessId::Codex),
                told,
                routed,
                None,
            ))
            .map(drop)
    }

    /// The agent's events of `kind`, by their payloads, oldest first.
    fn of(&self, kind: &str) -> Vec<Value> {
        let reader = self.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .into_iter()
            .filter(|e| e.kind == kind)
            .map(|e| serde_json::from_str(&e.payload).unwrap())
            .collect()
    }

    fn events(&self) -> usize {
        let reader = self.shared.store.reader().unwrap();
        reader.reads().events(0, 1000).unwrap().len()
    }

    /// The session `agent` is bound to, by its id.
    fn bound_to(&self, agent: &AgentId) -> Option<String> {
        let reader = self.shared.store.reader().unwrap();
        let binding = reader.reads().agent_binding(agent.as_str()).unwrap();
        binding.and_then(|b| b.session).map(|session| session.id)
    }

    /// Whether the channel to Codex's server has no connection up.
    fn unconnected(&self) -> bool {
        let agents = self.shared.agents.as_ref().unwrap();
        !agents
            .channel(&ServerId::own(HarnessId::Codex))
            .unwrap()
            .unwrap()
            .up()
    }

    /// `agent`'s process exited, as its terminal and the store show it; its generation.
    async fn exited(&self, agent: &AgentId) -> u64 {
        let exited = AgentChange::Exited(AgentExited {
            exit: ExitStatus::Unknown,
        });
        self.ended(agent, Fake::exit_unseen, exited).await
    }

    /// `agent`'s terminal lost, as its terminal and the store show it; its generation.
    async fn lost(&self, agent: &AgentId) -> u64 {
        self.ended(agent, Fake::gone, AgentChange::Lost).await
    }

    /// `agent`'s terminal ended as `end` ends it, and recorded as `change` says; its generation.
    async fn ended(&self, agent: &AgentId, end: fn(&Fake, &str), change: AgentChange) -> u64 {
        let reader = self.shared.store.reader().unwrap();
        let found = reader
            .reads()
            .agent_terminal(agent.as_str())
            .unwrap()
            .unwrap();
        end(&self.fake, found.terminal_id.as_ref().unwrap().as_str());
        let event = NewEvent::Agent {
            agent: agent.clone(),
            actor: "system".to_owned(),
            change,
        };
        let store = &self.shared.store;
        store
            .run(move |store| store.write(|w| w.append(&event)))
            .await
            .unwrap()
            .unwrap();
        found.generation.unwrap()
    }

    /// A launch of another Codex agent, as the human asks for it, on a task of its own.
    fn launching(&self, key: &str) -> JoinHandle<Result<LaunchAgentResponse, AgentError>> {
        self.launching_at(key, None)
    }

    /// The same, at `effort`.
    fn launching_at(
        &self,
        key: &str,
        effort: Option<bazhen_protocol::names::Effort>,
    ) -> JoinHandle<Result<LaunchAgentResponse, AgentError>> {
        let agents = Arc::clone(self.shared.agents.as_ref().unwrap());
        let request = LaunchAgentRequest {
            idempotency_key: key.to_owned(),
            harness: HarnessId::Codex,
            cwd: "~/repo".to_owned(),
            project: None,
            cols: None,
            rows: None,
            name: None,
            compact_window_tokens: None,
            model: None,
            effort,
            permission_mode: None,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,
            remote: None,
        };
        self.tracker
            .spawn(async move { agents.launch(&request).await })
    }

    /// The agent's session moved to `session`, as a reconcile or a restart records it.
    async fn moved_to(&self, session: &str) {
        let (agent, session) = (self.agent.clone(), session.to_owned());
        let store = &self.shared.store;
        store
            .run(move |store| {
                store.write(|w| {
                    let external_ref = bazhen_protocol::agents::ExternalRef {
                        environment_id: w.local_environment()?,
                        kind: bazhen_protocol::agents::ExternalRefKind::CodexThread,
                        id: session,
                    };
                    w.append(&NewEvent::Agent {
                        agent,
                        actor: "system".to_owned(),
                        change: AgentChange::ExternalRefUpdated(
                            bazhen_protocol::agent_events::AgentExternalRefUpdated { external_ref },
                        ),
                    })
                })
            })
            .await
            .unwrap()
            .unwrap();
    }

    fn open_items(&self) -> usize {
        let reader = self.shared.store.reader().unwrap();
        reader
            .reads()
            .open_attention(self.agent.as_str())
            .unwrap()
            .len()
    }

    fn activity(&self) -> Option<ActivityValue> {
        let reader = self.shared.store.reader().unwrap();
        let activity = reader.reads().latest_activity(self.agent.as_str()).unwrap();
        activity.map(|activity| activity.value)
    }

    /// The open items of the agent, oldest first.
    fn items(&self) -> Vec<String> {
        let reader = self.shared.store.reader().unwrap();
        let open = reader.reads().open_attention(self.agent.as_str()).unwrap();
        open.into_iter()
            .map(|item| item.id.as_str().to_owned())
            .collect()
    }

    /// The reasons the items closed for, oldest first.
    fn closed(&self) -> Vec<Value> {
        let closed = self.of("attention.closed");
        closed
            .iter()
            .map(|closed| closed["reason"].clone())
            .collect()
    }

    /// Applies `event` as the channel tells it.
    fn heard(&self, event: Event) {
        runtime()
            .block_on(super::heard(&self.shared, &self.clocks(), event))
            .unwrap();
    }

    /// Listens where the Codex home's server would, and starts the channels to it.
    fn started(&self) -> UnixListener {
        self.started_retrying(FIRST_RETRY)
    }

    /// The same, each channel first waiting `first_retry` to connect again once a connection
    /// ends.
    fn started_retrying(&self, first_retry: Duration) -> UnixListener {
        let socket = self
            .codex_home
            .join("app-server-control/app-server-control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let commands: Arc<dyn RunPort> = Arc::new(Commands::new(crate::env::Env::new()));
        start_retrying(
            &self.shared,
            &commands,
            &self.tracker,
            &self.stop,
            first_retry,
        );
        listener
    }

    /// The server's side of the next connection, once its handshake is answered.
    async fn handshaken(&self, listener: &UnixListener) -> Server {
        self.handshaken_on(listener, &self.codex_home).await
    }

    /// The same, of the server on the Codex home `codex_home`.
    async fn handshaken_on(&self, listener: &UnixListener, codex_home: &std::path::Path) -> Server {
        let mut server = accepted(listener).await;
        let init = heard(&mut server).await;
        assert_eq!(init["method"], "initialize", "{init}");
        let codex_home = codex_home.to_string_lossy();
        let answer = json!({ "codexHome": codex_home, "userAgent": "codex_cli_rs/1.2.3 (Linux)" });
        say(&mut server, json!({ "id": init["id"], "result": answer })).await;
        let initialized = heard(&mut server).await;
        assert_eq!(initialized["method"], "initialized", "{initialized}");
        server
    }

    /// The server's side of the channel `start` opens, once its handshake and the pickup of the
    /// agent's session are answered: the pickup's params.
    async fn picked_up(&self) -> (Server, Value) {
        let listener = self.started();
        self.pickup(&listener, &[]).await
    }

    /// The server's side of the next connection to `listener`, once its handshake and the pickup
    /// of the agent's session are answered, the server sending `first` before it answers the
    /// pickup: the pickup's params.
    async fn pickup(&self, listener: &UnixListener, first: &[Value]) -> (Server, Value) {
        let mut server = self.handshaken(listener).await;
        let resume = heard(&mut server).await;
        assert_eq!(resume["method"], "thread/resume", "{resume}");
        for message in first {
            say(&mut server, message.clone()).await;
        }
        let thread = json!({ "id": STUB_SESSION, "status": { "type": "idle" } });
        say(
            &mut server,
            json!({ "id": resume["id"], "result": { "thread": thread } }),
        )
        .await;
        left_nothing(&mut server).await;
        (server, resume["params"].clone())
    }
}

/// The next request or notification the daemon sends `server`, once any read of Codex's config
/// before it is answered, with one that has no shell environment policy: the read a launch or
/// pickup makes before each thread it loads. A thread let go of fails the test, as only a test that
/// has an agent leave one expects it, and hears it with [`told`].
async fn heard(server: &mut Server) -> Value {
    loop {
        let heard = crate::agents_testing::heard(server).await;
        assert_ne!(heard["method"], "thread/unsubscribe", "{heard}");
        if heard["method"] != "config/read" {
            return heard;
        }
        let policy = json!({ "config": {}, "origins": {} });
        say(server, json!({ "id": heard["id"], "result": policy })).await;
    }
}

/// Answers a launch's requests on `server`: the thread it starts, `thread`, and the instructions
/// put on it. The start's params.
async fn started_thread(server: &mut Server, thread: &str) -> Value {
    let start = heard(server).await;
    assert_eq!(start["method"], "thread/start", "{start}");
    let started = json!({ "thread": { "id": thread } });
    say(server, json!({ "id": start["id"], "result": started })).await;
    let injected = heard(server).await;
    assert_eq!(injected["method"], "thread/inject_items", "{injected}");
    say(server, json!({ "id": injected["id"], "result": {} })).await;
    start["params"].clone()
}

/// How long a server hears nothing before it is taken that nothing was sent.
const QUIET: Duration = Duration::from_millis(200);

/// A connection of the daemon's to a server of the test's, as a channel's would be, and the
/// server's side of it.
async fn connection(f: &Fixture) -> (Rpc, crate::channel::rpc::Inbox, Server, TempDir) {
    let dir = TempDir::short("on");
    let socket = dir.path().join("server.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let (connected, server) = tokio::join!(
        crate::channel::rpc::connect(&socket, &f.tracker, f.stop.clone()),
        accepted(&listener)
    );
    let (on, inbox) = connected.unwrap();
    (on, inbox, server, dir)
}

/// Waits until the open items offer `offered`, as each is held once its item is opened, failing
/// the test if they never do.
async fn offering(f: &Fixture, offered: &[Value]) {
    let deadline = tokio::time::Instant::now() + LIMIT;
    let mut now = actions(f);
    while now != offered && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
        now = actions(f);
    }
    assert_eq!(now, offered);
}

/// The next message the daemon sends the server.
async fn frame(server: &mut Server) -> Value {
    within(LIMIT, heard(server)).await
}

/// The server's request `id` to approve the command the call `call` runs on the agent's session.
fn approval(id: u64, call: &str) -> Value {
    let params = json!({ "threadId": STUB_SESSION, "itemId": call, "command": "ls" });
    json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": params })
}

/// What the daemon answers the approval `id` with for `decision`.
fn decided(id: u64, decision: &str) -> Value {
    json!({ "id": id, "result": { "decision": decision } })
}

/// The status of the human's `decision` on the item `id`, under `key`.
async fn decide(f: &Fixture, id: &str, key: &str, decision: &str) -> u16 {
    let body = json!({ "idempotencyKey": key, "decision": decision }).to_string();
    let response = crate::attention::answer(
        State(f.shared.clone()),
        PathId(id.to_owned()),
        axum::Extension(crate::agents_testing::caller(None)),
        Bytes::from(body),
    )
    .await;
    response.status().as_u16()
}

/// The status and body of the reply `text` to the item `id`, from `caller`, or the human.
async fn reply(f: &Fixture, id: &str, caller: Option<&AgentId>, text: &str) -> (u16, Value) {
    let caller = axum::Extension(crate::agents_testing::caller(caller.cloned()));
    let body = json!({ "idempotencyKey": "reply-1", "body": text }).to_string();
    let response = crate::attention::reply(
        State(f.shared.clone()),
        PathId(id.to_owned()),
        caller,
        Bytes::from(body),
    )
    .await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// The server's request `id` asking the human one question in their own words.
fn user_input(id: u64) -> Value {
    let question = json!({ "id": "q-1", "question": "Which branch?" });
    let params = json!({ "threadId": STUB_SESSION, "itemId": "ask-1", "questions": [question] });
    json!({ "id": id, "method": "item/tool/requestUserInput", "params": params })
}

/// Waits until `done`, failing the test if it never is.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    within(LIMIT, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(done(), "{what}");
}

fn notification(method: &str, params: &Value) -> Value {
    json!({ "method": method, "params": params })
}

#[test]
fn picks_up_the_served_agents_session_with_its_launch_and_applies_what_its_server_says_of_it() {
    let f = fixture();
    let (picked, compacted, worked) = runtime().block_on(async {
        let (mut server, params) = f.picked_up().await;
        let other = json!({ "threadId": "t-other", "turn": { "id": "u-1", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &other)).await;
        let item = json!({ "threadId": STUB_SESSION, "item": { "type": "contextCompaction", "id": "i-1" } });
        say(&mut server, notification("item/completed", &item)).await;
        until("the compaction was recorded", || !f.of("agent.compacted").is_empty()).await;
        // Applied in order, so the other thread's turn, told first, is done with by now, and the
        // pickup's idle thread is all the agent has done.
        let unmoved = f.activity();
        let turn = json!({ "threadId": STUB_SESSION, "turn": { "id": "u-2", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &turn)).await;
        until("the turn was recorded", || f.activity() == Some(ActivityValue::Working)).await;
        (params, (f.of("agent.compacted"), unmoved), f.activity())
    });
    assert_eq!(
        (
            &picked["threadId"],
            &picked["config"]["model_auto_compact_token_limit"]
        ),
        (&json!(STUB_SESSION), &json!(200_000))
    );
    assert_eq!(
        compacted,
        (
            vec![json!({ "sign": "codex_item" })],
            Some(ActivityValue::Idle)
        )
    );
    assert_eq!(worked, Some(ActivityValue::Working));
}

#[test]
fn tells_what_its_server_runs_in_the_background_as_so_now_until_it_ends() {
    let f = fixture();
    let background = || f.shared.hooks.background(&f.agent);
    let item = |of: &Value| json!({ "threadId": STUB_SESSION, "item": of });
    let left = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        let command = json!({
            "type": "commandExecution", "id": "c-1", "processId": "71", "command": "make",
        });
        say(&mut server, notification("item/started", &item(&command))).await;
        let turn =
            json!({ "threadId": STUB_SESSION, "turn": { "id": "u-1", "status": "completed" } });
        say(&mut server, notification("turn/completed", &turn)).await;
        until("nothing was in the background", || background().is_some()).await;
        let left = background().map(|left| (left.items.len(), left.as_of, left.live));
        say(&mut server, notification("item/completed", &item(&command))).await;
        until("it was never over", || background().is_none()).await;
        left
    });
    assert_eq!(left, Some((1, None, true)));
}

#[test]
fn logs_whose_tools_its_server_couldnt_start_and_goes_on_with_what_comes_after() {
    let f = fixture();
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for thread in [STUB_SESSION, "t-new"] {
            let failed = json!({
                "threadId": thread, "name": "bazhen", "status": "failed",
                "error": "No such file or directory (os error 2)",
            });
            let failed = notification("mcpServer/startupStatus/updated", &failed);
            say(&mut server, failed).await;
        }
        let turn =
            json!({ "threadId": STUB_SESSION, "turn": { "id": "u-2", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &turn)).await;
        until("the turn was recorded", || {
            f.activity() == Some(ActivityValue::Working)
        })
        .await;
    });
    let tools = "has none of Bazhen's tools: codex couldn't start them: No such file or directory \
                 (os error 2)";
    assert_eq!(
        [
            said.times(&format!("the agent on session t-new {tools}")),
            said.times(tools)
        ],
        [1, 2],
        "{}",
        said.text()
    );
}

#[test]
fn picks_up_the_served_agents_session_on_the_model_and_in_the_mode_its_launch_named() {
    let f = fixture_launched(
        Hooks::default(),
        Some("gpt-5.5"),
        Some(bazhen_protocol::agents::PermissionMode::ReadOnly),
    );
    let picked = runtime().block_on(async { f.picked_up().await.1 });
    let config = &picked["config"];
    assert_eq!(
        (
            &config["model"],
            &config["approval_policy"],
            &config["sandbox_mode"]
        ),
        (&json!("gpt-5.5"), &json!("never"), &json!("read-only"))
    );
}

/// The human's answer goes to the request on the connection it came on, and the TUI hearing it
/// too settles nothing more.
#[test]
fn answers_an_approval_its_server_asks_on_the_connection_it_came_on() {
    let f = fixture();
    let (offered, answered, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, approval(7, "call-1")).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let offered = actions(&f);
        let answered = decide(&f, &f.items()[0], "answer-1", "allow").await;
        let sent = frame(&mut server).await;
        let resolved = json!({ "threadId": STUB_SESSION, "requestId": 7 });
        say(
            &mut server,
            notification("serverRequest/resolved", &resolved),
        )
        .await;
        // Told in order, so the resolution is done with once the turn is recorded.
        let turn =
            json!({ "threadId": STUB_SESSION, "turn": { "id": "u-1", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &turn)).await;
        until("the turn was recorded", || {
            f.activity() == Some(ActivityValue::Working)
        })
        .await;
        (offered, answered, sent)
    });
    assert_eq!(
        (offered, answered, sent),
        (vec![json!(["allow", "deny"])], 200, decided(7, "accept"))
    );
    assert_eq!(
        (f.open_items(), f.of("attention.answered"), f.closed()),
        (0, vec![json!({ "decision": "allow" })], vec![])
    );
}

/// The server's request `id` to approve the call `call`, as the connection `on` hands it in, read
/// on a task of its own; the open items a reader could see before they were held meanwhile.
async fn asked_on(f: &Fixture, id: u64, call: &str, on: Rpc) -> Vec<AttentionId> {
    let request = approval(id, call);
    let message = Inbound::Request {
        id: RequestId::Number(id.into()),
        method: request["method"].as_str().unwrap().to_owned(),
        params: Some(request["params"].clone()),
    };
    let (shared, clocks) = (f.shared.clone(), f.clocks());
    let task = TaskTracker::new()
        .spawn(async move { super::inbound(&shared, &clocks, message, on).await });
    let approvals = &f.shared.hooks.approvals;
    let unheld = crate::agents_testing::seen_unheld(&f.shared.store, approvals, &f.agent, || {
        task.is_finished()
    })
    .await;
    task.await.unwrap().unwrap();
    unheld
}

/// The item a request opens holds it from the job that opens it: no reader sees it open with
/// nothing to answer, and the human's answer goes to the request.
#[test]
fn holds_the_request_an_approval_opens_on_as_it_opens() {
    let f = fixture();
    let (unheld, offered, answered, sent) = runtime().block_on(async {
        let (_first, _) = f.picked_up().await;
        let (on, _inbox, mut server, _dir) = connection(&f).await;
        let unheld = asked_on(&f, 7, "call-1", on).await;
        let offered = actions(&f);
        let answered = decide(&f, &f.items()[0], "answer-1", "allow").await;
        (unheld, offered, answered, frame(&mut server).await)
    });
    assert_eq!(
        (unheld, offered, answered, sent),
        (
            vec![],
            vec![json!(["allow", "deny"])],
            200,
            decided(7, "accept")
        )
    );
}

/// A request its server asks again replaces the one held, in the job that marks its item asked
/// again: no reader sees the item with nothing to answer, nor answers the one it held, which the
/// server may no longer wait on.
#[test]
fn holds_a_request_asked_again_as_its_item_is_marked_asked_again() {
    let f = fixture();
    let (unheld, answered, sent) = runtime().block_on(async {
        let (mut first, _) = f.picked_up().await;
        say(&mut first, approval(7, "call-1")).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let (on, _inbox, mut second, _dir) = connection(&f).await;
        let unheld = asked_on(&f, 8, "call-1", on).await;
        let answered = decide(&f, &f.items()[0], "answer-1", "allow").await;
        (unheld, answered, frame(&mut second).await)
    });
    assert_eq!(
        (unheld, answered, sent),
        (vec![], 200, decided(8, "accept"))
    );
}

/// Each request is answered once: by the first key that answers its item, again by that key
/// without a second answer, and never by another.
#[test]
fn answers_each_request_its_server_asks_once() {
    let f = fixture();
    let (answered, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, approval(7, "call-1")).await;
        say(&mut server, approval(8, "call-2")).await;
        let held = json!(["allow", "deny"]);
        offering(&f, &[held.clone(), held]).await;
        let items = f.items();
        let answered = [
            decide(&f, &items[0], "answer-1", "allow").await,
            decide(&f, &items[0], "answer-2", "deny").await,
            decide(&f, &items[0], "answer-1", "allow").await,
            decide(&f, &items[1], "answer-3", "deny").await,
        ];
        (
            answered,
            [frame(&mut server).await, frame(&mut server).await],
        )
    });
    assert_eq!(answered, [200, 409, 200, 200]);
    assert_eq!(sent, [decided(7, "accept"), decided(8, "decline")]);
}

/// A request the TUI answered first is answered by nothing the human sends after, its item
/// settled by the request, though no agent is on its thread now.
#[test]
fn answers_nothing_the_tui_answered_first() {
    let f = fixture();
    let (answered, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, approval(7, "call-1")).await;
        say(&mut server, approval(8, "call-2")).await;
        let held = json!(["allow", "deny"]);
        offering(&f, &[held.clone(), held]).await;
        let items = f.items();
        f.moved_to("elsewhere").await;
        let resolved = json!({ "threadId": STUB_SESSION, "requestId": 7 });
        say(
            &mut server,
            notification("serverRequest/resolved", &resolved),
        )
        .await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let answered = [
            decide(&f, &items[0], "answer-1", "allow").await,
            decide(&f, &items[1], "answer-2", "allow").await,
        ];
        (answered, frame(&mut server).await)
    });
    assert_eq!(
        (answered, sent, f.closed()),
        (
            [409, 200],
            decided(8, "accept"),
            vec![json!("answered_in_tui")]
        )
    );
}

/// A request is answered only on the connection it came on: once that ends, its item offers
/// nothing until the server asks it again on the next, whose request the answer goes to; one it
/// doesn't ask again is stale.
#[test]
fn answers_a_request_on_the_connection_its_server_asked_it_on_last() {
    let f = fixture();
    let (gone, again, answered, sent) = runtime().block_on(async {
        let listener = f.started();
        let (mut server, _) = f.pickup(&listener, &[]).await;
        say(&mut server, approval(7, "call-1")).await;
        say(&mut server, approval(8, "call-2")).await;
        let held = json!(["allow", "deny"]);
        offering(&f, &[held.clone(), held]).await;
        let items = f.items();
        drop(server);
        offering(&f, &[json!([]), json!([])]).await;
        let gone = decide(&f, &items[0], "answer-1", "allow").await;
        let (mut server, _) = f.pickup(&listener, &[approval(12, "call-1")]).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let again = (f.items() == items[..1], actions(&f));
        let answered = decide(&f, &items[0], "answer-2", "allow").await;
        (gone, again, answered, frame(&mut server).await)
    });
    assert_eq!(gone, 409);
    assert_eq!(again, (true, vec![json!(["allow", "deny"])]));
    assert_eq!((answered, sent), (200, decided(12, "accept")));
    assert_eq!(
        (f.of("attention.opened").len(), f.closed()),
        (2, vec![json!("stale")])
    );
}

/// The server asks again each request it still holds once a new connection is up, so the
/// pickup of a session on the same connection stales nothing.
#[test]
fn stales_nothing_its_server_asked_on_the_connection_still_up() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-1"))],
        Some((&session, Some(&f.agent))),
    );
    f.heard(Event::Connected(vec![]));
    let kept = f.open_items();
    f.heard(Event::Disconnected(vec![]));
    f.heard(Event::Connected(vec![]));
    assert_eq!(
        (kept, f.open_items(), f.closed()),
        (1, 0, vec![json!("stale")])
    );
}

/// A session picked up again on the connection up asks again only its own requests, so the
/// pickup stales nothing, however long ago what is open was asked.
#[test]
fn stales_nothing_when_a_session_is_picked_up_again() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-1"))],
        Some((&session, Some(&f.agent))),
    );
    f.heard(Event::Disconnected(vec![]));
    f.heard(Event::Reloaded(vec![on_thread(
        "t-other",
        Observed::Resumed,
    )]));
    assert_eq!((f.open_items(), f.closed()), (1, Vec::<Value>::new()));
}

fn question(call: &str) -> Observed {
    Observed::QuestionAsked {
        key: ToolKey {
            key: call.to_owned(),
            caller: None,
            prompt_id: None,
        },
        summary: "Pick one".to_owned(),
        asks: Vec::new(),
        here: false,
    }
}

/// A question only the TUI can answer is one item however often its server asks it, and stale
/// once a new connection is up without it.
#[test]
fn opens_a_question_its_server_asks_again_once_and_stales_one_it_does_not() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    let routed = Some((&session, Some(&f.agent)));
    let asks = |calls: &[&str]| {
        let told = calls
            .iter()
            .map(|call| on_thread(STUB_SESSION, question(call)));
        f.told(told.collect(), routed);
    };
    asks(&["ask-1", "ask-2"]);
    f.heard(Event::Disconnected(vec![]));
    asks(&["ask-1"]);
    f.heard(Event::Connected(vec![]));
    assert_eq!(
        (f.of("attention.opened").len(), f.open_items(), f.closed()),
        (2, 1, vec![json!("stale")])
    );
}

/// A request its server asks again where it can't be routed, as on a session two agents are on,
/// leaves the item it opened to go stale.
#[test]
fn stales_an_approval_its_server_asks_again_on_a_session_two_agents_are_on() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-1"))],
        Some((&session, Some(&f.agent))),
    );
    f.launched("k-2", "two");
    f.heard(Event::Disconnected(vec![]));
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-1"))],
        Some((&session, None)),
    );
    f.heard(Event::Connected(vec![]));
    assert_eq!(
        (f.of("attention.opened").len(), f.open_items(), f.closed()),
        (1, 0, vec![json!("stale")])
    );
}

/// A request its server asks again on the same connection, where it can't be routed, as on a
/// session two agents are on, holds nothing of the one it held: the server may no longer answer
/// that one, so the human's answer is refused, and nothing is sent.
#[test]
fn answers_nothing_for_a_request_asked_again_on_its_connection_where_it_cant_be_routed() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    // Under the key Codex gives the call on its thread, as the request asked again names it.
    let first_asked = Observed::ApprovalAsked {
        key: ToolKey {
            key: json!([STUB_SESSION, "call-1"]).to_string(),
            caller: None,
            prompt_id: None,
        },
        summary: "Run ls".to_owned(),
        detail: None,
        input: None,
    };
    f.told(
        vec![on_thread(STUB_SESSION, first_asked)],
        Some((&session, Some(&f.agent))),
    );
    f.launched("k-2", "two");
    let (answered, sent) = runtime().block_on(async {
        let (on, _inbox, mut server, _dir) = connection(&f).await;
        let item = f.items().remove(0);
        let first = approval(7, "call-1");
        let held = ServerHold {
            on: on.clone(),
            id: RequestId::Number(7.into()),
            method: first["method"].as_str().unwrap().to_owned(),
        };
        f.shared
            .hooks
            .approvals
            .hold(&AttentionId::parse(&item).unwrap(), Responder::Server(held));
        let again = approval(8, "call-1");
        let message = Inbound::Request {
            id: RequestId::Number(8.into()),
            method: again["method"].as_str().unwrap().to_owned(),
            params: Some(again["params"].clone()),
        };
        // Kept open, as the channel keeps it, so that nothing heard is nothing sent.
        let _open = on.clone();
        super::inbound(&f.shared, &f.clocks(), message, on)
            .await
            .unwrap();
        let answered = decide(&f, &item, "answer-1", "allow").await;
        let sent = tokio::time::timeout(QUIET, heard(&mut server)).await.ok();
        (answered, sent)
    });
    assert_eq!((answered, sent), (409, None));
    assert_eq!((f.of("attention.opened").len(), f.open_items()), (1, 1));
}

/// A reply to a question its server asks is that request's answer, the human's text, and no
/// mail.
#[test]
fn answers_a_question_its_server_asks_with_the_humans_text() {
    let f = fixture();
    let (offered, replied, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, user_input(11)).await;
        offering(&f, &[json!(["reply"])]).await;
        let offered = actions(&f);
        let replied = reply(&f, &f.items()[0], None, "main").await;
        (offered, replied, frame(&mut server).await)
    });
    let answers = json!({ "q-1": { "answers": ["main"] } });
    assert_eq!(
        (offered, replied.0, &replied.1["messageId"], sent),
        (
            vec![json!(["reply"])],
            200,
            &Value::Null,
            json!({ "id": 11, "result": { "answers": answers } })
        )
    );
    assert_eq!(
        (f.closed(), f.of("mailbox.queued")),
        (vec![json!("replied")], vec![])
    );
}

/// A reply its harness can no longer answer is refused and undone: the item stays open, nothing
/// is sent, and nothing is recorded closed.
#[test]
fn keeps_a_question_open_and_sends_nothing_when_its_harness_cant_answer_it() {
    let f = fixture();
    let (replied, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, user_input(11)).await;
        offering(&f, &[json!(["reply"])]).await;
        // Told of a thread no agent is on, the harness lets go of what it held there.
        f.moved_to("elsewhere").await;
        let (on, _inbox, _other, _dir) = connection(&f).await;
        let turn = Inbound::Notification {
            method: "turn/started".to_owned(),
            params: Some(json!({ "threadId": STUB_SESSION, "turn": { "id": "u-1" } })),
        };
        super::inbound(&f.shared, &f.clocks(), turn, on)
            .await
            .unwrap();
        f.moved_to(STUB_SESSION).await;
        let replied = reply(&f, &f.items()[0], None, "main").await.0;
        let sent = tokio::time::timeout(QUIET, heard(&mut server)).await.ok();
        (replied, sent)
    });
    assert_eq!((replied, sent), (409, None));
    assert_eq!(
        (f.open_items(), f.closed(), f.of("mailbox.queued")),
        (1, vec![], vec![])
    );
}

/// An agent can't answer a question its server asks, as it can't an approval: only the human.
#[test]
fn refuses_an_agents_reply_to_a_question_its_server_asks() {
    let f = fixture();
    let (refused, replied, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, user_input(11)).await;
        offering(&f, &[json!(["reply"])]).await;
        let id = f.items()[0].clone();
        let refused = reply(&f, &id, Some(&f.agent), "yes").await.0;
        let replied = reply(&f, &id, None, "main").await.0;
        (refused, replied, frame(&mut server).await)
    });
    let answers = json!({ "q-1": { "answers": ["main"] } });
    assert_eq!(
        (refused, replied, sent),
        (
            403,
            200,
            json!({ "id": 11, "result": { "answers": answers } })
        )
    );
}

#[test]
fn closes_an_approval_its_server_settled_for_the_reason_it_gives() {
    let f = fixture();
    let on_session = |fact| Keyed {
        key: Key::Session(SessionKey(STUB_SESSION.to_owned())),
        gate: Gate::None,
        fact,
    };
    let hows = [
        Settled::AnsweredInTui,
        Settled::Superseded,
        Settled::AgentClosed,
        Settled::Stale,
    ];
    runtime().block_on(async {
        for (n, how) in hows.into_iter().enumerate() {
            let key = ToolKey {
                key: format!("call-{n}"),
                caller: None,
                prompt_id: None,
            };
            let asked = Observed::ApprovalAsked {
                key: key.clone(),
                summary: "Run ls".to_owned(),
                detail: None,
                input: None,
            };
            let settled = Observed::ApprovalSettled { key, how };
            let told = vec![on_session(asked), on_session(settled)];
            f.shared
                .hooks
                .channel(
                    &f.shared,
                    &ServerId::own(HarnessId::Codex),
                    told,
                    None,
                    None,
                )
                .await
                .unwrap();
        }
    });
    let reasons: Vec<_> = f
        .of("attention.closed")
        .iter()
        .map(|closed| closed["reason"].clone())
        .collect();
    assert_eq!(
        reasons,
        ["answered_in_tui", "superseded", "agent_closed", "stale"].map(|r| json!(r))
    );
}

/// What `/v1/state` offers for each open item, oldest first.
fn actions(f: &Fixture) -> Vec<Value> {
    let items = crate::agents_testing::items(&f.shared);
    items
        .iter()
        .filter(|item| item.state == bazhen_protocol::mail::AttentionState::Open)
        .map(|item| json!(item.actions))
        .collect()
}

#[test]
fn picks_up_each_served_agent_on_its_session_with_what_its_launch_set() {
    let f = fixture();
    let bound = read_bound(&f.shared.store, &ServerId::own(HarnessId::Codex)).unwrap();
    let picked: Vec<_> = bound
        .into_iter()
        .map(|b| (b.agent, b.session.id, b.launch))
        .collect();
    assert_eq!(
        picked,
        [(
            f.agent.clone(),
            STUB_SESSION.to_owned(),
            LaunchRequest {
                cwd: format!("{}/repo", f.home),
                theme: Some(bazhen_protocol::shells::TuiTheme::Dark),
                instructions: None,
                instructions_file: None,
                instructions_changed: false,
                name: Some("rev".to_owned()),
                compact_window_tokens: Some(200_000),
                model: None,
                effort: None,
                permission_mode: None,
                agent: Some(f.agent.clone()),
                launcher: None,
                folder: None,
                remote: None,
                skills: None,
            }
        )]
    );
    assert_eq!(
        read_bound(&f.shared.store, &ServerId::own(HarnessId::ClaudeCode)).unwrap(),
        []
    );
}

#[test]
fn picks_up_the_other_served_agents_when_one_has_a_launch_that_cant_be_read() {
    let f = fixture();
    let other = f.launched("k-2", "other");
    f.set_on(&other, "permission_mode = 'plan'");
    let picked: Vec<_> = read_bound(&f.shared.store, &ServerId::own(HarnessId::Codex))
        .unwrap()
        .into_iter()
        .map(|b| b.agent)
        .collect();
    assert_eq!(picked, std::slice::from_ref(&f.agent));
}

#[test]
fn picks_up_an_agent_stored_with_an_empty_name_as_one_with_none() {
    let f = fixture();
    f.set("name = ''");
    let bound = read_bound(&f.shared.store, &ServerId::own(HarnessId::Codex)).unwrap();
    let names: Vec<_> = bound.into_iter().map(|b| b.launch.name).collect();
    assert_eq!(names, [None]);
}

#[test]
fn launches_a_codex_agent_on_the_thread_its_server_starts_over_the_channel() {
    let f = fixture();
    // No agent served, so nothing but the launch connects.
    f.set("state = 'closed'");
    let (cwd, bound) = runtime().block_on(async {
        let listener = f.started();
        let mut launched = f.launching("k-2");
        let server = tokio::select! {
            server = f.handshaken(&listener) => Some(server),
            _ = &mut launched => None,
        };
        let Some(mut server) = server else {
            return (None, None);
        };
        let params = started_thread(&mut server, "t-new").await;
        let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
        (Some(params["cwd"].clone()), f.bound_to(&agent))
    });
    assert_eq!(
        (cwd, bound),
        (
            Some(json!(format!("{}/repo", f.home))),
            Some("t-new".to_owned())
        )
    );
}

#[test]
fn connects_again_for_an_agent_bound_after_the_connection_its_launch_made_ended() {
    let f = fixture();
    f.set("state = 'closed'");
    let gate = Arc::new(Semaphore::new(0));
    let held = crate::terminals::fake::Held::gated(Arc::clone(&gate));
    f.fake.set(|state| state.hold_creates = Some(held));
    let resumed = runtime().block_on(async {
        // Never connecting again of its own accord, so only the launch can connect it.
        let listener = f.started_retrying(NEVER);
        let launched = f.launching("k-2");
        let mut server = f.handshaken(&listener).await;
        started_thread(&mut server, "t-new").await;
        // Ended while its terminal is created, when no agent is bound yet to connect again for.
        drop(server);
        until("the connection was let go", || f.unconnected()).await;
        gate.add_permits(1);
        within(LIMIT, launched).await.unwrap().unwrap();
        let again = tokio::time::timeout(LIMIT, f.handshaken(&listener)).await;
        match again {
            Ok(mut server) => Some(heard(&mut server).await),
            Err(_) => None,
        }
    });
    let resumed = resumed.map(|r| (r["method"].clone(), r["params"]["threadId"].clone()));
    assert_eq!(resumed, Some((json!("thread/resume"), json!("t-new"))));
}

#[test]
fn refuses_a_launch_over_a_server_before_the_channels_start_recording_nothing() {
    let f = fixture();
    let before = f.events();
    let refused = runtime().block_on(async { f.launching("k-2").await.unwrap() });
    assert_eq!(
        (refused.map(|r| r.agent_id), f.events()),
        (Err(AgentError::Unavailable(NO_CHANNEL.to_owned())), before)
    );
}

#[test]
fn records_no_more_than_the_first_128_bytes_of_the_version_its_server_names() {
    let f = fixture();
    // Two bytes each, so the 128th byte ends one.
    let named = "\u{e9}".repeat(100);
    let versions = runtime().block_on(async {
        let told = Event::Version(Some(named.clone()));
        super::heard(&f.shared, &f.clocks(), told).await.unwrap();
        f.of("environment.harness_version")
    });
    let recorded: Vec<_> = versions.iter().map(|v| v["version"].clone()).collect();
    assert_eq!(recorded, [json!("\u{e9}".repeat(64))]);
}

#[test]
fn records_the_version_its_server_answers_on_once_for_each_change() {
    let f = fixture();
    let versions = runtime().block_on(async {
        let _picked = f.picked_up().await;
        until("the version was recorded", || {
            !f.of("environment.harness_version").is_empty()
        })
        .await;
        for told in [None, Some("1.2.3"), Some("1.3.0")] {
            let told = Event::Version(told.map(str::to_owned));
            super::heard(&f.shared, &f.clocks(), told).await.unwrap();
        }
        f.of("environment.harness_version")
    });
    assert_eq!(
        versions,
        [
            json!({ "harness": "codex", "version": "1.2.3", "previous": null }),
            json!({ "harness": "codex", "version": "1.3.0", "previous": "1.2.3" }),
        ]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn respawns_a_codex_agent_on_its_thread_resumed_over_the_channel() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = fixture();
    f.set("state = 'closed'");
    let resumed = runtime().block_on(async {
        let listener = f.started();
        let launched = f.launching("k-2");
        let mut server = f.handshaken(&listener).await;
        started_thread(&mut server, "t-new").await;
        let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
        let generation = f.exited(&agent).await;
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let respawn = RespawnAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation,
            launcher_digest: None,
        };
        let mut respawned = f.tracker.spawn(async move {
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(async {}) };
            agents
                .respawn(agent.as_str(), &respawn, None, replaced)
                .await
        });
        let asked = tokio::select! {
            asked = heard(&mut server) => asked,
            _ = &mut respawned => return None,
        };
        let thread = json!({ "id": asked["params"]["threadId"], "status": { "type": "idle" } });
        let resumed = json!({ "id": asked["id"], "result": { "thread": thread } });
        say(&mut server, resumed).await;
        within(LIMIT, respawned).await.unwrap().unwrap();
        Some((asked["method"].clone(), asked["params"]["threadId"].clone()))
    });
    assert_eq!(resumed, Some((json!("thread/resume"), json!("t-new"))));
}

#[test]
fn relaunches_a_lost_codex_agent_on_its_thread_resumed_over_the_channel() {
    let f = fixture();
    f.set("state = 'closed'");
    let resumed = runtime().block_on(async {
        let listener = f.started();
        let launched = f.launching("k-2");
        let mut server = f.handshaken(&listener).await;
        started_thread(&mut server, "t-new").await;
        let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
        let generation = f.lost(&agent).await;
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let relaunch = RelaunchAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation,
            fresh: None,
            launcher_digest: None,
        };
        let mut relaunched = f.tracker.spawn(async move {
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(async {}) };
            agents
                .relaunch(agent.as_str(), &relaunch, None, replaced)
                .await
        });
        let asked = tokio::select! {
            asked = heard(&mut server) => asked,
            _ = &mut relaunched => return None,
        };
        let thread = json!({ "id": asked["params"]["threadId"], "status": { "type": "idle" } });
        let resumed = json!({ "id": asked["id"], "result": { "thread": thread } });
        say(&mut server, resumed).await;
        within(LIMIT, relaunched).await.unwrap().unwrap();
        Some((asked["method"].clone(), asked["params"]["threadId"].clone()))
    });
    assert_eq!(resumed, Some((json!("thread/resume"), json!("t-new"))));
}

fn on_thread(thread: &str, fact: Observed) -> Keyed {
    Keyed {
        key: Key::Session(SessionKey(thread.to_owned())),
        gate: Gate::None,
        fact,
    }
}

fn asked(call: &str) -> Observed {
    Observed::ApprovalAsked {
        key: ToolKey {
            key: call.to_owned(),
            caller: None,
            prompt_id: None,
        },
        summary: "Run ls".to_owned(),
        detail: None,
        input: None,
    }
}

fn taken(message: &MessageId) -> Observed {
    Observed::MailTaken {
        message_id: message.as_str().to_owned(),
    }
}

/// A report's facts of the session it was routed to go to the agent it was routed to, read once:
/// not to the agent the session is bound to when each is applied, nor to one bound since.
#[test]
fn applies_the_facts_of_the_session_a_report_was_routed_to_to_the_agent_it_was_routed_to() {
    let f = fixture();
    let session = SessionKey(STUB_SESSION.to_owned());
    // Moved off the session since the report was routed to it.
    f.set("external_ref = json_set(external_ref, '$.id', 't-moved')");
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-1"))],
        Some((&session, Some(&f.agent))),
    );
    let routed = f.open_items();
    // Bound to it since the report was routed to no agent.
    f.set("external_ref = json_set(external_ref, '$.id', 'stub-session-1')");
    f.told(
        vec![on_thread(STUB_SESSION, asked("call-2"))],
        Some((&session, None)),
    );
    assert_eq!((routed, f.open_items()), (1, 1));
}

/// An update of the account's limits goes to every agent the server serves, a starting one and
/// two on one session alike, and to none it doesn't, one bound to no session of its.
#[test]
fn gives_the_accounts_limits_to_every_agent_its_server_serves() {
    let f = fixture();
    let (bob, carol, dan) = (
        f.launched("k-2", "bob"),
        f.launched("k-3", "carol"),
        f.launched("k-4", "dan"),
    );
    f.set_on(&carol, "state = 'starting'");
    f.set_on(&dan, "external_ref = NULL");
    let spent = UsageLimit {
        window: "codex.primary".to_owned(),
        used_percent: 12.0,
        resets_at: Some("2025-11-13T03:13:20.000Z".to_owned()),
    };
    let update = Keyed {
        key: Key::Account,
        gate: Gate::None,
        fact: Observed::AccountLimits(vec![spent.clone()]),
    };
    f.told(vec![update], None);
    let got = [&f.agent, &bob, &carol, &dan].map(|agent| f.limits_of(agent));
    let given = Some(vec![spent]);
    assert_eq!(got, [given.clone(), given.clone(), given, None]);
}

#[test]
fn counts_the_tokens_of_a_thread_to_the_agent_on_it_and_of_a_thread_with_none_to_nobody() {
    let f = fixture();
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        "external_ref = json_set(external_ref, '$.id', 't-bob')",
    );
    let output = |output_tokens| Spend {
        output_tokens,
        ..Spend::default()
    };
    let spent = |total, fresh| {
        Observed::Spent(Spent {
            model: None,
            total: output(total),
            fresh: output(fresh),
        })
    };
    f.told(
        vec![
            on_thread(STUB_SESSION, spent(5, 5)),
            on_thread("t-bob", spent(75, 15)),
            on_thread("t-none", spent(9, 9)),
            on_thread(STUB_SESSION, spent(5, 5)),
            on_thread(STUB_SESSION, spent(12, 7)),
        ],
        None,
    );
    let counted: Vec<(String, i64)> = rusqlite::Connection::open(f.dir.path().join("bazhen.db"))
        .unwrap()
        .prepare("SELECT agent_id, sum(output_tokens) FROM agent_costs GROUP BY agent_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut given = vec![(f.agent.to_string(), 12), (bob.to_string(), 15)];
    given.sort();
    assert_eq!(counted, given);
}

/// A message a turn took is confirmed by the message: on the session its agent alone is on, or on
/// one no agent is on once Codex held it. Not on one another agent is on, or two are, nor one
/// queued for an agent gone or of another harness, and one confirmed already is left so.
#[test]
fn confirms_a_message_a_turn_took_where_its_agent_alone_could_have_taken_it() {
    let f = fixture();
    let bob = f.launched("k-2", "bob");
    let carol = f.launched("k-3", "carol");
    f.set_on(
        &bob,
        "external_ref = json_set(external_ref, '$.id', 't-bob')",
    );
    f.set_on(
        &carol,
        "external_ref = json_set(external_ref, '$.id', 't-carol')",
    );
    let own = f.queued(&f.agent, false);
    let held_off = f.queued(&f.agent, true);
    let queued_off = f.queued(&f.agent, false);
    let bobs = f.queued(&bob, true);
    let gone = f.queued(&carol, true);
    f.set_on(&carol, "state = 'exited'");
    let elsewhere = f.queued(&bob, true);
    let shared = f.queued(&f.agent, true);
    f.told(
        vec![
            on_thread(STUB_SESSION, taken(&own)),
            on_thread("t-none", taken(&held_off)),
            on_thread("t-none", taken(&queued_off)),
            on_thread(STUB_SESSION, taken(&bobs)),
            on_thread("t-none", taken(&gone)),
        ],
        None,
    );
    // Bob is of another harness now, with a message Codex held.
    f.set_on(&bob, "harness = 'claude-code'");
    f.told(vec![on_thread("t-none", taken(&elsewhere))], None);
    // Bob back on Codex, on the agent's session: two are on it.
    f.set_on(
        &bob,
        "harness = 'codex', external_ref = json_set(external_ref, '$.id', 'stub-session-1')",
    );
    f.told(vec![on_thread(STUB_SESSION, taken(&shared))], None);
    let states = [
        &own,
        &held_off,
        &queued_off,
        &bobs,
        &gone,
        &elsewhere,
        &shared,
    ]
    .map(|message| f.state_of(message));
    assert_eq!(
        states,
        [
            MailboxState::Delivered,
            MailboxState::Delivered,
            MailboxState::Queued,
            MailboxState::QueuedInCodex,
            MailboxState::QueuedInCodex,
            MailboxState::QueuedInCodex,
            MailboxState::QueuedInCodex
        ]
    );
}

/// A message taken again, confirmed already, is no error: the report's facts after it are applied.
#[test]
fn applies_the_facts_after_a_message_taken_again() {
    let f = fixture();
    let own = f.queued(&f.agent, false);
    f.told(vec![on_thread(STUB_SESSION, taken(&own))], None);
    let again = f.try_told(
        vec![
            on_thread(STUB_SESSION, taken(&own)),
            on_thread(STUB_SESSION, asked("call-1")),
        ],
        None,
    );
    assert_eq!(
        (again, f.state_of(&own), f.open_items()),
        (Ok(()), MailboxState::Delivered, 1)
    );
}

/// The activities recorded of the agent, oldest first.
fn activities(f: &Fixture) -> Vec<Value> {
    f.of("agent.activity")
        .into_iter()
        .map(|activity| activity["value"].clone())
        .collect()
}

fn status_of(thread: &str, status: &str) -> Value {
    json!({ "threadId": thread, "status": { "type": status } })
}

/// Answers the next request, a resume of the agent's thread, with the thread `status`; when it
/// came, from `began`.
async fn resumed(server: &mut Server, status: &str, began: std::time::Instant) -> Duration {
    let resume = heard(server).await;
    let at = began.elapsed();
    assert_eq!(resume["method"], "thread/resume", "{resume}");
    let thread = json!({ "id": STUB_SESSION, "status": { "type": status } });
    say(
        server,
        json!({ "id": resume["id"], "result": { "thread": thread } }),
    )
    .await;
    if status != "notLoaded" {
        left_nothing(server).await;
    }
    at
}

/// The server unloads the agent's thread, and the daemon has heard of it.
async fn unload(f: &Fixture, server: &mut Server) {
    unload_of(f, server, STUB_SESSION).await;
}

/// The same, of the thread `thread`.
async fn unload_of(f: &Fixture, server: &mut Server, thread: &str) {
    let unloaded = status_of(thread, "notLoaded");
    say(server, notification("thread/status/changed", &unloaded)).await;
    applied_so_far(f, server).await;
}

/// Binds the agent to thread `thread`, as a move to it would.
async fn rebind(f: &Fixture, thread: &str) {
    let (agent, thread) = (f.agent.clone(), thread.to_owned());
    f.shared
        .store
        .run(move |store| {
            store.write(|w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET external_ref = json_set(external_ref, '$.id', ?) \
                     WHERE id = ?",
                    [thread.as_str(), agent.as_str()],
                )?;
                Ok::<_, AppendError>(())
            })
        })
        .await
        .unwrap()
        .unwrap();
}

/// Whether `server` hears nothing within `wait`.
async fn hears_nothing(server: &mut Server, wait: Duration) -> bool {
    tokio::time::timeout(wait, heard(server)).await.is_err()
}

#[test]
fn picks_up_a_thread_its_server_unloaded_after_1_s_then_2_s_more_and_applies_what_it_holds() {
    let f = fixture();
    let (at, activity) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        let began = std::time::Instant::now();
        unload(&f, &mut server).await;
        let first = resumed(&mut server, "notLoaded", began).await;
        let second = resumed(&mut server, "active", began).await;
        until("the pickup was never applied", || {
            f.activity() == Some(ActivityValue::Working)
        })
        .await;
        ([first.as_secs(), second.as_secs()], f.activity())
    });
    assert_eq!((at, activity), ([1, 3], Some(ActivityValue::Working)));
}

#[test]
fn applies_what_its_server_sent_before_an_unloaded_threads_pickup_ahead_of_it() {
    let f = fixture();
    let activities = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        unload(&f, &mut server).await;
        let before = activities(&f).len();
        let resume = heard(&mut server).await;
        assert_eq!(resume["method"], "thread/resume", "{resume}");
        let turn =
            json!({ "threadId": STUB_SESSION, "turn": { "id": "u-1", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &turn)).await;
        // Failed, the pickup's activity is told apart from the turn's whichever comes first.
        let thread = json!({ "id": STUB_SESSION, "status": { "type": "systemError" } });
        say(
            &mut server,
            json!({ "id": resume["id"], "result": { "thread": thread } }),
        )
        .await;
        left_nothing(&mut server).await;
        until("the turn and the pickup were never applied", || {
            activities(&f).len() >= before + 2
        })
        .await;
        activities(&f)
    });
    assert!(
        activities.ends_with(&[json!("working"), json!("failed")]),
        "{activities:?}"
    );
}

#[test]
fn stops_picking_up_an_unloaded_thread_once_its_agent_is_on_another() {
    let f = fixture();
    let heard_nothing = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        unload(&f, &mut server).await;
        rebind(&f, "thread-other").await;
        hears_nothing(&mut server, Duration::from_millis(2500)).await
    });
    assert!(heard_nothing);
}

#[test]
fn picks_up_a_thread_unloaded_again_on_the_clock_already_running_for_it() {
    let f = fixture();
    let at = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        let began = std::time::Instant::now();
        unload(&f, &mut server).await;
        resumed(&mut server, "notLoaded", began).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        unload(&f, &mut server).await;
        let at = resumed(&mut server, "idle", began).await.as_secs();
        // The second unload came before the try that loaded it: nothing is asked after.
        (
            at,
            hears_nothing(&mut server, Duration::from_millis(1500)).await,
        )
    });
    assert_eq!(at, (3, true));
}

#[test]
fn picks_up_the_thread_its_agent_moved_to_once_that_one_unloads_too() {
    let f = fixture();
    let resumed = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        unload(&f, &mut server).await;
        rebind(&f, "thread-other").await;
        unload_of(&f, &mut server, "thread-other").await;
        // Within a new clock's first wait, not a doubled one.
        let next = tokio::time::timeout(Duration::from_millis(1500), heard(&mut server)).await;
        next.ok().map(|resume| resume["params"]["threadId"].clone())
    });
    assert_eq!(resumed, Some(json!("thread-other")));
}

#[test]
fn picks_up_a_thread_unloaded_again_while_its_pickup_was_under_way() {
    let f = fixture();
    let again = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        unload(&f, &mut server).await;
        let resume = heard(&mut server).await;
        assert_eq!(resume["method"], "thread/resume", "{resume}");
        // Unloaded again, and heard, before the server answers the pickup with the thread loaded.
        unload(&f, &mut server).await;
        let thread = json!({ "id": STUB_SESSION, "status": { "type": "idle" } });
        say(
            &mut server,
            json!({ "id": resume["id"], "result": { "thread": thread } }),
        )
        .await;
        // Within a new clock's first wait, not a doubled one.
        let next = tokio::time::timeout(Duration::from_millis(1500), heard(&mut server)).await;
        next.ok().map(|resume| resume["method"].clone())
    });
    assert_eq!(again, Some(json!("thread/resume")));
}

#[test]
fn stops_picking_up_an_unloaded_thread_once_its_connection_ends() {
    let f = fixture();
    let heard_nothing = runtime().block_on(async {
        let listener = f.started_retrying(Duration::from_millis(100));
        let mut server = f.handshaken(&listener).await;
        resumed(&mut server, "idle", std::time::Instant::now()).await;
        unload(&f, &mut server).await;
        drop(server);
        let mut again = f.handshaken(&listener).await;
        resumed(&mut again, "idle", std::time::Instant::now()).await;
        hears_nothing(&mut again, Duration::from_millis(2500)).await
    });
    assert!(heard_nothing);
}

#[test]
fn ends_the_clock_picking_up_an_unloaded_thread_as_soon_as_the_daemon_stops() {
    let f = fixture();
    let took = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        unload(&f, &mut server).await;
        let stopped = std::time::Instant::now();
        f.stop.cancel();
        f.tracker.close();
        within(LIMIT, f.tracker.wait()).await;
        drop(server);
        stopped.elapsed()
    });
    assert!(took < Duration::from_millis(500), "{took:?}");
}

/// The Codex thread the agent is bound to in the follow tests, and two its TUI moves to.
const THREAD: &str = "0190a1b2-c3d4-7abc-8def-0123456789ab";
const OTHER: &str = "019a8f40-0000-7000-8000-000000000003";
const THIRD: &str = "019a8f40-0000-7000-8000-000000000004";

/// Runs nothing, answering each command as `codex queue` does once it holds the message, and
/// keeps each it was asked to run.
#[derive(Debug, Default)]
struct Queues(StdMutex<Vec<Vec<String>>>);

impl Queues {
    /// The threads each push was queued for, in order.
    fn threads(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|argv| {
                [THREAD, OTHER, THIRD]
                    .into_iter()
                    .find(|thread| argv.iter().any(|arg| arg == thread))
                    .map(str::to_owned)
            })
            .collect()
    }
}

impl RunPort for Queues {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        _timeout: Duration,
    ) -> futures_util::future::BoxFuture<'a, Result<bazhen_harness::Output, bazhen_harness::RunError>>
    {
        self.0.lock().unwrap().push(argv.to_vec());
        Box::pin(std::future::ready(Ok(bazhen_harness::Output {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })))
    }
}

impl bazhen_harness::PushPort for Queues {
    fn channel(&self) -> Option<&dyn bazhen_harness::ChannelPort> {
        None
    }
}

/// A fixture whose agent's mail is pushed through `Queues`, as Codex queues it.
fn queueing() -> (Fixture, Arc<Queues>) {
    queueing_timed(super::follow::Follows::default())
}

/// The same, its follows `follows`.
fn queueing_timed(follows: super::follow::Follows) -> (Fixture, Arc<Queues>) {
    let mut hooks = Hooks::default();
    hooks.follows = Arc::new(follows);
    let mut f = fixture_with(hooks);
    let queues = Arc::new(Queues::default());
    f.shared.push = Some(crate::mail::PushTo(Arc::clone(&queues) as Arc<_>));
    (f, queues)
}

/// Answers the pickup's resume of each agent bound but the one [`Fixture::pickup`] answered, its
/// thread idle: the pickup resumes every bound thread, one after another.
async fn rest_picked_up(f: &Fixture, server: &mut Server) {
    for _ in 1..super::bound(&f.shared.store, &ServerId::own(HarnessId::Codex)).len() {
        let resume = frame(server).await;
        assert_eq!(resume["method"], "thread/resume", "{resume}");
        let thread = json!({ "id": resume["params"]["threadId"], "status": { "type": "idle" } });
        say(
            server,
            json!({ "id": resume["id"], "result": { "thread": thread } }),
        )
        .await;
        left_nothing(server).await;
    }
}

/// Waits until the daemon has applied all `server` has sent, the pickup's last reply among it.
/// A message sent after that reply is told after `Connected`, and the channel's task applies
/// what it is told in order, so the account's limits sent now are applied after what `Connected`
/// applies on the channel's task: what the pickup found recorded, and each follow woken.
async fn applied_so_far(f: &Fixture, server: &mut Server) {
    let held = f.limits_of(&f.agent);
    let used = held
        .iter()
        .flatten()
        .map(|window| window.used_percent)
        .fold(0.0, f64::max)
        + 1.0;
    let primary = json!({ "usedPercent": used, "resetsAt": 1_763_003_600 });
    let limits = json!({ "rateLimits": { "primary": primary } });
    say(server, notification("account/rateLimits/updated", &limits)).await;
    until("the account's limits were never applied", || {
        f.limits_of(&f.agent)
            .is_some_and(|now| Some(&now) != held.as_ref())
    })
    .await;
}

/// Waits until each push a connection began, applied by now ([`applied_so_far`]), is over: it runs
/// on a task of its own, and one that finds mail queued since asks Codex for the thread's turns.
/// Only where it asks nothing yet, as its asking waits for the server's answer.
async fn connection_pushed(f: &Fixture) {
    let pushers = &f.shared.hooks.pushers;
    until("the connection's push never ended", || pushers.idle()).await;
}

/// The agent bound to Codex thread [`THREAD`], its channel's connection up and the thread picked
/// up, all of it applied, and running in a terminal of the fake runtime whose title names its
/// thread: the server's side, the terminal, and its process's generation.
async fn up_on_thread(f: &Fixture) -> (Server, TerminalId, u64) {
    let (_listener, up) = up_on_thread_retrying(f, FIRST_RETRY).await;
    up
}

/// The same, the channel first waiting `first_retry` to connect again once a connection ends, and
/// the listener it connects to.
async fn up_on_thread_retrying(
    f: &Fixture,
    first_retry: Duration,
) -> (UnixListener, (Server, TerminalId, u64)) {
    let (agent, thread) = (f.agent.clone(), THREAD.to_owned());
    f.shared
        .store
        .run(move |store| {
            store.write(|w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET external_ref = json_set(external_ref, \
                     '$.kind', 'codex-thread', '$.id', ?) WHERE id = ?",
                    [thread.as_str(), agent.as_str()],
                )?;
                Ok::<_, AppendError>(())
            })
        })
        .await
        .unwrap()
        .unwrap();
    let listener = f.started_retrying(first_retry);
    let (mut server, _) = f.pickup(&listener, &[]).await;
    rest_picked_up(f, &mut server).await;
    applied_so_far(f, &mut server).await;
    connection_pushed(f).await;
    let found = f
        .shared
        .store
        .reader()
        .unwrap()
        .reads()
        .agent_terminal(f.agent.as_str())
        .unwrap()
        .unwrap();
    let (terminal, generation) = (found.terminal_id.unwrap(), found.generation.unwrap());
    f.fake.start_unseen(terminal.as_str(), &f.agent, generation);
    f.fake.title_unseen(terminal.as_str(), THREAD);
    (listener, (server, terminal, generation))
}

/// The agent's TUI titles its terminal `title`, and the runtime tells it.
fn titled(f: &Fixture, terminal: &TerminalId, generation: u64, title: &str) {
    f.fake.title_unseen(terminal.as_str(), title);
    let follows = &f.shared.hooks.follows;
    follows.changed(
        &ServerId::own(HarnessId::Codex),
        &f.agent,
        terminal.clone(),
        generation,
    );
}

/// Answers the next request, which must be `method`, with `result`; its params.
async fn answered(server: &mut Server, method: &str, result: Value) -> Value {
    let asked = heard(server).await;
    assert_eq!(asked["method"], method, "{asked}");
    say(server, json!({ "id": asked["id"], "result": result })).await;
    asked["params"].clone()
}

/// Answers a follow's list of threads with `threads`, all on one page.
async fn listed(server: &mut Server, threads: &[&str]) {
    let data: Vec<Value> = threads.iter().map(|id| json!({ "id": id })).collect();
    let page = json!({ "data": data, "nextCursor": null });
    answered(server, "thread/list", page).await;
}

/// Answers a follow's resume of `thread`, the thread `status`.
async fn resumed_as(server: &mut Server, thread: &str, status: &str) {
    let loaded = json!({ "thread": { "id": thread, "status": { "type": status } } });
    let params = answered(server, "thread/resume", loaded).await;
    assert_eq!(params["threadId"], thread, "{params}");
    left_nothing(server).await;
}

/// Whether `done` holds within `wait`.
async fn within_wait(wait: Duration, mut done: impl FnMut() -> bool) -> bool {
    let waited = tokio::time::timeout(wait, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    waited.is_ok()
}

/// Queues `hello` for `agent` straight into the store, and asks for its queued mail to be pushed.
async fn mailed(f: &Fixture, agent: &AgentId) {
    let to = agent.clone();
    f.shared
        .store
        .run(move |store| store.write(|w| w.queue_mail(&to, bazhen_store::NewMail::human("hello"))))
        .await
        .unwrap()
        .unwrap();
    crate::mail::push_queued(&f.shared, agent);
}

/// Sets the agent's row as `assignment` says, from within the runtime.
async fn set_now(f: &Fixture, assignment: &str) {
    let (agent, sql) = (
        f.agent.clone(),
        format!("UPDATE agent_sessions SET {assignment} WHERE id = ?"),
    );
    f.shared
        .store
        .run(move |store| {
            store.write(|w| {
                w.connection().execute(&sql, [agent.as_str()])?;
                Ok::<_, AppendError>(())
            })
        })
        .await
        .unwrap()
        .unwrap();
}

/// Answers each request a follow asks, until dropped: a list of `threads` on one page, a resume of
/// the thread it names, idle, and the letting go of the one it left or was refused.
async fn following_through(server: &mut Server, threads: &[&str]) {
    loop {
        let asked = crate::agents_testing::heard(server).await;
        let thread = &asked["params"]["threadId"];
        let result = match asked["method"].as_str() {
            Some("config/read") => json!({ "config": {}, "origins": {} }),
            Some("thread/list") => {
                let data: Vec<Value> = threads.iter().map(|id| json!({ "id": id })).collect();
                json!({ "data": data, "nextCursor": null })
            }
            Some("thread/unsubscribe") => {
                let may = thread == THREAD || threads.iter().any(|listed| thread == listed);
                assert!(may, "{asked}");
                json!({ "status": "unsubscribed" })
            }
            _ => json!({ "thread": { "id": thread, "status": { "type": "idle" } } }),
        };
        say(server, json!({ "id": asked["id"], "result": result })).await;
    }
}

/// What the agent's latest activity shows besides its value.
fn detail(f: &Fixture) -> Option<String> {
    let reader = f.shared.store.reader().unwrap();
    let latest = reader.reads().latest_activity(f.agent.as_str()).unwrap();
    latest.and_then(|activity| activity.detail)
}

#[test]
fn moves_the_agent_to_the_one_thread_its_title_names_and_applies_what_its_resume_said() {
    let f = fixture();
    let moved = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "active").await;
        let bound = within_wait(Duration::from_secs(2), || {
            f.bound_to(&f.agent).as_deref() == Some(OTHER)
        })
        .await;
        let working = within_wait(Duration::from_secs(1), || {
            f.activity() == Some(ActivityValue::Working)
        })
        .await;
        (bound, working)
    });
    assert_eq!(moved, (true, true), "{:?}", f.bound_to(&f.agent));
}

/// The server says it compacted `thread`.
async fn compacted(server: &mut Server, thread: &str) {
    let item = json!({ "type": "contextCompaction", "id": "item-1" });
    let done = json!({ "threadId": thread, "item": item });
    say(server, notification("item/completed", &done)).await;
}

/// Answers the instructions the daemon gives next: the thread they go to, and their text.
async fn instructed(server: &mut Server) -> (Value, String) {
    let params = bounded(answered(server, "thread/inject_items", json!({}))).await;
    let text = params["items"][0]["content"][0]["text"].as_str().unwrap();
    (params["threadId"].clone(), text.to_owned())
}

/// What the fixture's agent is given on `thread`.
fn told_on(thread: &str) -> (Value, String) {
    let text = "This thread belongs to an agent that Bazhen runs.\n\nfleet";
    (json!(thread), text.to_owned())
}

#[test]
fn gives_the_agent_its_instructions_again_each_time_its_thread_is_compacted() {
    let f = fixture();
    let given = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        compacted(&mut server, STUB_SESSION).await;
        let first = instructed(&mut server).await;
        compacted(&mut server, STUB_SESSION).await;
        let second = instructed(&mut server).await;
        (first, second, hears_nothing(&mut server, QUIET).await)
    });
    assert_eq!(given, (told_on(STUB_SESSION), told_on(STUB_SESSION), true));
}

/// The server says the latest call left `tokens` in the context of `thread`, whose model's window
/// takes `window`.
async fn filled(server: &mut Server, thread: &str, tokens: u64, window: u64) {
    let spent = json!({
        "cacheWriteInputTokens": 0, "cachedInputTokens": 0, "inputTokens": tokens,
        "outputTokens": 0, "reasoningOutputTokens": 0, "totalTokens": tokens,
    });
    let usage = json!({ "last": spent, "modelContextWindow": window, "total": spent });
    let told = json!({ "threadId": thread, "turnId": "t1", "tokenUsage": usage });
    say(server, notification("thread/tokenUsage/updated", &told)).await;
}

/// How full the agent's context is shown to be, in percent, the tokens it holds, and its model's
/// window.
fn shown_filled(f: &Fixture) -> (Option<f64>, Option<u64>, Option<u64>) {
    let reader = f.shared.store.reader().unwrap();
    let usage = reader.reads().agent_usage(f.agent.as_str()).unwrap();
    usage.map_or((None, None, None), |usage| {
        (
            usage.context_used_percent,
            usage.context_used_tokens,
            usage.context_window_tokens,
        )
    })
}

#[test]
fn shows_what_the_agents_thread_fills_of_its_models_window_in_whole_percent_and_thousands_of_tokens()
 {
    let f = fixture();
    let (shown, recorded) = runtime().block_on(async {
        let (mut server, _, _) = up_on_thread(&f).await;
        let mut shown = Vec::new();
        let mut recorded = Vec::new();
        for (tokens, window) in [(64_600, 258_400), (65_000, 258_400), (300, 200), (1, 0)] {
            let before = f.of("agent.usage").len();
            filled(&mut server, THREAD, tokens, window).await;
            applied_so_far(&f, &mut server).await;
            shown.push(shown_filled(&f));
            // Less the one the limits applied after it made.
            recorded.push(f.of("agent.usage").len() - before - 1);
        }
        (shown, recorded)
    });
    let window = Some(258_400);
    assert_eq!(
        (shown, recorded, f.limits_of(&f.agent).is_some()),
        (
            vec![
                (Some(25.0), Some(65_000), window),
                (Some(25.0), Some(65_000), window),
                (Some(100.0), Some(0), Some(200)),
                (None, Some(0), None),
            ],
            vec![1, 0, 1, 1],
            true
        )
    );
}

#[test]
fn shows_an_agent_moved_to_another_thread_as_full_as_that_one_is_said_to_be_or_not_at_all() {
    let shown = [None, Some(100_000)].map(|told| {
        let f = fixture();
        let shown = runtime().block_on(async {
            let (mut server, terminal, generation) = up_on_thread(&f).await;
            filled(&mut server, THREAD, 500_000, 1_000_000).await;
            applied_so_far(&f, &mut server).await;
            let before = shown_filled(&f);
            titled(&f, &terminal, generation, OTHER);
            listed(&mut server, &[OTHER]).await;
            resumed_as(&mut server, OTHER, "idle").await;
            // As Codex does for a thread that has taken a turn, right after its answer.
            if let Some(tokens) = told {
                filled(&mut server, OTHER, tokens, 1_000_000).await;
            }
            until("it was never moved", || {
                f.bound_to(&f.agent).as_deref() == Some(OTHER)
            })
            .await;
            within_wait(Duration::from_secs(1), || {
                shown_filled(&f).0 == told.map(|_| 10.0)
            })
            .await;
            (before, shown_filled(&f))
        });
        (shown, f.limits_of(&f.agent).is_some())
    });
    let window = Some(1_000_000);
    let left = (Some(50.0), Some(500_000), window);
    let on = (Some(10.0), Some(100_000), window);
    assert_eq!(
        shown,
        [((left, (None, None, None)), true), ((left, on), true)]
    );
}

/// The model the agent is shown to be on.
fn shown_model(f: &Fixture) -> Option<String> {
    let reader = f.shared.store.reader().unwrap();
    let usage = reader.reads().agent_usage(f.agent.as_str()).unwrap();
    usage.and_then(|usage| usage.model)
}

#[test]
fn shows_the_model_the_agents_thread_was_moved_to_beside_what_it_fills() {
    let f = fixture();
    let shown = runtime().block_on(async {
        let (mut server, _, _) = up_on_thread(&f).await;
        filled(&mut server, THREAD, 65_000, 258_400).await;
        let mut shown = Vec::new();
        for model in ["gpt-5.5", "gpt-5.5-mini"] {
            let told = json!({ "threadId": THREAD, "threadSettings": { "model": model } });
            say(&mut server, notification("thread/settings/updated", &told)).await;
            applied_so_far(&f, &mut server).await;
            shown.push((shown_model(&f), shown_filled(&f)));
        }
        filled(&mut server, THREAD, 129_200, 258_400).await;
        applied_so_far(&f, &mut server).await;
        shown.push((shown_model(&f), shown_filled(&f)));
        shown
    });
    let quarter = (Some(25.0), Some(65_000), Some(258_400));
    let half = (Some(50.0), Some(129_000), Some(258_400));
    let mini = Some("gpt-5.5-mini".to_owned());
    assert_eq!(
        shown,
        [
            (Some("gpt-5.5".to_owned()), quarter),
            (mini.clone(), quarter),
            (mini, half),
        ]
    );
}

/// The effort the agent is shown to run at.
fn shown_effort(f: &Fixture) -> Option<String> {
    let reader = f.shared.store.reader().unwrap();
    let usage = reader.reads().agent_usage(f.agent.as_str()).unwrap();
    usage.and_then(|usage| usage.effort.map(|effort| effort.as_str().to_owned()))
}

#[test]
fn shows_the_effort_the_agents_thread_was_changed_to_and_none_once_its_model_names_none() {
    let f = fixture();
    let shown = runtime().block_on(async {
        let (mut server, _, _) = up_on_thread(&f).await;
        let mut shown = Vec::new();
        for effort in [json!("low"), json!("high"), Value::Null] {
            let settings = json!({ "model": "gpt-5.5", "effort": effort });
            let told = json!({ "threadId": THREAD, "threadSettings": settings });
            say(&mut server, notification("thread/settings/updated", &told)).await;
            applied_so_far(&f, &mut server).await;
            shown.push(shown_effort(&f));
        }
        shown
    });
    let said = |effort: &str| Some(effort.to_owned());
    assert_eq!(shown, [said("low"), said("high"), None]);
}

#[test]
fn shows_an_agent_moved_to_another_thread_on_the_model_that_thread_resumed_on() {
    let f = fixture();
    let moved = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        let told = json!({ "threadId": THREAD, "threadSettings": { "model": "gpt-left" } });
        say(&mut server, notification("thread/settings/updated", &told)).await;
        applied_so_far(&f, &mut server).await;
        let left = shown_model(&f);
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        let loaded = json!({
            "thread": { "id": OTHER, "status": { "type": "idle" } },
            "model": "gpt-moved-to",
        });
        answered(&mut server, "thread/resume", loaded).await;
        left_nothing(&mut server).await;
        until("no other model was ever shown", || shown_model(&f) != left).await;
        [left, shown_model(&f)]
    });
    assert_eq!(
        moved.each_ref().map(Option::as_deref),
        [Some("gpt-left"), Some("gpt-moved-to")]
    );
}

/// The fixture's agent reminded of its memory, nearly full at 100 tokens.
fn reminded_fixture() -> Fixture {
    reminded_by(crate::agents_testing::reminding(RemindAt::Tokens(100)))
}

/// The fixture's agent reminded of its memory, nearly full as `live` says.
fn reminded_by(live: crate::in_force::Live) -> Fixture {
    let mut f = fixture();
    f.shared.reminders = Arc::new(crate::agents_testing::reminders(live));
    f
}

#[test]
fn reminds_an_agent_at_a_share_of_the_size_its_launch_has_it_shortened_at() {
    let f = reminded_by(crate::agents_testing::reminding(RemindAt::Percent(70)));
    f.set("compact_window = 200");
    let nearly = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for tokens in [1, 139] {
            filled(&mut server, STUB_SESSION, tokens, 1000).await;
        }
        assert!(hears_nothing(&mut server, QUIET).await, "reminded early");
        filled(&mut server, STUB_SESSION, 140, 1000).await;
        instructed(&mut server).await
    });
    assert_eq!(nearly, (json!(STUB_SESSION), "write it down".to_owned()));
}

#[test]
fn reminds_an_agent_at_a_share_set_since_of_the_size_its_launch_has_it_shortened_at() {
    let live = crate::agents_testing::reminding(RemindAt::Tokens(2000));
    let f = reminded_by(live.clone());
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    f.set("compact_window = 200");
    let (early, nearly) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        filled(&mut server, STUB_SESSION, 1, 1000).await;
        let measured = || said.text().contains("ends before memory.remind_at, 2000");
        until("it was never measured in tokens", measured).await;
        live.replace(crate::agents_testing::in_force(RemindAt::Percent(70)));
        for tokens in [1, 139] {
            filled(&mut server, STUB_SESSION, tokens, 1000).await;
        }
        let early = !hears_nothing(&mut server, QUIET).await;
        filled(&mut server, STUB_SESSION, 140, 1000).await;
        let nearly = tokio::time::timeout(Duration::from_secs(2), instructed(&mut server)).await;
        (early, nearly.ok())
    });
    let told = (json!(STUB_SESSION), "write it down".to_owned());
    assert_eq!((early, nearly), (false, Some(told)));
}

#[test]
fn reminds_the_agent_on_its_thread_as_it_fills_up_and_after_its_instructions_once_compacted() {
    let f = reminded_fixture();
    let said = crate::agents_testing::Said::default();
    let logging = said.logging();
    let on = |words: &str| (json!(STUB_SESSION), words.to_owned());
    let (given, quiet) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for tokens in [99, 100, 101] {
            filled(&mut server, STUB_SESSION, tokens, 1000).await;
        }
        let nearly = instructed(&mut server).await;
        compacted(&mut server, STUB_SESSION).await;
        let first = instructed(&mut server).await;
        let shortened = instructed(&mut server).await;
        for tokens in [10, 100] {
            filled(&mut server, STUB_SESSION, tokens, 1000).await;
        }
        let again = instructed(&mut server).await;
        let given = [nearly, first, shortened, again];
        (given, hears_nothing(&mut server, QUIET).await)
    });
    drop(logging);
    assert_eq!(
        (given, quiet),
        (
            [
                on("write it down"),
                told_on(STUB_SESSION),
                on("read it again"),
                on("write it down"),
            ],
            true
        )
    );
    let text = said.text();
    let sent = |what: &str| format!("agent {}'s memory {what}", f.agent);
    assert_eq!(
        (
            text.contains(&sent("is nearly full: sent it nearly.md")),
            text.contains(&sent("was shortened: sent it shortened.md")),
            text.contains("write it down") || text.contains("read it again"),
        ),
        (true, true, false),
        "{text}"
    );
}

#[test]
fn reminds_no_agent_on_a_thread_it_left_while_it_was_given_its_instructions_there() {
    let f = reminded_fixture();
    let runtime = runtime();
    let (mut server, asked) = runtime.block_on(async {
        let (mut server, _) = f.picked_up().await;
        compacted(&mut server, STUB_SESSION).await;
        let asked = bounded(heard(&mut server)).await;
        (server, asked)
    });
    f.set("external_ref = json_set(external_ref, '$.id', 't-moved')");
    let quiet = runtime.block_on(async {
        say(&mut server, json!({ "id": asked["id"], "result": {} })).await;
        hears_nothing(&mut server, QUIET).await
    });
    assert_eq!(
        (asked["method"].as_str(), quiet),
        (Some("thread/inject_items"), true)
    );
}

#[test]
fn logs_that_an_agent_wasnt_reminded_and_never_the_words_or_the_servers() {
    let f = reminded_fixture();
    let said = crate::agents_testing::Said::default();
    let logging = said.logging();
    runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for tokens in [10, 100] {
            filled(&mut server, STUB_SESSION, tokens, 1000).await;
        }
        let asked = bounded(heard(&mut server)).await;
        let error = json!({ "code": -32602, "message": format!("can't take {}", asked["params"]) });
        say(&mut server, json!({ "id": asked["id"], "error": error })).await;
        within_wait(Duration::from_secs(2), || {
            said.text().contains("wasn't reminded")
        })
        .await;
    });
    drop(logging);
    let text = said.text();
    assert_eq!(
        (
            text.contains("is nearly full, and it wasn't reminded: the server refused it"),
            text.contains("write it down"),
            text.contains("can't take")
        ),
        (true, false, false),
        "{text}"
    );
}

#[test]
fn logs_once_that_an_agents_window_ends_before_the_size_it_would_be_reminded_at() {
    let f = reminded_fixture();
    let said = crate::agents_testing::Said::default();
    let logging = said.logging();
    let quiet = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for tokens in [10, 20, 90] {
            filled(&mut server, STUB_SESSION, tokens, 90).await;
        }
        let never = "is never sent nearly.md: its model's window of 90 tokens ends before \
                     memory.remind_at, 100";
        within_wait(Duration::from_secs(2), || said.text().contains(never)).await;
        hears_nothing(&mut server, QUIET).await
    });
    drop(logging);
    let text = said.text();
    assert_eq!(
        (text.matches("is never sent nearly.md").count(), quiet),
        (1, true),
        "{text}"
    );
}

#[test]
fn gives_an_agent_launched_with_no_instructions_none_when_its_thread_is_compacted() {
    let f = fixture();
    let quiet = runtime().block_on(async {
        let agent = f.agent.clone();
        let emptied = f.shared.store.run(move |store| {
            store.write(|w| {
                let sql = "UPDATE agent_prompts SET text = '' WHERE agent_id = ?";
                w.connection().execute(sql, [agent.as_str()])?;
                Ok::<_, AppendError>(())
            })
        });
        emptied.await.unwrap().unwrap();
        let (mut server, _) = f.picked_up().await;
        compacted(&mut server, STUB_SESSION).await;
        until("the compaction was never recorded", || {
            f.of("agent.compacted").len() == 1
        })
        .await;
        hears_nothing(&mut server, QUIET).await
    });
    assert!(quiet);
}

#[test]
fn logs_that_an_agent_was_not_given_its_instructions_and_never_the_servers_words() {
    let f = fixture();
    let said = crate::agents_testing::Said::default();
    let logging = said.logging();
    runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        compacted(&mut server, STUB_SESSION).await;
        let asked = bounded(heard(&mut server)).await;
        let error = json!({ "code": -32602, "message": format!("can't take {}", asked["params"]) });
        say(&mut server, json!({ "id": asked["id"], "error": error })).await;
        within_wait(Duration::from_secs(2), || {
            said.text().contains("wasn't given its instructions again")
        })
        .await;
    });
    drop(logging);
    let text = said.text();
    assert_eq!(
        (
            text.contains("again: the server refused them"),
            text.contains("fleet"),
            text.contains("can't take")
        ),
        (true, false, false),
        "{text}"
    );
}

/// Answers each request a follow asks, a resume of a thread as a copy of the one `copies` pairs it
/// with, if any: the threads given instructions meanwhile, once `done` ends.
async fn instructed_while(
    server: &mut Server,
    copies: &[(&str, &str)],
    done: impl Future<Output = ()>,
) -> Vec<Value> {
    let mut given = Vec::new();
    let mut done = std::pin::pin!(done);
    loop {
        let asked = tokio::select! {
            () = &mut done => return given,
            asked = crate::agents_testing::heard(server) => asked,
        };
        let thread = &asked["params"]["threadId"];
        let of = copies.iter().find(|(copy, _)| thread == copy).map(|c| c.1);
        let result = match asked["method"].as_str() {
            Some("config/read") => json!({ "config": {}, "origins": {} }),
            Some("thread/list") => {
                let all = [OTHER, THIRD].map(|id| json!({ "id": id }));
                json!({ "data": all, "nextCursor": null })
            }
            Some("thread/inject_items") => {
                given.push(thread.clone());
                json!({})
            }
            _ => {
                json!({ "thread": { "id": thread, "status": { "type": "idle" }, "forkedFromId": of } })
            }
        };
        say(server, json!({ "id": asked["id"], "result": result })).await;
    }
}

#[test]
fn gives_the_agent_its_instructions_on_a_thread_it_moves_to_unless_that_one_holds_them() {
    let f = fixture();
    let given = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        // A thread of its own, then a copy of that one, then back.
        let moves = async {
            for to in [OTHER, THIRD, OTHER] {
                titled(&f, &terminal, generation, to);
                until("the agent never moved", || {
                    f.bound_to(&f.agent).as_deref() == Some(to)
                        && !f.shared.hooks.follows.held(&f.agent)
                })
                .await;
            }
        };
        instructed_while(&mut server, &[(THIRD, OTHER)], moves).await
    });
    assert_eq!(given, [OTHER]);
}

#[test]
fn holds_the_agents_mail_while_it_waits_to_move_and_lets_it_go_to_the_new_thread_once_it_has() {
    let (f, queues) = queueing();
    let pushed = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        // Asked to go while the move waits on its resume.
        let resume = heard(&mut server).await;
        mailed(&f, &f.agent).await;
        let held = !within_wait(Duration::from_millis(300), || !queues.threads().is_empty()).await;
        let loaded = json!({ "thread": { "id": OTHER, "status": { "type": "idle" } } });
        say(&mut server, json!({ "id": resume["id"], "result": loaded })).await;
        // Still held until it has its instructions there.
        let asked = heard(&mut server).await;
        let held = held && queues.threads().is_empty();
        assert_eq!(asked["method"], "thread/inject_items", "{asked}");
        say(&mut server, json!({ "id": asked["id"], "result": {} })).await;
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        (held, queues.threads())
    });
    assert_eq!(pushed, (true, vec![OTHER.to_owned()]));
}

#[test]
fn lets_held_mail_go_to_the_new_thread_when_its_instructions_are_never_taken_there() {
    let (f, queues) = queueing();
    let pushed = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        let resume = bounded(heard(&mut server)).await;
        mailed(&f, &f.agent).await;
        let loaded = json!({ "thread": { "id": OTHER, "status": { "type": "idle" } } });
        say(&mut server, json!({ "id": resume["id"], "result": loaded })).await;
        let asked = bounded(heard(&mut server)).await;
        assert_eq!(asked["method"], "thread/inject_items", "{asked}");
        let held = !within_wait(QUIET, || !queues.threads().is_empty()).await;
        tokio::time::pause();
        tokio::time::advance(REQUEST_TIMEOUT).await;
        tokio::time::resume();
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        (held, queues.threads())
    });
    assert_eq!(pushed, (true, vec![OTHER.to_owned()]));
}

#[test]
fn lets_held_mail_go_when_the_title_goes_back_to_the_agents_thread() {
    let (f, queues) = queueing();
    let pushed = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        // Not listed yet: the move waits, holding the mail.
        listed(&mut server, &[]).await;
        mailed(&f, &f.agent).await;
        titled(&f, &terminal, generation, THREAD);
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        (f.bound_to(&f.agent), queues.threads())
    });
    assert_eq!(pushed, (Some(THREAD.to_owned()), vec![THREAD.to_owned()]));
}

#[test]
fn lets_held_mail_go_when_the_tui_exits_while_the_agent_waits_to_move() {
    let (f, queues) = queueing();
    let pushed = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[]).await;
        mailed(&f, &f.agent).await;
        // The blank title the TUI leaves as it exits.
        titled(&f, &terminal, generation, "");
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        queues.threads()
    });
    assert_eq!(pushed, vec![THREAD.to_owned()]);
}

#[test]
fn never_moves_an_agent_onto_a_thread_another_agent_is_bound_to_and_names_that_agent() {
    let (f, bob) = with_bob_on_other("running");
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        // Bob's thread is picked up too, so the follow may find it without a list.
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => {}
            _ = within_wait(Duration::from_secs(2), || detail(&f).is_some()) => {}
        }
        (f.bound_to(&f.agent), detail(&f))
    });
    assert_eq!(
        after,
        (
            Some(THREAD.to_owned()),
            Some(format!(
                "thread switches are not being tracked: thread {OTHER} is held by bob ({bob}), \
                 which is running; closing it frees the thread"
            ))
        )
    );
}

#[test]
fn says_a_lost_or_exited_agent_holds_the_thread_a_move_was_refused_onto() {
    let shown = ["lost", "exited"].map(|state| {
        let (f, bob) = with_bob_on_other(state);
        let shown = runtime().block_on(async {
            let (mut server, terminal, generation) = up_on_thread(&f).await;
            titled(&f, &terminal, generation, OTHER);
            tokio::select! {
                () = following_through(&mut server, &[OTHER]) => {}
                _ = within_wait(Duration::from_secs(2), || detail(&f).is_some()) => {}
            }
            detail(&f)
        });
        let wanted = format!(
            "thread switches are not being tracked: thread {OTHER} is held by bob ({bob}), \
             which is {state}; closing it frees the thread"
        );
        (shown, Some(wanted))
    });
    let [(lost, lost_wanted), (exited, exited_wanted)] = shown;
    assert_eq!((lost, exited), (lost_wanted, exited_wanted));
}

#[test]
fn clears_the_holder_it_named_once_the_title_goes_back_to_the_agents_thread() {
    let (f, _bob) = with_bob_on_other("lost");
    let shown = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        let follows = async {
            titled(&f, &terminal, generation, OTHER);
            within_wait(Duration::from_secs(2), || detail(&f).is_some()).await;
            let held = detail(&f);
            titled(&f, &terminal, generation, THREAD);
            within_wait(Duration::from_secs(2), || detail(&f).is_none()).await;
            (held.is_some(), detail(&f))
        };
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => unreachable!(),
            shown = follows => shown,
        }
    });
    assert_eq!(shown, (true, None));
}

/// The fixture, with another agent, bob, in `state` and bound to `OTHER`; bob's id.
fn with_bob_on_other(state: &str) -> (Fixture, AgentId) {
    let f = fixture();
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        &format!(
            "external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{OTHER}'), \
             state = '{state}'"
        ),
    );
    (f, bob)
}

#[test]
fn moves_nothing_for_an_agent_that_stopped_while_its_move_was_resumed() {
    let f = fixture();
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        let resume = heard(&mut server).await;
        let (agent, store) = (f.agent.clone(), f.shared.store.clone());
        store
            .run(move |store| {
                store.write(|w| {
                    w.connection().execute(
                        "UPDATE agent_sessions SET state = 'exited' WHERE id = ?",
                        [agent.as_str()],
                    )?;
                    Ok::<_, AppendError>(())
                })
            })
            .await
            .unwrap()
            .unwrap();
        let loaded = json!({ "thread": { "id": OTHER, "status": { "type": "idle" } } });
        say(&mut server, json!({ "id": resume["id"], "result": loaded })).await;
        within_wait(Duration::from_millis(500), || {
            f.bound_to(&f.agent).as_deref() == Some(OTHER)
        })
        .await
    });
    assert!(!after);
}

#[test]
fn follows_a_title_changed_during_a_follow_once_more_reading_the_latest() {
    let f = fixture();
    let next = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        let resume = heard(&mut server).await;
        titled(&f, &terminal, generation, THIRD);
        let loaded = json!({ "thread": { "id": OTHER, "status": { "type": "idle" } } });
        say(&mut server, json!({ "id": resume["id"], "result": loaded })).await;
        // Its instructions on the thread it moved to, then in either order the next move and the
        // letting go of the thread it was on first.
        let mut asked = Vec::new();
        for _ in 0..3 {
            let next = told(&mut server).await;
            say(&mut server, json!({ "id": next["id"], "result": {} })).await;
            asked.push(next["method"].to_string());
        }
        asked.contains(&r#""thread/list""#.to_owned())
    });
    assert!(next);
}

#[test]
fn reads_no_title_and_moves_nothing_for_an_agent_no_longer_up() {
    let f = fixture();
    let asked = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        set_now(&f, "state = 'exited'").await;
        titled(&f, &terminal, generation, OTHER);
        follow_asks(&f, &mut server).await
    });
    assert_eq!(asked, None);
}

#[test]
fn dials_no_connection_for_a_move_while_none_is_up() {
    let f = fixture();
    let dialed = runtime().block_on(async {
        let listener = f.started_retrying(Duration::from_secs(60));
        let bound = format!(
            "external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{THREAD}')"
        );
        set_now(&f, &bound).await;
        let server = {
            let (server, _) = f.pickup(&listener, &[]).await;
            server
        };
        drop(server);
        until("the connection never ended", || f.unconnected()).await;
        let found = f
            .shared
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(f.agent.as_str())
            .unwrap()
            .unwrap();
        let (terminal, generation) = (found.terminal_id.unwrap(), found.generation.unwrap());
        f.fake.start_unseen(terminal.as_str(), &f.agent, generation);
        titled(&f, &terminal, generation, OTHER);
        tokio::time::timeout(Duration::from_secs(1), listener.accept())
            .await
            .is_ok()
    });
    assert!(!dialed);
}

/// What the follow told of asks next, none once it has ended: it waits for the answer to all it
/// asks, so it has nothing asked by then.
async fn follow_asks(f: &Fixture, server: &mut Server) -> Option<Value> {
    let follows = &f.shared.hooks.follows;
    tokio::select! {
        biased;
        asked = heard(server) => Some(asked),
        () = until("the follow never ended", || follows.idle()) => None,
    }
}

/// Answers each `thread/list` of a follow's next try as a page with more after it: how many pages
/// it asked, until it ended, or a try after it began, asking from the start again.
async fn paged(f: &Fixture, server: &mut Server) -> usize {
    let mut pages = 0;
    while let Some(asked) = follow_asks(f, server).await {
        assert_eq!(asked["method"], "thread/list", "{asked}");
        if pages > 0 && asked["params"].get("cursor").is_none() {
            break;
        }
        let page = json!({ "data": [], "nextCursor": "more" });
        say(server, json!({ "id": asked["id"], "result": page })).await;
        pages += 1;
    }
    pages
}

#[test]
fn gives_a_move_up_in_time_showing_it_untracked_letting_its_mail_go_and_forgetting_it() {
    let follows = super::follow::Follows::timed(Duration::from_millis(100), Duration::from_secs(1));
    let (f, queues) = queueing_timed(follows);
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[]).await;
        mailed(&f, &f.agent).await;
        tokio::select! {
            () = following_through(&mut server, &[]) => {}
            () = until("its mail never went", || !queues.threads().is_empty()) => {}
        }
        let shown = detail(&f);
        // Forgotten by the harness too: the next try reads the list from its start again.
        titled(&f, &terminal, generation, OTHER);
        (shown, queues.threads(), paged(&f, &mut server).await)
    });
    assert_eq!(
        after,
        (
            Some(bazhen_harness::UNTRACKED.to_owned()),
            vec![THREAD.to_owned()],
            40
        )
    );
}

#[test]
fn gives_a_move_up_in_time_from_the_title_it_waits_on_not_the_one_before() {
    let follows =
        super::follow::Follows::timed(Duration::from_millis(100), Duration::from_millis(1500));
    let f = {
        let mut hooks = Hooks::default();
        hooks.follows = Arc::new(follows);
        fixture_with(hooks)
    };
    let shown = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        let later = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            titled(&f, &terminal, generation, THIRD);
            // Past the first title's give-up time, within the second's.
            tokio::time::sleep(Duration::from_secs(1)).await;
            detail(&f)
        };
        tokio::select! {
            () = following_through(&mut server, &[]) => None,
            shown = later => shown,
        }
    });
    assert_eq!(shown, None);
}

#[test]
fn tries_a_waiting_move_again_as_soon_as_a_connection_is_made() {
    let follows = super::follow::Follows::timed(Duration::from_secs(5), Duration::from_secs(600));
    let f = {
        let mut hooks = Hooks::default();
        hooks.follows = Arc::new(follows);
        fixture_with(hooks)
    };
    let asked = runtime().block_on(async {
        let listener = f.started_retrying(Duration::from_millis(100));
        let bound = format!(
            "external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{THREAD}')"
        );
        set_now(&f, &bound).await;
        let (mut server, _) = f.pickup(&listener, &[]).await;
        applied_so_far(&f, &mut server).await;
        let found = f
            .shared
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(f.agent.as_str())
            .unwrap()
            .unwrap();
        let (terminal, generation) = (found.terminal_id.unwrap(), found.generation.unwrap());
        f.fake.start_unseen(terminal.as_str(), &f.agent, generation);
        titled(&f, &terminal, generation, OTHER);
        // Not listed: the move waits out its 5 s first wait.
        listed(&mut server, &[]).await;
        drop(server);
        let (mut again, _) = f.pickup(&listener, &[]).await;
        let next = tokio::time::timeout(Duration::from_secs(1), heard(&mut again)).await;
        next.ok().map(|asked| asked["method"].clone())
    });
    assert_eq!(asked, Some(json!("thread/list")));
}

#[test]
fn leaves_an_agent_whose_title_names_no_thread_untracked_letting_its_mail_go() {
    let follows =
        super::follow::Follows::timed(Duration::from_millis(100), Duration::from_secs(600));
    let (f, queues) = queueing_timed(follows);
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[]).await;
        mailed(&f, &f.agent).await;
        titled(&f, &terminal, generation, "a title of the user's own");
        tokio::select! {
            () = following_through(&mut server, &[]) => {}
            _ = within_wait(Duration::from_secs(2), || !queues.threads().is_empty()) => {}
        }
        (detail(&f), queues.threads())
    });
    assert_eq!(
        after,
        (
            Some(bazhen_harness::UNTRACKED.to_owned()),
            vec![THREAD.to_owned()]
        )
    );
}

/// The fixture's follows on a clock of `first` and `give_up`, the agent's mail pushed through
/// `Queues`.
fn quick(first_ms: u64, give_up_ms: u64) -> (Fixture, Arc<Queues>) {
    queueing_timed(super::follow::Follows::timed(
        Duration::from_millis(first_ms),
        Duration::from_millis(give_up_ms),
    ))
}

/// The next `n` reads of any title refused, as a holder that can't answer while its terminal
/// still runs; none from now on where `n` is 0.
fn refusing(f: &Fixture, n: usize) {
    let mut state = f.fake.state.lock().unwrap();
    state.titles_refused.clear();
    for _ in 0..n {
        let refused = crate::terminals::TerminalError::ProcessState("not now".to_owned());
        state.titles_refused.push_back(refused);
    }
}

/// The agent's move to [`OTHER`] given up, its title naming it and no thread listed in time.
async fn given_up_on_other(f: &Fixture, server: &mut Server, terminal: &TerminalId, at: u64) {
    titled(f, terminal, at, OTHER);
    tokio::select! {
        () = following_through(server, &[]) => {}
        _ = within_wait(Duration::from_secs(3), || {
            detail(f).as_deref() == Some(bazhen_harness::UNTRACKED)
        }) => {}
    }
}

#[test]
fn holds_mail_while_its_title_cant_be_read_saying_so_and_lets_it_go_once_it_reads() {
    let (f, queues) = quick(100, 500);
    let seen = runtime().block_on(async {
        let (_server, terminal, generation) = up_on_thread(&f).await;
        refusing(&f, 1000);
        titled(&f, &terminal, generation, OTHER);
        within_wait(Duration::from_secs(5), || {
            detail(&f).as_deref() == Some(super::follow::MAIL_HELD)
        })
        .await;
        mailed(&f, &f.agent).await;
        // Past the give-up time, which a title that can't be read never comes to.
        tokio::time::sleep(Duration::from_millis(800)).await;
        let unread = (detail(&f), queues.threads());
        refusing(&f, 0);
        titled(&f, &terminal, generation, THREAD);
        within_wait(Duration::from_secs(5), || !queues.threads().is_empty()).await;
        (unread, (detail(&f), queues.threads()))
    });
    assert_eq!(
        seen,
        (
            (Some(super::follow::MAIL_HELD.to_owned()), vec![]),
            (None, vec![THREAD.to_owned()])
        )
    );
}

#[test]
fn holds_no_mail_for_a_title_it_cant_read_once_nothing_runs_in_its_terminal() {
    let (f, queues) = quick(100, 600_000);
    let (held, ended, back) = runtime().block_on(async {
        let (_server, terminal, generation) = up_on_thread(&f).await;
        refusing(&f, 1000);
        titled(&f, &terminal, generation, OTHER);
        within_wait(Duration::from_secs(1), || {
            detail(&f).as_deref() == Some(super::follow::MAIL_HELD)
        })
        .await;
        mailed(&f, &f.agent).await;
        set_now(&f, "state = 'exited'").await;
        f.shared.hooks.follows.left(&f.agent);
        let follows = &f.shared.hooks.follows;
        within_wait(Duration::from_secs(2), || !follows.held(&f.agent)).await;
        let held = follows.held(&f.agent);
        crate::mail::push_queued(&f.shared, &f.agent);
        let pushers = &f.shared.hooks.pushers;
        assert!(within_wait(Duration::from_secs(5), || pushers.idle()).await);
        let ended = queues.threads();
        set_now(&f, "state = 'running'").await;
        crate::mail::push_queued(&f.shared, &f.agent);
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        (held, ended, queues.threads())
    });
    assert_eq!(
        (held, ended, back),
        (false, vec![], vec![THREAD.to_owned()])
    );
}

#[test]
fn keeps_an_agent_untracked_when_a_new_connection_picks_its_thread_up_again() {
    let (f, _queues) = quick(100, 500);
    let shown = runtime().block_on(async {
        let first_retry = Duration::from_millis(100);
        let (listener, (mut server, terminal, generation)) =
            up_on_thread_retrying(&f, first_retry).await;
        given_up_on_other(&f, &mut server, &terminal, generation).await;
        let untracked = detail(&f);
        drop(server);
        let (mut again, _) = f.pickup(&listener, &[]).await;
        applied_so_far(&f, &mut again).await;
        (untracked, detail(&f))
    });
    let untracked = Some(bazhen_harness::UNTRACKED.to_owned());
    assert_eq!(shown, (untracked.clone(), untracked));
}

#[test]
fn holds_no_mail_again_for_a_title_it_gave_up_on_told_again_and_moves_once_its_thread_is_listed() {
    let (f, queues) = quick(100, 500);
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        given_up_on_other(&f, &mut server, &terminal, generation).await;
        titled(&f, &terminal, generation, OTHER);
        let list = heard(&mut server).await;
        assert_eq!(list["method"], "thread/list", "{list}");
        mailed(&f, &f.agent).await;
        within_wait(Duration::from_secs(1), || !queues.threads().is_empty()).await;
        let page = json!({ "data": [{ "id": OTHER }], "nextCursor": null });
        say(&mut server, json!({ "id": list["id"], "result": page })).await;
        resumed_as(&mut server, OTHER, "idle").await;
        instructed(&mut server).await;
        within_wait(Duration::from_secs(2), || {
            f.bound_to(&f.agent).as_deref() == Some(OTHER)
        })
        .await;
        (queues.threads(), f.bound_to(&f.agent))
    });
    assert_eq!(after, (vec![THREAD.to_owned()], Some(OTHER.to_owned())));
}

#[test]
fn forgets_a_give_up_once_the_title_names_another() {
    let (f, queues) = quick(100, 500);
    let pushed = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        given_up_on_other(&f, &mut server, &terminal, generation).await;
        titled(&f, &terminal, generation, THREAD);
        tokio::time::sleep(Duration::from_millis(200)).await;
        titled(&f, &terminal, generation, OTHER);
        let list = heard(&mut server).await;
        assert_eq!(list["method"], "thread/list", "{list}");
        mailed(&f, &f.agent).await;
        within_wait(Duration::from_millis(500), || !queues.threads().is_empty()).await;
        queues.threads()
    });
    assert_eq!(pushed, Vec::<String>::new());
}

#[test]
fn moves_an_agent_given_up_on_once_the_thread_its_title_names_is_announced() {
    let (f, _queues) = quick(100, 500);
    let moved = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        given_up_on_other(&f, &mut server, &terminal, generation).await;
        let started = json!({ "thread": { "id": OTHER } });
        say(&mut server, notification("thread/started", &started)).await;
        tokio::select! {
            () = following_through(&mut server, &[]) => false,
            moved = within_wait(Duration::from_secs(2), || {
                f.bound_to(&f.agent).as_deref() == Some(OTHER)
            }) => moved,
        }
    });
    assert!(moved, "{:?}", f.bound_to(&f.agent));
}

#[test]
fn applies_what_its_server_says_after_an_announcement_while_the_sessions_lock_is_held() {
    let f = fixture();
    let working = runtime().block_on(async {
        let (mut server, _terminal, _generation) = up_on_thread(&f).await;
        let agents = f.shared.agents.as_ref().unwrap();
        let channel = agents
            .channel(&ServerId::own(HarnessId::Codex))
            .unwrap()
            .unwrap();
        let locked = channel.locked().await;
        let started = json!({ "thread": { "id": OTHER } });
        say(&mut server, notification("thread/started", &started)).await;
        let turn = json!({ "threadId": THREAD, "turn": { "id": "u-1", "status": "inProgress" } });
        say(&mut server, notification("turn/started", &turn)).await;
        let working = within_wait(Duration::from_secs(1), || {
            f.activity() == Some(ActivityValue::Working)
        })
        .await;
        drop(locked);
        working
    });
    assert!(working);
}

#[test]
fn holds_an_agents_mail_from_the_daemons_start_until_its_title_is_first_read() {
    let (f, queues) = quick(100, 600_000);
    let pushed = runtime().block_on(async {
        let (_server, terminal, generation) = up_on_thread(&f).await;
        f.shared.hooks.follows.boot(&f.agent);
        mailed(&f, &f.agent).await;
        within_wait(Duration::from_millis(300), || !queues.threads().is_empty()).await;
        let held = queues.threads();
        titled(&f, &terminal, generation, THREAD);
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        (held, queues.threads())
    });
    assert_eq!(pushed, (vec![], vec![THREAD.to_owned()]));
}

#[test]
fn holds_at_start_the_mail_of_each_running_agent_whose_tui_titles_its_terminal_and_no_other() {
    let f = fixture();
    let bob = f.launched("k-2", "bob");
    f.set_on(&bob, "harness = 'claude-code'");
    let held = runtime().block_on(async {
        let agents = f.shared.agents.as_ref().unwrap();
        super::follow::booted(&f.shared.store, agents, &f.shared.hooks)
            .await
            .unwrap();
        let follows = &f.shared.hooks.follows;
        (follows.held(&f.agent), follows.held(&bob))
    });
    assert_eq!(held, (true, false));
}

#[test]
fn reads_at_start_the_title_of_each_running_agent_whose_tui_titles_its_terminal() {
    let f = fixture();
    let asked = runtime().block_on(async {
        let (mut server, terminal, _generation) = up_on_thread(&f).await;
        f.tracker
            .spawn(crate::titles::follow(f.shared.clone(), f.stop.clone()));
        // Moved while the daemon was down: told to no one.
        f.fake.title_unseen(terminal.as_str(), OTHER);
        let agents = f.shared.agents.as_ref().unwrap();
        super::follow::booted(&f.shared.store, agents, &f.shared.hooks)
            .await
            .unwrap();
        let next = tokio::time::timeout(Duration::from_secs(1), heard(&mut server)).await;
        next.ok().map(|asked| asked["method"].clone())
    });
    assert_eq!(asked, Some(json!("thread/list")));
}

/// How long a starting agent's follow may take to settle: long for a move that settles in well
/// under a second, and short of the 10 s falsify gives a test under a mutant, past which a
/// failure is a timeout rather than the test's own assertion.
const SETTLES: Duration = Duration::from_secs(5);

/// The agent up on its channel but still starting, as one whose TUI's first title the daemon
/// never read is, its terminal titled `title`, told to no one; then its start timed and its title
/// read, as the daemon's start does: its terminal.
async fn starting_titled(f: &Fixture, title: &str) -> (Server, TerminalId) {
    let (server, terminal, _generation) = up_on_thread(f).await;
    set_now(f, "state = 'starting'").await;
    f.fake.title_unseen(terminal.as_str(), title);
    let source = crate::readiness::StoreSource::new(f.shared.store.clone());
    f.tracker.spawn(crate::readiness::follow(
        f.shared.clone(),
        source,
        NEVER,
        f.stop.clone(),
    ));
    f.tracker
        .spawn(crate::titles::follow(f.shared.clone(), f.stop.clone()));
    (server, terminal)
}

/// The agent's state, as the store has it.
fn state_now(f: &Fixture) -> String {
    let reader = f.shared.store.reader().unwrap();
    reader
        .reads()
        .agent_state(f.agent.as_str())
        .unwrap()
        .unwrap()
}

#[test]
fn follows_a_starting_agent_to_the_thread_its_tui_moved_to_unread_then_records_it_up_there() {
    let (f, queues) = queueing();
    let after = runtime().block_on(async {
        // Moved while the daemon was down, before it read the title naming the agent's thread.
        let (mut server, _terminal) = starting_titled(&f, OTHER).await;
        mailed(&f, &f.agent).await;
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => {}
            _ = within_wait(SETTLES, || !queues.threads().is_empty()) => {}
        }
        (f.bound_to(&f.agent), state_now(&f), queues.threads())
    });
    assert_eq!(
        after,
        (
            Some(OTHER.to_owned()),
            "running".to_owned(),
            vec![OTHER.to_owned()]
        )
    );
}

#[test]
fn follows_a_starting_agent_whose_tui_moved_before_any_title_naming_its_thread_was_read() {
    let (f, queues) = queueing();
    let after = runtime().block_on(async {
        // Not titled yet when its start is timed; then a /new typed at once, its title told.
        let (mut server, terminal) = starting_titled(&f, "").await;
        until("the blank title was never read", || {
            !f.fake.state.lock().unwrap().titles_read.is_empty()
        })
        .await;
        f.fake.title_unseen(terminal.as_str(), OTHER);
        f.shared.hooks.titles.told(&terminal);
        mailed(&f, &f.agent).await;
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => {}
            _ = within_wait(SETTLES, || !queues.threads().is_empty()) => {}
        }
        (f.bound_to(&f.agent), state_now(&f), queues.threads())
    });
    assert_eq!(
        after,
        (
            Some(OTHER.to_owned()),
            "running".to_owned(),
            vec![OTHER.to_owned()]
        )
    );
}

#[test]
fn never_moves_a_starting_agent_onto_a_thread_another_agent_is_bound_to() {
    let (f, bob) = with_bob_on_other("running");
    let after = runtime().block_on(async {
        let (mut server, _terminal) = starting_titled(&f, OTHER).await;
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => {}
            _ = within_wait(SETTLES, || detail(&f).is_some()) => {}
        }
        (f.bound_to(&f.agent), state_now(&f), detail(&f))
    });
    assert_eq!(
        after,
        (
            Some(THREAD.to_owned()),
            "starting".to_owned(),
            Some(format!(
                "thread switches are not being tracked: thread {OTHER} is held by bob ({bob}), \
                 which is running; closing it frees the thread"
            ))
        )
    );
}

#[test]
fn never_moves_a_starting_agent_onto_a_thread_its_server_does_not_list() {
    let (f, queues) = quick(100, 500);
    let after = runtime().block_on(async {
        let (mut server, _terminal) = starting_titled(&f, OTHER).await;
        mailed(&f, &f.agent).await;
        tokio::select! {
            () = following_through(&mut server, &[]) => {}
            _ = within_wait(SETTLES, || {
                detail(&f).as_deref() == Some(bazhen_harness::UNTRACKED)
            }) => {}
        }
        (
            f.bound_to(&f.agent),
            state_now(&f),
            detail(&f),
            queues.threads(),
        )
    });
    assert_eq!(
        after,
        (
            Some(THREAD.to_owned()),
            "starting".to_owned(),
            Some(bazhen_harness::UNTRACKED.to_owned()),
            vec![]
        )
    );
}

#[test]
fn waits_with_a_move_told_before_the_channels_start_holding_its_mail_and_moves_once_they_have() {
    let (f, queues) = quick(100, 600_000);
    let after = runtime().block_on(async {
        let bound = format!(
            "external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{THREAD}')"
        );
        set_now(&f, &bound).await;
        let found = f
            .shared
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_terminal(f.agent.as_str())
            .unwrap()
            .unwrap();
        let (terminal, generation) = (found.terminal_id.unwrap(), found.generation.unwrap());
        f.fake.start_unseen(terminal.as_str(), &f.agent, generation);
        // Its follow clock runs before the channels are handed to the agents, as at the daemon's
        // start.
        f.tracker.spawn(super::follow::drive(
            f.shared.clone(),
            ServerId::own(HarnessId::Codex),
            f.stop.clone(),
        ));
        titled(&f, &terminal, generation, OTHER);
        until("the move never held the agent's mail", || {
            f.shared.hooks.follows.held(&f.agent)
        })
        .await;
        mailed(&f, &f.agent).await;
        within_wait(Duration::from_millis(500), || detail(&f).is_some()).await;
        let before = (detail(&f), queues.threads());
        let listener = f.started();
        let mut server = f.handshaken(&listener).await;
        tokio::select! {
            () = following_through(&mut server, &[OTHER]) => {}
            _ = within_wait(Duration::from_secs(3), || !queues.threads().is_empty()) => {}
        }
        (before, f.bound_to(&f.agent), queues.threads())
    });
    assert_eq!(
        after,
        (
            (None, vec![]),
            Some(OTHER.to_owned()),
            vec![OTHER.to_owned()]
        )
    );
}

#[test]
fn says_once_in_its_log_what_a_move_still_waits_on_once_it_has_waited_a_while() {
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    let follows = super::follow::Follows::timed(Duration::from_millis(100), NEVER)
        .still(Duration::from_millis(250));
    let (f, _queues) = queueing_timed(follows);
    runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        tokio::select! {
            () = following_through(&mut server, &[]) => {}
            () = tokio::time::sleep(Duration::from_millis(1600)) => {}
        }
    });
    let waits = format!(
        "bazhen: agent {}'s move still waits after ",
        f.agent.as_str()
    );
    let why = "s: its harness's server hasn't found the session its title names";
    assert_eq!(
        (
            said.times("still waits"),
            said.times(&waits),
            said.times(why)
        ),
        (1, 1, 1)
    );
}

#[test]
fn leaves_an_agent_whose_holder_cant_be_asked_for_its_title_untracked_letting_its_mail_go() {
    let (f, queues) = quick(100, 600_000);
    let after = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[]).await;
        mailed(&f, &f.agent).await;
        {
            let mut state = f.fake.state.lock().unwrap();
            for _ in 0..1000 {
                state
                    .titles_refused
                    .push_back(crate::terminals::TerminalError::Unservable {
                        protocol: vec!["bazhen-holder/0".to_owned()],
                        holder_pid: None,
                    });
            }
        }
        titled(&f, &terminal, generation, OTHER);
        tokio::select! {
            () = following_through(&mut server, &[]) => {}
            _ = within_wait(Duration::from_secs(2), || !queues.threads().is_empty()) => {}
        }
        (detail(&f), queues.threads())
    });
    assert_eq!(
        after,
        (
            Some(bazhen_harness::UNTRACKED.to_owned()),
            vec![THREAD.to_owned()]
        )
    );
}

#[test]
fn hands_over_again_once_its_thread_is_resumed_a_message_left_queued_but_not_one_in_codex() {
    let (f, queues) = queueing();
    let pushed = runtime().block_on(async {
        let listener = f.started_retrying(Duration::from_millis(100));
        let bound = format!(
            "external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{THREAD}')"
        );
        set_now(&f, &bound).await;
        let (mut server, _) = f.pickup(&listener, &[]).await;
        applied_so_far(&f, &mut server).await;
        // Left queued as the last connection ended, and one Codex holds already.
        let to = f.agent.clone();
        f.shared
            .store
            .run(move |store| {
                store.write(|w| {
                    w.queue_mail(&to, bazhen_store::NewMail::human("left"))?;
                    let (held, _) = w.queue_mail(&to, bazhen_store::NewMail::human("held"))?;
                    let accepted = MailAccepted { offline: false };
                    w.mail_step(&held, MailChange::Accepted(accepted))?;
                    Ok::<_, AppendError>(())
                })
            })
            .await
            .unwrap()
            .unwrap();
        drop(server);
        let (_again, _) = f.pickup(&listener, &[]).await;
        within_wait(Duration::from_secs(2), || !queues.threads().is_empty()).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        queues.threads()
    });
    assert_eq!(pushed, vec![THREAD.to_owned()]);
}

/// What `message` costs the writer when the channel hears it on a connection of the test's.
fn jobs_for_inbound(f: &Fixture, method: &str, params: Value) -> u64 {
    runtime().block_on(async {
        let (on, _inbox, _server, _dir) = connection(f).await;
        let message = Inbound::Notification {
            method: method.to_owned(),
            params: Some(params),
        };
        let before = f.shared.store.jobs_sent();
        super::inbound(&f.shared, &f.clocks(), message, on)
            .await
            .unwrap();
        f.shared.store.jobs_sent() - before
    })
}

/// A message that says nothing costs one writer job, whatever it is: the one that finds the
/// agent served on its thread and the session that agent is bound to.
#[test]
fn finds_the_agent_and_its_session_in_one_writer_job_for_a_message() {
    let f = fixture();
    let on_agents = json!({ "threadId": STUB_SESSION, "delta": "x" });
    let elsewhere = json!({ "threadId": "t-other", "delta": "x" });
    let method = "item/agentMessage/delta";
    assert_eq!(
        (
            jobs_for_inbound(&f, method, on_agents),
            jobs_for_inbound(&f, method, elsewhere)
        ),
        (1, 1)
    );
}

/// The sessions a report's facts name are each looked up in one writer job together, not one each.
#[test]
fn looks_up_the_sessions_a_report_names_in_one_writer_job() {
    let f = fixture();
    let resumed = |session: &str| Keyed {
        key: Key::Session(SessionKey(session.to_owned())),
        gate: Gate::None,
        fact: Observed::Resumed,
    };
    let jobs = |sessions: &[&str]| {
        let told = sessions.iter().map(|session| resumed(session)).collect();
        let before = f.shared.store.jobs_sent();
        f.told(told, None);
        f.shared.store.jobs_sent() - before
    };
    let (one, three) = (jobs(&["t-1"]), jobs(&["t-1", "t-2", "t-3"]));
    let with_own = jobs(&["t-1", STUB_SESSION, "t-3"]);
    let own = jobs(&[STUB_SESSION]);
    assert_eq!((one, three, with_own), (1, 1, own));
}

/// The sessions a connection resumed are looked up in one writer job together, not one each.
#[test]
fn looks_up_the_sessions_a_connection_resumed_in_one_writer_job() {
    let f = fixture();
    let resumed = |session: &str| Keyed {
        key: Key::Session(SessionKey(session.to_owned())),
        gate: Gate::None,
        fact: Observed::Resumed,
    };
    let jobs = |sessions: &[&str]| {
        let told = sessions.iter().map(|session| resumed(session)).collect();
        let before = f.shared.store.jobs_sent();
        f.heard(Event::Connected(told));
        f.shared.store.jobs_sent() - before
    };
    let (one, three) = (jobs(&["t-1"]), jobs(&["t-1", "t-2", "t-3"]));
    assert_eq!(three, one);
}

/// A command that starts a server, running until a permit lets it end.
struct HeldStart(tokio::sync::Semaphore);

impl RunPort for HeldStart {
    fn run<'a>(
        &'a self,
        _: &'a [String],
        _: Duration,
    ) -> bazhen_harness::BoxFuture<'a, Result<bazhen_harness::Output, bazhen_harness::RunError>>
    {
        Box::pin(async move {
            let _end = self.0.acquire().await;
            Err(bazhen_harness::RunError {
                message: "no room".to_owned(),
            })
        })
    }
}

#[test]
fn shows_a_start_installing_in_the_views_while_its_command_runs_nudging_them_at_each_change() {
    let f = fixture();
    let seen = runtime().block_on(async {
        set_now(&f, "state = 'starting'").await;
        let agent = f.agent.as_str().to_owned();
        f.shared
            .store
            .run(move |store| {
                store.write(|w| {
                    w.connection().execute(
                        "UPDATE terminals SET state = 'creating' WHERE id =
                           (SELECT terminal_id FROM agent_sessions WHERE id = ?1)",
                        [agent],
                    )
                })
            })
            .await
            .unwrap()
            .unwrap();
        let held = Arc::new(HeldStart(tokio::sync::Semaphore::new(0)));
        let run = Arc::clone(&held) as Arc<dyn RunPort>;
        let nudge = &f.shared.hooks.approvals.nudge;
        nudge.was_nudged();
        // The agent is bound, so the channel starts its server at once, and none listens.
        start_retrying(&f.shared, &run, &f.tracker, &f.stop, FIRST_RETRY);
        tokio::time::timeout(SETTLES, nudge.nudged())
            .await
            .expect("a nudge as it began");
        let during = start_phases(&f);
        held.0.add_permits(1);
        tokio::time::timeout(SETTLES, nudge.nudged())
            .await
            .expect("a nudge as it ended");
        (during, start_phases(&f))
    });
    let installing = json!("installing");
    assert_eq!(
        seen,
        ([installing.clone(), installing], [Value::Null, Value::Null])
    );
}

/// The start's phase as the fleet's row and the agent's page say it.
fn start_phases(f: &Fixture) -> [Value; 2] {
    let reader = f.shared.store.reader().unwrap();
    let agents = f.shared.agents.as_ref().unwrap().view();
    let all = serde_json::from_value(json!({})).unwrap();
    let list = reader.reads().agent_list(all, Some(&agents)).unwrap();
    let one = serde_json::from_value(json!({ "id": f.agent.as_str() })).unwrap();
    let sources = bazhen_store::AgentSources {
        snapshot: &crate::agents_testing::no_shells(),
        agents: &agents,
        kinds: &f.shared.store.kinds(),
        attention: &crate::agents_testing::inbox(&f.shared),
    };
    let page = reader.reads().agent(&one, sources).unwrap().unwrap();
    [
        (json!(list), "/lists/agents/0/startPhase"),
        (json!(page), "/lists/agent/0/starting/phase"),
    ]
    .map(|(view, at)| view.pointer(at).cloned().unwrap_or_default())
}

/// How soon a session not let go yet is tried again in these tests.
const LET_GO_AGAIN: Duration = Duration::from_millis(200);

/// Long enough for a session wrongly let go to be, short of the test's own bound.
const KEPT: Duration = Duration::from_millis(600);

/// The agent on its thread over the channel, its thread picked up, with the clock that hears
/// agents end running: a session not let go yet is tried again soon.
fn releasing() -> Fixture {
    let mut hooks = Hooks::default();
    hooks.releases = Arc::new(super::release::Releases::timed(LET_GO_AGAIN));
    fixture_with(hooks)
}

/// The server's side of [`releasing`]'s channel, once the fixture's threads are picked up.
async fn releasing_up(f: &Fixture) -> Server {
    let (mut server, _) = f.picked_up().await;
    rest_picked_up(f, &mut server).await;
    events_followed(f);
    applied_so_far(f, &mut server).await;
    server
}

/// Has the daemon hear what is recorded of its agents.
fn events_followed(f: &Fixture) {
    let source = crate::readiness::StoreSource::new(f.shared.store.clone());
    f.tracker.spawn(crate::readiness::follow(
        f.shared.clone(),
        source,
        NEVER,
        f.stop.clone(),
    ));
}

/// `agent`'s process exited, as the store records it.
async fn exits(f: &Fixture, agent: &AgentId) {
    let exited = AgentExited {
        exit: ExitStatus::Unknown,
    };
    records(f, agent, AgentChange::Exited(exited)).await;
}

/// `change` recorded of `agent`.
async fn records(f: &Fixture, agent: &AgentId, change: AgentChange) {
    let event = NewEvent::Agent {
        agent: agent.clone(),
        actor: "system".to_owned(),
        change,
    };
    f.shared
        .store
        .run(move |store| store.write(|w| w.append(&event)))
        .await
        .unwrap()
        .unwrap();
}

/// The next message the daemon sends the server, an unsubscribe too; null when none comes, for the
/// test's own assertion to fail on.
async fn told(server: &mut Server) -> Value {
    tokio::time::timeout(SETTLES, crate::agents_testing::heard(server))
        .await
        .unwrap_or_default()
}

/// What the daemon asks next, which is `method`: seen at once, before a test waits for more.
async fn due(server: &mut Server, method: &str) -> Value {
    let asked = told(server).await;
    assert_eq!(asked["method"], method, "{asked}");
    asked
}

/// Whether the daemon lets go of nothing, and asks nothing else, for as long as [`KEPT`].
async fn quiet(server: &mut Server) -> bool {
    tokio::time::timeout(KEPT, crate::agents_testing::heard(server))
        .await
        .is_err()
}

/// Answers `asked`, an unsubscribe, as the server does.
async fn unsubscribed(server: &mut Server, asked: &Value) {
    let answer = json!({ "id": asked["id"], "result": { "status": "unsubscribed" } });
    say(server, answer).await;
}

/// The method and thread of what the daemon asks next.
fn asked_of(asked: &Value) -> (Value, Value) {
    (asked["method"].clone(), asked["params"]["threadId"].clone())
}

/// Answers `asked` as the server does, a list of a thread's subagents with `subagents`.
async fn replied(server: &mut Server, asked: &Value, subagents: &[&str]) {
    let result = match asked["method"].as_str().unwrap_or_default() {
        "thread/list" => {
            let data: Vec<Value> = subagents
                .iter()
                .map(|id| json!({ "id": id, "status": { "type": "active" } }))
                .collect();
            json!({ "data": data, "nextCursor": null })
        }
        "thread/resume" => {
            let thread = &asked["params"]["threadId"];
            json!({ "thread": { "id": thread, "status": { "type": "idle" } } })
        }
        "config/read" => json!({ "config": {}, "origins": {} }),
        _ => json!({}),
    };
    say(server, json!({ "id": asked["id"], "result": result })).await;
}

/// Answers what the daemon asks until it asks no more, a list of a thread's subagents with
/// `subagents`: the method and thread of each but a read of Codex's config.
async fn all_asked(server: &mut Server, subagents: &[&str]) -> Vec<String> {
    let mut all = Vec::new();
    let mut asked = told(server).await;
    while let Some(method) = asked["method"].as_str() {
        let params = &asked["params"];
        let thread = params["threadId"]
            .as_str()
            .or(params["ancestorThreadId"].as_str());
        if method != "config/read" {
            all.push(format!("{method} {}", thread.unwrap_or_default()));
        }
        replied(server, &asked, subagents).await;
        let next = tokio::time::timeout(KEPT, crate::agents_testing::heard(server)).await;
        asked = next.unwrap_or_default();
    }
    all
}

/// What the daemon asks to end what runs on `thread`, as [`all_asked`] says it.
fn stop_of(thread: &str) -> Vec<String> {
    ["turn/interrupt", "thread/backgroundTerminals/clean"]
        .map(|method| format!("{method} {thread}"))
        .to_vec()
}

fn let_go_of(thread: &str) -> (Value, Value) {
    (json!("thread/unsubscribe"), json!(thread))
}

#[test]
fn lets_go_of_a_thread_once_its_agent_exits() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        told(&mut server).await
    });
    assert_eq!(asked_of(&asked), let_go_of(STUB_SESSION));
}

#[test]
fn keeps_a_thread_another_agent_runs_on_and_lets_it_go_once_that_one_ends_too() {
    let f = releasing();
    let bob = f.launched("k-2", "bob");
    let (kept, asked) = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        let kept = quiet(&mut server).await;
        exits(&f, &bob).await;
        (kept, told(&mut server).await)
    });
    assert_eq!((kept, asked_of(&asked)), (true, let_go_of(STUB_SESSION)));
}

#[test]
fn keeps_the_thread_an_agent_moved_off_until_the_mail_its_server_holds_there_is_taken() {
    let f = releasing();
    // Being handed to the server as the agent moves, which takes it only then.
    let message = f.queued(&f.agent, false);
    let (kept, delivered, asked) = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "idle").await;
        instructed(&mut server).await;
        let handed = quiet(&mut server).await;
        let accepting = message.clone();
        let accepted = f.shared.store.run(move |store| {
            store.write(|w| {
                let accepted = MailAccepted { offline: false };
                w.mail_step(&accepting, MailChange::Accepted(accepted))
            })
        });
        accepted.await.unwrap().unwrap();
        let kept = handed && quiet(&mut server).await;
        let text = format!("{}\nhello", bazhen_core::mail::mail_label(message.as_str()));
        let item = json!({ "type": "userMessage", "content": [{ "type": "text", "text": text }] });
        let took = json!({ "threadId": THREAD, "item": item });
        say(&mut server, notification("item/started", &took)).await;
        let asked = told(&mut server).await;
        (kept, f.state_of(&message), asked)
    });
    assert_eq!(
        (kept, delivered, asked_of(&asked)),
        (true, MailboxState::Delivered, let_go_of(THREAD))
    );
}

#[test]
fn logs_what_its_server_answered_as_it_let_go_of_a_thread() {
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    let f = releasing();
    runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        let asked = told(&mut server).await;
        unsubscribed(&mut server, &asked).await;
        all_asked(&mut server, &[]).await;
    });
    let line = format!("bazhen: let go of codex's session {STUB_SESSION}: unsubscribed");
    assert_eq!(said.times(&line), 1, "{}", said.text());
}

#[test]
fn logs_which_agent_a_thread_is_kept_for() {
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    let f = releasing();
    let bob = f.launched("k-2", "bob");
    runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        quiet(&mut server).await;
    });
    let line = format!("bazhen: codex's session {STUB_SESSION} is kept: agent {bob} is on it");
    assert_eq!(said.times(&line), 1, "{}", said.text());
}

#[test]
fn logs_that_a_thread_is_kept_while_no_connection_to_its_server_is_up() {
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    let f = releasing();
    let line = format!(
        "bazhen: codex's session {STUB_SESSION} is kept: no connection to its server is up"
    );
    runtime().block_on(async {
        drop(releasing_up(&f).await);
        exits(&f, &f.agent).await;
        let logged = async {
            while said.times(&line) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        // Judged below, with all that was logged.
        let _ = tokio::time::timeout(SETTLES, logged).await;
    });
    assert_eq!(said.times(&line), 1, "{}", said.text());
}

/// It is looked at again every little while, for as long as the mail waits.
#[test]
fn logs_once_that_a_thread_is_kept_for_the_mail_that_may_wait_there() {
    let said = crate::agents_testing::Said::default();
    let _logging = said.logging();
    let f = releasing();
    f.queued(&f.agent, false);
    runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "idle").await;
        instructed(&mut server).await;
        quiet(&mut server).await;
    });
    let line = format!(
        "bazhen: codex's session {THREAD} is kept: mail of agent {} may wait there",
        f.agent
    );
    assert_eq!(said.times(&line), 1, "{}", said.text());
}

#[test]
fn lets_go_of_an_ended_agents_thread_though_its_server_holds_mail_there() {
    let f = releasing();
    f.queued(&f.agent, true);
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        told(&mut server).await
    });
    assert_eq!(asked_of(&asked), let_go_of(STUB_SESSION));
}

#[test]
fn tries_again_to_let_go_of_a_thread_its_server_refused_to() {
    let f = releasing();
    let again = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        let first = told(&mut server).await;
        let error = json!({ "code": -32600, "message": "not now" });
        say(&mut server, json!({ "id": first["id"], "error": error })).await;
        all_asked(&mut server, &[]).await
    });
    let mut asked = stop_of(STUB_SESSION);
    asked.push(format!("thread/list {STUB_SESSION}"));
    asked.push(format!("thread/unsubscribe {STUB_SESSION}"));
    assert_eq!(again, asked);
}

#[test]
fn ends_what_an_ended_agent_left_running_and_then_what_its_subagents_did() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        all_asked(&mut server, &["t-younger", "t-older"]).await
    });
    let mut all = vec![format!("thread/unsubscribe {STUB_SESSION}")];
    all.extend(stop_of(STUB_SESSION));
    all.push(format!("thread/list {STUB_SESSION}"));
    all.extend(stop_of("t-older"));
    all.extend(stop_of("t-younger"));
    assert_eq!(asked, all);
}

#[test]
fn ends_nothing_on_a_subagents_thread_another_agent_is_on() {
    let f = releasing();
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        "external_ref = json_set(external_ref, '$.id', 't-bob')",
    );
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        all_asked(&mut server, &["t-other", "t-bob"]).await
    });
    let after: Vec<String> = asked
        .into_iter()
        .skip_while(|asked| !asked.starts_with("thread/list"))
        .skip(1)
        .collect();
    assert_eq!(after, stop_of("t-other"));
}

#[test]
fn ends_nothing_an_agent_being_closed_runs_while_its_program_may_be_up() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        records(&f, &f.agent, AgentChange::Closing).await;
        all_asked(&mut server, &[]).await
    });
    assert_eq!(asked, [format!("thread/unsubscribe {STUB_SESSION}")]);
}

/// Its turn would be ended for the one before it otherwise.
#[test]
fn starts_an_agent_again_on_its_thread_only_once_what_it_left_running_there_is_ended() {
    let f = releasing();
    let (waited, asked) = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        let generation = {
            let reader = f.shared.store.reader().unwrap();
            let found = reader.reads().agent_terminal(f.agent.as_str()).unwrap();
            found.unwrap().generation.unwrap()
        };
        records(&f, &f.agent, AgentChange::Lost).await;
        let off = told(&mut server).await;
        unsubscribed(&mut server, &off).await;
        let ending = told(&mut server).await;
        assert_eq!(ending["method"], "turn/interrupt", "{ending}");
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let relaunch = RelaunchAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation,
            fresh: None,
            launcher_digest: None,
        };
        let agent = f.agent.clone();
        f.tracker.spawn(async move {
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(async {}) };
            agents
                .relaunch(agent.as_str(), &relaunch, None, replaced)
                .await
        });
        let waited = quiet(&mut server).await;
        say(&mut server, json!({ "id": ending["id"], "result": {} })).await;
        (waited, all_asked(&mut server, &[]).await)
    });
    let first: Vec<&str> = asked.iter().take(3).map(String::as_str).collect();
    let [_, commands] = <[String; 2]>::try_from(stop_of(STUB_SESSION)).unwrap();
    assert_eq!(
        (waited, first),
        (
            true,
            vec![
                commands.as_str(),
                &format!("thread/list {STUB_SESSION}"),
                &format!("thread/resume {STUB_SESSION}"),
            ]
        )
    );
}

/// An agent of [`releasing`]'s, launched on the thread `t-new`, being closed: its server's side,
/// once the daemon has asked it to end the agent's turn, the request, and the close.
async fn closing_on_a_turn(
    f: &Fixture,
) -> (
    Server,
    Value,
    AgentId,
    JoinHandle<Result<AgentCommandResponse, AgentError>>,
) {
    let mut server = releasing_up(f).await;
    let launched = f.launching("k-2");
    started_thread(&mut server, "t-new").await;
    let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
    let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
    let close = CloseAgentRequest {
        idempotency_key: "k-3".to_owned(),
        generation: 0,
        force: None,
        keep_shells: None,
        confirm_busy: None,
        confirmed_busy: None,
    };
    let closed = agent.clone();
    let closing = f
        .tracker
        .spawn(async move { agents.close(closed.as_str(), &close, None).await });
    loop {
        let asked = told(&mut server).await;
        if asked["method"] != "thread/unsubscribe" {
            return (server, asked, agent, closing);
        }
        unsubscribed(&mut server, &asked).await;
    }
}

fn state_of(f: &Fixture, agent: &AgentId) -> Option<String> {
    let reader = f.shared.store.reader().unwrap();
    reader.reads().agent_state(agent.as_str()).unwrap()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn records_an_agent_closed_only_once_its_turn_and_commands_are_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = releasing();
    let seen = runtime().block_on(async {
        let (mut server, ending, agent, closing) = closing_on_a_turn(&f).await;
        assert_eq!(ending["method"], "turn/interrupt", "{ending}");
        let waited = quiet(&mut server).await && !closing.is_finished();
        let before = state_of(&f, &agent);
        say(&mut server, json!({ "id": ending["id"], "result": {} })).await;
        all_asked(&mut server, &[]).await;
        within(LIMIT, closing).await.unwrap().unwrap();
        (waited, before, state_of(&f, &agent))
    });
    let state = |state: &str| Some(state.to_owned());
    assert_eq!(seen, (true, state("closing"), state("closed")));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_an_agent_whose_server_never_says_its_turn_is_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = releasing();
    let closed = runtime().block_on(async {
        let (_server, _ending, agent, closing) = closing_on_a_turn(&f).await;
        let closed = tokio::time::timeout(SETTLES, closing).await.is_ok();
        (closed, state_of(&f, &agent))
    });
    assert_eq!(closed, (true, Some("closed".to_owned())));
}

/// The next request but a read of Codex's config, which is answered; null when none comes.
async fn asked_next(server: &mut Server) -> Value {
    loop {
        let asked = told(server).await;
        if asked["method"] != "config/read" {
            return asked;
        }
        let policy = json!({ "config": {}, "origins": {} });
        say(server, json!({ "id": asked["id"], "result": policy })).await;
    }
}

/// Answers `asked`, a resume, with its thread idle.
async fn loaded(server: &mut Server, asked: &Value) {
    let thread = json!({ "id": asked["params"]["threadId"], "status": { "type": "idle" } });
    say(
        server,
        json!({ "id": asked["id"], "result": { "thread": thread } }),
    )
    .await;
}

/// Where the agent's process runs, as its start recorded it, once started again there.
async fn runs_at(f: &Fixture) -> AgentProcessAdopted {
    let agent = f.agent.clone();
    let running = f.shared.store.run(move |store| {
        store.write(|w| {
            Ok::<_, AppendError>(w.connection().query_row(
                "SELECT payload FROM events WHERE type = 'agent.running' AND entity_id = ?",
                [agent.as_str()],
                |row| row.get::<_, String>(0),
            )?)
        })
    });
    let running: Value = serde_json::from_str(&running.await.unwrap().unwrap()).unwrap();
    let mut at = running["runtimeRef"].clone();
    at["locator"]["generation"] = json!("1");
    serde_json::from_value(json!({ "runtimeRef": at })).unwrap()
}

#[test]
fn picks_a_thread_up_again_once_its_exited_agents_process_is_found_running() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        all_asked(&mut server, &[]).await;
        // Until the daemon has seen that nobody is on it, which would find the agent back itself.
        let let_go = quiet(&mut server).await;
        let adopted = AgentChange::ProcessAdopted(runs_at(&f).await);
        records(&f, &f.agent, adopted).await;
        let back = asked_next(&mut server).await;
        loaded(&mut server, &back).await;
        (let_go, asked_of(&back), quiet(&mut server).await)
    });
    let back = (json!("thread/resume"), json!(STUB_SESSION));
    assert_eq!(asked, (true, back, true));
}

/// Which session it is on unreadable just as its process is found.
#[test]
fn picks_an_adopted_agents_thread_up_again_once_the_store_says_which_it_is() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        all_asked(&mut server, &[]).await;
        let let_go = quiet(&mut server).await;
        let event = NewEvent::Agent {
            agent: f.agent.clone(),
            actor: "system".to_owned(),
            change: AgentChange::ProcessAdopted(runs_at(&f).await),
        };
        let adopted = f.shared.store.run(move |store| {
            store.write(|w| {
                w.append(&event)?;
                let away = "ALTER TABLE agent_sessions RENAME TO away";
                w.connection().execute_batch(away)?;
                Ok::<_, AppendError>(())
            })
        });
        adopted.await.unwrap().unwrap();
        let waited = quiet(&mut server).await;
        let back = f.shared.store.run(|store| {
            store.write(|w| {
                let back = "ALTER TABLE away RENAME TO agent_sessions";
                w.connection().execute_batch(back)?;
                Ok::<_, AppendError>(())
            })
        });
        back.await.unwrap().unwrap();
        (let_go, waited, asked_of(&asked_next(&mut server).await))
    });
    let back = (json!("thread/resume"), json!(STUB_SESSION));
    assert_eq!(asked, (true, true, back));
}

#[test]
fn lets_go_of_the_thread_of_an_agent_that_ended_as_a_new_connection_picked_it_up() {
    let f = releasing();
    let (waited, asked) = runtime().block_on(async {
        let listener = f.started();
        events_followed(&f);
        let mut server = f.handshaken(&listener).await;
        let pickup = asked_next(&mut server).await;
        exits(&f, &f.agent).await;
        let waited = quiet(&mut server).await;
        loaded(&mut server, &pickup).await;
        (waited, told(&mut server).await)
    });
    assert_eq!((waited, asked_of(&asked)), (true, let_go_of(STUB_SESSION)));
}

/// What a daemon started again does for an exited agent's thread: a connection is told only of the
/// threads it asks for.
#[test]
fn a_new_connection_picks_up_no_ended_agents_thread() {
    let f = releasing();
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        "external_ref = json_set(external_ref, '$.id', 't-bob')",
    );
    f.set("state = 'exited'");
    let asked = runtime().block_on(async {
        let listener = f.started();
        events_followed(&f);
        let mut server = f.handshaken(&listener).await;
        let pickup = asked_next(&mut server).await;
        loaded(&mut server, &pickup).await;
        (asked_of(&pickup), quiet(&mut server).await)
    });
    assert_eq!(asked, ((json!("thread/resume"), json!("t-bob")), true));
}

#[test]
fn lets_go_of_the_thread_of_an_agent_lost_or_closing() {
    for ends in [AgentChange::Lost, AgentChange::Closing] {
        let f = releasing();
        let case = format!("{ends:?}");
        let asked = runtime().block_on(async {
            let mut server = releasing_up(&f).await;
            records(&f, &f.agent, ends).await;
            told(&mut server).await
        });
        assert_eq!(asked_of(&asked), let_go_of(STUB_SESSION), "{case}");
    }
}

/// A start again as the store records it, requested and then refused, of an agent that ended so.
fn refused_starts() -> [(&'static str, AgentChange, [AgentChange; 2]); 2] {
    let respawn = AgentRespawnRejected {
        reason: RespawnRejectedReason::Unavailable,
        detail: None,
    };
    let requested = AgentRelaunchRequested {
        terminal_id: TerminalId::mint(1, [7; 16]),
        generation: 2,
        fresh: false,
        runtime: None,
    };
    let relaunch = AgentRelaunchRejected {
        reason: RelaunchRejectedReason::Unavailable,
        detail: None,
    };
    let exited = AgentExited {
        exit: ExitStatus::Unknown,
    };
    [
        (
            "respawn",
            AgentChange::Exited(exited),
            [
                AgentChange::RespawnRequested,
                AgentChange::RespawnRejected(respawn),
            ],
        ),
        (
            "relaunch",
            AgentChange::Lost,
            [
                AgentChange::RelaunchRequested(requested),
                AgentChange::RelaunchRejected(relaunch),
            ],
        ),
    ]
}

/// The start is requested either while the first letting go is unanswered, so the daemon finds the
/// agent back on its thread, or once it has found nobody there and is ending what ran.
#[test]
fn lets_go_again_of_the_thread_of_an_agent_whose_start_again_was_refused() {
    for found_back in [true, false] {
        for (start, ends, [requested, rejected]) in refused_starts() {
            let f = releasing();
            let asked = runtime().block_on(async {
                let mut server = releasing_up(&f).await;
                records(&f, &f.agent, ends).await;
                let off = told(&mut server).await;
                assert_eq!(asked_of(&off), let_go_of(STUB_SESSION));
                if found_back {
                    records(&f, &f.agent, requested).await;
                    unsubscribed(&mut server, &off).await;
                } else {
                    unsubscribed(&mut server, &off).await;
                    let ending = asked_next(&mut server).await;
                    assert_eq!(ending["method"], "turn/interrupt", "{ending}");
                    records(&f, &f.agent, requested).await;
                    records(&f, &f.agent, rejected.clone()).await;
                    replied(&mut server, &ending, &[]).await;
                }
                let mut asked = asked_next(&mut server).await;
                if found_back {
                    assert_eq!(asked["method"], "thread/resume", "{asked}");
                    records(&f, &f.agent, rejected).await;
                }
                while !asked.is_null() && asked["method"] != "thread/unsubscribe" {
                    replied(&mut server, &asked, &[]).await;
                    asked = asked_next(&mut server).await;
                }
                asked_of(&asked)
            });
            assert_eq!(
                asked,
                let_go_of(STUB_SESSION),
                "{start}, found back: {found_back}"
            );
        }
    }
}

/// The fixture's agent starts, and its harness says it is up.
async fn comes_up(f: &Fixture) {
    set_now(f, "state = 'starting'").await;
    let up = bazhen_protocol::agent_events::AgentReady {
        sign: bazhen_protocol::agent_events::ReadySign::CodexTitle,
    };
    records(f, &f.agent, AgentChange::Ready(up)).await;
}

/// A thread's queue as Codex lists it, `mail` of Bazhen's its first message; empty without.
fn queue_of(mail: Option<&MessageId>) -> Value {
    let data: Vec<Value> = mail
        .map(|mail| {
            let text = format!("{}\nhello", bazhen_core::mail::mail_label(mail.as_str()));
            json!({ "id": "q-1", "clientUserMessageId": "c-1", "input": [{ "type": "text", "text": text }] })
        })
        .into_iter()
        .collect();
    json!({ "data": data, "nextCursor": null })
}

/// Answers `asked` with `result`: the method asked.
async fn answering(server: &mut Server, asked: &Value, result: Value) -> Value {
    say(server, json!({ "id": asked["id"], "result": result })).await;
    asked["method"].clone()
}

/// The methods the daemon asks until it asks nothing for [`KEPT`], each answered with nothing in it.
async fn asked_until_quiet(server: &mut Server) -> Vec<Value> {
    let mut asked = Vec::new();
    while let Ok(next) = tokio::time::timeout(KEPT, crate::agents_testing::heard(server)).await {
        asked.push(answering(server, &next, json!({})).await);
    }
    asked
}

/// Runs `sql` on the store.
async fn run_sql(f: &Fixture, sql: &'static str) {
    let ran = f.shared.store.run(move |store| {
        store.write(|w| {
            w.connection().execute_batch(sql)?;
            Ok::<_, AppendError>(())
        })
    });
    ran.await.unwrap().unwrap();
}

/// A turn's summary as Codex lists it, opened by the user's `text`.
fn turn_of(text: &str) -> Value {
    let opened = json!({ "type": "userMessage", "content": [{ "type": "text", "text": text }] });
    json!({ "id": "turn-1", "items": [opened], "status": "completed" })
}

/// Answers what the daemon asks next, the turns of the agent's thread, with one that each of
/// `mail` opened.
async fn turns_asked(server: &mut Server, mail: &[&MessageId]) {
    turns_asked_of(server, STUB_SESSION, mail).await;
}

/// The same, of the thread `thread`.
async fn turns_asked_of(server: &mut Server, thread: &str, mail: &[&MessageId]) {
    let asked = told(server).await;
    let turns = (json!("thread/turns/list"), json!(thread));
    assert_eq!(asked_of(&asked), turns, "{asked}");
    let data: Vec<Value> = mail
        .iter()
        .map(|mail| {
            let label = bazhen_core::mail::mail_label(mail.as_str());
            turn_of(&format!("{label}\nhello"))
        })
        .collect();
    answering(server, &asked, json!({ "data": data, "nextCursor": null })).await;
}

/// [`releasing_up`] where Codex holds the agent's mail, once it has said no turn took any.
async fn up_holding(f: &Fixture) -> Server {
    let mut server = releasing_up(f).await;
    turns_asked(&mut server, &[]).await;
    server
}

/// Waits until `message` shows as delivered.
async fn delivered(f: &Fixture, message: &MessageId) {
    until("the message never showed as delivered", || {
        f.state_of(message) == MailboxState::Delivered
    })
    .await;
}

#[test]
fn has_codex_go_on_with_the_mail_it_holds_once_its_agent_started() {
    let (f, queues) = quick(100, 500);
    let held = f.queued(&f.agent, true);
    let (start, more) = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let list = told(&mut server).await;
        let asked = (json!("thread/queue/list"), json!(STUB_SESSION));
        assert_eq!(asked_of(&list), asked);
        answering(&mut server, &list, queue_of(Some(&held))).await;
        let start = told(&mut server).await;
        answering(&mut server, &start, json!({ "turn": {} })).await;
        (start, !quiet(&mut server).await)
    });
    assert_eq!(start["method"], "thread/queue/start");
    assert_eq!(
        start["params"],
        json!({ "threadId": STUB_SESSION, "queuedSubmissionId": "q-1" })
    );
    assert!(!more, "asked again");
    assert_eq!(queues.0.lock().unwrap().len(), 0);
}

#[test]
fn hands_an_agents_waiting_mail_over_before_codex_goes_on_with_it() {
    let (f, queues) = quick(100, 500);
    f.queued(&f.agent, false);
    let (list, pushed) = runtime().block_on(async {
        // Not up as the daemon connects, so that its mail still waits as it starts.
        set_now(&f, "state = 'starting'").await;
        let mut server = releasing_up(&f).await;
        connection_pushed(&f).await;
        assert_eq!(queues.0.lock().unwrap().len(), 0, "pushed before it was up");
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let list = told(&mut server).await;
        (list, queues.0.lock().unwrap().len())
    });
    assert_eq!((&list["method"], pushed), (&json!("thread/queue/list"), 1));
}

#[test]
fn asks_codex_to_go_on_once_for_each_of_two_starts_close_together_and_starts_a_message_once() {
    let (f, _queues) = quick(100, 500);
    let held = f.queued(&f.agent, true);
    let asked = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let list = told(&mut server).await;
        // Started again before Codex has answered for the first start.
        comes_up(&f).await;
        let mut asked = vec![answering(&mut server, &list, queue_of(Some(&held))).await];
        let start = told(&mut server).await;
        asked.push(answering(&mut server, &start, json!({ "turn": {} })).await);
        turns_asked(&mut server, &[]).await;
        let again = told(&mut server).await;
        asked.push(answering(&mut server, &again, queue_of(None)).await);
        assert!(quiet(&mut server).await, "asked after an empty queue");
        asked
    });
    assert_eq!(
        asked,
        [
            "thread/queue/list",
            "thread/queue/start",
            "thread/queue/list"
        ]
    );
}

/// As one whose connection ends before it is answered: the next connection wakes the agent's mail.
#[test]
fn asks_codex_again_to_go_on_at_the_next_wake_where_the_first_ask_failed() {
    let (f, _queues) = quick(100, 500);
    f.queued(&f.agent, true);
    let (first, again) = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let first = told(&mut server).await;
        let failed = json!({ "code": -32603, "message": "internal error" });
        say(&mut server, json!({ "id": first["id"], "error": failed })).await;
        assert!(quiet(&mut server).await, "asked again unwoken");
        crate::mail::push_queued(&f.shared, &f.agent);
        turns_asked(&mut server, &[]).await;
        (first, told(&mut server).await)
    });
    let list = (json!("thread/queue/list"), json!(STUB_SESSION));
    assert_eq!((asked_of(&first), asked_of(&again)), (list.clone(), list));
}

/// A turn the user starts between Codex's list and its start: that turn goes on with the mail as it
/// completes.
#[test]
fn leaves_the_mail_codex_holds_to_a_turn_begun_before_it_could_go_on() {
    let (f, queues) = quick(100, 500);
    let held = f.queued(&f.agent, true);
    let (start, asked_none) = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let list = told(&mut server).await;
        answering(&mut server, &list, queue_of(Some(&held))).await;
        let start = told(&mut server).await;
        let busy =
            json!({ "code": -32600, "message": "thread already has an active or pending turn" });
        say(&mut server, json!({ "id": start["id"], "error": busy })).await;
        assert!(quiet(&mut server).await, "asked again unwoken");
        crate::mail::push_queued(&f.shared, &f.agent);
        (start, quiet(&mut server).await)
    });
    assert_eq!(start["method"], "thread/queue/start");
    assert!(asked_none, "asked again");
    assert_eq!(f.state_of(&held), MailboxState::QueuedInCodex);
    assert_eq!(queues.0.lock().unwrap().len(), 0);
}

#[test]
fn asks_codex_to_go_on_with_nothing_where_the_start_again_was_refused() {
    let (f, _queues) = quick(100, 500);
    f.queued(&f.agent, true);
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        set_now(&f, "state = 'exited'").await;
        records(&f, &f.agent, AgentChange::RespawnRequested).await;
        let refused = bazhen_protocol::agent_events::AgentRespawnRejected {
            reason: bazhen_protocol::agent_events::RespawnRejectedReason::Unavailable,
            detail: None,
        };
        records(&f, &f.agent, AgentChange::RespawnRejected(refused)).await;
        let mut asked = asked_until_quiet(&mut server).await;
        // Up without a start of its own, so that a start left marked would show.
        set_now(&f, "state = 'running'").await;
        crate::mail::push_queued(&f.shared, &f.agent);
        asked.extend(asked_until_quiet(&mut server).await);
        asked
    });
    assert!(
        !asked.iter().any(|method| method
            .as_str()
            .is_some_and(|m| m.starts_with("thread/queue/"))),
        "{asked:?}"
    );
}

/// As after the daemon alone restarts, and as each message sent to an agent that is up.
#[test]
fn asks_codex_to_go_on_with_no_mail_of_an_agent_that_was_up_all_along() {
    let (f, queues) = quick(100, 500);
    f.queued(&f.agent, true);
    f.queued(&f.agent, false);
    let (asked_none, pushed) = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        crate::mail::resume_queued(&f.shared).await;
        let asked_none = quiet(&mut server).await;
        (asked_none, queues.0.lock().unwrap().len())
    });
    assert_eq!((asked_none, pushed), (true, 1));
}

#[test]
fn shows_mail_a_turn_took_before_a_new_connection_as_delivered() {
    let (f, _queues) = quick(100, 500);
    let [took, waits] = [(); 2].map(|()| f.queued(&f.agent, true));
    let asked_none = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        turns_asked(&mut server, &[&took]).await;
        delivered(&f, &took).await;
        quiet(&mut server).await
    });
    assert_eq!(
        (asked_none, f.state_of(&waits)),
        (true, MailboxState::QueuedInCodex)
    );
}

#[test]
fn shows_mail_a_turn_took_before_its_agent_started_as_delivered_and_goes_on_with_the_rest() {
    let (f, _queues) = quick(100, 500);
    let [took, waits] = [(); 2].map(|()| f.queued(&f.agent, true));
    runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[&took]).await;
        let list = due(&mut server, "thread/queue/list").await;
        assert_eq!(f.state_of(&took), MailboxState::Delivered);
        answering(&mut server, &list, queue_of(Some(&waits))).await;
        due(&mut server, "thread/queue/start").await;
    });
    assert_eq!(f.state_of(&waits), MailboxState::QueuedInCodex);
}

#[test]
fn asks_nothing_of_a_queue_whose_mail_turns_took_before_its_agent_started() {
    let (f, _queues) = quick(100, 500);
    let took = f.queued(&f.agent, true);
    let asked_none = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        turns_asked(&mut server, &[&took]).await;
        delivered(&f, &took).await;
        quiet(&mut server).await
    });
    assert!(asked_none);
}

#[test]
fn goes_on_with_the_mail_codex_holds_though_it_didnt_say_which_a_turn_took() {
    let (f, _queues) = quick(100, 500);
    let held = f.queued(&f.agent, true);
    runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        let turns = due(&mut server, "thread/turns/list").await;
        let failed = json!({ "code": -32603, "message": "internal error" });
        say(&mut server, json!({ "id": turns["id"], "error": failed })).await;
        let list = due(&mut server, "thread/queue/list").await;
        answering(&mut server, &list, queue_of(Some(&held))).await;
        let start = due(&mut server, "thread/queue/start").await;
        answering(&mut server, &start, json!({ "turn": {} })).await;
        assert!(quiet(&mut server).await, "asked again unwoken");
        crate::mail::push_queued(&f.shared, &f.agent);
        turns_asked(&mut server, &[]).await;
    });
}

#[test]
fn goes_on_with_the_rest_where_what_a_turn_took_couldnt_be_recorded_and_asks_for_it_again() {
    let (f, _queues) = quick(100, 500);
    let [took, waits] = [(); 2].map(|()| f.queued(&f.agent, true));
    runtime().block_on(async {
        let mut server = up_holding(&f).await;
        run_sql(
            &f,
            "CREATE TRIGGER full BEFORE UPDATE ON mailbox BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .await;
        comes_up(&f).await;
        turns_asked(&mut server, &[&took]).await;
        let list = due(&mut server, "thread/queue/list").await;
        answering(&mut server, &list, queue_of(Some(&waits))).await;
        let start = due(&mut server, "thread/queue/start").await;
        answering(&mut server, &start, json!({ "turn": {} })).await;
        run_sql(&f, "DROP TRIGGER full").await;
        crate::mail::push_queued(&f.shared, &f.agent);
        turns_asked(&mut server, &[&took]).await;
        delivered(&f, &took).await;
    });
}

/// Has the fixture's agent asked to start again after it ended, as a respawn does.
async fn asked_to_start(f: &Fixture) {
    set_now(f, "state = 'exited'").await;
    records(f, &f.agent, AgentChange::RespawnRequested).await;
}

/// Answers what the daemon asks next, the turns of the agent's thread, with one that was cut short
/// just now, before it held what opened it.
async fn cut_short_asked(server: &mut Server) {
    let asked = due(server, "thread/turns/list").await;
    let now = jiff::Timestamp::now().as_second();
    let cut = json!({ "id": "turn-1", "items": [], "status": "interrupted", "startedAt": now,
        "completedAt": now });
    answering(server, &asked, json!({ "data": [cut], "nextCursor": null })).await;
}

#[test]
fn hands_mail_codex_dropped_over_again_ahead_of_what_waited_once_as_its_agent_starts() {
    let (f, queues) = quick(100, 500);
    let lost = f.queued(&f.agent, true);
    let later = f.queued(&f.agent, false);
    let asked_no_more = runtime().block_on(async {
        // Not up as the daemon connects, so that the later mail still waits as it starts.
        set_now(&f, "state = 'starting'").await;
        let mut server = releasing_up(&f).await;
        connection_pushed(&f).await;
        asked_to_start(&f).await;
        comes_up(&f).await;
        let queue = due(&mut server, "thread/queue/list").await;
        assert_eq!(
            queues.0.lock().unwrap().len(),
            0,
            "pushed before Codex said"
        );
        answering(&mut server, &queue, queue_of(None)).await;
        cut_short_asked(&mut server).await;
        // What a start asks besides. A wake after it asks for no dropped mail again.
        turns_asked(&mut server, &[]).await;
        let first = due(&mut server, "thread/queue/list").await;
        answering(&mut server, &first, queue_of(None)).await;
        crate::mail::push_queued(&f.shared, &f.agent);
        quiet(&mut server).await
    });
    let pushed: Vec<String> = queues
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|argv| argv.join(" "))
        .collect();
    let order = [&lost, &later].map(|id| pushed.iter().position(|run| run.contains(id.as_str())));
    assert_eq!((pushed.len(), order), (2, [Some(0), Some(1)]), "{pushed:?}");
    assert_eq!(
        (f.state_of(&lost), asked_no_more),
        (MailboxState::QueuedInCodex, true)
    );
}

#[test]
fn hands_nothing_over_again_and_goes_on_where_codex_doesnt_say_what_it_still_holds() {
    let (f, queues) = quick(100, 500);
    let held = f.queued(&f.agent, true);
    runtime().block_on(async {
        let mut server = up_holding(&f).await;
        asked_to_start(&f).await;
        comes_up(&f).await;
        let queue = due(&mut server, "thread/queue/list").await;
        let failed = json!({ "code": -32603, "message": "internal error" });
        say(&mut server, json!({ "id": queue["id"], "error": failed })).await;
        turns_asked(&mut server, &[]).await;
        let list = due(&mut server, "thread/queue/list").await;
        answering(&mut server, &list, queue_of(Some(&held))).await;
        due(&mut server, "thread/queue/start").await;
    });
    assert_eq!(f.state_of(&held), MailboxState::QueuedInCodex);
    assert_eq!(queues.0.lock().unwrap().len(), 0);
}

#[test]
fn goes_on_with_nothing_for_an_agent_that_ended_as_it_was_asked_until_it_is_up() {
    let (f, _queues) = quick(100, 500);
    f.queued(&f.agent, true);
    let (asked_none, list) = runtime().block_on(async {
        let mut server = up_holding(&f).await;
        comes_up(&f).await;
        let turns = told(&mut server).await;
        set_now(&f, "state = 'exited'").await;
        answering(&mut server, &turns, json!({ "data": [] })).await;
        let asked_none = quiet(&mut server).await;
        set_now(&f, "state = 'running'").await;
        crate::mail::push_queued(&f.shared, &f.agent);
        turns_asked(&mut server, &[]).await;
        (asked_none, told(&mut server).await)
    });
    assert_eq!(
        (asked_none, &list["method"]),
        (true, &json!("thread/queue/list"))
    );
}

/// Taken while the agent was on another thread, whose turns alone the daemon was told of.
#[test]
fn shows_mail_a_turn_took_on_a_thread_its_agent_moved_to_as_delivered() {
    let (f, _queues) = quick(100, 500);
    let took = f.queued(&f.agent, true);
    runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        turns_asked_of(&mut server, THREAD, &[]).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "idle").await;
        instructed(&mut server).await;
        turns_asked_of(&mut server, OTHER, &[&took]).await;
        delivered(&f, &took).await;
    });
}

#[test]
fn asks_nothing_of_codex_where_it_holds_none_of_an_agents_mail() {
    let (f, _queues) = quick(100, 500);
    let asked_none = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        comes_up(&f).await;
        quiet(&mut server).await
    });
    assert!(asked_none);
}

/// Its turn begins as the daemon asks, so both the server's own word and its answer tell of it.
#[test]
fn shows_mail_told_of_twice_as_delivered_once() {
    let (f, _queues) = quick(100, 500);
    let took = f.queued(&f.agent, true);
    let asked_none = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        let label = bazhen_core::mail::mail_label(took.as_str());
        let item = turn_of(&format!("{label}\nhello"))["items"][0].clone();
        let began = json!({ "threadId": STUB_SESSION, "item": item });
        say(&mut server, notification("item/started", &began)).await;
        delivered(&f, &took).await;
        turns_asked(&mut server, &[&took]).await;
        quiet(&mut server).await
    });
    assert_eq!((asked_none, f.of("mailbox.delivered").len()), (true, 1));
}

#[test]
fn shows_mail_a_turn_took_while_its_thread_was_unloaded_as_delivered_once_picked_up() {
    let (f, _queues) = quick(100, 500);
    let took = f.queued(&f.agent, true);
    runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        turns_asked(&mut server, &[]).await;
        unload(&f, &mut server).await;
        resumed(&mut server, "active", std::time::Instant::now()).await;
        turns_asked(&mut server, &[&took]).await;
        delivered(&f, &took).await;
    });
}

/// Asked as the agent came up alone, a turn begun between that and the pickup would go untold.
#[test]
fn shows_mail_a_turn_took_before_an_agent_up_again_had_its_thread_picked_up_as_delivered() {
    let (f, _queues) = quick(100, 500);
    let took = f.queued(&f.agent, true);
    runtime().block_on(async {
        let mut server = up_holding(&f).await;
        exits(&f, &f.agent).await;
        all_asked(&mut server, &[]).await;
        assert!(quiet(&mut server).await, "not let go of");
        let adopted = AgentChange::ProcessAdopted(runs_at(&f).await);
        records(&f, &f.agent, adopted).await;
        let back = asked_next(&mut server).await;
        assert_eq!(back["method"], "thread/resume", "{back}");
        comes_up(&f).await;
        turns_asked(&mut server, &[]).await;
        let list = told(&mut server).await;
        answering(&mut server, &list, queue_of(None)).await;
        loaded(&mut server, &back).await;
        turns_asked(&mut server, &[&took]).await;
        delivered(&f, &took).await;
    });
}

#[test]
fn lets_go_of_the_thread_a_move_was_refused_onto() {
    let f = releasing();
    let bob = f.launched("k-2", "bob");
    f.set_on(
        &bob,
        &format!("external_ref = json_set(external_ref, '$.id', '{OTHER}'), state = 'exited'"),
    );
    let asked = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "idle").await;
        let asked = told(&mut server).await;
        unsubscribed(&mut server, &asked).await;
        (asked_of(&asked), quiet(&mut server).await)
    });
    assert_eq!(asked, (let_go_of(OTHER), true));
}

/// Answers what the daemon asks until it asks no more: of each thread it asked for or let go,
/// whether it is told of it now.
async fn told_of(server: &mut Server) -> BTreeMap<String, bool> {
    let mut told_of = BTreeMap::new();
    loop {
        let asked = asked_next(server).await;
        let thread = asked["params"]["threadId"].as_str().map(str::to_owned);
        let Some(thread) = thread else {
            return told_of;
        };
        let resumes = asked["method"] == "thread/resume";
        if resumes {
            loaded(server, &asked).await;
        } else {
            unsubscribed(server, &asked).await;
        }
        told_of.insert(thread, resumes);
    }
}

/// The agent lost and relaunched fresh on the thread `t-new`, while its old thread's letting go
/// is still unanswered: whether the relaunch went, and what the daemon is told of after.
fn relaunched_fresh(f: &Fixture) -> (bool, BTreeMap<String, bool>) {
    runtime().block_on(async {
        let mut server = releasing_up(f).await;
        let generation = {
            let reader = f.shared.store.reader().unwrap();
            let found = reader.reads().agent_terminal(f.agent.as_str()).unwrap();
            found.unwrap().generation.unwrap()
        };
        records(f, &f.agent, AgentChange::Lost).await;
        let off = told(&mut server).await;
        assert_eq!(asked_of(&off), let_go_of(STUB_SESSION));
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let relaunch = RelaunchAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation,
            fresh: Some(true),
            launcher_digest: None,
        };
        let agent = f.agent.clone();
        let relaunched = f.tracker.spawn(async move {
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(async {}) };
            agents
                .relaunch(agent.as_str(), &relaunch, None, replaced)
                .await
        });
        let start = asked_next(&mut server).await;
        // Let go while the agent starts, still bound to it.
        unsubscribed(&mut server, &off).await;
        let back = asked_next(&mut server).await;
        assert_eq!(
            asked_of(&back),
            (json!("thread/resume"), json!(STUB_SESSION))
        );
        loaded(&mut server, &back).await;
        let started = json!({ "thread": { "id": "t-new" } });
        say(&mut server, json!({ "id": start["id"], "result": started })).await;
        let injected = asked_next(&mut server).await;
        say(&mut server, json!({ "id": injected["id"], "result": {} })).await;
        let went = within(LIMIT, relaunched).await.unwrap().is_ok();
        (went, told_of(&mut server).await)
    })
}

#[test]
fn lets_go_of_the_old_thread_of_an_agent_relaunched_fresh_though_it_was_picked_up_meanwhile() {
    let f = releasing();
    let told_of = relaunched_fresh(&f);
    let off = BTreeMap::from([(STUB_SESSION.to_owned(), false)]);
    assert_eq!(told_of, (true, off));
}

#[test]
fn lets_go_of_both_threads_of_a_fresh_relaunch_its_runtime_refused() {
    let f = releasing();
    f.fake
        .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
    let told_of = relaunched_fresh(&f);
    let off = [STUB_SESSION, "t-new"].map(|thread| (thread.to_owned(), false));
    assert_eq!(told_of, (false, BTreeMap::from(off)));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_again_for_the_thread_of_a_respawn_its_server_was_still_unloading() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = releasing();
    let (again, respawned) = runtime().block_on(async {
        let listener = f.started();
        let mut server = f.handshaken(&listener).await;
        let pickup = asked_next(&mut server).await;
        loaded(&mut server, &pickup).await;
        let launched = f.launching("k-2");
        started_thread(&mut server, "t-new").await;
        let agent = within(LIMIT, launched).await.unwrap().unwrap().agent_id;
        let generation = f.exited(&agent).await;
        let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
        let respawn = RespawnAgentRequest {
            idempotency_key: "k-3".to_owned(),
            generation,
            launcher_digest: None,
        };
        let respawned = f.tracker.spawn(async move {
            let replaced = |_| -> BoxFuture<'static, ()> { Box::pin(async {}) };
            agents
                .respawn(agent.as_str(), &respawn, None, replaced)
                .await
        });
        let first = asked_next(&mut server).await;
        let why = "thread t-new is closing; retry thread/resume after the thread is closed";
        let closing = json!({ "code": -32600, "message": why });
        say(&mut server, json!({ "id": first["id"], "error": closing })).await;
        let again = asked_next(&mut server).await;
        loaded(&mut server, &again).await;
        let respawned = within(LIMIT, respawned).await.unwrap();
        (asked_of(&again), respawned.is_ok())
    });
    assert_eq!(
        (again, respawned),
        ((json!("thread/resume"), json!("t-new")), true)
    );
}

/// The store unreadable just as a thread was let go: an agent back on it by then isn't left with
/// a daemon told of nothing it does.
#[test]
fn picks_a_thread_up_again_soon_when_who_is_on_it_couldnt_be_read_as_it_was_let_go() {
    let f = releasing();
    let renamed = |from: &'static str, to: &'static str| {
        f.shared.store.run(move |store| {
            store.write(|w| {
                let sql = format!("ALTER TABLE {from} RENAME TO {to}");
                w.connection().execute_batch(&sql)?;
                Ok::<_, AppendError>(())
            })
        })
    };
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        let off = told(&mut server).await;
        set_now(&f, "state = 'starting'").await;
        renamed("agent_sessions", "away").await.unwrap().unwrap();
        unsubscribed(&mut server, &off).await;
        let waited = quiet(&mut server).await;
        renamed("away", "agent_sessions").await.unwrap().unwrap();
        (waited, asked_of(&asked_next(&mut server).await))
    });
    let back = (json!("thread/resume"), json!(STUB_SESSION));
    assert_eq!(asked, (true, back));
}

#[test]
fn picks_a_thread_up_again_when_its_agent_starts_again_as_it_is_let_go() {
    let f = releasing();
    let resumed = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        exits(&f, &f.agent).await;
        let asked = told(&mut server).await;
        set_now(&f, "state = 'starting'").await;
        unsubscribed(&mut server, &asked).await;
        asked_of(&asked_next(&mut server).await)
    });
    assert_eq!(resumed, (json!("thread/resume"), json!(STUB_SESSION)));
}

#[test]
fn lets_go_of_the_thread_an_agent_moved_off_and_of_no_other() {
    let f = releasing();
    let asked = runtime().block_on(async {
        let (mut server, terminal, generation) = up_on_thread(&f).await;
        titled(&f, &terminal, generation, OTHER);
        listed(&mut server, &[OTHER]).await;
        resumed_as(&mut server, OTHER, "idle").await;
        instructed(&mut server).await;
        let asked = told(&mut server).await;
        unsubscribed(&mut server, &asked).await;
        (asked_of(&asked), quiet(&mut server).await)
    });
    assert_eq!(asked, (let_go_of(THREAD), true));
}

#[test]
fn lets_go_of_the_thread_started_for_a_launch_its_runtime_refused() {
    let f = releasing();
    f.fake
        .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
    let asked = runtime().block_on(async {
        let mut server = releasing_up(&f).await;
        let launched = f.launching("k-2");
        started_thread(&mut server, "t-new").await;
        let failed = within(LIMIT, launched).await.unwrap().is_err();
        (failed, asked_of(&told(&mut server).await))
    });
    assert_eq!(asked, (true, let_go_of("t-new")));
}
