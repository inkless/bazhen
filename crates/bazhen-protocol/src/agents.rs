//! Agents, and the snapshot of everything the daemon holds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{AgentId, EnvironmentId, TaskId, TerminalId};
use crate::mail::{Attention, Message, ObservedMessage};
use crate::names::{
    AgentName, Effort, LabelWord, LauncherName, ModelName, NameOrNone, PastSessionId,
};
use crate::notices::Notice;
use crate::shells::{BusyShell, NeedsRestart, Shell, TuiTheme};
use crate::tasks::{Assignment, Task};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentState {
    /// Until its harness shows a sign of life, even once its terminal runs: a TUI held at a trust
    /// or login dialog isn't up. A respawn or relaunch returns it here.
    Starting,
    /// Its harness has shown it is up since it last started: the state to wait on for an agent
    /// that is ready.
    Running,
    Exited,
    Unknown,
    Lost,
    Closing,
    Closed,
    Failed,
}

impl AgentState {
    /// Every state, in the order the protocol lists them.
    pub const ALL: [Self; 8] = [
        Self::Starting,
        Self::Running,
        Self::Exited,
        Self::Unknown,
        Self::Lost,
        Self::Closing,
        Self::Closed,
        Self::Failed,
    ];

    /// Closed or failed: its name may be another's now.
    pub fn ended(self) -> bool {
        matches!(self, Self::Closed | Self::Failed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Unknown => "unknown",
            Self::Lost => "lost",
            Self::Closing => "closing",
            Self::Closed => "closed",
            Self::Failed => "failed",
        }
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for AgentState {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AgentState".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        crate::schema::in_order(&Self::ALL)
    }
}

/// The harnesses Bazhen runs agents in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum HarnessId {
    ClaudeCode,
    Codex,
    Opencode,
}

impl HarnessId {
    pub const ALL: [Self; 3] = [Self::ClaudeCode, Self::Codex, Self::Opencode];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|h| h.as_str() == text)
    }

    /// The kind of ref a session of this harness is bound by.
    pub fn session_kind(self) -> ExternalRefKind {
        match self {
            Self::ClaudeCode => ExternalRefKind::ClaudeSession,
            Self::Codex => ExternalRefKind::CodexThread,
            Self::Opencode => ExternalRefKind::OpencodeSession,
        }
    }
}

/// What an agent may do without asking, as its launch chose it. Each harness takes some of these,
/// and each means the harness's own setting:
///
/// | Mode | Claude Code `--permission-mode` | Codex `approval_policy` / `sandbox_mode` | opencode's session rules |
/// |---|---|---|---|
/// | `ask` | `default` | `on-request` / `read-only` | ask for all but reading |
/// | `acceptEdits` | `acceptEdits` | — | `ask`, with edits allowed |
/// | `plan` | `plan` | — | `ask`, with edits denied |
/// | `auto` | `auto` | `on-request` / `workspace-write` | — |
/// | `readOnly` | — | `never` / `read-only` | — |
///
/// None lets an agent act unasked beyond what its harness calls safe: a launch never bypasses
/// approvals or the sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    Ask,
    AcceptEdits,
    Plan,
    Auto,
    ReadOnly,
}

impl PermissionMode {
    pub const ALL: [Self; 5] = [
        Self::Ask,
        Self::AcceptEdits,
        Self::Plan,
        Self::Auto,
        Self::ReadOnly,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::ReadOnly => "readOnly",
        }
    }

    /// The mode `text` names, as a row records it.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == text)
    }

    /// Whether `harness` has a setting this mode means.
    pub fn fits(self, harness: HarnessId) -> bool {
        match self {
            Self::Ask => true,
            Self::Auto => harness != HarnessId::Opencode,
            Self::AcceptEdits | Self::Plan => harness != HarnessId::Codex,
            Self::ReadOnly => harness == HarnessId::Codex,
        }
    }

    /// Whether an agent in this mode may start one in `other`, which lets it do no more unasked.
    pub fn allows(self, other: Self) -> bool {
        let unasked = |mode| match mode {
            Self::Plan | Self::ReadOnly => 0,
            Self::Ask => 1,
            Self::AcceptEdits => 2,
            Self::Auto => 3,
        };
        unasked(other) <= unasked(self)
    }

    /// The mode an agent in this one starts another in on `harness` unless it picks one: this mode,
    /// or the nearest the harness has that lets an agent do no more unasked. None, the person's own
    /// settings, stands for `auto` where the harness has none, though they may allow more.
    #[must_use]
    pub fn on(self, harness: HarnessId) -> Option<Self> {
        match self {
            mode if mode.fits(harness) => Some(mode),
            Self::Plan => Some(Self::ReadOnly),
            Self::ReadOnly => Some(Self::Plan),
            Self::Ask | Self::AcceptEdits => Some(Self::Ask),
            Self::Auto => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum EnvironmentKind {
    Local,
    OpencodeServer,
}

impl EnvironmentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::OpencodeServer => "opencode-server",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Environment")]
pub struct Environment {
    pub id: EnvironmentId,
    pub kind: EnvironmentKind,
    /// The machine it runs on, as a human names it; empty from a daemon before it was said.
    #[serde(default)]
    pub host: String,
}

/// How a process ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ExitStatus", tag = "type", rename_all = "lowercase")]
pub enum ExitStatus {
    Exited { code: i64 },
    Signalled { signal: String },
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum ExternalRefKind {
    ClaudeSession,
    CodexThread,
    OpencodeSession,
}

impl ExternalRefKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeSession => "claude-session",
            Self::CodexThread => "codex-thread",
            Self::OpencodeSession => "opencode-session",
        }
    }

    /// What a session of this kind is called, where one live agent at a time may hold it; none
    /// where several may.
    pub fn held_by_one(self) -> Option<&'static str> {
        match self {
            Self::ClaudeSession => None,
            Self::CodexThread => Some("Codex thread"),
            Self::OpencodeSession => Some("opencode session"),
        }
    }
}

