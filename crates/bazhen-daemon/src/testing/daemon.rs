//! The daemon with two agents launched on the fake runtime, the stub serving their harness,
//! running: what a test of the mail, or of a layer's routes that reach agents, drives.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_harness::{
    ActivitySource, BoxFuture, Capabilities, ChannelPort, Delivery, Output, PushPort, ReadySource,
    RunError, RunPort,
};
use bazhen_protocol::agents::{CloseAgentRequest, HarnessDefaults, HarnessId, LaunchAgentRequest};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{Effort, ModelName};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_util::task::TaskTracker;

use super::stub_harness::StubHarness;
use super::{Failed, Store, TempDir, try_paused};
use crate::agents::{Agents, AgentsDeps, prompts};
use crate::budget::{Budget, Machine, roomy};
use crate::in_force::{InForce, Live};
use crate::keep::{Rule, When};
use crate::layer::{ActingCore, Folders, Launcher, RouteCore, WorkCore};
use crate::mail::{PushTo, Queued};
use crate::routes::PathId;
use crate::routes::{Shared, Stop};
use crate::terminals::fake::Fake;
use crate::tokens::AgentTokens;
use crate::writer::Thread;

/// A port nothing runs through: the stub's pushes never use it.
struct Port;

impl RunPort for Port {
    fn run<'a>(
        &'a self,
        _argv: &'a [String],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(std::future::ready(Err(RunError {
            message: "the stub runs nothing".to_owned(),
        })))
    }
}

impl PushPort for Port {
    fn channel(&self) -> Option<&dyn ChannelPort> {
        None
    }
}

/// What a harness that takes its mail by `delivery` can do: everything else as hooks report it.
pub fn taking(delivery: Delivery) -> Capabilities {
    Capabilities {
        delivery,
        folds: delivery == Delivery::Pull,
        wakes_after: Duration::ZERO,
        approvals: true,
        activity: ActivitySource::Hooks,
        ready: ReadySource::Hooks,
    }
}

/// A stub whose agents take their mail by pulling it.
pub fn pull() -> StubHarness {
    StubHarness::new(taking(Delivery::Pull))
}

/// The daemon, two agents launched on the fake runtime and running: `to`, and `peer`.
pub struct Daemon {
    pub(crate) shared: Shared,
    tracker: TaskTracker,
    pub(crate) stub: StubHarness,
    /// The runtime the agents run on.
    pub(crate) fake: Fake,
    /// The agent a test's mail goes to.
    pub to: AgentId,
    /// The other agent, which sends it some.
    pub peer: AgentId,
    /// The runtime the daemon runs on, its clock paused.
    pub runtime: super::Runtime,
    /// What the agents' writes handed over, which `hand_over_all` delivers.
    handed: Mutex<UnboundedReceiver<Queued>>,
    dir: TempDir,
    thread: Option<Thread>,
}

/// A daemon's parts once it runs.
struct Running {
    shared: Shared,
    agents: Arc<Agents>,
    tracker: TaskTracker,
    fake: Fake,
    handed: UnboundedReceiver<Queued>,
    thread: Thread,
}

/// The harness the stub is served as. Any: the stub serves it as it would any, and the daemon asks
/// the stub.
fn served() -> HarnessId {
    let [harness, ..] = HarnessId::ALL;
    harness
}

/// The folders `layers` give agents in the notebook of a daemon in `dir`, its rules `live`'s.
fn folders(layers: &[crate::layer::Layer], dir: &TempDir, live: &Live) -> Result<Folders, Failed> {
    let [notebook, config] = ["notebook", "config"].map(|name| dir.path().join(name));
    let folders = crate::layer::folders(layers, &notebook, &config, true).map_err(Failed::from)?;
    Ok(folders.kept_by(Arc::new(live.clone().keeping())))
}

impl std::fmt::Debug for Daemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Daemon")
            .field("to", &self.to)
            .field("peer", &self.peer)
            .finish_non_exhaustive()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

