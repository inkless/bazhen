//! Prints what the Rust protocol makes of each API message's examples, as `{ "<file>": "<text>" }`,
//! for `cargo xtask schema` to write into `packages/protocol/fixtures/api/`: each example as it
//! arrives on the wire, and what this crate reads it as and writes back (defaults filled in,
//! unknown fields dropped), with `checks.json`, this crate's verdict on each input a client checks
//! before it asks the daemon.
//!
//! The inputs are `api_inputs/`, beside this file, written by hand and never generated: one file a
//! message, a list of `{ "name", "wire" }`, and `checks.json`, each check's inputs. A wire value is
//! copied as it is written there, so a lone surrogate's escape, which no Rust string holds, stays
//! one; it is read as U+FFFD, as the CLI reads one. A message's examples must hold every place of
//! its schema: each property present, each optional one absent, each nullable one null, each enum
//! value and each tagged branch, which `cargo xtask schema` checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use bazhen_protocol::agents::{
    AgentCommandResponse, CallerResponse, CloseAgentRequest, ConnectLauncherRequest,
    DefaultAgentNameRequest, DefaultAgentNameResponse, HarnessId, HarnessModelsResponse,
    LaunchAgentRequest, LaunchAgentResponse, LauncherConnection, LaunchersResponse,
    PastSessionsResponse, PinAgentRequest, RelaunchAgentRequest, RemoteSessionsResponse,
    RenameAgentRequest, RespawnAgentRequest, RestartAgentRequest, SignalAgentRequest,
    StateSnapshot,
};
use bazhen_protocol::approver::{
    SwitchApproverRequest, SwitchApproverResponse, TryApproverResponse,
};
use bazhen_protocol::changes::AgentChangesResponse;
use bazhen_protocol::computers::{
    ChangeComputerRequest, ComputersResponse, ConnectComputerRequest, NameComputerRequest,
};
use bazhen_protocol::daemon::{
    AppFind, AppInstall, AppStart, ApplyConfigResponse, DaemonStarted, DoctorResponse,
    EnvRefreshRequest, EnvRefreshResponse, ErrorResponse, Fits, HealthResponse,
    ReloadConfigResponse, StopResponse,
};
use bazhen_protocol::detach_keys::DetachKeys;
use bazhen_protocol::edge::{EdgeCheck, edge};
use bazhen_protocol::events::{
    ClientEventFrame, Event, EventFrame, EventStreamQuery, sent_kinds, typed,
};
use bazhen_protocol::folders::FolderFiles;
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::input::{has_keystrokes, without_replies};
use bazhen_protocol::keys::KeysResponse;
use bazhen_protocol::mail::{
    AgentMessagesResponse, AnswerAttentionRequest, AnswerAttentionResponse,
    DismissAttentionRequest, DismissAttentionResponse, HOOK_PROTOCOL_VERSION, HOOK_REPLY_MAX_BYTES,
    HOOK_REPLY_TYPE, HookAck, HookReply, HookRequest, MESSAGE_WAIT_MAX_MS, MailboxState,
    ObservedTextResponse, OfferToken, ProtocolVersion, ReplyAttentionRequest,
    ReplyAttentionResponse, ResendAttentionRequest, ResendAttentionResponse, SendMessageRequest,
    SendMessageResponse, WaitMessagesRequest, WaitMessagesResponse,
};
use bazhen_protocol::names::{
    AGENT_NAME_MAX, AgentName, AgentRef, Effort, ModelName, PastSessionId, Preset,
};
use bazhen_protocol::notices::{
    ChallengeResponse, DEVICE_NAME_MAX, DevicesResponse, DismissNoticeRequest,
    DismissNoticeResponse, FileTicketResponse, PAIRING_ALPHABET, PAIRING_CODE_LENGTH, PairRequest,
    PairResponse, PairingCodeResponse, PassResponse, RevokeDeviceResponse,
};
use bazhen_protocol::plugins::{ConfirmPluginRequest, PluginOffer};
use bazhen_protocol::presets::{PresetsResponse, StartTextsResponse};
use bazhen_protocol::remote::{ComputerPassRequest, RemoteLine};
use bazhen_protocol::shells::{
    CloseShellRequest, OpenShellRequest, RenameShellRequest, RestartShellRequest,
    ShellCommandResponse, ShellDecline, ShellPrompt, ShellReport, UnlinkShellRequest,
};
use bazhen_protocol::skills::{SkillResponse, SkillsResponse};
use bazhen_protocol::stream::{STREAM_FRAME_MAX_BYTES, StreamClientFrame, StreamServerFrame};
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, CreateTaskRequest, CreateTaskResponse, EscalateRequest, EscalateResponse,
    FinishTaskRequest, TaskCommandResponse, TaskDetail,
};
use bazhen_protocol::terminals::TerminalScreen;
use bazhen_protocol::text::{
    TASK_NOTE_MAX_BYTES, is_origin, is_plain_remote, quote_note, task_note_text,
};
use bazhen_protocol::theme::{
    ChooseColoursRequest, ChooseThemeRequest, PageLookRequest, ThemeResponse,
};
use bazhen_protocol::time::timestamp_ms;
use bazhen_protocol::told::AgentToldResponse;
use bazhen_protocol::updates::{
    CloseUpdateRequest, CloseUpdateResponse, RestartResponse, SwitchLookRequest, SwitchLookResponse,
};
use bazhen_protocol::views::{
    AgentArgs, AgentListArgs, AgentListView, AgentNamesArgs, AgentNamesView, AgentPage,
    ComputersArgs, ComputersView, ConfigArgs, ConfigView, KeysArgs, KeysView, NeedsYouArgs,
    NeedsYouView, PluginsArgs, PluginsView, RecentFoldersArgs, RecentFoldersView,
    ReopenNeedRequest, ReopenNeedResponse, ShellArgs, ShellListArgs, ShellListView, ShellPage,
    ThemeArgs, ThemeView, UpdatesArgs, UpdatesView, ViewClientFrame, ViewResponse, ViewServerFrame,
};
use bazhen_protocol::waits::{AgentCondition, ShellCondition, WaitRequest, WaitResponse};
use bazhen_protocol::wire;
use bazhen_protocol::worktrees::{
    RemoveWorktreeRequest, RemoveWorktreeResponse, WorktreesResponse, WorktreesRoot,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;

/// What the protocol makes of an example, as a fixture records it, its numbers as JavaScript
/// writes them.
type Read = fn(&Value) -> Result<String, String>;

/// One message: its name, and how this crate reads it.
struct Message {
    name: &'static str,
    read: Read,
}

const fn message(name: &'static str, read: Read) -> Message {
    Message { name, read }
}

/// Every message the fixtures hold, read as `crates/bazhen-protocol/tests/fixtures.rs` reads it:
/// a request the daemon's edge reads, as the edge takes it.
const MESSAGES: &[Message] = &[
    message("AddTaskNoteRequest", read::<AddTaskNoteRequest>),
    message("AgentCommandResponse", read::<AgentCommandResponse>),
    message("AgentMessagesResponse", read::<AgentMessagesResponse>),
    message("AnswerAttentionRequest", at_edge::<AnswerAttentionRequest>),
    message("AnswerAttentionResponse", read::<AnswerAttentionResponse>),
    message("CallerResponse", read::<CallerResponse>),
    message("ClientEventFrame", read::<ClientEventFrame>),
    message("CloseAgentRequest", read::<CloseAgentRequest>),
    message("CloseShellRequest", at_edge::<CloseShellRequest>),
    message("CreateTaskRequest", at_edge::<CreateTaskRequest>),
    message("CreateTaskResponse", read::<CreateTaskResponse>),
    message("DevicesResponse", read::<DevicesResponse>),
    message(
        "DismissAttentionRequest",
        at_edge::<DismissAttentionRequest>,
    ),
    message("DismissAttentionResponse", read::<DismissAttentionResponse>),
    message("ConfirmPluginRequest", at_edge::<ConfirmPluginRequest>),
    message("PluginOffer", read::<PluginOffer>),
    message("ConnectComputerRequest", at_edge::<ConnectComputerRequest>),
    message("ChangeComputerRequest", at_edge::<ChangeComputerRequest>),
    message("NameComputerRequest", at_edge::<NameComputerRequest>),
    message("SwitchApproverRequest", at_edge::<SwitchApproverRequest>),
    message("SwitchApproverResponse", read::<SwitchApproverResponse>),
    message("SwitchLookRequest", at_edge::<SwitchLookRequest>),
    message("SwitchLookResponse", read::<SwitchLookResponse>),
    message("CloseUpdateRequest", at_edge::<CloseUpdateRequest>),
    message("CloseUpdateResponse", read::<CloseUpdateResponse>),
    message("RestartResponse", read::<RestartResponse>),
    message("DismissNoticeRequest", at_edge::<DismissNoticeRequest>),
    message("TryApproverResponse", read::<TryApproverResponse>),
    message("DismissNoticeResponse", read::<DismissNoticeResponse>),
    message("DoctorResponse", read::<DoctorResponse>),
    message("EnvRefreshRequest", at_edge::<EnvRefreshRequest>),
    message("EnvRefreshResponse", read::<EnvRefreshResponse>),
    message("AppStart", read::<AppStart>),
    message("AppFind", read::<AppFind>),
    message("AppInstall", read::<AppInstall>),
    message("ErrorResponse", read::<ErrorResponse>),
    message("EscalateRequest", read::<EscalateRequest>),
    message("EscalateResponse", read::<EscalateResponse>),
    message("Event", read_event),
    message("EventEnvelopeFrame", read::<EventFrame>),
    message("EventFrame", read_frame),
    message("EventStreamQuery", read::<EventStreamQuery>),
    message("FinishTaskRequest", read::<FinishTaskRequest>),
    message("HealthResponse", read::<HealthResponse>),
    message("HookAck", read::<HookAck>),
    message("HookReply", read::<HookReply>),
    message("HookRequest", read::<HookRequest>),
    message("KeysResponse", read::<KeysResponse>),
    message(
        "DefaultAgentNameRequest",
        at_edge::<DefaultAgentNameRequest>,
    ),
    message("DefaultAgentNameResponse", read::<DefaultAgentNameResponse>),
    message("LaunchAgentRequest", read::<LaunchAgentRequest>),
    message("LaunchAgentResponse", read::<LaunchAgentResponse>),
    message("PastSessionsResponse", read::<PastSessionsResponse>),
    message("HarnessModelsResponse", read::<HarnessModelsResponse>),
    message("LaunchersResponse", read::<LaunchersResponse>),
    message("RemoteSessionsResponse", read::<RemoteSessionsResponse>),
    message("ConnectLauncherRequest", at_edge::<ConnectLauncherRequest>),
    message("LauncherConnection", read::<LauncherConnection>),
    message("ObservedTextResponse", read::<ObservedTextResponse>),
    message("OpenShellRequest", at_edge::<OpenShellRequest>),
    message("PairRequest", at_edge::<PairRequest>),
    message("ChallengeResponse", read::<ChallengeResponse>),
    message("PassResponse", read::<PassResponse>),
    message("ComputerPassRequest", at_edge::<ComputerPassRequest>),
    message("RemoteLine", read::<RemoteLine>),
    message("FileTicketResponse", read::<FileTicketResponse>),
    message("PairResponse", read::<PairResponse>),
    message("PairingCodeResponse", read::<PairingCodeResponse>),
    message("PinAgentRequest", read::<PinAgentRequest>),
    message("RecordedEvent", read_recorded),
    message("RelaunchAgentRequest", read::<RelaunchAgentRequest>),
    message("ReopenNeedRequest", at_edge::<ReopenNeedRequest>),
    message("ReopenNeedResponse", read::<ReopenNeedResponse>),
    message("RenameAgentRequest", read::<RenameAgentRequest>),
    message("RenameShellRequest", at_edge::<RenameShellRequest>),
    message("ReplyAttentionRequest", at_edge::<ReplyAttentionRequest>),
    message("ReplyAttentionResponse", read::<ReplyAttentionResponse>),
    message("ResendAttentionRequest", at_edge::<ResendAttentionRequest>),
    message("ResendAttentionResponse", read::<ResendAttentionResponse>),
    message("RespawnAgentRequest", read::<RespawnAgentRequest>),
    message("RestartAgentRequest", at_edge::<RestartAgentRequest>),
    message("RestartShellRequest", at_edge::<RestartShellRequest>),
    message("RevokeDeviceResponse", read::<RevokeDeviceResponse>),
    message("PresetsResponse", read::<PresetsResponse>),
    message("StartTextsResponse", read::<StartTextsResponse>),
    message("SkillsResponse", read::<SkillsResponse>),
    message("SkillResponse", read::<SkillResponse>),
    message("SendMessageRequest", read::<SendMessageRequest>),
    message("SendMessageResponse", read::<SendMessageResponse>),
    message("ShellCommandResponse", read::<ShellCommandResponse>),
    message("ShellDecline", at_edge::<ShellDecline>),
    message("ShellPrompt", at_edge::<ShellPrompt>),
    message("ShellReport", at_edge::<ShellReport>),
    message("SignalAgentRequest", read::<SignalAgentRequest>),
    message("StateSnapshot", read::<StateSnapshot>),
    message("ApplyConfigResponse", read::<ApplyConfigResponse>),
    message("ReloadConfigResponse", read::<ReloadConfigResponse>),
    message("DaemonStarted", read::<DaemonStarted>),
    message("Fits", read::<Fits>),
    message("StopResponse", read::<StopResponse>),
    message("StreamClientFrame", read::<StreamClientFrame>),
    message("StreamServerFrame", read::<StreamServerFrame>),
    message("TaskCommandResponse", read::<TaskCommandResponse>),
    message("TaskDetail", read::<TaskDetail>),
    message("FolderFiles", read::<FolderFiles>),
    message("AgentChangesResponse", read::<AgentChangesResponse>),
    message("AgentToldResponse", read::<AgentToldResponse>),
    message("WorktreesResponse", read::<WorktreesResponse>),
    message("WorktreesRoot", read::<WorktreesRoot>),
    message("RemoveWorktreeRequest", at_edge::<RemoveWorktreeRequest>),
    message("RemoveWorktreeResponse", read::<RemoveWorktreeResponse>),
    message("TerminalScreen", read::<TerminalScreen>),
    message("ChooseThemeRequest", at_edge::<ChooseThemeRequest>),
    message("ChooseColoursRequest", at_edge::<ChooseColoursRequest>),
    message("PageLookRequest", at_edge::<PageLookRequest>),
    message("ThemeResponse", read::<ThemeResponse>),
    message("UnlinkShellRequest", at_edge::<UnlinkShellRequest>),
    message("AgentArgs", read::<AgentArgs>),
    message("AgentPage", read::<AgentPage>),
    message("AgentListArgs", read::<AgentListArgs>),
    message("AgentListView", read::<AgentListView>),
    message("AgentNamesArgs", read::<AgentNamesArgs>),
    message("AgentNamesView", read::<AgentNamesView>),
    message("KeysArgs", read::<KeysArgs>),
    message("KeysView", read::<KeysView>),
    message("ThemeArgs", read::<ThemeArgs>),
    message("ThemeView", read::<ThemeView>),
    message("UpdatesArgs", read::<UpdatesArgs>),
    message("UpdatesView", read::<UpdatesView>),
    message("ComputersResponse", read::<ComputersResponse>),
    message("ConfigArgs", read::<ConfigArgs>),
    message("ConfigView", read::<ConfigView>),
    message("ComputersArgs", read::<ComputersArgs>),
    message("ComputersView", read::<ComputersView>),
    message("PluginsArgs", read::<PluginsArgs>),
    message("PluginsView", read::<PluginsView>),
    message("RecentFoldersArgs", read::<RecentFoldersArgs>),
    message("RecentFoldersView", read::<RecentFoldersView>),
    message("ShellArgs", read::<ShellArgs>),
    message("ShellPage", read::<ShellPage>),
    message("ShellListArgs", read::<ShellListArgs>),
    message("ShellListView", read::<ShellListView>),
    message("NeedsYouArgs", read::<NeedsYouArgs>),
    message("NeedsYouView", read::<NeedsYouView>),
    message("ViewClientFrame", read::<ViewClientFrame>),
    message("ViewResponse", read::<ViewResponse>),
    message("ViewServerFrame", read::<ViewServerFrame>),
    message("WaitMessagesRequest", at_edge::<WaitMessagesRequest>),
    message("WaitMessagesResponse", read::<WaitMessagesResponse>),
    message("WaitRequest", at_edge::<WaitRequest>),
    message("WaitResponse", read::<WaitResponse>),
];

/// Writes numbers as JavaScript does, so a whole `f64` is `12`, not `12.0`; the rest as serde's
/// compact form.
struct JsNumbers;

impl serde_json::ser::Formatter for JsNumbers {
    fn write_f64<W: ?Sized + Write>(&mut self, writer: &mut W, value: f64) -> io::Result<()> {
        writer.write_all(ryu_js::Buffer::new().format_finite(value).as_bytes())
    }
}

fn parsed<T: Serialize>(decoded: &T) -> Result<String, String> {
    let mut recorded = Vec::new();
    decoded
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut recorded,
            JsNumbers,
        ))
        .map_err(|e| e.to_string())?;
    String::from_utf8(recorded).map_err(|e| e.to_string())
}

