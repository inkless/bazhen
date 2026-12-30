//! What the daemon's edge takes: a request as serde reads it, held to every rule zod holds it to
//! past its shape, and given back as zod parses it. A message's edge verdict is [`edge`]: its
//! decode, then its [`EdgeCheck`].
//!
//! zod counts a string's length in code points, so the edge does too. The daemon's handlers take
//! their verdict from here: each reads its request as it words a refusal, then holds it to the
//! [`EdgeCheck`] here. A task's creation, which names every rule it breaks as zod does, holds each
//! field to the rule this module names for it.

use bazhen_json::unquoted;
use serde::de::DeserializeOwned;
use serde_json::error::Category;

use crate::agents::{
    COMPACT_WINDOW_TOKENS, CloseAgentRequest, ConnectLauncherRequest, DefaultAgentNameRequest,
    LaunchAgentRequest, PinAgentRequest, REMOTE_FOLDER_MAX, RelaunchAgentRequest,
    RenameAgentRequest, RespawnAgentRequest, RestartAgentRequest, SignalAgentRequest,
    is_remote_session,
};
use crate::approver::SwitchApproverRequest;
use crate::away::computer_name;
use crate::computers::{ChangeComputerRequest, ConnectComputerRequest, NameComputerRequest};
use crate::daemon::{COMPUTER_NAME_MAX, EnvRefreshRequest};
use crate::ids::kind::Task;
use crate::latest::Released;
use crate::mail::{
    AnswerAttentionRequest, DismissAttentionRequest, HookAck, HookRequest,
    MESSAGE_WAIT_MAX_MESSAGES, MESSAGE_WAIT_MAX_MS, ReplyAttentionRequest, ResendAttentionRequest,
    SendMessageRequest, WaitMessagesRequest,
};
use crate::mail_events::ApprovalDecision;
use crate::names::NameOrNone;
use crate::notices::{DEVICE_NAME_MAX, DismissNoticeRequest, PAIRING_CODE_TYPED_MAX, PairRequest};
use crate::plugins::ConfirmPluginRequest;
use crate::programs::ConfirmProgramRequest;
use crate::remote::{ComputerPassRequest, is_app_id, is_destination};
use crate::shells::{
    CloseShellRequest, OpenShellRequest, RenameShellRequest, RestartShellRequest,
    SHELL_NAME_MAX_CHARS, ShellDecline, ShellPrompt, ShellReport, UnlinkShellRequest,
};
use crate::short_ids::Named;
use crate::stream::VIEW_SIDE;
use crate::tasks::{
    AddTaskNoteRequest, CreateTaskRequest, EscalateRequest, FinishTaskRequest, Launch,
};
use crate::text::{
    MESSAGE_BODY_MAX_CHARS, TASK_BRIEF_MAX_CHARS, TASK_TITLE_MAX_CHARS, note_safe, showable,
    task_note_text, title_safe, trim,
};
use crate::theme::{ChooseColoursRequest, ChooseThemeRequest, PageLookRequest};
use crate::updates::{CloseUpdateRequest, SwitchLookRequest};
use crate::views::ReopenNeedRequest;
use crate::waits::WaitRequest;
use crate::worktrees::RemoveWorktreeRequest;

/// The most code points an idempotency key has.
pub const IDEMPOTENCY_KEY_MAX_CHARS: usize = 200;

/// The most code points the program a close confirms names.
pub const CONFIRMED_PROGRAM_MAX_CHARS: usize = 200;

/// The largest integer a JSON number holds exactly, which zod's `.int()` takes at most.
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// Why the edge refuses a request: the rule it breaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A request's rules past what serde reads.
pub trait EdgeCheck: Sized {
    /// The request as zod parses it, or the first rule it breaks.
    ///
    /// # Errors
    ///
    /// [`Refused`], naming the rule.
    fn checked(self) -> Result<Self, Refused>;
}

/// `body` as the edge takes the request `T`.
///
/// # Errors
///
/// [`Refused`], when `body` isn't a JSON object, serde can't read it as a `T`, or it breaks one of
/// `T`'s rules.
pub fn edge<T: DeserializeOwned + EdgeCheck>(body: &[u8]) -> Result<T, Refused> {
    object::<T>(body)?.checked()
}

/// Why `body` isn't a hook request, as a log may tell it: the rule it breaks where the edge names
/// one, else where serde stopped and, for a value of the wrong kind, on which field. `refused`
/// quotes the value serde refused, and a hook's payload carries prompts and tool input. Every
/// field of a [`HookRequest`] is a scalar or its payload's text, so a path names one of its own.
#[must_use]
pub fn hook_refusal_logged(body: &[u8], refused: Refused) -> String {
    if !is_object(body) {
        return refused.0;
    }
    let mut read = serde_json::Deserializer::from_slice(body);
    let Err(err) = serde_path_to_error::deserialize::<_, HookRequest>(&mut read) else {
        return match read.end() {
            Ok(()) => refused.0,
            Err(err) => unquoted(&err),
        };
    };
    let path = err.path().to_string();
    let err = err.into_inner();
    // A syntax error's path can end in a key the client sent that names no field.
    if err.classify() == Category::Data && path != "." {
        format!("field {path}: {}", unquoted(&err))
    } else {
        unquoted(&err)
    }
}

/// The rule every request body holds to, as a refusal names it.
pub const OBJECT_RULE: &str = "the body is not a JSON object";

/// Whether `body` is a JSON object as `serde_json` reads JSON, if it is JSON at all: its first
/// byte past JSON's whitespace opens one, as zod's `z.object` holds it to. A protocol type refuses
/// an array too, but with serde's words; this names the rule.
#[must_use]
pub fn is_object(body: &[u8]) -> bool {
    body.iter()
        .find(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
        == Some(&b'{')
}

/// `body` read as `T`, if it is a JSON object.
///
/// # Errors
///
/// [`Refused`], naming [`OBJECT_RULE`] when `body` isn't an object, or serde's error when it
/// can't read it as a `T`.
pub fn object<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refused> {
    if !is_object(body) {
        return Err(Refused(OBJECT_RULE.to_owned()));
    }
    serde_json::from_slice(body).map_err(|err| Refused(err.to_string()))
}

/// A string's length as zod counts it: in code points.
fn chars(text: &str) -> usize {
    text.chars().count()
}

fn holds(holds: bool, rule: &str) -> Result<(), Refused> {
    if holds {
        Ok(())
    } else {
        Err(Refused(rule.to_owned()))
    }
}

/// The rule an idempotency key holds to, as a refusal names it.
pub const KEY_RULE: &str = "idempotencyKey is 1 to 200 characters, and doesn't start with layer:";

/// What starts each key a layer makes, which no request's key may: so a layer's key and a
/// request's are never one.
pub const LAYER_KEY_PREFIX: &str = "layer:";

/// The rule a task's title holds to, as a refusal names it.
pub const TITLE_RULE: &str = "title is 1 to 200 characters once trimmed, with no control \
                              characters, bidirectional overrides or invisible ones";

/// The rule a task's brief holds to for its length, as a refusal names it.
pub const BRIEF_RULE: &str = "brief is 1 to 20000 characters";

/// The rule a task's brief holds to for what it may hold, as zod's `briefText` refusal names it.
pub const BRIEF_TEXT_RULE: &str = "a brief can't hold control characters but newline and tab \
                                   (so no carriage return or escape sequence), or invisible \
                                   characters";

/// The first rule a new task's brief breaks, if any: its length, then what a note may hold, since
/// it is mailed to whoever is given the task.
#[must_use]
pub fn new_brief_broken(brief: &str) -> Option<&'static str> {
    if !is_task_brief(brief) {
        Some(BRIEF_RULE)
    } else if !note_safe(brief) {
        Some(BRIEF_TEXT_RULE)
    } else {
        None
    }
}

fn task_brief(brief: &str) -> Result<(), Refused> {
    new_brief_broken(brief).map_or(Ok(()), |rule| Err(Refused(rule.to_owned())))
}

/// The rule a message's body holds to for its length, as a refusal names it.
pub const MESSAGE_BODY_RULE: &str = "body is 1 to 20000 characters";

/// The rule a message's body holds to for what it may hold, as zod's `messageText` refusal names
/// it.
pub const MESSAGE_TEXT_RULE: &str = "a message can't hold control characters but newline and tab \
                                     (so no carriage return or escape sequence), or invisible \
                                     characters";

/// A message's body, as each request that mails one to an agent holds it: its length, then what a
/// note may hold. A layer sending words no request carried holds them to it too.
///
/// # Errors
///
/// [`Refused`], naming the rule `body` breaks.
pub fn message_body(body: &str) -> Result<(), Refused> {
    holds(
        (1..=MESSAGE_BODY_MAX_CHARS).contains(&chars(body)),
        MESSAGE_BODY_RULE,
    )?;
    holds(note_safe(body), MESSAGE_TEXT_RULE)
}

/// The most code points a denial's reason has.
pub const DENIAL_REASON_MAX_CHARS: usize = 2_000;

/// The rule a denial's reason holds to for its length, as a refusal names it.
pub const DENIAL_REASON_RULE: &str = "reason is 1 to 2000 characters, not all of them blank";