/// A harness- or server-side object, such as a Claude Code session, a Codex thread or an
/// opencode session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ExternalRef", rename_all = "camelCase")]
pub struct ExternalRef {
    pub environment_id: EnvironmentId,
    pub kind: ExternalRefKind,
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub id: String,
}

/// Where an agent works whose session is on an opencode server elsewhere: its folder and its box
/// are there, not on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteWork", rename_all = "camelCase")]
pub struct RemoteWork {
    /// The session's folder there.
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub folder: String,
    /// The computer it is on, where the launcher's command names one: no other is taken for it.
    #[serde(rename = "box", default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub on: Option<String>,
    /// The session its launch picked; absent when it began one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ActivityValue {
    Working,
    WaitingInput,
    NeedsApproval,
    Idle,
    Done,
    Failed,
    Limited,
    Unknown,
}

impl ActivityValue {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::WaitingInput => "waiting_input",
            Self::NeedsApproval => "needs_approval",
            Self::Idle => "idle",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Limited => "limited",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ActivitySource {
    Native,
    Heuristic,
}

/// What a harness last reported an agent doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Activity", rename_all = "camelCase")]
pub struct Activity {
    pub value: ActivityValue,
    pub source: ActivitySource,
    #[serde(serialize_with = "crate::js_number::number")]
    #[cfg_attr(feature = "schema", schemars(range(min = 0, max = 1)))]
    pub confidence: f64,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub observed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(max = 200)))]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub resets_at: Option<String>,
}

/// The most of what an agent has in the background that is kept of what its harness lists.
pub const BACKGROUND_MAX: usize = 50;

/// What a thing an agent has in the background is. A monitor is a command whose output wakes the
/// agent. A job is a prompt its harness gives it at a set time: it waits, and doesn't run. Other is a
/// kind its harness has that isn't one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum BackgroundKind {
    Shell,
    Monitor,
    Subagent,
    Workflow,
    Job,
    Other,
}

impl BackgroundKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Monitor => "monitor",
            Self::Subagent => "subagent",
            Self::Workflow => "workflow",
            Self::Job => "job",
            Self::Other => "other",
        }
    }
}

/// One thing an agent has in the background.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BackgroundItem", rename_all = "camelCase")]
pub struct BackgroundItem {
    /// Its harness's id for it.
    pub id: String,
    pub kind: BackgroundKind,
    /// What the agent called it, or a job's prompt; null where it gave it no words.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub title: Option<String>,
    /// The command it runs, which may hold a secret; null for what runs none.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub command: Option<String>,
    /// When a job is next due, where its harness says.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub next_at: Option<String>,
    /// Whether a job comes again after that.
    pub repeats: bool,
}

/// A command may hold a secret, and a title what the agent works on: this shows how long each is.
impl std::fmt::Debug for BackgroundItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundItem")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("title", &self.title.as_ref().map(String::len))
            .field("command", &self.command.as_ref().map(String::len))
            .field("next_at", &self.next_at)
            .field("repeats", &self.repeats)
            .finish()
    }
}

/// What an agent has in the background, as its harness last said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Background", rename_all = "camelCase")]
pub struct Background {
    pub items: Vec<BackgroundItem>,
    /// When its harness said so, at the end of the agent's last turn; null when that was before
    /// the daemon last started, which then can't tell, and where it is `live`.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub as_of: Option<String>,
    /// Its harness tells each change as it comes, so this is how it is now.
    pub live: bool,
}

impl Background {
    /// How much it is; none where it is nothing.
    #[must_use]
    pub fn count(&self) -> Option<BackgroundCount> {
        let (jobs, running): (Vec<_>, Vec<_>) = self
            .items
            .iter()
            .partition(|item| item.kind == BackgroundKind::Job);
        let one_kind = running
            .first()
            .map(|first| first.kind)
            .filter(|kind| running.iter().all(|item| item.kind == *kind));
        (!self.items.is_empty()).then(|| BackgroundCount {
            running: u32::try_from(running.len()).unwrap_or(u32::MAX),
            kind: one_kind,
            jobs: u32::try_from(jobs.len()).unwrap_or(u32::MAX),
            next_job_at: jobs.iter().filter_map(|job| job.next_at.clone()).min(),
        })
    }
}

/// How much an agent has in the background, and never what: a command may hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BackgroundCount", rename_all = "camelCase")]
pub struct BackgroundCount {
    /// How many run, its jobs aside.
    pub running: u32,
    /// What those are, where all are one kind.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<BackgroundKind>")
    )]
    pub kind: Option<BackgroundKind>,
    /// How many jobs it has scheduled.
    pub jobs: u32,
    /// When the first of those is due, where its harness says.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub next_job_at: Option<String>,
}

/// The most usage limits a usage holds.
pub const USAGE_LIMITS_MAX: usize = 20;

/// One of an account's usage limits: the share of it in use, and when it resets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UsageLimit", rename_all = "camelCase")]
pub struct UsageLimit {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 60)))]
    pub window: String,
    #[serde(serialize_with = "crate::js_number::number")]
    #[cfg_attr(feature = "schema", schemars(range(min = 0)))]
    pub used_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub resets_at: Option<String>,
}

