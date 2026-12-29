//! The settings that count as soon as `config.toml` is applied, as they are now, and what applies
//! it. Every other setting is what the daemon started with until it is started again.
//!
//! An apply reads the whole file, builds every setting in force from it, and then swaps them all in
//! one step, so nobody reads one from before beside one from after. A file with a mistake changes
//! nothing. What the owner confirmed is held elsewhere: a program or a launcher whose entry changed
//! here isn't used until they confirm it again, as after a restart.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use axum::extract::State;
use axum::response::{IntoResponse as _, Response};
use bazhen_client::paths::Inputs;
use bazhen_harness::Harnesses;
use bazhen_protocol::agents::HarnessId;
use bazhen_protocol::daemon::{ApplyConfigResponse, ReloadConfigResponse};
use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::names::LauncherName;

use crate::config::check::read;
use crate::config::{
    ApproverSettings, Config, InvalidConfig, NamedComputers, NamedLauncher, NamedLaunchers,
    NamedPlugins, NamedPrograms, RemindAt, Settings, notebook_of, regular_config_bytes,
};
use crate::keep::Rule;
use crate::keys::KEYS;
use crate::launchers::Launchers;
use crate::paired::{NotPaired, PairedDevice};
use crate::routes::{Shared, internal};

/// The settings that count at once, all of one moment.
#[derive(Debug, Default)]
pub(crate) struct InForce {
    /// Whether there was a config file.
    pub(crate) found: bool,
    pub(crate) programs: NamedPrograms,
    /// What the file says of plugins, whose folders are read again after it is applied.
    pub(crate) plugins: NamedPlugins,
    /// The other computers the file names, each used only as the human connected it.
    pub(crate) computers: NamedComputers,
    /// The human's key bindings, as they are served.
    pub(crate) keys: Arc<KeysResponse>,
    pub(crate) launchers: Launchers,
    /// How the automatic approver is asked, from the next request on.
    pub(crate) approver: ApproverSettings,
    /// How long the human is asked about a permission request that comes from now on before the
    /// answer is no. None, and they are asked until they answer.
    pub(crate) deny_after: Option<Duration>,
    /// When an agent's memory is nearly full.
    pub(crate) remind_at: RemindAt,
    /// The size a launch that names none has its harness compact at.
    pub(crate) shorten_at: Option<u32>,
    pub(crate) desktop_notifications: bool,
    /// `computer.name`: what the person calls this computer.
    pub(crate) computer_name: Option<String>,
    /// `[[keep]]`: which files' old versions are kept, and no others.
    pub(crate) keep: Arc<[Rule]>,
}

impl InForce {
    pub(crate) fn of(config: &Config, found: bool, launchers: Launchers) -> Self {
        Self {
            found,
            programs: config.programs.clone(),
            plugins: config.plugins.clone(),
            computers: config.computers.clone(),
            keys: Arc::new(config.keys.served()),
            launchers,
            approver: config.approver.clone(),
            deny_after: config.deny_after,
            remind_at: config.remind_at,
            shorten_at: config.shorten_at,
            desktop_notifications: config.desktop_notifications,
            computer_name: config.computer_name.clone(),
            keep: config.keep.clone().into(),
        }
    }