/// The rule that only a denial says why, as a refusal names it.
pub const REASON_WITH_ALLOW_RULE: &str = "only a denial takes a reason";

/// Whether an answer's `reason` is one its `decision` may carry.
fn answer_reason(decision: ApprovalDecision, reason: Option<&str>) -> Result<(), Refused> {
    let Some(reason) = reason else {
        return Ok(());
    };
    holds(decision == ApprovalDecision::Deny, REASON_WITH_ALLOW_RULE)?;
    holds(
        !reason.trim().is_empty() && chars(reason) <= DENIAL_REASON_MAX_CHARS,
        DENIAL_REASON_RULE,
    )?;
    holds(note_safe(reason), MESSAGE_TEXT_RULE)
}

/// The rule a task's parent holds to, as a refusal names it.
pub const PARENT_RULE: &str = "parentTaskId is a task id";
/// What a new task's project is held to.
pub const PLACE_NAME_RULE: &str = "project is a name";
/// What the folder a new task is made in is held to.
pub const FULL_CWD_RULE: &str = "cwd is a full path";

/// The most code points a finished task's note has: a message's length, since it is mailed.
pub const FINISH_NOTE_MAX_CHARS: usize = 20_000;

/// The rule a finished task's note holds to for its length, as a refusal names it.
pub const FINISH_NOTE_LENGTH_RULE: &str = "note is at most 20000 characters";

/// The rule a note holds to for what it may hold, as zod's `noteSafe` refusal names it.
pub const NOTE_SAFE_RULE: &str =
    "a note can't hold control characters but newline and tab, or invisible characters";

/// Why a launch's permission mode is refused: its harness has no such setting.
pub const PERMISSION_MODE_RULE: &str = "permissionMode is one its harness takes: ask or \
auto, or acceptEdits and plan for claude-code, readOnly for codex";

/// The rule a launch's directory holds to, as a refusal names it.
pub const LAUNCH_CWD_RULE: &str = "launch.cwd is a path";

/// The rule an escalation's summary holds to, as a refusal names it. Its handler refuses one that is
/// too long, as it says how long it is.
pub const ESCALATION_SUMMARY_RULE: &str = "summary says something once trimmed";

/// Whether `digest` is written as an offer's is: SHA-256 in lowercase hex.
#[must_use]
pub fn is_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `key` is an idempotency key: 1 to 200 code points, not starting with
/// [`LAYER_KEY_PREFIX`].
#[must_use]
pub fn is_key(key: &str) -> bool {
    is_key_length(key) && !key.starts_with(LAYER_KEY_PREFIX)
}

/// Whether `key` is as long as an idempotency key is: 1 to 200 code points.
#[must_use]
pub fn is_key_length(key: &str) -> bool {
    (1..=IDEMPOTENCY_KEY_MAX_CHARS).contains(&chars(key))
}

/// Whether `title`, as given, is the length a task's title is: 1 to 200 code points.
#[must_use]
pub fn is_task_title_length(title: &str) -> bool {
    (1..=TASK_TITLE_MAX_CHARS).contains(&chars(title))
}

/// A task's title, trimmed, if it holds to `NewTaskTitle`.
#[must_use]
pub fn task_title(text: &str) -> Option<&str> {
    let text = trim(text);
    (is_task_title_length(text) && title_safe(text)).then_some(text)
}

/// Whether `brief` is a task's brief: 1 to 20000 code points.
#[must_use]
pub fn is_task_brief(brief: &str) -> bool {
    (1..=TASK_BRIEF_MAX_CHARS).contains(&chars(brief))
}

fn keyed(key: &str) -> Result<(), Refused> {
    holds(is_key(key), KEY_RULE)
}

/// A shell's name, trimmed, if it holds to `ShellName`.
fn named(text: &str) -> Option<&str> {
    let text = trim(text);
    ((1..=SHELL_NAME_MAX_CHARS).contains(&chars(text)) && showable(text)).then_some(text)
}

fn generation(generation: u64) -> Result<(), Refused> {
    holds(
        generation <= MAX_SAFE_INTEGER,
        "generation is a safe integer",
    )
}

impl EdgeCheck for CreateTaskRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        self.title = task_title(&self.title)
            .ok_or_else(|| Refused(TITLE_RULE.to_owned()))?
            .to_owned();
        task_brief(&self.brief)?;
        holds(
            self.parent_task_id
                .as_deref()
                .is_none_or(|id| Named::<Task>::parse(id).is_some()),
            PARENT_RULE,
        )?;
        holds(self.project.as_deref() != Some(""), PLACE_NAME_RULE)?;
        holds(
            self.cwd.as_deref().is_none_or(|cwd| cwd.starts_with('/')),
            FULL_CWD_RULE,
        )?;
        self.launch.as_ref().map_or(Ok(()), task_launch)?;
        Ok(self)
    }
}

impl EdgeCheck for FinishTaskRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        if let Some(note) = &self.note {
            holds(
                chars(note) <= FINISH_NOTE_MAX_CHARS,
                FINISH_NOTE_LENGTH_RULE,
            )?;
            holds(note_safe(note), NOTE_SAFE_RULE)?;
        }
        Ok(self)
    }
}

impl EdgeCheck for AddTaskNoteRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        self.text = task_note_text(&self.text).map_err(|refused| Refused(refused.to_string()))?;
        Ok(self)
    }
}

impl EdgeCheck for EscalateRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        let summary = trim(&self.summary);
        holds(!summary.is_empty(), ESCALATION_SUMMARY_RULE)?;
        self.summary = summary.to_owned();
        Ok(self)
    }
}

impl EdgeCheck for SendMessageRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        message_body(&self.body)?;
        Ok(self)
    }
}

/// The rule the messages a wait is on hold to, as a refusal names it.
pub const WAIT_MESSAGES_RULE: &str = "messageIds names 1 to 100 messages";

/// The rule a wait's timeout holds to, as a refusal names it.
pub const WAIT_TIMEOUT_RULE: &str = "timeoutMs is at most 600000";

impl EdgeCheck for WaitMessagesRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(
            (1..=MESSAGE_WAIT_MAX_MESSAGES).contains(&self.message_ids.len()),
            WAIT_MESSAGES_RULE,
        )?;
        holds(self.timeout_ms <= MESSAGE_WAIT_MAX_MS, WAIT_TIMEOUT_RULE)?;
        Ok(self)
    }
}

impl EdgeCheck for WaitRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(self.timeout_ms <= MESSAGE_WAIT_MAX_MS, WAIT_TIMEOUT_RULE)?;
        Ok(self)
    }
}

/// Any record of strings: what an environment can't carry is the daemon's to leave out, and it
/// names each so left out.
impl EdgeCheck for EnvRefreshRequest {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

impl EdgeCheck for AnswerAttentionRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        answer_reason(self.decision, self.reason.as_deref())?;
        Ok(self)
    }
}

impl EdgeCheck for ReplyAttentionRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        message_body(&self.body)?;
        for words in self
            .answers
            .iter()
            .filter_map(|answer| answer.words.as_deref())
        {
            message_body(words)?;
        }
        Ok(self)
    }
}

impl EdgeCheck for DismissAttentionRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ReopenNeedRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ResendAttentionRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

/// The size a terminal is asked to start at, held to what a view may ask for.
fn starts_at(cols: Option<u16>, rows: Option<u16>) -> Result<(), Refused> {
    let fits = |side: Option<u16>| side.is_none_or(|n| VIEW_SIDE.contains(&n));
    holds(fits(cols), "cols is from 2 to 1000")?;
    holds(fits(rows), "rows is from 2 to 1000")
}

impl EdgeCheck for OpenShellRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        holds(self.cwd.as_deref() != Some(""), "cwd is a path")?;
        holds(
            self.linked_agent_id.is_none() || self.cwd.is_none(),
            "a linked shell opens in its agent's directory, so it takes no cwd",
        )?;
        starts_at(self.cols, self.rows)?;
        Ok(self)
    }
}

impl EdgeCheck for CloseShellRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        holds(
            self.confirmed_program
                .as_deref()
                .is_none_or(|program| chars(program) <= CONFIRMED_PROGRAM_MAX_CHARS),
            "confirmedProgram is at most 200 characters",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for CloseAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        holds(
            self.confirmed_busy
                .iter()
                .flatten()
                .all(|busy| chars(&busy.program) <= CONFIRMED_PROGRAM_MAX_CHARS),
            "each program confirmedBusy names is at most 200 characters",
        )?;
        Ok(self)
    }
}

fn empty_name(asked: Option<&NameOrNone>) -> bool {
    matches!(asked, Some(NameOrNone::Name(name)) if name.is_empty())
}

fn launcher_digest(digest: Option<&str>) -> Result<(), Refused> {
    holds(
        digest.is_none_or(is_digest),
        "launcherDigest is 64 lowercase hex digits",
    )
}

