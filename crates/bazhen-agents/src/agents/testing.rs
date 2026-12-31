//! What the tests of the agents, and of what serves them, launch agents with: agents on the fake
//! runtime over a store of their own, set up as the test says. Each part fails as an error, which a
//! test unwraps.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_harness::Harnesses;
use bazhen_protocol::agent_events::AgentExited;
use bazhen_protocol::agents::{
    ExitStatus, HarnessDefaults, HarnessId, LaunchAgentRequest, LaunchAgentResponse,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{AgentName, Effort, ModelName};
use bazhen_protocol::shells::TuiTheme;
use bazhen_store::{AgentChange, AppendError, NewEvent};
use tokio_util::task::TaskTracker;

use super::{AgentError, Agents, AgentsDeps, Given, Refusal, prompts};
use crate::budget::{Budget, Machine, roomy};
use crate::in_force::{InForce, Live};
use crate::launchers::Launchers;
use crate::no_hook::NoHook;
use crate::promised::{AlsoTold, Naming, OnCloses, Places, Worktree};
use crate::terminals::fake::Fake;
use crate::testing::stub_harness::pull;
use crate::testing::{Failed, StubHarness, TempDir, try_runtime};
use crate::tokens::AgentTokens;
use crate::worktrees::Worktrees;
use crate::writer::Writer;

/// Agents on a fake runtime, over a store of their own, whose user's home holds `repo`.
pub struct Fixture {
    pub agents: Arc<Agents>,
    pub(super) fake: Fake,
    pub store: Writer,
    pub home: String,
    pub(super) run: PathBuf,
    /// What the agents hand over for delivery.
    handed: Mutex<tokio::sync::mpsc::UnboundedReceiver<crate::mail::Queued>>,
    _dir: TempDir,
    thread: Option<crate::writer::Thread>,
}

impl std::fmt::Debug for Fixture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fixture").finish_non_exhaustive()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

pub struct Setup {
    pub harnesses: Harnesses,
    pub launchers: Launchers,
    pub no_hook: Option<NoHook>,
    pub max: u64,
    pub login_shell: Option<String>,
    pub shorten_at: Option<u32>,
    /// The layers its store opens with.
    pub layers: &'static [bazhen_store::Segment],
    /// What runs as an agent closes, by the layers its store opens with.
    pub on_close: fn(&Writer) -> OnCloses,
    /// What an agent launched with no prompt of its own is told.
    pub told: crate::promised::Told,
    /// The folder each agent may use beyond its own.
    pub folders: bazhen_folders::Folders,
    /// What says which project each agent starts in.
    pub places: fn(&Writer) -> Places,
    /// What says what an agent started again is told besides.
    pub also_told: fn(&Writer) -> AlsoTold,
    pub skills: crate::skills::GivenSkills,
    /// What makes its agents' worktrees, in place of the git of its home.
    pub worktrees: Option<Worktrees>,
    /// Leaves a database at its store's path before the store opens.
    pub stored: fn(&std::path::Path),
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup").finish_non_exhaustive()
    }
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            harnesses: StubHarness::new(pull()).served_as(HarnessId::ClaudeCode),
            launchers: Launchers::default(),
            no_hook: None,
            max: 100,
            login_shell: None,
            shorten_at: None,
            layers: &[],
            on_close: |_| OnCloses::default(),
            told: crate::testing::told(),
            folders: bazhen_folders::Folders::default(),
            places: |_| Places::default(),
            also_told: |_| AlsoTold::default(),
            skills: crate::skills::GivenSkills::default(),
            worktrees: None,
            stored: |_| {},
        }
    }
}