fn read<T: DeserializeOwned + Serialize>(wire: &Value) -> Result<String, String> {
    parsed(&serde_json::from_value::<T>(wire.clone()).map_err(|e| e.to_string())?)
}

/// A request as the daemon's edge takes it, which gives it back as the protocol parses it.
fn at_edge<T: DeserializeOwned + Serialize + EdgeCheck>(wire: &Value) -> Result<String, String> {
    parsed(&edge::<T>(wire.to_string().as_bytes()).map_err(|refused| refused.to_string())?)
}

/// The event types whose payload the stream cuts to the keys a client is sent, each with whether
/// it sends every key the type requires, so that what it sends still reads as the type.
static CUT: LazyLock<Vec<(&'static str, bool)>> = LazyLock::new(|| {
    let mut generator = bazhen_protocol::schema::generator();
    sent_kinds()
        .filter_map(|kind| {
            let payload = typed::payload(kind, &mut generator)?;
            let sent = typed::streamed(kind, &payload)?;
            Some((kind.name, sent.get("required") == payload.get("required")))
        })
        .collect()
});

/// An event as a client reads it off the stream: a payload its type sends whole read through its
/// Rust type, and one it cuts left with only the keys it sends.
fn read_event(wire: &Value) -> Result<String, String> {
    let event: Event = serde_json::from_value(wire.clone()).map_err(|e| e.to_string())?;
    parsed(&typed_event(event)?)
}