/// Checks what a task's launch asks for beyond its types.
///
/// # Errors
///
/// The rule it breaks: its directory is empty, its launcher's digest isn't one, or it says twice
/// where the agent works.
pub fn task_launch(launch: &Launch) -> Result<(), Refused> {
    holds(launch.cwd.as_deref() != Some(""), LAUNCH_CWD_RULE)?;
    holds(
        launch.started_from.as_deref() != Some(""),
        "launch.startedFrom is a path",
    )?;
    holds(
        launch.started_from.is_none() || (launch.cwd.is_none() && launch.worktree_of.is_none()),
        "a launch takes startedFrom without cwd and worktreeOf, which say where the agent starts",
    )?;
    let said = [
        launch.worktree.is_some(),
        launch.worktree_of.is_some(),
        launch.worktree_from.is_some(),
    ];
    holds(
        said.into_iter().filter(|said| *said).count() <= 1,
        "a launch takes one of worktree, worktreeOf and worktreeFrom",
    )?;
    holds(
        launch.worktree_of.is_none() || launch.cwd.is_none(),
        "a launch with worktreeOf takes no cwd: the agent starts in that worktree",
    )?;
    launcher_digest(launch.launcher_digest.as_deref())
}

impl EdgeCheck for LaunchAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        holds(!self.cwd.is_empty(), "cwd is a path")?;
        holds(!empty_name(self.project.as_ref()), "project is a name")?;
        holds(
            self.compact_window_tokens
                .is_none_or(|tokens| COMPACT_WINDOW_TOKENS.contains(&tokens)),
            "compactWindowTokens is from 100000 to 10000000",
        )?;
        holds(
            self.permission_mode
                .is_none_or(|mode| mode.fits(self.harness)),
            PERMISSION_MODE_RULE,
        )?;
        starts_at(self.cols, self.rows)?;
        launcher_digest(self.launcher_digest.as_deref())?;
        if let Some(remote) = &self.remote {
            let folder = remote.folder.as_deref();
            holds(folder.is_none_or(remote_folder), REMOTE_FOLDER_RULE)?;
            let session = remote.session.as_deref();
            holds(
                session.is_none_or(is_remote_session),
                "remote.session is an opencode session's id",
            )?;
        }
        Ok(self)
    }
}

/// What a folder on a launcher's own computer is.
const REMOTE_FOLDER_RULE: &str = "remote.folder is a path from /, of at most 4096 characters";

fn remote_folder(folder: &str) -> bool {
    folder.starts_with('/') && folder.chars().count() <= REMOTE_FOLDER_MAX
}

/// Whether `folder` can be asked about on a launcher's own computer: what a launch takes, on one
/// plain line.
#[must_use]
pub fn is_remote_folder(folder: &str) -> bool {
    remote_folder(folder) && !folder.contains(char::is_control)
}

impl EdgeCheck for DefaultAgentNameRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(!self.cwd.is_empty(), "cwd is a path")?;
        holds(!empty_name(self.project.as_ref()), "project is a name")?;
        Ok(self)
    }
}

impl EdgeCheck for RenameAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for PinAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for SignalAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        Ok(self)
    }
}

impl EdgeCheck for RelaunchAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        launcher_digest(self.launcher_digest.as_deref())?;
        Ok(self)
    }
}

impl EdgeCheck for RespawnAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        launcher_digest(self.launcher_digest.as_deref())?;
        Ok(self)
    }
}

impl EdgeCheck for RestartAgentRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        launcher_digest(self.launcher_digest.as_deref())?;
        Ok(self)
    }
}

impl EdgeCheck for RestartShellRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        holds(self.retype != Some(false), "retype is only ever true")?;
        Ok(self)
    }
}

impl EdgeCheck for UnlinkShellRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        generation(self.generation)?;
        Ok(self)
    }
}

impl EdgeCheck for ChooseThemeRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ChooseColoursRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for PageLookRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for RemoveWorktreeRequest {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

impl EdgeCheck for RenameShellRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        if let Some(name) = &self.name {
            let trimmed = named(name).ok_or_else(|| {
                Refused(
                    "name is 1 to 80 characters once trimmed, with no control characters or \
                     bidirectional overrides"
                        .to_owned(),
                )
            })?;
            self.name = Some(trimmed.to_owned());
        }
        Ok(self)
    }
}

impl EdgeCheck for DismissNoticeRequest {
    fn checked(self) -> Result<Self, Refused> {
        keyed(&self.idempotency_key)?;
        Ok(self)
    }
}

impl EdgeCheck for ConfirmProgramRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(is_digest(&self.digest), "digest is 64 lowercase hex digits")?;
        Ok(self)
    }
}

impl EdgeCheck for ConnectLauncherRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(is_digest(&self.digest), "digest is 64 lowercase hex digits")?;
        Ok(self)
    }
}

impl EdgeCheck for ConfirmPluginRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(
            is_digest(&self.fingerprint),
            "fingerprint is 64 lowercase hex digits",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for ConnectComputerRequest {
    fn checked(self) -> Result<Self, Refused> {
        reaches_a_computer(&self.ssh)?;
        calls_a_computer(&self.name)?;
        Ok(self)
    }
}

impl EdgeCheck for ChangeComputerRequest {
    fn checked(self) -> Result<Self, Refused> {
        self.ssh.as_deref().map_or(Ok(()), reaches_a_computer)?;
        self.name.as_deref().map_or(Ok(()), calls_a_computer)?;
        Ok(self)
    }
}

impl EdgeCheck for NameComputerRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        if let Some(name) = &self.name {
            let trimmed = trim(name);
            holds(
                (1..=COMPUTER_NAME_MAX).contains(&chars(trimmed)) && title_safe(trimmed),
                "name is 1 to 64 characters once trimmed, with none that doesn't show",
            )?;
            self.name = Some(trimmed.to_owned());
        }
        Ok(self)
    }
}

fn reaches_a_computer(ssh: &str) -> Result<(), Refused> {
    holds(
        is_destination(ssh),
        "ssh is what stands for a computer after ssh",
    )
}

fn calls_a_computer(name: &str) -> Result<(), Refused> {
    holds(
        chars(name) <= COMPUTER_NAME_MAX,
        "name is at most 64 characters",
    )?;
    holds(
        computer_name(name).is_some(),
        "a name has a letter from a to z or a digit, for agents to write to it by",
    )
}

