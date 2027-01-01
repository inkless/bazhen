//! Where everything lives and how the daemon is configured, as the TypeScript daemon read it: each
//! setting from the environment, then `config.toml`, then the default. The file is strict: a key
//! it doesn't know, or a value it doesn't take, refuses to start, naming the file and the key, with
//! the words the TypeScript daemon used; only `[plugins]` doesn't ([`NamedPlugins`]).
//! `packages/protocol/fixtures/config/` holds what that daemon made of each case, and this one is
//! held to it.

pub mod check;
pub mod js;
mod launchers;
mod schema;
mod sizes;

#[cfg(test)]
mod documented;
#[cfg(test)]
mod fixture;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_client::paths::{self, Inputs, Paths};
use bazhen_client::{Unread, read_regular};
use bazhen_protocol::agents::{HarnessDefaults, HarnessId};
use bazhen_protocol::names::{LauncherName, ModelName};
use bazhen_protocol::stream::HISTORY_LINES;
use bazhen_protocol::text::{is_origin, is_plain_remote};
use bazhen_protocol::worktrees::BranchPattern;
use toml::de::DeTable;

pub use check::line;
pub use check::{Mistake, mistakes};
pub use launchers::{NamedLauncher, NamedLaunchers};

use crate::keep::Rule;
use crate::keys::ReadKeys;
use crate::port;

/// Everything the daemon starts from: where it lives, how it is configured, and which file said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub paths: Paths,
    pub config: Config,
    pub config_file: ConfigFile,
    /// The port where none is named: the one a first start kept, else 6226.
    pub unnamed_port: u16,
}

impl Settings {
    /// The port the daemon serves on.
    pub fn port(&self) -> u16 {
        self.config.port.unwrap_or(self.unnamed_port)
    }
}

/// The config file read, and whether it was there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFile {
    pub path: String,
    pub found: bool,
}

/// How the daemon is configured, once the environment, the file and the defaults are resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The port named by `BAZHEN_PORT` or `daemon.port`, which nothing replaces.
    pub port: Option<u16>,
    /// `BAZHEN_WEB_PORT`: the web app's dev server's port, whose pages may act. Only
    /// `make daemon-dev` sets it.
    pub web_port: Option<u16>,
    /// `notebook.path`, from the file only; [`paths::resolve`] ranks it below the flag and
    /// `BAZHEN_NOTEBOOK`.
    pub notebook: Option<String>,
    pub env_rules: EnvRules,
    /// With `agents.shell = "login"`, the shell every agent starts through; otherwise none.
    pub login_shell: Option<String>,
    /// Origins the user's own route to the daemon presents, such as a tunnel's domain, which join
    /// the Host and Origin allowlists.
    pub external_origins: Vec<String>,
    /// Where they came from, for the start-up log and `bazhen doctor`; none when there are none.
    pub external_origins_from: Option<OriginsFrom>,
    /// Whether what needs the human is shown on the host's desktop when no dashboard is.
    pub desktop_notifications: bool,
    /// Whether shells report each line they run, for a restart to type the last one back. Off
    /// unless the user turns it on: a line can hold a secret.
    pub retype_last_command: bool,
    /// `memory.remind_at`: when an agent's memory is nearly full.
    pub remind_at: RemindAt,
    /// `memory.shorten_at`: the size a launch that names none has its harness compact at. None,
    /// and the harness decides.
    pub shorten_at: Option<u32>,
    /// `[[keep]]`: which files' old versions are kept, and no others.
    pub keep: Vec<Rule>,
    /// `agents.start_deadline_seconds`, in ms: how long a harness has to come up.
    pub start_deadline_ms: u64,
    /// `terminals.max_open`: past it, a new agent or shell is refused.
    pub max_open_terminals: u64,
    /// `terminals.history_lines`: the history each new terminal keeps.
    pub history_lines: u32,
    pub terminal_caps: TerminalCaps,
    pub plugins: NamedPlugins,
    /// `[keys]`. As with `[plugins]`, nothing in it refuses to start: what can't be used is skipped.
    pub keys: ReadKeys,
    /// The commands of the user's own that agents can be started through.
    pub launchers: NamedLaunchers,
    /// `[harnesses]`: what new sessions of each harness start on by itself, for those it names.
    pub harnesses: Vec<HarnessDefaults>,
    pub approver: ApproverSettings,
    /// `permissions.deny_after_minutes`: how long the human is asked about a permission request
    /// before the answer is no. None, and they are asked until they answer.
    pub deny_after: Option<Duration>,
    /// `worktrees.branch`: how the branch of a new worktree is named.
    pub worktree_branch: BranchPattern,
}

/// `[approver]`: who the automatic approver is, and how it is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApproverSettings {
    /// `approver.harness`: Claude Code when none.
    pub harness: Option<HarnessId>,
    /// `approver.model`, by the harness's name for it: the approver's own choice when none.
    pub model: Option<ModelName>,
    /// `approver.launcher`: one of `[launchers]`, in place of the harness's program on the `PATH`.
    pub launcher: Option<LauncherName>,
}

impl ApproverSettings {
    pub fn harness(&self) -> HarnessId {
        self.harness.unwrap_or(HarnessId::ClaudeCode)
    }
}

/// Whether anything is at `path`, a link to nothing too.
pub(crate) fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// What is said of a `[programs]` in the file, whatever it holds, where it is named.
pub const PROGRAMS_DO_NOTHING: &str = "it does nothing now: plugins took its place, for alerts and \
     for labels on links. Delete these lines.";

/// `[plugins]`: what differs of a plugin from its folder being in the config directory's own, and
/// what is wrong with the table itself. Nothing in it refuses to start: a plugin the human confirmed
/// runs on whatever an edit here says, so an edit mustn't take the daemon down either.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NamedPlugins {
    /// Each name, with what its entry says or why it can't be used.
    pub named: BTreeMap<String, Result<NamedPlugin, String>>,
    pub problem: Option<String>,
    /// Whether the file has a `[programs]`, of which [`PROGRAMS_DO_NOTHING`] is said.
    pub has_programs: bool,
}

/// A plugin as its entry has it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NamedPlugin {
    /// Where it is kept, as written: absolute, or under the user's home as `~/`. None, and it is in
    /// the config directory.
    pub folder: Option<String>,
    /// The files it makes, each a project and a path in it.
    pub pages: Vec<String>,
}

/// Where `path`, as the file writes one, leads: under `home` where it starts with `~/`.
pub fn under_home(home: &Path, path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(under) => home.join(under),
        None => PathBuf::from(path),
    }
}

/// `agents.env`: the variables kept from agents, and those let through.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnvRules {
    pub deny: Vec<String>,
    pub passthrough: Vec<String>,
}

/// When an agent's memory is nearly full, by what its context holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemindAt {
    /// This many tokens.
    Tokens(u64),
    /// This many hundredths, 1 to 99, of what it may hold before it is shortened.
    Percent(u8),
    /// 80% of what it may hold, or 60,000 tokens before its end where that is earlier, never
    /// below half.
    Auto,
}

