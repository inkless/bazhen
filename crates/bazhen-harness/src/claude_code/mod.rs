//! Claude Code, reached through its hooks (foundation-design §5.6). Bazhen picks the session id
//! itself, so the agent's first binding is known before any hook fires (§3.1), and passes its
//! hooks with the launch, beside the user's own, so nothing is written to the user's settings.

mod asks;
mod context;
mod hook;
mod models;
pub(crate) mod one_answer;
mod past;
mod reply;
mod skills;
#[cfg(test)]
mod tests;

use crate::HarnessId;
use crate::js::Js;
use crate::{
    ActivitySource, AgentRef, Answer, BoxFuture, Capabilities, ChannelPort, Delivery, Evidence,
    Gate, Harness, HarnessDeps, HarnessDoctor, IngestContext, Ingested, Keyed, LaunchError,
    LaunchRequest, LaunchSpec, LauncherFile, Listen, MailRefusal, Model, Observed, Origin,
    Outgoing, PastSession, Pending, PushPort, Pushed, ReadySource, Report, Resolution, RunPort,
    Session, SessionRef, SkillFolders, ThroughLauncher, Waiting,
};
use bazhen_protocol::agents::{ActivityValue, ExternalRef, ExternalRefKind, PermissionMode};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::UnaskedVerb;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Which status line Bazhen's runs inside for a session, or [`StatusLineChoice::Leave`] to set
/// none, leaving Claude Code's own (foundation-design §11.2).
#[derive(Debug, Clone, PartialEq)]
enum StatusLineChoice {
    /// Bazhen's, wrapping the user's own command, or drawing nothing for none.
    Wrap(Option<UserStatusLine>),
    Leave,
}

/// A Claude Code `statusLine` setting of the command kind.
#[derive(Debug, Clone, PartialEq)]
struct UserStatusLine {
    command: String,
    padding: Option<f64>,
}

/// What a settings file says of the status line.
enum SettingsLine {
    /// It sets none, or the file is missing or isn't JSON.
    Unset,
    /// One of another kind than a command, which Bazhen can't run inside its own.
    Other,
    Command(UserStatusLine),
}

/// Where an organisation's managed Claude Code settings live, on this platform.
fn managed_settings() -> &'static str {
    if std::env::consts::OS == "macos" {
        "/Library/Application Support/ClaudeCode/managed-settings.json"
    } else {
        "/etc/claude-code/managed-settings.json"
    }
}

/// `base` and the names after it as one path, as `path.join` gives it for these.
fn joined(base: &str, names: &[&str]) -> String {
    let mut path = base.trim_end_matches('/').to_owned();
    for name in names {
        if !path.is_empty() || base.starts_with('/') {
            path.push('/');
        }
        path.push_str(name);
    }
    path
}

/// How long a transcript found to hold a conversation is taken as read before it is looked at
/// again.
const TRANSCRIPT_CHECK_MS: i64 = 2_000;

/// How long the daemon holds a permission request for the inbox. It lets go before
/// `bazhen-hook` does, at its `APPROVAL_DEADLINE`, and that before Claude Code kills the hook: a
/// client that goes first reads as an answer in the terminal, and would close an item whose
/// dialog is still open. A hold that a restart of the daemon began anew may still end after the
/// client. The waiter beside it, which ends at its `WAIT_DEADLINE`, must still be there to take
/// the mail held back meanwhile.
pub(crate) const APPROVAL_WAIT_MS: u64 = 20 * 24 * 60 * 60 * 1000;

/// How long a tool call may wait on the `PostToolUse` hook. The client gives up on the daemon after
/// 2 s and acks within 5 s more, so it is done well before Claude Code would kill it and drop
/// what it wrote.
const FOLD_TIMEOUT_S: u32 = 10;

/// What Claude Code waits on each of its other hooks that isn't a waiter, before it kills it.
const HOOK_TIMEOUT_S: u32 = 10;

/// When `bazhen-hook` gives up on the daemon for a `PostToolUse` fold, as its `FOLD_DEADLINE`.
const FOLD_CLIENT_DEADLINE: Duration = Duration::from_secs(2);