    /// The settings that aren't as they were `before`, by name.
    fn changed(&self, before: &Self) -> Vec<String> {
        let single = [
            ("memory.remind_at", self.remind_at != before.remind_at),
            ("memory.shorten_at", self.shorten_at != before.shorten_at),
            (
                "notifications.desktop",
                self.desktop_notifications != before.desktop_notifications,
            ),
            ("computer.name", self.computer_name != before.computer_name),
            ("keep", self.keep != before.keep),
            (
                "approver.harness",
                self.approver.harness() != before.approver.harness(),
            ),
            (
                "approver.model",
                self.approver.model != before.approver.model,
            ),
            (
                "approver.launcher",
                self.approver.launcher != before.approver.launcher,
            ),
            (
                "permissions.deny_after_minutes",
                self.deny_after != before.deny_after,
            ),
            (KEYS, self.keys != before.keys),
        ];
        let (now, was) = (&self.programs.named, &before.programs.named);
        let programs: BTreeSet<_> = now.keys().chain(was.keys()).collect();
        let programs = programs
            .into_iter()
            .filter(|name| now.get(*name) != was.get(*name))
            .map(|name| format!("programs.{name}"));
        let (now, was) = (&self.plugins.named, &before.plugins.named);
        let plugins: BTreeSet<_> = now.keys().chain(was.keys()).collect();
        let plugins = plugins
            .into_iter()
            .filter(|name| now.get(*name) != was.get(*name))
            .map(|name| format!("plugins.{name}"));
        let (now, was) = (&self.computers.named, &before.computers.named);
        let computers: BTreeSet<_> = now.keys().chain(was.keys()).collect();
        let computers = computers
            .into_iter()
            .filter(|name| now.get(*name) != was.get(*name))
            .map(|name| format!("computers.{name}"));
        let launchers = self.launchers.changed(&before.launchers);
        named(&single)
            .chain(programs)
            .chain(plugins)
            .chain(computers)
            .chain(launchers.iter().map(launcher))
            .collect()
    }
}

fn named(settings: &[(&str, bool)]) -> impl Iterator<Item = String> {
    settings
        .iter()
        .filter(|(_, differs)| *differs)
        .map(|(name, _)| (*name).to_owned())
}

fn launcher(name: &LauncherName) -> String {
    format!("launchers.{name}")
}

/// The settings in force, which an apply replaces as one. Whoever needs two that belong together
/// takes both from one [`Live::now`].
#[derive(Debug, Clone, Default)]
pub(crate) struct Live(Arc<RwLock<Arc<InForce>>>);

impl Live {
    pub(crate) fn new(now: InForce) -> Self {
        Self(Arc::new(RwLock::new(Arc::new(now))))
    }

    pub(crate) fn now(&self) -> Arc<InForce> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn replace(&self, now: InForce) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(now);
    }

    /// The rules old versions are kept by, asked for at each look: the config file's as they are
    /// then.
    pub(crate) fn keeping(self) -> impl Fn() -> Arc<[Rule]> {
        move || Arc::clone(&self.now().keep)
    }
}

/// Where a mistake in the config file is, never what it says, which may quote a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// Counted from 1.
    pub(crate) line: Option<usize>,
    /// The setting it is in, by its path; none for a key that isn't one, which may be anything.
    pub(crate) setting: Option<String>,
}

/// What of the config file doesn't count, as the last apply found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Pending {
    /// Whether there is a file that couldn't be read, which has no mistake to place.
    pub(crate) unread: bool,
    /// Any of which kept the whole file from counting.
    pub(crate) mistakes: Vec<Place>,
    /// The settings that wait for a restart.
    pub(crate) after_restart: Vec<String>,
}

/// What applies the config file to the daemon that runs.
#[derive(Debug)]
pub(crate) struct Applier {
    pub(crate) live: Live,
    /// What the daemon found its settings from, the environment it started in among it.
    pub(crate) inputs: Inputs,
    pub(crate) env: fn(&str) -> Option<String>,
    /// The settings it started with, which those that need a restart still are.
    pub(crate) started: Settings,
    pub(crate) harnesses: Arc<Harnesses>,
    /// Held through an apply, so two at once can't leave the older file in force.
    pub(crate) applying: Mutex<()>,
    pub(crate) pending: Mutex<Pending>,
}

impl Applier {
    /// Puts into force what the config file says now of the settings that count at once, and says
    /// which others wait for a restart; with a mistake in the file, says that and changes nothing.
    pub(crate) fn apply(&self) -> ApplyConfigResponse {
        let _one_at_a_time = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        let (answer, pending) = self.put();
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = pending;
        answer
    }

