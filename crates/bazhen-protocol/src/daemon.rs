//! The daemon's own answers: its health, what `bazhen doctor` shows, an environment refresh and a
//! stop.

use serde::{Deserialize, Serialize};

use crate::agents::LaunchersResponse;
use crate::ids::{AgentId, HostId};
use crate::nullable::Nullable;
use crate::record::Record;
use crate::shells::BusyShell;

/// A runtime's health when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeReportState {
    Healthy,
    Unreachable,
    NotRunning,
}

/// One runtime's health, as `bazhen status` and `bazhen doctor` show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RuntimeHealthReport")]
pub struct RuntimeHealthReport {
    pub kind: String,
    pub state: RuntimeReportState,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub version: Option<String>,
}

/// A health answer's status, which is only ever "ok".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
}

/// The longest name a computer may be given, in characters.
pub const COMPUTER_NAME_MAX: usize = 64;

/// `GET /v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HealthResponse", rename_all = "camelCase")]
pub struct HealthResponse {
    pub status: HealthStatus,
    pub app_version: String,
    /// The protocol the daemon speaks: a client of another is another build, to restart.
    pub protocol_id: String,
    /// The version of what the desktop app needs of the daemon ([`crate::remote`]), as `bazhen
    /// remote app` says it to one on another computer; absent from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "u32"))]
    pub v: Option<u32>,
    /// Every runtime, each read by itself.
    pub runtimes: Vec<RuntimeHealthReport>,
    /// Where this computer's browser finds the web client, as `http://127.0.0.1:7900`; absent from
    /// an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub page: Option<String>,
    /// Which daemon this is, as a client that knows several tells them apart; absent from an older
    /// daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "HostId"))]
    pub daemon_id: Option<HostId>,
    /// What the person calls this computer; absent where they gave it no name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1, max = COMPUTER_NAME_MAX)))]
    pub computer_name: Option<String>,
    /// The build of the web client the daemon serves, which names its files' content: a page of
    /// another one is out of date. Absent where none is served, where the build isn't the one the
    /// daemon started with, whose page may not fit this daemon, and from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub build: Option<String>,
    /// The store, where it can't be opened, as when its files were removed from under the daemon;
    /// absent while it opens, and from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "StoreHealth"))]
    pub store: Option<StoreHealth>,
}

/// The store, as a health answer gives it where it can't be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StoreHealth")]
pub struct StoreHealth {
    /// Why a new connection can't read it, as `SQLite` says or as the file at its path isn't the
    /// store's, to the human's clients; an agent is told only that one can't, as `SQLite`'s words
    /// name the store's files.
    pub unreadable: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HookClient")]
pub struct HookClient {
    pub path: String,
    pub fallback: bool,
}

/// An install of Bazhen, one folder with its programs, as against a checkout's build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Installed", rename_all = "camelCase")]
pub struct Installed {
    pub folder: String,
    /// Who put it there; absent where that isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "InstalledBy"))]
    pub by: Option<InstalledBy>,
    /// What is wrong with the file that should say who; absent too where there is no such file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub problem: Option<String>,
}

/// Who puts an install of Bazhen in its folder, as its `install.json` names them: `bazhen install`,
/// whoever ran it, a package manager, or a person who unpacked an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum InstalledBy {
    Bazhen,
    Homebrew,
    Npm,
    Cargo,
    Archive,
}