/// A frame as a client of this build reads it off the stream: its event, if it holds one, read as
/// [`read_event`] reads one.
fn read_frame(wire: &Value) -> Result<String, String> {
    match serde_json::from_value(wire.clone()).map_err(|e| e.to_string())? {
        EventFrame::Event { event } => parsed(&EventFrame::Event {
            event: typed_event(event)?,
        }),
        reset @ EventFrame::Reset { .. } => parsed(&reset),
    }
}

/// `event` with its payload read through its type's Rust payload, unless the stream leaves out a
/// key that requires, then cut to the keys the stream sends.
fn typed_event(mut event: Event) -> Result<Event, String> {
    let cut = CUT.iter().find(|(name, _)| *name == event.kind);
    if cut.is_none_or(|(_, whole)| *whole)
        && let Some(read) = typed::read(&event.kind, event.payload.clone())
    {
        event.payload = read.map_err(|e| format!("{}: {e}", event.kind))?;
    }
    if cut.is_some()
        && let Some(kind) = sent_kinds().find(|kind| kind.name == event.kind)
        && let Some(payload) = event.payload.as_object_mut()
    {
        payload.retain(|key, _| kind.streamed.contains(&key.as_str()));
    }
    Ok(event)
}

/// An event's type and its payload as the store records it, the payload read whole through its
/// type's Rust payload.
fn read_recorded(wire: &Value) -> Result<String, String> {
    #[derive(Serialize)]
    struct Recorded<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
        payload: Value,
    }
    let kind = wire.get("type").and_then(Value::as_str).ok_or("no type")?;
    let payload = wire.get("payload").cloned().ok_or("no payload")?;
    let read = typed::read(kind, payload).ok_or(format!("{kind}: no payload type"))?;
    parsed(&Recorded {
        kind,
        payload: read?,
    })
}

