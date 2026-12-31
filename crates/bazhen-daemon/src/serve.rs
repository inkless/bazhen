//! The daemon in the foreground: make the home's directories, refuse a second daemon, open the
//! store, then serve the socket and loopback HTTP until a signal or a stop.

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bazhen_client::paths::{DRAIN, LOCK_WAIT, Paths, lock_of};
use bazhen_host_guard::Kept;
use bazhen_protocol::daemon::SocketConnections;
use bazhen_protocol::views::COMPUTERS;
use bazhen_store::{AppendError, OpenError, Store};

use crate::in_force::{InForce, Live};
use crate::retention;
use crate::writer::{self, Writer};
use tokio::net::{TcpListener, UnixListener};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::accept::{self, Limits, serve_on};
use crate::agents::prompts::daemon_prompts;
use crate::agents::{Agents, AgentsDeps};
use crate::commands::Commands;
use crate::config::Settings;
use crate::doctor::Settled;
use crate::former_folder;
use crate::guard::{self, Allowlists};
use crate::layer::{self, Launcher, Layer, Routes};
use crate::lock::{Claim, InUse, Lock, claim, claim_folder};
use crate::no_hook::NoHook;
use crate::plugins::Plugins;
use crate::port;
use crate::private_dir::ensure_private_dir;
use crate::probe::{probe, silence};
use crate::routes::{self, Reason, Shared, Stop};
use crate::runner::{self, Runner};
use crate::shells::integration::{Integration, install_shell_integration};
use crate::shells::{ShellError, Shells, ShellsDeps};
use crate::skills::GivenSkills;
use crate::starting::Step;
use crate::stopping::{self, Deadline};
use crate::terminals::{Event, Events};
use crate::tokens::{self, AgentTokens};
use crate::web::State;
use crate::worktrees::Worktrees;

/// How the daemon serves: each listener's limits, the soft limit on open files that sized the
/// socket's, how long its connections get to finish once a stop is asked for, and how often it
/// reads its shells again.
#[derive(Debug, Clone, Copy)]
struct Serving {
    http: Limits,
    socket: Limits,
    /// `None` for none.
    open_files: Option<u64>,
    drain: Duration,
    tick: Duration,
}

impl Serving {
    /// How the daemon serves with the soft limit on open files at `soft`, `None` for infinite.
    fn with(soft: Option<u64>) -> Self {
        let socket = accept::socket(soft);
        if socket.connections < accept::SOCKET_MAX {
            tracing::warn!(
                "bazhen serves {} connections at once on its socket, as its open-file limit is {} \
                 even raised as far as its hard limit lets it: raise the hard limit (ulimit -Hn, \
                 LimitNOFILE under systemd, launchd's maxfiles on macOS) for more",
                socket.connections,
                soft.unwrap_or_default()
            );
        }
        Self {
            http: accept::HTTP,
            socket,
            open_files: soft,
            drain: DRAIN,
            tick: TICK,
        }
    }

    /// What doctor says of the socket's connections.
    fn socket_doctor(&self) -> SocketConnections {
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        SocketConnections {
            serves: count(self.socket.connections),
            most: count(accept::SOCKET_MAX),
            open_files: self.open_files,
        }
    }
}

/// What serving needs from the settings.
#[derive(Debug, Clone)]
pub(crate) struct Startup {
    /// What the daemon says its version is.
    pub(crate) version: String,
    pub(crate) paths: Paths,
    /// The settings as loaded, which the terminals and doctor read.
    pub(crate) settings: Settings,
    /// What they were found from, for them to be read again: where, and the environment.
    pub(crate) inputs: bazhen_client::paths::Inputs,
    pub(crate) env: fn(&str) -> Option<String>,
    /// The daemon user's home: a shell's default directory.
    pub(crate) home: String,
    pub(crate) uid: u32,
    /// Who besides the daemon's user may write a file it serves the human.
    pub(crate) writers: bazhen_fs_trust::Writers,
    pub(crate) port: u16,
    pub(crate) external_origins: Vec<String>,
    /// Where the external origins came from, for the start-up line; `None` when there are none.
    pub(crate) external_origins_from: Option<&'static str>,
    /// What runs beside the core, each read once here.
    pub(crate) layers: &'static [Layer],
    /// Which Bazhen it is; none where it can't tell where it runs.
    pub(crate) this: Option<bazhen_protocol::views::ThisBazhen>,
    /// What `bazhen restart` starts it again with.
    pub(crate) started: bazhen_protocol::daemon::DaemonStarted,
    /// Which version of an install it is; none where it is in none.
    pub(crate) installed: Option<crate::installed::Installed>,
}

impl Startup {
    /// The same, on the port `taken`, which a first start may have chosen since the settings were
    /// read.
    fn on(&self, taken: &port::Taken) -> Self {
        let mut on = self.clone();
        on.port = taken.port;
        on.settings.unnamed_port = taken.unnamed;
        on
    }
}

/// Who may reach the daemon and act on it: its own address, the dev server the config names, and
/// the external origins the user configured.
fn admitted(startup: &Startup) -> Allowlists {
    guard::allowlists(
        startup.port,
        startup.settings.config.web_port.as_slice(),
        &startup.external_origins,
    )
}

/// A start-up failure, said in one line before the daemon exits 1.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refused {
    #[error("bazhen is already running on {0}")]
    Running(String),
    #[error("{}", silence(.socket, .seen))]
    Silent { socket: String, seen: String },
    #[error(
        "bazhen won't start: another daemon holds {} but doesn't answer on {socket}; it may be stuck",
        .lock.display()
    )]
    Held { lock: PathBuf, socket: String },
    #[error("{}", in_use(.folder, .by))]
    InUse { folder: String, by: InUse },
    #[error("{0}")]
    Said(String),
}

/// Why bazhen won't start on the data folder `folder`, and what the person can do about it. The
/// Bazhen there has another socket than this start's, so what reaches it names that.
fn in_use(folder: &str, by: &InUse) -> String {
    let used = format!("bazhen won't start: another Bazhen uses the data folder {folder}");
    let reach = |socket: &str, verb: &str| {
        format!(
            "BAZHEN_SOCKET={} bazhen {verb}",
            crate::harnesses::word(socket)
        )
    };
    match by {
        InUse::Running { socket } => format!(
            "{used}. It has a socket of its own, so a plain `bazhen stop` may not reach it. To stop \
             it: {}",
            reach(socket, "stop")
        ),
        InUse::Held {
            socket: Some(socket),
        } => format!(
            "{used}, and doesn't answer: it may be starting, stopping or stuck. Try again in a \
             moment. To see how it is: {}. If that still says it isn't running, its socket was \
             removed: end its `bazhen-daemon` process, then start again. Its agents and shells keep \
             running, and a start with the same socket finds them",
            reach(socket, "doctor")
        ),
        InUse::Held { socket: None } => format!(
            "{used}, and doesn't say on which socket: it may be starting or stopping, or it couldn't \
             write that down. Try again in a moment"
        ),
        InUse::Io(err) => {
            format!("bazhen won't start: it can't lock the data folder {folder}: {err}")
        }
    }
}

/// Runs the daemon until it is stopped.
pub(crate) fn serve(startup: &Startup) -> ExitCode {
    // First, so the store, the listeners and each holder started later open their descriptors
    // under the raised limit, and each holder inherits it.
    let serving = Serving::with(crate::descriptors::raise());
    // Before any child starts, so the kernel keeps each one exited until it is waited for, and its
    // pid stays its own: on Linux, a SIGCHLD ignored by whatever started the daemon would reap it at
    // once.
    let served = bazhen_host_guard::keep_exited_children()
        .map(say_how_sigchld_was_kept)
        .map_err(|e| Refused::Said(format!("bazhen can't keep its exited children: {e}")))
        .and_then(|()| hold(&startup.paths, startup.uid, LOCK_WAIT))
        .and_then(|locks| {
            if let Some(installed) = &startup.installed {
                installed.give_way().map_err(Refused::Said)?;
            }
            under(locks, || run(startup, serving))
        });
    match served {
        Ok(reason) => {
            tracing::info!("bazhen daemon stopped ({})", reason.as_str());
            ExitCode::SUCCESS
        }
        Err(refused) => {
            tracing::error!("{refused}");
            refused.exit_code()
        }
    }
}

/// Runs `daemon` under `locks`, which are the process's from then on: a stop may leave a thread that
/// still writes to the data folder, and no other daemon may have that before the thread has gone. The
/// system lets go of them then.
fn under<T>(locks: Locks, daemon: impl FnOnce() -> T) -> T {
    let _locks = std::mem::ManuallyDrop::new(locks);
    daemon()
}

/// The start-up line when whatever started the daemon left SIGCHLD reaping its children, said
/// only then. Each is fixed, a test matching it whole.
fn say_how_sigchld_was_kept(kept: Kept) {
    match kept {
        Kept::AsItWas => {}
        Kept::Defaulted => tracing::info!(
            "bazhen: what started the daemon ignored SIGCHLD; the daemon gave it its default"
        ),
        Kept::NoChildWaitDropped => tracing::info!(
            "bazhen: what started the daemon set SA_NOCLDWAIT on SIGCHLD; the daemon dropped it"
        ),
    }
}

/// How a daemon exits when another daemon held the start-up lock throughout its wait, never
/// answering. sysexits' `EX_TEMPFAIL`: a start that detached it waits on, since the holder may still
/// be starting and answer.
pub(crate) const HELD_EXIT: u8 = 75;

impl Refused {
    fn exit_code(&self) -> ExitCode {
        match self {
            Self::Held { .. } => ExitCode::from(HELD_EXIT),
            _ => ExitCode::FAILURE,
        }
    }
}

/// The locks a daemon holds. A start that is refused lets go of them in the order they stand here; one
/// that ran keeps them until its process has gone ([`under`]).
#[derive(Debug)]
pub struct Locks {
    _folder: Lock,
    _socket: Lock,
}

/// The lock file in the data folder, never removed, as the one beside the socket isn't. The lock is
/// the file's, by whatever path the folder is reached.
fn folder_lock(paths: &Paths) -> PathBuf {
    Path::new(&paths.data).join("bazhen.lock")
}

/// Takes the locks of a daemon at `paths`, of the user `uid`, as its start does, for what changes the
/// data folder while none may run. Each is waited for for up to `wait`.
///
/// # Errors
///
/// Why they can't be taken, in the words a start has for it: a daemon runs there, say.
pub fn hold_as_a_start(paths: &Paths, uid: u32, wait: Duration) -> Result<Locks, String> {
    hold(paths, uid, wait).map_err(|refused| refused.to_string())
}

/// Makes this start the only one on its home: its directories, a private `run`, the lock beside the
/// socket, with no daemon on that, then the data folder's.
fn hold(p: &Paths, uid: u32, wait: Duration) -> Result<Locks, Refused> {
    for dir in [&p.config, &p.data, &p.state, &p.cache] {
        std::fs::create_dir_all(dir)
            .map_err(|err| Refused::Said(format!("bazhen can't create {dir}: {err}")))?;
    }
    ensure_private_dir(Path::new(&p.run), uid).map_err(|e| Refused::Said(e.to_string()))?;
    // Its socket is about to be replaced; a daemon still holding it would be orphaned, with its
    // store shared.
    let socket = Path::new(&p.socket);
    let lock_file = lock_of(socket);
    Step::Lock.begins();
    let on_socket = claim(&lock_file, wait, || probe(socket)).map_err(|claimed| match claimed {
        Claim::Running => Refused::Running(p.socket.clone()),
        Claim::Silent { seen } => Refused::Silent {
            socket: p.socket.clone(),
            seen,
        },
        Claim::Held => Refused::Held {
            lock: lock_file.clone(),
            socket: p.socket.clone(),
        },
        Claim::Io(err) => {
            Refused::Said(format!("bazhen can't lock {}: {err}", lock_file.display()))
        }
    })?;
    // A killed daemon's two locks go one after the other, so this one is waited for too.
    let folder =
        claim_folder(&folder_lock(p), &p.socket, wait, probe).map_err(|by| Refused::InUse {
            folder: p.data.clone(),
            by,
        })?;
    Ok(Locks {
        _folder: folder,
        _socket: on_socket,
    })
}

fn database(startup: &Startup) -> PathBuf {
    Path::new(&startup.paths.data).join("bazhen.db")
}

/// What the daemon serves from, under the locks [`hold`] took: the notebook's folder, moved from its
/// former place, and the store, migrated, on its writer thread.
fn open(startup: &Startup) -> Result<(Writer, writer::Thread), Refused> {
    let p = &startup.paths;
    former_folder::settle(Path::new(&p.data), Path::new(&p.notebook)).map_err(Refused::Said)?;
    std::fs::create_dir_all(&p.notebook)
        .map_err(|err| Refused::Said(format!("bazhen can't create {}: {err}", p.notebook)))?;
    let segments: Vec<_> = startup.layers.iter().map(Layer::segment).collect();
    let path = database(startup);
    Step::Store.begins();
    let store = Store::open_layered(&path, &segments)
        .map_err(|err| Refused::Said(unopened(&err, &path, &segments)))?;
    if !store.missed().is_empty() {
        tracing::warn!(
            "bazhen: running migrations this database missed, after later ones it has run: {}",
            store.missed().join(", ")
        );
    }
    let copy = store.copy().map(Path::to_owned);
    settled(startup, &path, store).map_err(|said| {
        Refused::Said(match copy {
            Some(copy) => format!(
                "{said}. This start had upgraded {} first, so to run the build you ran before, go \
                 back to the copy made then: {}, and start that build. {REVOKE_AGAIN}",
                path.display(),
                put_back(&path, &copy)
            ),
            None => said,
        })
    })
}

/// The writer of `store`, once what the daemon before this one left in it and beside it is
/// settled; or what failed, in words.
fn settled(
    startup: &Startup,
    path: &Path,
    mut store: Store,
) -> Result<(Writer, writer::Thread), String> {
    let p = &startup.paths;
    tokens::forget_ended(
        &Path::new(&p.run).join("agents"),
        startup.uid,
        store.reads(),
    )
    .map_err(|err| err.to_string())?;
    daemon_prompts(Path::new(&p.run), startup.uid)
        .forget_ended(store.reads())
        .map_err(|err| err.to_string())?;
    // No view outlives the daemon that served it: each still recorded as open ends, releasing its
    // lease, and its page reattaches for a fresh screen.
    let ended = store
        .write(|w: &bazhen_store::Writer<'_>| w.end_open_attachments())
        .map_err(|err| format!("bazhen can't end the views left open: {err}"))?;
    // Said only when there were some: most starts follow a daemon whose views all closed.
    if ended > 0 {
        tracing::info!(
            views = ended,
            "bazhen: ended the views left open by the daemon before it"
        );
    }
    writer::start(store, path).map_err(|err| format!("bazhen can't start its store: {err}"))
}

/// Why the database at `path` wasn't opened, and what the person can do about it.
fn unopened(err: &OpenError, path: &Path, segments: &[bazhen_store::Segment]) -> String {
    let db = path.display();
    match err {
        OpenError::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => format!(
            "bazhen can't open {db} as its own ({}): check who owns it",
            errno_name(io)
        ),
        OpenError::Layers(clashes) => format!(
            "bazhen won't start: its layers clash: {}",
            clashes.join("; ")
        ),
        OpenError::NotCopied { reason, .. } => format!(
            "bazhen won't start: this build must upgrade {db}, and it can't make the copy it \
             makes first: {reason}. The database is unchanged: fix that, as by freeing disk \
             space, and start again, or start the build you ran before"
        ),
        OpenError::UpgradedMeanwhile => format!(
            "bazhen won't start: another daemon upgraded {db} while this one was starting, so this \
             one changed nothing. Stop that daemon before you start this one"
        ),
        OpenError::NotUpgraded { copy, why } => format!(
            "bazhen won't start: upgrading {db} failed: {why}. The upgrade was undone whole, so \
             the database is as it was: start the build you ran before. The copy made first is {}",
            copy.display()
        ),
        OpenError::SchemaTooNew(unknown) => {
            let newer = format!(
                "bazhen won't start: a newer build upgraded {db}, which this one can't open \
                 (it doesn't know {}). Start the newer build",
                unknown.join(", ")
            );
            match bazhen_store::copy_to_go_back_to(path, segments) {
                None => format!("{newer}: no copy this build can open is beside the database"),
                Some(copy) => format!(
                    "{newer}, or go back to the copy made before that upgrade, losing \
                     everything since: {}, and start this build again. {REVOKE_AGAIN}. Step by step: \
                     `bazhen docs upgrades`",
                    put_back(path, &copy)
                ),
            }
        }
        other => other.to_string(),
    }
}

/// What a database put back from a copy doesn't know, and must be told.
const REVOKE_AGAIN: &str = "Then revoke again each device you revoked since the copy was made: \
                            until you do, it can get back in";

/// How to put `copy` in the place of the database at `path`.
fn put_back(path: &Path, copy: &Path) -> String {
    let db = path.display();
    format!(
        "move {db}, {db}-wal and {db}-shm, those that exist, to another folder, and copy {} to \
         {db}",
        copy.display()
    )
}

/// `EPERM` or `EACCES`, as Node names the code.
fn errno_name(err: &std::io::Error) -> &'static str {
    if err.raw_os_error() == Some(rustix::io::Errno::PERM.raw_os_error()) {
        "EPERM"
    } else {
        "EACCES"
    }
}

/// Serves until a stop, then lets the listeners drain, and says why it stopped. The port comes
/// first, so one that is in use refuses the start before it makes, upgrades, installs or resumes
/// anything; connections made before the daemon serves wait in the backlog, since readiness is asked
/// of the Unix socket.
fn run(startup: &Startup, serving: Serving) -> Result<Reason, Refused> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|err| Refused::Said(format!("bazhen can't start its runtime: {err}")))?;
    let taken = runtime
        .block_on(port::take(&port::Wanted {
            named: startup.settings.config.port,
            state: Path::new(&startup.paths.state),
            database: &database(startup),
            web: startup.settings.config.web_port,
        }))
        .map_err(|none| Refused::Said(none.to_string()))?;
    let startup = &startup.on(&taken);
    let (store, writer) = open(startup)?;
    let served = runtime.block_on(async {
        let layered = layered(startup, &store)?;
        let runner = runner::holders(startup).await?;
        listen(startup, serving, store, layered, Some(runner), taken.http).await
    });
    let left = served
        .as_ref()
        .map_or(serving.drain, |(_, deadline)| deadline.left());
    end(runtime, writer, left);
    served.map(|(reason, _)| reason)
}