/// How long before its client gives up the daemon must have stopped waiting on a hook's start,
/// so its answer, or its refusal and the log of it, comes in time.
const START_WAIT_MARGIN: Duration = Duration::from_secs(1);

/// What Claude Code waits on a waiter before it kills it: past the waiter's own `WAIT_DEADLINE`,
/// and within the 2^31 - 1 ms a JavaScript timer can count, past which it fires at once.
const WAITER_TIMEOUT_S: u32 = 24 * 24 * 60 * 60;

/// How long a waiter runs before it may wake the session. Since 2.1.333 Claude Code takes a wake by
/// an `asyncRewake` hook that ran for less than 2 s, as measured, for one of a hook that keeps
/// exiting: after 8 in a row it holds the next back until a turn starts some other way, and no
/// waiter is left to take later mail. The daemon counts from when the waiter reached it, which is
/// after Claude Code started it, so the margin only grows.
const WAKES_AFTER: Duration = Duration::from_millis(2_500);

/// What Claude Code waits on a permission request's hook before it kills it.
const APPROVAL_TIMEOUT_S: u32 = 22 * 24 * 60 * 60;

/// The bazhen verbs an agent is taught, which run without a permission prompt: the daemon decides
/// what each caller may do with them. Its admin verbs, and answering approvals, still ask; so
/// `agents` is allowed verb by verb, since `agents launch` and `signal` are admin verbs. `close` is
/// both: the daemon takes an agent's only with no option.
pub(crate) const AGENT_VERBS: [&str; 13] = [
    "agents list",
    "agents whoami",
    "agents rename",
    "agents notes",
    "agents send",
    "agents wait",
    "agents close",
    "tasks",
    "inbox escalate",
    "inbox withdraw",
    "presets",
    "skills",
    "terminals screen",
];

/// The characters a permission rule, or the flag that lists the rules, gives a meaning of its own,
/// so a rule for a folder with any in its path would name other files or break the list.
const NOT_IN_A_RULE: [char; 9] = ['*', '?', '[', ']', '{', '}', '(', ')', '\\'];

/// The permission rules a launch through a launcher gives for the folder it adds. They hold in every
/// mode, so its agent saves there unasked even where it asks before other edits.
fn folder_rules(folder: Option<&str>) -> Vec<String> {
    let Some(folder) = folder.filter(|folder| !folder.contains(NOT_IN_A_RULE)) else {
        return Vec::new();
    };
    ["Read", "Edit"]
        .map(|tool| format!("{tool}(/{folder}/**)"))
        .to_vec()
}

/// Claude Code's `--permission-mode` for `mode`; none for a mode that doesn't fit Claude Code,
/// which [`LaunchRequest::fitting`] refuses first.
fn claude_mode(mode: PermissionMode) -> Option<&'static str> {
    match mode {
        PermissionMode::Ask => Some("default"),
        PermissionMode::AcceptEdits => Some("acceptEdits"),
        PermissionMode::Plan => Some("plan"),
        PermissionMode::Auto => Some("auto"),
        PermissionMode::ReadOnly => None,
    }
}

pub(crate) struct ClaudeCode {
    deps: HarnessDeps,
    /// A mode every agent starts in unless its launch names one, overriding the user's settings;
    /// unset by default.
    permission_mode: Option<String>,
    skills: skills::Asked,
    /// When each transcript was last found to hold a conversation: a snapshot asks per agent.
    held: Mutex<HashMap<String, i64>>,
}

impl std::fmt::Debug for ClaudeCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeCode")
            .field("deps", &self.deps)
            .finish_non_exhaustive()
    }
}

impl ClaudeCode {
    pub(crate) fn new(deps: HarnessDeps) -> Self {
        let permission_mode =
            (deps.daemon_env)("BAZHEN_CLAUDE_PERMISSION_MODE").filter(|mode| !mode.is_empty());
        Self {
            deps,
            permission_mode,
            skills: skills::Asked::default(),
            held: Mutex::new(HashMap::new()),
        }
    }