/// The `bazhen` agents run: the first on the PATH the daemon captured for them, and the one built
/// beside the daemon, each as a resolved path, none as null. A file of that build's bytes counts as it
/// wherever it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentCli", rename_all = "camelCase")]
pub struct AgentCli {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub expected: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub on_path: Option<String>,
    /// Whether the one on the PATH is another build than the daemon, and so is what lies beside it by
    /// now, or nothing does: only a restart of the daemon brings them together. False from an older
    /// daemon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigFile")]
pub struct ConfigFile {
    pub path: String,
    pub found: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AgentShell {
    Direct,
    Login,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentsSettings", rename_all = "camelCase")]
pub struct AgentsSettings {
    pub shell: AgentShell,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub login_shell: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Codex")]
pub struct Codex {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub daemon: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub cli: Option<String>,
    /// Whether the peer reader knows the app-server for Codex's, read while a Codex agent is live;
    /// null otherwise, and absent from an older daemon.
    #[serde(
        rename = "toolCalls",
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub tool_calls: Nullable<ToolCalls>,
    /// Whether Codex's shell environment policy lets a Codex agent's commands have
    /// `BAZHEN_SOCKET`, read while the app-server is connected; null otherwise, and absent from an
    /// older daemon.
    #[serde(
        rename = "commandSocket",
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub command_socket: Nullable<CommandSocket>,
    /// Why Codex's app-server isn't connected; null while it is, and where no `codex` is found, and
    /// absent from an older daemon.
    #[serde(
        rename = "serverDown",
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub server_down: Nullable<ServerDown>,
}

/// Why a harness's server isn't connected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ServerDown")]
pub struct ServerDown {
    /// Whether it is being installed or started now, rather than failed to.
    pub starting: bool,
    /// What is done meanwhile, as it follows "while", or why the last try failed.
    pub why: String,
}

/// Whether a Codex agent's commands keep the `BAZHEN_SOCKET` their thread sets, which an
/// `include_only` that doesn't name it drops. Bazhen widens a list the user owns, never one an
/// administrator set, which these name by the kind of layer it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum CommandSocket {
    /// No `include_only`, or the user's own, which Bazhen widens to take the socket.
    Passes,
    /// An enterprise's cloud-managed config sets the list.
    Enterprise,
    /// Managed preferences delivered by MDM set the list.
    Mdm,
    /// The system's Codex config sets the list.
    System,
    /// A managed `managed_config.toml`, from a file or MDM, sets the list.
    ManagedConfig,
    /// A layer Codex didn't name, or one Bazhen doesn't know, sets the list.
    Unknown,
    /// Codex didn't say what its policy is.
    Unread,
}

/// What the peer reader made of Codex's app-server, whose commands it must tell from the human's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ToolCalls {
    /// It reads the server as Codex's.
    Marked,
    /// It reads the server as no Codex app-server: a Codex agent's commands could read as yours.
    Unmarked,
    /// It couldn't read the server.
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum OriginsFrom {
    #[serde(rename = "BAZHEN_EXTERNAL_ORIGINS")]
    Environment,
    #[serde(rename = "config")]
    Config,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Web", rename_all = "camelCase")]
pub struct Web {
    pub external_origins: Vec<String>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<OriginsFrom>")
    )]
    pub from: Option<OriginsFrom>,
    /// The built web client, null before `make build`; absent from an older daemon.
    #[serde(
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub app: Nullable<String>,
    /// Why the build where the daemon looks isn't served, `app` null then; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub app_refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Notifications")]
pub struct Notifications {
    pub desktop: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HostPtys")]
pub struct HostPtys {
    pub used: u64,
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub max: u64,
    pub exact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Refusing {
    Budget,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Terminals")]
pub struct Terminals {
    pub open: u64,
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub max: u64,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<HostPtys>")
    )]
    pub host: Option<HostPtys>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<Refusing>")
    )]
    pub refusing: Option<Refusing>,
}

/// A holder that answered, the build it runs, and the holder/1 versions it speaks. `bazhen restart` of
/// another version reads `terminal_id` and `protocol`, so these two keep their names and meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RunningHolder", rename_all = "camelCase")]
pub struct RunningHolder {
    pub terminal_id: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub build: Option<String>,
    pub protocol: Vec<String>,
    /// Whether it runs in a scope of its own: null where that can't be told, absent from an older daemon.
    #[serde(
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub contained: Nullable<bool>,
    /// The socket it answers on; absent from an older daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub socket: Option<String>,
    /// Its process: null for one that shares no protocol with this build, which names none;
    /// absent from an older daemon.
    #[serde(
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub holder_pid: Nullable<u64>,
    /// Its memory, as it reports it: null where it didn't; absent from an older daemon.
    #[serde(
        default,
        skip_serializing_if = "Nullable::is_absent",
        deserialize_with = "Nullable::present"
    )]
    pub stats: Nullable<HolderStats>,
}