/// Ends the daemon's work, for no longer than `within`, then closes the store, which does all it was
/// sent before and refuses what comes after. What is still under way then ends with the process.
fn end(runtime: tokio::runtime::Runtime, store: writer::Thread, within: Duration) {
    stopping::Step::Work.begins();
    let began = Instant::now();
    runtime.shutdown_timeout(within);
    if began.elapsed() >= within {
        tracing::warn!(
            "bazhen: stopping without work that is still under way after {} ms",
            within.as_millis()
        );
    }
    stopping::Step::Store.begins();
    store.finish();
}

/// What new shells report their lines with: with `shells.retype_last_command` off, nothing, and
/// every line and token kept from before is forgotten; with it on, the snippets written where
/// shells are told to find them, and the hook client built beside the daemon that they run.
/// Without either, shells report nothing, as is said.
async fn shell_integration(
    startup: &Startup,
    store: &Writer,
    hook: Result<&str, &NoHook>,
) -> Result<Option<Integration>, Refused> {
    if !startup.settings.config.retype_last_command {
        store
            .run(|store| store.write(|w: &bazhen_store::Writer<'_>| w.forget_shell_commands()))
            .await
            .map_err(|err| Refused::Said(format!("bazhen can't start its store: {err}")))?
            .map_err(|err| Refused::Said(format!("bazhen can't forget shells' lines: {err}")))?;
        return Ok(None);
    }
    let hook = match hook {
        Ok(hook) => hook,
        Err(NoHook::Unbuilt) => {
            tracing::warn!(
                "shells.retype_last_command is on, but bazhen-hook is not built: shells report nothing"
            );
            return Ok(None);
        }
        Err(NoHook::Gone(path)) => {
            tracing::warn!(
                "shells.retype_last_command is on, but {} isn't there: shells report nothing",
                path.display()
            );
            return Ok(None);
        }
    };
    let dir = Path::new(&startup.paths.state).join("shell-integration");
    match install_shell_integration(&dir, startup.uid) {
        Ok(()) => Ok(Some(Integration {
            hook: hook.to_owned(),
            dir: dir.to_string_lossy().into_owned(),
        })),
        Err(err) => {
            tracing::warn!("shells.retype_last_command is on, but shells report nothing: {err}");
            Ok(None)
        }
    }
}

/// The person's skills, as the layer that reads them gives them, linked in the daemon's own folder.
fn given_skills(startup: &Startup) -> Result<GivenSkills, Refused> {
    let now = layer::skills(startup.layers, Path::new(&startup.paths.config));
    let now = now.map_err(Refused::Said)?;
    let folder = Path::new(&startup.paths.state).join("skills");
    Ok(now.map_or_else(GivenSkills::default, |now| {
        GivenSkills::new(now, folder, startup.uid)
    }))
}

/// The shells over `runner`'s terminals, with this machine's environment registered, the shells
/// kept from before reconciled with what runs, what the budget says of those still open, and the
/// events told from before any of it. A wait on a restarted shell's prompt ends at `stop`. The
/// agents beside them are told what `shared` tells and keep their hooks in `shared`'s, which the
/// routes serve.
async fn shells(
    startup: &Startup,
    store: &Writer,
    runner: Runner,
    tracker: &TaskTracker,
    stop: &CancellationToken,
    shared: &Shared,
) -> Result<Running, Refused> {
    let events = runner.terminals.events();
    store
        .run(|store| {
            store.write(|w| -> Result<(), AppendError> { w.local_environment().map(drop) })
        })
        .await
        .map_err(|err| Refused::Said(format!("bazhen can't start its store: {err}")))?
        .map_err(|err| Refused::Said(format!("bazhen can't register this machine: {err}")))?;
    let no_hook = runner.no_hook.as_ref().unwrap_or(&NoHook::Unbuilt);
    let hook = runner.hook.as_deref().ok_or(no_hook);
    let integration = shell_integration(startup, store, hook).await?;
    let budget = Arc::clone(&runner.budget);
    let run = Path::new(&startup.paths.run);
    let turns = Arc::<crate::turns::Turns>::default();
    let (handing, handed) = tokio::sync::mpsc::unbounded_channel();
    let agents = Arc::new(Agents::new(AgentsDeps {
        store: store.clone(),
        terminals: Arc::clone(&runner.terminals),
        budget: Arc::clone(&runner.budget),
        home: startup.home.clone(),
        socket: startup.paths.socket.clone(),
        tracker: tracker.clone(),
        told: shared.told.clone(),
        also_told: layer::also_told(store, startup.layers).map_err(Refused::Said)?,
        skills: given_skills(startup)?,
        folders: shared.folders.clone(),
        places: layer::places(store, startup.layers).map_err(Refused::Said)?,
        harnesses: Arc::new(runner.harnesses),
        run: Arc::clone(&runner.commands),
        worktrees: Worktrees::new(&runner.commands.env(), &startup.paths),
        live: runner.live,
        no_hook: runner.no_hook.clone(),
        tokens: AgentTokens::new(run.join("agents"), startup.uid, store.clone()),
        prompts: daemon_prompts(run, startup.uid),
        login_shell: startup.settings.config.login_shell.clone(),
        turns: Arc::clone(&turns),
        hooks: Arc::clone(&shared.hooks),
        handing,
        on_close: crate::layer::on_closes(store, startup.layers).map_err(Refused::Said)?,
    }));
    let shells = Shells::new(ShellsDeps {
        reports_waiting: accept::SOCKET_MAX,
        turns,
        store: store.clone(),
        terminals: runner.terminals,
        budget: runner.budget,
        home: startup.home.clone(),
        shell: runner.shell,
        socket: startup.paths.socket.clone(),
        tracker: tracker.clone(),
        stop: stop.clone(),
        integration,
    })
    .nudging(shared.hooks.approvals.nudge.clone());
    if let Err(err) = shells.reconcile().await {
        return Err(unread_shells(startup, store, &err).await);
    }
    agents
        .reconcile()
        .await
        .map_err(|err| Refused::Said(format!("bazhen can't read or write its agents: {err}")))?;
    // Before any mail is handed over: an agent running now may have moved while the daemon was
    // down, so its mail waits until its title is read.
    if let Err(why) = crate::channels::follow::booted(store, &agents, &shared.hooks).await {
        tracing::warn!("bazhen: the running agents' titles won't be read at start: {why}");
    }
    if let Err(err) = shells.sweep_restarts().await {
        tracing::warn!(
            "bazhen: terminals on holders this build can't fully serve weren't read: {err}"
        );
    }
    shells.settle_orphans().await;
    shared
        .hooks
        .restarted(store, agents.harnesses())
        .await
        .map_err(|err| {
            Refused::Said(format!(
                "bazhen can't mark the agents it started under: {err}"
            ))
        })?;
    let open = store
        .run(|store| store.reads().open_terminals())
        .await
        .map_err(|err| Refused::Said(format!("bazhen can't start its store: {err}")))?
        .map_err(|err| Refused::Said(format!("bazhen can't read its terminals: {err}")))?;
    for warning in budget.startup_warnings(open) {
        tracing::warn!("bazhen: {warning}");
    }
    Ok(Running {
        watched: Watched {
            shells: Arc::new(shells),
            agents,
            titles: Arc::clone(&shared.hooks.titles),
            events,
        },
        doctor: runner.doctor,
        commands: runner.commands,
        handed,
    })
}

/// What runs on the daemon's terminals, as its start sets it up.
struct Running {
    watched: Watched,
    doctor: Settled,
    /// What runs the harnesses' own commands.
    commands: Arc<Commands>,
    /// What the agents' writes hand over for delivery, which the daemon drains once it serves.
    handed: tokio::sync::mpsc::UnboundedReceiver<crate::mail::Queued>,
}

/// How often the running shells' foregrounds, and what their holders speak, are read again, as
/// the TypeScript daemon's server watch ticked.
const TICK: Duration = Duration::from_secs(5);

/// Why the start can't read the shells kept from before, naming the one it can't, as one bad row
/// keeps the daemon from starting.
async fn unread_shells(startup: &Startup, store: &Writer, err: &ShellError) -> Refused {
    let named = store
        .run(|store| store.reads().unreadable_shell())
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
    let db = PathBuf::from(&startup.paths.data).join("bazhen.db");
    Refused::Said(match named {
        Some(id) => format!(
            "bazhen can't read shell {id} kept from before: {err}; start the bazhen build that wrote it, or move {} aside to start without anything it keeps",
            db.display()
        ),
        None => format!("bazhen can't read or write its shells: {err}"),
    })
}

/// What the runtime runs, and what it tells of its terminals, as `follow` watches them.
struct Watched {
    shells: Arc<Shells>,
    agents: Arc<Agents>,
    titles: Arc<crate::titles::Titles>,
    events: Box<dyn Events>,
}

/// Runs the shells' tick every `tick`, and follows what the runtime tells of its terminals, until
/// `stop`: each event goes to the shells and to the agents, each on `tracker`, and each takes only
/// its own terminals' events; a title goes to the starts watching titles.
async fn follow(
    Watched {
        shells,
        agents,
        titles,
        mut events,
    }: Watched,
    tick: Duration,
    tracker: TaskTracker,
    stop: CancellationToken,
) {
    tracker.spawn(every_tick(Arc::clone(&shells), tick, stop.clone()));
    tracker.spawn(agents_tick(Arc::clone(&agents), tick, stop.clone()));
    while let Some(Some(event)) = stop.run_until_cancelled(events.next()).await {
        match event {
            Event::Title(terminal) => titles.told(&terminal),
            Event::TitlesMissed => titles.missed(),
            event => {
                agents.heard(event.clone(), &tracker);
                shells.heard(event, &tracker, &stop);
            }
        }
    }
}

/// Runs the agents' watch every `every`, until `stop`, on a task of its own, so a slow holder of
/// the shells' doesn't hold up the agents', nor theirs the shells'. Each agent's settle is whole
/// on its own: one a stop cuts short is tried again by the next start.
async fn agents_tick(agents: Arc<Agents>, every: Duration, stop: CancellationToken) {
    while stop
        .run_until_cancelled(tokio::time::sleep(every))
        .await
        .is_some()
    {
        if stop.run_until_cancelled(agents.tick()).await.is_none() {
            return;
        }
    }
}

/// Tries again the shells the start's reconcile couldn't settle, closes those left linked to an
/// agent that ended and, when one may be left or once a minute, the holders still running shells
/// that ended, then reads the running
/// shells' foregrounds, and which terminals need a restart, `every` so often, until `stop`, which ends a
/// tick midway: each of its writes to the store is whole on its own. A stop amid a retry's close
/// or unlink may leave the shell closing, or still naming its agent where it runs; the next
/// start's reconcile settles it. A restart read that fails is said once until one reads again.
async fn every_tick(shells: Arc<Shells>, every: Duration, stop: CancellationToken) {
    let mut fault = None;
    while stop
        .run_until_cancelled(tokio::time::sleep(every))
        .await
        .is_some()
    {
        let swept = stop
            .run_until_cancelled(async {
                shells.reconcile_again().await;
                shells.settle_orphans().await;
                shells.close_strays_on_tick().await;
                shells.refresh_foregrounds().await;
                shells.sweep_restarts().await
            })
            .await;
        match swept {
            None => return,
            Some(Ok(())) => fault = None,
            Some(Err(err)) => {
                if fault.as_ref() != Some(&err) {
                    tracing::warn!(
                        "bazhen: terminals on holders this build can't fully serve weren't read: {err}"
                    );
                }
                fault = Some(err);
            }
        }
    }
}

/// The start-up lines on whom the daemon admits, and what page it serves them.
fn say_whom_it_serves(startup: &Startup, web: Option<(&Path, &State)>) {
    if let Some(from) = startup.external_origins_from {
        tracing::info!(
            "bazhen: admitting external origins from {from}: {}",
            startup.external_origins.join(", ")
        );
    }
    match web {
        Some((bundle, State::Served)) => {
            tracing::info!("bazhen: serving the web app from {}", bundle.display());
        }
        Some((bundle, State::Unbuilt)) => tracing::info!(
            "bazhen: the web app isn't built ({}); `make build` builds it, serving only the API until then",
            bundle.display()
        ),
        Some((bundle, State::Refused(why))) => tracing::warn!(
            "bazhen: not serving the web app from {}: {why}; serving only the API until then",
            bundle.display()
        ),
        Some((_, State::Broken(what))) => tracing::warn!(
            "bazhen: serving only the API: {}",
            bazhen_client::layout::broken(what, bazhen_client::layout::Reader::Person)
        ),
        None => {}
    }
}

/// `shared`, serving the shells and agents on `runner`'s terminals and their views' streams, all on
/// `tracker` until `stop`; what is watched of them; and what runs their harnesses' commands. The
/// mail the agents' writes hand over is drained from here, before the listeners bind; mail a write
/// queued before the drain started waits on the channel.
async fn run_on(
    startup: &Startup,
    store: &Writer,
    mut runner: Runner,
    tracker: &TaskTracker,
    stop: &CancellationToken,
    shared: Shared,
) -> Result<(Shared, Watched, Arc<Commands>), Refused> {
    let live = runner.live.clone();
    // Before anything the start writes, so what it opens is told.
    if let Some(notifier) = runner.notifier.take() {
        let on = crate::notify::start(
            Arc::new(notifier),
            store,
            Arc::clone(&shared.presence),
            live.clone(),
            tracker,
            stop.clone(),
        )
        .await;
        // Off when the log can't be read for it, whatever was asked and found.
        runner.doctor.notifications.desktop &= on;
    }
    let streaming = runner.streams.clone();
    Step::Terminals.begins();
    let Running {
        watched,
        doctor,
        commands,
        handed,
    } = shells(startup, store, runner, tracker, stop, &shared).await?;
    let bundle = doctor.bundle.clone();
    let mut shared = shared
        .with_shells(Arc::clone(&watched.shells), doctor)
        .with_agents(Arc::clone(&watched.agents))
        .with_runs(crate::doctor::Runs::new(
            Arc::clone(&commands) as Arc<dyn bazhen_harness::RunPort>
        ))
        .with_web(bundle)
        .with_applier(crate::in_force::Applier {
            live: live.clone(),
            inputs: startup.inputs.clone(),
            env: startup.env,
            started: startup.settings.clone(),
            harnesses: Arc::clone(watched.agents.harnesses_shared()),
            applying: std::sync::Mutex::default(),
            pending: std::sync::Mutex::default(),
        })
        .with_own_approver(crate::approver::Own::new(
            Path::new(&startup.home),
            Path::new(&startup.paths.config),
            Path::new(&startup.paths.state).join("empty"),
            live,
            Arc::clone(&commands),
        ));
    // Where a file can't be opened without following a link, none is served, and `brought` gives
    // no agent a folder.
    match bazhen_fs_trust::beneath_supported() {
        Ok(()) => {
            shared = shared.with_files(crate::files::Tree::new(
                PathBuf::from(&startup.paths.notebook),
                startup.uid,
                startup.writers,
            ));
        }
        Err(err) => tracing::warn!(
            "bazhen: files: none is served and no agent gets a folder, as this system can't open \
             one without following a link: {err}"
        ),
    }
    shared.streams =
        crate::stream_route::Streams::on_holders(store, streaming, &watched.shells, tracker, stop);
    // A harness that takes mail by push runs a command of its own to hand it over.
    shared.push = Some(crate::mail::PushTo(
        Arc::clone(&commands) as Arc<dyn bazhen_harness::RunPort>
    ));
    tracker.spawn(crate::mail::hand_over(
        shared.for_agents.clone(),
        handed,
        stop.clone(),
    ));
    Ok((shared, watched, commands))
}

/// The layers' routes, joined and checked to join the core's, and the kinds of wait they serve,
/// before anything starts, and the agents their handles launch through, which the daemon
/// sets once it runs them.
fn layered(startup: &Startup, store: &Writer) -> Result<Layered, Refused> {
    let [config, served] = [&startup.paths.config, &startup.paths.notebook].map(Path::new);
    brought(startup.layers, store, config, served)
}

/// What `layers` bring the daemon over `store`, their configuration under `config` and the files it
/// serves under `served`, or why it won't start: what a start does with them once its store is open.
pub(crate) fn brought(
    layers: &[Layer],
    store: &Writer,
    config: &Path,
    served: &Path,
) -> Result<Layered, Refused> {
    let agents = Launcher::default();
    let refused = |clash: String| Refused::Said(format!("bazhen won't start: {clash}"));
    let (routes, open) = layer::routes(store, layers, &agents, config).map_err(refused)?;
    let waits = layer::wait_kinds(store, layers).map_err(refused)?;
    let told = layer::told(layers, config)
        .map_err(refused)?
        .unwrap_or_else(layer::Told::nothing);
    let mail = layer::mail(layers, config)
        .map_err(refused)?
        .unwrap_or_else(crate::mail::unworded);
    let reminds = layer::reminds(layers, config)
        .map_err(refused)?
        .unwrap_or_else(layer::Reminds::nothing);
    layer::places(store, layers).map_err(refused)?;
    layer::plugin_parts(layers).map_err(refused)?;
    layer::also_told(store, layers).map_err(refused)?;
    layer::skills(layers, config).map_err(refused)?;
    let folders = layer::folders(
        layers,
        served,
        config,
        bazhen_fs_trust::beneath_supported().is_ok(),
    )
    .map_err(refused)?;
    let views = crate::views::Views::of(store, layers).map_err(refused)?;
    let words = (told, mail, reminds, folders);
    Ok((routes, open, agents, (waits, views), words))
}

/// What the layers bring the daemon's listeners: their routes and those an agent may call, the
/// agents they launch through, the kinds of wait and the views they serve, and what they give agents.
type Layered = (Routes, layer::AgentOpen, Launcher, Served, Words);

/// What an agent is told, what words agents' mail to each other, what an agent is reminded of, and
/// the folder it may use beyond its own.
type Words = (layer::Told, layer::WordMail, layer::Reminds, layer::Folders);

/// The kinds of wait the layers serve, and the views, the core's with theirs.
type Served = (layer::WaitKinds, crate::views::Views);

/// What every route of the daemon shares, with what the layers bring it: the routes an agent may
/// call, the kinds of wait and the views they serve, and the words they give.
fn shared(
    startup: &Startup,
    serving: &Serving,
    store: &Writer,
    stop: &Stop,
    (open, (waits, views), (told, mail, reminds, folders)): (layer::AgentOpen, Served, Words),
    live: Live,
) -> Shared {
    let paths = &startup.paths;
    let updates = crate::updates::Updates::by(startup.this.clone())
        .at(Path::new(&paths.socket), Path::new(&paths.state));
    Shared::new(
        bazhen_protocol::id::protocol_id(),
        stop.clone(),
        store.clone(),
    )
    .with_version(&startup.version)
    .with_external_origins(startup.external_origins.clone())
    .with_told(told)
    .with_folders(folders)
    .with_mail(mail)
    .with_reminders(crate::reminders::Reminders::new(live.clone(), reminds))
    .with_keys(crate::keys::Keys::new(
        live.clone(),
        Some(PathBuf::from(&startup.paths.config)),
    ))
    .with_live(live)
    .with_updates(updates)
    .with_started(startup.started.clone())
    .with_waits(serving.socket.connections, serving.http.connections)
    .with_layer_waits(waits)
    .with_views(views)
    .with_agent_open(open)
}

/// The settings in force in a daemon that runs no terminals, so starts nothing through a launcher.
fn without_terminals(startup: &Startup) -> Live {
    Live::new(InForce::of(
        &startup.settings.config,
        startup.settings.config_file.found,
        crate::launchers::Launchers::default(),
    ))
}

/// Serves the socket and loopback HTTP, on `http`, with the layers' `layered` routes, until a stop,
/// then drains them, and says why it stopped. With `runner`, it runs shells on its terminals, and
/// ends the runtime's watches at the drain, and the layers launch agents on them.
async fn listen(
    startup: &Startup,
    serving: Serving,
    store: Writer,
    (layered, open, launcher, waits, words): Layered,
    runner: Option<Runner>,
    http: TcpListener,
) -> Result<(Reason, Deadline), Refused> {
    let stop = Stop::default();
    let hurry = CancellationToken::new();
    let hearing = TaskTracker::new();
    hear_signals(&hearing, &stop, &hurry)?;
    let on_items = layer::on_items(&store, startup.layers).map_err(Refused::Said)?;
    let live = runner
        .as_ref()
        .map_or_else(|| without_terminals(startup), |runner| runner.live.clone());
    let rules: bazhen_folders::KeptBy = Arc::new(live.clone().keeping());
    let (told, mail, reminds, folders) = words;
    let folders = folders.kept_by(Arc::clone(&rules));
    let skips = folders.skips();
    let brought = (open, waits, (told, mail, reminds, folders));
    let mut shared =
        shared(startup, &serving, &store, &stop, brought, live).with_on_items(on_items);
    if let Ok(address) = http.local_addr() {
        shared = shared.with_page(address);
    }
    // Made before the shells, whose commands run on it, so the drain waits for them as well.
    let tracker = TaskTracker::new();
    let (mut watching, mut commands) = (None, None);
    if let Some(mut runner) = runner {
        runner.doctor.socket = Some(serving.socket_doctor());
        let (served, watched, runs) =
            run_on(startup, &store, runner, &tracker, stop.token(), shared).await?;
        shared = served;
        (watching, commands) = (Some(watched), Some(runs));
    }
    Step::Agents.begins();
    let shared = shared
        .clone()
        .with_plugins(plugins(startup, &shared, commands.as_ref())?);
    let_go(&shared, &tracker, startup, commands.as_ref()).await;
    start_layers(startup, &shared, &launcher, stop.token(), &tracker).await?;
    let allow = admitted(startup);
    let url = format!("http://{}:{}", port::LOOPBACK, startup.port);
    let web = web_state(&shared).await;
    say_whom_it_serves(
        startup,
        web.as_ref().map(|(bundle, state)| (bundle.place(), state)),
    );
    tracing::info!(
        "bazhen daemon listening on {url} (data: {})",
        startup.paths.data
    );
    let path = PathBuf::from(&startup.paths.socket);
    let (socket, made) = bind_socket(&path)?;

    let token = stop.token();
    let retiring = token.clone();
    let ending = watching.as_ref().map(|watched| Arc::clone(&watched.shells));
    let streams = shared.streams.clone();
    if let Some(watched) = watching {
        tracker.spawn(follow(
            watched,
            serving.tick,
            tracker.clone(),
            token.clone(),
        ));
    }
    tracker.spawn(crate::views::follow(shared.clone(), token.clone()));
    tracker.spawn(crate::paired::close_lapsed_every_minute(
        shared.clone(),
        token.clone(),
    ));
    tracker.spawn(crate::keep::every_minute(
        token.clone(),
        PathBuf::from(&startup.paths.notebook),
        move || rules(),
        skips,
    ));
    follow_plugins(&shared, &tracker);
    tracker.spawn(retention::every_hour(token.clone(), move || {
        let (store, stop) = (store.clone(), retiring.clone());
        async move { retention::prune(&store, jiff::Timestamp::now(), &stop).await }
    }));
    tracker.spawn(serve_on(
        http,
        routes::http_router_with(&shared, allow, layered.both.clone()),
        serving.http,
        token.clone(),
        tracker.clone(),
        || {},
    ));
    tracker.spawn(serve_on(
        socket,
        routes::socket_router_with(shared, layered),
        serving.socket,
        token.clone(),
        tracker.clone(),
        move || forget_socket(&path, made),
    ));
    tracker.close();
    token.cancelled().await;
    let deadline = Deadline::within(serving.drain, hurry.clone());
    stopping::Step::Connections.begins();
    drain(&tracker, deadline.left(), &hurry).await;
    stopping::Step::Terminals.begins();
    end_terminals(streams, ending, &deadline, &hurry).await;
    Ok((stop.reason().unwrap_or(Reason::Requested), deadline))
}

/// The web UI it serves, if any, and whether that is built.
async fn web_state(shared: &Shared) -> Option<(Arc<crate::web::Bundle>, State)> {
    let bundle = shared.web.clone()?;
    let read = Arc::clone(&bundle);
    let state = tokio::task::spawn_blocking(move || read.state()).await;
    Some((bundle, state.unwrap_or(State::Unbuilt)))
}

/// The plugins, whose runs are given few of the variables that `commands` captured.
fn plugins(
    startup: &Startup,
    shared: &Shared,
    commands: Option<&Arc<Commands>>,
) -> Result<Plugins, Refused> {
    Ok(Plugins::new(crate::plugins::World {
        dir: Path::new(&startup.paths.config).join(crate::plugins::FOLDER),
        home: PathBuf::from(&startup.home),
        live: shared.live.clone(),
        parts: layer::plugin_parts(startup.layers).map_err(Refused::Said)?,
        placing: Some(
            layer::placing(
                &shared.store,
                startup.layers,
                Path::new(&startup.paths.notebook),
            )
            .map_err(Refused::Said)?,
        ),
        folder: Path::new(&startup.paths.data).join("plugins"),
        uid: startup.uid,
        env: commands.map_or_else(crate::env::Env::new, |commands| commands.env()),
        socket: startup.paths.socket.clone(),
        nudge: shared.hooks.approvals.nudge.clone(),
    }))
}

/// Has the plugins' folders read beside the daemon, until it stops.
fn follow_plugins(shared: &Shared, tracker: &TaskTracker) {
    let (plugins, store) = (Arc::clone(&shared.plugins), shared.store.clone());
    let (reads, looks, finds) = (store.clone(), Arc::clone(&plugins), Arc::clone(&plugins));
    tracker.spawn(crate::plugins::follow(
        plugins,
        move || looks.stored(&reads),
        move |decided| finds.find(decided),
        async move |unfit| Plugins::tell(&store, unfit).await,
        shared.stop.token().clone(),
    ));
}

/// Runs each layer's hook at start, then starts the layers' own work, which launches agents through
/// `launcher` and ends with `token`.
async fn start_layers(
    startup: &Startup,
    shared: &Shared,
    launcher: &Launcher,
    token: &CancellationToken,
    tracker: &TaskTracker,
) -> Result<(), Refused> {
    let refused = |why: String| Refused::Said(format!("bazhen won't start: {why}"));
    let (store, layers, ran) = (&shared.store, startup.layers, shared.agents.as_ref());
    Step::Layers.begins();
    layer::at_start(store, layers, ran).await.map_err(refused)?;
    let own = (&shared.plugins, &shared.presence);
    layer::start(store, layers, launcher, ran, own, token, tracker).map_err(refused)
}

/// Lets go of what the daemon before this one held, which went with its sockets, then times each
/// start that waits on its harness, those it left waiting on from their own starts. Only then,
/// with `commands` where agents are served, does it hear each harness's server, so nothing it
/// asks again is closed as abandoned, nor a message it says was taken queued again. Last, it
/// pushes the mail the daemon before it left queued, that in flight it queued again among it, to
/// each agent whose harness takes mail by push; one starting, ended or closing keeps it queued.
async fn let_go(
    shared: &Shared,
    tracker: &TaskTracker,
    startup: &Startup,
    commands: Option<&Arc<Commands>>,
) {
    let store = &shared.store;
    crate::hooks::mailbox::requeue_in_flight(store).await;
    crate::attention::close_abandoned(store).await;
    tracker.spawn(crate::readiness::follow(
        shared.for_agents.clone(),
        crate::readiness::StoreSource::new(store.clone()),
        Duration::from_millis(startup.settings.config.start_deadline_ms),
        shared.stop.token().clone(),
    ));
    tracker.spawn(crate::titles::follow(
        shared.for_agents.clone(),
        shared.stop.token().clone(),
    ));
    tracker.spawn(crate::updates::watch(
        shared.clone(),
        shared.stop.token().clone(),
    ));
    if let Some(commands) = commands {
        crate::channels::start(shared, commands, tracker, shared.stop.token());
        let (doctor, started) = (shared.doctor.clone(), commands.env());
        let env = move || {
            let settled = doctor.as_ref();
            settled.map_or_else(|| started.clone(), |settled| settled.current.agents())
        };
        tracker.spawn(crate::updates::follow(
            shared.clone(),
            Arc::clone(commands),
            shared.stop.token().clone(),
        ));
        tracker.spawn(crate::lends::follow(shared.for_agents.clone()));
        let (views, presence) = (Arc::clone(&shared.views), Arc::clone(&shared.presence));
        tracker.spawn(crate::away::follow(
            shared.for_away.clone(),
            Arc::new(env),
            Arc::new(move |now| views.is_open(COMPUTERS) && presence.seen(now)),
            shared.stop.token().clone(),
        ));
    }
    crate::mail::resume_queued(shared).await;
}

/// Closes the terminals' streams, a parked one without waiting out its linger, then the runtime's
/// watches of them and its connections, each for no longer than `deadline` leaves it. Holders run on.
/// A hurry cuts short only the wait for the hub's work: every stream is closed all the same.
async fn end_terminals(
    streams: Option<crate::stream_route::Streams>,
    shells: Option<Arc<Shells>>,
    deadline: &Deadline,
    hurry: &CancellationToken,
) {
    if let Some(streams) = streams {
        streams.close();
        hurry
            .run_until_cancelled(streams.wait(deadline.left()))
            .await;
    }
    if let Some(shells) = shells {
        let _ = tokio::time::timeout(deadline.left(), shells.terminals().shutdown()).await;
    }
}

/// Waits for the listeners' connections to end, for no longer than `within`, and no longer at all
/// once `hurry` is cancelled. A connection that won't finish is left to the exit.
async fn drain(tracker: &TaskTracker, within: Duration, hurry: &CancellationToken) {
    let _ = tokio::time::timeout(within, hurry.run_until_cancelled(tracker.wait())).await;
}

/// The socket file a daemon made, as its device and inode.
type Made = (u64, u64);

/// The socket, made afresh and readable and writable by this user only, and the file it made.
fn bind_socket(path: &Path) -> Result<(UnixListener, Made), Refused> {
    let refused = |err: std::io::Error| {
        Refused::Said(format!("bazhen can't listen on {}: {err}", path.display()))
    };
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(refused(err)),
        _ => {}
    }
    let listener = UnixListener::bind(path).map_err(refused)?;
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))
        .map_err(refused)?;
    let file = std::fs::symlink_metadata(path).map_err(refused)?;
    Ok((listener, (file.dev(), file.ino())))
}

