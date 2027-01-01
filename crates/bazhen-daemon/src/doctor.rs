//! `GET /v1/daemon/doctor`: what `bazhen doctor` shows of the daemon, its settings, its terminals
//! and the holders they run on, and the environment it captured.

use std::collections::HashMap;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_client::layout::{Layout, Reader};
use bazhen_harness::{BoxFuture, ChannelPort, Harness, Output, RunError, RunPort, ServerId};
use bazhen_host_guard::scope::under_user_manager;
use bazhen_host_guard::{Ended, run_kept};
use bazhen_install::who::installed;
use bazhen_protocol::agents::{HarnessId, UnansweredShell};
use bazhen_protocol::daemon::{
    AgentShell, AgentsSettings, AskedShell, CapturedEnv, Codex, CommandSocket, ConfigFile,
    DoctorResponse, EnvRefreshRequest, EnvRefreshResponse, EnvSource, ErrorCode, HookClient,
    Installed, Notifications, OriginsFrom, SocketConnections, ToolCalls, Web,
};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::nullable::Nullable;
use bazhen_protocol::record::Record;
use tokio::process::Command;

use crate::budget::Counts;
use crate::callers::{Caller, caller_of};
use crate::commands::Commands;
use crate::env::login::Whence;
use crate::env::{Answered, Asks, Capture, Env, EnvRules, LoginShell, Refreshed, Starter};
use crate::holder::{Install, holder_doctor};
use crate::hook_link::InstalledHook;
use crate::in_force::Live;
use crate::kept_program;
use crate::launchers::Started;
use crate::paired::{NotPaired, PairedDevice};
use crate::peer::{PeerRead, PeerSocket, Peers};
use crate::routes::{Shared, fail, internal};
use crate::terminals::Terminals;

/// What doctor says that is settled once the daemon starts.
#[derive(Debug, Clone)]
pub(crate) struct Settled {
    pub(crate) hook_client: HookClient,
    /// Who installed this Bazhen, as its folder said when it started; none for a checkout.
    pub(crate) installed: Option<Installed>,
    pub(crate) config: ConfigFile,
    pub(crate) agents: AgentsSettings,
    pub(crate) web: Web,
    /// Where the web client's build is, which doctor names once it is served.
    pub(crate) bundle: crate::web::Bundle,
    pub(crate) install: Install,
    /// The environment captured, and where doctor finds the `bazhen` the agents run in it.
    pub(crate) current: Arc<Current>,
    /// How many connections the socket serves, as the daemon sized it to start.
    pub(crate) socket: Option<SocketConnections>,
    /// Whether desktop notifications can be shown, as the daemon started, so they still can though a
    /// later show finds the notifier missing. Whether they are on is for the settings in force to
    /// say.
    pub(crate) notifications: Notifications,
    /// How doctor learns what a logout ends.
    pub(crate) logout: Logout,
}

/// The most `loginctl` is waited for. It answers in milliseconds, and doctor is asked by a person.
const LINGER_WITHIN: Duration = Duration::from_millis(500);

/// Where doctor learns what a logout ends: whose processes the daemon is among, and whether that
/// user's lingers. Each is asked anew for each doctor, as lingering can be turned on and off while
/// the daemon runs.
#[derive(Debug, Clone)]
pub(crate) struct Logout {
    pub(crate) uid: u32,
    /// The file that names the daemon's cgroup.
    pub(crate) cgroup: PathBuf,
    /// The command `loginctl` is, before its arguments.
    pub(crate) loginctl: Vec<String>,
}

impl Logout {
    pub(crate) fn of(uid: u32) -> Self {
        Self {
            uid,
            cgroup: "/proc/self/cgroup".into(),
            loginctl: vec!["loginctl".to_owned()],
        }
    }