/// The model an agent runs and its effort, how full its context is and how near each usage limit its account
/// is, each part once its harness says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Usage", rename_all = "camelCase")]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(max = 200)))]
    pub model: Option<String>,
    /// The effort that model runs at now, which may differ from the one its launch named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::js_number::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "f64", range(min = 0, max = 100)))]
    pub context_used_percent: Option<f64>,
    /// How many tokens its context holds, to the nearest thousand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub context_used_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "u64", range(min = 1)))]
    pub context_window_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Vec<UsageLimit>", length(max = USAGE_LIMITS_MAX))
    )]
    pub limits: Option<Vec<UsageLimit>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AgentCommand {
    Close,
    Respawn,
    Restart,
    Signal,
    Relaunch,
}

/// An agent's latest note on any task, the first line of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Headline", rename_all = "camelCase")]
pub struct Headline {
    pub text: String,
    pub task_id: TaskId,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
}

/// What a start is doing before its terminal runs, where that may take minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum StartPhase {
    /// Its harness installs what it runs on first, once for every agent on it.
    Installing,
    /// Its launcher's command starts what it runs on, and may wait for a sign-in no one is shown.
    Launching,
}

impl StartPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Installing => "installing",
            Self::Launching => "launching",
        }
    }
}

/// A start's phase, and what its harness is doing in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StartDetail")]
pub struct StartDetail {
    pub phase: StartPhase,
    /// In the harness's words, as they follow "while".
    pub doing: String,
}

fn dark() -> TuiTheme {
    TuiTheme::Dark
}

fn only_dark() -> Vec<TuiTheme> {
    vec![TuiTheme::Dark]
}

/// An agent. A field with a default is missing from a daemon older than it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Agent", rename_all = "camelCase")]
pub struct Agent {
    pub id: AgentId,
    /// Empty only from a daemon older than names.
    #[serde(default)]
    pub name: String,
    pub environment_id: EnvironmentId,
    pub harness: HarnessId,
    pub project: String,
    pub cwd: String,
    pub state: AgentState,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<TerminalId>")
    )]
    pub terminal_id: Option<TerminalId>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub generation: Option<u64>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ExternalRef>")
    )]
    pub external_ref: Option<ExternalRef>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ExitStatus>")
    )]
    pub exit: Option<ExitStatus>,
    #[serde(default = "dark")]
    pub theme: TuiTheme,
    #[serde(default = "only_dark")]
    pub themes: Vec<TuiTheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Activity"))]
    pub activity: Option<Activity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Usage"))]
    pub usage: Option<Usage>,
    #[serde(default)]
    pub attach_command: Option<String>,
    #[serde(default)]
    pub commands: Vec<AgentCommand>,
    #[serde(default)]
    pub resumable: bool,
    #[serde(default)]
    pub can_open_shell: bool,
    /// The agent that launched it to delegate to it; null when the human did.
    #[serde(default)]
    pub launched_by: Option<AgentId>,
    #[serde(default)]
    pub listening: bool,
    /// How much it has in the background, as its harness last said; null for nothing, or where that
    /// isn't known. No event tells of a change.
    #[serde(default)]
    pub background: Option<BackgroundCount>,
    #[serde(default)]
    pub headline: Option<Headline>,
    #[serde(default)]
    pub needs_restart: Option<NeedsRestart>,
    /// The model its launch asked for, which every start of it is given; null for the harness's
    /// own. What the harness reports it runs on is `usage.model`.
    #[serde(default)]
    pub model: Option<ModelName>,
    /// The effort its launch asked for, which every start of it is given; null for the harness's
    /// own.
    #[serde(default)]
    pub effort: Option<Effort>,
    /// The size its launch has its harness shorten the conversation at, which every start of it is
    /// given; null for the harness's own.
    #[serde(default)]
    pub compact_window_tokens: Option<u32>,
    /// The permission mode its launch asked for, which every start of it is given; null for the
    /// daemon's default or the harness's own.
    #[serde(default)]
    pub permission_mode: Option<PermissionMode>,
    /// The launcher in the user's `config.toml` that every start of it goes through; null for the
    /// harness's own command.
    #[serde(default)]
    pub launcher: Option<LauncherName>,
    /// Where it works, when that isn't this computer; null when it is, where `cwd` is its folder.
    #[serde(default)]
    pub remote: Option<RemoteWork>,
    /// What the layer that launched it labelled it with, each label's value by its key; none for
    /// one launched through no layer.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Labels"))]
    pub labels: BTreeMap<LabelWord, LabelWord>,
    /// Whether the prompt it would start with now differs from the one its last start gave it.
    #[serde(default)]
    pub prompt_changed: bool,
    /// When the start it waits on was requested, while it is starting with its terminal being
    /// created or exited: a launch, respawn or relaunch whose outcome isn't recorded yet. Null
    /// otherwise. One requested over `START_OVERDUE_AFTER_MS` ago is one the daemon is settling.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::schema::Timestamp>")
    )]
    pub start_requested_at: Option<String>,
    /// What the start it waits on is doing; null for one with nothing to say, and with no such
    /// start. No event tells of a change.
    #[serde(default)]
    pub starting: Option<StartDetail>,
    /// When it last started: its launch, or the answer to its last respawn or relaunch that took,
    /// whichever came last. Not its first launch: a respawn its runtime answered sets it again,
    /// and one refused leaves it. A database upgraded from a daemon older than it dates it from
    /// the starts its event log still keeps, so an older start stands in where retention retired
    /// the newest. Null only from a daemon older than it.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::schema::Timestamp>")
    )]
    pub last_started_at: Option<String>,
}