    /// What of the file last applied doesn't count; nothing before the first apply.
    pub(crate) fn pending(&self) -> Pending {
        let pending = self.pending.lock();
        pending.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn put(&self) -> (ApplyConfigResponse, Pending) {
        let refused = |mistakes: Vec<String>, pending: Pending| {
            tracing::warn!(
                "bazhen: config.toml has {} mistakes, so nothing of it was applied",
                mistakes.len()
            );
            let answer = ApplyConfigResponse {
                applied: Vec::new(),
                after_restart: Vec::new(),
                mistakes,
            };
            (answer, pending)
        };
        let mistaken = |mistakes| Pending {
            mistakes,
            ..Pending::default()
        };
        let (report, config) = match read(&self.inputs, &self.env, regular_config_bytes) {
            Ok(read) => read,
            Err(InvalidConfig(message)) => {
                let unread = Pending {
                    unread: true,
                    ..Pending::default()
                };
                return refused(vec![message], unread);
            }
        };
        let Some(config) = config else {
            let said = report.to_string().lines().map(str::to_owned).collect();
            return refused(said, mistaken(report.places()));
        };
        let notebook = match notebook_of(&self.inputs, &config) {
            Ok(notebook) => notebook,
            Err(InvalidConfig(message)) => {
                return refused(vec![message], mistaken(vec![Place::default()]));
            }
        };
        let (launchers, held) = hold_back(
            &self.started.config.launchers,
            config.launchers.clone(),
            |tool| self.runs_a_server(tool),
        );
        let before = self.live.now();
        let launchers = before.launchers.naming(&launchers, &self.harnesses);
        let after = InForce::of(&config, report.found(), launchers);
        let held: Vec<_> = held.iter().map(launcher).collect();
        let mut applied = after.changed(&before);
        applied.retain(|name| !held.contains(name));
        self.live.replace(after);
        let moved = ("notebook.path", notebook != self.started.paths.notebook);
        let after_restart: Vec<_> = named(&[moved])
            .chain(waiting(&config, &self.started))
            .chain(held)
            .collect();
        tracing::info!(
            "bazhen: config.toml was applied: [{}] count now, [{}] after a restart",
            applied.join(", "),
            after_restart.join(", ")
        );
        let pending = Pending {
            after_restart: after_restart.clone(),
            ..Pending::default()
        };
        let answer = ApplyConfigResponse {
            applied,
            after_restart,
            mistakes: Vec::new(),
        };
        (answer, pending)
    }

    /// Whether `tool` talks to a server of its own, which the daemon has for each launcher only
    /// from its start.
    fn runs_a_server(&self, tool: HarnessId) -> bool {
        self.harnesses
            .get(tool)
            .is_some_and(|harness| harness.session().is_some())
    }
}

/// `read` with each launcher that starts a server, or did when the daemon `started`, held back where
/// what it runs changed since, with the names of those. One whose server the start began stays as it was: the
/// command that runs is the start's, so another shown here would have the owner confirm one that
/// isn't it. Any other has no server, so nothing starts through it until the daemon starts again.
fn hold_back(
    started: &NamedLaunchers,
    mut read: NamedLaunchers,
    runs_a_server: impl Fn(HarnessId) -> bool,
) -> (NamedLaunchers, Vec<LauncherName>) {
    let runs = |entry: Option<&Result<NamedLauncher, String>>| {
        let entry = entry.map(Result::as_ref);
        entry.map(|entry| entry.map(|read| (read.tool, read.command.clone())).ok())
    };
    let names: BTreeSet<_> = started.named.keys().chain(read.named.keys()).collect();
    let held: Vec<_> = names
        .into_iter()
        .filter(|name| {
            let (was, now) = (started.named.get(*name), read.named.get(*name));
            let serves = [was, now]
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| runs_a_server(entry.tool));
            serves && runs(was) != runs(now)
        })
        .cloned()
        .collect();
    for name in &held {
        let was = match started.named.get(name) {
            Some(Ok(was)) if runs_a_server(was.tool) => Ok(was.clone()),
            _ => Err("it counts once Bazhen is started again".to_owned()),
        };
        read.named.insert(name.clone(), was);
    }
    (read, held)
}