/// Removes the socket file while the daemon still listens on it, as Node's close does, so it
/// doesn't outlive the daemon; but only the one it made, not one a daemon started since has. The
/// open listener holds the file's inode, so no other file at `path` can have the one it made.
fn forget_socket(path: &Path, made: Made) {
    let ours = std::fs::symlink_metadata(path).is_ok_and(|file| (file.dev(), file.ino()) == made);
    if ours && let Err(err) = std::fs::remove_file(path) {
        tracing::warn!("bazhen: can't remove {}: {err}", path.display());
    }
}

/// SIGTERM and SIGINT stop the daemon, each said as the reason.
fn hear_signals(
    hearing: &TaskTracker,
    stop: &Stop,
    hurry: &CancellationToken,
) -> Result<(), Refused> {
    for (kind, reason) in [
        (SignalKind::terminate(), Reason::Sigterm),
        (SignalKind::interrupt(), Reason::Sigint),
    ] {
        let mut received = signal(kind).map_err(|err| {
            Refused::Said(format!("bazhen can't hear {}: {err}", reason.as_str()))
        })?;
        let (stop, hurry) = (stop.clone(), hurry.clone());
        hearing.spawn(async move {
            while received.recv().await.is_some() {
                heard(&stop, &hurry, reason);
            }
        });
    }
    Ok(())
}