/// A holder's memory, in bytes, and the lines of history it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "schema",
    derive(schemars::JsonSchema),
    schemars(rename = "DaemonHolderStats")
)]
#[serde(remote = "HolderStats", rename_all = "camelCase")]
pub struct HolderStats {
    pub engine_bytes: u64,
    /// Null where the OS won't say.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub rss: Option<u64>,
    pub ring_bytes: u64,
    pub history_lines: u64,
    /// Attempts to replace a failed engine; absent from a holder before 1.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub engine_resets: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Holder")]
pub struct Holder {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub binary: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub build: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub reason: Option<String>,
    pub holders: Vec<RunningHolder>,
}

/// A memory cap as configured, and the bytes it came to, null for no cap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "MemoryCap")]
pub struct MemoryCap {
    pub asked: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub bytes: Option<u64>,
}

impl MemoryCap {
    /// The cap as people read it: `50% (31.0 GiB)`, `0 (none)`, or `infinity (no cap)`.
    pub fn text(&self) -> String {
        let size = match self.bytes {
            None => "no cap".to_owned(),
            Some(0) => "none".to_owned(),
            Some(bytes) => format!("{} GiB", gib(bytes)),
        };
        format!("{} ({size})", self.asked)
    }
}

/// `bytes` in GiB to one decimal, rounded as JavaScript's `toFixed(1)` rounds: a tie upward, where
/// Rust's `{:.1}` would round it to even.
fn gib(bytes: u64) -> String {
    let unit: u128 = 1 << 30;
    let tenths = (u128::from(bytes) * 20 + unit) / (2 * unit);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// Whether new holder terminals start in a systemd scope of their own, and with what caps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Containment", tag = "state", rename_all = "lowercase")]
pub enum Containment {
    #[serde(rename_all = "camelCase")]
    Scoped {
        #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
        systemd: u64,
        oom_policy: bool,
        terminal: MemoryCap,
        total: MemoryCap,
        swap: MemoryCap,
    },
    Uncontained {
        why: String,
    },
    Unchecked,
}

/// How many connections the daemon's socket serves at once, and the most it would: with the soft
/// limit on open files low, it serves fewer, and every request past them waits for a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SocketConnections", rename_all = "camelCase")]
pub struct SocketConnections {
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub serves: u64,
    #[cfg_attr(feature = "schema", schemars(range(min = 1)))]
    pub most: u64,
    /// The soft limit on open files the daemon serves under; null for none.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub open_files: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum EnvSource {
    Start,
    Refresh,
}

/// What `bazhen start` or `bazhen env refresh` was run inside, when not in a terminal of the
/// person's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum StartedInside {
    Agent,
    /// A shell of Bazhen's.
    Shell,
}

/// The login shell the daemon asked for the environment a new terminal would have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AskedShell")]
pub struct AskedShell {
    pub shell: String,
    /// Why it gave none, so agents get the environment Bazhen was started in; absent where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub failed: Option<String>,
    /// What Bazhen was started inside; absent for a terminal of the person's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "StartedInside"))]
    pub inside: Option<StartedInside>,
}

/// The environment the daemon captured, counted, never listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CapturedEnv", rename_all = "camelCase")]
pub struct CapturedEnv {
    pub captured_at: String,
    pub source: EnvSource,
    pub kept: u64,
    pub removed: Record<u64>,
    /// Absent from a daemon run in the foreground, which keeps the environment it was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AskedShell"))]
    pub asked: Option<AskedShell>,
}

/// `GET /v1/daemon/doctor`: what `bazhen doctor` shows. Each optional part is absent from a daemon
/// older than it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DoctorResponse", rename_all = "camelCase")]
pub struct DoctorResponse {
    pub app_version: String,
    pub protocol_id: String,
    pub runtimes: Vec<RuntimeHealthReport>,
    pub hook_client: HookClient,
    /// Absent from a daemon that runs in a checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Installed"))]
    pub installed: Option<Installed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "AgentCli"))]
    pub agent_cli: Option<AgentCli>,
    pub config: ConfigFile,
    pub agents: AgentsSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Codex"))]
    pub codex: Option<Codex>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Web"))]
    pub web: Option<Web>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Notifications"))]
    pub notifications: Option<Notifications>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Terminals"))]
    pub terminals: Option<Terminals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Holder"))]
    pub holder: Option<Holder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Containment"))]
    pub containment: Option<Containment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "SocketConnections"))]
    pub socket: Option<SocketConnections>,
    pub env: CapturedEnv,
    /// Absent when `config.toml` names none, from an older daemon, and for an agent from one that
    /// kept them the human's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "LaunchersResponse"))]
    pub launchers: Option<LaunchersResponse>,
    /// Whether lingering is on for the user whose systemd manager the daemon runs under: where it is
    /// off, that manager ends the daemon and every terminal soon after the user's last logout.
    /// Absent where the daemon runs under none, where the system doesn't say, and from an older
    /// daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub lingering: Option<bool>,
    /// The daily look for a newer Bazhen. Absent where the daemon never looks, and from an older one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::updates::Updates"))]
    pub updates: Option<crate::updates::Updates>,
}