/// The settings of `config` that count after a restart and aren't as the daemon `started`, by name.
/// Each field is named here, so a new one must be given its place.
fn waiting(config: &Config, settings: &Settings) -> impl Iterator<Item = String> + use<> {
    let started = &settings.config;
    let Config {
        port,
        env_rules,
        login_shell,
        external_origins,
        retype_last_command,
        start_deadline_ms,
        max_open_terminals,
        history_lines,
        terminal_caps,
        // By where it leads, which `BAZHEN_NOTEBOOK` may say.
        notebook: _,
        // In force at once.
        desktop_notifications: _,
        computer_name: _,
        keep: _,
        remind_at: _,
        shorten_at: _,
        programs: _,
        plugins: _,
        computers: _,
        keys: _,
        launchers: _,
        approver: _,
        deny_after: _,
        // The environment's alone, which doesn't change while the daemon runs.
        web_port: _,
        // Of the others.
        external_origins_from: _,
    } = config;
    let caps = &started.terminal_caps;
    let settings = [
        (
            "daemon.port",
            port.unwrap_or(settings.unnamed_port) != settings.port(),
        ),
        ("agents.shell", *login_shell != started.login_shell),
        (
            "agents.start_deadline_seconds",
            *start_deadline_ms != started.start_deadline_ms,
        ),
        ("agents.env", *env_rules != started.env_rules),
        (
            "terminals.max_open",
            *max_open_terminals != started.max_open_terminals,
        ),
        (
            "terminals.memory_max",
            terminal_caps.terminal != caps.terminal,
        ),
        (
            "terminals.total_memory_max",
            terminal_caps.total != caps.total,
        ),
        ("terminals.swap_max", terminal_caps.swap != caps.swap),
        (
            "terminals.history_lines",
            *history_lines != started.history_lines,
        ),
        (
            "web.external_origins",
            *external_origins != started.external_origins,
        ),
        (
            "shells.retype_last_command",
            *retype_last_command != started.retype_last_command,
        ),
    ];
    named(&settings).collect::<Vec<_>>().into_iter()
}

/// `POST /v1/config/apply`, on the socket alone: applies the config file as it is now.
pub(crate) async fn apply(State(shared): State<Shared>) -> Response {
    match applied(shared).await {
        Ok(answer) => axum::Json(answer).into_response(),
        Err(failed) => internal(&failed),
    }
}

/// `POST /v1/config/reload`, over HTTP alone: the same, for a paired device, which is told where a
/// mistake is by the `config` view and never what it says.
pub(crate) async fn reload(
    State(shared): State<Shared>,
    device: Result<PairedDevice, NotPaired>,
) -> Response {
    if let Err(refused) = device {
        return refused.into_response();
    }
    match applied(shared).await {
        Ok(answer) => axum::Json(ReloadConfigResponse {
            applied: answer.mistakes.is_empty(),
        })
        .into_response(),
        Err(failed) => internal(&failed),
    }
}

/// What became of applying the file, once the open pages are told to read again.
async fn applied(shared: Shared) -> Result<ApplyConfigResponse, String> {
    let applier = shared
        .applier
        .ok_or("the config applied to a daemon that runs no terminals")?;
    let answer = tokio::task::spawn_blocking(move || applier.apply())
        .await
        .map_err(|err| crate::joined::said(&err))?;
    // No event says it, and the open pages show the programs and what of the file doesn't count.
    shared.hooks.approvals.nudge.nudge();
    // Nor what reads the plugins' folders, which a refused file leaves as they were read.
    if answer.mistakes.is_empty() {
        shared.plugins.read_again();
    }
    // Nor what dials the computers it names.
    shared.lines.settle();
    Ok(answer)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::applier_on;