/// One example of a message, as `api_inputs/` holds it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
    wire: Box<RawValue>,
}

fn inputs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/api_inputs")
}

fn read_input(file: &str) -> Result<String, String> {
    fs::read_to_string(inputs().join(file)).map_err(|e| format!("api_inputs/{file}: {e}"))
}

/// `json`, which is JSON, laid out as `JSON.stringify(value, null, 2)` lays it out, each string
/// and number as it is written, so a lone surrogate's escape stays as it is.
fn pretty(json: &str) -> String {
    fn newline(out: &mut String, depth: usize) {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    }
    let mut out = String::with_capacity(json.len() * 2);
    let mut depth = 0usize;
    let mut chars = json.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' => {
                while chars.next_if(char::is_ascii_whitespace).is_some() {}
                out.push(c);
                let close = if c == '{' { '}' } else { ']' };
                if chars.next_if_eq(&close).is_some() {
                    out.push(close);
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_ascii_whitespace() => {}
            c => out.push(c),
        }
    }
    out.push('\n');
    out
}

fn quoted(text: &str) -> Result<String, String> {
    serde_json::to_string(text).map_err(|e| e.to_string())
}

/// The fixture file of `message`: each example, with what the protocol makes of it.
fn fixture(message: &Message) -> Result<String, String> {
    let file = format!("{}.json", message.name);
    let examples: Vec<Input> =
        serde_json::from_str(&read_input(&file)?).map_err(|e| format!("api_inputs/{file}: {e}"))?;
    if examples.is_empty() {
        return Err(format!("api_inputs/{file} holds no example"));
    }
    let mut names = BTreeSet::new();
    let mut written = Vec::new();
    for Input { name, wire } in examples {
        if !names.insert(name.clone()) {
            return Err(format!("{}: two examples are named {name}", message.name));
        }
        let value: Value = wire::from_slice(wire.get().as_bytes())
            .map_err(|e| format!("{}, {name}: {e}", message.name))?;
        let parsed =
            (message.read)(&value).map_err(|e| format!("{}, {name}: {e}", message.name))?;
        written.push(format!(
            r#"{{"name":{},"wire":{},"parsed":{}}}"#,
            quoted(&name)?,
            wire.get(),
            parsed,
        ));
    }
    Ok(pretty(&format!("[{}]", written.join(","))))
}