/// The longest folder path an agent or a shell opens in, in bytes: Linux's `PATH_MAX`, less the
/// NUL it counts. A longer one is refused, so a folder bounds what a view writes of it.
pub const CWD_MAX_BYTES: usize = 4095;

/// The most characters an agent's notes folder is set by, and a page of a plugin: a project and a path
/// in it.
pub const NOTES_FOLDER_MAX_CHARS: usize = 200;

/// How long after its request a start is overdue, in milliseconds: twice the time a holder has
/// to answer, after which one that started has answered, and the daemon settles one that didn't.
pub const START_OVERDUE_AFTER_MS: u64 = 4000;

/// Everything the daemon holds, consistent as of `event_id` in store `epoch`. A list is missing
/// from a daemon older than it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "StateSnapshot", rename_all = "camelCase")]
pub struct StateSnapshot {
    pub epoch: String,
    pub event_id: u64,
    pub environments: Vec<Environment>,
    pub agents: Vec<Agent>,
    pub attention: Vec<Attention>,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub shells: Vec<Shell>,
    #[serde(default)]
    pub tasks: Vec<Task>,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
    #[serde(default)]
    pub notices: Vec<Notice>,
    #[serde(default)]
    pub observed: Vec<ObservedMessage>,
}

impl StateSnapshot {
    /// The sections a layer fills, which the core's own reads leave empty. Every other section is
    /// the core's.
    pub const LAYER_SECTIONS: [&'static str; 2] = ["tasks", "assignments"];

    /// Puts `rows` in `section`, one of [`Self::LAYER_SECTIONS`], after the rows it holds.
    ///
    /// # Errors
    ///
    /// A line saying `section` is none of them, or naming a row it can't take.
    pub fn place(
        &mut self,
        section: &str,
        rows: Vec<crate::views::JsonObject>,
    ) -> Result<(), String> {
        fn typed<T: serde::de::DeserializeOwned>(
            section: &str,
            rows: Vec<crate::views::JsonObject>,
        ) -> Result<Vec<T>, String> {
            rows.into_iter()
                .enumerate()
                .map(|(at, row)| {
                    serde_json::from_value(serde_json::Value::Object(row))
                        .map_err(|err| format!("row {at} of {section}: {err}"))
                })
                .collect()
        }
        match section {
            "tasks" => self.tasks.extend(typed(section, rows)?),
            "assignments" => self.assignments.extend(typed(section, rows)?),
            _ => {
                return Err(format!(
                    "{section} is no section of the state a layer fills"
                ));
            }
        }
        Ok(())
    }
}

/// `POST /v1/agents/:id/rename`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RenameAgentRequest", rename_all = "camelCase")]
pub struct RenameAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub name: AgentName,
}

/// `POST /v1/agents/:id/pin`: whether the agent stands before those of its project not pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PinAgentRequest", rename_all = "camelCase")]
pub struct PinAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub pinned: bool,
}

/// Who the daemon takes the request that asked to be: an agent, or the human as none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CallerResponse", rename_all = "camelCase")]
pub struct CallerResponse {
    /// Required, null for the human: optional, any JSON object would read as the human, such as
    /// a success from another build that holds no `agentId`.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub agent_id: Option<AgentId>,
}

/// What a command on an agent produced: the events it recorded, none if there was nothing to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "AgentCommandResponse", rename_all = "camelCase")]
pub struct AgentCommandResponse {
    pub agent_id: AgentId,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// A signal a running agent's process may be sent, in place of typing a key into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "UPPERCASE")]
pub enum Signal {
    Sigint,
    Sigterm,
    Sighup,
    Sigkill,
}

impl Signal {
    pub const ALL: [Self; 4] = [Self::Sigint, Self::Sigterm, Self::Sighup, Self::Sigkill];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sigint => "SIGINT",
            Self::Sigterm => "SIGTERM",
            Self::Sighup => "SIGHUP",
            Self::Sigkill => "SIGKILL",
        }
    }
}

/// The compaction windows a launch may ask for, in tokens.
pub const COMPACT_WINDOW_TOKENS: std::ops::RangeInclusive<u32> = 100_000..=10_000_000;

/// Which instructions of Bazhen's a launch gives its agent; a launch that names none gives those
/// an agent is told by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum LaunchInstructions {
    /// None of those an agent is told by default, at its launch and at each restart: a Plain agent,
    /// told a few words on Bazhen and the user's own for every agent.
    None,
}

