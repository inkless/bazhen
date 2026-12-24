//! Shells, and what agents and shells share: the theme a terminal is drawn in, and the restart a
//! terminal on an older holder needs.

use serde::{Deserialize, Serialize};

use crate::events::TerminalFailedReason;
use crate::ids::{AgentId, EnvironmentId, TerminalId};

/// Light or dark: the background a TUI is started for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TuiTheme {
    Light,
    Dark,
}

impl TuiTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The theme `text` names, as a row records it.
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Light, Self::Dark]
            .into_iter()
            .find(|theme| theme.as_str() == text)
    }
}

/// Set while a terminal runs on a holder this build can't fully serve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedsRestart", rename_all = "camelCase")]
pub struct NeedsRestart {
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<u64>", range(min = 1))
    )]
    pub holder_pid: Option<u64>,
    #[serde(default)]
    pub served: bool,
}

/// Why a shell failed to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellFailure")]
pub struct ShellFailure {
    pub reason: TerminalFailedReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TerminalState {
    Creating,
    Running,
    Exited,
    Unknown,
    Lost,
    Closing,
    Closed,
    Failed,
}

impl TerminalState {
    /// The state `text` names, as a row records it.
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Creating,
            Self::Running,
            Self::Exited,
            Self::Unknown,
            Self::Lost,
            Self::Closing,
            Self::Closed,
            Self::Failed,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }

    /// Closed or failed: it will run nothing again.
    pub fn ended(self) -> bool {
        matches!(self, Self::Closed | Self::Failed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Creating => "creating",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ShellCommand {
    Close,
    Restart,
    Rename,
    Unlink,
}

/// What can be done about a shell in `state`, linked to an agent or not, in the order a client
/// shows it: what the snapshot offers is what a command accepts.
pub fn shell_commands(state: TerminalState, linked: bool) -> Vec<ShellCommand> {
    use TerminalState::{Closing, Creating, Failed, Lost, Running};
    let listed = matches!(state, Running | Lost | Closing | Creating);
    [
        (listed || state == Failed, ShellCommand::Close),
        (state == Lost, ShellCommand::Restart),
        (listed, ShellCommand::Rename),
        (linked && state == Running, ShellCommand::Unlink),
    ]
    .into_iter()
    .filter_map(|(offered, command)| offered.then_some(command))
    .collect()
}

/// A program the user was shown running in a shell, and chose to end with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "BusyShell", rename_all = "camelCase")]
pub struct BusyShell {
    pub terminal_id: TerminalId,
    #[cfg_attr(feature = "schema", schemars(length(max = 200)))]
    pub program: String,
}

/// The program a shell runs in its foreground, and since when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Foreground")]
pub struct Foreground {
    pub command: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub since: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Shell", rename_all = "camelCase")]
pub struct Shell {
    pub id: TerminalId,
    pub environment_id: EnvironmentId,
    pub state: TerminalState,
    pub generation: u64,
    pub cwd: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub linked_agent_id: Option<AgentId>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub foreground: Option<Foreground>,
    pub theme: TuiTheme,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub attach_command: Option<String>,
    pub commands: Vec<ShellCommand>,
    #[serde(default)]
    pub retypeable: bool,
    #[serde(default)]
    pub needs_restart: Option<NeedsRestart>,
    /// When it began opening, while it is still being opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub creating_since: Option<String>,
    /// When it was opened. Null only from a daemon older than it.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::schema::Timestamp>")
    )]
    pub opened_at: Option<String>,
    /// The line a restart would type back, exactly while it is `retypeable`, to the user's own
    /// clients; null otherwise, and always to an agent. Never in an event: it may hold a secret
    /// typed at the shell's prompt.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::schema::ShellCommandLine>")
    )]
    pub last_command: Option<String>,
    /// The directory its shell was last seen in, `cwd` until the daemon first reads one. Null only
    /// from a daemon older than it.
    #[serde(default)]
    pub current_cwd: Option<String>,
    /// Why it failed to start, while it is `failed`; null otherwise. A failed shell stays listed,
    /// offering only `close`, until the user closes it.
    #[serde(default)]
    pub failure: Option<ShellFailure>,
    /// Whether a holder was ever recorded for it: false while it is opening, and for one closing
    /// that never started, as one given up on opening is. Null only from a daemon older than it.
    #[serde(default)]
    pub started: Option<bool>,
    /// When the daemon gives up opening it, while it is still being opened: it is then closed,
    /// once whatever may yet answer for it is. Null otherwise, and from a daemon older than it.
    #[serde(default)]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "Option<crate::schema::Timestamp>")
    )]
    pub gives_up_at: Option<String>,
    /// Whether Bazhen gave up opening it: it is closing, never having started, on the daemon's
    /// own finding, not on a close the user or its agent's close asked for. False from a daemon
    /// older than it.
    #[serde(default)]
    pub given_up: bool,
}

