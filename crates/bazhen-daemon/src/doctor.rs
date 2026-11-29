//! `GET /v1/daemon/doctor` (`socket/routes.ts`): what `bazhen doctor` shows of the daemon, its
//! settings, its terminals and the holders they run on, and the environment it captured.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_harness::{BoxFuture, ChannelPort, Output, RunError, RunPort};
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::daemon::{
    AgentShell, AgentsSettings, CapturedEnv, Codex, ConfigFile, DoctorResponse, EnvSource,
    HookClient, OriginsFrom, Pairing, PairingMode, RuntimeHealthReport, SocketConnections, Web,
};
use bazhen_protocol::nullable::Nullable;
use bazhen_protocol::record::Record;

use crate::budget::Counts;
use crate::callers::{Caller, caller_of};
use crate::env::Capture;
use crate::holder::{Install, holder_doctor};
use crate::hook_link::InstalledHook;
use crate::routes::{Shared, internal};

/// What doctor says that is settled once the daemon starts.
#[derive(Debug, Clone)]
pub(crate) struct Settled {
    pub(crate) hook_client: HookClient,
    pub(crate) config: ConfigFile,
    pub(crate) agents: AgentsSettings,
    pub(crate) web: Web,
    /// Where the web client's build is, which doctor names once it is served.
    pub(crate) bundle: crate::web::Bundle,
    pub(crate) install: Install,
    pub(crate) env: CapturedEnv,
    /// Where doctor finds the `bazhen` the agents run, read as it is asked.
    pub(crate) agent_cli: crate::agent_cli::Lookup,
    /// Whether the daemon tells who calls it over loopback HTTP, as it found once it started.
    pub(crate) http_callers: Option<bazhen_protocol::daemon::HttpCallers>,
    /// How many connections the socket serves, as the daemon sized it to start.
    pub(crate) socket: Option<SocketConnections>,
}

/// What the start-up settings say, for [`Settled`].
#[derive(Debug)]
pub(crate) struct Settings<'a> {
    pub(crate) exe: &'a Path,
    pub(crate) config: &'a crate::config::Settings,
    pub(crate) install: Install,
    pub(crate) capture: &'a Capture,
    /// The hook client this start installed, or none when none is built.
    pub(crate) hook: Option<&'a InstalledHook>,
}

/// The hook client agents run beside this daemon: the copy of `bazhen-hook` this start
/// installed, or, before one is built, the curl script in the crate's source.
fn hook_client(exe: &Path, hook: Option<&InstalledHook>) -> HookClient {
    if let Some(hook) = hook {
        return HookClient {
            path: hook.client.to_string_lossy().into_owned(),
            fallback: false,
        };
    }
    let dir = exe.parent().unwrap_or_else(|| Path::new("/"));
    HookClient {
        path: dir
            .join("../../crates/bazhen-hook/bazhen-hook.sh")
            .to_string_lossy()
            .into_owned(),
        fallback: true,
    }
}

