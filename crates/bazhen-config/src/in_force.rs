//! The settings that count as soon as `config.toml` is applied, as they are now, and what applies
//! it. Every other setting is what the daemon started with until it is started again.
//!
//! An apply reads the whole file, builds every setting in force from it, and then swaps them all in
//! one step, so nobody reads one from before beside one from after. A file with a mistake changes
//! nothing. What the owner confirmed is held elsewhere: a plugin or a launcher whose entry changed
//! here isn't used until they confirm it again, as after a restart.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use bazhen_client::paths::Inputs;
use bazhen_harness::Harnesses;
use bazhen_protocol::agents::{HarnessDefaults, HarnessId, LaunchersResponse};
use bazhen_protocol::daemon::ApplyConfigResponse;
use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::names::{Effort, LauncherName, ModelName};
use bazhen_protocol::worktrees::BranchPattern;

use crate::config::check::read;
use crate::config::{
    ApproverSettings, Config, InvalidConfig, NamedLauncher, NamedLaunchers, NamedPlugins, RemindAt,
    Settings, notebook_of, regular_config_bytes,
};
use crate::keep::Rule;
use crate::keys::KEYS;
use crate::launchers::{Found, Launchers, Started, starts_on};

/// The settings that count at once, all of one moment.
#[derive(Debug, Default)]
pub struct InForce {
    /// Whether there was a config file.
    pub found: bool,
    /// What the file says of plugins, whose folders are read again after it is applied.
    pub plugins: NamedPlugins,
    /// The human's key bindings, as they are served.
    pub keys: Arc<KeysResponse>,
    pub launchers: Launchers,
    /// What new sessions of each harness by itself start on, for those the file names.
    pub harnesses: Vec<HarnessDefaults>,
    /// How the automatic approver is asked, from the next request on.
    pub approver: ApproverSettings,
    /// How long the human is asked about a permission request that comes from now on before the
    /// answer is no. None, and they are asked until they answer.
    pub deny_after: Option<Duration>,
    /// When an agent's memory is nearly full.
    pub remind_at: RemindAt,
    /// The size a launch that names none has its harness compact at.
    pub shorten_at: Option<u32>,
    pub desktop_notifications: bool,
    /// `[[keep]]`: which files' old versions are kept, and no others.
    pub keep: Arc<[Rule]>,
    /// How the branch of a worktree made from now on is named.
    pub worktree_branch: BranchPattern,
}

impl InForce {
    pub fn of(config: &Config, found: bool, launchers: Launchers) -> Self {
        Self {
            found,
            plugins: config.plugins.clone(),
            keys: Arc::new(config.keys.served()),
            launchers,
            harnesses: config.harnesses.clone(),
            approver: config.approver.clone(),
            deny_after: config.deny_after,
            remind_at: config.remind_at,
            shorten_at: config.shorten_at,
            desktop_notifications: config.desktop_notifications,
            keep: config.keep.clone().into(),
            worktree_branch: config.worktree_branch.clone(),
        }
    }

    /// What a new session of `harness` starts on, through the launcher `found` or by itself: the
    /// `model` and `effort` its launch names, else those the file names for that launcher alone, or
    /// for that harness.
    pub fn starts_on(
        &self,
        harness: HarnessId,
        found: Option<&Found>,
        model: Option<&ModelName>,
        effort: Option<&Effort>,
    ) -> (Option<ModelName>, Option<Effort>) {
        if let Some(found) = found {
            return found.starts_on(model, effort);
        }
        let own = self.harnesses.iter().find(|own| own.harness == harness);
        let own = own.map(|own| (own.model.as_ref(), own.effort.as_ref()));
        starts_on(own.unwrap_or_default(), model, effort)
    }

    /// What `config.toml` says of launchers, as [`Launchers::listed`] lists them, and of harnesses.
    pub fn listed(&self, started: &Started) -> LaunchersResponse {
        LaunchersResponse {
            harnesses: self.harnesses.clone(),
            ..self.launchers.listed(started)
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
            (
                "worktrees.branch",
                self.worktree_branch != before.worktree_branch,
            ),
            (KEYS, self.keys != before.keys),
        ];
        let (now, was) = (&self.plugins.named, &before.plugins.named);
        let plugins: BTreeSet<_> = now.keys().chain(was.keys()).collect();
        let plugins = plugins
            .into_iter()
            .filter(|name| now.get(*name) != was.get(*name))
            .map(|name| format!("plugins.{name}"));
        let launchers = self.launchers.changed(&before.launchers);
        let own = |of: &Self, id| of.harnesses.iter().find(|own| own.harness == id).cloned();
        let harnesses = HarnessId::ALL.into_iter();
        let harnesses = harnesses
            .filter(|id| own(self, *id) != own(before, *id))
            .map(|id| format!("harnesses.{}", id.as_str()));
        named(&single)
            .chain(plugins)
            .chain(launchers.iter().map(launcher))
            .chain(harnesses)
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
pub struct Live(Arc<RwLock<Arc<InForce>>>);

impl Live {
    pub fn new(now: InForce) -> Self {
        Self(Arc::new(RwLock::new(Arc::new(now))))
    }

    pub fn now(&self) -> Arc<InForce> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn replace(&self, now: InForce) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(now);
    }

    /// The rules old versions are kept by, asked for at each look: the config file's as they are
    /// then.
    pub fn keeping(self) -> impl Fn() -> Arc<[Rule]> {
        move || Arc::clone(&self.now().keep)
    }
}

/// Where a mistake in the config file is, never what it says, which may quote a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// Counted from 1.
    pub line: Option<usize>,
    /// The setting it is in, by its path; none for a key that isn't one, which may be anything.
    pub setting: Option<String>,
}

/// What of the config file doesn't count, as the last apply found it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pending {
    /// Whether there is a file that couldn't be read, which has no mistake to place.
    pub unread: bool,
    /// Any of which kept the whole file from counting.
    pub mistakes: Vec<Place>,
    /// The settings that wait for a restart.
    pub after_restart: Vec<String>,
}

/// What applies the config file to the daemon that runs.
#[derive(Debug)]
pub struct Applier {
    pub live: Live,
    /// What the daemon found its settings from, the environment it started in among it.
    pub inputs: Inputs,
    pub env: fn(&str) -> Option<String>,
    /// The settings it started with, which those that need a restart still are.
    pub started: Settings,
    pub harnesses: Arc<Harnesses>,
    /// Held through an apply, so two at once can't leave the older file in force.
    pub applying: Mutex<()>,
    pub pending: Mutex<Pending>,
}

impl Applier {
    /// Puts into force what the config file says now of the settings that count at once, and says
    /// which others wait for a restart; with a mistake in the file, says that and changes nothing.
    pub fn apply(&self) -> ApplyConfigResponse {
        let _one_at_a_time = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        let (answer, pending) = self.put();
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = pending;
        answer
    }

    /// What of the file last applied doesn't count; nothing before the first apply.
    pub fn pending(&self) -> Pending {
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
        keep: _,
        remind_at: _,
        shorten_at: _,
        plugins: _,
        keys: _,
        launchers: _,
        harnesses: _,
        approver: _,
        deny_after: _,
        worktree_branch: _,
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

#[cfg(test)]
mod tests;