/// Its last command is only said to be kept or not: the line may hold a secret typed at its prompt.
impl std::fmt::Debug for Shell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            id,
            environment_id,
            state,
            generation,
            cwd,
            linked_agent_id,
            name,
            foreground,
            theme,
            attach_command,
            commands,
            retypeable,
            needs_restart,
            creating_since,
            opened_at,
            last_command,
            current_cwd,
            failure,
            started,
            gives_up_at,
            given_up,
        } = self;
        f.debug_struct("Shell")
            .field("id", id)
            .field("environment_id", environment_id)
            .field("state", state)
            .field("generation", generation)
            .field("cwd", cwd)
            .field("linked_agent_id", linked_agent_id)
            .field("name", name)
            .field("foreground", foreground)
            .field("theme", theme)
            .field("attach_command", attach_command)
            .field("commands", commands)
            .field("retypeable", retypeable)
            .field("needs_restart", needs_restart)
            .field("creating_since", creating_since)
            .field("opened_at", opened_at)
            .field("last_command_kept", &last_command.is_some())
            .field("current_cwd", current_cwd)
            .field("failure", failure)
            .field("started", started)
            .field("gives_up_at", gives_up_at)
            .field("given_up", given_up)
            .finish()
    }
}

/// `POST /v1/shells`: a shell beside an agent, in its directory, or a shell of its own in `cwd`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("x-bazhen-check" = "linkedShellTakesNoCwd")))]
#[serde(remote = "OpenShellRequest", rename_all = "camelCase")]
pub struct OpenShellRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "AgentId"))]
    pub linked_agent_id: Option<AgentId>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(min = 1)))]
    pub cwd: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "TuiTheme"))]
    pub theme: Option<TuiTheme>,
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
}

/// `POST /v1/shells/:id/close`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CloseShellRequest", rename_all = "camelCase")]
pub struct CloseShellRequest {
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
    pub confirm_busy: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "String", length(max = crate::edge::CONFIRMED_PROGRAM_MAX_CHARS))
    )]
    pub confirmed_program: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub force: Option<bool>,
}