    /// Whether lingering is on for the user whose systemd manager the daemon runs under. None where
    /// it runs under none, as on macOS or from an ssh login, and then nothing is asked; and none
    /// where `loginctl` isn't there, fails, is late or says something else.
    async fn lingering(&self) -> Option<bool> {
        let cgroup = tokio::fs::read(&self.cgroup).await.ok()?;
        if !under_user_manager(&cgroup, self.uid) {
            return None;
        }
        let (program, words) = self.loginctl.split_first()?;
        let mut command = Command::new(program);
        command
            .args(words)
            .arg("show-user")
            .arg(self.uid.to_string())
            .args(["--property=Linger", "--value"]);
        let ran = run_kept(command, LINGER_WITHIN).await.ok()?;
        match (&ran.ended, ran.stdout()) {
            (Ended::Exited(status), b"yes\n") if status.success() => Some(true),
            (Ended::Exited(status), b"no\n") if status.success() => Some(false),
            _ => None,
        }
    }
}

/// The environment the daemon captured, as doctor shows it: at start, then as each `bazhen env
/// refresh` replaces it. Doctor reads it, and each ssh to another computer is given it; new terminals'
/// holders take each replacement.
/// The harnesses and their commands keep what was captured at start, since a harness reads its
/// own state from it once, as Codex its home: given another, it would run against one home while
/// the daemon spoke to the other's server.
pub(crate) struct Current {
    exe: PathBuf,
    /// The copy of the CLI beside it that this start kept.
    kept_cli: Option<PathBuf>,
    rules: EnvRules,
    asks: Arc<dyn Asks>,
    /// Whose launchers' commands are looked up in the environment agents are given now.
    live: Live,
    /// What Bazhen was started in, which the login shell is asked over again.
    starter: Starter,
    /// What runs the daemon's own commands, the approver's among them, which go by what a person had
    /// Bazhen look at.
    commands: Arc<Commands>,
    /// Held while a login shell is asked, over that or for a refresh, so the answer that counts is to
    /// the question asked last.
    asking: tokio::sync::Mutex<()>,
    shown: StdMutex<Shown>,
}

#[derive(Clone)]
struct Shown {
    env: CapturedEnv,
    /// What agents get now.
    agents: Env,
    agent_cli: crate::agent_cli::Lookup,
}

/// Who had the login shell asked anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AskedBy {
    /// A person, by Look again in a paired page.
    Person,
    /// Whoever ran `bazhen env refresh`, which an agent may.
    Refresh,
}

/// By what it counts alone: the lookup holds values from the environment.
impl std::fmt::Debug for Current {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("Current")
            .field("env", &shown.env)
            .finish_non_exhaustive()
    }
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

impl Current {
    /// What `capture` holds, for the daemon `exe`, whose CLI was kept as `kept_cli`, refreshed under
    /// `rules`.
    pub(crate) fn of(
        capture: &Capture,
        exe: &Path,
        kept_cli: Option<PathBuf>,
        rules: &EnvRules,
        asks: Arc<dyn Asks>,
        live: Live,
    ) -> Self {
        Self {
            exe: exe.to_owned(),
            rules: rules.clone(),
            asks,
            live,
            starter: capture.starter.clone(),
            commands: Arc::new(Commands::new(capture.env.clone())),
            asking: tokio::sync::Mutex::default(),
            shown: StdMutex::new(Shown {
                env: CapturedEnv {
                    captured_at: capture.at.clone(),
                    source: EnvSource::Start,
                    kept: count(capture.env.len()),
                    removed: Record::new(capture.removed.clone()),
                    asked: capture.asked.as_ref().map(asked_shell),
                },
                agents: capture.env.clone(),
                agent_cli: crate::agent_cli::Lookup::of(&capture.env, exe, kept_cli.as_deref()),
            }),
            kept_cli,
        }
    }

    /// What doctor shows of the environment now, and where it finds the agents' `bazhen` in it.
    fn shown(&self) -> (CapturedEnv, crate::agent_cli::Lookup) {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        (shown.env.clone(), shown.agent_cli.clone())
    }

    /// What runs the daemon's own commands, in the environment of the start or of the last time a
    /// person had Bazhen look again.
    pub(crate) fn commands(&self) -> Arc<Commands> {
        Arc::clone(&self.commands)
    }