    /// Which status line Bazhen's wraps for a session started in `cwd`. Only the user's own is
    /// lifted into the launch's settings. A project's settings are left to Claude Code, which
    /// gates them on the folder's trust, and so are managed settings, which outrank every other:
    /// when either sets a status line, or the user's isn't a command, Bazhen sets none, and that
    /// agent reports no usage.
    fn status_line(&self, cwd: &str) -> StatusLineChoice {
        if settings_over_the_users(cwd)
            .iter()
            .any(|file| !matches!(self.settings_line(file), SettingsLine::Unset))
        {
            return StatusLineChoice::Leave;
        }
        match self.settings_line(&joined(&self.config_dir(), &["settings.json"])) {
            SettingsLine::Unset => StatusLineChoice::Wrap(None),
            // One Bazhen can't run inside its own is left as it is, too.
            SettingsLine::Other => StatusLineChoice::Leave,
            SettingsLine::Command(line) => StatusLineChoice::Wrap(Some(line)),
        }
    }

    fn settings_line(&self, file: &str) -> SettingsLine {
        let Some(settings) = (self.deps.read_file)(file).and_then(|t| Js::parse(t.as_bytes()))
        else {
            return SettingsLine::Unset;
        };
        // JavaScript's typeof is "object" for an array as for an object.
        let Some(line @ (Js::Object(_) | Js::Array(_))) = settings.field("statusLine") else {
            return SettingsLine::Unset;
        };
        match (
            line.field("type").and_then(Js::as_str),
            line.field("command").and_then(Js::as_str),
        ) {
            (Some("command"), Some(command)) if !command.is_empty() => {
                SettingsLine::Command(UserStatusLine {
                    command: command.to_owned(),
                    padding: line.field("padding").and_then(Js::as_number),
                })
            }
            _ => SettingsLine::Other,
        }
    }

    /// Whether Claude Code draws for the light or dark of its terminal by itself in `cwd`: the
    /// settings file that counts first of those naming a theme says `auto`. A launcher's own
    /// settings can't be read here, and one that sets another theme draws in that.
    fn follows_its_terminal(&self, cwd: &str) -> bool {
        let users = joined(&self.config_dir(), &["settings.json"]);
        let theme = settings_over_the_users(cwd)
            .into_iter()
            .chain([users])
            .find_map(|file| {
                let settings = Js::parse((self.deps.read_file)(&file)?.as_bytes())?;
                Some(settings.field("theme")?.as_str()?.to_owned())
            });
        theme.as_deref() == Some("auto")
    }

    /// The user's Claude Code folder, where its settings and transcripts are.
    fn config_dir(&self) -> String {
        (self.deps.user_env)("CLAUDE_CONFIG_DIR")
            .unwrap_or_else(|| joined(&self.deps.home, &[".claude"]))
    }

    /// Whether a transcript holds a conversation `--resume` can load.
    fn holds_conversation(&self, transcript: &str) -> bool {
        (self.deps.scan_transcript)(transcript, &mut is_conversation_entry)
    }

    /// How full its session's context is as an answer of an agent's own ends, its tool call or its
    /// turn over, by the transcript the hook names. For an agent started through a `launcher`
    /// alone: any other's status line says it.
    fn filled(
        &self,
        event: &str,
        origin: &Origin,
        launcher: ThroughLauncher,
    ) -> Option<[Observed; 2]> {
        let asks = matches!(event, "PostToolUse" | "Stop" | "StopFailure");
        if !asks || origin.subagent.is_some() {
            return None;
        }
        let transcript = origin.transcript.as_deref()?;
        let scan_back = &self.deps.scan_transcript_back;
        context::filled(scan_back, transcript, launcher.shortened_at)
    }