/// `POST /v1/agents`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("x-bazhen-check" = "permissionModeFitsHarness")))]
#[serde(remote = "LaunchAgentRequest", rename_all = "camelCase")]
pub struct LaunchAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub harness: HarnessId,
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub cwd: String,
    /// The project the agent is asked to be in, or none. Left out, the daemon says which it is in.
    /// An agent in none has an empty `project` in the daemon's messages.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "NameOrNone"))]
    pub project: Option<NameOrNone>,
    /// The columns its terminal starts with, 120 when absent: the first view to open it still sizes it.
    #[serde(
        default,
        deserialize_with = "crate::js_number::optional_whole",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(
            with = "u16",
            range(min = *crate::stream::VIEW_SIDE.start(), max = *crate::stream::VIEW_SIDE.end())
        )
    )]
    pub cols: Option<u16>,
    /// The rows its terminal starts with, 40 when absent: the first view to open it still sizes it.
    #[serde(
        default,
        deserialize_with = "crate::js_number::optional_whole",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(
            with = "u16",
            range(min = *crate::stream::VIEW_SIDE.start(), max = *crate::stream::VIEW_SIDE.end())
        )
    )]
    pub rows: Option<u16>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentName"))]
    pub name: Option<AgentName>,
    /// Tokens of context before the harness compacts it, from 100 000 to 10 000 000.
    #[serde(
        default,
        deserialize_with = "crate::js_number::optional_whole",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::CompactWindowTokens")
    )]
    pub compact_window_tokens: Option<u32>,
    /// The model the harness starts on; absent, the harness's own choice.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// How hard its model thinks, as `GET /v1/harnesses/:harness/models` lists it for the model;
    /// absent, the harness's own choice. One the model doesn't take is refused, but through a
    /// launcher, whose models aren't asked for.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    /// What the agent may do without asking; absent, the daemon's default or the harness's own.
    /// One its harness doesn't take is refused.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "PermissionMode"))]
    pub permission_mode: Option<PermissionMode>,
    /// One of the folder's past sessions on the harness, as `GET /v1/harnesses/:harness/sessions`
    /// lists them: the agent starts on a copy of it, which it holds alone, and the original is
    /// left as it was. Absent, a new session.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "PastSessionId"))]
    pub session: Option<PastSessionId>,
    /// `none` starts a Plain agent, told a few words on Bazhen and the user's own for every agent, and
    /// not how to work with it; absent, it is told what every agent is by default. `POST /v1/presets/{preset}/agents` refuses it.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "LaunchInstructions"))]
    pub instructions: Option<LaunchInstructions>,
    /// The launcher in the user's `config.toml` to start the harness through, as `GET /v1/launchers`
    /// lists them; absent, by the harness's own command. One that starts another harness, or that
    /// can't be used, is refused.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "LauncherName"))]
    pub launcher: Option<LauncherName>,
    /// The launcher's digest as the person asking was shown it. Their launch is refused if the
    /// launcher is another now, or, with none given, if no person has started it as it is.
    /// Nothing is read from an agent's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
    /// Where on the launcher's own computer to start, for one that is `remote`, and only for one:
    /// `cwd` says nothing of a folder there. Absent, on a new session in the one repository its
    /// sessions are in; with several, or none, the launch is refused and names them.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "RemoteStart"))]
    pub remote: Option<RemoteStart>,
}

/// The most code points a folder on a launcher's own computer has.
pub const REMOTE_FOLDER_MAX: usize = 4096;

/// The most characters the id of a session there has.
pub const REMOTE_SESSION_ID_MAX: usize = 128;

/// Whether `id` can be a session's on an opencode server.
#[must_use]
pub fn is_remote_session(id: &str) -> bool {
    (1..=REMOTE_SESSION_ID_MAX).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Where a launch through a `remote` launcher starts: on a session that is there, or on a new one
/// in a folder that is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteStart", rename_all = "camelCase")]
pub struct RemoteStart {
    /// The folder there of a new session, a path from `/`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(
            with = "String",
            length(max = REMOTE_FOLDER_MAX),
            regex(pattern = r"^\/.*")
        )
    )]
    pub folder: Option<String>,
    /// The session to go on with, itself and not a copy.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9A-Za-z_]{1,128}$"))
    )]
    pub session: Option<String>,
}

/// What a launch produced: the agent, its terminal once it has one, and the events recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LaunchAgentResponse", rename_all = "camelCase")]
pub struct LaunchAgentResponse {
    pub agent_id: AgentId,
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<TerminalId>")
    )]
    pub terminal_id: Option<TerminalId>,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
    /// The model the agent was started on, asked for or its launcher's own; left out where neither
    /// names one, which leaves it to the harness or to the session it goes on with.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// The effort it was started at, likewise.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    /// Whether `effort` is `config.toml`'s and went to the harness as it is, as the harness couldn't
    /// say in time which ones its model takes. Absent where it isn't so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub effort_unchecked: bool,
}

/// What is said of an agent whose [`LaunchAgentResponse::effort_unchecked`] is true.
pub const EFFORT_UNCHECKED: &str = "The effort from config.toml wasn't checked: the harness didn't say \
     which ones the model takes.";

/// `POST /v1/agents/default-name`: the folder and project a launch would be asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DefaultAgentNameRequest", rename_all = "camelCase")]
pub struct DefaultAgentNameRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1)))]
    pub cwd: String,
    /// The project the agent is asked to be in, or none. Left out, the daemon says which it is in.
    /// An agent in none has an empty `project` in the daemon's messages.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "NameOrNone"))]
    pub project: Option<NameOrNone>,
}

/// The name a launch asking for no name would take now, and the project it would record. Nothing
/// is held for it: a launch in between may take the name, and one with no name then takes the
/// next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DefaultAgentNameResponse", rename_all = "camelCase")]
pub struct DefaultAgentNameResponse {
    pub name: String,
    pub project: String,
}

/// One of a folder's past sessions on a harness, which a launch may start a copy of.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PastSession", rename_all = "camelCase")]
pub struct PastSession {
    pub id: PastSessionId,
    /// Its title, the user's own before the harness's; null for one without.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub title: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub updated_at: String,
    /// The agent not ended that is on it now, or null.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub held_by: Option<AgentId>,
}

impl std::fmt::Debug for PastSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PastSession")
            .field("id", &self.id)
            .field("title_len", &self.title.as_ref().map(String::len))
            .field("updated_at", &self.updated_at)
            .field("held_by", &self.held_by)
            .finish()
    }
}