impl EdgeCheck for SwitchApproverRequest {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

impl EdgeCheck for SwitchLookRequest {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

impl EdgeCheck for CloseUpdateRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(
            Released::parse(&self.version).is_some(),
            "version is a release's, as 0.3.0 or 0.3.0-beta.2",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for PairRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(
            chars(&self.code) <= PAIRING_CODE_TYPED_MAX,
            "code is at most 32 characters",
        )?;
        holds(
            self.name
                .as_deref()
                .is_none_or(|name| chars(name) <= DEVICE_NAME_MAX),
            "name is at most 64 characters",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for ComputerPassRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(is_app_id(&self.id), "id is 32 lowercase hex digits")?;
        holds(
            (1..=DEVICE_NAME_MAX).contains(&chars(&self.name)),
            "name is 1 to 64 characters",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for ShellReport {
    fn checked(self) -> Result<Self, Refused> {
        holds(
            self.bounded(),
            "a report is a token of 1 to 128 characters, a safe integer and a line of at most \
             2048",
        )?;
        Ok(self)
    }
}

impl EdgeCheck for ShellPrompt {
    fn checked(self) -> Result<Self, Refused> {
        holds(self.bounded(), "token is 1 to 128 characters")?;
        Ok(self)
    }
}

impl EdgeCheck for ShellDecline {
    fn checked(self) -> Result<Self, Refused> {
        holds(self.bounded(), "token is 1 to 128 characters")?;
        Ok(self)
    }
}

/// Whether `n` is an integer zod's `.int()` takes: within the integers a JSON number holds exactly.
fn safe_integer(n: i64) -> bool {
    n.unsigned_abs() <= MAX_SAFE_INTEGER
}

impl EdgeCheck for HookRequest {
    fn checked(self) -> Result<Self, Refused> {
        holds(safe_integer(self.pid), "pid is a safe integer")?;
        holds(safe_integer(self.ppid), "ppid is a safe integer")?;
        Ok(self)
    }
}

/// An ack holds to no rule past its shape: its agent id and offer tokens are each read whole.
impl EdgeCheck for HookAck {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::*;

    fn verdict<T: DeserializeOwned + EdgeCheck + serde::Serialize>(
        body: &Value,
    ) -> Result<Value, String> {
        edge::<T>(body.to_string().as_bytes())
            .map(|taken| serde_json::to_value(taken).unwrap())
            .map_err(|refused| refused.0)
    }

    fn refused<T: DeserializeOwned + EdgeCheck + serde::Serialize>(body: &Value) -> bool {
        verdict::<T>(body).is_err()
    }

    const KEY: &str = "k1";

    #[test]
    fn a_computers_pass_is_asked_for_by_an_apps_id_and_a_name_of_1_to_64_characters() {
        let id = "0123456789abcdef".repeat(2);
        let ask = |id: &str, name: &str| json!({ "id": id, "name": name });
        assert_eq!(
            [
                verdict::<ComputerPassRequest>(&ask(&id, "PC")).is_ok(),
                verdict::<ComputerPassRequest>(&ask(&id, &"\u{1f600}".repeat(64))).is_ok(),
                refused::<ComputerPassRequest>(&ask(&id, &"n".repeat(65))),
                refused::<ComputerPassRequest>(&ask(&id, "")),
                refused::<ComputerPassRequest>(&ask(id.get(1..).unwrap(), "PC")),
                refused::<ComputerPassRequest>(&json!({ "id": id })),
            ],
            [true; 6]
        );
    }

    #[test]
    fn a_message_is_taken_with_a_body_of_1_to_20000_code_points_and_a_key() {
        let send = |key: &str, body: &str| json!({ "idempotencyKey": key, "body": body });
        let longest = "\u{1f600}".repeat(20_000);
        assert_eq!(
            [
                verdict::<SendMessageRequest>(&send(KEY, &longest)).is_ok(),
                refused::<SendMessageRequest>(&send(KEY, "")),
                refused::<SendMessageRequest>(&send(KEY, &"b".repeat(20_001))),
                refused::<SendMessageRequest>(&send("", "b")),
                refused::<SendMessageRequest>(&json!({ "idempotencyKey": KEY })),
            ],
            [true; 5]
        );
        assert_eq!(
            verdict::<SendMessageRequest>(&send(KEY, "")),
            Err(MESSAGE_BODY_RULE.to_owned())
        );
    }

    #[test]
    fn a_message_body_holds_only_newline_and_tab_of_the_controls_and_nothing_invisible() {
        let body = |text: &str| json!({ "idempotencyKey": KEY, "body": text });
        let unsafe_bodies = [
            "a\u{7}b",
            "a\rb",
            "\u{1b}[1mbold",
            "a\u{85}b",
            "a\u{202e}b",
            "a\u{2066}b",
            "a\u{200b}b",
            "a\u{2028}b",
            "a\u{feff}b",
            "a\u{e0041}b",
        ];
        let each = |verdict: fn(&Value) -> Result<Value, String>| {
            let taken = verdict(&body("line\n\tline")).is_ok();
            let refusals: Vec<_> = unsafe_bodies
                .iter()
                .map(|text| verdict(&body(text)).err())
                .collect();
            (taken, refusals)
        };
        let expected = (
            true,
            vec![Some(MESSAGE_TEXT_RULE.to_owned()); unsafe_bodies.len()],
        );
        assert_eq!(
            [
                each(verdict::<SendMessageRequest>),
                each(verdict::<ReplyAttentionRequest>),
            ],
            [expected.clone(), expected]
        );
    }

    #[test]
    fn a_brief_holds_only_newline_and_tab_of_the_controls_and_nothing_invisible() {
        let task = |brief: &str| json!({ "idempotencyKey": KEY, "title": "t", "brief": brief });
        let unsafe_briefs = [
            "a\u{7}b",
            "a\rb",
            "\u{1b}[1mbold",
            "a\u{85}b",
            "a\u{202e}b",
            "a\u{2066}b",
            "a\u{200b}b",
            "a\u{2028}b",
            "a\u{feff}b",
            "a\u{e0041}b",
        ];
        let refusals = unsafe_briefs.map(|brief| verdict::<CreateTaskRequest>(&task(brief)).err());
        assert!(verdict::<CreateTaskRequest>(&task("line\n\tline")).is_ok());
        assert_eq!(
            refusals,
            unsafe_briefs.map(|_| Some(BRIEF_TEXT_RULE.to_owned()))
        );
    }

    #[test]
    fn an_attention_verb_is_taken_with_a_key_an_answer_with_a_decision_a_reply_with_a_body() {
        let keyed = |key: &str| json!({ "idempotencyKey": key });
        let answer =
            |key: &str, decision: &str| json!({ "idempotencyKey": key, "decision": decision });
        let reply = |key: &str, body: &str| json!({ "idempotencyKey": key, "body": body });
        assert_eq!(
            [
                verdict::<AnswerAttentionRequest>(&answer(KEY, "allow")).is_ok(),
                verdict::<AnswerAttentionRequest>(&answer(KEY, "deny")).is_ok(),
                refused::<AnswerAttentionRequest>(&answer(KEY, "ask")),
                refused::<AnswerAttentionRequest>(&answer("", "allow")),
                verdict::<ReplyAttentionRequest>(&reply(KEY, &"b".repeat(20_000))).is_ok(),
                refused::<ReplyAttentionRequest>(&reply(KEY, "")),
                refused::<ReplyAttentionRequest>(&reply(KEY, &"b".repeat(20_001))),
                refused::<ReplyAttentionRequest>(&reply("", "b")),
                verdict::<DismissAttentionRequest>(&keyed(KEY)).is_ok(),
                refused::<DismissAttentionRequest>(&keyed("")),
                verdict::<ResendAttentionRequest>(&keyed(KEY)).is_ok(),
                refused::<ResendAttentionRequest>(&keyed("")),
                verdict::<ReopenNeedRequest>(&keyed(KEY)).is_ok(),
                refused::<ReopenNeedRequest>(&keyed("")),
            ],
            [true; 14]
        );
    }

    #[test]
    fn a_denial_may_say_why_in_up_to_2000_characters_and_an_allowance_may_not() {
        let answer = |decision: &str, reason: &str| json!({ "idempotencyKey": KEY, "decision": decision, "reason": reason });
        assert_eq!(
            [
                verdict::<AnswerAttentionRequest>(&answer("deny", "Not on main.")).is_ok(),
                verdict::<AnswerAttentionRequest>(&answer("deny", &"b".repeat(2_000))).is_ok(),
                refused::<AnswerAttentionRequest>(&answer("deny", &"b".repeat(2_001))),
                refused::<AnswerAttentionRequest>(&answer("deny", "")),
                refused::<AnswerAttentionRequest>(&answer("deny", " \n\t")),
                refused::<AnswerAttentionRequest>(&answer("allow", "Go on.")),
            ],
            [true; 6]
        );
    }

    #[test]
    fn a_wait_on_a_condition_is_taken_for_at_most_ten_minutes_however_its_timeout_is_written() {
        let wait = |timeout: Value| {
            json!({ "condition": { "on": "task", "taskId": "task_01900000000070008000000000000001",
                                   "until": "done" }, "timeoutMs": timeout })
        };
        assert_eq!(
            [
                verdict::<WaitRequest>(&wait(json!(0))).is_ok(),
                verdict::<WaitRequest>(&wait(json!(600_000))).is_ok(),
                verdict::<WaitRequest>(&wait(json!(6e4))).is_ok(),
                verdict::<WaitRequest>(&wait(json!(60_000.0))).is_ok(),
                refused::<WaitRequest>(&wait(json!(600_001))),
                refused::<WaitRequest>(&wait(json!(1.5))),
                refused::<WaitRequest>(&wait(json!(-1))),
            ],
            [true; 7]
        );
        assert_eq!(
            verdict::<WaitRequest>(&wait(json!(600_001))),
            Err(WAIT_TIMEOUT_RULE.to_owned())
        );
    }

    #[test]
    fn a_wait_for_mail_is_taken_on_1_to_100_messages_for_at_most_ten_minutes() {
        let id = |n: usize| format!("msg_0190000000007000800000000000{n:04}");
        let wait = |count: usize, timeout: Value| {
            let ids: Vec<String> = (0..count).map(id).collect();
            json!({ "messageIds": ids, "timeoutMs": timeout })
        };
        assert_eq!(
            [
                verdict::<WaitMessagesRequest>(&wait(1, json!(0))).is_ok(),
                verdict::<WaitMessagesRequest>(&wait(100, json!(600_000))).is_ok(),
                verdict::<WaitMessagesRequest>(&wait(1, json!(6e4))).is_ok(),
                refused::<WaitMessagesRequest>(&wait(0, json!(1000))),
                refused::<WaitMessagesRequest>(&wait(101, json!(1000))),
                refused::<WaitMessagesRequest>(&wait(1, json!(600_001))),
            ],
            [true; 6]
        );
        assert_eq!(
            verdict::<WaitMessagesRequest>(&wait(1, json!(600_001))),
            Err(WAIT_TIMEOUT_RULE.to_owned())
        );
    }

    #[test]
    fn a_hook_is_taken_with_its_payload_as_sent_and_refused_past_a_safe_pid() {
        let hook = |pid: Value, ppid: Value| {
            json!({ "protocolVersion": "1.0", "agentId": "agent_01900000000070008000000000000001",
                    "event": "Stop", "pid": pid, "ppid": ppid, "payload": {"a": [1]} })
        };
        let safe = (1_i64 << 53) - 1;
        let taken = edge::<HookRequest>(hook(json!(safe), json!(-safe)).to_string().as_bytes());
        assert_eq!(
            taken.map(|hook| (hook.pid, hook.ppid, hook.payload.get().to_owned())),
            Ok((safe, -safe, r#"{"a":[1]}"#.to_owned()))
        );
        assert_eq!(
            [
                hook(json!(safe + 1), json!(1)),
                hook(json!(1), json!(-safe - 1)),
                json!([hook(json!(1), json!(1))]),
            ]
            .map(|body| edge::<HookRequest>(body.to_string().as_bytes()).err()),
            [
                Some(Refused("pid is a safe integer".to_owned())),
                Some(Refused("ppid is a safe integer".to_owned())),
                Some(Refused(OBJECT_RULE.to_owned())),
            ]
        );
        // A whole number however JSON writes it, as zod's `.int()` takes it, and no fraction.
        let written = |pid: &str, ppid: &str| {
            let body = format!(
                r#"{{"protocolVersion":"1.0","agentId":"agent_01900000000070008000000000000001","event":"Stop","pid":{pid},"ppid":{ppid},"payload":null}}"#
            );
            edge::<HookRequest>(body.as_bytes())
                .map(|hook| (hook.pid, hook.ppid))
                .ok()
        };
        assert_eq!(
            [
                written("2.0", "-2e0"),
                written("2e0", "1e3"),
                written("2.5", "1"),
                written("1", "-2.5"),
            ],
            [Some((2, -2)), Some((2, 1000)), None, None]
        );
    }

    #[test]
    fn an_ack_is_taken_as_its_shape_reads_it() {
        let ack = json!({ "agentId": "agent_01900000000070008000000000000001",
                          "offered": ["msg_0190000000007000800000000000000a-1"] });
        assert_eq!(verdict::<HookAck>(&ack), Ok(ack.clone()));
        assert!(refused::<HookAck>(
            &json!({ "agentId": "agent_1", "offered": [] })
        ));
    }

    #[test]
    fn a_task_is_taken_with_its_title_trimmed_and_refused_past_each_bound() {
        let taken = verdict::<CreateTaskRequest>(
            &json!({ "idempotencyKey": KEY, "title": "  fix it ", "brief": "b" }),
        );
        assert_eq!(taken.unwrap()["title"], "fix it");
        for broken in [
            json!({ "idempotencyKey": "", "title": "t", "brief": "b" }),
            json!({ "idempotencyKey": "k".repeat(201), "title": "t", "brief": "b" }),
            json!({ "idempotencyKey": "\u{1f600}".repeat(201), "title": "t", "brief": "b" }),
            json!({ "idempotencyKey": KEY, "title": "\u{1f600}".repeat(201), "brief": "b" }),
            json!({ "idempotencyKey": KEY, "title": "   ", "brief": "b" }),
            json!({ "idempotencyKey": KEY, "title": "a\u{202e}b", "brief": "b" }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "" }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b".repeat(20_001) }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "\u{1f600}".repeat(20_001) }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "parentTaskId": "x" }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "parentTaskId": null }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "launch": null }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "project": "" }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "project": null }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "cwd": "repo" }),
            json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "cwd": "" }),
        ] {
            assert!(refused::<CreateTaskRequest>(&broken), "{broken}");
        }
        let at_bounds = json!({
            "idempotencyKey": "\u{1f600}".repeat(200),
            "title": "\u{1f600}".repeat(200),
            "brief": "\u{1f600}".repeat(20_000),
        });
        assert!(!refused::<CreateTaskRequest>(&at_bounds));
    }

    #[test]
    fn a_finish_holds_its_note_to_a_message_s_length_and_to_what_a_note_may_hold() {
        let finish = |note: &str| json!({ "idempotencyKey": KEY, "outcome": "done", "note": note });
        let longest = "\u{1f600}".repeat(FINISH_NOTE_MAX_CHARS);
        assert_eq!(
            [
                verdict::<FinishTaskRequest>(&json!({ "idempotencyKey": KEY, "outcome": "done" }))
                    .is_ok(),
                verdict::<FinishTaskRequest>(&finish(&longest)).is_ok(),
                verdict::<FinishTaskRequest>(&finish("")).is_ok(),
                verdict::<FinishTaskRequest>(&finish("line\n\tline")).is_ok(),
            ],
            [true; 4]
        );
        assert_eq!(
            [
                finish(&"n".repeat(FINISH_NOTE_MAX_CHARS + 1)),
                finish("a\u{7}b"),
                finish("a\u{200b}b"),
            ]
            .map(|body| verdict::<FinishTaskRequest>(&body).err()),
            [
                Some(FINISH_NOTE_LENGTH_RULE.to_owned()),
                Some(NOTE_SAFE_RULE.to_owned()),
                Some(NOTE_SAFE_RULE.to_owned()),
            ]
        );
        assert!(refused::<FinishTaskRequest>(
            &json!({ "idempotencyKey": "", "outcome": "done" })
        ));
    }

    #[test]
    fn a_note_is_taken_trimmed_and_refused_empty_past_4000_bytes_or_holding_the_invisible() {
        let note = |text: &str| json!({ "idempotencyKey": KEY, "text": text });
        assert_eq!(
            verdict::<AddTaskNoteRequest>(&note(" \u{feff}tests pass\n "))
                .map(|n| n["text"].clone()),
            Ok(json!("tests pass"))
        );
        assert!(verdict::<AddTaskNoteRequest>(&note(&"\u{1f600}".repeat(1000))).is_ok());
        for broken in [
            note("  "),
            note(&format!("{}a", "\u{1f600}".repeat(1000))),
            note("a\u{202e}b"),
            json!({ "idempotencyKey": "", "text": "t" }),
        ] {
            assert!(refused::<AddTaskNoteRequest>(&broken), "{broken}");
        }
    }

    #[test]
    fn a_task_is_taken_with_the_agent_to_start_on_it_and_refused_with_no_directory_or_digest() {
        let task = |launch: Value| json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "launch": launch });
        let taken = verdict::<CreateTaskRequest>(&task(json!({ "harness": "codex", "cwd": "/w" })));
        assert_eq!(
            taken.map(|task| task["launch"].clone()),
            Ok(json!({ "harness": "codex", "cwd": "/w" }))
        );
        assert_eq!(
            verdict::<CreateTaskRequest>(&task(json!({ "harness": "codex", "cwd": "" }))),
            Err(LAUNCH_CWD_RULE.to_owned())
        );
        let digest = |digest: &str| {
            let launch = json!({ "harness": "codex", "launcher": "gw", "launcherDigest": digest });
            verdict::<CreateTaskRequest>(&task(launch)).err()
        };
        assert_eq!(
            [digest(&"0a".repeat(32)), digest("0a")],
            [
                None,
                Some("launcherDigest is 64 lowercase hex digits".to_owned())
            ]
        );
    }

    #[test]
    fn a_launch_says_where_whoever_asks_is_only_where_nothing_else_says_where_it_starts() {
        let verdict = |more: Value| {
            let mut launch = json!({ "harness": "codex", "startedFrom": "/w" });
            for (key, value) in more.as_object().unwrap() {
                launch[key] = value.clone();
            }
            let task =
                json!({ "idempotencyKey": KEY, "title": "t", "brief": "b", "launch": launch });
            verdict::<CreateTaskRequest>(&task).err()
        };
        let twice = "a launch takes startedFrom without cwd and worktreeOf, which say where the \
                     agent starts";
        assert_eq!(
            [
                verdict(json!({})),
                verdict(json!({ "startedFrom": "" })),
                verdict(json!({ "cwd": "/v" })),
                verdict(json!({ "worktreeOf": "LK-214" })),
            ],
            [
                None,
                Some("launch.startedFrom is a path".to_owned()),
                Some(twice.to_owned()),
                Some(twice.to_owned()),
            ]
        );
    }

    #[test]
    fn an_escalation_is_taken_with_its_summary_trimmed_however_long_but_not_empty() {
        let escalate = |summary: &str| json!({ "idempotencyKey": KEY, "summary": summary });
        assert_eq!(
            verdict::<EscalateRequest>(&escalate("  pin it? ")).map(|e| e["summary"].clone()),
            Ok(json!("pin it?"))
        );
        assert!(verdict::<EscalateRequest>(&escalate(&"s".repeat(2001))).is_ok());
        assert_eq!(
            [
                escalate("   "),
                json!({ "idempotencyKey": "", "summary": "?" }),
            ]
            .map(|body| verdict::<EscalateRequest>(&body).err()),
            [
                Some(ESCALATION_SUMMARY_RULE.to_owned()),
                Some(KEY_RULE.to_owned()),
            ]
        );
    }

    #[test]
    fn a_new_terminal_starts_at_2_to_1000_columns_and_rows_either_left_out() {
        let shell = json!({ "idempotencyKey": KEY });
        let agent = json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": "~/r" });
        let asked = |extra: Value| {
            let with = |base: &Value| {
                let mut body = base.clone();
                body.as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                body
            };
            (
                verdict::<OpenShellRequest>(&with(&shell)).err(),
                verdict::<LaunchAgentRequest>(&with(&agent)).err(),
            )
        };
        let both = |why: &str| (Some(why.to_owned()), Some(why.to_owned()));
        let (cols, rows) = (
            both("cols is from 2 to 1000"),
            both("rows is from 2 to 1000"),
        );
        assert_eq!(
            [
                asked(json!({ "cols": 2, "rows": 1000 })),
                asked(json!({ "cols": 1000, "rows": 2 })),
                asked(json!({ "cols": 80 })),
                asked(json!({ "rows": 24 })),
                asked(json!({ "cols": 1, "rows": 24 })),
                asked(json!({ "cols": 1001, "rows": 24 })),
                asked(json!({ "cols": 80, "rows": 1 })),
                asked(json!({ "cols": 80, "rows": 1001 })),
            ],
            [
                (None, None),
                (None, None),
                (None, None),
                (None, None),
                cols.clone(),
                cols,
                rows.clone(),
                rows,
            ]
        );
    }

    #[test]
    fn a_launch_says_one_thing_of_its_worktree_and_no_directory_beside_another_tasks() {
        let task = |said: Value| {
            let mut launch = json!({ "harness": "codex" });
            launch
                .as_object_mut()
                .unwrap()
                .extend(said.as_object().unwrap().clone());
            let body = json!({
                "idempotencyKey": KEY, "title": "t", "brief": "b", "launch": launch,
            });
            verdict::<CreateTaskRequest>(&body).err()
        };
        let one = Some("a launch takes one of worktree, worktreeOf and worktreeFrom".to_owned());
        assert_eq!(
            [
                task(json!({ "cwd": "/w", "worktree": false })),
                task(json!({ "cwd": "/w", "worktreeFrom": "LK-1" })),
                task(json!({ "worktreeOf": "LK-1" })),
                task(json!({ "worktree": false, "worktreeFrom": "LK-1" })),
                task(json!({ "worktreeOf": "LK-1", "worktreeFrom": "LK-2" })),
                task(json!({ "worktree": true, "worktreeOf": "LK-1" })),
                task(json!({ "cwd": "/w", "worktreeOf": "LK-1" })),
            ],
            [
                None,
                None,
                None,
                one.clone(),
                one.clone(),
                one,
                Some(
                    "a launch with worktreeOf takes no cwd: the agent starts in that worktree"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_shell_opens_with_a_cwd_or_a_linked_agent_and_not_both() {
        let agent = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
        assert!(!refused::<OpenShellRequest>(
            &json!({ "idempotencyKey": KEY, "cwd": "/w" })
        ));
        assert!(!refused::<OpenShellRequest>(
            &json!({ "idempotencyKey": KEY, "linkedAgentId": agent })
        ));
        for broken in [
            json!({ "idempotencyKey": KEY, "cwd": "" }),
            json!({ "idempotencyKey": KEY, "cwd": "/w", "linkedAgentId": agent }),
            json!({ "idempotencyKey": "" }),
        ] {
            assert!(refused::<OpenShellRequest>(&broken), "{broken}");
        }
    }

    #[test]
    fn an_agents_close_and_signal_hold_their_generation_and_options_to_the_protocol() {
        let safe = MAX_SAFE_INTEGER;
        let term = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
        let with = |extra: Value| {
            let mut body = json!({ "idempotencyKey": KEY, "generation": safe, "signal": "SIGINT" });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            body
        };
        let busy = |program: String| json!({ "confirmedBusy": [{ "terminalId": term, "program": program }] });
        assert_eq!(
            [
                refused::<CloseAgentRequest>(&with(busy("p".repeat(200)))),
                refused::<CloseAgentRequest>(&with(json!({ "keepShells": [term], "force": true }))),
                refused::<SignalAgentRequest>(&with(json!({ "generation": 2.0 }))),
                refused::<CloseAgentRequest>(&with(busy("p".repeat(201)))),
                refused::<CloseAgentRequest>(&with(json!({ "generation": safe + 1 }))),
                refused::<CloseAgentRequest>(&with(json!({ "force": null }))),
                refused::<CloseAgentRequest>(&with(json!({ "keepShells": ["x"] }))),
                refused::<SignalAgentRequest>(&with(json!({ "generation": safe + 1 }))),
                refused::<SignalAgentRequest>(&with(json!({ "generation": 2.5 }))),
                refused::<SignalAgentRequest>(&with(json!({ "idempotencyKey": "" }))),
                refused::<SignalAgentRequest>(&with(json!({ "signal": "SIGSTOP" }))),
            ],
            [
                false, false, false, true, true, true, true, true, true, true, true
            ]
        );
    }

    #[test]
    fn an_unlink_holds_its_key_and_generation_to_the_protocol() {
        let safe = MAX_SAFE_INTEGER;
        let unlink = |key: &str, generation: Value| {
            refused::<UnlinkShellRequest>(
                &json!({ "idempotencyKey": key, "generation": generation }),
            )
        };
        assert_eq!(
            [
                unlink(KEY, json!(safe)),
                unlink(KEY, json!(2.0)),
                unlink(KEY, json!(safe + 1)),
                unlink(KEY, json!(2.5)),
                unlink(KEY, json!(-1)),
                unlink("", json!(0)),
                refused::<UnlinkShellRequest>(&json!({ "idempotencyKey": KEY })),
            ],
            [false, false, true, true, true, true, true]
        );
    }

    #[test]
    fn a_close_and_a_restart_hold_their_generation_and_their_options_to_the_protocol() {
        let safe = MAX_SAFE_INTEGER;
        let close = |extra: Value| {
            let mut body = json!({ "idempotencyKey": KEY, "generation": safe });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            body
        };
        assert!(!refused::<CloseShellRequest>(&close(
            json!({ "confirmedProgram": "p".repeat(200) })
        )));
        assert!(refused::<CloseShellRequest>(&close(
            json!({ "confirmedProgram": "p".repeat(201) })
        )));
        assert!(refused::<CloseShellRequest>(&close(
            json!({ "generation": safe + 1 })
        )));
        assert!(!refused::<RestartShellRequest>(&close(
            json!({ "retype": true })
        )));
        assert!(refused::<RestartShellRequest>(&close(
            json!({ "retype": false })
        )));
        assert!(refused::<RestartShellRequest>(&close(
            json!({ "generation": safe + 1 })
        )));
        let written =
            |generation: &str| format!(r#"{{"idempotencyKey":"{KEY}","generation":{generation}}}"#);
        for (text, read) in [
            ("2.0", Some(2)),
            ("2e0", Some(2)),
            ("9007199254740991.0", Some(safe)),
            ("2.5", None),
            ("9007199254740992", None),
            ("9007199254740992.0", None),
        ] {
            let close = edge::<CloseShellRequest>(written(text).as_bytes()).ok();
            assert_eq!(close.map(|c| c.generation), read, "close {text}");
            let restart = edge::<RestartShellRequest>(written(text).as_bytes()).ok();
            assert_eq!(restart.map(|r| r.generation), read, "restart {text}");
        }
    }

    #[test]
    fn a_rename_needs_its_name_null_or_not_and_trims_it() {
        assert!(refused::<RenameShellRequest>(
            &json!({ "idempotencyKey": KEY })
        ));
        assert_eq!(
            verdict::<RenameShellRequest>(&json!({ "idempotencyKey": KEY, "name": null })),
            Ok(json!({ "idempotencyKey": KEY, "name": null }))
        );
        assert_eq!(
            verdict::<RenameShellRequest>(&json!({ "idempotencyKey": KEY, "name": " dev " })),
            Ok(json!({ "idempotencyKey": KEY, "name": "dev" }))
        );
        for name in [" ", "a\u{7}", "n".repeat(81).as_str()] {
            let body = json!({ "idempotencyKey": KEY, "name": name });
            assert!(refused::<RenameShellRequest>(&body), "{body}");
        }
    }

    #[test]
    fn refuses_a_request_s_key_that_starts_as_a_layer_s_keys_do() {
        let note =
            |key: &str| verdict::<DismissAttentionRequest>(&json!({ "idempotencyKey": key })).err();
        let refused = Some(KEY_RULE.to_owned());
        assert_eq!(
            [
                "layer:work:k-1",
                "layer:",
                "layer",
                "layers:x",
                "Layer:x",
                "a layer:x",
                "l"
            ]
            .map(note),
            [refused.clone(), refused, None, None, None, None, None]
        );
    }

    #[test]
    fn a_start_through_a_launcher_gives_its_digest_whole() {
        let asked = |digest: &str| {
            let again = json!({ "idempotencyKey": KEY, "generation": 1, "launcherDigest": digest });
            let mut launch = again.clone();
            launch["harness"] = json!("claude-code");
            launch["cwd"] = json!("/r");
            [
                verdict::<LaunchAgentRequest>(&launch).err(),
                verdict::<RespawnAgentRequest>(&again).err(),
                verdict::<RestartAgentRequest>(&again).err(),
                verdict::<RelaunchAgentRequest>(&again).err(),
            ]
        };
        let refused = Some("launcherDigest is 64 lowercase hex digits".to_owned());
        assert_eq!(
            [
                asked(&"0a".repeat(32)),
                asked("0a"),
                asked(&"0A".repeat(32))
            ],
            [
                [None, None, None, None],
                [(); 4].map(|()| refused.clone()),
                [(); 4].map(|()| refused.clone())
            ]
        );
    }

    #[test]
    fn a_launch_holds_its_key_cwd_project_and_compaction_window_to_the_protocol() {
        let launch = |extra: Value| {
            let mut body = json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": "~/r" });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            verdict::<LaunchAgentRequest>(&body).err()
        };
        let window = Some("compactWindowTokens is from 100000 to 10000000".to_owned());
        assert_eq!(
            [
                launch(json!({})),
                launch(json!({ "project": "p", "compactWindowTokens": 100_000 })),
                launch(json!({ "compactWindowTokens": 10_000_000 })),
                launch(json!({ "idempotencyKey": "\u{1f600}".repeat(200) })),
                launch(json!({ "compactWindowTokens": 300_000.0 })),
                launch(json!({ "compactWindowTokens": 99_999 })),
                launch(json!({ "compactWindowTokens": 10_000_001 })),
                launch(json!({ "project": { "none": true } })),
                launch(json!({ "project": "" })),
                launch(json!({ "cwd": "" })),
                launch(json!({ "idempotencyKey": "" })),
                launch(json!({ "idempotencyKey": "\u{1f600}".repeat(201) })),
            ],
            [
                None,
                None,
                None,
                None,
                None,
                window.clone(),
                window,
                None,
                Some("project is a name".to_owned()),
                Some("cwd is a path".to_owned()),
                Some(KEY_RULE.to_owned()),
                Some(KEY_RULE.to_owned()),
            ]
        );
        assert!(refused::<LaunchAgentRequest>(&json!({
            "idempotencyKey": KEY, "harness": "vim", "cwd": "/"
        })));
        for field in ["project", "name", "compactWindowTokens"] {
            assert!(launch(json!({ field: null })).is_some(), "{field}: null");
        }
        assert_eq!(
            edge::<LaunchAgentRequest>(
                br#"{"idempotencyKey":"k","harness":"codex","cwd":"/","compactWindowTokens":3e5}"#
            )
            .map(|launch| launch.compact_window_tokens),
            Ok(Some(300_000))
        );
    }

    #[test]
    fn a_default_name_s_folder_and_project_are_held_as_a_launch_holds_them() {
        let asked = [
            json!({ "cwd": "~/r" }),
            json!({ "cwd": "/r", "project": "p" }),
            json!({ "cwd": "/r", "project": { "none": true } }),
            json!({ "cwd": "" }),
            json!({ "cwd": "/r", "project": "" }),
        ];
        let previewed = asked
            .iter()
            .map(|body| verdict::<DefaultAgentNameRequest>(body).err())
            .collect::<Vec<_>>();
        let launched = asked
            .iter()
            .map(|body| {
                let mut launch = json!({ "idempotencyKey": KEY, "harness": "codex" });
                launch
                    .as_object_mut()
                    .unwrap()
                    .extend(body.as_object().unwrap().clone());
                verdict::<LaunchAgentRequest>(&launch).err()
            })
            .collect::<Vec<_>>();
        assert_eq!(previewed, launched);
        assert_eq!(
            previewed,
            [
                None,
                None,
                None,
                Some("cwd is a path".to_owned()),
                Some("project is a name".to_owned()),
            ]
        );
        assert!(refused::<DefaultAgentNameRequest>(&json!({})));
        assert!(refused::<DefaultAgentNameRequest>(&json!({ "cwd": 1 })));
    }

    #[test]
    fn a_launch_in_no_project_is_asked_for_outright_and_never_by_a_null() {
        for project in [
            json!(null),
            json!({}),
            json!([true]),
            json!({ "none": false }),
            json!({ "none": null }),
        ] {
            let mut asked = json!({ "cwd": "/r", "project": project });
            assert!(refused::<DefaultAgentNameRequest>(&asked), "{project}");
            asked["idempotencyKey"] = json!(KEY);
            asked["harness"] = json!("codex");
            assert!(refused::<LaunchAgentRequest>(&asked), "{project}");
        }
    }

    #[test]
    fn a_rename_of_an_agent_holds_its_key_and_its_name_to_the_protocol() {
        let rename = |key: &str, name: &str| {
            verdict::<RenameAgentRequest>(&json!({ "idempotencyKey": key, "name": name })).err()
        };
        assert_eq!(
            [
                rename(KEY, "reviewer"),
                rename(&"\u{1f600}".repeat(200), "reviewer"),
                rename("", "reviewer"),
                rename(&"\u{1f600}".repeat(201), "reviewer"),
            ],
            [
                None,
                None,
                Some(KEY_RULE.to_owned()),
                Some(KEY_RULE.to_owned())
            ]
        );
        assert!(rename(KEY, "-x").is_some());
        assert!(refused::<RenameAgentRequest>(
            &json!({ "idempotencyKey": KEY })
        ));
    }

    /// Whether serde alone reads `body` as a `T`, and the edge's verdict on it.
    fn read_and_judged<T: DeserializeOwned + EdgeCheck>(body: &str) -> (bool, Result<(), String>) {
        (
            serde_json::from_str::<T>(body).is_ok(),
            edge::<T>(body.as_bytes())
                .map(drop)
                .map_err(|refused| refused.0),
        )
    }

    #[test]
    fn a_request_written_as_an_array_is_refused_by_serde_and_named_by_the_edge() {
        let refused = (false, Err(OBJECT_RULE.to_owned()));
        assert_eq!(
            read_and_judged::<CreateTaskRequest>(r#"["k","t","b"]"#),
            refused
        );
        assert_eq!(read_and_judged::<OpenShellRequest>(r#"["o"]"#), refused);
        assert_eq!(read_and_judged::<CloseShellRequest>(r#"["c",0]"#), refused);
        assert_eq!(
            read_and_judged::<RestartShellRequest>(r#"["r",0]"#),
            refused
        );
        assert_eq!(
            read_and_judged::<RenameShellRequest>(r#"["n","dev"]"#),
            refused
        );
        assert_eq!(read_and_judged::<DismissNoticeRequest>(r#"["k"]"#), refused);
        assert_eq!(read_and_judged::<PairRequest>(r#" ["c"]"#), refused);
        assert_eq!(
            read_and_judged::<LaunchAgentRequest>(r#"["k","claude-code","/"]"#),
            refused
        );
        assert_eq!(
            read_and_judged::<RenameAgentRequest>(r#"["k","reviewer"]"#),
            refused
        );
    }

    #[test]
    fn a_request_is_an_object_past_json_s_whitespace_and_no_other() {
        assert_eq!(
            read_and_judged::<DismissNoticeRequest>(" \t\n\r{\"idempotencyKey\":\"k\"}"),
            (true, Ok(()))
        );
        for other in [
            "\u{c}{}",
            "\u{a0}{}",
            "\u{3000}{}",
            "\u{feff}{}",
            "",
            "null",
            "\"{\"",
        ] {
            assert!(!is_object(other.as_bytes()), "{other:?}");
        }
    }

    #[test]
    fn a_dismissal_and_a_pairing_are_held_to_their_lengths() {
        assert!(!refused::<DismissNoticeRequest>(
            &json!({ "idempotencyKey": KEY })
        ));
        assert!(refused::<DismissNoticeRequest>(
            &json!({ "idempotencyKey": "" })
        ));
        for (key, taken) in [
            ("k".repeat(200), true),
            ("\u{1f600}".repeat(200), true),
            ("k".repeat(201), false),
            ("\u{1f600}".repeat(201), false),
        ] {
            let body = json!({ "idempotencyKey": key });
            assert_eq!(
                verdict::<DismissNoticeRequest>(&body).map_err(|rule| rule == KEY_RULE),
                if taken { Ok(body) } else { Err(true) },
                "{} code points",
                key.chars().count()
            );
        }
        let pair = |code: &str, name: &str| json!({ "code": code, "name": name });
        assert!(!refused::<PairRequest>(&pair(
            &"c".repeat(32),
            &"n".repeat(64)
        )));
        assert!(!refused::<PairRequest>(&pair(
            &"\u{1f600}".repeat(32),
            &"\u{1f600}".repeat(64)
        )));
        assert!(refused::<PairRequest>(&pair(&"c".repeat(33), "n")));
        assert!(refused::<PairRequest>(&pair(&"\u{1f600}".repeat(33), "n")));
        assert!(refused::<PairRequest>(&pair("c", &"n".repeat(65))));
        assert!(refused::<PairRequest>(
            &json!({ "code": "c", "name": null })
        ));
        assert!(!refused::<PairRequest>(&json!({ "code": "c" })));
    }

    #[test]
    fn a_shell_s_reports_are_held_to_their_bounds() {
        let token = "t".repeat(128);
        let report = |token: &str, at: u64| json!({ "token": token, "at": at, "command": null });
        assert!(!refused::<ShellReport>(&report(&token, MAX_SAFE_INTEGER)));
        assert!(refused::<ShellReport>(&report(
            &token,
            MAX_SAFE_INTEGER + 1
        )));
        assert!(refused::<ShellReport>(&report("", 0)));
        assert!(!refused::<ShellPrompt>(&json!({ "token": token })));
        assert!(refused::<ShellPrompt>(&json!({ "token": "t".repeat(129) })));
        let astral = "\u{1f600}".repeat(128);
        assert!(!refused::<ShellPrompt>(&json!({ "token": astral })));
        assert!(refused::<ShellPrompt>(&json!({ "token": astral + "t" })));
        assert!(!refused::<ShellDecline>(&json!({ "token": token })));
        assert!(refused::<ShellDecline>(&json!({ "token": "" })));
    }

    /// Whether any request the edge reads takes `body`.
    fn taken_by_any(body: &[u8]) -> bool {
        edge::<CreateTaskRequest>(body).is_ok()
            || edge::<OpenShellRequest>(body).is_ok()
            || edge::<CloseShellRequest>(body).is_ok()
            || edge::<RestartShellRequest>(body).is_ok()
            || edge::<RenameShellRequest>(body).is_ok()
            || edge::<DismissNoticeRequest>(body).is_ok()
            || edge::<PairRequest>(body).is_ok()
            || edge::<ShellReport>(body).is_ok()
            || edge::<ShellPrompt>(body).is_ok()
            || edge::<ShellDecline>(body).is_ok()
    }

    /// `taken`, written back out, is taken again as itself.
    fn settled<T>(taken: &T) -> bool
    where
        T: DeserializeOwned + EdgeCheck + serde::Serialize + PartialEq,
    {
        edge::<T>(&serde_json::to_vec(taken).unwrap()).is_ok_and(|again| again == *taken)
    }

    /// A body each request takes whole, but for the pairing, which holds a code typed in.
    const TAKEN: [&str; 4] = [
        r#"{"idempotencyKey":"k1","title":"  fix it ","brief":"b"}"#,
        r#"{"idempotencyKey":"k1","generation":2.0,"confirmedProgram":"vim"}"#,
        r#"{"idempotencyKey":"k1","name":" dev "}"#,
        r#"{"token":"t","command":"ls"}"#,
    ];

    /// A flat body's members as written, `"name":value`, each with its name. No value holds a
    /// comma, which the rebuilt body is checked against.
    fn members(body: &str) -> Vec<(String, String)> {
        let inner = body
            .strip_prefix('{')
            .and_then(|b| b.strip_suffix('}'))
            .unwrap();
        let members: Vec<(String, String)> = inner
            .split(',')
            .map(|member| {
                let named: serde_json::Map<String, Value> =
                    serde_json::from_str(&format!("{{{member}}}")).unwrap();
                (named.keys().next().unwrap().clone(), member.to_owned())
            })
            .collect();
        let written: Vec<&str> = members.iter().map(|(_, member)| member.as_str()).collect();
        assert_eq!(written.join(","), inner);
        members
    }

    /// The members `T`'s published schema requires.
    fn required<T: schemars::JsonSchema>() -> Vec<String> {
        let schema = serde_json::to_value(crate::schema::generator().into_root_schema_for::<T>());
        serde_json::from_value(schema.unwrap()["required"].clone()).unwrap()
    }

    /// Each cut of `body` after a member, closed as an object, is taken as a `T` exactly when
    /// every member `T`'s schema requires is still there.
    fn cuts_are_taken_exactly_when_each_required_member_is_kept<T>(body: &str)
    where
        T: DeserializeOwned + EdgeCheck + schemars::JsonSchema,
    {
        let members = members(body);
        let required = required::<T>();
        assert!(!required.is_empty(), "{body}");
        for kept in 0..=members.len() {
            let held = &members[..kept];
            let cut = format!(
                "{{{}}}",
                held.iter()
                    .map(|(_, m)| m.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            let whole = required
                .iter()
                .all(|name| held.iter().any(|(held, _)| held == name));
            assert_eq!(edge::<T>(cut.as_bytes()).is_ok(), whole, "{cut}");
        }
    }

    #[test]
    fn a_body_cut_after_a_member_is_taken_exactly_when_it_keeps_each_member_the_schema_requires() {
        cuts_are_taken_exactly_when_each_required_member_is_kept::<CreateTaskRequest>(TAKEN[0]);
        cuts_are_taken_exactly_when_each_required_member_is_kept::<CloseShellRequest>(TAKEN[1]);
        cuts_are_taken_exactly_when_each_required_member_is_kept::<RenameShellRequest>(TAKEN[2]);
        cuts_are_taken_exactly_when_each_required_member_is_kept::<ShellPrompt>(TAKEN[3]);
    }

    /// Text a name or a title might hold: anything, or what sits at their rules' edges.
    const EDGES: &str = "[ \\t\\x{feff}\\x{85}\\x{7}\\x{202e}\\x{200b}a-z\\x{1f600}]{0,210}";

    /// Short text, padded with what JavaScript trims and what it doesn't.
    const PADDED: &str =
        "[ \\t\\x{feff}\\x{85}]{0,3}[a-z\\x{1f600}\\x{200b}]{1,8}[ \\t\\x{feff}\\x{85}]{0,3}";

    proptest! {
        #[test]
        fn every_truncation_of_a_taken_request_is_refused(
            which in prop::sample::select(TAKEN.to_vec()),
            cut in any::<prop::sample::Index>(),
        ) {
            prop_assert!(taken_by_any(which.as_bytes()), "{}", which);
            let cut = cut.index(which.len());
            let cut = &which.as_bytes()[..cut];
            prop_assert!(!taken_by_any(cut), "{}", String::from_utf8_lossy(cut));
        }

        #[test]
        fn a_rename_takes_a_showable_name_of_1_to_80_code_points_and_gives_it_back_trimmed(
            name in prop_oneof![any::<String>(), EDGES, PADDED],
        ) {
            let body = json!({ "idempotencyKey": KEY, "name": name });
            let taken = edge::<RenameShellRequest>(body.to_string().as_bytes());
            let read = taken.as_ref().ok().and_then(|rename| rename.name.as_deref());
            let trimmed = trim(&name);
            let held = (1..=80).contains(&trimmed.chars().count()) && showable(trimmed);
            prop_assert_eq!(read, held.then_some(trimmed));
            prop_assert!(taken.as_ref().ok().is_none_or(settled));
        }

        #[test]
        fn a_task_takes_a_safe_title_of_1_to_200_code_points_and_gives_it_back_trimmed(
            title in prop_oneof![any::<String>(), EDGES, PADDED],
        ) {
            let body = json!({ "idempotencyKey": KEY, "title": title, "brief": "b" });
            let taken = edge::<CreateTaskRequest>(body.to_string().as_bytes());
            let read = taken.as_ref().ok().map(|task| task.title.as_str());
            let trimmed = trim(&title);
            let held = (1..=200).contains(&trimmed.chars().count()) && title_safe(trimmed);
            prop_assert_eq!(read, held.then_some(trimmed));
            prop_assert!(taken.as_ref().ok().is_none_or(settled));
        }

        #[test]
        fn a_close_takes_a_generation_up_to_the_largest_safe_integer_however_written(
            generation in prop_oneof![
                any::<u64>(),
                (MAX_SAFE_INTEGER - 2)..=(MAX_SAFE_INTEGER + 2),
            ],
            written in prop::sample::select(vec!["", ".0", "e0"]),
        ) {
            let number = format!("{generation}{written}");
            let body = format!(r#"{{"idempotencyKey":"{KEY}","generation":{number}}}"#);
            let taken = edge::<CloseShellRequest>(body.as_bytes());
            let read = taken.as_ref().ok().map(|close| close.generation);
            prop_assert_eq!(read, (generation <= MAX_SAFE_INTEGER).then_some(generation));
            prop_assert!(taken.as_ref().ok().is_none_or(settled));
        }

        #[test]
        fn a_dismissal_takes_a_key_of_1_to_200_code_points(
            key in prop_oneof![
                any::<String>(),
                "[a\\x{1f600}]{0,210}",
            ],
        ) {
            let body = json!({ "idempotencyKey": key });
            let taken = edge::<DismissNoticeRequest>(body.to_string().as_bytes());
            let points = key.chars().count();
            prop_assert_eq!(taken.is_ok(), (1..=200).contains(&points), "{} code points", points);
            prop_assert!(taken.as_ref().ok().is_none_or(settled));
        }
    }

    #[test]
    fn this_computer_is_named_by_1_to_64_characters_that_show_or_by_none() {
        let named = |body: serde_json::Value| {
            let read = edge::<NameComputerRequest>(body.to_string().as_bytes());
            read.ok().map(|request| request.name)
        };
        let called = |name: &str| named(serde_json::json!({ "name": name })).flatten();
        let longest = "m".repeat(COMPUTER_NAME_MAX);
        for (given, is) in [
            (" Work PC ", "Work PC"),
            ("办公室", "办公室"),
            (&longest, &longest),
        ] {
            assert_eq!(called(given).as_deref(), Some(is), "{given}");
        }
        for refused in [
            "",
            "  ",
            "a\nb",
            "a\u{202e}b",
            "a\u{200b}b",
            &format!("{longest}m"),
        ] {
            assert_eq!(called(refused), None, "{refused:?}");
        }
        let none = [serde_json::json!({ "name": null }), serde_json::json!({})].map(named);
        assert_eq!(none, [Some(None), None]);
    }

    #[test]
    fn a_computer_is_connected_by_what_ssh_takes_and_a_name_a_command_can_hold() {
        let asks = |ssh: &str, name: &str| {
            let body = serde_json::json!({ "ssh": ssh, "name": name }).to_string();
            let connects = edge::<ConnectComputerRequest>(body.as_bytes()).is_ok();
            let changes = edge::<ChangeComputerRequest>(body.as_bytes()).is_ok();
            assert_eq!(connects, changes, "{body}");
            connects
        };
        let longest = "m".repeat(COMPUTER_NAME_MAX);
        for name in ["Work Mac", "办公室 2", &longest] {
            assert!(asks("me@mac", name), "{name}");
        }
        for name in ["", "办公室", "--", &format!("{longest}m")] {
            assert!(!asks("me@mac", name), "{name}");
        }
        for ssh in ["", "my mac", "-oProxyCommand=x"] {
            assert!(!asks(ssh, "mac"), "{ssh}");
        }
    }
}
