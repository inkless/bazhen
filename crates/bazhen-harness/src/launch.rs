//! What starting a harness's TUI takes and gives.

use crate::{ChannelError, ChannelErrorKind, SkillFolders};
use bazhen_protocol::agents::{
    ExternalRef, ExternalRefKind, HarnessId, PermissionMode, RemoteWork,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{Effort, ModelName};
use bazhen_protocol::shells::TuiTheme;
use std::fmt;

/// One start of an agent's TUI: where, and what this start asks for beyond the agent's launch.
/// Nothing here is stored.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LaunchRequest {
    /// The directory the TUI starts in.
    pub cwd: String,
    /// The background the TUI is shown on; none, and the user's own setting stands.
    pub theme: Option<TuiTheme>,
    /// Text added to the harness's own system instructions, such as the agent's fleet verbs.
    pub instructions: Option<String>,
    /// A private file holding `instructions`, for a harness that reads them from one.
    pub instructions_file: Option<String>,
    /// Whether `instructions` differ from those the agent's last start gave it, for a harness
    /// whose session keeps what it was first given across a resume.
    pub instructions_changed: bool,
    /// The agent's name at this start, for a harness that shows its session by one.
    pub name: Option<String>,
    /// How many tokens of context the harness compacts at; none, and its own setting stands.
    pub compact_window_tokens: Option<u64>,
    /// The model the launch named; none, and the user's own setting stands.
    pub model: Option<ModelName>,
    /// How hard its model thinks, as the launch named it; none, and the user's own setting stands.
    pub effort: Option<Effort>,
    /// What the agent may do unasked, as the launch named it; none, and the user's own setting
    /// stands.
    pub permission_mode: Option<PermissionMode>,
    /// The agent this start is for, whose verbs a harness may serve it as tools; none, and it is
    /// served none.
    pub agent: Option<AgentId>,
    /// The user's own command to start the harness through; none, and it is started by its own.
    pub launcher: Option<Launcher>,
    /// A folder beyond `cwd` whose files the agent may read, and write as its permissions let it.
    pub folder: Option<String>,
    /// Where its work is, for one whose session is on a server elsewhere, which `launcher`'s command
    /// finds; none, and the harness runs here.
    pub remote: Option<RemoteWork>,
    /// Where the person's skills are; none where there is no skill, or for an agent given none, and
    /// the harness is told of no folder.
    pub skills: Option<SkillFolders>,
}

/// A command of the user's that ends as the harness, given the harness's arguments after its own;
/// or, for a session on a server elsewhere, that says where that server is.
#[derive(Clone, PartialEq, Eq)]
pub struct Launcher {
    /// What `config.toml` calls it.
    pub name: String,
    /// The program and its first arguments.
    pub command: Vec<String>,
    /// For a server elsewhere, the command that opens the way there, where one is needed. Nothing
    /// but [`crate::Harness::connect`] runs it.
    pub connect: Option<Vec<String>>,
    /// The folder holding what [`crate::Harness::launcher_files`] names.
    pub files: String,
}

/// A file under [`Launcher::files`].
#[derive(Clone, PartialEq, Eq)]
pub struct LauncherFile {
    /// Its path in the folder.
    pub path: &'static str,
    pub text: String,
}

/// By its path: its text shows only its length.
impl std::fmt::Debug for LauncherFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LauncherFile")
            .field("path", &self.path)
            .field("text", &self.text.len())
            .finish()
    }
}

/// Its commands are the user's: it shows only how many words they have.
impl std::fmt::Debug for Launcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launcher")
            .field("name", &self.name)
            .field("command", &self.command.len())
            .field("connect", &self.connect.as_ref().map(Vec::len))
            .field("files", &self.files)
            .finish()
    }
}

/// Instructions are a prompt the agent is told: they show only how long they are.
impl std::fmt::Debug for LaunchRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchRequest")
            .field("cwd", &self.cwd)
            .field("theme", &self.theme)
            .field("instructions", &self.instructions.as_ref().map(String::len))
            .field("instructions_file", &self.instructions_file)
            .field("instructions_changed", &self.instructions_changed)
            .field("name", &self.name)
            .field("compact_window_tokens", &self.compact_window_tokens)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("permission_mode", &self.permission_mode)
            .field("agent", &self.agent)
            .field("launcher", &self.launcher)
            .field("folder", &self.folder)
            .field("remote", &self.remote)
            .field("skills", &self.skills)
            .finish()
    }
}

/// A harness's own session, apart from the environment it runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    pub kind: ExternalRefKind,
    pub id: String,
}

impl From<&ExternalRef> for SessionRef {
    fn from(bound: &ExternalRef) -> Self {
        Self {
            kind: bound.kind,
            id: bound.id.clone(),
        }
    }
}

/// The model a session is on, by the harness's name for it, and the effort it runs at, where the
/// harness says one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInUse {
    pub name: String,
    pub effort: Option<Effort>,
}

