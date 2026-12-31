//! The daemon with two agents launched on the fake runtime, the stub serving their harness,
//! running: what a test of the mail, or of what waits for the human, drives.

use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse as _, Response};
use bazhen_access::identity::{Caller, caller_of};
use bazhen_answers::PathId;
use bazhen_folders::Folders;
use bazhen_harness::{
    ActivitySource, BoxFuture, Capabilities, ChannelPort, Delivery, Output, PushPort, ReadySource,
    RunError, RunPort,
};
use bazhen_protocol::agents::{CloseAgentRequest, HarnessDefaults, HarnessId, LaunchAgentRequest};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::SendMessageRequest;
use bazhen_protocol::names::{Effort, ModelName};
use bazhen_protocol::worktrees::BranchPattern;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_util::task::TaskTracker;

use super::stub_harness::StubHarness;
use super::{Failed, Store, TempDir, try_paused};
use crate::agents::{Agents, AgentsDeps, prompts};
use crate::agents_shared::AgentsShared;
use crate::budget::{Budget, Machine, roomy};
use crate::in_force::{InForce, Live};
use crate::mail::{PushTo, Queued, Sending, refusal, send_here};
use crate::promised::{AlsoTold, OnCloses, OnItems, Places, Told, WordMail};
use crate::terminals::fake::Fake;
use crate::tokens::AgentTokens;
use crate::writer::{Thread, Writer};
use bazhen_config::keep::{Rule, Skips, When};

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
    pub shared: AgentsShared,
    tracker: TaskTracker,
    pub stub: StubHarness,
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
    shared: AgentsShared,
    agents: Arc<Agents>,
    tracker: TaskTracker,
    fake: Fake,
    handed: UnboundedReceiver<Queued>,
    thread: Thread,
}

/// What the layers over the agents promise them, each made as the store and the settings are.
pub struct Promised {
    pub told: Told,
    pub also_told: AlsoTold,
    pub folders: Folders,
    pub places: Places,
    pub on_close: OnCloses,
    pub on_items: OnItems,
    pub mail: WordMail,
}

impl std::fmt::Debug for Promised {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Promised").finish_non_exhaustive()
    }
}

/// Makes what the layers promise the agents of a daemon in the folder given.
type Promising<'a> = &'a dyn Fn(&Writer, &Path, &Live) -> Result<Promised, Failed>;

impl Promised {
    /// What agents are promised where no layer is over them, worded as the work layer words it.
    pub fn of_none(dir: &Path, live: &Live) -> Self {
        let folders = Folders::new(None, &dir.join("notebook"), Skips::default());
        Self {
            told: super::told(),
            also_told: AlsoTold::default(),
            folders: folders.kept_by(Arc::new(live.clone().keeping())),
            places: Places::default(),
            on_close: OnCloses::default(),
            on_items: OnItems::default(),
            mail: super::mail(),
        }
    }
}

/// `POST /v1/agents/:id/messages` as far as this computer goes: what the daemon's route does with a
/// message that names no other computer.
pub(crate) async fn send(
    State(shared): State<AgentsShared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let sent = async {
        let req =
            edge::<SendMessageRequest>(&body).map_err(|refused| Sending::Invalid(refused.0))?;
        send_here(&shared, caller_of(caller), reference, req).await
    };
    match sent.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// The harness the stub is served as. Any: the stub serves it as it would any, and the daemon asks
/// the stub.
fn served() -> HarnessId {
    let [harness, ..] = HarnessId::ALL;
    harness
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
    /// The daemon, with room for `terminals` open at once, its store opened with `segments`, and no
    /// layer over its agents.
    ///
    /// # Errors
    ///
    /// Making its directory, opening the store, or launching either agent.
    pub fn try_with(
        stub: StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
    ) -> Result<Self, Failed> {
        let dir = TempDir::try_new("mail")?;
        Self::try_on(dir, stub, terminals, segments, &|_, dir, live| {
            Ok(Promised::of_none(dir, live))
        })
    }

    /// The daemon over the store in `dir`, which it makes where there is none, launching no agent.
    fn over(
        dir: &TempDir,
        stub: &StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
        promising: Promising<'_>,
    ) -> Result<Running, Failed> {
        let path = dir.path().join("bazhen.db");
        let opened = bazhen_store::Store::open_layered(&path, segments)?;
        let (store, thread) = crate::writer::start(opened, &path)?;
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
        let Promised {
            told,
            also_told,
            folders,
            places,
            on_close,
            on_items,
            mail,
        } = promising(&store, dir.path(), &live)?;
        let agents = Arc::new(Agents::new(AgentsDeps {
            store: store.clone(),
            terminals: Arc::new(fake.clone()),
            budget: Arc::new(budget),
            home: home.to_string_lossy().into_owned(),
            socket: "/run/b.sock".to_owned(),
            tracker: tracker.clone(),
            told,
            also_told,
            skills: crate::skills::GivenSkills::default(),
            folders,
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
        let mut shared = super::serving(store, Arc::clone(&agents));
        shared.live = live;
        shared.on_items = on_items;
        shared.mail = mail;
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
        } = Self::over(&self.dir, &self.stub, 100, &[], &|_, dir, live| {
            Ok(Promised::of_none(dir, live))
        })?;
        self.shared = shared;
        self.tracker = tracker;
        self.fake = fake;
        self.handed = Mutex::new(handed);
        self.thread = Some(thread);
        Ok(())
    }

    /// The daemon in `dir`, its store opened with `segments`, its agents promised what `promising`
    /// makes.
    ///
    /// # Errors
    ///
    /// As [`Daemon::try_with`], or a promise that can't be made.
    pub fn try_on(
        dir: TempDir,
        stub: StubHarness,
        terminals: u64,
        segments: &[bazhen_store::Segment],
        promising: Promising<'_>,
    ) -> Result<Self, Failed> {
        let Running {
            shared,
            agents,
            tracker,
            fake,
            handed,
            thread,
        } = Self::over(&dir, &stub, terminals, segments, promising)?;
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

    /// Has the settings in force name the branches of new worktrees by `pattern`, as a
    /// `worktrees.branch` of the user's that was applied.
    ///
    /// # Errors
    ///
    /// Why it can't be one.
    pub fn try_name_branches(&self, pattern: &str) -> Result<(), Failed> {
        self.shared.live.replace(InForce {
            worktree_branch: BranchPattern::parse(pattern)?,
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

    /// The daemon's config folder, which a layer's routes read their configuration from: empty
    /// until a test writes to it.
    #[must_use]
    pub fn config(&self) -> std::path::PathBuf {
        self.dir.path().join("config")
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
        let caller = axum::Extension(super::caller(caller.cloned()));
        let response = self.runtime.block_on(send(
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

    pub fn deliver_handed(&self) -> Vec<Queued> {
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