/// `GET /v1/harnesses/:harness/sessions?cwd=<dir>`: up to 50 of the folder's past sessions on
/// the harness, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PastSessionsResponse", rename_all = "camelCase")]
pub struct PastSessionsResponse {
    pub sessions: Vec<PastSession>,
}

/// A model a harness offers, as it lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HarnessModel", rename_all = "camelCase")]
pub struct HarnessModel {
    /// What a launch's `model` takes for it.
    pub id: ModelName,
    pub name: String,
    /// What the harness says of it, or null.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub description: Option<String>,
    /// What a launch's `effort` takes on it, in the harness's own order; absent where it takes none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<Effort>,
}

/// `GET /v1/harnesses/:harness/models`: the models a launch on the harness may name, in its own
/// order, as the user's settings leave them. It marks no default, as those settings may pick
/// another than the harness would.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HarnessModelsResponse", rename_all = "camelCase")]
pub struct HarnessModelsResponse {
    pub models: Vec<HarnessModel>,
}

/// Whether a person has started an agent through a launcher as `config.toml` has it now, after
/// which agents can start others through it too: `no` when none has through one of its name, or
/// its entry can't be read, and `changed` when its harness or command was another then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum LauncherStarted {
    Yes,
    No,
    Changed,
}

/// `command` as a shell would take it: a word that holds more than letters, digits and
/// `%+,-./:=@_` is quoted, so no two commands read the same.
#[must_use]
pub fn typed(command: &[String]) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "%+,-./:=@_".contains(c);
    let words: Vec<String> = command
        .iter()
        .map(|word| {
            if !word.is_empty() && word.chars().all(plain) {
                word.clone()
            } else {
                format!("'{}'", word.replace('\'', r"'\''"))
            }
        })
        .collect();
    words.join(" ")
}

/// A launcher in the user's `config.toml`: a harness started through a command of theirs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ListedLauncher", rename_all = "camelCase")]
pub struct ListedLauncher {
    /// What a launch's `launcher` takes for it.
    pub name: LauncherName,
    /// The harness it starts; null when its entry can't be read.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<HarnessId>")
    )]
    pub harness: Option<HarnessId>,
    /// Its program and that one's first arguments; none when its entry can't be read.
    pub command: Vec<String>,
    /// For one whose sessions are on another computer, the command that opens the way there, which
    /// may start that computer. It runs only where a person asks for it, by
    /// `POST /v1/launchers/:name/connect`. Absent where the entry names none.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<String>"))]
    pub connect: Option<Vec<String>>,
    /// The models `config.toml` offers for it, which `GET /v1/harnesses/:harness/models` doesn't
    /// know of.
    pub models: Vec<ModelName>,
    /// The model a new session through it starts on where the launch names none.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// The effort it starts at then. A launch that names another model goes without it.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    /// Whether its sessions are on another computer, where its command says a server is: a launch
    /// through it says where in `remote`, and `GET /v1/launchers/:name/sessions` lists them.
    #[serde(default)]
    pub remote: bool,
    /// Whether a person has started it as it is now.
    pub started: LauncherStarted,
    /// Of its name, harness and commands: a person's start through it carries it back. Null when
    /// its entry can't be read.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(
            with = "crate::schema::Required<String>",
            regex(pattern = "^[0-9a-f]{64}$")
        )
    )]
    pub digest: Option<String>,
    /// Why no agent can be started through it now; null when one can.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
}

/// Its commands are the user's: it shows only how many words they have.
impl std::fmt::Debug for ListedLauncher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListedLauncher")
            .field("name", &self.name)
            .field("harness", &self.harness)
            .field("command", &self.command.len())
            .field("connect", &self.connect.as_ref().map(Vec::len))
            .field("models", &self.models)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("remote", &self.remote)
            .field("started", &self.started)
            .field("digest", &self.digest)
            .field("problem", &self.problem)
            .finish()
    }
}

/// What `config.toml` says new sessions of a harness by itself start on, under `[harnesses]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HarnessDefaults", rename_all = "camelCase")]
pub struct HarnessDefaults {
    pub harness: HarnessId,
    /// The model a new session starts on where the launch names none.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ModelName"))]
    pub model: Option<ModelName>,
    /// The effort it starts at then. A launch that names another model goes without it.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Effort"))]
    pub effort: Option<Effort>,
    /// The models offered for it beside those `GET /v1/harnesses/:harness/models` lists.
    pub models: Vec<ModelName>,
}

/// `GET /v1/launchers`: the launchers `config.toml` names, by name, and what it says of the harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LaunchersResponse", rename_all = "camelCase")]
pub struct LaunchersResponse {
    pub launchers: Vec<ListedLauncher>,
    /// Each harness it says something of. Empty from an older daemon.
    #[serde(default)]
    pub harnesses: Vec<HarnessDefaults>,
    /// What is wrong with the table itself, such as names that can't be used; null when nothing.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    /// That an agent can be started through nothing: no harness's own program is on the `PATH`
    /// agents get, and `config.toml` names no launcher. Absent where one is found, where the daemon
    /// can't know, and from an older one.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "NoneFound"))]
    pub none_found: Option<NoneFound>,
}

/// No harness's program was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NoneFound")]
pub struct NoneFound {
    /// The login shell that didn't say where to look, so there may be one all the same. Absent where
    /// it did, and where none was asked.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "UnansweredShell"))]
    pub unanswered: Option<UnansweredShell>,
}