/// A check's verdict on one input: the value the protocol takes it as, or why it refuses it,
/// where this crate says why.
#[derive(Serialize)]
struct Verdict {
    input: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

fn verdict<T, E: ToString>(
    input: &str,
    read: Result<T, E>,
    shown: impl Fn(T) -> String,
) -> Verdict {
    let (value, message) = match read {
        Ok(taken) => (Some(shown(taken)), None),
        Err(refused) => (None, Some(refused.to_string())),
    };
    Verdict {
        input: input.to_owned(),
        ok: value.is_some(),
        value,
        message,
    }
}

/// A verdict on a check this crate answers only yes or no to.
fn taken<T>(input: &str, read: Option<T>, shown: impl Fn(T) -> String) -> Verdict {
    let value = read.map(shown);
    Verdict {
        input: input.to_owned(),
        ok: value.is_some(),
        value,
        message: None,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Constants {
    message_wait_max_ms: u64,
    task_note_max_bytes: usize,
    agent_name_max: usize,
    stream_frame_max_bytes: usize,
    pairing_alphabet: &'static str,
    pairing_code_length: usize,
    device_name_max: usize,
    hook_protocol_version: &'static str,
    hook_reply_type: &'static str,
    hook_reply_max_bytes: usize,
    settled: Vec<&'static str>,
    harnesses: Vec<&'static str>,
    agent_conditions: Vec<&'static str>,
    shell_conditions: Vec<&'static str>,
}

fn constants() -> Constants {
    let mailbox = [
        MailboxState::Queued,
        MailboxState::Offered,
        MailboxState::Emitted,
        MailboxState::Seen,
        MailboxState::QueuedInCodex,
        MailboxState::Delivered,
        MailboxState::Undeliverable,
    ];
    let mut settled: Vec<&str> = mailbox
        .iter()
        .filter(|s| s.settled())
        .map(|s| s.as_str())
        .collect();
    settled.sort_unstable();
    Constants {
        message_wait_max_ms: MESSAGE_WAIT_MAX_MS,
        task_note_max_bytes: TASK_NOTE_MAX_BYTES,
        agent_name_max: AGENT_NAME_MAX,
        stream_frame_max_bytes: STREAM_FRAME_MAX_BYTES,
        pairing_alphabet: PAIRING_ALPHABET,
        pairing_code_length: PAIRING_CODE_LENGTH,
        device_name_max: DEVICE_NAME_MAX,
        hook_protocol_version: HOOK_PROTOCOL_VERSION,
        hook_reply_type: HOOK_REPLY_TYPE,
        hook_reply_max_bytes: HOOK_REPLY_MAX_BYTES,
        settled,
        harnesses: HarnessId::ALL.iter().map(|h| h.as_str()).collect(),
        agent_conditions: AgentCondition::ALL.iter().map(|c| c.as_str()).collect(),
        shell_conditions: ShellCondition::ALL.iter().map(|c| c.as_str()).collect(),
    }
}

/// A view's input as the TypeScript reads it: one byte per character.
fn latin1(text: &str) -> Result<Vec<u8>, String> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).map_err(|_| format!("{c:?} isn't one byte")))
        .collect()
}