/// The agents `setup` describes.
///
/// # Errors
///
/// Making its folders, or opening the store.
pub fn try_setup_with(setup: Setup) -> Result<Fixture, Failed> {
    let dir = TempDir::try_new("agents")?;
    let path = dir.path().join("bazhen.db");
    (setup.stored)(&path);
    let opened = bazhen_store::Store::open_layered(&path, setup.layers)?;
    let (store, thread) = crate::writer::start(opened, &path)?;
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("repo"))?;
    let home = home.to_string_lossy().into_owned();
    let run = dir.path().join("run");
    let fake = Fake::default();
    let budget = Budget::new(
        setup.max,
        Arc::new(Machine(Mutex::new(roomy()))),
        Box::new(|_| {}),
    );
    let uid = rustix::process::getuid().as_raw();
    let hooks = Arc::new(crate::hooks::Hooks::default());
    let (handing, handed) = tokio::sync::mpsc::unbounded_channel();
    let agents = Agents::new(AgentsDeps {
        store: store.clone(),
        terminals: Arc::new(fake.clone()),
        budget: Arc::new(budget),
        home: home.clone(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        told: setup.told,
        also_told: (setup.also_told)(&store),
        skills: setup.skills,
        folders: setup.folders,
        places: (setup.places)(&store),
        harnesses: Arc::new(setup.harnesses),
        run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
        worktrees: setup
            .worktrees
            .unwrap_or_else(|| Worktrees::for_test(&home)),
        live: Live::new(InForce {
            launchers: setup.launchers,
            shorten_at: setup.shorten_at,
            ..InForce::default()
        }),
        no_hook: setup.no_hook,
        tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
        prompts: prompts::daemon_prompts(&run, uid),
        login_shell: setup.login_shell,
        turns: Arc::default(),
        hooks: Arc::clone(&hooks),
        handing,
        on_close: (setup.on_close)(&store),
    });
    Ok(Fixture {
        agents: Arc::new(agents),
        fake,
        store,
        home,
        run,
        handed: Mutex::new(handed),
        _dir: dir,
        thread: Some(thread),
    })
}

/// Agents on `stub`, with what it was asked.
///
/// # Errors
///
/// As [`try_setup_with`].
pub fn try_stubbed(stub: &StubHarness) -> Result<Fixture, Failed> {
    try_setup_with(Setup {
        harnesses: stub.served_as(HarnessId::ClaudeCode),
        ..Setup::default()
    })
}

/// The same, `gateway` in their `config.toml` starting it as `wrapper claude`.
///
/// # Errors
///
/// As [`try_setup_with`].
pub fn try_behind_gateway(stub: &StubHarness) -> Result<Fixture, Failed> {
    try_setup_with(Setup {
        harnesses: stub.served_as(HarnessId::ClaudeCode),
        launchers: gateway(&["wrapper", "claude"]),
        ..Setup::default()
    })
}