/// A login shell that gave no environment, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UnansweredShell")]
pub struct UnansweredShell {
    pub shell: String,
    pub why: String,
}

/// A session on a launcher's own computer, which a launch may go on with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteSession", rename_all = "camelCase")]
pub struct RemoteSession {
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9A-Za-z_]{1,128}$")))]
    pub id: String,
    /// Its title there, on one line; empty for one without.
    pub title: String,
    /// Its folder there.
    pub folder: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub updated_at: String,
    /// Whether a turn of it runs there now.
    pub working: bool,
    /// The agent not ended that is on it, or null.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub held_by: Option<AgentId>,
}

/// A title is a person's text: it shows only its length.
impl std::fmt::Debug for RemoteSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteSession")
            .field("id", &self.id)
            .field("title_len", &self.title.len())
            .field("folder", &self.folder)
            .field("updated_at", &self.updated_at)
            .field("working", &self.working)
            .field("held_by", &self.held_by)
            .finish()
    }
}

/// `GET /v1/launchers/:name/sessions?search=<words>&digest=<digest>`: up to 100 of the sessions on
/// the computer of a `remote` launcher that a person began there, newest first. Asking runs the
/// launcher's command, so a person's is refused as their launch through it would be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteSessionsResponse", rename_all = "camelCase")]
pub struct RemoteSessionsResponse {
    /// The computer, where the launcher's command names it, else null.
    #[serde(rename = "box", deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub on: Option<String>,
    pub sessions: Vec<RemoteSession>,
    /// The repositories those sessions are in, that of the newest first. Where none is in one, the
    /// folder the server there was started in.
    pub repositories: Vec<String>,
}

/// `POST /v1/launchers/:name/connect`, a person's alone: opens the way to the computer of a `remote`
/// launcher with its `connect`, or joins one who does so already. `digest` is the launcher's as the
/// person was shown it. Answered at once with a [`LauncherConnection`], as it may take minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConnectLauncherRequest")]
pub struct ConnectLauncherRequest {
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{64}$")))]
    pub digest: String,
}

/// How far a launcher's `connect` is, as it was last asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ConnectState {
    /// Nobody has asked for it as the launcher is now since the daemon started.
    None,
    Connecting,
    /// It ended well, whatever became of the way since.
    Connected,
    Failed,
}

/// `GET /v1/launchers/:name/connect`, a person's alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "LauncherConnection", rename_all = "camelCase")]
pub struct LauncherConnection {
    pub state: ConnectState,
    /// For how many seconds it has been connecting.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "u64"))]
    pub for_seconds: Option<u64>,
    /// Why it failed, for a person.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub why: Option<String>,
}

impl LauncherConnection {
    /// How long it has been connecting, as a person reads it.
    #[must_use]
    pub fn lasting(&self) -> String {
        let seconds = self.for_seconds.unwrap_or_default();
        match (seconds / 60, seconds % 60) {
            (0, s) => format!("{s} s"),
            (min, 0) => format!("{min} min"),
            (min, s) => format!("{min} min {s} s"),
        }
    }
}

/// `POST /v1/agents/:id/close`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CloseAgentRequest", rename_all = "camelCase")]
pub struct CloseAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub force: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<TerminalId>"))]
    pub keep_shells: Option<Vec<TerminalId>>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub confirm_busy: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<BusyShell>"))]
    pub confirmed_busy: Option<Vec<BusyShell>>,
}

/// `POST /v1/agents/:id/respawn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RespawnAgentRequest", rename_all = "camelCase")]
pub struct RespawnAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    /// The digest of the agent's launcher as the person asking was shown it. The start is refused
    /// if the launcher is another now, or, with none given, if no person has started it as it is. Nothing
    /// is read from an agent's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
}

/// `POST /v1/agents/:id/restart`: a running agent's program stopped and started again on its
/// conversation, in the same terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RestartAgentRequest", rename_all = "camelCase")]
pub struct RestartAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    /// As a respawn's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
    /// Restart it though it is at work, or may be; without it such an agent is refused as `busy`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub confirm_busy: Option<bool>,
}

/// `POST /v1/agents/:id/relaunch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RelaunchAgentRequest", rename_all = "camelCase")]
pub struct RelaunchAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub fresh: Option<bool>,
    /// The digest of the agent's launcher as the person asking was shown it. The start is refused
    /// if the launcher is another now, or, with none given, if no person has started it as it is. Nothing
    /// is read from an agent's.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", regex(pattern = "^[0-9a-f]{64}$"))
    )]
    pub launcher_digest: Option<String>,
}

/// `POST /v1/agents/:id/signal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SignalAgentRequest", rename_all = "camelCase")]
pub struct SignalAgentRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    pub signal: Signal,
}