impl Settled {
    pub(crate) fn of(settings: Settings<'_>) -> Self {
        let config = &settings.config.config;
        let capture = settings.capture;
        Self {
            hook_client: hook_client(settings.exe, settings.hook),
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
                allow_insecure_origins: config.allow_insecure_origins,
                pairing: Some(Pairing {
                    mode: match config.pairing {
                        crate::config::PairingMode::Auto => PairingMode::Auto,
                        crate::config::PairingMode::Always => PairingMode::Always,
                    },
                    required: config.pairing_required,
                }),
                // Read as doctor is asked, since a build needs no restart.
                app: Nullable::Absent,
                app_refused: None,
                // This daemon has no LAN listener yet, so says nothing of one, as a daemon older
                // than it.
                lan: Nullable::Absent,
            },
            bundle: crate::web::Bundle::of(settings.exe, rustix::process::getuid().as_raw()),
            install: settings.install,
            env: CapturedEnv {
                captured_at: capture.at.clone(),
                source: EnvSource::Start,
                kept: u64::try_from(capture.env.len()).unwrap_or(u64::MAX),
                removed: Record::new(capture.removed.clone()),
            },
            agent_cli: crate::agent_cli::Lookup::of(&capture.env, settings.exe),
            // Found once the daemon calls itself, after its settings are read.
            http_callers: None,
            // Sized as the daemon starts to serve.
            socket: None,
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
/// own, and a command that failed is run again for whoever asks after.
pub(crate) struct Runs {
    port: Arc<dyn RunPort>,
    slots: StdMutex<HashMap<Vec<String>, Arc<Slot>>>,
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
        }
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

/// Doctor's Codex block: the version of the app-server its channel last shook hands with, and of
/// the CLI the agents run. None where the daemon doesn't serve Codex, or runs no agents.
async fn codex(shared: &Shared, agent: bool) -> Option<Codex> {
    let (Some(agents), Some(runs)) = (&shared.agents, &shared.runs) else {
        return None;
    };
    let harness = agents.harnesses().get(HarnessId::Codex)?;
    let channel = agents
        .channel(HarnessId::Codex)
        .ok()
        .flatten()
        .map(|channel| channel as &dyn ChannelPort);
    let found = harness.doctor(channel, &runs.asked(agent)).await?;
    Some(Codex {
        daemon: found.server,
        cli: found.cli,
        tool_calls: found.tool_calls.map_or(Nullable::Null, Nullable::Value),
    })
}

/// What doctor shows now: the runtime and its holders read as it is asked.
pub(crate) async fn doctor(
    State(shared): State<Shared>,
    caller: Option<axum::Extension<Caller>>,
) -> Response {
    let (Some(shells), Some(settled)) = (&shared.shells, &shared.doctor) else {
        return internal(&"doctor asked of a daemon that runs no terminals");
    };
    let counts = shared
        .store
        .run(|store| -> rusqlite::Result<Counts> {
            let reads = store.reads();
            Ok(Counts {
                open: reads.open_terminals()?,
                starting: reads.starting_terminals()?,
            })
        })
        .await;
    let counts = match counts {
        Ok(Ok(counts)) => counts,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let terminals = shells.terminals();
    // A doctor that can't list the holders fails, as `holderDoctor` throws.
    let holders = match terminals.holders().await {
        Ok(holders) => holders,
        Err(why) => return internal(&format!("the holders can't be listed: {why}")),
    };
    // Doctor lists each runtime's workarounds, none included.
    let runtimes = crate::holder::routed(terminals.health().await)
        .into_iter()
        .map(|mut report: RuntimeHealthReport| {
            report.workarounds.get_or_insert_with(Vec::new);
            report
        })
        .collect();
    let mut settled = settled.as_ref().clone();
    let bundle = settled.bundle.clone();
    let lookup = settled.agent_cli.clone();
    let (app, agent_cli) = match tokio::task::spawn_blocking(move || {
        (crate::web::app(&bundle, &bundle.state()), lookup.read())
    })
    .await
    {
        Ok(read) => read,
        Err(err) => return internal(&err),
    };
    (settled.web.app, settled.web.app_refused) = app;
    let codex = codex(&shared, caller_of(caller).is_some()).await;
    let answer = DoctorResponse {
        app_version: shared.health.app_version.clone(),
        protocol_id: shared.health.protocol_id.clone(),
        runtimes,
        hook_client: settled.hook_client,
        // This daemon reads its callers without the peer reader's program, so says nothing of
        // one, as a daemon older than it.
        peer_reader: Nullable::Absent,
        agent_cli: Some(agent_cli),
        config: settled.config,
        agents: settled.agents,
        codex,
        web: Some(settled.web),
        notifications: None,
        terminals: Some(shells.budget().report(counts)),
        holder: Some(holder_doctor(&settled.install, holders)),
        containment: Some(terminals.containment()),
        http_callers: settled.http_callers,
        socket: settled.socket,
        env: settled.env,
    };
    axum::Json(answer).into_response()
}

#[cfg(test)]
mod tests;