fn json(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// A time's verdict: whether the protocol takes it, and the milliseconds JavaScript reads it as.
#[derive(Serialize)]
struct Time<'a> {
    input: &'a str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<i64>,
}

/// What a view's input holds, and what is kept of it once the terminal's replies are taken out.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View<'a> {
    input: &'a str,
    keystrokes: bool,
    without_replies: String,
}

/// This crate's verdict on one input of a check, as JSON.
type Check = fn(&str) -> Result<String, String>;

/// Each check `checks.json` holds, in its order, with its verdict.
const CHECKS: &[(&str, Check)] = &[
    ("agentName", |input| {
        json(&verdict(input, AgentName::parse(input), |n| {
            n.as_str().to_owned()
        }))
    }),
    ("agentRef", |input| {
        json(&verdict(input, AgentRef::parse(input), |r| {
            r.as_str().to_owned()
        }))
    }),
    ("taskId", |input| {
        json(&taken(input, TaskId::parse(input), |id| {
            id.as_str().to_owned()
        }))
    }),
    ("preset", |input| {
        json(&taken(input, Preset::parse(input), |r| {
            r.as_str().to_owned()
        }))
    }),
    ("modelName", |input| {
        json(&taken(input, ModelName::parse(input), |m| {
            m.as_str().to_owned()
        }))
    }),
    ("effort", |input| {
        json(&taken(input, Effort::parse(input), |e| {
            e.as_str().to_owned()
        }))
    }),
    ("pastSessionId", |input| {
        json(&taken(input, PastSessionId::parse(input), |id| {
            id.as_str().to_owned()
        }))
    }),
    ("offerToken", |input| {
        json(&taken(input, OfferToken::parse(input), |t| {
            t.as_str().to_owned()
        }))
    }),
    ("protocolVersion", |input| {
        json(&taken(input, ProtocolVersion::parse(input), |v| {
            v.as_str().to_owned()
        }))
    }),
    ("taskNoteText", |input| {
        json(&verdict(input, task_note_text(input), |text| text))
    }),
    ("plainRemote", |input| {
        json(&serde_json::json!({ "input": input, "plain": is_plain_remote(input) }))
    }),
    ("origin", |input| {
        json(&serde_json::json!({ "input": input, "origin": is_origin(input) }))
    }),
    ("datetime", |input| {
        let ms = timestamp_ms(input);
        json(&Time {
            input,
            ok: ms.is_some(),
            ms,
        })
    }),
    ("quoteNote", |input| {
        json(&serde_json::json!({ "input": input, "quoted": quote_note(input) }))
    }),
    ("keystrokes", |input| {
        let bytes = latin1(input)?;
        json(&View {
            input,
            keystrokes: has_keystrokes(&bytes),
            without_replies: without_replies(&bytes)
                .into_iter()
                .map(char::from)
                .collect(),
        })
    }),
    ("detachKeys", |input| {
        json(&verdict(input, DetachKeys::parse(input), |k| k.to_string()))
    }),
];