impl RemindAt {
    /// The tokens at which a memory that may hold `whole` is nearly full.
    pub fn tokens(self, whole: u64) -> u64 {
        match self {
            Self::Tokens(at) => at,
            Self::Percent(percent) => whole.saturating_mul(percent.into()) / 100,
            Self::Auto => {
                let share = whole.saturating_mul(80) / 100;
                let early = whole.saturating_sub(60_000);
                share.min(early).max(whole / 2)
            }
        }
    }
}

impl Default for RemindAt {
    /// Leaves an agent room to act on the reminder.
    fn default() -> Self {
        Self::Auto
    }
}

/// The memory caps terminals get, as systemd's `MemoryMax=` and `MemorySwapMax=` take them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCaps {
    /// `terminals.memory_max`: each terminal's.
    pub terminal: String,
    /// `terminals.total_memory_max`: all terminals' together.
    pub total: String,
    /// `terminals.swap_max`: each terminal's swap.
    pub swap: String,
}

/// Where the external origins came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginsFrom {
    /// `BAZHEN_EXTERNAL_ORIGINS`.
    Environment,
    /// `web.external_origins`.
    Config,
}

/// `agents.shell`: whether agents start directly, or through the user's login shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Direct,
    Login,
}

/// `web.listen`: loopback only, or the LAN too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    Loopback,
    Lan,
}

/// What `config.toml` says, key by key; `None` where it says nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileConfig {
    /// `daemon.port`.
    pub port: Option<u16>,
    /// `notebook.path`, absolute.
    pub notebook: Option<String>,
    /// `notifications.desktop`.
    pub desktop_notifications: Option<bool>,
    /// `shells.retype_last_command`.
    pub retype_last_command: Option<bool>,
    /// `memory.remind_at`.
    pub remind_at: Option<RemindAt>,
    /// `memory.shorten_at`, in tokens.
    pub shorten_at: Option<u32>,
    /// `[[keep]]`.
    pub keep: Option<Vec<Rule>>,
    /// `agents.shell`.
    pub shell: Option<Shell>,
    /// `agents.start_deadline_seconds`.
    pub start_deadline_seconds: Option<u64>,
    /// `agents.env.deny`.
    pub env_deny: Option<Vec<String>>,
    /// `agents.env.passthrough`.
    pub env_passthrough: Option<Vec<String>>,
    /// `terminals.max_open`.
    pub max_open: Option<u64>,
    /// `terminals.memory_max`.
    pub memory_max: Option<String>,
    /// `terminals.total_memory_max`.
    pub total_memory_max: Option<String>,
    /// `terminals.swap_max`.
    pub swap_max: Option<String>,
    /// `terminals.history_lines`.
    pub history_lines: Option<u32>,
    /// `web.external_origins`, each an origin.
    pub external_origins: Option<Vec<String>>,
    /// `web.listen`.
    pub listen: Option<Listen>,
    /// `[plugins]`.
    pub plugins: NamedPlugins,
    /// `[keys]`.
    pub keys: ReadKeys,
    /// `launchers`.
    pub launchers: NamedLaunchers,
    /// `[harnesses]`.
    pub harnesses: Vec<HarnessDefaults>,
    /// `[approver]`.
    pub approver: ApproverSettings,
    /// `permissions.deny_after_minutes`.
    pub deny_after_minutes: Option<u32>,
    /// `worktrees.branch`.
    pub worktree_branch: Option<BranchPattern>,
}

/// A configuration the daemon can't start with; the message names the file or variable, and the
/// key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InvalidConfig(pub String);

/// The port the daemon serves on when neither `BAZHEN_PORT` nor `daemon.port` says, and a first start
/// kept no other.
pub const DEFAULT_PORT: u16 = 6226;
// Twenty-odd agents with a shell or two each, well under macOS's 511 PTYs.
const DEFAULT_MAX_OPEN_TERMINALS: u64 = 100;
// One agent's build may need half the machine; all of them together must leave the rest of it.
const DEFAULT_TERMINAL_MEMORY: &str = "50%";
const DEFAULT_TOTAL_MEMORY: &str = "80%";
// A runaway at its memory cap would otherwise go on into swap, stalling every terminal before the
// kernel killed it.
const DEFAULT_TERMINAL_SWAP: &str = "0";
const DEFAULT_START_DEADLINE_SECONDS: u64 = 60;
/// The most history a holder keeps, as `HOLDER_MAX_HISTORY_LINES` in packages/protocol.
const HOLDER_MAX_HISTORY_LINES: u32 = 100_000;
/// 21 hours: well under the time a harness's hook is held for.
const DENY_AFTER_MINUTES_MAX: u32 = 21 * 60;
const CONFIG_FILE: &str = "config.toml";

/// Why `web.listen = "lan"`, `web.lan_port` and `web.lan_allow` are refused, after the key: this
/// daemon serves loopback only, which another machine reaches through a port forwarded to it over
/// SSH. The forward keeps the daemon's port, since the Host allowlist takes only its own loopback
/// address and port.
pub const LOOPBACK_ONLY: &str = "this daemon serves loopback only; to reach it from another machine, forward a port over SSH to its loopback address, on the same port: ssh -L <port>:127.0.0.1:<port> <host> (bazhen docs remote)";

/// Why `web.allow_insecure_origins` and its variable are refused, after the name.
pub const HTTPS_ONLY: &str = "a browser pairs only over https, or at a loopback address: remove this setting, and serve each external origin over https (bazhen docs remote)";

/// Why `web.pairing` and its variable are refused, after the name; each then says how to be rid of
/// it.
const EVERY_BROWSER_PAIRS: &str = "every browser pairs now, so there is nothing to set.";

/// Why `runtime.default = "tmux"` is refused, after the key.
pub const NOT_A_RUNTIME: &str = "tmux is not a runtime of this daemon; its terminals run on bazhen-holder: set runtime.default = \"holder\", or remove it";

/// The settings a config file's bytes hold, read as the TypeScript daemon read them: as UTF-8,
/// with any byte that isn't replaced, then as TOML, then key by key.
///
/// # Errors
///
/// [`InvalidConfig`] naming `file`: with its line for TOML that doesn't parse, an integer
/// JavaScript can't hold or a leap second; for a key the file doesn't take, or a value its key
/// doesn't, with the first such key.
pub fn parse_config(file: &str, bytes: &[u8]) -> Result<FileConfig, InvalidConfig> {
    let text = String::from_utf8_lossy(bytes);
    let table = document(&text).map_err(|Mistake { line, message, .. }| {
        InvalidConfig(match line {
            Some(line) => format!("{file}:{line}: {message}"),
            None => format!("{file}: {message}"),
        })
    })?;
    let (config, issues) = schema::file_config(&table);
    match issues.into_iter().next() {
        None => Ok(config),
        Some(issue) => Err(InvalidConfig(format!("{file}: {}", issue.message))),
    }
}