/// What a command on a shell produced: the shell it was on, and the events it recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellCommandResponse", rename_all = "camelCase")]
pub struct ShellCommandResponse {
    pub terminal_id: TerminalId,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/shells/:id/restart`: a new shell in a lost one's place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RestartShellRequest", rename_all = "camelCase")]
pub struct RestartShellRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "TuiTheme"))]
    pub theme: Option<TuiTheme>,
    /// Type the lost shell's last line at the new shell's first prompt; only ever `true`.
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::OnlyTrue"))]
    pub retype: Option<bool>,
}

/// `POST /v1/shells/:id/rename`: a name for the shell, or `None` to take it away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RenameShellRequest", rename_all = "camelCase")]
pub struct RenameShellRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    /// Required, null or not, as zod's `.nullable()` holds it: a rename that leaves it out asks
    /// for nothing.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::ShellName>")
    )]
    pub name: Option<String>,
}

/// `POST /v1/shells/theme`: the theme every running shell is drawn in from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellsThemeRequest", rename_all = "camelCase")]
pub struct ShellsThemeRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub theme: TuiTheme,
}

/// The shells that kept their old theme, as what runs them didn't take the one chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellsThemeResponse", rename_all = "camelCase")]
pub struct ShellsThemeResponse {
    pub kept: Vec<TerminalId>,
}

/// `POST /v1/shells/:id/unlink`: makes a linked shell standalone, so its agent's close no longer
/// takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UnlinkShellRequest", rename_all = "camelCase")]
pub struct UnlinkShellRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub generation: u64,
}

/// The most code points a shell's name has once trimmed, as zod's `.max(80)` counts them.
pub const SHELL_NAME_MAX_CHARS: usize = 80;

/// The most UTF-16 units the name of the program in a shell's foreground is recorded with; a name
/// is a word, never a command line.
pub const PROGRAM_NAME_MAX: usize = 200;

/// The most UTF-8 bytes a command line kept to type back has.
pub const COMMAND_LINE_MAX_BYTES: usize = 2048;

/// Whether `line`, as a shell reported running it, is one kept to type back into the shell's
/// replacement without Enter, as `ShellCommandLine` in packages/protocol holds it. A control
/// character there is a key, not text: a newline or carriage return would run the line, and an
/// escape would drive the line editor. A line that starts with a space is one the user kept out
/// of their history, so it is kept out of this too. A Rust string holds no lone surrogate.
pub fn shell_command_line(line: &str) -> bool {
    !line.is_empty()
        && !line.starts_with(' ')
        && crate::text::showable(line)
        && !crate::text::has_invisible(line)
        && line.len() <= COMMAND_LINE_MAX_BYTES
}

/// The most code points a reported line has, as zod's `.max(2048)` on `ShellReport`'s `command`
/// counts them: a bound on the report, not on the line kept, which is [`COMMAND_LINE_MAX_BYTES`].
pub const REPORTED_LINE_MAX_CHARS: usize = 2048;

/// The most code points a shell's report token has.
pub const SHELL_TOKEN_MAX_CHARS: usize = 128;

/// What a shell's integration reports over the daemon's socket, as the shell starts running a
/// line: never over HTTP. `token` is the shell's own, from its environment.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellReport")]
pub struct ShellReport {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = SHELL_TOKEN_MAX_CHARS)))]
    pub token: String,
    /// When the shell started running the line, in microseconds since the epoch: a report earlier
    /// than the kept one, arriving late, changes nothing.
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub at: u64,
    /// The line, or `None` for one its client couldn't send whole: too long, or not UTF-8. The
    /// field is required, null or not, as zod's `.nullable()` holds it.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::ReportedLine>")
    )]
    pub command: Option<String>,
}

impl ShellReport {
    /// Whether the report holds to `ShellReport`'s bounds beyond its shape: a token of 1 to 128
    /// code points, `at` a safe integer, and a line of at most 2048 code points.
    pub fn bounded(&self) -> bool {
        token_bounded(&self.token)
            && self.at <= crate::edge::MAX_SAFE_INTEGER
            && self
                .command
                .as_ref()
                .is_none_or(|line| line.chars().count() <= REPORTED_LINE_MAX_CHARS)
    }
}

/// Neither the token nor the line it ran is shown: the token proves the shell, and the line may
/// hold a secret typed at its prompt.
impl std::fmt::Debug for ShellReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellReport")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// What a shell's integration reports over the daemon's socket once, at the shell's first prompt:
/// its line editor is reading, so a line can be typed back. `brackets` says the editor reads a
/// paste marked with the bracketed-paste sequences even before it has asked for bracketed paste,
/// so the daemon marks it itself. Only a shell's own integration says so: no request from a client
/// carries it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellPrompt")]
pub struct ShellPrompt {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = SHELL_TOKEN_MAX_CHARS)))]
    pub token: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub brackets: Option<bool>,
}

impl ShellPrompt {
    /// Whether the token is 1 to 128 code points.
    pub fn bounded(&self) -> bool {
        token_bounded(&self.token)
    }
}

/// The token proves the shell, so it is never shown.
impl std::fmt::Debug for ShellPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellPrompt")
            .field("brackets", &self.brackets)
            .finish_non_exhaustive()
    }
}

/// What a shell's integration reports over the daemon's socket instead of [`ShellPrompt`], once,
/// at the first prompt of a shell that won't take a line typed back: a line held for it is dropped
/// at once. It has a route of its own, so a daemon that predates it answers 404 rather than read
/// it as a prompt.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ShellDecline")]
pub struct ShellDecline {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = SHELL_TOKEN_MAX_CHARS)))]
    pub token: String,
}

impl ShellDecline {
    /// Whether the token is 1 to 128 code points.
    pub fn bounded(&self) -> bool {
        token_bounded(&self.token)
    }
}

/// The token proves the shell, so it is never shown.
impl std::fmt::Debug for ShellDecline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellDecline").finish_non_exhaustive()
    }
}

fn token_bounded(token: &str) -> bool {
    (1..=SHELL_TOKEN_MAX_CHARS).contains(&token.chars().count())
}

crate::object::objects!(
    ShellFailure,
    NeedsRestart,
    BusyShell,
    Foreground,
    Shell,
    OpenShellRequest,
    CloseShellRequest,
    ShellCommandResponse,
    RestartShellRequest,
    RenameShellRequest,
    ShellsThemeRequest,
    ShellsThemeResponse,
    UnlinkShellRequest,
    ShellReport,
    ShellPrompt,
    ShellDecline,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_a_line_that_can_be_typed_back_as_text() {
        let long = "a".repeat(COMMAND_LINE_MAX_BYTES);
        let kept = ["make", "echo \"$HOME\" 'a  b'", "echo café", &long];
        let refused = [
            "",
            " secret",
            "make\nrm -rf ~",
            "make\r",
            "make\u{1b}[D",
            "make\u{85}",
            "ls \u{202e}",
            "ls \u{200b}",
            "ls \u{feff}",
            &format!("{long}a"),
            &format!("{}é", "a".repeat(COMMAND_LINE_MAX_BYTES - 1)),
        ];
        assert_eq!(
            kept.map(shell_command_line),
            [true; 4],
            "a line that can be typed back is kept"
        );
        assert_eq!(
            refused.map(shell_command_line),
            [false; 11],
            "a line that can't is not"
        );
    }

    #[test]
    fn reads_a_report_as_the_hook_sends_it_and_holds_it_to_its_bounds() {
        let read = |text: &str| serde_json::from_str::<ShellReport>(text).ok();
        let report = read(r#"{"token":"t","at":7,"command":null,"extra":1}"#).unwrap();
        assert_eq!((report.at, report.command.as_deref()), (7, None));
        assert!(report.bounded());
        assert!(
            read(r#"{"token":"t","at":7}"#).is_none(),
            "command is required"
        );
        assert!(read(r#"{"token":"t","at":-1,"command":"ls"}"#).is_none());
        let bounds = [
            r#"{"token":"","at":0,"command":"ls"}"#.to_owned(),
            format!(r#"{{"token":"{}","at":0,"command":"ls"}}"#, "t".repeat(129)),
            r#"{"token":"t","at":9007199254740992,"command":"ls"}"#.to_owned(),
            format!(r#"{{"token":"t","at":0,"command":"{}"}}"#, "é".repeat(2049)),
        ];
        assert_eq!(
            bounds.map(|text| read(&text).unwrap().bounded()),
            [false; 4],
            "beyond its bounds"
        );
        let edge = format!(
            r#"{{"token":"{}","at":9007199254740991,"command":"{}"}}"#,
            "t".repeat(128),
            "é".repeat(2048)
        );
        assert!(read(&edge).unwrap().bounded(), "at its bounds");
    }

    #[test]
    fn holds_a_reported_line_to_2048_code_points_however_many_bytes_they_take() {
        let bounded = |line: String| {
            ShellReport {
                token: "t".to_owned(),
                at: 0,
                command: Some(line),
            }
            .bounded()
        };
        let taken = ["a".repeat(2048), "é".repeat(2048), "😀".repeat(2048)];
        let refused = [
            "a".repeat(2049),
            format!("{}a", "é".repeat(2048)),
            format!("{}a", "😀".repeat(2048)),
        ];
        assert_eq!(
            taken.map(bounded),
            [true; 3],
            "2048 code points, in 2048 bytes, 4096 or 8192"
        );
        assert_eq!(refused.map(bounded), [false; 3], "2049 code points");
    }

    #[test]
    fn reads_a_prompt_with_or_without_brackets_but_never_null() {
        let read = |text: &str| serde_json::from_str::<ShellPrompt>(text).ok();
        assert_eq!(read(r#"{"token":"t"}"#).unwrap().brackets, None);
        assert_eq!(
            read(r#"{"token":"t","brackets":true}"#).unwrap().brackets,
            Some(true)
        );
        assert!(read(r#"{"token":"t","brackets":null}"#).is_none());
        assert!(!read(r#"{"token":""}"#).unwrap().bounded());
        assert!(
            !serde_json::from_str::<ShellDecline>(r#"{"token":""}"#)
                .unwrap()
                .bounded()
        );
        assert!(
            serde_json::from_str::<ShellDecline>(r#"{"token":"t"}"#)
                .unwrap()
                .bounded()
        );
    }

    #[test]
    fn shows_neither_token_nor_line_in_debug() {
        let report = ShellReport {
            token: "s3cret-token".to_owned(),
            at: 1,
            command: Some("export TOKEN=s3cret".to_owned()),
        };
        let prompt = ShellPrompt {
            token: "s3cret-token".to_owned(),
            brackets: None,
        };
        let decline = ShellDecline {
            token: "s3cret-token".to_owned(),
        };
        let shown = format!("{report:?} {prompt:?} {decline:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
    }
}