/// `POST /v1/daemon/env`: the environment of the shell running `bazhen env refresh`, of which the
/// daemon takes only what says which session to ask the login shell in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EnvRefreshRequest")]
pub struct EnvRefreshRequest {
    pub env: Record<String>,
}

/// By name alone: a value may be a secret.
impl std::fmt::Debug for EnvRefreshRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvRefreshRequest")
            .field("env", &self.env)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "EnvRefreshResponse", rename_all = "camelCase")]
pub struct EnvRefreshResponse {
    /// The login shell that was asked for it.
    pub shell: String,
    pub captured_at: String,
    pub kept: u64,
    pub removed: Record<u64>,
    /// Names left out, by name alone: each one no process's environment can carry, or that the
    /// runtime refuses.
    pub refused: Vec<String>,
    /// Agents running now, which keep the environment they started with until respawned.
    pub unchanged: Vec<AgentId>,
}

/// What `bazhen start --login-env` prints for the desktop app, in one line: where the Bazhen it
/// started, or found, answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AppStart", rename_all = "camelCase")]
pub struct AppStart {
    pub socket: String,
    /// As in a health answer.
    pub page: String,
    /// The folder it keeps its data in; absent where Bazhen ran already, as another start chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub data_folder: Option<String>,
    /// Whether Bazhen ran already, so nothing was started.
    pub already: bool,
    /// The login shell that was asked.
    pub shell: String,
    /// Why it gave no environment, in words to show; absent where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub failed: Option<String>,
}

/// What `bazhen find --login-env` prints for the desktop app, in one line: the `bazhen` a new terminal
/// of the person's would run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AppFind", rename_all = "camelCase")]
pub struct AppFind {
    /// The login shell that was asked.
    pub shell: String,
    /// The `PATH` it has; absent where it has none, or gave no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub path: Option<String>,
    /// The first `bazhen` on it, by the name the shell runs it by, links as they are; absent where
    /// there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub bazhen: Option<String>,
    /// Why it gave no answer, in words to show; absent where it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub failed: Option<String>,
}

/// What `bazhen install --json` prints, in one line: where it put Bazhen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AppInstall", rename_all = "camelCase")]
pub struct AppInstall {
    pub version: String,
    /// The folder with that version's programs.
    pub folder: String,
}

/// `POST /v1/config/apply`: what became of applying `config.toml` as it is now. A setting is given
/// by its name, never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ApplyConfigResponse", rename_all = "camelCase")]
pub struct ApplyConfigResponse {
    /// Each setting that changed and counts now.
    pub applied: Vec<String>,
    /// Each that isn't as the daemon started with, and counts once it is started again.
    pub after_restart: Vec<String>,
    /// What is wrong with the file, in the words of `bazhen config check`; with any, nothing changed.
    pub mistakes: Vec<String>,
}

/// `POST /v1/config/reload`: the same, as Settings asks for it. Where the mistakes are and what waits
/// for a restart is in the `config` view; what a mistake says can quote a value, so it isn't here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReloadConfigResponse")]
pub struct ReloadConfigResponse {
    /// Whether the file was applied; if not, nothing changed.
    pub applied: bool,
}

/// The variables a daemon tells that it was started with, and no other: where its home is, how Bazhen
/// itself is set, and where its socket and its passing files go. `HOME` is among them because the
/// others that name folders fall back on it. An agent may ask, so none may hold a
/// secret.
pub const STARTED_WITH: [&str; 12] = [
    "BAZHEN_HOME",
    "BAZHEN_NOTEBOOK",
    "BAZHEN_PORT",
    "BAZHEN_EXTERNAL_ORIGINS",
    "BAZHEN_CLAUDE_PERMISSION_MODE",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "TMPDIR",
    "HOME",
];

/// `GET /v1/daemon/started`: what `bazhen restart` starts this Bazhen again with. Read by builds of other
/// versions, as it is asked of the one that is to go: every field keeps its meaning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DaemonStarted", rename_all = "camelCase")]
pub struct DaemonStarted {
    /// The daemon's program, by the path that leads to it past an update; absent where it couldn't
    /// tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub program: Option<String>,
    /// Every variable it tells of, [`STARTED_WITH`] as its build has it. One that is missing here may
    /// have been set.
    pub names: Vec<String>,
    /// Those of `names` that it has.
    pub settings: Record<String>,
}