/// `checks.json`: the protocol's constants, and each check's verdict on each of its inputs.
fn checks() -> Result<String, String> {
    let mut inputs: BTreeMap<String, Vec<String>> =
        serde_json::from_str(&read_input("checks.json")?)
            .map_err(|e| format!("api_inputs/checks.json: {e}"))?;
    let mut sections = vec![format!(r#""constants":{}"#, json(&constants())?)];
    for (check, judge) in CHECKS {
        let cases = inputs
            .remove(*check)
            .filter(|cases| !cases.is_empty())
            .ok_or(format!("api_inputs/checks.json has no inputs for {check}"))?;
        let judged = cases
            .iter()
            .map(|input| judge(input))
            .collect::<Result<Vec<_>, _>>()?;
        sections.push(format!("{}:[{}]", quoted(check)?, judged.join(",")));
    }
    if let Some(check) = inputs.keys().next() {
        return Err(format!(
            "api_inputs/checks.json names a check this crate doesn't make: {check}"
        ));
    }
    Ok(pretty(&format!("{{{}}}", sections.join(","))))
}

/// The files of `fixtures/api/`, by name: one a message, and the checks. Every file of inputs is
/// a message's here, or the checks'.
fn files() -> Result<BTreeMap<String, String>, String> {
    let given: BTreeSet<String> = fs::read_dir(inputs())
        .map_err(|e| format!("api_inputs/: {e}"))?
        .map(|entry| {
            entry
                .map_err(|e| e.to_string())?
                .file_name()
                .into_string()
                .map_err(|name| format!("{} isn't UTF-8", name.display()))
        })
        .collect::<Result<_, _>>()?;
    let mut files = BTreeMap::from([("checks.json".to_owned(), checks()?)]);
    for message in MESSAGES {
        files.insert(format!("{}.json", message.name), fixture(message)?);
    }
    let named: BTreeSet<String> = files.keys().cloned().collect();
    if let Some(stray) = given.difference(&named).next() {
        return Err(format!(
            "api_inputs/{stray} is no message this crate reads: add it to MESSAGES"
        ));
    }
    Ok(files)
}

fn main() -> ExitCode {
    let written = files()
        .and_then(|files| serde_json::to_string(&files).map_err(|e| e.to_string()))
        .and_then(|text| {
            io::stdout()
                .lock()
                .write_all((text + "\n").as_bytes())
                .map_err(|e| e.to_string())
        });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "emit_api_fixtures: {error}");
            ExitCode::FAILURE
        }
    }
}