    /// The TUI with its hooks; Claude Code reads a theme in its settings ahead of the user's own,
    /// for this launch only.
    ///
    /// Through a launcher the hooks come from a plugin folder: `--settings` may be the launcher's
    /// own to give, and a plugin can set neither a theme nor a status line. It is drawn in the
    /// theme only where the settings say that Claude Code follows its terminal: one that draws for
    /// dark, as one does that no theme was chosen for, can't be read on a light terminal.
    fn spec(&self, id: &str, session: &[&str], request: &LaunchRequest) -> LaunchSpec {
        let launcher = request.launcher.as_ref();
        let theme = request
            .theme
            .filter(|_| launcher.is_none() || self.follows_its_terminal(&request.cwd));
        let mut argv = launcher.map_or_else(|| vec!["claude".to_owned()], |l| l.command.clone());
        argv.extend(session.iter().map(|&word| word.to_owned()));
        if let Some(name) = &request.name {
            argv.extend(["-n".to_owned(), name.clone()]);
        }
        if let Some(tokens) = request.compact_window_tokens {
            argv.extend(["--autocompact".to_owned(), tokens.to_string()]);
        }
        argv.extend(match launcher {
            None => ["--settings".to_owned(), self.settings(request).stringify()].to_vec(),
            Some(launcher) => vec![
                "--plugin-dir".to_owned(),
                launcher.files.clone(),
                "--allowedTools".to_owned(),
                [allowed(), folder_rules(request.folder.as_deref())]
                    .concat()
                    .join(","),
            ],
        });
        // Beside a launcher's, though both plugins go by one name: Claude Code loads both.
        if let Some(skills) = &request.skills {
            argv.extend(["--plugin-dir".to_owned(), skills.plugin.clone()]);
        }
        if let Some(model) = &request.model {
            argv.extend(["--model".to_owned(), model.as_str().to_owned()]);
        }
        if let Some(effort) = &request.effort {
            argv.extend(["--effort".to_owned(), effort.as_str().to_owned()]);
        }
        let mode = request
            .permission_mode
            .and_then(claude_mode)
            .or(self.permission_mode.as_deref());
        if let Some(mode) = mode {
            argv.extend(["--permission-mode".to_owned(), mode.to_owned()]);
        }
        // From their file when there is one, which keeps a user's preset prompt out of the
        // process's arguments.
        match (&request.instructions_file, &request.instructions) {
            (Some(file), _) => {
                argv.extend(["--append-system-prompt-file".to_owned(), file.clone()]);
            }
            (None, Some(text)) => argv.extend(["--append-system-prompt".to_owned(), text.clone()]),
            (None, None) => {}
        }
        LaunchSpec {
            argv,
            env: theme.map(background).into_iter().collect(),
            theme,
            session: Some(SessionRef {
                kind: ExternalRefKind::ClaudeSession,
                id: id.to_owned(),
            }),
            // Its status line says it.
            model: None,
        }
    }

    /// The `--settings` the launch passes.
    fn settings(&self, request: &LaunchRequest) -> Js {
        let mut permissions = vec![(
            "allow".to_owned(),
            Js::Array(allowed().iter().map(|rule| string(rule)).collect()),
        )];
        // Not `--add-dir`, which also loads the skills, commands and agents the folder holds, so
        // one agent could give another its own. The user's own list is kept beside this one.
        if let Some(folder) = &request.folder {
            permissions.push((
                "additionalDirectories".to_owned(),
                Js::Array(vec![string(folder)]),
            ));
        }
        let mut settings = vec![
            ("hooks".to_owned(), hooks(&self.deps.hook_command)),
            ("permissions".to_owned(), Js::Object(permissions)),
        ];
        if let StatusLineChoice::Wrap(user) = self.status_line(&request.cwd) {
            settings.push((
                "statusLine".to_owned(),
                wrapped_status_line(&self.deps.hook_command, user.as_ref()),
            ));
        }
        // The one that follows the terminal's, as it turns too.
        if request.theme.is_some() {
            settings.push(("theme".to_owned(), string("auto")));
        }
        Js::Object(settings)
    }
}

/// The settings files that count over the user's own for a session in `cwd`, the first that
/// counts first.
fn settings_over_the_users(cwd: &str) -> [String; 3] {
    [
        managed_settings().to_owned(),
        joined(cwd, &[".claude", "settings.local.json"]),
        joined(cwd, &[".claude", "settings.json"]),
    ]
}

/// The permission rules for the verbs that run unasked.
fn allowed() -> Vec<String> {
    AGENT_VERBS
        .iter()
        .map(|verb| format!("Bash(bazhen {verb}:*)"))
        .collect()
}

fn string(s: &str) -> Js {
    Js::String(s.to_owned())
}

fn object<const N: usize>(entries: [(&str, Js); N]) -> Js {
    Js::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
}