/// How to start a harness's TUI; the daemon turns it into a terminal.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub argv: Vec<String>,
    /// The harness's own variables; never a user value.
    pub env: Vec<(String, String)>,
    /// The theme the TUI starts for, when the launch named one: the one asked for, or the one the
    /// harness can draw for if it differs.
    pub theme: Option<TuiTheme>,
    /// The session the launch creates, when it is known before the TUI starts.
    pub session: Option<SessionRef>,
    /// The model that session is on, when the harness says it before the TUI starts.
    pub model: Option<ModelInUse>,
}

/// An argv carries the agent's instructions and settings: it shows only how many words it has.
impl std::fmt::Debug for LaunchSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchSpec")
            .field("argv", &self.argv.len())
            .field("env", &self.env)
            .field("theme", &self.theme)
            .field("session", &self.session)
            .field("model", &self.model)
            .finish()
    }
}

/// What the daemon knows of a session, for whether it can be resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evidence<'a> {
    /// Where the session's conversation is kept, as its reports named it.
    pub transcript: Option<&'a str>,
}

impl LaunchRequest {
    /// Refuses a start whose permission mode `harness` doesn't take, which no launch could have
    /// named: started anyway, it would fall back to a mode the launch didn't ask for.
    ///
    /// # Errors
    ///
    /// [`LaunchError::Refused`], naming the mode and the harness.
    pub fn fitting(&self, harness: HarnessId) -> Result<(), LaunchError> {
        match self.permission_mode {
            Some(mode) if !mode.fits(harness) => Err(LaunchError::Refused(format!(
                "{} has no permission mode {}",
                harness.as_str(),
                mode.as_str()
            ))),
            _ => Ok(()),
        }
    }
}

/// Why a launch or a resume didn't happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// The harness refused it, as a server refuses a request it can't take: trying it again as it
    /// is won't help.
    Refused(String),
    /// The harness couldn't be reached, or it failed some other way.
    Unavailable(String),
    /// Its server is unloading the session, and takes it again once it has.
    Unloading(String),
    /// A program of Bazhen's own, which the harness has to run, isn't there: the bare fact, as what
    /// to do about it differs for a person and an agent, and only the daemon knows who reads it.
    Missing(String),
}

impl From<ChannelError> for LaunchError {
    fn from(error: ChannelError) -> Self {
        match error.kind {
            ChannelErrorKind::Refused => Self::Refused(error.message),
            ChannelErrorKind::Failed => Self::Unavailable(error.message),
        }
    }
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(reason)
            | Self::Unavailable(reason)
            | Self::Unloading(reason)
            | Self::Missing(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for LaunchError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn takes_a_channels_refusal_for_a_refused_launch_and_any_other_error_for_an_unavailable_one() {
        let error = |kind| ChannelError {
            kind,
            message: "no such thread".to_owned(),
        };
        let launch = |kind| LaunchError::from(error(kind));
        assert_eq!(
            [
                launch(ChannelErrorKind::Refused),
                launch(ChannelErrorKind::Failed)
            ],
            [
                LaunchError::Refused("no such thread".to_owned()),
                LaunchError::Unavailable("no such thread".to_owned()),
            ]
        );
        assert_eq!(
            [
                launch(ChannelErrorKind::Refused).to_string(),
                launch(ChannelErrorKind::Failed).to_string()
            ],
            ["no such thread", "no such thread"]
        );
    }

    #[test]
    fn a_launch_shows_how_long_its_instructions_are_but_never_the_text() {
        let request = LaunchRequest {
            cwd: "/work".to_owned(),
            instructions: Some("export TOKEN=s3cret".to_owned()),
            ..LaunchRequest::default()
        };
        hides_the_secret(&request, &["instructions: Some(19)", "\"/work\""]);
    }

    #[test]
    fn a_launch_spec_shows_how_many_words_its_argv_has_but_never_one() {
        let spec = LaunchSpec {
            argv: vec![
                "claude".to_owned(),
                "--append-system-prompt".to_owned(),
                "export TOKEN=s3cret".to_owned(),
            ],
            env: vec![("CLAUDE_CONFIG_DIR".to_owned(), "/config".to_owned())],
            theme: None,
            session: None,
            model: None,
        };
        hides_the_secret(&spec, &["argv: 3", "CLAUDE_CONFIG_DIR"]);
    }

    #[test]
    fn a_launcher_shows_how_many_words_its_command_has_but_never_one() {
        let launcher = Launcher {
            name: "gateway".to_owned(),
            command: vec!["wrapper".to_owned(), "--key=s3cret".to_owned()],
            connect: Some(vec!["--key=s3cret".to_owned()]),
            files: "/state/files".to_owned(),
        };
        hides_the_secret(&launcher, &["command: 2", "/state/files"]);
    }
}