/// `text` as TOML, or the first thing that keeps it from being any: what doesn't parse, or else an
/// integer JavaScript can't hold or a leap second. It is said by the parser's message alone, with
/// the line's number.
fn document(text: &str) -> Result<DeTable<'_>, Mistake> {
    let mistake = |at: Option<usize>, why: &str| Mistake {
        line: at.map(|at| line(text, at)),
        setting: None,
        message: format!("Invalid TOML document: {why}"),
    };
    let (table, errors) = DeTable::parse_recoverable(text);
    let broken = |err: &toml::de::Error| !schema::rolls_over(text, err);
    if let Some(err) = errors.into_iter().find(broken) {
        return Err(mistake(err.span().map(|span| span.start), err.message()));
    }
    let table = table.into_inner();
    match schema::first_unreadable(&table) {
        None => Ok(table),
        Some((at, why)) => Err(mistake(Some(at), why)),
    }
}

/// The file's settings, or `None` when there is no file.
fn read_config_file(file: &str) -> Result<Option<FileConfig>, InvalidConfig> {
    config_bytes(file)?
        .map(|bytes| parse_config(file, &bytes))
        .transpose()
}

/// What the file holds, or `None` when there is none.
fn config_bytes(file: &str) -> Result<Option<Vec<u8>>, InvalidConfig> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(InvalidConfig(format!("{file}: {err}"))),
    }
}

/// The largest `config.toml` a running daemon applies, in bytes; a larger one is refused whole.
pub(crate) const APPLIED_MAX: u64 = 1024 * 1024;

/// The same for a daemon that runs. Only a regular file is read, so one that never ends, or never
/// answers, can't hold it up.
pub(crate) fn regular_config_bytes(file: &str) -> Result<Option<Vec<u8>>, InvalidConfig> {
    match read_regular(Path::new(file), APPLIED_MAX) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(Unread::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(InvalidConfig(format!("{file}: {err}"))),
    }
}