    /// The login shell that gave no answer, where agents get what Bazhen was started in for it.
    pub(crate) fn unanswered(&self) -> Option<UnansweredShell> {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = shown.env.asked.as_ref()?;
        Some(UnansweredShell {
            shell: asked.shell.clone(),
            why: asked.failed.clone()?,
        })
    }

    /// The environment agents get now.
    pub(crate) fn agents(&self) -> Env {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        shown.agents.clone()
    }

    /// Asks the login shell anew, for whoever ran `bazhen env refresh` in `given`, and replaces the
    /// environment with its answer. Where it gives none, nothing changes, and it says why.
    pub(crate) async fn refresh(
        &self,
        given: &[(String, String)],
        reader: Reader,
        terminals: &dyn Terminals,
    ) -> Result<Refresh, String> {
        let raw: Env = given.iter().map(|(n, v)| (n.into(), v.into())).collect();
        let whence = Whence::of(&raw);
        let env = crate::env::refreshed(given, &self.rules).filtered.env;
        let starter = Starter { env, whence };
        self.replaced(&starter, AskedBy::Refresh, reader, terminals)
            .await
    }

    /// The same for the person, who has Bazhen look again from where it was started. One at a time:
    /// they may have changed an rc file since the one before.
    async fn ask_again(&self, terminals: &dyn Terminals) -> Result<Refresh, String> {
        self.replaced(&self.starter, AskedBy::Person, Reader::Person, terminals)
            .await
    }

    async fn replaced(
        &self,
        Starter { env, whence }: &Starter,
        by: AskedBy,
        reader: Reader,
        terminals: &dyn Terminals,
    ) -> Result<Refresh, String> {
        let _turn = self.asking.lock().await;
        if let Some(gone) = self.asks.missing() {
            let fact = format!(
                "Nothing changed: the login shell can't be asked, as {} isn't there, which it is to run",
                gone.display()
            );
            return Err(kept_program::missing(&fact, reader));
        }
        let Answered { shell, base, env } = self.asks.ask(env, *whence, &self.rules).await;
        match env {
            Ok(refreshed) => Ok(self.replace(shell, &base, refreshed, by, terminals)),
            Err(failed) => {
                let what = match by {
                    // Pressed on a page that says no agent program is found.
                    AskedBy::Person => "didn't say where to look",
                    AskedBy::Refresh => "gave no environment",
                };
                let why = failed.why();
                Err(format!(
                    "your login shell, {shell}, {what}: {why}. Nothing changed"
                ))
            }
        }
    }

    /// Replaces the environment with what `shell` answered over `base`: for new agents, for new
    /// shells, which start from `base`, and for doctor, all in one step under one lock, so no two
    /// refreshes leave them apart, each with the time it was taken. The daemon's own commands get it
    /// only where a person had Bazhen look: they go by nothing an agent handed over.
    fn replace(
        &self,
        shell: String,
        base: &Env,
        refreshed: Refreshed,
        by: AskedBy,
        terminals: &dyn Terminals,
    ) -> Refresh {
        let env = &refreshed.filtered.env;
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let captured = CapturedEnv {
            captured_at: format!("{:.3}", jiff::Timestamp::now()),
            source: EnvSource::Refresh,
            kept: count(env.len()),
            removed: Record::new(refreshed.filtered.removed.clone()),
            asked: Some(AskedShell {
                shell: shell.clone(),
                failed: None,
                inside: None,
            }),
        };
        let of = crate::holder::runtime_env;
        terminals.replace_env(of(env), of(base));
        self.live.now().launchers.look_in(env);
        if by == AskedBy::Person {
            self.commands.replace(env.clone());
        }
        *shown = Shown {
            env: captured.clone(),
            agents: env.clone(),
            agent_cli: crate::agent_cli::Lookup::of(env, &self.exe, self.kept_cli.as_deref()),
        };
        Refresh {
            shell,
            captured,
            refused: refreshed.refused,
        }
    }
}

fn asked_shell(asked: &LoginShell) -> AskedShell {
    AskedShell {
        shell: asked.shell.clone(),
        failed: asked.fallback.map(|f| f.why.why().to_owned()),
        inside: asked.fallback.and_then(|f| f.inside),
    }
}