impl Daemon {
    /// The daemon, with room for `terminals` open at once, its store opened with `layers`.
    ///
    /// # Errors
    ///
    /// Making its directory, opening the store, or launching either agent.
    pub fn try_with(
        stub: StubHarness,
        terminals: u64,
        layers: &[bazhen_store::Segment],
    ) -> Result<Self, Failed> {
        Self::try_on(TempDir::try_new("mail")?, stub, terminals, layers, &[])
    }

    /// The daemon, its store in memory where the system has a folder there.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`].
    pub fn try_in_memory(stub: StubHarness) -> Result<Self, Failed> {
        Self::try_on(TempDir::try_in_memory("mail")?, stub, 100, &[], &[])
    }

    /// The daemon, as [`Daemon::try_with`], its store opened with `layers`, whose hooks on an
    /// agent's end run as the daemon's do.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`], or a layer the store didn't open with.
    pub fn try_layered(
        stub: StubHarness,
        terminals: u64,
        layers: &[crate::layer::Layer],
    ) -> Result<Self, Failed> {
        let segments: Vec<_> = layers.iter().map(crate::layer::Layer::segment).collect();
        Self::try_on(
            TempDir::try_new("mail")?,
            stub,
            terminals,
            &segments,
            layers,
        )
    }

    /// The daemon over the store in `dir`, which it makes where there is none, launching no agent.
    fn over(
        dir: &TempDir,
        stub: &StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
        layers: &[crate::layer::Layer],
    ) -> Result<Running, Failed> {
        let path = dir.path().join("bazhen.db");
        let opened = bazhen_store::Store::open_layered(&path, segments)?;
        let (store, thread) = crate::writer::start(opened, &path)?;
        let on_close = crate::layer::OnCloses::of(&store, layers).map_err(Failed::from)?;
        let places = crate::layer::Places::of(&store, layers).map_err(Failed::from)?;
        let also_told = crate::layer::AlsoTold::of(&store, layers).map_err(Failed::from)?;
        let on_items = crate::layer::OnItems::of(&store, layers).map_err(Failed::from)?;
        let waits = crate::layer::wait_kinds(&store, layers).map_err(Failed::from)?;
        let told = crate::layer::told(layers, &dir.path().join("config"))
            .map_err(Failed::from)?
            .unwrap_or_else(super::told);
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("repo"))?;
        let run = dir.path().join("run");
        let uid = rustix::process::getuid().as_raw();
        let budget = Budget::new(
            terminals,
            Arc::new(Machine(Mutex::new(roomy()))),
            Box::new(|_| {}),
        );
        let harness = served();
        let tracker = TaskTracker::new();
        let (handing, handed) = tokio::sync::mpsc::unbounded_channel();
        let fake = Fake::default();
        let live = Live::default();
        let agents = Arc::new(Agents::new(AgentsDeps {
            store: store.clone(),
            terminals: Arc::new(fake.clone()),
            budget: Arc::new(budget),
            home: home.to_string_lossy().into_owned(),
            socket: "/run/b.sock".to_owned(),
            tracker: tracker.clone(),
            told: told.clone(),
            also_told,
            folders: folders(layers, dir, &live)?,
            places,
            harnesses: Arc::new(stub.served_as(harness)),
            run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
            worktrees: crate::worktrees::Worktrees::for_test(&home.to_string_lossy()),
            live: live.clone(),
            no_hook: None,
            turns: Arc::default(),
            tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
            prompts: prompts::daemon_prompts(&run, uid),
            login_shell: None,
            hooks: Arc::default(),
            handing,
            on_close,
        }));
        let mut shared = Shared::new(&"f".repeat(64), Stop::default(), store)
            .with_live(live)
            .with_hooks(Arc::clone(agents.hooks()))
            .with_agents(Arc::clone(&agents))
            .with_on_items(on_items)
            .with_layer_waits(waits);
        shared.told = told;
        shared.mail = super::shipped::mail();
        shared.push = Some(PushTo(Arc::new(Port)));
        Ok(Running {
            shared,
            agents,
            tracker,
            fake,
            handed,
            thread,
        })
    }

    /// Ends the daemon and starts it again over the same store, with the same agents, as a restart
    /// does: what it held in memory is gone. For one whose store has no layers.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`].
    pub fn try_restart(&mut self) -> Result<(), Failed> {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
        let Running {
            shared,
            tracker,
            fake,
            handed,
            thread,
            ..
        } = Self::over(&self.dir, &self.stub, 100, &[], &[])?;
        self.shared = shared;
        self.tracker = tracker;
        self.fake = fake;
        self.handed = Mutex::new(handed);
        self.thread = Some(thread);
        Ok(())
    }

    fn try_on(
        dir: TempDir,
        stub: StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
        layers: &[crate::layer::Layer],
    ) -> Result<Self, Failed> {
        let Running {
            shared,
            agents,
            tracker,
            fake,
            handed,
            thread,
        } = Self::over(&dir, &stub, terminals, segments, layers)?;
        let harness = served();
        let runtime = try_paused()?;
        let launch = |key: &str| -> Result<AgentId, Failed> {
            let request = LaunchAgentRequest {
                idempotency_key: key.to_owned(),
                harness,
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
            };
            let launched = runtime
                .block_on(agents.launch(&request))
                .map_err(|e| Failed::from(format!("launching an agent: {e}")))?;
            Ok(launched.agent_id)
        };
        let (to, peer) = (launch("launch-1")?, launch("launch-2")?);
        let daemon = Self {
            shared,
            tracker,
            stub,
            fake,
            to,
            peer,
            runtime,
            handed: Mutex::new(handed),
            dir,
            thread: Some(thread),
        };
        daemon.try_set_state(&daemon.to.clone(), "running")?;
        daemon.try_set_state(&daemon.peer.clone(), "running")?;
        Ok(daemon)
    }

    /// The stub serving the agents' harness, with what each call it has had was given.
    pub fn stub(&self) -> &StubHarness {
        &self.stub
    }

    /// Has the settings in force be the one rule that keeps the old versions of `files` at `to`, as
    /// a `[[keep]]` of the user's that was applied.
    ///
    /// # Errors
    ///
    /// Which of the two can't be used, and why.
    pub fn try_keep(&self, files: &str, to: &str) -> Result<(), Failed> {
        let rule = Rule::new(files, to, When::Changed)
            .map_err(|(key, why)| Failed::from(format!("{key} {why}")))?;
        self.shared.live.replace(InForce {
            keep: Arc::new([rule]),
            ..InForce::default()
        });
        Ok(())
    }

    /// Has the settings in force name `model` and `effort` for new sessions of the agents' harness,
    /// as a table of the user's `[harnesses]` that was applied.
    pub fn name_defaults(&self, model: &str, effort: &str) {
        self.shared.live.replace(InForce {
            harnesses: vec![HarnessDefaults {
                harness: served(),
                model: ModelName::parse(model),
                effort: Effort::parse(effort),
                models: Vec::new(),
            }],
            ..InForce::default()
        });
    }

    /// The daemon's store.
    pub fn store(&self) -> Store {
        Store::of(self.shared.store.clone())
    }

    /// The handle the routes of the layer named `layer` act through for `caller`, the human as
    /// `None`, launching on the daemon's agents: what a layer's test writes and reads with.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_acting(
        &self,
        layer: &'static str,
        caller: Option<AgentId>,
    ) -> Result<ActingCore, Failed> {
        Ok(self
            .route_core(layer)?
            .acting_for(&crate::testing::caller(caller)))
    }

    /// Runs the hooks of `layers` at start, as the daemon does before it takes any command, their
    /// mail handed to the daemon's agents: a hook that fails is logged, and keeps nothing it
    /// wrote.
    ///
    /// # Errors
    ///
    /// A layer the store wasn't opened with.
    pub fn try_start_hooks(&self, layers: &[crate::layer::Layer]) -> Result<(), Failed> {
        self.runtime
            .block_on(crate::layer::at_start(
                &self.shared.store,
                layers,
                self.shared.agents.as_ref(),
            ))
            .map_err(Failed::from)
    }

    /// The handle the layer named `layer` writes through as the system, as its hooks do.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_system(&self, layer: &'static str) -> Result<WorkCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(WorkCore::new(
            self.shared.store.clone(),
            owner,
            layer,
            self.launcher(),
        ))
    }

    /// The handle the routes of the layer named `layer` are given, which reads the daemon's
    /// config folder: what a layer's test calls its routes with.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        self.route_core(layer)
    }

    /// The handle the routes of the layer named `layer` are given on a daemon over the same
    /// store that runs no agents, as one with no terminals does.
    ///
    /// # Errors
    ///
    /// The store wasn't opened with a layer of that name.
    pub fn try_unserved_route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(RouteCore::new(
            self.shared.store.clone(),
            owner,
            layer,
            crate::layer::Launcher::default(),
            std::sync::Arc::from(self.config().as_path()),
        ))
    }

    fn route_core(&self, layer: &'static str) -> Result<RouteCore, Failed> {
        let owner = self.owner(layer)?;
        Ok(RouteCore::new(
            self.shared.store.clone(),
            owner,
            layer,
            self.launcher(),
            std::sync::Arc::from(self.config().as_path()),
        ))
    }

    /// The daemon's config folder, which a layer's routes read their configuration from: empty
    /// until a test writes to it.
    #[must_use]
    pub fn config(&self) -> std::path::PathBuf {
        self.dir.path().join("config")
    }

    fn owner(&self, layer: &str) -> Result<bazhen_store::Owner, Failed> {
        self.shared
            .store
            .owner(layer)
            .ok_or_else(|| Failed::from(format!("the store has no layer {layer}")))
    }

    fn launcher(&self) -> Launcher {
        let launcher = Launcher::default();
        if let Some(agents) = &self.shared.agents {
            launcher.get_or_init(|| Arc::clone(agents));
        }
        launcher
    }

    /// Sends `body` to `to` under `key`, as `caller`, and waits for any push it starts; answers
    /// the status and the JSON answered, or null where it wasn't JSON.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_send(
        &self,
        caller: Option<&AgentId>,
        to: &AgentId,
        key: &str,
        body: &str,
    ) -> Result<(u16, Value), Failed> {
        let sent = self.try_send_to(caller, to.as_str(), key, body)?;
        self.settle();
        Ok(sent)
    }

    /// Sends `body` to the agent the path `to` names, under `key`, as `caller`, and hands it
    /// over, leaving any push it starts under way; answers as `try_send` does.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_send_to(
        &self,
        caller: Option<&AgentId>,
        to: &str,
        key: &str,
        body: &str,
    ) -> Result<(u16, Value), Failed> {
        let request = json!({ "idempotencyKey": key, "body": body }).to_string();
        let caller = axum::Extension(crate::testing::caller(caller.cloned()));
        let response = self.runtime.block_on(crate::mail::send(
            State(self.shared.clone()),
            PathId(to.to_owned()),
            caller,
            Bytes::from(request),
        ));
        self.deliver_handed();
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// The socket's router, the routes of `layers` mounted beside the core's and opened to agents
    /// as the daemon opens them. Served, their handles launch and mail through the daemon's
    /// agents; unserved, through none, as on a daemon that runs no terminals.
    ///
    /// # Errors
    ///
    /// The layers' routes unbuilt.
    pub fn try_socket_router(
        &self,
        layers: &[crate::layer::Layer],
        served: bool,
    ) -> Result<axum::Router, Failed> {
        let launcher = if served {
            self.launcher()
        } else {
            Launcher::default()
        };
        let config = self.config();
        let (layered_routes, open) =
            crate::layer::routes(&self.shared.store, layers, &launcher, &config)?;
        let views = crate::views::Views::of(&self.shared.store, layers)?;
        Ok(crate::routes::socket_router_with(
            self.shared.clone().with_agent_open(open).with_views(views),
            layered_routes,
        ))
    }

    /// Where the routes of `layers` judge the edge's corpus otherwise than the edge: each case
    /// `cargo xtask schema` wrote of a message in `routes`, each a message and the path it is
    /// posted to, that `judged` keeps, sent to its route over the socket as the human, that the
    /// route refuses as invalid where the edge takes it, or takes where the edge refuses it; and
    /// each message of which the corpus holds no case the edge takes, or none it refuses. None,
    /// when they agree.
    ///
    /// # Errors
    ///
    /// The corpus unread, which the schema's xtask writes, or the layers' routes unbuilt.
    pub fn try_edge_disagreements(
        &self,
        layers: &[crate::layer::Layer],
        routes: &[(&str, &str)],
        judged: impl Fn(&Value) -> bool,
    ) -> Result<Vec<String>, Failed> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let corpus = root.join("target/protocol-shadow/corpus.json");
        let text = std::fs::read_to_string(&corpus).map_err(|err| {
            format!(
                "{}: {err}; `scripts/xtask.sh xtask schema` writes it",
                corpus.display()
            )
        })?;
        let cases: Vec<Value> = serde_json::from_str(&text)?;
        let service = self.try_socket_router(layers, true)?;
        let mut found = Vec::new();
        let mut counts: std::collections::BTreeMap<&str, (usize, usize)> = routes
            .iter()
            .map(|(message, _)| (*message, (0, 0)))
            .collect();
        for case in &cases {
            let message = case["schema"].as_str().unwrap_or_default();
            let Some((_, path)) = routes.iter().find(|(m, _)| *m == message) else {
                continue;
            };
            if !judged(case) {
                continue;
            }
            let edge = |side: &str| {
                case.get("edge")
                    .and_then(|edge| edge.get(side))
                    .is_some_and(|value| !value.is_null())
            };
            let edge_refuses = match (edge("taken"), edge("refused")) {
                (false, false) => continue,
                (_, refused) => refused,
            };
            if let Some(count) = counts.get_mut(message) {
                if edge_refuses {
                    count.1 += 1;
                } else {
                    count.0 += 1;
                }
            }
            let body = case["body"].as_str().unwrap_or_default();
            let request = axum::http::Request::builder()
                .method(axum::http::Method::POST)
                .uri(*path)
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_owned()))?;
            let response = self
                .runtime
                .block_on(tower::ServiceExt::oneshot(service.clone(), request))?;
            let status = response.status().as_u16();
            let bytes = self
                .runtime
                .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
            let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let route_refuses = matches!(status, 400 | 413)
                && answer.get("error").and_then(Value::as_str) == Some("invalid_request");
            if route_refuses != edge_refuses {
                let edge = if edge_refuses { "refuses" } else { "takes" };
                found.push(format!(
                    "{message}{} ({}): the edge {edge} {body}, and {path} answers {status} {answer}",
                    case["path"].as_str().unwrap_or_default(),
                    case["kind"].as_str().unwrap_or_default(),
                ));
            }
        }
        for (message, (taken, refused)) in counts {
            if taken == 0 || refused == 0 {
                found.push(format!(
                    "the corpus holds {taken} cases of {message} the edge takes and {refused} it \
                     refuses; each route needs both"
                ));
            }
        }
        Ok(found)
    }

    /// Answers `request`, as `POST /v1/waits` does over the socket, for `caller`, the human's as
    /// `None`: its status and body.
    ///
    /// # Errors
    ///
    /// Reading the answer's body.
    pub fn try_wait(
        &self,
        caller: Option<&AgentId>,
        request: &Value,
    ) -> Result<(u16, Value), Failed> {
        let request = request.to_string();
        let response = self.runtime.block_on(crate::waits::condition::wait(
            State(self.shared.clone()),
            axum::Extension(crate::waits::On::Socket),
            axum::Extension(crate::testing::caller(caller.cloned())),
            None,
            None,
            Bytes::from(request),
        ));
        let status = response.status().as_u16();
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// Delivers what the agents' writes have handed over so far, and waits for the pushes that
    /// starts; answers how many it delivered.
    pub fn hand_over_all(&self) -> usize {
        let handed = self.deliver_handed().len();
        self.settle();
        handed
    }

    /// Delivers what the agents' writes have handed over so far, as `hand_over_all` does;
    /// answers the agent each was for, in the order handed over.
    pub fn handed_to(&self) -> Vec<AgentId> {
        let handed = self.deliver_handed();
        self.settle();
        handed.into_iter().map(|queued| queued.agent).collect()
    }

    pub(crate) fn deliver_handed(&self) -> Vec<Queued> {
        let mut handed = Vec::new();
        while let Ok(queued) = self
            .handed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
        {
            handed.push(queued);
        }
        self.runtime.block_on(async {
            for queued in handed.clone() {
                crate::mail::deliver(&self.shared, queued).await;
            }
        });
        handed
    }

    /// Holds each terminal the runtime is asked to create from now on, until the test lets it
    /// through: what a test of a launch still on its way runs alongside.
    pub fn hold_creates(&self) -> HeldCreates {
        let held = crate::terminals::fake::Held::shut();
        let holding = held.clone();
        self.fake.set(|state| state.hold_creates = Some(holding));
        HeldCreates(held)
    }

    /// How many terminals the runtime has been asked to create, those of `to` and `peer` too.
    #[must_use]
    pub fn creates_asked(&self) -> usize {
        let mut asked = 0;
        self.fake.set(|state| asked = state.creates_asked);
        asked
    }

    /// Refuses each terminal the runtime is asked to create from now on.
    pub fn refuse_creates(&self) {
        self.fake
            .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
    }

    /// Answers each create from now on as of unknown outcome, having done what it was asked, as a
    /// runtime whose answer was lost.
    pub fn answer_creates_unknown(&self) {
        self.fake.set(|state| state.answers_unknown = true);
    }

    /// The columns and rows terminal `terminal` was created with, each none where none was given,
    /// or none if the runtime was asked for no such terminal.
    #[must_use]
    pub fn created_at(&self, terminal: &str) -> Option<(Option<u16>, Option<u16>)> {
        self.fake.created_at(terminal)
    }

    /// Whether a command waits for agent `agent`'s turn behind the one holding it.
    #[must_use]
    pub fn waits_on(&self, agent: &AgentId) -> bool {
        self.shared
            .agents
            .as_ref()
            .is_some_and(|agents| agents.waits_on(agent.as_str()))
    }

    /// Waits for every push under way.
    pub fn settle(&self) {
        self.runtime.block_on(async {
            self.tracker.close();
            self.tracker.wait().await;
            self.tracker.reopen();
        });
    }

    /// Sets an agent's state as its row records it.
    ///
    /// # Errors
    ///
    /// The store's write.
    pub fn try_set_state(&self, agent: &AgentId, state: &'static str) -> Result<(), Failed> {
        let agent = agent.clone();
        self.runtime.block_on(self.store().run(move |store| {
            store.write(|w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET state = ? WHERE id = ?",
                    (state, agent.as_str()),
                )?;
                Ok::<_, bazhen_store::AppendError>(())
            })
        }))??;
        Ok(())
    }

    /// Closes `agent` as the close route does, its terminal on the fake runtime ended and each
    /// layer's hook on a close run in the close's write; answers the events the close recorded.
    ///
    /// # Errors
    ///
    /// The daemon's agents unbuilt, or the close refused.
    pub fn try_close(&self, agent: &AgentId) -> Result<Vec<u64>, Failed> {
        self.runtime.block_on(self.closing(agent))
    }

    /// The same as a future, which a test runs beside another command on the agent.
    ///
    /// # Errors
    ///
    /// As [`Self::try_close`]'s.
    pub fn closing(
        &self,
        agent: &AgentId,
    ) -> impl Future<Output = Result<Vec<u64>, Failed>> + Send + 'static {
        let agents = self.shared.agents.clone();
        let agent = agent.clone();
        async move {
            let agents =
                agents.ok_or_else(|| Failed::from("the daemon has no agents".to_owned()))?;
            let request = CloseAgentRequest {
                idempotency_key: format!("close-{}", agent.as_str()),
                generation: 0,
                force: None,
                keep_shells: None,
                confirm_busy: None,
                confirmed_busy: None,
            };
            let closed = agents
                .close(agent.as_str(), &request, None)
                .await
                .map_err(|e| Failed::from(format!("closing {}: {e}", agent.as_str())))?;
            Ok(closed.event_ids)
        }
    }

    /// Each mail event's type and payload, in order.
    ///
    /// # Errors
    ///
    /// Reading the store, or an event's payload that isn't JSON.
    pub fn try_mail(&self) -> Result<Vec<(String, Value)>, Failed> {
        let reader = self.shared.store.reader()?;
        reader
            .reads()
            .events(0, 1000)?
            .into_iter()
            .filter(|e| e.kind.starts_with("mailbox."))
            .map(|e| Ok((e.kind, serde_json::from_str(&e.payload)?)))
            .collect()
    }

    /// Fails each write at its last step, the key it keeps the answer under, after it queued
    /// its mail. Once per daemon: the trigger it makes has a fixed name, so a second call fails
    /// to make it again.
    ///
    /// # Errors
    ///
    /// The store's write.
    pub fn try_fail_the_last_step(&self) -> Result<(), Failed> {
        self.runtime.block_on(self.store().run(|store| {
            store.write(|w| {
                w.connection().execute_batch(
                    "CREATE TEMP TRIGGER later AFTER INSERT ON main.idempotency_keys \
                     BEGIN SELECT RAISE(ABORT, 'a later step fails'); END",
                )?;
                Ok::<_, bazhen_store::AppendError>(())
            })
        }))??;
        Ok(())
    }

    /// The status `route` answers, the writes it hands over left undelivered.
    pub fn status(&self, route: impl Future<Output = Response>) -> u16 {
        self.runtime.block_on(route).status().as_u16()
    }

    /// Polls `route` until it answers or queues its write behind a job that holds the writer, as
    /// a route that first takes what it needs off its thread does on a later poll, then drops
    /// it, as a client that hangs up does, and lets the writer go on: whether the route had
    /// answered.
    ///
    /// # Errors
    ///
    /// The writer thread has finished, or the route neither answered nor queued its write.
    pub fn try_left_before_it_committed(
        &self,
        route: impl Future<Output = Response>,
    ) -> Result<bool, Failed> {
        self.runtime.block_on(async {
            let (go, waits) = std::sync::mpsc::channel::<()>();
            self.shared
                .store
                .queue(move |_| {
                    let _ = waits.recv();
                })
                .map_err(|_| Failed::from("the store's writer thread has finished"))?;
            let held = self.shared.store.jobs_sent();
            let mut route = Box::pin(route);
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            let mut polls = 0;
            let answered = loop {
                if route.as_mut().poll(&mut cx).is_ready() {
                    break true;
                }
                if self.shared.store.jobs_sent() > held {
                    break false;
                }
                polls += 1;
                if polls >= 10_000 {
                    return Err(Failed::from(
                        "the route neither answered nor queued its write",
                    ));
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            drop(route);
            drop(go);
            self.store().run(|_| ()).await?;
            Ok(answered)
        })
    }
}

/// The creates a test holds at the runtime, each until it lets one through.
#[derive(Debug, Clone)]
pub struct HeldCreates(crate::terminals::fake::Held);

impl HeldCreates {
    /// Waits for the next create to reach the runtime.
    pub async fn reached(&self) {
        self.0.reached().await;
    }

    /// Lets `creates` more through.
    pub fn release(&self, creates: usize) {
        self.0.go.add_permits(creates);
    }
}