crate::object::objects!(
    Environment,
    ExitStatus,
    ExternalRef,
    RemoteWork,
    Activity,
    BackgroundItem,
    Background,
    BackgroundCount,
    UsageLimit,
    Usage,
    Headline,
    StartDetail,
    Agent,
    StateSnapshot,
    PinAgentRequest,
    RenameAgentRequest,
    CallerResponse,
    AgentCommandResponse,
    LaunchAgentRequest,
    RemoteStart,
    LaunchAgentResponse,
    DefaultAgentNameRequest,
    DefaultAgentNameResponse,
    PastSession,
    PastSessionsResponse,
    HarnessModel,
    HarnessModelsResponse,
    ListedLauncher,
    UnansweredShell,
    NoneFound,
    HarnessDefaults,
    LaunchersResponse,
    RemoteSession,
    RemoteSessionsResponse,
    ConnectLauncherRequest,
    LauncherConnection,
    CloseAgentRequest,
    RespawnAgentRequest,
    RestartAgentRequest,
    RelaunchAgentRequest,
    SignalAgentRequest,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::from_slice;

    #[test]
    fn says_how_long_it_has_been_connecting_in_minutes_and_seconds() {
        let said = [0, 59, 60, 80, 600].map(|seconds| {
            LauncherConnection {
                state: ConnectState::Connecting,
                for_seconds: Some(seconds),
                why: None,
            }
            .lasting()
        });
        assert_eq!(said, ["0 s", "59 s", "1 min", "1 min 20 s", "10 min"]);
    }

    #[test]
    fn counts_what_runs_in_the_background_apart_from_the_jobs_and_names_its_kind_where_all_are_one()
    {
        use BackgroundKind::{Job, Monitor, Shell};
        let count = |items: &[(BackgroundKind, Option<&str>)]| {
            let items = items.iter().map(|(kind, next_at)| BackgroundItem {
                id: "b1".to_owned(),
                kind: *kind,
                title: None,
                command: None,
                next_at: next_at.map(str::to_owned),
                repeats: false,
            });
            let all = Background {
                items: items.collect(),
                as_of: None,
                live: true,
            };
            all.count()
                .map(|c| (c.running, c.kind, c.jobs, c.next_job_at))
        };
        let (early, late) = ("2026-12-28T10:20:00.000Z", "2026-12-29T09:00:00.000Z");
        assert_eq!(
            [
                count(&[]),
                count(&[(Shell, None), (Shell, None)]),
                count(&[(Shell, None), (Monitor, None), (Job, None)]),
                count(&[(Job, Some(late)), (Job, None), (Job, Some(early))]),
            ],
            [
                None,
                Some((2, Some(Shell), 0, None)),
                Some((2, None, 1, None)),
                Some((0, None, 3, Some(early.to_owned()))),
            ]
        );
    }

    #[test]
    fn no_two_commands_are_shown_alike() {
        let shown =
            |words: &[&str]| typed(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            [
                shown(&["env", "A=1", "~/bin/wrapper", "--flag", "x", "claude"]),
                shown(&["env", "A=1", "/bin/wrapper", "--flag x", "claude"]),
                shown(&["sh", "-c", "it's  $HOME", ""]),
            ],
            [
                "env A=1 '~/bin/wrapper' --flag x claude",
                "env A=1 /bin/wrapper '--flag x' claude",
                r"sh -c 'it'\''s  $HOME' ''",
            ]
        );
    }

    #[test]
    fn an_agent_may_start_others_in_its_mode_and_the_stricter_ones_alone() {
        let may = PermissionMode::ALL.map(|own| {
            let allowed = PermissionMode::ALL.into_iter().filter(|m| own.allows(*m));
            (own.as_str(), allowed.map(PermissionMode::as_str).collect())
        });
        let strictest = || vec!["plan", "readOnly"];
        assert_eq!(
            may,
            [
                ("ask", vec!["ask", "plan", "readOnly"]),
                (
                    "acceptEdits",
                    vec!["ask", "acceptEdits", "plan", "readOnly"]
                ),
                ("plan", strictest()),
                (
                    "auto",
                    vec!["ask", "acceptEdits", "plan", "auto", "readOnly"]
                ),
                ("readOnly", strictest()),
            ]
        );
    }

    #[test]
    fn a_mode_a_harness_lacks_is_the_nearest_it_has_and_never_a_looser_one_or_none_for_auto() {
        let on = PermissionMode::ALL.map(|mode| {
            let on = HarnessId::ALL.map(|harness| mode.on(harness));
            let looser = on.iter().flatten().find(|on| !mode.allows(**on));
            assert_eq!(looser, None, "{mode:?}: {on:?}");
            (
                mode.as_str(),
                on.map(|on| on.map_or("none", PermissionMode::as_str)),
            )
        });
        assert_eq!(
            on,
            [
                ("ask", ["ask", "ask", "ask"]),
                ("acceptEdits", ["acceptEdits", "ask", "acceptEdits"]),
                ("plan", ["plan", "readOnly", "plan"]),
                ("auto", ["auto", "auto", "none"]),
                ("readOnly", ["plan", "readOnly", "plan"]),
            ],
            "each on Claude Code, then on Codex, then on opencode"
        );
    }

    #[test]
    fn every_harness_is_listed_once_in_all() {
        // No wildcard arm: a new variant fails to compile here until it is counted.
        let position = |h: HarnessId| match h {
            HarnessId::ClaudeCode => 0,
            HarnessId::Codex => 1,
            HarnessId::Opencode => 2,
        };
        let positions: Vec<usize> = HarnessId::ALL.into_iter().map(position).collect();
        assert_eq!(positions, (0..positions.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_caller_is_an_agent_or_the_human_and_a_refusal_is_neither() {
        let agent = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
        let read = |json: &str| from_slice::<CallerResponse>(json.as_bytes()).ok();
        assert_eq!(
            [
                read(&format!(r#"{{"agentId":"{agent}"}}"#)),
                read(r#"{"agentId":null}"#),
                read(r#"{"error":"forbidden","message":"Codex thread t is no live agent's"}"#),
            ],
            [
                Some(CallerResponse {
                    agent_id: AgentId::parse(agent)
                }),
                Some(CallerResponse { agent_id: None }),
                None,
            ]
        );
    }
}