fn seconds(s: u32) -> Js {
    Js::Number(f64::from(s))
}

/// One shell word, whatever the string holds.
fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Bazhen's status line: the hook client's wrapper, which runs the user's own command inside it,
/// its output passed through unchanged, and reports the line's input to the daemon.
fn wrapped_status_line(hook: &str, user: Option<&UserStatusLine>) -> Js {
    let inner = user.map_or(String::new(), |u| {
        format!(" sh -c {}", shell_word(&u.command))
    });
    let mut line = vec![
        ("type".to_owned(), string("command")),
        (
            "command".to_owned(),
            string(&format!("{hook} statusline-wrap{inner}")),
        ),
    ];
    if let Some(padding) = user.and_then(|u| u.padding) {
        line.push(("padding".to_owned(), Js::Number(padding)));
    }
    Js::Object(line)
}

/// What the terminal shows for a wake, in place of "Stop hook feedback". It can't name the sender:
/// Claude Code takes a line from the hook's own output only for its official marketplaces' plugins.
/// This and [`WAKE_PREFIX`] are options Claude Code calls internal: a version without them, such as
/// 2.1.96, ignores them and still wakes.
const WAKE_LINE: &str = "📨 A message through Bazhen";

/// What the model reads before the mail, in place of "Stop hook blocking error from command". It
/// can't be empty.
const WAKE_PREFIX: &str = "📨";

/// The hooks a launch installs. The waiter runs asynchronously after every turn, at start and
/// beside each permission request, and wakes an idle session when mail arrives (`asyncRewake`);
/// Claude Code kills it at its [`WAITER_TIMEOUT_S`].
fn hooks(hook: &str) -> Js {
    let run = |event: &str, timeout: u32| {
        vec![
            ("type".to_owned(), string("command")),
            ("command".to_owned(), string(&format!("{hook} {event}"))),
            ("timeout".to_owned(), seconds(timeout)),
        ]
    };
    let hook_list =
        |hooks: Vec<Vec<(String, Js)>>| Js::Array(hooks.into_iter().map(Js::Object).collect());
    let group =
        |hooks: Vec<Vec<(String, Js)>>| Js::Array(vec![object([("hooks", hook_list(hooks))])]);
    let matched = |hooks: Vec<Vec<(String, Js)>>| {
        Js::Array(vec![object([
            ("matcher", string("*")),
            ("hooks", hook_list(hooks)),
        ])])
    };
    let mut waiter = run("wait", WAITER_TIMEOUT_S);
    waiter.push(("asyncRewake".to_owned(), Js::Bool(true)));
    waiter.push(("rewakeSummary".to_owned(), string(WAKE_LINE)));
    waiter.push(("rewakeMessage".to_owned(), string(WAKE_PREFIX)));
    // Reports that change nothing in the session run beside it, so no tool call waits on them.
    let report = |event: &str| {
        let mut r = run(event, HOOK_TIMEOUT_S);
        r.push(("async".to_owned(), Js::Bool(true)));
        r
    };
    object([
        ("SessionStart", group(vec![waiter.clone()])),
        // Not async: a turn's end must reach the daemon before the next turn's prompt does.
        (
            "Stop",
            group(vec![waiter.clone(), run("Stop", HOOK_TIMEOUT_S)]),
        ),
        // An API error ends the turn with StopFailure instead of Stop, idle all the same.
        (
            "StopFailure",
            group(vec![waiter.clone(), run("StopFailure", HOOK_TIMEOUT_S)]),
        ),
        (
            "UserPromptSubmit",
            group(vec![run("UserPromptSubmit", HOOK_TIMEOUT_S)]),
        ),
        // Not async: a permission request that follows must find the call it is about.
        (
            "PreToolUse",
            matched(vec![run("PreToolUse", HOOK_TIMEOUT_S)]),
        ),
        // A "No" at Claude Code's own dialog interrupts the turn, which then runs no Stop: the
        // waiter beside the request is what wakes the session for mail after it.
        (
            "PermissionRequest",
            matched(vec![run("PermissionRequest", APPROVAL_TIMEOUT_S), waiter]),
        ),
        // Not async: its reply can fold mail into the running turn, so each tool call waits on it.
        (
            "PostToolUse",
            matched(vec![run("PostToolUse", FOLD_TIMEOUT_S)]),
        ),
        (
            "PostToolUseFailure",
            matched(vec![report("PostToolUseFailure")]),
        ),
        // A background subagent outlives the turn that started it: these say it is still at
        // work. Not async, so its start arrives before its first tool call.
        (
            "SubagentStart",
            group(vec![run("SubagentStart", HOOK_TIMEOUT_S)]),
        ),
        (
            "SubagentStop",
            group(vec![run("SubagentStop", HOOK_TIMEOUT_S)]),
        ),
    ])
}