/// What a refresh replaced the environment with, as doctor shows it, and the names it left out.
#[derive(Debug)]
pub(crate) struct Refresh {
    pub(crate) shell: String,
    pub(crate) captured: CapturedEnv,
    pub(crate) refused: Vec<String>,
}

/// What the start-up settings say, for [`Settled`].
pub(crate) struct Settings<'a> {
    pub(crate) exe: &'a Path,
    pub(crate) config: &'a crate::config::Settings,
    pub(crate) install: Install,
    pub(crate) capture: &'a Capture,
    /// What a refresh asks.
    pub(crate) asks: Arc<dyn Asks>,
    pub(crate) live: Live,
    /// The hook client this start installed, or none when none is built.
    pub(crate) hook: Option<&'a InstalledHook>,
    /// The copy of the CLI this start kept, or none where there is none to copy.
    pub(crate) kept_cli: Option<PathBuf>,
    /// Whether this start found a desktop notifier.
    pub(crate) notifies: bool,
    pub(crate) logout: Logout,
}

/// The hook client agents run beside this daemon: the copy of `bazhen-hook` this start
/// installed; or, in a checkout before one is built, the curl script in the crate's source; or, in an
/// install without one, where it should be.
fn hook_client(layout: &Layout, hook: Option<&InstalledHook>) -> HookClient {
    if let Some(hook) = hook {
        return HookClient {
            path: hook.client.to_string_lossy().into_owned(),
            fallback: false,
        };
    }
    let path = layout.beside(if layout.is_install() {
        "bazhen-hook"
    } else {
        "../../crates/bazhen-hook/bazhen-hook.sh"
    });
    HookClient {
        path: path.to_string_lossy().into_owned(),
        fallback: true,
    }
}

impl Settled {
    pub(crate) fn of(settings: Settings<'_>) -> Self {
        let config = &settings.config.config;
        let capture = settings.capture;
        let layout = Layout::of(settings.exe);
        Self {
            hook_client: hook_client(&layout, settings.hook),
            installed: installed(&layout),
            config: ConfigFile {
                path: settings.config.config_file.path.clone(),
                found: settings.config.config_file.found,
            },
            agents: AgentsSettings {
                shell: if config.login_shell.is_some() {
                    AgentShell::Login
                } else {
                    AgentShell::Direct
                },
                login_shell: config.login_shell.clone(),
            },
            web: Web {
                external_origins: config.external_origins.clone(),
                from: config.external_origins_from.map(|from| match from {
                    crate::config::OriginsFrom::Environment => OriginsFrom::Environment,
                    crate::config::OriginsFrom::Config => OriginsFrom::Config,
                }),
                // Read as doctor is asked, since a build needs no restart.
                app: Nullable::Absent,
                app_refused: None,
            },
            bundle: crate::web::Bundle::of(settings.exe, rustix::process::getuid().as_raw())
                .with_dev_port(config.web_port),
            install: settings.install,
            current: Arc::new(Current::of(
                capture,
                settings.exe,
                settings.kept_cli,
                &config.env_rules,
                settings.asks,
                settings.live,
            )),
            // Sized as the daemon starts to serve.
            socket: None,
            notifications: Notifications {
                desktop: settings.notifies,
            },
            logout: settings.logout,
        }
    }
}

/// How long an agent's doctor is given the answer a harness's command gave last, rather than
/// running it again.
const REUSED_FOR: Duration = Duration::from_secs(60);

/// What a harness's command answered last: when, and its run's number among the command's.
struct Last {
    at: tokio::time::Instant,
    ran: Result<Output, RunError>,
    run: u64,
}

/// One command's runs: how many have ended, and what the last one answered, held across a run so
/// the command runs once at a time.
#[derive(Default)]
struct Slot {
    ended: AtomicU64,
    last: tokio::sync::Mutex<Option<Last>>,
}