/// The variable `name` read by `parse`, or `None` when it is unset or empty.
fn from_env<T>(
    env: &dyn Fn(&str) -> Option<String>,
    name: &str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<Option<T>, InvalidConfig> {
    match env(name) {
        None => Ok(None),
        Some(raw) if raw.is_empty() => Ok(None),
        Some(raw) => parse(&raw)
            .map(Some)
            .map_err(|message| InvalidConfig(format!("{name}={raw}: {message}"))),
    }
}

/// A port in variable `name`, read as `BAZHEN_PORT` is.
fn port_from_env(
    env: &dyn Fn(&str) -> Option<String>,
    name: &str,
) -> Result<Option<u16>, InvalidConfig> {
    from_env(env, name, |raw| schema::port_number(js::number(raw)))
}

/// Refuses the dev server's port when it is the daemon's own. Two servers can't share a port, and
/// the daemon would admit the pages of whichever took it.
fn refuse_shared_port(daemon: u16, web: Option<u16>) -> Result<(), InvalidConfig> {
    if web == Some(daemon) {
        return Err(InvalidConfig(format!(
            "BAZHEN_WEB_PORT={daemon}: the daemon itself serves on this port: give the dev server another"
        )));
    }
    Ok(())
}

/// Each setting from the environment, then the file, then the default. CLI flags reach it as the
/// environment (`bazhen --port` sets `BAZHEN_PORT`).
///
/// # Errors
///
/// [`InvalidConfig`] for a variable that holds a value its setting doesn't take, the dev
/// server's port that is the daemon's own, a login shell with no absolute `SHELL`, an external
/// origin that isn't one or is plain HTTP to another host, or
/// `web.listen = "lan"`, checked in that order with the ports first; before them all,
/// `BAZHEN_BANK`, the notebook's variable under its former name.
pub fn resolve_config(
    file: &FileConfig,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Config, InvalidConfig> {
    if env("BAZHEN_BANK").is_some() {
        return Err(InvalidConfig(
            "BAZHEN_BANK: the bank is now the notebook: set BAZHEN_NOTEBOOK instead".to_owned(),
        ));
    }
    let port = port_from_env(env, "BAZHEN_PORT")?.or(file.port);
    let web_port = port_from_env(env, "BAZHEN_WEB_PORT")?;
    refuse_shared_port(port.unwrap_or(DEFAULT_PORT), web_port)?;
    let listen = from_env(env, "BAZHEN_WEB_LISTEN", schema::listen)?
        .or(file.listen)
        .unwrap_or(Listen::Loopback);
    if listen == Listen::Lan {
        return Err(InvalidConfig(format!("web.listen: {LOOPBACK_ONLY}")));
    }
    let shell = from_env(env, "BAZHEN_AGENTS_SHELL", schema::shell)?
        .or(file.shell)
        .unwrap_or(Shell::Direct);
    let login_shell = login_shell(shell, env("SHELL"))?;
    let origins = external_origins(file, env)?;
    if env("BAZHEN_PAIRING").is_some_and(|set| !set.is_empty()) {
        return Err(InvalidConfig(format!(
            "BAZHEN_PAIRING: {EVERY_BROWSER_PAIRS} Unset it."
        )));
    }
    Ok(Config {
        port,
        web_port,
        notebook: file.notebook.clone(),
        env_rules: EnvRules {
            deny: file.env_deny.clone().unwrap_or_default(),
            passthrough: file.env_passthrough.clone().unwrap_or_default(),
        },
        login_shell,
        desktop_notifications: file.desktop_notifications.unwrap_or(true),
        retype_last_command: file.retype_last_command.unwrap_or(false),
        remind_at: file.remind_at.unwrap_or_default(),
        shorten_at: file.shorten_at,
        keep: file.keep.clone().unwrap_or_default(),
        start_deadline_ms: file
            .start_deadline_seconds
            .unwrap_or(DEFAULT_START_DEADLINE_SECONDS)
            .saturating_mul(1000),
        max_open_terminals: file.max_open.unwrap_or(DEFAULT_MAX_OPEN_TERMINALS),
        history_lines: file.history_lines.unwrap_or(HISTORY_LINES),
        terminal_caps: TerminalCaps {
            terminal: file
                .memory_max
                .clone()
                .unwrap_or_else(|| DEFAULT_TERMINAL_MEMORY.to_owned()),
            total: file
                .total_memory_max
                .clone()
                .unwrap_or_else(|| DEFAULT_TOTAL_MEMORY.to_owned()),
            swap: file
                .swap_max
                .clone()
                .unwrap_or_else(|| DEFAULT_TERMINAL_SWAP.to_owned()),
        },
        external_origins: origins.origins,
        external_origins_from: origins.from,
        plugins: file.plugins.clone(),
        keys: file.keys.clone(),
        launchers: file.launchers.clone(),
        harnesses: file.harnesses.clone(),
        approver: file.approver.clone(),
        deny_after: file
            .deny_after_minutes
            .map(|minutes| Duration::from_mins(minutes.into())),
        worktree_branch: file.worktree_branch.clone().unwrap_or_default(),
    })
}

struct ExternalOrigins {
    origins: Vec<String>,
    from: Option<OriginsFrom>,
}

/// The external origins, from the environment over the file, each checked as the dev server does.
fn external_origins(
    file: &FileConfig,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<ExternalOrigins, InvalidConfig> {
    let from_variable: Vec<String> = env("BAZHEN_EXTERNAL_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(bazhen_protocol::text::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect();
    let from_file = file.external_origins.clone().unwrap_or_default();
    let (origins, from) = if !from_variable.is_empty() {
        (from_variable, Some(OriginsFrom::Environment))
    } else if !from_file.is_empty() {
        (from_file, Some(OriginsFrom::Config))
    } else {
        (Vec::new(), None)
    };
    if env("BAZHEN_ALLOW_INSECURE_ORIGINS").is_some_and(|set| !set.is_empty()) {
        return Err(InvalidConfig(format!(
            "BAZHEN_ALLOW_INSECURE_ORIGINS: {HTTPS_ONLY}"
        )));
    }
    let named = if from == Some(OriginsFrom::Environment) {
        "BAZHEN_EXTERNAL_ORIGINS"
    } else {
        "web.external_origins"
    };
    if let Some(problem) = origins_problem(&origins) {
        return Err(InvalidConfig(format!("{named}: {problem}")));
    }
    Ok(ExternalOrigins { origins, from })
}

/// Why `origins` can't be admitted, or `None` when every one can. None may be plain HTTP to
/// another host: a browser makes no key for a page from there, so none could pair.
fn origins_problem(origins: &[String]) -> Option<String> {
    if let Some(bad) = origins.iter().find(|o| !is_origin(o)) {
        return Some(format!(
            "{bad} must be an origin, such as https://bazhen.example.com"
        ));
    }
    origins
        .iter()
        .find(|o| is_plain_remote(o))
        .map(|plain| format!("{plain} is plain HTTP to another host; use https"))
}

/// The login shell to start agents through, which must be the user's own, by absolute path.
fn login_shell(shell: Shell, user_shell: Option<String>) -> Result<Option<String>, InvalidConfig> {
    match (shell, user_shell) {
        (Shell::Direct, _) => Ok(None),
        (Shell::Login, Some(user)) if user.starts_with('/') => Ok(Some(user)),
        (Shell::Login, user) => Err(InvalidConfig(format!(
            "agents.shell is \"login\", but SHELL is {}",
            user.as_deref().unwrap_or("unset")
        ))),
    }
}

fn locate(inputs: &Inputs) -> Result<Paths, InvalidConfig> {
    paths::resolve(inputs).map_err(|e| InvalidConfig(e.to_string()))
}

/// Where the notebook is with `config` read.
pub(crate) fn notebook_of(inputs: &Inputs, config: &Config) -> Result<String, InvalidConfig> {
    let located = locate(&Inputs {
        config_notebook: config.notebook.clone(),
        ..inputs.clone()
    });
    Ok(located?.notebook)
}

/// Where everything lives before the config file is read, and that file's path.
fn config_file(inputs: &Inputs) -> Result<(Paths, String), InvalidConfig> {
    let located = locate(inputs)?;
    let path = format!("{}/{CONFIG_FILE}", located.config);
    Ok((located, path))
}

/// Where everything lives and how the daemon is configured. The config file sits in the config
/// directory, which itself never comes from the file; the file can then move the notebook.
///
/// # Errors
///
/// [`InvalidConfig`] when `--home` or `BAZHEN_HOME` isn't absolute (with
/// [`paths::RelativeHome`]'s words), when the config file can't be read or holds what
/// [`parse_config`] refuses, when [`resolve_config`] refuses the result, or, where no port is
/// named, when the kept one can't be read or is the dev server's.
pub fn load_settings(
    inputs: &Inputs,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Settings, InvalidConfig> {
    let (located, path) = config_file(inputs)?;
    let file = read_config_file(&path)?;
    let config = resolve_config(file.as_ref().unwrap_or(&FileConfig::default()), env)?;
    let paths = match &config.notebook {
        None => located,
        Some(notebook) => locate(&Inputs {
            config_notebook: Some(notebook.clone()),
            ..inputs.clone()
        })?,
    };
    let unnamed_port = match port::kept(Path::new(&paths.state)) {
        Ok(kept) => kept.unwrap_or(DEFAULT_PORT),
        Err(_) if config.port.is_some() => DEFAULT_PORT,
        Err(damaged) => return Err(InvalidConfig(damaged.to_string())),
    };
    refuse_shared_port(config.port.unwrap_or(unnamed_port), config.web_port)?;
    Ok(Settings {
        paths,
        config,
        unnamed_port,
        config_file: ConfigFile {
            path,
            found: file.is_some(),
        },
    })
}

impl Shell {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Login => "login",
        }
    }
}

impl OriginsFrom {
    /// Where the origins came from, as the TypeScript daemon named it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "BAZHEN_EXTERNAL_ORIGINS",
            Self::Config => "config",
        }
    }
}

/// The plugins' folder, beside `config.toml`, and the table that names them.
pub const PLUGINS_FOLDER: &str = "plugins";

/// Why what holds the hidden `c` can't be used.
pub fn holds_hidden(c: char) -> String {
    format!(
        "holds a character that doesn't show: U+{:04X}",
        u32::from(c)
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_client::paths::{self, Inputs};

    use super::{
        ApproverSettings, FileConfig, HarnessDefaults, HarnessId, InvalidConfig, LauncherName,
        ModelName, NamedPlugin, RemindAt, check, load_settings, parse_config, resolve_config,
    };
    use bazhen_protocol::names::Effort;

    /// A directory of the test's own, removed when the test ends, whether or not it passed.
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("bz-daemon-config-{name}-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn inputs(&self) -> Inputs {
            Inputs {
                home_flag: Some(self.0.to_str().unwrap().to_owned()),
                home: "/home/u".to_owned(),
                tmp: "/tmp".to_owned(),
                uid: 1000,
                ..Inputs::default()
            }
        }

        /// The config file's place, made ready for one.
        fn config_file(&self) -> std::path::PathBuf {
            let config = paths::resolve(&self.inputs()).unwrap().config;
            std::fs::create_dir_all(&config).unwrap();
            std::path::Path::new(&config).join("config.toml")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // A directory left in the temp dir costs nothing a test would see.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const NO_ENV: &dyn Fn(&str) -> Option<String> = &|_| None;

    #[test]
    fn with_no_file_the_defaults_hold_and_the_file_is_named_as_missing() {
        let home = TempDir::new("missing");
        let settings = load_settings(&home.inputs(), NO_ENV).unwrap();
        let file = home.config_file();
        assert_eq!(settings.config_file.path, file.to_str().unwrap());
        assert!(!settings.config_file.found);
        assert_eq!((settings.config.port, settings.port()), (None, 6226));
        assert_eq!(settings.paths, paths::resolve(&home.inputs()).unwrap());
    }

    #[test]
    fn what_settings_keeps_of_computers_is_no_setting_of_the_file() {
        for table in ["computer", "computers"] {
            let read = parse_config("f", format!("[{table}]\nname = \"PC\"\n").as_bytes());
            let said = read.map(|_| ()).map_err(|why| why.0);
            let unknown = format!("Unrecognized key: \"{table}\"");
            assert!(
                said.as_ref().is_err_and(|why| why.contains(&unknown)),
                "{said:?}"
            );
        }
    }

    #[test]
    fn the_files_notebook_moves_the_notebook_and_the_environment_overrides_the_file() {
        let home = TempDir::new("notebook");
        let file = home.config_file();
        std::fs::write(
            &file,
            "notebook.path = \"/srv/notebook\"\ndaemon.port = 7901\n",
        )
        .unwrap();
        let env = |name: &str| (name == "BAZHEN_PORT").then(|| "7902".to_owned());
        let settings = load_settings(&home.inputs(), &env).unwrap();
        assert!(settings.config_file.found);
        assert_eq!(settings.paths.notebook, "/srv/notebook");
        assert_eq!(settings.config.notebook.as_deref(), Some("/srv/notebook"));
        assert_eq!(settings.port(), 7902);
    }

    #[test]
    fn a_kept_port_stands_in_for_the_default_alone_and_a_damaged_one_only_where_none_is_named() {
        let home = TempDir::new("kept-port");
        let state = paths::resolve(&home.inputs()).unwrap().state;
        std::fs::create_dir_all(&state).unwrap();
        let kept = std::path::Path::new(&state).join("port");
        let read = |named: &str, web: &str| {
            let env = |name: &str| match name {
                "BAZHEN_PORT" => Some(named.to_owned()),
                "BAZHEN_WEB_PORT" => Some(web.to_owned()),
                _ => None,
            };
            load_settings(&home.inputs(), &env)
                .map(|settings| settings.port())
                .map_err(|refused| refused.0)
        };
        std::fs::write(&kept, "7910\n").unwrap();
        assert_eq!([read("", ""), read("7902", "")], [Ok(7910), Ok(7902)]);
        let shared = read("", "7910").unwrap_err();
        assert!(shared.starts_with("BAZHEN_WEB_PORT=7910: "), "{shared}");
        std::fs::write(&kept, "none").unwrap();
        assert_eq!(read("7902", ""), Ok(7902));
        let damaged = read("", "").unwrap_err();
        assert!(damaged.contains(&*kept.to_string_lossy()), "{damaged}");
    }

    #[test]
    fn admits_the_dev_servers_port_only_from_its_variable_and_none_when_unset_or_empty() {
        let dev = |env: &dyn Fn(&str) -> Option<String>| {
            resolve_config(&FileConfig::default(), env)
                .unwrap()
                .web_port
        };
        let web = |port: &'static str| {
            move |name: &str| (name == "BAZHEN_WEB_PORT").then(|| port.to_owned())
        };
        assert_eq!(
            [dev(NO_ENV), dev(&web("")), dev(&web("7901"))],
            [None, None, Some(7901)]
        );
    }

    #[test]
    fn admits_nothing_for_a_leftover_bazhen_app_port_or_bazhen_poc_port() {
        for leftover in ["BAZHEN_APP_PORT", "BAZHEN_POC_PORT"] {
            let env = |name: &str| (name == leftover).then(|| "7903".to_owned());
            let config = resolve_config(&FileConfig::default(), &env).unwrap();
            assert_eq!(config.web_port, None, "{leftover}");
        }
    }

    #[test]
    fn refuses_a_dev_servers_port_that_is_the_daemons_own() {
        let refusal = |file_port: Option<u16>, vars: &'static [(&'static str, &'static str)]| {
            let file = FileConfig {
                port: file_port,
                ..FileConfig::default()
            };
            let env = move |asked: &str| {
                let (_, port) = vars.iter().find(|(name, _)| *name == asked)?;
                Some((*port).to_owned())
            };
            resolve_config(&file, &env)
                .map(|config| config.web_port)
                .map_err(|InvalidConfig(message)| message)
        };
        let the_daemons = |port: u16| {
            Err(format!(
                "BAZHEN_WEB_PORT={port}: the daemon itself serves on this port: give the dev server another"
            ))
        };
        assert_eq!(
            [
                refusal(None, &[("BAZHEN_WEB_PORT", "6226")]),
                refusal(Some(7901), &[("BAZHEN_WEB_PORT", "7901")]),
                refusal(
                    None,
                    &[("BAZHEN_PORT", "7903"), ("BAZHEN_WEB_PORT", "7903")]
                ),
                refusal(
                    None,
                    &[("BAZHEN_PORT", "7902"), ("BAZHEN_WEB_PORT", "6226")]
                ),
            ],
            [
                the_daemons(6226),
                the_daemons(7901),
                the_daemons(7903),
                Ok(Some(6226)),
            ]
        );
    }

    #[test]
    fn refuses_to_start_on_a_dev_servers_port_that_isnt_one_naming_its_variable() {
        for raw in ["web", "0", "65536", "7901.5", "7901x", "-1"] {
            let env = |asked: &str| (asked == "BAZHEN_WEB_PORT").then(|| raw.to_owned());
            let InvalidConfig(message) = resolve_config(&FileConfig::default(), &env).unwrap_err();
            assert!(
                message.starts_with(&format!("BAZHEN_WEB_PORT={raw}: ")),
                "{message}"
            );
        }
    }

    #[test]
    fn refuses_the_lan_from_the_file_or_the_environment_saying_to_forward_a_port_over_ssh() {
        let lan = parse_config("/c/config.toml", b"web.listen = \"lan\"\n").unwrap();
        let env = |name: &str| (name == "BAZHEN_WEB_LISTEN").then(|| "lan".to_owned());
        let why = Err(InvalidConfig(
            "web.listen: this daemon serves loopback only; to reach it from another machine, forward a port over SSH to its loopback address, on the same port: ssh -L <port>:127.0.0.1:<port> <host> (bazhen docs remote)".to_owned(),
        ));
        assert_eq!(
            [
                resolve_config(&lan, NO_ENV),
                resolve_config(&FileConfig::default(), &env)
            ],
            [why.clone(), why]
        );
    }

    #[test]
    fn refuses_a_lan_listener_s_port_or_ranges_by_name_saying_to_forward_a_port_over_ssh() {
        let why = |key: &str| {
            Err(InvalidConfig(format!(
                "/c/config.toml: web.{key}: this daemon serves loopback only; to reach it from another machine, forward a port over SSH to its loopback address, on the same port: ssh -L <port>:127.0.0.1:<port> <host> (bazhen docs remote)"
            )))
        };
        let files: [&[u8]; 4] = [
            b"[web]\nlan_port = 7942\n",
            b"web.lan_allow = [\"10.0.0.0/8\"]\n",
            b"web = { listen = \"loopback\", lan_allow = [] }\n",
            b"[web]\nlan_allow = [\"10.0.0.0/8\"]\nlan_port = 7942\n",
        ];
        assert_eq!(
            files.map(|file| parse_config("/c/config.toml", file)),
            [
                why("lan_port"),
                why("lan_allow"),
                why("lan_allow"),
                why("lan_port")
            ]
        );
    }

    #[test]
    fn refuses_tmux_as_the_default_runtime_by_name_when_the_file_is_read() {
        let files: [&[u8]; 3] = [
            b"[runtime]\ndefault = \"tmux\"\n",
            b"runtime = { default = \"tmux\" }\n",
            b"[runtime]\ndefault = \"screen\"\n",
        ];
        assert_eq!(
            files.map(|file| parse_config("/c/config.toml", file).map(|_| ())),
            [
                Err(InvalidConfig(
                    "/c/config.toml: runtime.default: tmux is not a runtime of this daemon; its terminals run on bazhen-holder: set runtime.default = \"holder\", or remove it".to_owned()
                )),
                Err(InvalidConfig(
                    "/c/config.toml: runtime.default: tmux is not a runtime of this daemon; its terminals run on bazhen-holder: set runtime.default = \"holder\", or remove it".to_owned()
                )),
                Err(InvalidConfig(
                    "/c/config.toml: runtime.default: Invalid option: expected one of \"holder\""
                        .to_owned()
                )),
            ]
        );
        assert!(parse_config("/c/config.toml", b"[runtime]\ndefault = \"holder\"\n").is_ok());
    }

    #[test]
    fn a_programs_table_whatever_it_holds_refuses_nothing_and_is_only_known_to_be_there() {
        for table in [
            "[programs.notify]\nfile = \"~/bin/alert\"\ntime_limit_seconds = 10\n",
            "[programs]\nBad = 7\n",
            "[programs.x]\nfile = 7\nargs = []\n",
            "[programs]\n",
        ] {
            let text = format!("[daemon]\nport = 7901\n{table}");
            let read = parse_config("/c/config.toml", text.as_bytes()).unwrap();
            let config = resolve_config(&read, NO_ENV).unwrap();
            assert_eq!(
                (config.port, config.plugins.has_programs),
                (Some(7901), true),
                "{table}"
            );
        }
        let read = parse_config("/c/config.toml", b"programs = 7\n").unwrap();
        assert!(read.plugins.has_programs);
        let read = parse_config("/c/config.toml", b"[plugins.x]\n").unwrap();
        assert!(!read.plugins.has_programs);
    }

    /// What `[plugins]` with `entry` as its `p` reads to, the port beside it read all the same.
    fn plugin(entry: &str) -> Result<NamedPlugin, String> {
        let text = format!("daemon.port = 7901\n[plugins]\np = {entry}\n");
        let read = parse_config("/c/config.toml", text.as_bytes()).unwrap();
        assert_eq!(read.port, Some(7901), "{entry}");
        resolve_config(&read, NO_ENV).unwrap().plugins.named["p"].clone()
    }

    #[test]
    fn a_plugin_is_a_folder_elsewhere_and_the_pages_it_makes_and_may_name_neither() {
        let read = |folder: Option<&str>, pages: &[&str]| {
            Ok(NamedPlugin {
                folder: folder.map(str::to_owned),
                pages: pages.iter().map(|&page| page.to_owned()).collect(),
            })
        };
        assert_eq!(plugin("{}"), read(None, &[]));
        assert_eq!(
            plugin("{ folder = \"~/work/status\", pages = [\"a/b.html\", \"c/d.html\"] }"),
            read(Some("~/work/status"), &["a/b.html", "c/d.html"])
        );
    }

    #[test]
    fn a_plugins_entry_that_cant_be_used_says_why_and_the_rest_of_the_file_still_holds() {
        let folder = "its folder is a path that starts with / or ~/";
        let pages =
            "its pages is a list of files it makes, each a project and a path in it, in quotes";
        for (entry, why) in [
            ("7", "it is a table, with folder and pages"),
            ("{ file = \"/a\" }", "it takes folder and pages alone"),
            ("{ folder = 7 }", folder),
            ("{ folder = \"work\" }", folder),
            (
                "{ folder = \"/a\\u202Eb\" }",
                "its folder holds a character that doesn't show: U+202E",
            ),
            ("{ pages = \"a/b.html\" }", pages),
            ("{ pages = [7] }", pages),
            (
                "{ pages = [\"a\\u200Bb\"] }",
                "one of its pages holds a character that doesn't show: U+200B",
            ),
        ] {
            assert_eq!(plugin(entry), Err(why.to_owned()), "{entry}");
        }
    }

    #[test]
    fn a_page_is_named_in_1_to_200_characters() {
        let page = |page: &str| plugin(&format!("{{ pages = [\"{page}\"] }}")).map(|_| ());
        let longest = "é".repeat(200);
        assert_eq!(page(&longest), Ok(()));
        for wrong in ["", &format!("{longest}é")] {
            let rule = Err("each of its pages is 1 to 200 characters".to_owned());
            assert_eq!(page(wrong), rule, "{wrong}");
        }
    }

    #[test]
    fn a_key_binding_that_cant_be_used_is_skipped_and_refuses_nothing() {
        let text = "[daemon]\nport = 7901\n[keys.terminal]\n\"ctrl+a\" = 99999999999999999999\n\
                    \"ctrl+b\" = \"y\"\n";
        let file = parse_config("/c.toml", text.as_bytes()).unwrap();
        let config = resolve_config(&file, &|_| None).unwrap();
        let keys = config.keys.served();
        assert_eq!(
            (config.port, keys.terminal.len(), keys.problems.len()),
            (Some(7901), 1, 1)
        );
    }

    #[test]
    fn reads_when_to_remind_as_a_share_or_in_tokens_and_refuses_any_other_word() {
        let read = |value: &str| {
            let file = format!("[memory]\nremind_at = {value}\n");
            let file = parse_config("/c/config.toml", file.as_bytes())?;
            Ok(resolve_config(&file, NO_ENV)?.remind_at)
        };
        let refused = |value: &str| {
            Err(InvalidConfig(format!(
                "/c/config.toml: memory.remind_at: {value} must be a share from 1% to 99%, or a number of tokens above 0, such as 260k"
            )))
        };
        assert_eq!(
            [
                read("\"260k\""),
                read("\"1500\""),
                read("\"0\""),
                read("\"0k\""),
                read("\"k\""),
                read("\"+5\""),
                read("\"1%\""),
                read("\"99%\""),
                read("\"0%\""),
                read("\"100%\""),
                read("\"%\""),
                read("\"+7%\""),
                read("\"7.5%\""),
                read("\"99999999999999999999\""),
                read("\"18446744073709551615k\""),
            ],
            [
                Ok(RemindAt::Tokens(260_000)),
                Ok(RemindAt::Tokens(1500)),
                refused("0"),
                refused("0k"),
                refused("k"),
                refused("+5"),
                Ok(RemindAt::Percent(1)),
                Ok(RemindAt::Percent(99)),
                refused("0%"),
                refused("100%"),
                refused("%"),
                refused("+7%"),
                refused("7.5%"),
                refused("99999999999999999999"),
                refused("18446744073709551615k"),
            ]
        );
        let unset = resolve_config(&FileConfig::default(), NO_ENV).unwrap();
        assert_eq!(unset.remind_at, RemindAt::Auto);
    }

    #[test]
    fn reminds_by_default_at_80_percent_or_60k_before_the_end_but_never_below_half() {
        let sizes = [
            400_000, 1_000_000, 300_000, 200_000, 150_000, 100_000, 32_000,
        ];
        assert_eq!(
            sizes.map(|whole| RemindAt::Auto.tokens(whole)),
            [320_000, 800_000, 240_000, 140_000, 90_000, 50_000, 16_000]
        );
    }

    #[test]
    fn reads_the_size_to_shorten_at_and_refuses_one_no_launch_may_name_or_no_reminder_comes_before()
    {
        let read = |lines: &str| {
            let file = format!("[memory]\n{lines}\n");
            let file = parse_config("/c/config.toml", file.as_bytes())?;
            Ok(resolve_config(&file, NO_ENV)?.shorten_at)
        };
        let refused = |why: &str| Err(InvalidConfig(format!("/c/config.toml: memory.{why}")));
        let beyond = |tokens: &str| {
            refused(&format!(
                "shorten_at: must be from 100000 to 10000000 tokens, not {tokens}"
            ))
        };
        let late = |remind: &str| {
            refused(&format!(
                "remind_at: {remind} tokens must be below memory.shorten_at, 400000, or no agent is ever reminded that its memory is nearly full"
            ))
        };
        assert_eq!(
            [
                read(""),
                read("shorten_at = \"100k\""),
                read("shorten_at = \"10000000\""),
                read("shorten_at = \"99999\""),
                read("shorten_at = \"10000001\""),
                read("shorten_at = \"4295067296\""),
                read("shorten_at = \"400k\"\nremind_at = \"399999\""),
                read("shorten_at = \"400k\"\nremind_at = \"400k\""),
                read("remind_at = \"500k\"\nshorten_at = \"400k\""),
                read("remind_at = \"99%\"\nshorten_at = \"400k\""),
            ],
            [
                Ok(None),
                Ok(Some(100_000)),
                Ok(Some(10_000_000)),
                beyond("99999"),
                beyond("10000001"),
                beyond("4295067296"),
                Ok(Some(400_000)),
                late("400000"),
                late("500000"),
                Ok(Some(400_000)),
            ]
        );
    }

    #[test]
    fn reads_the_approver_s_model_and_launcher_and_refuses_a_name_no_run_could_take() {
        let read = |body: &str| {
            let file = parse_config("/c/config.toml", format!("[approver]\n{body}").as_bytes())?;
            resolve_config(&file, NO_ENV).map(|config| config.approver)
        };
        let set = ApproverSettings {
            harness: Some(HarnessId::Codex),
            model: ModelName::parse("opus"),
            launcher: LauncherName::parse("gateway"),
        };
        assert_eq!(read(""), Ok(ApproverSettings::default()));
        assert_eq!(
            read("harness = \"codex\"\nmodel = \"opus\"\nlauncher = \"gateway\""),
            Ok(set)
        );
        let unnamed = read("model = \"opus\"").map(|set| set.harness());
        assert_eq!(unnamed, Ok(HarnessId::ClaudeCode));
        let refused = [
            ("model = \"--settings\"", "approver.model"),
            ("launcher = \"a b\"", "approver.launcher"),
            ("model = 3", "approver.model"),
            ("harness = \"gemini\"", "approver.harness"),
            ("harness = \"opencode\"", "approver.harness"),
            ("modle = \"opus\"", "modle"),
        ];
        for (body, key) in refused {
            let why = read(body).unwrap_err().0;
            assert!(why.contains(key), "{body}: {why}");
        }
    }

    fn harnesses(body: &str) -> Result<Vec<HarnessDefaults>, InvalidConfig> {
        let file = parse_config("/c/config.toml", body.as_bytes())?;
        resolve_config(&file, NO_ENV).map(|config| config.harnesses)
    }

    #[test]
    fn reads_what_new_sessions_of_each_harness_start_on_a_model_with_its_window_among_them() {
        let names = |models: &[&str]| {
            models
                .iter()
                .map(|m| ModelName::parse(m).unwrap())
                .collect()
        };
        let text = r#"
            [harnesses.opencode]
            model = "maker/big"
            effort = "high"
            [harnesses.claude-code]
            model = "claude-big-5[1m]"
            models = ["small", "claude-big-5[1m]", "small"]
            [harnesses.codex]
            effort = "low"
        "#;
        let own = |harness, model, effort, models: &[&str]| HarnessDefaults {
            harness,
            model: ModelName::parse(model),
            effort: Effort::parse(effort),
            models: names(models),
        };
        assert_eq!(
            harnesses(text),
            Ok(vec![
                own(
                    HarnessId::ClaudeCode,
                    "claude-big-5[1m]",
                    "",
                    &["small", "claude-big-5[1m]"]
                ),
                own(HarnessId::Codex, "", "low", &[]),
                own(HarnessId::Opencode, "maker/big", "high", &[]),
            ])
        );
        assert_eq!(harnesses(""), Ok(Vec::new()));
    }

    #[test]
    fn refuses_a_harness_s_default_that_no_start_could_take() {
        let provider = "is named with its provider";
        for (body, why) in [
            (
                "[harnesses.claude]\nmodel = \"a\"",
                "harnesses: Unrecognized key: \"claude\"",
            ),
            (
                "[harnesses.codex]\nmodle = \"a\"",
                "harnesses.codex: Unrecognized key: \"modle\"",
            ),
            (
                "[harnesses.codex]\nmodel = \"--a\"",
                "harnesses.codex.model: a model is",
            ),
            ("[harnesses.codex]\nmodel = 3", "harnesses.codex.model: "),
            (
                "[harnesses.codex]\neffort = \"a b\"",
                "harnesses.codex.effort: an effort is",
            ),
            (
                "[harnesses.codex]\nmodels = [\"a\", \"a b\"]",
                "harnesses.codex.models.1: a model is",
            ),
            ("[harnesses]\ncodex = \"a\"", "harnesses.codex: "),
            ("[harnesses.opencode]\nmodel = \"big\"", provider),
            ("[harnesses.opencode]\nmodels = [\"big\"]", provider),
            (
                "[harnesses.opencode]\neffort = \"high\"",
                "harnesses.opencode.effort: opencode takes an effort only with a model",
            ),
        ] {
            let said = harnesses(body).unwrap_err().0;
            assert!(said.contains(why), "{body}: {said}");
        }
    }

    #[test]
    fn denies_a_request_after_the_minutes_set_up_to_21_hours_and_never_where_none_are() {
        let read = |body: &str| {
            let file = parse_config(
                "/c/config.toml",
                format!("[permissions]\n{body}").as_bytes(),
            )?;
            resolve_config(&file, NO_ENV).map(|config| config.deny_after)
        };
        let after = |minutes| Ok(Some(Duration::from_mins(minutes)));
        assert_eq!(
            ["", "deny_after_minutes = 1", "deny_after_minutes = 1260"].map(read),
            [Ok(None), after(1), after(1260)]
        );
        for (body, why) in [
            ("deny_after_minutes = 0", ".deny_after_minutes: Too small"),
            ("deny_after_minutes = 1261", ".deny_after_minutes: Too big"),
            (
                "deny_after_minutes = \"30m\"",
                ".deny_after_minutes: Invalid",
            ),
            ("ask = [\"me\"]", ": Unrecognized key: \"ask\""),
        ] {
            let said = read(body).unwrap_err().0;
            assert!(
                said.contains(&format!("permissions{why}")),
                "{body}: {said}"
            );
        }
    }

    #[test]
    fn refuses_the_notebook_s_former_names_saying_its_new_ones() {
        let files: [&[u8]; 3] = [
            b"[bank]\npath = \"/srv/b\"\n",
            b"bank = {}\n",
            b"[notebook]\npath = \"/srv/b\"\n",
        ];
        let env = |name: &str| (name == "BAZHEN_BANK").then(|| "/srv/b".to_owned());
        let file =
            "/c/config.toml: bank: the bank is now the notebook: write [notebook] path instead";
        assert_eq!(
            files.map(|file| parse_config("/c/config.toml", file).map(|_| ())),
            [
                Err(InvalidConfig(file.to_owned())),
                Err(InvalidConfig(file.to_owned())),
                Ok(())
            ]
        );
        assert_eq!(
            resolve_config(&FileConfig::default(), &env).map(|_| ()),
            Err(InvalidConfig(
                "BAZHEN_BANK: the bank is now the notebook: set BAZHEN_NOTEBOOK instead".to_owned()
            ))
        );
        assert!(resolve_config(&FileConfig::default(), NO_ENV).is_ok());
    }

    #[test]
    fn a_start_on_a_file_that_isnt_toml_says_what_a_check_of_it_says() {
        let home = TempDir::new("not-toml");
        let file = home.config_file();
        for wrong in [
            "command = [\"hunter2\n",
            "command = hunter2\n",
            "command = +hunter2\n",
            "command = 0xhunter2\n",
            "command = 2023-hunter2\n",
            "command = [\"x\" \"hunter2\"]\n",
            "command = \"x\" hunter2\n",
            "command = \"hunter2\\q\"\n",
            "command = \"hunter2\u{1}\"\n",
            "command = { KEY = \"hunter2\"\n",
            // In a key.
            "hunter2\n",
            "hunter2 =\n",
            "hunter2 hunter2 = 1\n",
            "\"hunter2 = 1\n",
            "hunter2 = 1\nhunter2 = 2\n",
            "hunter2 = 1\nhunter2.hunter2 = 2\n",
            "command = { hunter2 = 1, hunter2 = 2 }\n",
            "[hunter2\n",
            "[launchers.mine.hunter2]\n[launchers.mine.hunter2]\n",
            // In a string that isn't closed.
            "command = \"hunter2\n",
            "command = 'hunter2\n",
            "command = \"\"\"hunter2\n",
            "command = '''hunter2\n",
            // In the second line of a string.
            "command = \"\"\"x\nhunter2\n",
            "command = \"\"\"x\nhunter2\\q\"\"\"\n",
            "command = \"\"\"x\nhunter2\u{1}\"\"\"\n",
            "command = \"\"\"x\nhunter2\"\"\" hunter2\n",
            "command = '''x\nhunter2\n",
            "command = '''x\nhunter2''' hunter2\n",
            // TOML, but not to what read the file first.
            "[agents]\nhunter2 = 99999999999999999999\n",
            "[agents]\nhunter2 = 1979-05-27T23:59:60Z\n",
        ] {
            let text = format!("[daemon]\nport = 7901\n[launchers.mine]\n{wrong}");
            std::fs::write(&file, text).unwrap();
            let said = load_settings(&home.inputs(), NO_ENV).unwrap_err().0;
            let checked = check::check(&home.inputs(), NO_ENV).unwrap();
            assert_eq!(format!("{said}\n"), checked.to_string(), "{wrong}");
            let (line, message) = said
                .strip_prefix(&format!("{}:", file.display()))
                .and_then(|rest| rest.split_once(": Invalid TOML document: "))
                .unwrap_or_else(|| panic!("{wrong}: {said}"));
            assert!(line.parse::<usize>().unwrap() >= 4, "{wrong}: {said}");
            assert!(!message.contains("hunter2"), "{wrong}: {said}");
        }
    }

    #[test]
    fn a_start_on_a_file_whose_error_has_no_place_still_names_the_file() {
        let key = ["a"; 81].join(".");
        assert_eq!(
            parse_config("/c/config.toml", format!("{key} = 1\n").as_bytes()),
            Err(InvalidConfig(
                "/c/config.toml: Invalid TOML document: recursion limit".to_owned()
            ))
        );
    }

    #[test]
    fn a_relative_home_or_a_file_that_cant_be_read_or_taken_is_refused_by_name() {
        let relative = Inputs {
            bazhen_home: Some("rel/home".to_owned()),
            home: "/home/u".to_owned(),
            ..Inputs::default()
        };
        assert_eq!(
            load_settings(&relative, NO_ENV),
            Err(InvalidConfig(
                "BAZHEN_HOME must be an absolute path, not rel/home".to_owned()
            ))
        );
        let home = TempDir::new("unreadable");
        let file = home.config_file();
        let named = format!("{}: ", file.to_str().unwrap());
        std::fs::create_dir(&file).unwrap();
        let unreadable = load_settings(&home.inputs(), NO_ENV).unwrap_err().0;
        assert!(unreadable.starts_with(&named), "{unreadable}");
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, "[daemon]\nport = 0\n").unwrap();
        assert_eq!(
            load_settings(&home.inputs(), NO_ENV),
            Err(InvalidConfig(format!(
                "{named}daemon.port: Too small: expected number to be >=1"
            )))
        );
    }

    #[test]
    fn reads_which_old_versions_to_keep_and_refuses_a_rule_by_its_place_and_key() {
        use crate::keep::Rule;
        use crate::keep::When::{Changed, Daily};
        let read = |file: &str| {
            let file = parse_config("/c/config.toml", file.as_bytes())?;
            Ok::<_, InvalidConfig>(resolve_config(&file, NO_ENV)?.keep)
        };
        let one = |rest: &str| format!("[[keep]]\nfiles = \"**/a.md\"\n{rest}\n");
        let a = |when| Rule::new("**/a.md", "old/{date}.md", when).unwrap();
        assert_eq!(read(""), Ok(Vec::new()));
        assert_eq!(read("keep = []"), Ok(Vec::new()));
        assert_eq!(read(&one("to = \"old/{date}.md\"")), Ok(vec![a(Changed)]));
        let daily = one("to = \"old/{date}.md\"\nwhen = \"daily\"");
        assert_eq!(read(&daily), Ok(vec![a(Daily)]));
        for (file, line, says) in [
            (one(""), 1, "keep.0.to: must be given"),
            (
                one("to = \"old.md\""),
                3,
                "keep.0.to: must be a folder beside the file",
            ),
            (
                one("to = \"o/{date}\"\nwhen = \"hourly\""),
                4,
                "keep.0.when: Invalid option",
            ),
            (
                one("to = \"o/{date}\"\nlimit = 4"),
                4,
                "keep.0: Unrecognized key: \"limit\"",
            ),
            (
                daily.repeat(2),
                7,
                "keep.1.to: must differ from every other rule's",
            ),
        ] {
            let refused = read(&file).unwrap_err().to_string();
            assert!(refused.contains(says), "{refused}");
            let found = super::check::mistakes(file.as_bytes(), NO_ENV);
            let lines: Vec<_> = found.iter().map(|mistake| mistake.line).collect();
            assert_eq!(lines, [Some(line)], "{file}");
        }
    }
}