/// What `bazhen-daemon fits` prints, in one line: whether this build can go on where the Bazhen that
/// runs stops. A build is asked by one of another version, which reads every field here: one is only
/// ever added, and what these mean stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Fits", rename_all = "camelCase")]
pub struct Fits {
    pub version: String,
    /// The holder protocol's versions it speaks, at least one of each major. A reader goes by what is
    /// before the first dot: a holder that speaks the same major can be gone on with.
    pub holder: Vec<String>,
    pub database: DatabaseFit,
    /// Where it is too new: the newest copy of it that this build can open, by its path, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub copy: Option<String>,
}

/// What a build would make of the database there: a new one, open it as it is, change it, or refuse
/// it, as a newer build changed it. A reader stops nothing for a value it doesn't know, so a build that
/// can go on says one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum DatabaseFit {
    New,
    Opens,
    Changes,
    TooNew,
}

/// `POST /v1/daemon/stop`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StopResponse")]
pub struct StopResponse {}

/// What every refused request answers, whatever the route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ErrorResponse")]
pub struct ErrorResponse {
    pub error: ErrorCode,
    pub message: String,
    /// With `busy`: each shell, and what runs in it, that the close would end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<BusyShell>"))]
    pub busy: Option<Vec<BusyShell>>,
    /// Each field of the request that is wrong, where the route says so by field: `message` has
    /// them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<FieldRefused>"))]
    pub fields: Option<Vec<FieldRefused>>,
    /// Set where a close was recorded but couldn't be finished yet, so it stands: what finishes it,
    /// in a sentence or two for a page that leaves out why. `message` says both. Absent, nothing was
    /// done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub closing: Option<String>,
}

/// A field of a request that is wrong, by its name there, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FieldRefused")]
pub struct FieldRefused {
    pub field: String,
    pub message: String,
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    Unsupported,
    /// The agent's process could not be started; repeating won't help until the reason changes.
    LaunchFailed,
    Conflict,
    StaleGeneration,
    NotResumable,
    Unavailable,
    /// A close found no terminal, but the server it ran on may still run it.
    ServerUnconfirmed,
    /// A close reached a holder this build can't speak to.
    NeedsRestart,
    /// A shell close found a program other than the shell running.
    Busy,
    NotFound,
    OriginNotAllowed,
    HostNotAllowed,
    Forbidden,
    /// No paired device, or one revoked or lapsed: the browser must pair.
    Unpaired,
    /// A pass that ran out, or that this daemon never gave: the device, still paired, asks for
    /// another.
    PassExpired,
    /// The code pairs nothing: the message says why, in words for whoever typed it.
    PairingFailed,
    RateLimited,
    /// A new agent or shell refused: as many terminals are open as the daemon allows.
    TerminalLimit,
    /// A person's start through a launcher that isn't, or may not be, as they were shown it.
    LauncherChanged,
    /// The computer of a launcher can't be reached, and the launcher has a `connect` that a person
    /// may ask for; or that runs now.
    NotConnected,
}

impl ErrorCode {
    /// Every code, in the order the protocol lists them.
    pub const ALL: [Self; 21] = [
        Self::InvalidRequest,
        Self::Unsupported,
        Self::LaunchFailed,
        Self::Conflict,
        Self::StaleGeneration,
        Self::NotResumable,
        Self::Unavailable,
        Self::ServerUnconfirmed,
        Self::NeedsRestart,
        Self::Busy,
        Self::NotFound,
        Self::OriginNotAllowed,
        Self::HostNotAllowed,
        Self::Forbidden,
        Self::Unpaired,
        Self::PassExpired,
        Self::PairingFailed,
        Self::RateLimited,
        Self::TerminalLimit,
        Self::LauncherChanged,
        Self::NotConnected,
    ];
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ErrorCode {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ErrorCode".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::schema::in_order(&Self::ALL)
    }
}

crate::object::objects!(
    AppStart,
    AppFind,
    AppInstall,
    RuntimeHealthReport,
    HealthResponse,
    StoreHealth,
    HookClient,
    Installed,
    AgentCli,
    ConfigFile,
    AgentsSettings,
    Codex,
    ServerDown,
    Web,
    Notifications,
    HostPtys,
    Terminals,
    RunningHolder,
    HolderStats,
    Holder,
    MemoryCap,
    Containment,
    SocketConnections,
    AskedShell,
    CapturedEnv,
    DoctorResponse,
    EnvRefreshRequest,
    EnvRefreshResponse,
    ApplyConfigResponse,
    ReloadConfigResponse,
    DaemonStarted,
    Fits,
    StopResponse,
    FieldRefused,
    ErrorResponse,
);