/// The harnesses' commands doctor runs, such as `codex --version`, over `port`. Each command runs
/// once at a time, so agents asking at once start one run between them, and an agent that waited
/// on a run is given what it answered, even a failure. An agent is also given what the command
/// answered in the last [`REUSED_FOR`] where it answered; the human is always given a run of their
/// own, and a command that failed is run again for whoever asks after. The Codex app-server's
/// reading is given out as a command's answer is, one reading at a time.
pub(crate) struct Runs {
    port: Arc<dyn RunPort>,
    slots: StdMutex<HashMap<Vec<String>, Arc<Slot>>>,
    server: tokio::sync::Mutex<Option<(tokio::time::Instant, ToolCalls)>>,
}

impl std::fmt::Debug for Runs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runs").finish_non_exhaustive()
    }
}

impl Runs {
    pub(crate) fn new(port: Arc<dyn RunPort>) -> Self {
        Self {
            port,
            slots: StdMutex::default(),
            server: tokio::sync::Mutex::default(),
        }
    }

    /// What `read` says of the Codex app-server, or, for an agent, what it said in the last
    /// [`REUSED_FOR`] where it could tell. One reading runs at a time, and a reading may take a
    /// connect's deadline and then a peer reading's turn and deadline, so a doctor can wait about
    /// 4 s behind another's reading.
    async fn read_server(&self, agent: bool, read: impl Future<Output = ToolCalls>) -> ToolCalls {
        let mut last = self.server.lock().await;
        if let Some((at, said)) = *last
            && agent
            && said != ToolCalls::Unread
            && at.elapsed() < REUSED_FOR
        {
            return said;
        }
        let said = read.await;
        *last = Some((tokio::time::Instant::now(), said));
        said
    }

    /// The commands run for a doctor asked by an agent, or by the human where `agent` is false.
    fn asked(&self, agent: bool) -> Asked<'_> {
        Asked { runs: self, agent }
    }

    fn slot(&self, argv: &[String]) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(slots.entry(argv.to_vec()).or_default())
    }
}

/// [`Runs`] for one doctor, as who asked it is given them.
struct Asked<'a> {
    runs: &'a Runs,
    agent: bool,
}

impl RunPort for Asked<'_> {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(async move {
            let slot = self.runs.slot(argv);
            // Counted before waiting: a run that ends after this ran while this waited.
            let seen = slot.ended.load(Ordering::Acquire);
            let mut last = slot.last.lock().await;
            if let Some(last) = last.as_ref()
                && self.agent
                && (last.run > seen || answered(&last.ran) && last.at.elapsed() < REUSED_FOR)
            {
                return last.ran.clone();
            }
            let ran = self.runs.port.run(argv, timeout).await;
            // Counted under the lock, so whoever waits on it sees this run ended.
            let run = slot.ended.fetch_add(1, Ordering::AcqRel) + 1;
            *last = Some(Last {
                at: tokio::time::Instant::now(),
                ran: ran.clone(),
                run,
            });
            ran
        })
    }
}

/// Whether a run answered: it ran, and exited 0.
fn answered(ran: &Result<Output, RunError>) -> bool {
    matches!(ran, Ok(output) if output.code == Some(0))
}

/// Whether the peer reader takes what listens at `socket` for a Codex app-server, as it must to
/// tell a Codex agent's commands from the human's. On a connection the daemon made, the peer is
/// the listener. A connect that doesn't finish within a reading's deadline, as at a full backlog,
/// is unread.
async fn server_marked(peers: &Peers, socket: &Path) -> ToolCalls {
    let connecting = tokio::net::UnixStream::connect(socket);
    let Ok(Ok(connection)) = tokio::time::timeout(crate::peer::READ, connecting).await else {
        return ToolCalls::Unread;
    };
    match peers
        .read(&PeerSocket::accepted_now(connection.as_fd()))
        .await
    {
        PeerRead::Read(peer) if peer.codex_server == Some(peer.pid) => ToolCalls::Marked,
        PeerRead::Read(_) => ToolCalls::Unmarked,
        PeerRead::Unread(_) | PeerRead::Late | PeerRead::Retry(_) => ToolCalls::Unread,
    }
}