/// Whether a line of a Claude Code transcript is one `--resume` can load the session from. A
/// session where only a command such as `/model` ran holds `system` entries and no message, and
/// resumes. Claude Code also writes metadata lines (`mode`, `permission-mode`, `atis-latch`,
/// `file-history-snapshot`), ahead of a turn too, and a transcript of only those is "No
/// conversation found".
fn is_conversation_entry(line: &str) -> bool {
    Js::parse(line.as_bytes())
        .as_ref()
        .and_then(|entry| entry.field("type"))
        .and_then(Js::as_str)
        .is_some_and(|kind| matches!(kind, "user" | "assistant" | "attachment" | "system"))
}

const THEMES: [TuiTheme; 2] = [TuiTheme::Light, TuiTheme::Dark];

/// What names the terminal's text and background to it: its theme `auto` draws its first frames
/// for a dark one until the terminal has answered, seen on a light one.
fn background(theme: TuiTheme) -> (String, String) {
    let colours = match theme {
        TuiTheme::Light => "0;15",
        TuiTheme::Dark => "15;0",
    };
    ("COLORFGBG".to_owned(), colours.to_owned())
}

impl Harness for ClaudeCode {
    /// Its permission rules hold in every mode.
    fn verbs(&self) -> Vec<UnaskedVerb> {
        let verb = |verb: &str| UnaskedVerb {
            verb: verb.to_owned(),
            read_only: true,
        };
        AGENT_VERBS.map(verb).to_vec()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            delivery: Delivery::Pull,
            folds: true,
            wakes_after: WAKES_AFTER,
            approvals: true,
            activity: ActivitySource::Hooks,
            ready: ReadySource::Hooks,
        }
    }

    fn themes(&self) -> &'static [TuiTheme] {
        &THEMES
    }

    fn launch<'a>(
        &'a self,
        request: &'a LaunchRequest,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        let spec = request.fitting(HarnessId::ClaudeCode).map(|()| {
            let id = (self.deps.new_session_id)();
            self.spec(&id, &["--session-id", &id], request)
        });
        Box::pin(std::future::ready(spec))
    }

    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>> {
        let spec = request
            .fitting(HarnessId::ClaudeCode)
            .map(|()| self.spec(&session.id, &["--resume", &session.id], request));
        Some(Box::pin(std::future::ready(spec)))
    }

    fn past_sessions(
        &self,
        cwd: &str,
        _channel: Option<Arc<dyn ChannelPort>>,
    ) -> BoxFuture<'static, Result<Vec<PastSession>, LaunchError>> {
        Box::pin(std::future::ready(Ok(self.past(cwd))))
    }

    fn models<'a>(
        &'a self,
        _channel: Option<&'a dyn ChannelPort>,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Vec<Model>, LaunchError>> {
        Box::pin(models::list(run))
    }

    /// The past session loaded into a session of the agent's own, its id picked as a launch's is.
    fn fork<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a str,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        let spec = request.fitting(HarnessId::ClaudeCode).map(|()| {
            let id = (self.deps.new_session_id)();
            let into = ["--session-id", &id, "--resume", session, "--fork-session"];
            self.spec(&id, &into, request)
        });
        Box::pin(std::future::ready(spec))
    }

    /// Each resume of a session goes on in a TUI of its own.
    fn session_held_alone(&self) -> bool {
        false
    }

    /// `--resume` loads a session only once its transcript, which its hooks name, holds a
    /// conversation. A session killed before its first turn has no file, and one killed just
    /// after a turn ended can have only the metadata Claude Code writes ahead of the turn. A "no"
    /// is never kept: nothing tells a client to read the agent again when the turn lands, so the
    /// next read must see it.
    fn can_resume(&self, evidence: &Evidence<'_>) -> bool {
        let Some(transcript) = evidence.transcript else {
            return false;
        };
        let now = (self.deps.now_ms)();
        let Ok(mut held) = self.held.lock() else {
            return self.holds_conversation(transcript);
        };
        if held
            .get(transcript)
            .is_some_and(|at| now - at < TRANSCRIPT_CHECK_MS)
        {
            return true;
        }
        held.retain(|_, when| now - *when < TRANSCRIPT_CHECK_MS);
        let holds = self.holds_conversation(transcript);
        if holds {
            held.insert(transcript.to_owned(), now);
        }
        holds
    }

    fn ingest(&self, report: Report<'_>, context: &IngestContext<'_>) -> Ingested {
        match (report, context.agent) {
            (Report::Hook { event, payload }, Some(agent)) => match Js::parse(payload) {
                Some(payload) => {
                    let mut read = hook::ingest(event, &payload, agent, context.offered);
                    let filled = context
                        .launcher
                        .and_then(|launcher| self.filled(event, read.origin.as_ref()?, launcher));
                    let of_session = |fact| Keyed::agent(agent, Gate::InSession, fact);
                    read.observed
                        .extend(filled.into_iter().flatten().map(of_session));
                    read
                }
                None => Ingested::nothing(),
            },
            _ => Ingested::nothing(),
        }
    }

    /// The waiter wakes the session; a turn takes mail only while the agent is said to be
    /// working, since one ended by Esc reports no end, so its turn would otherwise stand.
    fn listening(&self, agent: &Listen) -> bool {
        match agent.hooks {
            Waiting::Waiter => true,
            Waiting::Turn => agent.activity == Some(ActivityValue::Working),
            Waiting::Nothing => false,
        }
    }

    fn not_ready_hint(&self) -> Option<&'static str> {
        None
    }

    fn launcher_files(&self) -> Option<Vec<LauncherFile>> {
        let about = object([
            ("name", string("bazhen")),
            ("description", string("Reports this agent to Bazhen")),
            ("version", string("1.0.0")),
        ]);
        let hooks = object([("hooks", hooks(&self.deps.hook_command))]);
        Some(vec![
            LauncherFile {
                path: ".claude-plugin/plugin.json",
                text: about.stringify(),
            },
            LauncherFile {
                path: "hooks/hooks.json",
                text: hooks.stringify(),
            },
        ])
    }

    /// Through a launcher it isn't asked: its hooks come from such a folder already.
    fn takes_skills<'a>(
        &'a self,
        folders: &'a SkillFolders,
        through_launcher: bool,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move { through_launcher || self.skills.takes(folders, run).await })
    }

    fn skills_refused(&self) -> Option<&'static str> {
        self.skills.refusal.now()
    }

    fn hook_start_wait(&self, event: &str) -> Option<Duration> {
        let client_waits = match event {
            // A waiter outlives any start.
            "wait" => return None,
            "PostToolUse" => FOLD_CLIENT_DEADLINE,
            _ => Duration::from_secs(u64::from(HOOK_TIMEOUT_S)),
        };
        Some(client_waits.saturating_sub(START_WAIT_MARGIN))
    }

    fn accepts_mail(&self, _agent: &AgentRef<'_>) -> Result<(), MailRefusal> {
        Ok(())
    }

    fn push<'a>(
        &'a self,
        _mail: &'a Outgoing<'a>,
        _port: &'a dyn PushPort,
    ) -> BoxFuture<'a, Pushed> {
        Box::pin(std::future::ready(Pushed::NotNow))
    }

    fn answer(&self, to: &Pending<'_>, with: Resolution<'_>) -> Answer {
        reply::answer(to, with)
    }

    fn session(&self) -> Option<Box<dyn Session>> {
        None
    }

    fn doctor<'a>(
        &'a self,
        _channel: Option<&'a dyn ChannelPort>,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Option<HarnessDoctor>> {
        Box::pin(std::future::ready(None))
    }
}