/// A signal: the stop, or, heard once there is one, the end of its drain, since the TypeScript
/// daemon exited at once on each.
fn heard(stop: &Stop, hurry: &CancellationToken, reason: Reason) {
    if stop.token().is_cancelled() {
        hurry.cancel();
    } else {
        stop.now(reason);
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use crate::testing::agents::Asked as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Instant;

    use futures_util::FutureExt as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    use super::*;
    use crate::testing::fake::Acts as _;
    use crate::testing::shells::Asked as _;
    use crate::testing::{TempDir, runtime};

    /// The locks and the store a start has once it has its port.
    fn prepare(
        startup: &Startup,
        wait: Duration,
    ) -> Result<(Locks, (Writer, writer::Thread)), Refused> {
        let locks = hold(&startup.paths, startup.uid, wait)?;
        Ok((locks, open(startup)?))
    }

    async fn bind_http(startup: &Startup) -> TcpListener {
        TcpListener::bind((port::LOOPBACK, startup.port))
            .await
            .unwrap()
    }

    /// `listen` on a listener as `run` takes one first.
    async fn bound_listen(
        startup: &Startup,
        serving: Serving,
        store: Writer,
        runner: Option<Runner>,
    ) -> Result<(Reason, Deadline), Refused> {
        let layered = layered(startup, &store)?;
        listen(
            startup,
            serving,
            store,
            layered,
            runner,
            bind_http(startup).await,
        )
        .await
    }

    /// An agent's process that exits while no view watches its terminal is recorded exited, as
    /// the runtime tells it, while the shells take only their own terminals' events.
    #[test]
    fn hands_an_agents_exit_no_view_heard_to_the_agents() {
        use crate::terminals::Terminals as _;
        let f = crate::testing::agents::setup_with(crate::testing::agents::Setup::default());
        let agent = runtime()
            .block_on(f.launch(crate::testing::agents::request("k-1")))
            .unwrap()
            .agent_id;
        let terminal = f.terminal_of(agent.as_str());
        let tracker = TaskTracker::new();
        let stop = CancellationToken::new();
        let state = |f: &crate::testing::agents::Fixture| {
            f.store
                .reader()
                .unwrap()
                .reads()
                .agent_state(agent.as_str())
                .unwrap()
        };
        let seen = runtime().block_on(async {
            tracker.spawn(follow(
                Watched {
                    shells: f.shells(),
                    agents: Arc::clone(&f.agents),
                    titles: Arc::default(),
                    events: f.fake().events(),
                },
                Duration::from_secs(3600),
                tracker.clone(),
                stop.clone(),
            ));
            tokio::task::yield_now().await;
            f.fake().exit(&terminal);
            let deadline = Instant::now() + Duration::from_secs(5);
            while state(&f).as_deref() != Some("exited") && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.cancel();
            tracker.close();
            tracker.wait().await;
            state(&f)
        });
        assert_eq!(seen.as_deref(), Some("exited"));
    }

    fn startup(home: &Path) -> Startup {
        let at = |name: &str| home.join(name).to_string_lossy().into_owned();
        let paths = Paths {
            config: at("config"),
            data: at("data"),
            notebook: at("notebook"),
            state: at("state"),
            cache: at("cache"),
            worktrees: at("worktrees"),
            run: at("run"),
            socket: at("run/bazhen.sock"),
        };
        Startup {
            version: "0.1.0-dev+abc".to_owned(),
            paths: paths.clone(),
            settings: Settings {
                paths,
                config: crate::config::resolve_config(
                    &crate::config::FileConfig::default(),
                    &|_| None,
                )
                .unwrap(),
                config_file: crate::config::ConfigFile {
                    path: at("config/config.toml"),
                    found: false,
                },
                unnamed_port: 0,
            },
            inputs: bazhen_client::paths::Inputs::default(),
            env: |_| None,
            home: at("home"),
            uid: rustix::process::getuid().as_raw(),
            writers: bazhen_fs_trust::Writers::Owner,
            port: 0,
            external_origins: Vec::new(),
            external_origins_from: None,
            layers: &[],
            this: None,
            started: crate::started::started(None, |_| None),
            installed: None,
        }
    }

    #[test]
    fn lets_the_pages_of_the_dev_server_the_config_names_act_and_no_others() {
        let env = |name: &str| (name == "BAZHEN_WEB_PORT").then(|| "7901".to_owned());
        let mut configured = startup(Path::new("/nowhere"));
        configured.port = 7900;
        configured.settings.config =
            crate::config::resolve_config(&crate::config::FileConfig::default(), &env).unwrap();
        let acting = |origin: &str| {
            guard::refusal(
                &admitted(&configured),
                guard::Arrival {
                    host: Some("127.0.0.1:7900"),
                    origin: Some(origin),
                    acting: true,
                    wants: guard::Wants::Api,
                },
            )
        };
        assert_eq!(
            [
                acting("http://127.0.0.1:7900"),
                acting("http://127.0.0.1:7901"),
                acting("http://localhost:7901"),
                acting("http://127.0.0.1:7902"),
            ],
            [None, None, None, Some(guard::Refusal::OriginNotAllowed)]
        );
    }

    const QUICK: Serving = Serving {
        http: accept::HTTP,
        socket: accept::SOCKET,
        // As much as leaves the socket the connections it serves here.
        open_files: Some(640),
        drain: Duration::from_millis(400),
        tick: TICK,
    };

    #[test]
    fn tells_doctor_the_connections_its_open_file_limit_leaves_the_socket_down_to_the_floor() {
        let told = |soft| {
            let SocketConnections {
                serves,
                most,
                open_files,
            } = Serving::with(soft).socket_doctor();
            (serves, most, open_files)
        };
        assert_eq!(
            [
                told(None),
                told(Some(4096)),
                told(Some(514)),
                told(Some(512)),
                told(Some(300)),
            ],
            [
                (1024, 1024, None),
                (1024, 1024, Some(4096)),
                (65, 1024, Some(514)),
                (64, 1024, Some(512)),
                (64, 1024, Some(300)),
            ]
        );
    }

    /// A connection to the daemon on `socket`, once it is listening.
    async fn connect(socket: &Path) -> UnixStream {
        let started = Instant::now();
        loop {
            match UnixStream::connect(socket).await {
                Ok(stream) => return stream,
                Err(err) if started.elapsed() > Duration::from_secs(5) => panic!("{err}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    }

    /// What the daemon on `socket` answers `request`, once it is listening.
    async fn ask(socket: &Path, request: &[u8]) -> String {
        let mut stream = connect(socket).await;
        stream.write_all(request).await.unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await.unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    const STOP: &[u8] =
        b"POST /v1/daemon/stop HTTP/1.1\r\nhost: x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

    /// The desktop window finds the page this way, whatever the port.
    #[test]
    fn says_over_its_socket_where_its_page_is() {
        let home = TempDir::new("page");
        let startup = startup(home.path());
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        runtime().block_on(async {
            let http = bind_http(&startup).await;
            let page = format!("\"page\":\"http://{}\"", http.local_addr().unwrap());
            let tracker = TaskTracker::new();
            let serving = tracker.spawn(async move {
                let layered = layered(&startup, &store)?;
                listen(&startup, QUICK, store, layered, None, http).await
            });
            let health = b"GET /v1/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
            let answer = ask(&socket, health).await;
            assert!(answer.contains(&page), "{page} isn't in {answer}");
            ask(&socket, STOP).await;
            serving.await.unwrap().unwrap();
        });
        writer.finish();
    }

    #[test]
    fn a_stop_logs_each_step_as_it_begins() {
        let home = TempDir::new("stop-steps");
        let startup = startup(home.path());
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let log = crate::testing::Said::default();
        let _logging = log.logging();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, None).await });
            ask(&socket, STOP).await;
            serving.await.unwrap().unwrap();
        });
        end(runtime, writer, QUICK.drain);
        let log = log.text();
        let steps = log.lines().filter_map(|line| {
            let (_, step) = line.split_once("bazhen: stopping: ")?;
            Some(step)
        });
        assert_eq!(
            steps.collect::<Vec<_>>(),
            [
                "waiting for its connections",
                "letting go of its terminals",
                "ending its work",
                "closing its store",
            ],
            "{log}"
        );
    }

    #[test]
    fn a_stop_gives_its_later_steps_only_what_its_connections_left_of_its_time() {
        let home = TempDir::new("stop-deadline");
        let startup = startup(home.path());
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let left = runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, None).await });
            // Still sending its request, so the drain takes all of the time.
            let mut held = connect(&socket).await;
            held.write_all(b"GET /v1/health HTTP/1.1\r\n")
                .await
                .unwrap();
            ask(&socket, STOP).await;
            let (_, deadline) = serving.await.unwrap().unwrap();
            deadline.left()
        });
        writer.finish();
        assert_eq!(left, stopping::LEAST);
    }

    #[test]
    fn a_stop_ends_with_work_still_under_way_once_its_time_is_up_and_says_so() {
        let home = TempDir::new("stop-under-way");
        let startup = startup(home.path());
        let (_lock, (_, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let log = crate::testing::Said::default();
        let _logging = log.logging();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (begun, begins) = std::sync::mpsc::channel();
        let work = runtime.spawn_blocking(move || {
            begun.send(()).unwrap();
            // Longer than the store takes to close, also on a busy disk.
            std::thread::sleep(Duration::from_secs(6));
        });
        begins.recv().unwrap();
        end(runtime, writer, Duration::from_millis(100));
        assert!(!work.is_finished());
        assert_eq!(
            log.times("work that is still under way"),
            1,
            "{}",
            log.text()
        );
    }

    /// Set to its home in the process of a daemon whose stop some work outlasts.
    const OUTLASTED: &str = "BAZHEN_TEST_OUTLASTED_STOP";

    /// A daemon that stops on `home` and is slow to exit, while its work goes on writing to the data
    /// folder, and notes there that the store refuses it.
    fn stop_outlasted(home: &Path) {
        let startup = startup(home);
        let data = PathBuf::from(&startup.paths.data);
        let locks = hold(&startup.paths, startup.uid, QUICK.drain).unwrap();
        under(locks, || {
            let (store, writer) = open(&startup).unwrap();
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let (begun, begins) = std::sync::mpsc::channel();
            runtime.spawn_blocking(move || {
                let mut late = std::fs::File::create(data.join("late")).unwrap();
                let started = Instant::now();
                while started.elapsed() < Duration::from_secs(8) {
                    std::io::Write::write_all(&mut late, b".").unwrap();
                    let _ = begun.send(());
                    if store.queue(|_| {}).is_err() {
                        std::fs::write(data.join("refused"), "").unwrap();
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            begins.recv().unwrap();
            end(runtime, writer, Duration::from_millis(100));
        });
        std::thread::sleep(Duration::from_millis(500));
    }

    #[test]
    fn a_start_has_the_data_folder_only_once_no_work_of_the_daemon_before_it_can_write_there() {
        if let Some(home) = std::env::var_os(OUTLASTED) {
            return stop_outlasted(Path::new(&home));
        }
        let home = TempDir::new("stop-outlasted");
        let mut before = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "serve::tests::a_start_has_the_data_folder_only_once_no_work_of_the_daemon_before_it_can_write_there",
            ])
            .env(OUTLASTED, home.path())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let startup = startup(home.path());
        let data = Path::new(&startup.paths.data);
        let written = || std::fs::metadata(data.join("late")).map_or(0, |late| late.len());
        let asked = Instant::now();
        while written() == 0 {
            assert!(asked.elapsed() < Duration::from_secs(20), "no work began");
            std::thread::sleep(Duration::from_millis(5));
        }
        let started = hold(&startup.paths, startup.uid, Duration::from_secs(20));
        let at_the_start = written();
        let ended = before.wait().unwrap();
        assert!(started.is_ok(), "{started:?}");
        assert!(ended.success(), "{ended}");
        assert_eq!(written(), at_the_start);
        assert!(data.join("refused").exists(), "the store took all");
        let opened = open(&startup).map(|_| ());
        assert!(opened.is_ok(), "{opened:?}");
    }

    /// Starts a daemon on `home` whose `config.toml` is `toml`, waits until its log holds `said`, asks
    /// it for its health, and stops it: that answer, and its log.
    fn started_on(home: &TempDir, toml: &str, said: &str) -> (String, String) {
        let mut startup = startup(home.path());
        let file = crate::config::parse_config("/c/config.toml", toml.as_bytes()).unwrap();
        startup.settings.config = crate::config::resolve_config(&file, &|_| None).unwrap();
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let log = crate::testing::Said::default();
        let _logging = log.logging();
        let answer = runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, None).await });
            let health = b"GET /v1/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
            let answer = ask(&socket, health).await;
            let asked = Instant::now();
            while !log.text().contains(said) && asked.elapsed() < Duration::from_secs(5) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            ask(&socket, STOP).await;
            serving.await.unwrap().unwrap();
            answer
        });
        writer.finish();
        (answer, log.text())
    }

    #[test]
    fn starts_and_serves_with_no_folder_of_plugins_and_says_nothing_of_that() {
        let home = TempDir::new("start-bare");
        // What it says of this one tells that they were read.
        let odd = "the plugin odd can't be used";
        let (answer, log) = started_on(&home, "[plugins]\nodd = 7\n", odd);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        assert!(log.contains(odd), "{log}");
        assert_eq!(log.matches("plugins/").count(), 0, "{log}");
    }

    #[test]
    fn starts_and_serves_with_a_broken_plugin_and_mistakes_under_plugins_and_says_what_is_wrong() {
        let home = TempDir::new("broken-plugins");
        std::fs::create_dir_all(home.path().join("config/plugins/empty")).unwrap();
        let toml = "[plugins]\nUpper = 7\nodd = 7\n";
        let wrong = [
            "the plugin empty can't be used: it has no plugin.toml",
            "1 of its names can't be used",
            "the plugin odd can't be used: [plugins.odd] in config.toml: it is a table",
        ];
        let (answer, log) = started_on(&home, toml, wrong[2]);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        for said in wrong {
            assert!(log.contains(said), "{said} isn't in {log}");
        }
    }

    #[test]
    fn stops_when_asked_over_its_socket_says_so_and_leaves_no_socket_behind() {
        let home = TempDir::new("stop");
        let startup = startup(home.path());
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, None).await });
            let answer = ask(&socket, STOP).await;
            let asked = Instant::now();
            let reason = tokio::time::timeout(Duration::from_secs(5), serving).await;
            let took = asked.elapsed();
            assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
            assert!(
                matches!(reason, Ok(Ok(Ok((Reason::Requested, _))))),
                "{reason:?}"
            );
            assert!(took < QUICK.drain, "{took:?}");
            assert!(!socket.exists());
        });
        writer.finish();
    }

    /// Terminals on a fake runtime, three at most, with no holder installed.
    /// What the routes serve, which the agents are built on.
    fn served(store: &Writer) -> Shared {
        Shared::new(&"f".repeat(64), Stop::default(), store.clone())
    }

    /// A daemon that runs under no systemd manager, whatever this test runs under.
    fn nowhere() -> crate::doctor::Logout {
        crate::doctor::Logout {
            uid: 1000,
            cgroup: "/nowhere/cgroup".into(),
            loginctl: Vec::new(),
        }
    }

    fn faked(startup: &Startup) -> Runner {
        use crate::budget::{Machine, roomy};
        let captured = crate::env::capture(
            &[],
            &startup.settings.config.env_rules,
            jiff::Timestamp::UNIX_EPOCH,
        );
        let live = Live::new(InForce::of(
            &startup.settings.config,
            startup.settings.config_file.found,
            crate::launchers::Launchers::default(),
        ));
        let doctor = Settled::of(crate::doctor::Settings {
            exe: Path::new("/nowhere/target/release/bazhen-daemon"),
            config: &startup.settings,
            install: crate::holder::Install::None("no build".to_owned()),
            capture: &captured,
            asks: Arc::new(crate::testing::Echo),
            live: live.clone(),
            hook: None,
            kept_cli: None,
            notifies: true,
            logout: nowhere(),
        });
        let budget = crate::budget::Budget::new(
            3,
            Arc::new(Machine(std::sync::Mutex::new(roomy()))),
            Box::new(|_| {}),
        );
        Runner {
            terminals: Arc::new(crate::terminals::fake::Fake::default()),
            budget: Arc::new(budget),
            doctor,
            shell: "/bin/sh".to_owned(),
            streams: None,
            hook: None,
            no_hook: None,
            harnesses: bazhen_harness::Harnesses::new(Vec::new()),
            live,
            commands: Arc::new(Commands::new(crate::env::Env::new())),
            notifier: None,
        }
    }

    #[test]
    fn migrates_for_its_layers_and_refuses_to_start_with_layers_that_clash() {
        use crate::layer::RouteCore;
        use bazhen_store::Migration;
        const NOTES: &[Migration] = &[Migration {
            name: "2026-12-13-notes",
            sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY)",
            run: None,
        }];
        const LAYERS: &[Layer] = &[Layer {
            owns: &["notes"],
            migrations: NOTES,
            ..Layer::named("notes")
        }];
        const CLASHING: &[Layer] = &[Layer::named("notes"), Layer::named("notes")];
        let home = TempDir::new("layered");
        let refused = prepare(
            &Startup {
                layers: CLASHING,
                ..startup(home.path())
            },
            QUICK.drain,
        )
        .map(|_| ())
        .map_err(|refused| refused.to_string());
        let (_lock, (store, _thread)) = prepare(
            &Startup {
                layers: LAYERS,
                ..startup(home.path())
            },
            QUICK.drain,
        )
        .unwrap();
        let notes = runtime().block_on(
            RouteCore::new(
                store.clone(),
                store.owner("notes").unwrap(),
                "notes",
                crate::layer::Launcher::default(),
                std::sync::Arc::from(std::path::Path::new("/config")),
            )
            .read(|db| db.query_row("SELECT count(*) FROM notes", (), |row| row.get::<_, i64>(0))),
        );
        assert_eq!(
            (refused, notes),
            (
                Err(
                    "bazhen won't start: its layers clash: a layer is named \"notes\", as the \
                     core or another layer is, or not at all"
                        .to_owned()
                ),
                Ok(Ok(0))
            )
        );
    }

    #[test]
    fn runs_its_layers_hooks_at_start_before_starting_them() {
        use crate::layer::{HookError, StartTx, WorkCore};
        static HOOKED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        static FIRST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        fn hooked(_: &StartTx<'_, '_>) -> Result<(), HookError> {
            HOOKED.set(()).map_err(|()| "run twice".into())
        }
        fn starting(_: WorkCore, _: CancellationToken, _: &TaskTracker) {
            let _ = FIRST.set(HOOKED.get().is_some());
        }
        const LAYERS: &[Layer] = &[Layer {
            at_start: Some(hooked),
            start: starting,
            ..Layer::named("starting")
        }];
        let home = TempDir::new("layer-at-start");
        let startup = Startup {
            layers: LAYERS,
            ..startup(home.path())
        };
        std::fs::create_dir_all(&startup.home).unwrap();
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let runner = faked(&startup);
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving = tracker
                .spawn(async move { bound_listen(&startup, QUICK, store, Some(runner)).await });
            let health = b"GET /v1/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
            ask(&socket, health).await;
            let first = FIRST.get().copied();
            ask(&socket, STOP).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
            assert_eq!(
                first,
                Some(true),
                "the hook at start ran before the layer started"
            );
        });
        writer.finish();
    }

    #[test]
    fn starts_its_layers_on_the_agents_its_runner_runs() {
        use crate::layer::{HarnessId, Launch, LaunchError, LayerTx, WorkCore};
        static SAID: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
        fn launching(core: WorkCore, _: CancellationToken, tracker: &TaskTracker) {
            tracker.spawn(async move {
                let launch = Launch {
                    idempotency_key: "k-1".to_owned(),
                    harness: HarnessId::ClaudeCode,
                    cwd: String::new(),
                    project: None,
                    name: None,
                    cols: None,
                    rows: None,
                    compact_window_tokens: None,
                    model: None,
                    effort: None,
                    permission_mode: None,
                    session: None,
                    launcher: None,
                    launcher_digest: None,
                    prompt: "p".into(),
                    labels: std::collections::BTreeMap::new(),
                    by: None,
                    worktree: crate::layer::Worktree::Folder,
                };
                let nothing = |_: &LayerTx<'_>, _: &_| Ok::<(), std::convert::Infallible>(());
                let said = match core.launch(launch, nothing).await {
                    Ok(_) => "launched",
                    Err(LaunchError::Unavailable) => "unavailable",
                    Err(LaunchError::Refused(_)) => "refused",
                    Err(LaunchError::Also(never)) => match never {},
                };
                let _ = SAID.set(said);
            });
        }
        const LAYERS: &[Layer] = &[Layer {
            start: launching,
            ..Layer::named("launching")
        }];
        let home = TempDir::new("layer-launch");
        let startup = Startup {
            layers: LAYERS,
            ..startup(home.path())
        };
        std::fs::create_dir_all(&startup.home).unwrap();
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let runner = faked(&startup);
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving = tracker
                .spawn(async move { bound_listen(&startup, QUICK, store, Some(runner)).await });
            let health = b"GET /v1/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
            ask(&socket, health).await;
            let said = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Some(said) = SAID.get() {
                        break *said;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await;
            ask(&socket, STOP).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
            assert_eq!(said, Ok("refused"));
        });
        writer.finish();
    }

    #[test]
    fn refuses_to_start_in_a_line_naming_a_layer_whose_routes_take_a_core_path() {
        use crate::layer::{RouteCore, Routes};
        fn on_health(_: RouteCore) -> Routes {
            Routes::default().both("/health", axum::routing::get(|| async { "" }))
        }
        const LAYERS: &[Layer] = &[Layer {
            routes: on_health,
            ..Layer::named("health")
        }];
        let home = TempDir::new("layered-routes");
        let startup = Startup {
            layers: LAYERS,
            ..startup(home.path())
        };
        let (_lock, (store, thread)) = prepare(&startup, QUICK.drain).unwrap();
        let refused = layered(&startup, &store)
            .map(drop)
            .map_err(|r| r.to_string());
        drop(store);
        thread.finish();
        assert_eq!(
            refused,
            Err(
                "bazhen won't start: layer health's routes clash with the core's: Overlapping \
                 method route. Handler for `GET /health` already exists"
                    .to_owned()
            )
        );
    }

    #[test]
    fn reconciles_the_shells_kept_from_before_then_says_what_the_budget_makes_of_those_left_open() {
        use crate::budget::{Machine, roomy};
        use bazhen_protocol::shells::TerminalState;
        let home = TempDir::new("kept");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let budget = |max| {
            Arc::new(crate::budget::Budget::new(
                max,
                Arc::new(Machine(std::sync::Mutex::new(roomy()))),
                Box::new(|_| {}),
            ))
        };
        let (kept, gone) = runtime().block_on(async {
            let before = Shells::new(ShellsDeps {
                reports_waiting: accept::SOCKET_MAX,
                turns: Arc::default(),
                store: store.clone(),
                terminals: Arc::new(fake.clone()),
                budget: budget(3),
                home: startup.home.clone(),
                shell: "/bin/sh".to_owned(),
                socket: startup.paths.socket.clone(),
                tracker: TaskTracker::new(),
                stop: CancellationToken::new(),
                integration: None,
            });
            let mut opened = Vec::new();
            for key in ["a", "b"] {
                let req = bazhen_protocol::shells::OpenShellRequest {
                    idempotency_key: key.to_owned(),
                    linked_agent_id: None,
                    cwd: None,
                    cols: None,
                    rows: None,
                };
                opened.push(before.open(&req, None).await.unwrap().terminal_id);
            }
            fake.gone(opened[1].as_str());
            let runner = Runner {
                terminals: Arc::new(fake.clone()),
                budget: budget(1),
                ..faked(&startup)
            };
            let stop = CancellationToken::new();
            let Ok(_) = shells(
                &startup,
                &store,
                runner,
                &TaskTracker::new(),
                &stop,
                &served(&store),
            )
            .await
            else {
                panic!("refused to start");
            };
            (opened[0].clone(), opened[1].clone())
        });
        let state_of = |id: &bazhen_protocol::ids::TerminalId| {
            let reader = store.reader().unwrap();
            reader.reads().shell(id.as_str()).unwrap().map(|s| s.state)
        };
        assert_eq!(
            [state_of(&kept), state_of(&gone)],
            [Some(TerminalState::Running), Some(TerminalState::Lost)]
        );
        assert_eq!(said.times("above terminals.max_open"), 0);
        writer.finish();
    }

    #[test]
    fn starts_the_agents_and_shells_on_one_set_of_turns() {
        let home = TempDir::new("turns");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let shared = runtime().block_on(async {
            let started = shells(
                &startup,
                &store,
                faked(&startup),
                &TaskTracker::new(),
                &CancellationToken::new(),
                &served(&store),
            )
            .await;
            started
                .ok()
                .map(|running| running.watched)
                .map(|watched| Arc::ptr_eq(watched.agents.turns(), watched.shells.turns()))
        });
        assert_eq!(shared, Some(true));
        writer.finish();
    }

    #[test]
    fn drains_the_mail_the_agents_hand_over_from_its_start_until_it_stops() {
        let home = TempDir::new("drain");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let tracker = TaskTracker::new();
        let stop = CancellationToken::new();
        let closed = runtime().block_on(async {
            let served = served(&store);
            let ran = run_on(&startup, &store, faked(&startup), &tracker, &stop, served)
                .await
                .ok()
                .unwrap();
            let agents = Arc::clone(&ran.1.agents);
            let serving = agents.handing_closed();
            stop.cancel();
            tracker.close();
            tracker.wait().await;
            drop(ran);
            (serving, agents.handing_closed())
        });
        assert_eq!(closed, (false, true));
        writer.finish();
    }

    fn boot_mail(f: &crate::testing::Daemon) {
        let home = TempDir::new("push-at-boot");
        let tracker = TaskTracker::new();
        f.runtime
            .block_on(let_go(&f.shared, &tracker, &startup(home.path()), None));
        f.settle();
        f.shared.stop.token().cancel();
        tracker.close();
        f.runtime.block_on(tracker.wait());
    }

    #[test]
    fn pushes_queued_mail_in_order_at_boot_without_a_readiness_signal() {
        use crate::testing::mail::{fixture, push};
        let f = fixture(push(std::iter::repeat_n(
            bazhen_harness::Pushed::Accepted { offline: false },
            2,
        )));
        f.queue_only(&f.to, "one");
        f.queue_only(&f.to, "two");
        boot_mail(&f);
        assert_eq!(f.pushed(), ["one", "two"]);
    }

    #[test]
    fn keeps_mail_queued_at_boot_while_its_agent_is_starting() {
        use crate::testing::mail::{fixture, push};
        let f = fixture(push(std::iter::repeat_n(
            bazhen_harness::Pushed::Accepted { offline: false },
            2,
        )));
        f.set_state(&f.to, "starting");
        f.queue_only(&f.to, "later");
        f.queue_only(&f.peer, "now");
        boot_mail(&f);
        let peer = (
            "mailbox.queued".to_owned(),
            serde_json::json!({ "agentId": f.peer.as_str(), "body": "now", "composed": false }),
        );
        let accepted = (
            "mailbox.accepted".to_owned(),
            serde_json::json!({ "offline": false }),
        );
        assert_eq!(
            (f.pushed(), f.mail()),
            (
                vec!["now".to_owned()],
                vec![f.queued("later"), peer, accepted]
            )
        );
    }

    /// A running agent whose terminal went with the daemon before, which the start finds lost.
    const GONE: &str = "agent_0190a1b2c3d47abc8def0123456789a1";
    /// A running agent whose holder the start finds running, which it leaves running.
    const KEPT: &str = "agent_0190a1b2c3d47abc8def0123456789a2";
    const KEPT_TERMINAL: &str = "term_0190a1b2c3d47abc8def0123456789b2";

    /// Starts the daemon on a store holding [`GONE`] and [`KEPT`], once `more` has run on it,
    /// on the harnesses this build serves: whether the start was refused, and for each agent
    /// its state and how many activities were recorded of it.
    fn started_beside(more: &str) -> (bool, Vec<(Option<String>, i64)>) {
        let home = TempDir::new("restart-mark");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let seed = format!(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
               VALUES ('{GONE}', 'ENV', 'claude-code', 'p', '/', 'running', 1, 1),
                 ('{KEPT}', 'ENV', 'claude-code', 'p', '/', 'running', 1, 1);
             INSERT INTO terminals (id, host_id, state, generation, kind, agent_session_id,
               runtime, locator, runtime_kind, created_event_id, updated_event_id)
               SELECT '{KEPT_TERMINAL}', id, 'running', 0, 'agent', '{KEPT}', 'holder',
                 '{locator}', 'holder', 1, 1 FROM host;
             UPDATE agent_sessions SET terminal_id = '{KEPT_TERMINAL}' WHERE id = '{KEPT}';
             {more}",
            locator = crate::testing::fake::recorded_at(KEPT_TERMINAL, 0).locator,
        );
        let read = |store: &Writer| {
            let store = store.clone();
            async move {
                store
                    .run(move |s| {
                        s.write(|w| {
                            let mut agents = Vec::new();
                            for agent in [GONE, KEPT] {
                                let state = w.reads().agent_state(agent)?;
                                let marks: i64 = w.connection().query_row(
                                    "SELECT count(*) FROM events WHERE type = 'agent.activity'
                                       AND entity_id = ?",
                                    [agent],
                                    |row| row.get(0),
                                )?;
                                agents.push((state, marks));
                            }
                            Ok::<_, AppendError>(agents)
                        })
                    })
                    .await
                    .unwrap()
                    .unwrap()
            }
        };
        let after = runtime().block_on(async {
            store
                .run(move |s| {
                    s.write(|w| {
                        let local = w.local_environment()?;
                        w.connection()
                            .execute_batch(&seed.replace("ENV", local.as_str()))?;
                        Ok::<_, AppendError>(())
                    })
                })
                .await
                .unwrap()
                .unwrap();
            let fake = crate::terminals::fake::Fake::default();
            fake.start_unseen(
                KEPT_TERMINAL,
                &bazhen_protocol::ids::AgentId::parse(KEPT).unwrap(),
                0,
            );
            let runner = Runner {
                harnesses: crate::testing::stub_harness::production_for_test(),
                terminals: Arc::new(fake),
                ..faked(&startup)
            };
            let started = shells(
                &startup,
                &store,
                runner,
                &TaskTracker::new(),
                &CancellationToken::new(),
                &served(&store),
            )
            .await;
            (started.is_err(), read(&store).await)
        });
        writer.finish();
        after
    }

    #[test]
    fn marks_the_agents_the_start_left_running_restarted_and_none_it_found_gone() {
        let running = |state: &str, marks| (Some(state.to_owned()), marks);
        assert_eq!(
            started_beside(""),
            (false, vec![running("lost", 0), running("running", 1)])
        );
    }

    #[test]
    fn refuses_to_start_when_it_cant_mark_the_agents_it_started_under() {
        let refused = "CREATE TRIGGER refused BEFORE INSERT ON events
                         WHEN NEW.type = 'agent.activity'
                       BEGIN SELECT RAISE(ABORT, 'refused'); END;";
        assert!(started_beside(refused).0);
    }

    #[test]
    fn builds_the_agents_on_the_hooks_the_routes_serve() {
        let home = TempDir::new("hooks");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let served = served(&store);
        let shared = runtime().block_on(async {
            let started = shells(
                &startup,
                &store,
                faked(&startup),
                &TaskTracker::new(),
                &CancellationToken::new(),
                &served,
            )
            .await;
            started
                .ok()
                .map(|running| Arc::ptr_eq(running.watched.agents.hooks(), &served.hooks))
        });
        assert_eq!(shared, Some(true));
        writer.finish();
    }

    #[test]
    fn tells_shells_to_report_only_with_retyping_on_the_hook_built_and_the_snippets_written() {
        use bazhen_protocol::shells::ShellReport;
        let h =
            crate::testing::shells::setup_with(100, Some(crate::testing::shells::integration()));
        let mut startup = startup(h.dir.path());
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let built = Ok("/opt/bazhen/bazhen-hook");
        let unbuilt = Err(&NoHook::Unbuilt);
        let gone = NoHook::Gone("/opt/bazhen/bazhen-hook".into());
        runtime().block_on(async {
            let id = h.open("o").await.unwrap();
            let report = ShellReport {
                token: h.token_of(&id).unwrap(),
                at: 1,
                command: Some("make".to_owned()),
            };
            h.shells.report(&id, report).await.unwrap();
            let off = shell_integration(&startup, &h.store, built).await;
            let forgotten = {
                let reader = h.store.reader().unwrap();
                let reads = reader.reads();
                (
                    reads.last_shell_command(&id).unwrap(),
                    reads.shell_token_hash(&id).unwrap(),
                )
            };
            startup.settings.config.retype_last_command = true;
            let state = std::path::Path::new(&startup.paths.state);
            std::fs::create_dir_all(state).unwrap();
            std::fs::write(state.join("shell-integration"), "a file").unwrap();
            let unwritten = shell_integration(&startup, &h.store, built).await;
            std::fs::remove_file(state.join("shell-integration")).unwrap();
            let on = shell_integration(&startup, &h.store, built).await;
            let no_hook = shell_integration(&startup, &h.store, unbuilt).await;
            let lost_hook = shell_integration(&startup, &h.store, Err(&gone)).await;
            assert_eq!(lost_hook.unwrap(), None);
            assert_eq!((off.unwrap(), forgotten), (None, (None, None)));
            assert_eq!((no_hook.unwrap(), unwritten.unwrap()), (None, None));
            assert_eq!(
                on.unwrap(),
                Some(Integration {
                    hook: "/opt/bazhen/bazhen-hook".to_owned(),
                    dir: state
                        .join("shell-integration")
                        .to_string_lossy()
                        .into_owned(),
                })
            );
            assert!(state.join("shell-integration/zsh").is_file());
        });
        assert_eq!(
            said.times(
                "shells.retype_last_command is on, but bazhen-hook is not built: shells report nothing"
            ),
            1
        );
        assert_eq!(
            said.times(
                "shells.retype_last_command is on, but /opt/bazhen/bazhen-hook isn't there: shells \
                 report nothing"
            ),
            1
        );
        assert_eq!(
            said.times("shells.retype_last_command is on, but shells report nothing: "),
            1
        );
    }

    #[test]
    fn refuses_to_start_when_it_cant_read_the_shells_kept_from_before() {
        let home = TempDir::new("unread");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let (id, refused) = runtime().block_on(async {
            let runner = Runner {
                terminals: Arc::new(fake.clone()),
                ..faked(&startup)
            };
            let before = Shells::new(ShellsDeps {
                reports_waiting: accept::SOCKET_MAX,
                turns: Arc::default(),
                store: store.clone(),
                terminals: Arc::clone(&runner.terminals),
                budget: Arc::clone(&runner.budget),
                home: startup.home.clone(),
                shell: "/bin/sh".to_owned(),
                socket: startup.paths.socket.clone(),
                tracker: TaskTracker::new(),
                integration: None,
                stop: CancellationToken::new(),
            });
            let req = bazhen_protocol::shells::OpenShellRequest {
                idempotency_key: "a".to_owned(),
                linked_agent_id: None,
                cwd: None,
                cols: None,
                rows: None,
            };
            let id = before.open(&req, None).await.unwrap().terminal_id;
            store
                .run(|store| {
                    store.write(|w| {
                        w.connection()
                            .execute("UPDATE terminals SET state = 'unreadable'", [])
                    })
                })
                .await
                .unwrap()
                .unwrap();
            let refused = match shells(
                &startup,
                &store,
                runner,
                &TaskTracker::new(),
                &CancellationToken::new(),
                &served(&store),
            )
            .await
            {
                Ok(_) => None,
                Err(refused) => Some(refused.to_string()),
            };
            (id, refused)
        });
        let named = format!("bazhen can't read shell {id} kept from before: ");
        let db = PathBuf::from(&startup.paths.data).join("bazhen.db");
        let remedy = format!(
            "or move {} aside to start without anything it keeps",
            db.display()
        );
        assert!(
            refused
                .as_deref()
                .is_some_and(|said| said.starts_with(&named) && said.ends_with(&remedy)),
            "{refused:?}"
        );
        writer.finish();
    }

    /// What the routes serve over shells on `fake`, with doctor's settled view, on `store`.
    fn doctored(startup: &Startup, store: &Writer, fake: &crate::terminals::fake::Fake) -> Shared {
        let runner = Runner {
            terminals: Arc::new(fake.clone()),
            ..faked(startup)
        };
        let shells = Shells::new(crate::shells::ShellsDeps {
            reports_waiting: accept::SOCKET_MAX,
            turns: Arc::default(),
            store: store.clone(),
            terminals: runner.terminals,
            budget: runner.budget,
            home: startup.home.clone(),
            shell: runner.shell,
            socket: startup.paths.socket.clone(),
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
            integration: None,
        });
        Shared::new("f".repeat(64).as_str(), Stop::default(), store.clone())
            .with_shells(Arc::new(shells), runner.doctor)
    }

    /// The status and JSON body `route` answers.
    async fn answered(
        route: impl std::future::Future<Output = axum::response::Response>,
    ) -> (u16, serde_json::Value) {
        let response = route.await;
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn refresh(
        shared: &Shared,
        body: &str,
    ) -> impl std::future::Future<Output = axum::response::Response> {
        crate::doctor::refresh_env(
            axum::extract::State(shared.clone()),
            axum::Extension(crate::testing::caller(None)),
            axum::body::Bytes::from(body.to_owned()),
        )
    }

    /// Records each of `agents`, by id, in its state, all in one environment and at one event.
    fn seed_agents(store: &Writer, agents: &[(String, &str)]) {
        let rows = agents
            .iter()
            .map(|(id, state)| {
                format!("('{id}', 'env_local', 'claude-code', 'p', '/', '{state}', 1, 1)")
            })
            .collect::<Vec<_>>()
            .join(", ");
        runtime()
            .block_on(store.run(move |store| {
                store.write(|w| {
                    w.connection().execute_batch(&format!(
                        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                           SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}'
                           FROM host;
                         INSERT INTO environments (id, kind, created_event_id)
                           VALUES ('env_local', 'local', 1);
                         INSERT INTO agent_sessions (id, environment_id, harness, project, cwd,
                           state, created_event_id, updated_event_id) VALUES {rows};"
                    ))?;
                    Ok::<_, AppendError>(())
                })
            }))
            .unwrap()
            .unwrap();
    }

    /// A directory under `home` holding a `bazhen` a shell would run, and that `bazhen`.
    fn a_bazhen_in(home: &Path) -> (PathBuf, PathBuf) {
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let cli = bin.join("bazhen");
        std::fs::write(&cli, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(
            &cli,
            <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
        )
        .unwrap();
        (bin, cli)
    }

    #[test]
    fn says_notifications_are_off_while_the_settings_have_them_off() {
        let home = TempDir::new("doctor-off");
        let mut startup = startup(home.path());
        startup.settings.config.desktop_notifications = false;
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let shared = doctored(&startup, &store, &fake);
        let (_, doctor) = runtime().block_on(answered(crate::doctor::doctor(
            axum::extract::State(shared),
            axum::Extension(crate::testing::caller(None)),
        )));
        thread.finish();
        assert_eq!(
            doctor["notifications"],
            serde_json::json!({"desktop": false})
        );
    }

    #[test]
    fn says_in_doctor_whether_the_user_lingers_as_the_system_says_it_each_time() {
        let home = TempDir::new("doctor-lingering");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let [cgroup, says] = ["cgroup", "says"].map(|name| home.path().join(name));
        let mut shared = doctored(&startup, &store, &crate::terminals::fake::Fake::default());
        let mut settled = shared.doctor.as_deref().unwrap().clone();
        settled.logout = crate::doctor::Logout {
            uid: 1000,
            cgroup: cgroup.clone(),
            loginctl: ["/bin/sh", "-c", r#"cat "$0""#, &says.to_string_lossy()]
                .map(str::to_owned)
                .to_vec(),
        };
        shared.doctor = Some(Arc::new(settled));
        let session = "/user.slice/user-1000.slice/session-3.scope";
        let manager = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-a.scope";
        let said = [(manager, "no"), (manager, "yes"), (session, "no")].map(|(within, answer)| {
            std::fs::write(&cgroup, format!("0::{within}\n")).unwrap();
            std::fs::write(&says, format!("{answer}\n")).unwrap();
            let state = axum::extract::State(shared.clone());
            let (status, doctor) = runtime().block_on(answered(crate::doctor::doctor(
                state,
                axum::Extension(crate::testing::caller(None)),
            )));
            (status, doctor.get("lingering").cloned())
        });
        thread.finish();
        assert_eq!(
            said,
            [
                (200, Some(serde_json::json!(false))),
                (200, Some(serde_json::json!(true))),
                (200, None),
            ]
        );
    }

    #[test]
    fn shows_an_agent_the_launchers_too_and_finds_their_commands_where_a_refresh_says() {
        let home = TempDir::new("doctor-launchers");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let mut shared = doctored(&startup, &store, &fake);
        let captured = crate::env::capture(
            &[],
            &startup.settings.config.env_rules,
            jiff::Timestamp::UNIX_EPOCH,
        );
        let gateway = crate::testing::agents::gateway(&["bazhen", "claude"]).on_path();
        shared.doctor = Some(Arc::new(Settled::of(crate::doctor::Settings {
            exe: Path::new("/nowhere/target/release/bazhen-daemon"),
            config: &startup.settings,
            install: crate::holder::Install::None("no build".to_owned()),
            capture: &captured,
            asks: Arc::new(crate::testing::Echo),
            live: Live::new(InForce {
                found: true,
                launchers: gateway,
                ..InForce::default()
            }),
            hook: None,
            kept_cli: None,
            notifies: false,
            logout: nowhere(),
        })));
        let (bin, _) = a_bazhen_in(home.path());
        let sent = serde_json::json!({ "env": { "PATH": bin.to_string_lossy() } }).to_string();
        let agent = bazhen_protocol::ids::AgentId::parse("agent_01a2163cb40d7443b57a1c9332a0ea64");
        let ask = |caller| {
            let caller = axum::Extension(crate::testing::caller(caller));
            answered(crate::doctor::doctor(
                axum::extract::State(shared.clone()),
                caller,
            ))
        };
        let (before, after, theirs) = runtime().block_on(async {
            let before = ask(None).await.1;
            answered(refresh(&shared, &sent)).await;
            (before, ask(None).await.1, ask(agent).await)
        });
        thread.finish();
        let listed = |problem: serde_json::Value| {
            serde_json::json!({
                "launchers": [{
                    "name": "gateway",
                    "harness": "claude-code",
                    "command": ["bazhen", "claude"],
                    "models": [],
                    "remote": false,
                    "started": "no",
                    "digest": crate::testing::agents::gateway_digest(&["bazhen", "claude"]),
                    "problem": problem,
                }],
                "harnesses": [],
                "problem": null,
            })
        };
        assert_eq!(
            [
                &before["launchers"],
                &after["launchers"],
                &theirs.1["launchers"]
            ],
            [
                &listed("bazhen isn't on the PATH agents start with".into()),
                &listed(serde_json::Value::Null),
                &listed(serde_json::Value::Null),
            ]
        );
        assert_eq!(after["config"]["found"], true, "as the file was last read");
    }

    #[test]
    fn refreshes_what_new_terminals_and_doctor_start_from_and_names_the_agents_that_keep_theirs() {
        let home = TempDir::new("refresh");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let shared = doctored(&startup, &store, &fake);
        let agent = |n: u8| format!("agent_0190000000007000800000000000000{n}");
        seed_agents(
            &store,
            &[
                (1, "running"),
                (2, "exited"),
                (3, "starting"),
                (4, "unknown"),
                (5, "lost"),
                (6, "closed"),
            ]
            .map(|(n, state)| (agent(n), state)),
        );
        // A PATH where agents find a `bazhen`, which doctor finds only once it has the new one.
        let (bin, cli) = a_bazhen_in(home.path());
        let path = bin.to_string_lossy().into_owned();
        let sent = serde_json::json!({
            "env": { "HOME": "/new", "PATH": path, "CLAUDECODE": "1", "A=B": "x" }
        })
        .to_string();
        let before = jiff::Timestamp::now();
        let ((status, answer), after, (_, doctor)) = runtime().block_on(async {
            let refreshed = answered(refresh(&shared, &sent)).await;
            let after = jiff::Timestamp::now();
            (
                refreshed,
                after,
                answered(crate::doctor::doctor(
                    axum::extract::State(shared.clone()),
                    axum::Extension(crate::testing::caller(None)),
                ))
                .await,
            )
        });
        thread.finish();
        let at = answer["capturedAt"].as_str().unwrap_or_default();
        let to = std::collections::BTreeMap::from([
            ("HOME".to_owned(), "/new".to_owned()),
            ("PATH".to_owned(), path.clone()),
        ]);
        let mut agents = to.clone();
        agents.insert("FROM_RC".to_owned(), "1".to_owned());
        // What each ssh to another computer is given from now on.
        let now = shared.doctor.as_ref().unwrap().current.agents();
        let theirs = agents.iter().map(|(n, v)| (n.into(), v.into())).collect();
        assert_eq!(now, theirs);
        assert_eq!(
            (
                status,
                &answer["kept"],
                &answer["removed"],
                &answer["refused"],
                &answer["unchanged"],
                fake.state.lock().unwrap().envs.clone(),
            ),
            (
                200,
                &serde_json::json!(3),
                &serde_json::json!({ "TMUX": 1 }),
                &serde_json::json!(["__proto__"]),
                &serde_json::json!([agent(1), agent(3)]),
                vec![[agents, to]],
            )
        );
        // Taken as it refreshed, to the millisecond: not when the daemon started.
        let taken = at.parse::<jiff::Timestamp>().unwrap();
        let millis = |t: jiff::Timestamp| t.as_millisecond();
        let found = std::fs::canonicalize(&cli).unwrap();
        assert_eq!(
            (
                millis(before) <= millis(taken) && millis(taken) <= millis(after),
                at.len() == "2026-11-20T00:00:00.000Z".len(),
                doctor["agentCli"]["onPath"].as_str(),
                &doctor["env"],
            ),
            (
                true,
                true,
                found.to_str(),
                &serde_json::json!({
                    "capturedAt": at, "source": "refresh", "kept": 3, "removed": { "TMUX": 1 },
                    "asked": { "shell": "/bin/echo-sh" }
                }),
            )
        );
    }

    #[test]
    fn changes_nothing_where_the_login_shell_gives_a_refresh_no_environment_and_says_why() {
        let home = TempDir::new("refresh-hung");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let shared = doctored(&startup, &store, &fake);
        let body = r#"{"env":{"HANGS":"1"}}"#;
        let answer = runtime().block_on(answered(refresh(&shared, body)));
        thread.finish();
        assert_eq!(
            (answer, fake.state.lock().unwrap().envs.len()),
            (
                (
                    503,
                    serde_json::json!({
                        "error": "unavailable",
                        "message": "your login shell, /bin/echo-sh, gave no environment: it didn't \
                                    answer within 10 s. Nothing changed"
                    })
                ),
                0
            )
        );
    }

    /// A login shell that takes a moment, the first time longer than later ones, which counts how
    /// often it is asked, and how often while it is being asked already.
    #[derive(Default)]
    struct Slow {
        asking: std::sync::atomic::AtomicUsize,
        asked: std::sync::atomic::AtomicUsize,
        at_once: std::sync::atomic::AtomicUsize,
    }

    impl crate::env::Asks for Slow {
        fn ask<'a>(
            &'a self,
            starter: &'a crate::env::Env,
            whence: crate::env::login::Whence,
            rules: &'a crate::env::EnvRules,
        ) -> bazhen_harness::BoxFuture<'a, crate::env::Answered> {
            use std::sync::atomic::Ordering::SeqCst;
            Box::pin(async move {
                let first = self.asked.fetch_add(1, SeqCst) == 0;
                if self.asking.fetch_add(1, SeqCst) > 0 {
                    self.at_once.fetch_add(1, SeqCst);
                }
                tokio::time::sleep(Duration::from_millis(if first { 60 } else { 5 })).await;
                self.asking.fetch_sub(1, SeqCst);
                crate::testing::Echo.ask(starter, whence, rules).await
            })
        }

        fn terminal<'a>(
            &'a self,
            starter: &'a crate::env::Env,
            whence: crate::env::login::Whence,
            rules: &'a crate::env::EnvRules,
        ) -> bazhen_harness::BoxFuture<'a, crate::env::Terminal> {
            crate::testing::Echo.terminal(starter, whence, rules)
        }
    }

    /// The status and the body of each answer.
    type Answers = Vec<(u16, serde_json::Value)>;

    /// What doctor shows of a Bazhen started in `captured` whose login shell is asked through `asks`.
    fn asking(
        startup: &Startup,
        captured: &crate::env::Capture,
        asks: Arc<dyn crate::env::Asks>,
    ) -> Arc<Settled> {
        Arc::new(Settled::of(crate::doctor::Settings {
            exe: Path::new("/nowhere/target/release/bazhen-daemon"),
            config: &startup.settings,
            install: crate::holder::Install::None("no build".to_owned()),
            capture: captured,
            asks,
            live: Live::new(InForce::default()),
            hook: None,
            kept_cli: None,
            notifies: false,
            logout: nowhere(),
        }))
    }

    #[test]
    fn a_refresh_without_the_program_the_shell_is_to_run_names_it_and_tells_an_agent_to_ask() {
        let home = TempDir::new("refresh-missing");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let mut shared = doctored(&startup, &store, &fake);
        let captured = crate::env::capture(
            &[],
            &startup.settings.config.env_rules,
            jiff::Timestamp::UNIX_EPOCH,
        );
        let here = crate::env::Here::new("/state/daemon/bazhen-daemon".into());
        shared.doctor = Some(asking(&startup, &captured, Arc::new(here)));
        let agent = bazhen_protocol::ids::AgentId::parse("agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d");
        let answers = [None, agent].map(|by| {
            let caller = axum::Extension(crate::testing::caller(by));
            let body = r#"{"env":{}}"#.to_owned().into();
            let state = axum::extract::State(shared.clone());
            runtime().block_on(answered(crate::doctor::refresh_env(state, caller, body)))
        });
        thread.finish();
        let why = "Nothing changed: the login shell can't be asked, as /state/daemon/bazhen-daemon \
                   isn't there, which it is to run.";
        let ends = [
            "Run `bazhen restart`, or install Bazhen again where that doesn't help. Agents and shells \
             keep running.",
            "Bazhen has to be restarted, or installed again where that doesn't help. Only the person \
             can do that: ask them.",
        ];
        assert_eq!(
            answers.map(|(status, said)| (status, said["message"].clone())),
            ends.map(|end| (503, serde_json::json!(format!("{why} {end}"))))
        );
    }

    /// What a paired page's Look again answers, and what it has new terminals start with, pressed
    /// `times` at once and then, for each of `refreshed`, `bazhen env refresh` run with that
    /// variable, of a Bazhen started in `source` whose login shell is asked through `asks`.
    fn looked_again(
        name: &str,
        source: &[(&str, &str)],
        asks: Arc<dyn crate::env::Asks>,
        times: usize,
        refreshed: &[&str],
    ) -> (Answers, Vec<std::collections::BTreeMap<String, String>>) {
        let home = TempDir::new(name);
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let mut shared = doctored(&startup, &store, &fake);
        let source: Vec<_> = source.iter().map(|(n, v)| (n.into(), v.into())).collect();
        let captured = crate::env::capture(
            &source,
            &startup.settings.config.env_rules,
            jiff::Timestamp::UNIX_EPOCH,
        );
        shared.doctor = Some(asking(&startup, &captured, asks));
        let device =
            bazhen_protocol::ids::DeviceId::parse("dev_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b").unwrap();
        let state = || axum::extract::State(shared.clone());
        let press = || {
            let device = Ok(crate::paired::PairedDevice(device.clone()));
            answered(crate::doctor::look_again(state(), device)).boxed_local()
        };
        let refresh = |name: &&str| {
            let body = serde_json::json!({ "env": { *name: "1" } }).to_string();
            answered(crate::doctor::refresh_env(
                state(),
                axum::Extension(crate::testing::caller(None)),
                body.into(),
            ))
            .boxed_local()
        };
        let asked = (0..times)
            .map(|_| press())
            .chain(refreshed.iter().map(refresh));
        let answers = runtime().block_on(futures_util::future::join_all(asked));
        thread.finish();
        let envs = fake.state.lock().unwrap().envs.clone();
        (
            answers,
            envs.into_iter().map(|[agents, _]| agents).collect(),
        )
    }

    #[test]
    fn looks_again_over_what_bazhen_was_started_in_and_answers_as_a_refresh_does() {
        let echo = Arc::new(crate::testing::Echo);
        let started_in = [("HOME", "/h"), ("BAZHEN_HOME", "/b")];
        let (answers, envs) = looked_again("look-again", &started_in, echo, 1, &[]);
        let answer = &answers[0].1;
        assert_eq!(
            (answers[0].0, &answer["shell"], &answer["kept"], envs),
            (
                200,
                &serde_json::json!("/bin/echo-sh"),
                &serde_json::json!(2),
                vec![std::collections::BTreeMap::from(
                    [("HOME", "/h"), ("FROM_RC", "1")].map(|(n, v)| (n.to_owned(), v.to_owned()))
                )]
            )
        );
    }

    #[test]
    fn changes_nothing_where_the_login_shell_gives_no_answer_to_looking_again() {
        let echo = Arc::new(crate::testing::Echo);
        let (answers, envs) = looked_again("look-again-hung", &[("HANGS", "1")], echo, 1, &[]);
        assert_eq!((answers[0].0, envs.len()), (503, 0));
        assert_eq!(
            answers[0].1["message"],
            "your login shell, /bin/echo-sh, didn't say where to look: it didn't answer within \
             10 s. Nothing changed"
        );
    }

    /// Whether the harnesses' commands and the approver run with what the login shell's files add,
    /// and with what a refresh brought, once `asks` asked for both of a Bazhen started with neither,
    /// whose `PATH` it is given.
    fn own_commands_after<F>(name: &str, asks: impl FnOnce(Shared, String) -> F) -> [String; 2]
    where
        F: std::future::Future<Output = axum::response::Response>,
    {
        use bazhen_harness::RunPort as _;
        let home = TempDir::new(name);
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let claude = home.path().join("claude");
        let says = r#"cat > /dev/null
printf '{"is_error":false,"result":"%s %s"}' "${FROM_RC-none}" "${REFRESHED-none}""#;
        std::fs::write(&claude, format!("#!/bin/sh\n{says}\n")).unwrap();
        let runs = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        std::fs::set_permissions(&claude, runs).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.path().display());
        let captured = crate::env::capture(
            &[("PATH".into(), path.clone().into())],
            &startup.settings.config.env_rules,
            jiff::Timestamp::UNIX_EPOCH,
        );
        let faked = faked(&startup);
        let doctor = Settled::of(crate::doctor::Settings {
            exe: Path::new("/nowhere/target/release/bazhen-daemon"),
            config: &startup.settings,
            install: crate::holder::Install::None("no build".to_owned()),
            capture: &captured,
            asks: Arc::new(crate::testing::Echo),
            live: faked.live.clone(),
            hook: None,
            kept_cli: None,
            notifies: false,
            logout: nowhere(),
        });
        let runner = Runner {
            commands: doctor.current.commands(),
            doctor,
            ..faked
        };
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let ran = runtime().block_on(async {
            let (tracker, stop) = (TaskTracker::new(), CancellationToken::new());
            let started = run_on(&startup, &store, runner, &tracker, &stop, served(&store));
            let (shared, _, commands) = started.await.ok().unwrap();
            let answer = asks(shared.clone(), path).await;
            assert_eq!(answer.status().as_u16(), 200);
            let argv = ["claude".to_owned()];
            let harness = commands.run(&argv, Duration::from_secs(30)).await.unwrap();
            let own = shared.own.as_ref().unwrap();
            let approver = own.ask(&store, "a request").await.unwrap().unwrap();
            let harness: serde_json::Value = serde_json::from_str(&harness.stdout).unwrap();
            [
                harness["result"].as_str().unwrap().to_owned(),
                approver.text,
            ]
        });
        writer.finish();
        ran
    }

    /// What `GET /v1/launchers` says is found, of a Bazhen whose agents get a `PATH` that holds
    /// nothing, and whose login shell, asked for it, gave no answer for `failed`.
    fn none_found(name: &str, failed: Option<crate::env::login::Failed>) -> serde_json::Value {
        let home = TempDir::new(name);
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let env = [("PATH".into(), home.path().as_os_str().to_owned())];
        let rules = &startup.settings.config.env_rules;
        let mut captured = crate::env::capture(&env, rules, jiff::Timestamp::UNIX_EPOCH);
        captured.asked = Some(crate::env::LoginShell {
            shell: "/bin/zsh".to_owned(),
            fallback: failed.map(|why| crate::env::Fallback { why, inside: None }),
        });
        let faked = faked(&startup);
        faked.live.now().launchers.look_in(&captured.env);
        let doctor = Settled::of(crate::doctor::Settings {
            exe: Path::new("/nowhere/target/release/bazhen-daemon"),
            config: &startup.settings,
            install: crate::holder::Install::None("no build".to_owned()),
            capture: &captured,
            asks: Arc::new(crate::testing::Echo),
            live: faked.live.clone(),
            hook: None,
            kept_cli: None,
            notifies: false,
            logout: nowhere(),
        });
        let runner = Runner { doctor, ..faked };
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let (_, mut listed) = runtime().block_on(async {
            let (tracker, stop) = (TaskTracker::new(), CancellationToken::new());
            let started = run_on(&startup, &store, runner, &tracker, &stop, served(&store));
            let (shared, ..) = started.await.ok().unwrap();
            answered(crate::agent_routes::launchers(axum::extract::State(shared))).await
        });
        writer.finish();
        listed["noneFound"].take()
    }

    #[test]
    fn tells_the_page_that_no_program_is_found_and_when_the_login_shell_didn_t_say_where_to_look() {
        let failed = Some(crate::env::login::Failed::TimedOut);
        assert_eq!(
            [
                none_found("none-found", None),
                none_found("no-answer", failed)
            ],
            [
                serde_json::json!({}),
                serde_json::json!({
                    "unanswered": { "shell": "/bin/zsh", "why": "it didn't answer within 10 s" }
                })
            ]
        );
    }

    #[test]
    fn looking_again_has_the_harnesses_commands_and_the_approver_run_in_what_it_found() {
        let ran = own_commands_after("own-look-again", |shared, _| {
            let device = "dev_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b";
            let device = bazhen_protocol::ids::DeviceId::parse(device).unwrap();
            let device = Ok(crate::paired::PairedDevice(device));
            crate::doctor::look_again(axum::extract::State(shared), device)
        });
        assert_eq!(ran, ["1 none", "1 none"]);
    }

    #[test]
    fn a_refresh_leaves_the_harnesses_commands_and_the_approver_in_what_they_had() {
        let ran = own_commands_after("own-refresh", |shared, path| {
            let body = serde_json::json!({ "env": { "PATH": path, "REFRESHED": "1" } });
            crate::doctor::refresh_env(
                axum::extract::State(shared),
                axum::Extension(crate::testing::caller(None)),
                body.to_string().into(),
            )
        });
        assert_eq!(ran, ["none none", "none none"]);
    }

    #[test]
    fn asks_the_login_shell_for_each_who_looks_again_one_after_the_other() {
        use std::sync::atomic::Ordering::SeqCst;
        let slow = Arc::new(Slow::default());
        let asks = Arc::clone(&slow) as Arc<dyn crate::env::Asks>;
        let (answers, envs) = looked_again("look-again-twice", &[], asks, 2, &[]);
        let statuses: Vec<_> = answers.iter().map(|(status, _)| *status).collect();
        assert_eq!((statuses, envs.len()), (vec![200, 200], 2));
        assert_eq!((slow.asked.load(SeqCst), slow.at_once.load(SeqCst)), (2, 0));
    }

    #[test]
    fn a_refresh_waits_for_looking_again_so_the_answer_that_stays_is_to_the_last_question() {
        use std::sync::atomic::Ordering::SeqCst;
        let slow = Arc::new(Slow::default());
        let asks = Arc::clone(&slow) as Arc<dyn crate::env::Asks>;
        let (answers, envs) = looked_again("look-and-refresh", &[], asks, 1, &["REFRESHED"]);
        let statuses: Vec<_> = answers.iter().map(|(status, _)| *status).collect();
        let refreshed: Vec<_> = envs.iter().map(|e| e.contains_key("REFRESHED")).collect();
        assert_eq!((statuses, refreshed), (vec![200, 200], vec![false, true]));
        assert_eq!(slow.at_once.load(SeqCst), 0);
    }

    #[test]
    fn refuses_a_body_that_is_no_environment_in_words_that_quote_none_of_it_and_logs_no_value() {
        let home = TempDir::new("unrefreshed");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let shared = doctored(&startup, &store, &fake);
        let said = crate::testing::Said::default();
        let _logging = said.logging_everything();
        let answers = runtime().block_on(async {
            let mut answers = Vec::new();
            for body in [
                r#"{"env":"SECRET-ONE"}"#,
                r#"{"env":{"K":12345}}"#,
                "SECRET-TWO, no JSON",
                r#"{"env":{"K":"SECRET-THREE"}}"#,
            ] {
                answers.push(answered(refresh(&shared, body)).await);
            }
            answers
        });
        thread.finish();
        let refused = (
            400,
            serde_json::json!({ "error": "invalid_request", "message": "expected { env }" }),
        );
        assert_eq!(
            answers
                .iter()
                .map(|(status, body)| (*status, body.clone()))
                .take(3)
                .collect::<Vec<_>>(),
            [refused.clone(), refused.clone(), refused]
        );
        let logged = said.text();
        assert_eq!(
            (
                answers[3].0,
                fake.state.lock().unwrap().envs.len(),
                logged.contains("SECRET") || logged.contains("12345"),
            ),
            (200, 1, false),
            "{logged}"
        );
    }

    #[test]
    fn fails_doctor_rather_than_list_no_holders_where_it_cant_list_them() {
        let home = TempDir::new("doctor");
        let startup = startup(home.path());
        let path = home.path().join("bazhen.db");
        let (store, thread) =
            crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        let runner = Runner {
            terminals: Arc::new(fake.clone()),
            ..faked(&startup)
        };
        let shells = Shells::new(crate::shells::ShellsDeps {
            reports_waiting: accept::SOCKET_MAX,
            turns: Arc::default(),
            store: store.clone(),
            terminals: runner.terminals,
            budget: runner.budget,
            home: startup.home.clone(),
            shell: runner.shell,
            socket: startup.paths.socket.clone(),
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
            integration: None,
        });
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store)
            .with_shells(Arc::new(shells), runner.doctor);
        let asked = || {
            crate::doctor::doctor(
                axum::extract::State(shared.clone()),
                axum::Extension(crate::testing::caller(None)),
            )
        };
        let answered = runtime().block_on(async {
            let listed = asked().await.status().as_u16();
            fake.set(|state| state.fail_holders = true);
            [listed, asked().await.status().as_u16()]
        });
        thread.finish();
        assert_eq!(answered, [200, 500]);
    }

    /// Runs nothing, answering each command as `codex --version` does, and counts them.
    #[derive(Default)]
    struct CountedRuns(std::sync::Mutex<usize>);

    impl bazhen_harness::RunPort for CountedRuns {
        fn run<'a>(
            &'a self,
            _argv: &'a [String],
            _timeout: Duration,
        ) -> futures_util::future::BoxFuture<
            'a,
            Result<bazhen_harness::Output, bazhen_harness::RunError>,
        > {
            *self.0.lock().unwrap() += 1;
            Box::pin(std::future::ready(Ok(bazhen_harness::Output {
                code: Some(0),
                stdout: "codex-cli 0.166.1\n".to_owned(),
                stderr: String::new(),
            })))
        }
    }

    #[test]
    fn gives_an_agents_doctor_the_codex_run_one_gave_and_runs_one_for_each_the_human_asks() {
        let home = TempDir::new("doctor-callers");
        let startup = startup(home.path());
        let f = crate::testing::agents::setup_with(crate::testing::agents::Setup {
            harnesses: bazhen_harness::compiled(bazhen_harness::HarnessDeps {
                new_session_id: Box::new(|| "session-1".to_owned()),
                hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
                daemon_env: Box::new(|_| None),
                user_env: Box::new(|_| None),
                home: "/home/u".to_owned(),
                read_file: Box::new(|_| None),
                scan_transcript: Box::new(|_, _| false),
                scan_transcript_back: Box::new(|_, _| false),
                list_dir: Box::new(|_| Vec::new()),
                now_ms: Box::new(|| 0),
                daemon_socket: "/run/b.sock".to_owned(),
                real_path: Arc::new(|path| Some(path.to_owned())),
                agent_cli: None,
            }),
            ..crate::testing::agents::Setup::default()
        });
        let runner = Runner {
            terminals: Arc::new(crate::terminals::fake::Fake::default()),
            ..faked(&startup)
        };
        let shells = Shells::new(crate::shells::ShellsDeps {
            reports_waiting: accept::SOCKET_MAX,
            turns: Arc::default(),
            store: f.store.clone(),
            terminals: runner.terminals,
            budget: runner.budget,
            home: startup.home.clone(),
            shell: runner.shell,
            socket: startup.paths.socket.clone(),
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
            integration: None,
        });
        let runs = Arc::new(CountedRuns::default());
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_shells(Arc::new(shells), runner.doctor)
            .with_agents(Arc::clone(&f.agents))
            .with_runs(crate::doctor::Runs::new(
                Arc::clone(&runs) as Arc<dyn bazhen_harness::RunPort>
            ));
        let agent = bazhen_protocol::ids::AgentId::parse("agent_01a2163cb40d7443b57a1c9332a0ea64");
        let ask = |caller: Option<bazhen_protocol::ids::AgentId>| {
            let caller = axum::Extension(crate::testing::caller(caller));
            crate::doctor::doctor(axum::extract::State(shared.clone()), caller)
        };
        let ran = || *runs.0.lock().unwrap();
        let counts = runtime().block_on(async {
            ask(agent.clone()).await;
            ask(agent.clone()).await;
            let agents = ran();
            ask(None).await;
            ask(None).await;
            [agents, ran() - agents]
        });
        assert_eq!(counts, [1, 2]);
    }

    /// The JSON body of an answer read whole.
    fn body_of(answer: &str) -> serde_json::Value {
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {answer}"))
    }

    #[test]
    fn serves_shells_on_its_runtime_and_says_what_runs_them_in_its_health_and_doctor() {
        let home = TempDir::new("shells");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let runner = faked(&startup);
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, Some(runner)).await });
            let open = b"POST /v1/shells HTTP/1.1\r\nhost: x\r\ncontent-type: application/json\r\ncontent-length: 22\r\nconnection: close\r\n\r\n{\"idempotencyKey\":\"o\"}";
            let opened = body_of(&ask(&socket, open).await);
            let doctor = body_of(
                &ask(
                    &socket,
                    b"GET /v1/daemon/doctor HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n",
                )
                .await,
            );
            let health = body_of(
                &ask(
                    &socket,
                    b"GET /v1/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n",
                )
                .await,
            );
            ask(&socket, STOP).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
            assert_eq!(opened["eventIds"].as_array().map(Vec::len), Some(2), "{opened}");
            assert_eq!(
                (
                    &doctor["terminals"]["open"],
                    &doctor["terminals"]["max"],
                    &doctor["holder"]["reason"],
                    &doctor["runtimes"],
                    // Null, not absent: this daemon serves a web client, unbuilt here.
                    doctor["web"].get("app"),
                    &doctor["socket"],
                    &doctor["notifications"],
                ),
                (
                    &serde_json::json!(1),
                    &serde_json::json!(3),
                    &serde_json::json!("no build"),
                    &serde_json::json!([
                        {"kind": "holder", "state": "not-running", "version": "holder/1.4"},
                    ]),
                    Some(&serde_json::Value::Null),
                    &serde_json::json!({"serves": 128, "most": 1024, "openFiles": 640}),
                    &serde_json::json!({"desktop": true}),
                ),
                "{doctor}"
            );
            assert_eq!(
                health["runtimes"],
                serde_json::json!([
                    {"kind": "holder", "state": "not-running", "version": "holder/1.4"},
                ]),
                "{health}"
            );
        });
        writer.finish();
    }

    #[test]
    fn reads_its_shells_foregrounds_each_tick_and_stops_at_once_amid_a_read_that_hangs() {
        let home = TempDir::new("tick");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.home).unwrap();
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        let fake = crate::terminals::fake::Fake::default();
        fake.set(|state| state.hold_reads = Some(Arc::new(tokio::sync::Semaphore::new(0))));
        let runner = Runner {
            terminals: Arc::new(fake.clone()),
            ..faked(&startup)
        };
        let ticking = Serving {
            tick: Duration::from_millis(20),
            ..QUICK
        };
        let reads = || fake.state.lock().unwrap().foreground_reads;
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, ticking, store, Some(runner)).await });
            let open = b"POST /v1/shells HTTP/1.1\r\nhost: x\r\ncontent-type: application/json\r\ncontent-length: 22\r\nconnection: close\r\n\r\n{\"idempotencyKey\":\"o\"}";
            ask(&socket, open).await;
            let deadline = Instant::now() + Duration::from_secs(5);
            while reads() == 0 {
                assert!(Instant::now() < deadline, "no tick read the foregrounds");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let answer = ask(&socket, STOP).await;
            let asked = Instant::now();
            let reason = tokio::time::timeout(Duration::from_secs(5), serving).await;
            let took = asked.elapsed();
            assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
            assert!(
                matches!(reason, Ok(Ok(Ok((Reason::Requested, _))))),
                "{reason:?}"
            );
            assert_eq!(reads(), 1);
            assert!(took < QUICK.drain, "{took:?}");
        });
        writer.finish();
    }

    #[test]
    fn tries_again_on_the_next_tick_a_shell_the_start_couldnt_settle() {
        use crate::terminals::fake::{Held, Reach};
        use bazhen_protocol::shells::TerminalState;
        let h = crate::testing::shells::setup(100);
        crate::testing::paused().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            let at_start = h.state_of(&id);
            let swept = Held::open();
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.unproven.clear();
                state.hold_compatibility = Some(swept.clone());
            });
            let stop = CancellationToken::new();
            let ticking =
                TaskTracker::new().spawn(every_tick(Arc::clone(&h.shells), TICK, stop.clone()));
            swept.reached().await;
            let after_one_tick = h.state_of(&id);
            stop.cancel();
            ticking.await.unwrap();
            assert_eq!(
                (at_start, after_one_tick),
                (Some(TerminalState::Creating), Some(TerminalState::Failed))
            );
        });
    }

    #[test]
    fn stops_at_once_amid_a_tick_trying_again_a_shell_the_start_couldnt_settle() {
        use crate::terminals::fake::{Held, Reach};
        use bazhen_protocol::shells::TerminalState;
        let h = crate::testing::shells::setup(100);
        crate::testing::paused().block_on(async {
            let id = h.opening_unanswered().await;
            h.fake.set(|state| {
                state.reach = Reach::Unreachable;
                state.unproven.insert(id.clone());
            });
            h.shells.reconcile().await.unwrap();
            let read = Held::shut();
            h.fake.set(|state| {
                state.reach = Reach::Answers;
                state.hold_inventory = Some(read.clone());
            });
            let stop = CancellationToken::new();
            let ticking =
                TaskTracker::new().spawn(every_tick(Arc::clone(&h.shells), TICK, stop.clone()));
            read.reached().await;
            stop.cancel();
            let stopped = tokio::time::timeout(TICK, ticking).await;
            assert!(matches!(stopped, Ok(Ok(()))), "{stopped:?}");
            assert_eq!(h.state_of(&id), Some(TerminalState::Creating));
        });
    }

    #[test]
    fn waits_out_its_drain_for_a_connection_still_sending_its_request_then_stops() {
        let home = TempDir::new("drain");
        let startup = startup(home.path());
        let socket = PathBuf::from(&startup.paths.socket);
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            let serving =
                tracker.spawn(async move { bound_listen(&startup, QUICK, store, None).await });
            let mut held = connect(&socket).await;
            held.write_all(b"GET /v1/health HTTP/1.1\r\n")
                .await
                .unwrap();
            let mut stopping = connect(&socket).await;
            // Before the stop is sent, so before the drain can start, however late its answer is
            // read: here 100 ms late, as a test held off the CPU may read it.
            let asked = Instant::now();
            stopping.write_all(STOP).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            let mut answer = Vec::new();
            stopping.read_to_end(&mut answer).await.unwrap();
            let answer = String::from_utf8_lossy(&answer).into_owned();
            let reason = tokio::time::timeout(Duration::from_secs(5), serving).await;
            let took = asked.elapsed();
            assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
            assert!(
                matches!(reason, Ok(Ok(Ok((Reason::Requested, _))))),
                "{reason:?}"
            );
            assert!(took >= QUICK.drain && took < QUICK.drain * 3, "{took:?}");
        });
        writer.finish();
    }

    #[test]
    fn a_signal_stops_with_its_reason_and_one_after_the_stop_ends_the_drain_instead() {
        let (stop, hurry) = (Stop::default(), CancellationToken::new());
        heard(&stop, &hurry, Reason::Sigterm);
        let first = (
            stop.token().is_cancelled(),
            stop.reason(),
            hurry.is_cancelled(),
        );
        heard(&stop, &hurry, Reason::Sigint);
        let second = (stop.reason(), hurry.is_cancelled());
        assert_eq!(first, (true, Some(Reason::Sigterm), false));
        assert_eq!(second, (Some(Reason::Sigterm), true));
    }

    /// How long `drain` takes over a connection that never ends, with `hurry` cancelled after
    /// `hurried`, if at all.
    fn drained_in(within: Duration, hurried: Option<Duration>) -> Duration {
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            tracker.spawn(std::future::pending::<()>());
            tracker.close();
            let hurry = CancellationToken::new();
            if let Some(after) = hurried {
                let hurry = hurry.clone();
                tracker.spawn(async move {
                    tokio::time::sleep(after).await;
                    hurry.cancel();
                });
            }
            let started = Instant::now();
            let bounded =
                tokio::time::timeout(Duration::from_secs(5), drain(&tracker, within, &hurry));
            assert!(bounded.await.is_ok(), "drained for more than 5 s");
            started.elapsed()
        })
    }

    #[test]
    fn drains_for_no_longer_than_its_limit_and_not_at_all_once_hurried() {
        let limit = Duration::from_millis(400);
        let waited = drained_in(limit, None);
        let hurried = drained_in(limit, Some(Duration::from_millis(50)));
        assert!(waited >= limit && waited < limit * 3, "{waited:?}");
        assert!(hurried < limit, "{hurried:?}");
    }

    #[test]
    fn drains_no_longer_than_its_connections_take() {
        runtime().block_on(async {
            let tracker = TaskTracker::new();
            tracker.spawn(tokio::time::sleep(Duration::from_millis(50)));
            tracker.close();
            let started = Instant::now();
            drain(&tracker, Duration::from_secs(5), &CancellationToken::new()).await;
            assert!(started.elapsed() < Duration::from_secs(1));
        });
    }

    #[test]
    fn makes_its_socket_afresh_for_this_user_alone_and_removes_only_that_one() {
        let dir = TempDir::new("socket");
        let path = dir.path().join("bazhen.sock");
        std::fs::write(&path, "left from before").unwrap();
        let (mode, removed, ours, theirs) = runtime().block_on(async {
            let (_listener, ours) = bind_socket(&path).unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            forget_socket(&path, ours);
            let removed = !path.exists();
            let (_replacement, theirs) = bind_socket(&path).unwrap();
            forget_socket(&path, ours);
            (mode, removed, ours, theirs)
        });
        assert_eq!(mode, 0o600);
        assert!(removed);
        assert_ne!(theirs, ours);
        assert!(path.exists());
    }

    #[test]
    fn refuses_to_start_while_a_daemon_answers_on_its_socket() {
        let home = TempDir::new("running");
        let startup = startup(home.path());
        std::fs::create_dir(&startup.paths.run).unwrap();
        std::fs::set_permissions(&startup.paths.run, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&startup.paths.socket).unwrap();
        let answering = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                std::io::Read::read_exact(&mut stream, &mut byte).unwrap();
                asked.push(byte[0]);
            }
            std::io::Write::write_all(
                &mut stream,
                b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
            )
            .unwrap();
        });
        let refused = prepare(&startup, QUICK.drain);
        // Left to end with the test: it waits on a probe forever if prepare never asked.
        drop(answering);
        assert!(
            matches!(&refused, Err(Refused::Running(at)) if *at == startup.paths.socket),
            "{refused:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_to_start_over_a_daemon_that_holds_its_socket_without_answering() {
        let home = TempDir::new("silent");
        let startup = startup(home.path());
        std::fs::create_dir(&startup.paths.run).unwrap();
        std::fs::set_permissions(&startup.paths.run, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let _stuck = crate::testing::FullBacklog::at(Path::new(&startup.paths.socket));
        let refused = prepare(&startup, QUICK.drain);
        assert!(
            matches!(&refused, Err(Refused::Silent { socket, .. }) if *socket == startup.paths.socket),
            "{refused:?}"
        );
    }

    #[test]
    fn ends_the_views_left_open_by_the_daemon_before_it_as_a_restart_and_frees_the_lease() {
        use bazhen_protocol::events::{AttachmentStarted, LeaseGranted, TerminalOpened};
        use bazhen_protocol::ids::{AttachmentId, TerminalId};
        use bazhen_protocol::stream::AttachmentMode;
        use bazhen_store::{Actor, NewEvent, TerminalChange};
        use rusqlite::OptionalExtension;
        let home = TempDir::new("views-left");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.paths.data).unwrap();
        let terminal = TerminalId::mint(1, [3; 16]);
        let laptop = AttachmentId::mint(1, [1; 16]);
        let mut before =
            Store::open(&PathBuf::from(&startup.paths.data).join("bazhen.db")).unwrap();
        before
            .write(|w| -> Result<_, AppendError> {
                let environment = w.local_environment()?;
                w.append(&NewEvent::Terminal {
                    terminal: terminal.clone(),
                    actor: Actor::User,
                    change: TerminalChange::Opened(TerminalOpened {
                        environment_id: environment,
                        cwd: "/home/me".to_owned(),
                        linked_agent_id: None,
                        theme: None,
                        restart_of: None,
                        runtime: Some("holder".to_owned()),
                    }),
                })?;
                w.append(&NewEvent::AttachmentStarted {
                    attachment: laptop.clone(),
                    payload: AttachmentStarted {
                        terminal_id: terminal.clone(),
                        mode: AttachmentMode::Interactive,
                    },
                })?;
                w.append(&NewEvent::LeaseGranted {
                    terminal: terminal.clone(),
                    payload: LeaseGranted {
                        attachment_id: laptop.clone(),
                        epoch: 2,
                    },
                })
            })
            .unwrap();
        drop(before);
        let (_lock, (store, _writer)) = prepare(&startup, QUICK.drain).unwrap();
        let (open, epoch, holder, ended) = runtime().block_on(async {
            store
                .run(move |store| {
                    store.write(|w| -> rusqlite::Result<_> {
                        let holder: Option<String> = w.connection().query_row(
                            "SELECT holder FROM leases WHERE terminal_id = ?",
                            [terminal.as_str()],
                            |row| row.get(0),
                        )?;
                        let ended: Option<String> = w
                            .connection()
                            .query_row(
                                "SELECT payload FROM events WHERE type = 'attachment.ended'
                               AND entity_id = ?",
                                [laptop.as_str()],
                                |row| row.get(0),
                            )
                            .optional()?;
                        Ok((
                            w.reads().open_attachments()?,
                            w.reads().lease_epoch(&terminal)?,
                            holder,
                            ended,
                        ))
                    })
                })
                .await
                .unwrap()
                .unwrap()
        });
        assert_eq!(
            (open, epoch, holder, ended.as_deref()),
            (vec![], 2, None, Some(r#"{"reason":"daemon_restart"}"#))
        );
    }

    #[test]
    fn says_how_many_views_left_open_it_ended_and_nothing_once_none_were() {
        use bazhen_protocol::events::{AttachmentStarted, TerminalOpened};
        use bazhen_protocol::ids::{AttachmentId, TerminalId};
        use bazhen_protocol::stream::AttachmentMode;
        use bazhen_store::{Actor, NewEvent, TerminalChange};
        let said = crate::testing::Said::default();
        let _logging = said.logging();
        let home = TempDir::new("views-counted");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.paths.data).unwrap();
        let terminal = TerminalId::mint(1, [3; 16]);
        let mut before =
            Store::open(&PathBuf::from(&startup.paths.data).join("bazhen.db")).unwrap();
        before
            .write(|w| -> Result<_, AppendError> {
                let environment = w.local_environment()?;
                w.append(&NewEvent::Terminal {
                    terminal: terminal.clone(),
                    actor: Actor::User,
                    change: TerminalChange::Opened(TerminalOpened {
                        environment_id: environment,
                        cwd: "/home/me".to_owned(),
                        linked_agent_id: None,
                        theme: None,
                        restart_of: None,
                        runtime: Some("holder".to_owned()),
                    }),
                })?;
                for n in 1..=2 {
                    w.append(&NewEvent::AttachmentStarted {
                        attachment: AttachmentId::mint(1, [n; 16]),
                        payload: AttachmentStarted {
                            terminal_id: terminal.clone(),
                            mode: AttachmentMode::Interactive,
                        },
                    })?;
                }
                Ok(())
            })
            .unwrap();
        drop(before);
        let said_ended = |said: &crate::testing::Said| {
            said.text()
                .lines()
                .filter(|line| line.contains("views left open"))
                .map(|line| line.split_once("bazhen: ").map(|(_, said)| said.to_owned()))
                .collect::<Vec<_>>()
        };
        let first = prepare(&startup, QUICK.drain).unwrap();
        let after_first = said_ended(&said);
        drop(first);
        prepare(&startup, QUICK.drain).unwrap();
        assert_eq!(
            (after_first, said_ended(&said).len()),
            (
                vec![Some(
                    "ended the views left open by the daemon before it views=2".to_owned()
                )],
                1
            )
        );
    }

    #[test]
    fn refuses_to_start_while_another_daemon_holds_the_lock_though_nothing_answers() {
        let home = TempDir::new("held");
        let startup = startup(home.path());
        std::fs::create_dir(&startup.paths.run).unwrap();
        std::fs::set_permissions(&startup.paths.run, std::fs::Permissions::from_mode(0o700))
            .unwrap();
        let lock_file = lock_of(Path::new(&startup.paths.socket));
        let _held = crate::lock::try_lock(&lock_file).unwrap().unwrap();
        let refused = prepare(&startup, QUICK.drain);
        assert!(
            matches!(&refused, Err(Refused::Held { lock, socket })
                if *lock == lock_file && *socket == startup.paths.socket),
            "{refused:?}"
        );
        assert!(!Path::new(&startup.paths.data).join("bazhen.db").exists());
    }

    /// The names of what is in `dir`, sorted.
    fn listed(dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// `startup` with its data folder at `data`.
    fn on_data(mut startup: Startup, data: &Path) -> Startup {
        startup.paths.data = data.to_string_lossy().into_owned();
        startup.paths.notebook = data.join("notebook").to_string_lossy().into_owned();
        startup
    }

    #[test]
    fn a_start_on_another_socket_refuses_a_data_folder_in_use_and_changes_nothing_in_it() {
        let [home, other] = ["folder-first", "folder-second"].map(TempDir::new);
        let first = startup(home.path());
        let data = first.paths.data.clone();
        let locks = hold(&first.paths, first.uid, QUICK.drain).unwrap();
        // What a start that opens the folder would move, and make anew.
        std::fs::create_dir(Path::new(&data).join("bank")).unwrap();
        std::fs::write(Path::new(&data).join("bank/plan.md"), "kept").unwrap();
        let before = listed(&data);
        let second = on_data(startup(other.path()), Path::new(&data));
        let refused = prepare(&second, QUICK.drain).map(|_| ());
        let after = listed(&data);
        // The refused start keeps neither lock: it starts once the first has let go of the folder.
        drop(locks);
        let started = prepare(&second, QUICK.drain).map(|_| ());
        assert!(
            matches!(&refused, Err(Refused::InUse { folder: named, .. }) if *named == data),
            "{refused:?}"
        );
        assert_eq!(before, ["bank", "bazhen.lock"]);
        assert_eq!(after, before);
        assert!(!Path::new(&second.paths.state).join("port").exists());
        assert!(started.is_ok(), "{started:?}");
    }

    #[test]
    fn a_data_folder_reached_through_a_link_is_the_folder_it_links_to() {
        let [home, other] = ["folder-real", "folder-link"].map(TempDir::new);
        let first = startup(home.path());
        let _locks = hold(&first.paths, first.uid, QUICK.drain).unwrap();
        let link = other.path().join("linked");
        std::os::unix::fs::symlink(&first.paths.data, &link).unwrap();
        let second = on_data(startup(other.path()), &link);
        let refused = prepare(&second, QUICK.drain).map(|_| ());
        assert!(
            matches!(&refused, Err(Refused::InUse { .. })),
            "{refused:?}"
        );
        assert_eq!(listed(&first.paths.data), ["bazhen.lock"]);
    }

    #[test]
    fn says_which_folder_is_in_use_and_what_reaches_the_bazhen_there_as_a_shell_takes_it() {
        let said = |by| {
            Refused::InUse {
                folder: "/d".to_owned(),
                by,
            }
            .to_string()
        };
        let socket = "/run/it's $me/bazhen.sock".to_owned();
        assert_eq!(
            [
                said(InUse::Running {
                    socket: socket.clone()
                }),
                said(InUse::Held {
                    socket: Some(socket)
                }),
                said(InUse::Held { socket: None }),
                said(InUse::Io(rustix::io::Errno::NOTSUP.into())),
            ],
            [
                r"bazhen won't start: another Bazhen uses the data folder /d. It has a socket of its own, so a plain `bazhen stop` may not reach it. To stop it: BAZHEN_SOCKET='/run/it'\''s $me/bazhen.sock' bazhen stop".to_owned(),
                r"bazhen won't start: another Bazhen uses the data folder /d, and doesn't answer: it may be starting, stopping or stuck. Try again in a moment. To see how it is: BAZHEN_SOCKET='/run/it'\''s $me/bazhen.sock' bazhen doctor. If that still says it isn't running, its socket was removed: end its `bazhen-daemon` process, then start again. Its agents and shells keep running, and a start with the same socket finds them".to_owned(),
                "bazhen won't start: another Bazhen uses the data folder /d, and doesn't say on which socket: it may be starting or stopping, or it couldn't write that down. Try again in a moment".to_owned(),
                format!(
                    "bazhen won't start: it can't lock the data folder /d: {}",
                    std::io::Error::from(rustix::io::Errno::NOTSUP)
                ),
            ]
        );
    }

    #[test]
    fn a_start_beside_a_daemon_whose_socket_was_removed_says_to_end_its_process() {
        let home = TempDir::new("folder-socketless");
        let startup = startup(home.path());
        let _locks = hold(&startup.paths, startup.uid, QUICK.drain).unwrap();
        // The lock beside the socket goes with it, so the next start takes one of its own there.
        std::fs::remove_dir_all(&startup.paths.run).unwrap();
        let refused = prepare(&startup, QUICK.drain).map(|_| ());
        let said = refused.map_err(|err| err.to_string()).unwrap_err();
        let (_, helps) = said.split_once("To see how it is: ").unwrap_or_default();
        assert_eq!(
            helps,
            format!(
                "BAZHEN_SOCKET='{}' bazhen doctor. If that still says it isn't running, its socket \
                 was removed: end its `bazhen-daemon` process, then start again. Its agents and \
                 shells keep running, and a start with the same socket finds them",
                startup.paths.socket
            ),
            "{said}"
        );
    }

    #[test]
    fn refuses_a_data_folder_it_cant_lock_naming_it_and_makes_no_database() {
        let home = TempDir::new("folder-unlockable");
        let startup = startup(home.path());
        std::fs::create_dir_all(folder_lock(&startup.paths)).unwrap();
        let refused = prepare(&startup, QUICK.drain).map(|_| ());
        let said = refused.map_err(|err| err.to_string()).unwrap_err();
        let names = format!(
            "bazhen won't start: it can't lock the data folder {}: ",
            startup.paths.data
        );
        assert!(said.starts_with(&names), "{said}");
        assert_eq!(listed(&startup.paths.data), ["bazhen.lock"]);
    }

    #[test]
    fn exits_75_only_when_another_daemon_held_the_lock_and_1_for_every_other_refusal() {
        let refused = [
            Refused::Held {
                lock: PathBuf::from("bazhen.sock.lock"),
                socket: "bazhen.sock".to_owned(),
            },
            Refused::Running("bazhen.sock".to_owned()),
            Refused::Silent {
                socket: "bazhen.sock".to_owned(),
                seen: "timed out".to_owned(),
            },
            Refused::InUse {
                folder: "data".to_owned(),
                by: InUse::Held { socket: None },
            },
            Refused::Said("bazhen can't listen".to_owned()),
        ];
        assert_eq!(
            refused.map(|r| r.exit_code()),
            [
                ExitCode::from(75),
                ExitCode::FAILURE,
                ExitCode::FAILURE,
                ExitCode::FAILURE,
                ExitCode::FAILURE
            ]
        );
    }

    #[test]
    fn refuses_to_start_on_a_database_it_cant_open() {
        let home = TempDir::new("store");
        let startup = startup(home.path());
        std::fs::create_dir_all(Path::new(&startup.paths.data).join("bazhen.db")).unwrap();
        let refused = prepare(&startup, QUICK.drain);
        assert!(
            matches!(&refused, Err(Refused::Said(said)) if said.contains("bazhen.db")),
            "{refused:?}"
        );
    }

    const NEWER: bazhen_store::Migration = bazhen_store::Migration {
        name: "2999-01-01-newer",
        sql: "CREATE TABLE newer (id INTEGER) STRICT;",
        run: None,
    };

    /// A home whose database this build has run on, and its path.
    fn ran_before(home: &TempDir) -> (Startup, PathBuf) {
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.paths.data).unwrap();
        let db = Path::new(&startup.paths.data).join("bazhen.db");
        let segments: Vec<_> = startup.layers.iter().map(Layer::segment).collect();
        drop(Store::open_layered(&db, &segments).unwrap());
        (startup, db)
    }

    #[test]
    fn refuses_a_newer_builds_database_naming_the_copy_to_go_back_to_and_the_devices_to_revoke() {
        let home = TempDir::new("newer");
        let (startup, db) = ran_before(&home);
        let segments: Vec<_> = startup.layers.iter().map(Layer::segment).collect();
        let newer: Vec<_> = bazhen_store::MIGRATIONS
            .iter()
            .copied()
            .chain([NEWER])
            .collect();
        drop(Store::open_segments(&db, &newer, &segments).unwrap());
        let copy = bazhen_store::copy_to_go_back_to(&db, &segments).unwrap();
        let said = prepare(&startup, QUICK.drain).unwrap_err().to_string();
        std::fs::remove_file(&copy).unwrap();
        let without = prepare(&startup, QUICK.drain).unwrap_err().to_string();
        assert!(
            said.contains(NEWER.name)
                && said.contains(&format!("copy {} to {}", copy.display(), db.display()))
                && said.contains("revoke again each device")
                && !said.contains('\n'),
            "{said}"
        );
        assert!(
            without.contains("no copy this build can open") && !without.contains("go back to"),
            "{without}"
        );
    }

    #[test]
    fn refuses_to_upgrade_a_database_it_cant_copy_saying_why_and_that_it_changed_nothing() {
        let home = TempDir::new("uncopied");
        let (startup, db) = ran_before(&home);
        let last = bazhen_store::MIGRATIONS.last().unwrap().name;
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute("DELETE FROM migrations WHERE name = ?1", [last])
            .unwrap();
        std::fs::create_dir(db.with_file_name("bazhen-before-upgrade.partial")).unwrap();
        let said = prepare(&startup, QUICK.drain).unwrap_err().to_string();
        assert!(
            said.contains("bazhen-before-upgrade.partial")
                && said.contains("File exists")
                && said.contains("The database is unchanged"),
            "{said}"
        );
    }

    #[test]
    fn says_a_failed_upgrade_was_undone_and_the_build_before_it_then_starts() {
        const FAILS: bazhen_store::Migration = bazhen_store::Migration {
            name: "2999-01-02-fails",
            sql: "SELECT * FROM nowhere;",
            run: None,
        };
        let home = TempDir::new("undone");
        let (startup, db) = ran_before(&home);
        let segments: Vec<_> = startup.layers.iter().map(Layer::segment).collect();
        let newer: Vec<_> = bazhen_store::MIGRATIONS
            .iter()
            .copied()
            .chain([NEWER, FAILS])
            .collect();
        let err = Store::open_segments(&db, &newer, &segments).unwrap_err();
        let copy = bazhen_store::copy_to_go_back_to(&db, &segments).unwrap();
        let said = unopened(&err, &db, &segments);
        assert!(
            said.contains("no such table: nowhere")
                && said.contains("start the build you ran before")
                && said.contains(&copy.display().to_string())
                && !said.contains('\n'),
            "{said}"
        );
        let before = Store::open_layered(&db, &segments);
        assert!(before.is_ok(), "{before:?}");
    }

    #[test]
    fn names_the_copy_when_a_start_fails_after_it_upgraded_the_database() {
        let home = TempDir::new("upgraded-then-failed");
        let startup = startup(home.path());
        std::fs::create_dir_all(&startup.paths.data).unwrap();
        let db = Path::new(&startup.paths.data).join("bazhen.db");
        let (_, older) = bazhen_store::MIGRATIONS.split_last().unwrap();
        drop(Store::open_with(&db, older).unwrap());
        std::fs::create_dir_all(&startup.paths.run).unwrap();
        let agents = Path::new(&startup.paths.run).join("agents");
        std::fs::write(&agents, "not a folder").unwrap();
        let first = prepare(&startup, QUICK.drain).unwrap_err().to_string();
        let again = prepare(&startup, QUICK.drain).unwrap_err().to_string();
        let copy = bazhen_store::copy_to_go_back_to(&db, &[]).unwrap();
        assert!(
            first.contains(&format!("copy {} to {}", copy.display(), db.display()))
                && first.contains("revoke again each device"),
            "{first}"
        );
        assert!(first.starts_with(&again) && again != first, "{again}");
    }

    /// The hub, as far as the route drives it, saying only whether it was closed.
    #[derive(Default)]
    struct Closed(std::sync::atomic::AtomicBool);

    impl crate::stream_route::Views for Closed {
        fn join(
            &self,
            _: bazhen_protocol::ids::TerminalId,
            _: crate::stream::hub::Viewer,
            _: bazhen_holder_proto::body::Size,
            _: Option<bazhen_protocol::stream::Resumes>,
        ) -> crate::terminals::Answer<
            'static,
            Result<crate::stream::hub::Attachment, crate::stream::hub::JoinError>,
        > {
            Box::pin(std::future::ready(Err(
                crate::stream::hub::JoinError::Ended,
            )))
        }

        fn write(&self, _: &bazhen_protocol::ids::TerminalId, _: &AttachmentId, _: &[u8]) {}

        fn engage(&self, _: &bazhen_protocol::ids::TerminalId, _: &AttachmentId) {}

        fn declare_epoch(&self, _: &bazhen_protocol::ids::TerminalId, _: &AttachmentId, _: u64) {}

        fn show(&self, _: &bazhen_protocol::ids::TerminalId, _: &AttachmentId, _: bool) {}

        fn resize(
            &self,
            _: &bazhen_protocol::ids::TerminalId,
            _: &AttachmentId,
            _: bazhen_holder_proto::body::Size,
        ) {
        }

        fn leave(
            &self,
            _: &bazhen_protocol::ids::TerminalId,
            _: &AttachmentId,
            _: crate::stream::hub::LeaveReason,
        ) {
        }

        fn close(&self) {
            self.0.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    type AttachmentId = bazhen_protocol::ids::AttachmentId;

    // Sandbox-only by name alone: end_terminals also shuts the shells' terminals down, which the
    // signal scan follows to a holder's close; with no shells and a stub hub it signals nothing.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn closes_every_stream_even_when_it_is_told_to_hurry() {
        bazhen_test_signal::require_sandbox().unwrap();
        runtime().block_on(async {
            let views = Arc::new(Closed::default());
            let streams = crate::stream_route::Streams {
                views: Arc::clone(&views) as Arc<dyn crate::stream_route::Views>,
                running: Arc::new(|_| Box::pin(std::future::ready(Ok(true)))),
                protocol_id: Arc::from("build"),
                closing: crate::stream::closing::ClosingBudget::new(
                    crate::stream::closing::MAX_CLOSING_BYTES,
                ),
                tasks: TaskTracker::new(),
                hub: TaskTracker::new(),
            };
            let hurry = CancellationToken::new();
            hurry.cancel();
            let deadline = Deadline::within(Duration::from_mins(1), CancellationToken::new());
            end_terminals(Some(streams), None, &deadline, &hurry).await;
            assert!(views.0.load(std::sync::atomic::Ordering::Acquire));
        });
    }

    #[test]
    fn sweeps_the_token_and_prompt_files_no_agent_will_run_on_again_before_it_serves() {
        let home = TempDir::new("sweep");
        let startup = startup(home.path());
        let run = Path::new(&startup.paths.run);
        let (agents, prompts) = (run.join("agents"), run.join("prompts"));
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::create_dir_all(&prompts).unwrap();
        let unknown = "agent_0190a1b2c3d47abc8def0123456789ad";
        let files = [
            agents.join(format!("{unknown}.0a.token")),
            prompts.join(format!("{unknown}.md")),
        ];
        for file in &files {
            std::fs::write(file, "x").unwrap();
        }
        let (_lock, (store, writer)) = prepare(&startup, QUICK.drain).unwrap();
        drop(store);
        writer.finish();
        assert_eq!(files.map(|file| file.exists()), [false, false]);
    }

    #[test]
    fn refuses_to_start_on_a_token_or_prompt_directory_it_cant_keep_private() {
        for dir in ["agents", "prompts"] {
            let home = TempDir::new("sweep-link");
            let startup = startup(home.path());
            std::fs::create_dir_all(home.path().join("elsewhere")).unwrap();
            std::fs::create_dir_all(&startup.paths.run).unwrap();
            std::os::unix::fs::symlink(
                home.path().join("elsewhere"),
                Path::new(&startup.paths.run).join(dir),
            )
            .unwrap();
            let refused = prepare(&startup, QUICK.drain);
            assert!(
                matches!(&refused, Err(Refused::Said(said)) if said.contains(dir) && said.contains("symlink")),
                "{dir}: {refused:?}"
            );
        }
    }
}