/// Doctor's `toolCalls`: read only while a Codex agent is bound, since with none no app-server need
/// be up. A session is built only to ask where its server listens, which for Codex is cheap and
/// does nothing else: it is never handshaked, and never connects, which would start a server.
async fn tool_calls(
    shared: &Shared,
    runs: &Runs,
    harness: &dyn Harness,
    agent: bool,
) -> Nullable<ToolCalls> {
    let bound = match shared
        .store
        .run(|store| {
            let own = ServerId::own(HarnessId::Codex);
            store.reads().served_agents(&own)
        })
        .await
    {
        Ok(read) => read.map_err(|err| err.to_string()),
        Err(closed) => Err(closed.to_string()),
    };
    match bound {
        Ok(bound) if bound.is_empty() => return Nullable::Null,
        Ok(_) => {}
        Err(why) => {
            tracing::warn!("bazhen: doctor can't read which agents are bound: {why}");
            return Nullable::Value(ToolCalls::Unread);
        }
    }
    let Some(session) = harness.session() else {
        return Nullable::Null;
    };
    let Some(socket) = session.endpoint().address else {
        return Nullable::Null;
    };
    let read = server_marked(&shared.peers, Path::new(&socket));
    Nullable::Value(runs.read_server(agent, read).await)
}

async fn command_socket(
    store: &crate::writer::Writer,
    socket: Option<CommandSocket>,
) -> Nullable<CommandSocket> {
    // An unread policy says nothing useful before the first local Codex session.
    if socket == Some(CommandSocket::Unread) {
        let used = store
            .run(|store| store.reads().has_served(&ServerId::own(HarnessId::Codex)))
            .await;
        if matches!(used, Ok(Ok(false))) {
            return Nullable::Null;
        }
    }
    socket.map_or(Nullable::Null, Nullable::Value)
}

/// Doctor's Codex block: the version of the app-server its channel last shook hands with, and of
/// the CLI the agents run. None where the daemon doesn't serve Codex, or runs no agents.
async fn codex(shared: &Shared, agent: bool) -> Option<Codex> {
    let (Some(agents), Some(runs)) = (&shared.agents, &shared.runs) else {
        return None;
    };
    let harness = agents.harnesses().get(HarnessId::Codex)?;
    let channel = agents
        .channel(&ServerId::own(HarnessId::Codex))
        .ok()
        .flatten()
        .map(|channel| channel as &dyn ChannelPort);
    let found = harness.doctor(channel, &runs.asked(agent)).await?;
    Some(Codex {
        daemon: found.server,
        cli: found.cli,
        tool_calls: tool_calls(shared, runs, harness, agent).await,
        command_socket: command_socket(&shared.store, found.command_socket).await,
        server_down: found.server_down.map_or(Nullable::Null, Nullable::Value),
    })
}

/// `POST /v1/daemon/env`, on the socket alone: the login shell is asked anew, in the session of the
/// shell running `bazhen env refresh`, and its answer replaces the environment new terminals start
/// from, and the one doctor shows. What that shell sent holds the user's every variable, so it is
/// used and dropped: never logged, traced or kept, and a body that isn't one is refused in words
/// that quote none of it.
pub(crate) async fn refresh_env(
    State(shared): State<Shared>,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let Ok(req) = edge::<EnvRefreshRequest>(&body) else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "expected { env }",
        );
    };
    let (Some(shells), Some(settled)) = (&shared.shells, &shared.doctor) else {
        return internal(&NO_TERMINALS);
    };
    let reader = caller_of(caller).map_or(Reader::Person, |_| Reader::Agent);
    let refresh = settled
        .current
        .refresh(req.env.entries(), reader, &**shells.terminals())
        .await;
    replaced(&shared, refresh).await
}

const NO_TERMINALS: &str = "the environment refreshed on a daemon that runs no terminals";