pub fn request(key: &str) -> LaunchAgentRequest {
    LaunchAgentRequest {
        idempotency_key: key.to_owned(),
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

pub fn gateway(command: &[&str]) -> Launchers {
    Launchers::one("gateway", HarnessId::ClaudeCode, command)
}

/// What a person is shown of `gateway` when it runs `command`.
///
/// # Errors
///
/// A command no launcher may have.
pub fn try_gateway_digest(command: &[&str]) -> Result<String, Failed> {
    let listed = gateway(command).listed(&BTreeMap::new());
    let gateway = listed.launchers.first();
    let digest = gateway.and_then(|gateway| gateway.digest.clone());
    Ok(digest.ok_or("the launcher has no digest")?)
}

/// Has `config.toml` name `model` and `effort` for new sessions of Claude Code from now on.
pub fn name_defaults(f: &Fixture, model: &str, effort: &str) {
    f.agents.deps.live.replace(InForce {
        launchers: gateway(&["wrapper", "claude"]),
        harnesses: vec![HarnessDefaults {
            harness: HarnessId::ClaudeCode,
            model: ModelName::parse(model),
            effort: Effort::parse(effort),
            models: Vec::new(),
        }],
        ..InForce::default()
    });
}

/// The launch `req` asks for, in a worktree of the agent's own, named LK-1.
///
/// # Errors
///
/// As [`Agents::launch`].
pub async fn launched_in_worktree(
    agents: &Arc<Agents>,
    req: &LaunchAgentRequest,
) -> Result<LaunchAgentResponse, AgentError> {
    let given = Given {
        prompt: "Keep the notes short.".into(),
        labels: BTreeMap::new(),
        by_person: true,
        worktree: Worktree::Own { from: None },
    };
    let naming = |_: &bazhen_store::Writer<'_>, _: &str| {
        Ok(Naming {
            name: AgentName::parse("LK-1").ok(),
            worktree: Some("Fix it".to_owned()),
            also: |_: &bazhen_store::Writer<'_>, _: &AgentId| Ok::<(), Infallible>(()),
        })
    };
    match agents.launch_given(req, given, None, naming).await {
        Ok(launched) => Ok(launched.answer),
        Err(Refusal::Agent(err)) => Err(err),
        Err(Refusal::Also(never)) => match never {},
    }
}

impl Fixture {
    /// # Errors
    ///
    /// As [`Agents::launch`].
    pub async fn launch(&self, req: LaunchAgentRequest) -> Result<LaunchAgentResponse, AgentError> {
        self.agents.launch(&req).await
    }

    /// An agent `by` launched, or the human for none.
    ///
    /// # Errors
    ///
    /// As [`Agents::launch`].
    pub fn try_launched_by(&self, by: Option<&AgentId>, key: &str) -> Result<AgentId, Failed> {
        let launched = try_runtime()?.block_on(self.agents.launch_as(&request(key), by))?;
        Ok(launched.agent_id)
    }

    /// The token of an agent started once.
    ///
    /// # Errors
    ///
    /// It has no token file, or that can't be read.
    pub fn try_token_of(&self, agent: &AgentId) -> Result<String, Failed> {
        let files = self.try_files_in("agents")?;
        let file = files
            .iter()
            .find(|file| file.starts_with(agent.as_str()))
            .ok_or_else(|| format!("{agent} has no token file"))?;
        Ok(std::fs::read_to_string(self.run.join("agents").join(file))?)
    }

    /// Has what starts from now on look as `look`.
    pub(crate) fn try_looks(&self, look: TuiTheme) -> Result<(), Failed> {
        let looks = self
            .store
            .run(move |store| store.write(|w| Ok::<_, AppendError>(w.use_page_look(look)?)));
        try_runtime()?.block_on(looks)??;
        Ok(())
    }

    /// The agent's current terminal.
    ///
    /// # Errors
    ///
    /// It has none, or the store's failure.
    pub fn try_terminal_of(&self, agent: &str) -> Result<String, Failed> {
        let found = self.store.reader()?.reads().agent_terminal(agent)?;
        let terminal = found
            .and_then(|found| found.terminal_id)
            .ok_or_else(|| format!("{agent} has no terminal"))?;
        Ok(terminal.as_str().to_owned())
    }

    /// Shells on the agents' own runtime, store, budget and turns, as serve.rs builds them.
    pub fn shells(&self) -> Arc<crate::shells::Shells> {
        Arc::new(crate::shells::Shells::new(crate::shells::ShellsDeps {
            reports_waiting: crate::accept::SOCKET_MAX,
            turns: Arc::clone(&self.agents.deps.turns),
            store: self.store.clone(),
            terminals: Arc::new(self.fake.clone()),
            budget: Arc::clone(&self.agents.deps.budget),
            home: self.home.clone(),
            shell: "/bin/zsh".to_owned(),
            socket: "/run/b.sock".to_owned(),
            tracker: TaskTracker::new(),
            stop: tokio_util::sync::CancellationToken::new(),
            integration: None,
        }))
    }

    /// Agents over the same store, runtime, token files and hooks, as a daemon started again
    /// builds them: no command's turn held, and nothing a start remembered.
    #[cfg(test)]
    pub(crate) fn restarted(&self) -> Arc<Agents> {
        self.agents.restarted(self.agents.deps.no_hook.is_none())
    }

    /// The fake runtime the agents run on.
    pub fn fake(&self) -> &Fake {
        &self.fake
    }

    /// The files the agents' starts left in `dir`, by name.
    ///
    /// # Errors
    ///
    /// The folder can't be read.
    pub fn try_files_in(&self, dir: &str) -> Result<Vec<String>, Failed> {
        let Ok(files) = std::fs::read_dir(self.run.join(dir)) else {
            return Ok(Vec::new());
        };
        files
            .map(|file| Ok(file?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    /// Each event recorded, as its type and payload, oldest first.
    ///
    /// # Errors
    ///
    /// The store can't be read.
    pub fn try_events(&self) -> Result<Vec<(String, serde_json::Value)>, Failed> {
        let events = self.store.reader()?.reads().events(0, 1000)?;
        events
            .into_iter()
            .map(|e| Ok((e.kind, serde_json::from_str(&e.payload)?)))
            .collect()
    }

    /// The agents the mail handed over since the last call is for, in the order handed.
    pub fn handed(&self) -> Vec<AgentId> {
        let mut handed = self.handed.lock().unwrap_or_else(PoisonError::into_inner);
        std::iter::from_fn(|| handed.try_recv().ok())
            .map(|queued| queued.agent)
            .collect()
    }
}

/// An agent launched on `stub`, the page's look known, whose process has since exited; and its
/// generation.
///
/// # Errors
///
/// As [`try_setup_with`], or the launch's own.
pub fn try_exited(stub: &StubHarness) -> Result<(Fixture, AgentId, u64), Failed> {
    try_exited_on(try_stubbed(stub)?)
}

/// An agent launched on `f` whose process has since exited, as `try_exited`; and its generation.
pub(crate) fn try_exited_on(f: Fixture) -> Result<(Fixture, AgentId, u64), Failed> {
    let (f, agent) = try_launched_on(f)?;
    let terminal = f.try_terminal_of(agent.as_str())?;
    f.fake
        .try_change(&terminal, |running| running.exited = true)?;
    let exited = AgentChange::Exited(AgentExited {
        exit: ExitStatus::Unknown,
    });
    try_ended(f, agent, exited)
}

/// The same as `try_exited`, but its terminal has since been lost.
///
/// # Errors
///
/// As [`try_exited`].
pub fn try_lost(stub: &StubHarness) -> Result<(Fixture, AgentId, u64), Failed> {
    try_lost_on(try_stubbed(stub)?)
}

/// The same, on `f`.
pub(crate) fn try_lost_on(f: Fixture) -> Result<(Fixture, AgentId, u64), Failed> {
    let (f, agent) = try_launched_on(f)?;
    let terminal = f.try_terminal_of(agent.as_str())?;
    f.fake
        .try_change(&terminal, |running| running.gone = true)?;
    try_ended(f, agent, AgentChange::Lost)
}

pub(crate) fn try_launched_on(f: Fixture) -> Result<(Fixture, AgentId), Failed> {
    f.try_looks(TuiTheme::Light)?;
    let agent = try_runtime()?.block_on(f.launch(request("k-1")))?;
    Ok((f, agent.agent_id))
}

/// `agent` recorded as `change` says its terminal ended; with its generation.
pub(crate) fn try_ended(
    f: Fixture,
    agent: AgentId,
    change: AgentChange,
) -> Result<(Fixture, AgentId, u64), Failed> {
    try_runtime()?.block_on(try_told(&f, &agent, change))?;
    let found = f.store.reader()?.reads().agent_terminal(agent.as_str())?;
    let generation = found
        .and_then(|found| found.generation)
        .ok_or_else(|| format!("{agent} has no generation"))?;
    Ok((f, agent, generation))
}

/// Records `change` of `agent`, as the daemon hears it.
pub(crate) async fn try_told(
    f: &Fixture,
    agent: &AgentId,
    change: AgentChange,
) -> Result<(), Failed> {
    let agent = agent.clone();
    f.store
        .run(move |store| {
            store.write(|w| {
                w.append(&NewEvent::Agent {
                    agent,
                    actor: bazhen_store::Actor::System.as_str().to_owned(),
                    change,
                })
            })
        })
        .await??;
    Ok(())
}