/// `POST /v1/daemon/env/ask`, over HTTP alone: Look again, for a paired device. The login shell is
/// asked anew over what Bazhen was started in, so the request carries nothing.
pub(crate) async fn look_again(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    let (Some(shells), Some(settled)) = (&shared.shells, &shared.doctor) else {
        return internal(&NO_TERMINALS);
    };
    let refresh = settled.current.ask_again(&**shells.terminals()).await;
    replaced(&shared, refresh).await
}

/// What is answered of a `refresh`: what it replaced, and who keeps what was before.
async fn replaced(shared: &Shared, refresh: Result<Refresh, String>) -> Response {
    let refresh = match refresh {
        Ok(refresh) => refresh,
        Err(why) => {
            return fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                &why,
            );
        }
    };
    // Read once the environment is replaced: an agent starting after is told it has the new one.
    let live = shared.store.run(|store| store.reads().live_agents()).await;
    let live = match live {
        Ok(Ok(live)) => live,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let Refresh {
        shell,
        captured,
        refused,
    } = refresh;
    axum::Json(EnvRefreshResponse {
        shell,
        captured_at: captured.captured_at,
        kept: captured.kept,
        removed: captured.removed,
        refused,
        unchanged: live.iter().filter_map(|id| AgentId::parse(id)).collect(),
    })
    .into_response()
}

/// What doctor shows now: the runtime and its holders read as it is asked.
pub(crate) async fn doctor(
    State(shared): State<Shared>,
    caller: axum::Extension<Caller>,
) -> Response {
    let (Some(shells), Some(settled)) = (&shared.shells, &shared.doctor) else {
        return internal(&"doctor asked of a daemon that runs no terminals");
    };
    let now = settled.current.live.now();
    let of = Arc::clone(&now);
    let counts = shared
        .store
        .run(move |store| -> rusqlite::Result<(Counts, Started, _)> {
            let reads = store.reads();
            let counts = Counts {
                open: reads.open_terminals()?,
                starting: reads.starting_terminals()?,
            };
            Ok((
                counts,
                of.launchers
                    .started(|name, digest| reads.launcher_started(name, digest))?,
                reads.updates()?,
            ))
        })
        .await;
    let (counts, started, looks) = match counts {
        Ok(Ok(read)) => read,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let terminals = shells.terminals();
    // A doctor that can't list the holders fails, as the TypeScript daemon's did.
    let holders = match terminals.holders().await {
        Ok(holders) => holders,
        Err(why) => return internal(&format!("the holders can't be listed: {why}")),
    };
    let runtimes = vec![terminals.health().await];
    let mut settled = settled.as_ref().clone();
    let bundle = settled.bundle.clone();
    let (env, lookup) = settled.current.shown();
    let (app, agent_cli) = match tokio::task::spawn_blocking(move || {
        (crate::web::app(&bundle, &bundle.state()), lookup.read())
    })
    .await
    {
        Ok(read) => read,
        Err(err) => return internal(&crate::joined::said(&err)),
    };
    (settled.web.app, settled.web.app_refused) = app;
    let agent = caller_of(caller).is_some();
    let (codex, lingering) =
        futures_util::future::join(codex(&shared, agent), settled.logout.lingering()).await;
    settled.config.found = now.found;
    settled.notifications.desktop &= now.desktop_notifications;
    let launchers = Some(now.listed(&started)).filter(|listed| {
        !listed.launchers.is_empty() || !listed.harnesses.is_empty() || listed.problem.is_some()
    });
    let answer = DoctorResponse {
        app_version: shared.health.app_version.clone(),
        protocol_id: shared.health.protocol_id.clone(),
        runtimes,
        hook_client: settled.hook_client,
        installed: settled.installed,
        agent_cli: Some(agent_cli),
        config: settled.config,
        agents: settled.agents,
        codex,
        web: Some(settled.web),
        notifications: Some(settled.notifications),
        terminals: Some(shells.budget().report(counts)),
        holder: Some(holder_doctor(&settled.install, holders)),
        containment: Some(terminals.containment()),
        socket: settled.socket,
        env,
        launchers,
        lingering,
        updates: shared.updates.doctor(&looks),
    };
    axum::Json(answer).into_response()
}

#[cfg(test)]
mod tests;
