//! The API's messages as JSON Schema, which `cargo xtask schema` writes the TypeScript protocol
//! from.

use std::borrow::Cow;
use std::marker::PhantomData;

use schemars::generate::SchemaSettings;
use schemars::transform::{Transform, transform_subschemas};
use schemars::{JsonSchema, Schema, SchemaGenerator};

use crate::agents::{
    AgentCommandResponse, CallerResponse, CloseAgentRequest, ConnectLauncherRequest,
    DefaultAgentNameRequest, DefaultAgentNameResponse, HarnessModelsResponse, LaunchAgentRequest,
    LaunchAgentResponse, LauncherConnection, LaunchersResponse, PastSessionsResponse,
    PinAgentRequest, RelaunchAgentRequest, RemoteSessionsResponse, RenameAgentRequest,
    RespawnAgentRequest, RestartAgentRequest, SignalAgentRequest, StateSnapshot,
};
use crate::approver::{SwitchApproverRequest, SwitchApproverResponse, TryApproverResponse};
use crate::changes::AgentChangesResponse;
use crate::computers::{
    ChangeComputerRequest, ComputersResponse, ConnectComputerRequest, NameComputerRequest,
};
use crate::daemon::{
    AppFind, AppInstall, AppStart, ApplyConfigResponse, DoctorResponse, EnvRefreshRequest,
    EnvRefreshResponse, ErrorResponse, HealthResponse, ReloadConfigResponse, StopResponse,
};
use crate::events::typed::{TypedEventFrame, TypedRecordedEvent};
use crate::events::{ClientEventFrame, EventFrame, EventStreamQuery};
use crate::folders::FolderFiles;
use crate::keys::KeysResponse;
use crate::mail::{
    AgentMessagesResponse, AnswerAttentionRequest, AnswerAttentionResponse,
    DismissAttentionRequest, DismissAttentionResponse, HookAck, HookReply, HookRequest,
    ObservedTextResponse, ReplyAttentionRequest, ReplyAttentionResponse, ResendAttentionRequest,
    ResendAttentionResponse, SendMessageRequest, SendMessageResponse, WaitMessagesRequest,
    WaitMessagesResponse,
};
use crate::notices::{
    ChallengeResponse, DevicesResponse, DismissNoticeRequest, DismissNoticeResponse,
    FileTicketResponse, PairRequest, PairResponse, PairingCodeResponse, PassResponse,
    RevokeDeviceResponse,
};
use crate::plugins::{ConfirmPluginRequest, PluginOffer};
use crate::presets::{AgentColor, AgentIcon, PresetsResponse, StartTextsResponse};
use crate::programs::{ConfirmProgramRequest, ProgramOffer};
use crate::remote::{ComputerPassRequest, RemoteLine};
use crate::shells::{
    CloseShellRequest, OpenShellRequest, RenameShellRequest, RestartShellRequest,
    ShellCommandResponse, ShellDecline, ShellPrompt, ShellReport, UnlinkShellRequest,
};
use crate::stream::{StreamClientFrame, StreamServerFrame};
use crate::tasks::{
    AddTaskNoteRequest, CreateTaskRequest, CreateTaskResponse, EscalateRequest, EscalateResponse,
    FinishTaskRequest, TaskCommandResponse, TaskDetail,
};
use crate::terminals::TerminalScreen;
use crate::theme::{ChooseColoursRequest, ChooseThemeRequest, PageLookRequest, ThemeResponse};
use crate::time::TIMESTAMP_PATTERN;
use crate::told::AgentToldResponse;
use crate::updates::{
    CloseUpdateRequest, CloseUpdateResponse, SwitchLookRequest, SwitchLookResponse,
};
use crate::views::{
    AgentArgs, AgentListArgs, AgentListView, AgentNamesArgs, AgentNamesView, AgentPage,
    ComputersArgs, ComputersView, ConfigArgs, ConfigView, KeysArgs, KeysView, NeedsYouArgs,
    NeedsYouView, PluginsArgs, PluginsView, ProgramsArgs, ProgramsView, RecentFoldersArgs,
    RecentFoldersView, ReopenNeedRequest, ReopenNeedResponse, ShellArgs, ShellListArgs,
    ShellListView, ShellPage, ThemeArgs, ThemeView, UpdatesArgs, UpdatesView, ViewClientFrame,
    ViewResponse, ViewServerFrame,
};
use crate::waits::{WaitRequest, WaitResponse};
use crate::worktrees::{
    RemoveWorktreeRequest, RemoveWorktreeResponse, WorktreesResponse, WorktreesRoot,
};

/// A generator of the protocol's dialect: JSON Schema 2020-12, each named type under `$defs`, each
/// integer's range stated.
pub fn generator() -> SchemaGenerator {
    SchemaSettings::draft2020_12()
        .with_transform(IntegerRanges)
        .into_generator()
}

/// The largest integer a JavaScript number holds exactly, 2^53 - 1: `Number.MAX_SAFE_INTEGER`.
pub const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// The range each integer format holds, as the protocol states it: schemars states it for some
/// formats only, and zod reads no format. A JavaScript peer reads a JSON number as a double, so a
/// 64-bit integer is one a double holds exactly, as zod's `.int()` says. A bound the type states
/// is kept. This bounds the schema only: serde reads what the Rust type holds.
#[derive(Debug, Clone)]
struct IntegerRanges;

const INTEGER_RANGES: [(&str, i64, i64); 8] = [
    ("int8", i8::MIN as i64, i8::MAX as i64),
    ("int16", i16::MIN as i64, i16::MAX as i64),
    ("int32", i32::MIN as i64, i32::MAX as i64),
    ("int64", -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER),
    ("uint8", 0, u8::MAX as i64),
    ("uint16", 0, u16::MAX as i64),
    ("uint32", 0, u32::MAX as i64),
    ("uint64", 0, MAX_SAFE_INTEGER),
];

impl Transform for IntegerRanges {
    fn transform(&mut self, schema: &mut Schema) {
        let format = schema.get("format").and_then(serde_json::Value::as_str);
        let range = INTEGER_RANGES
            .iter()
            .find(|(name, ..)| Some(*name) == format)
            .map(|(_, low, high)| (*low, *high));
        if let (Some((low, high)), Some(object)) = (range, schema.as_object_mut()) {
            object.entry("minimum").or_insert(low.into());
            object.entry("maximum").or_insert(high.into());
        }
        transform_subschemas(self, schema);
    }
}

/// Adds every message of the API to `generator`'s definitions, with each type it names, and gives
/// each message's name there, in order.
///
/// # Errors
///
/// A message whose schema is written in place rather than named, so it has no name to give.
pub fn add_messages(generator: &mut SchemaGenerator) -> Result<Vec<String>, String> {
    let messages = [
        generator.subschema_for::<AgentCommandResponse>(),
        generator.subschema_for::<AgentMessagesResponse>(),
        generator.subschema_for::<ObservedTextResponse>(),
        generator.subschema_for::<CallerResponse>(),
        generator.subschema_for::<ComputersResponse>(),
        generator.subschema_for::<CloseAgentRequest>(),
        generator.subschema_for::<CloseShellRequest>(),
        generator.subschema_for::<AnswerAttentionRequest>(),
        generator.subschema_for::<AnswerAttentionResponse>(),
        generator.subschema_for::<DismissAttentionRequest>(),
        generator.subschema_for::<DismissAttentionResponse>(),
        generator.subschema_for::<DismissNoticeRequest>(),
        generator.subschema_for::<DismissNoticeResponse>(),
        generator.subschema_for::<ReopenNeedRequest>(),
        generator.subschema_for::<ReopenNeedResponse>(),
        generator.subschema_for::<EscalateRequest>(),
        generator.subschema_for::<EscalateResponse>(),
        generator.subschema_for::<EventFrame>(),
        generator.subschema_for::<ClientEventFrame>(),
        generator.subschema_for::<EventStreamQuery>(),
        generator.subschema_for::<TypedEventFrame>(),
        generator.subschema_for::<TypedRecordedEvent>(),
        generator.subschema_for::<HookAck>(),
        generator.subschema_for::<HookReply>(),
        generator.subschema_for::<HookRequest>(),
        generator.subschema_for::<KeysResponse>(),
        generator.subschema_for::<DefaultAgentNameRequest>(),
        generator.subschema_for::<DefaultAgentNameResponse>(),
        generator.subschema_for::<LaunchAgentRequest>(),
        generator.subschema_for::<LaunchAgentResponse>(),
        generator.subschema_for::<PastSessionsResponse>(),
        generator.subschema_for::<HarnessModelsResponse>(),
        generator.subschema_for::<LaunchersResponse>(),
        generator.subschema_for::<RemoteSessionsResponse>(),
        generator.subschema_for::<ConnectLauncherRequest>(),
        generator.subschema_for::<LauncherConnection>(),
        generator.subschema_for::<OpenShellRequest>(),
        generator.subschema_for::<RelaunchAgentRequest>(),
        generator.subschema_for::<PinAgentRequest>(),
        generator.subschema_for::<RenameAgentRequest>(),
        generator.subschema_for::<ReplyAttentionRequest>(),
        generator.subschema_for::<ReplyAttentionResponse>(),
        generator.subschema_for::<ResendAttentionRequest>(),
        generator.subschema_for::<ResendAttentionResponse>(),
        generator.subschema_for::<RenameShellRequest>(),
        generator.subschema_for::<RestartShellRequest>(),
        generator.subschema_for::<RespawnAgentRequest>(),
        generator.subschema_for::<RestartAgentRequest>(),
        generator.subschema_for::<PresetsResponse>(),
        generator.subschema_for::<StartTextsResponse>(),
        generator.subschema_for::<SendMessageRequest>(),
        generator.subschema_for::<SendMessageResponse>(),
        generator.subschema_for::<ShellCommandResponse>(),
        generator.subschema_for::<ShellDecline>(),
        generator.subschema_for::<ShellPrompt>(),
        generator.subschema_for::<ShellReport>(),
        generator.subschema_for::<SignalAgentRequest>(),
        generator.subschema_for::<TerminalScreen>(),
        generator.subschema_for::<StateSnapshot>(),
        generator.subschema_for::<StreamClientFrame>(),
        generator.subschema_for::<StreamServerFrame>(),
        generator.subschema_for::<FolderFiles>(),
        generator.subschema_for::<AgentChangesResponse>(),
        generator.subschema_for::<AgentToldResponse>(),
        generator.subschema_for::<WorktreesResponse>(),
        generator.subschema_for::<WorktreesRoot>(),
        generator.subschema_for::<RemoveWorktreeRequest>(),
        generator.subschema_for::<RemoveWorktreeResponse>(),
        generator.subschema_for::<UnlinkShellRequest>(),
        generator.subschema_for::<WaitMessagesRequest>(),
        generator.subschema_for::<WaitMessagesResponse>(),
        generator.subschema_for::<WaitRequest>(),
        generator.subschema_for::<WaitResponse>(),
    ];
    let settings = settings_messages(generator);
    let daemon = daemon_messages(generator);
    let devices = device_messages(generator);
    let theme = theme_messages(generator);
    let tasks = task_messages(generator);
    let views = view_messages(generator);
    add_definitions(generator);
    let all = [
        messages.as_slice(),
        settings.as_slice(),
        daemon.as_slice(),
        devices.as_slice(),
        theme.as_slice(),
        tasks.as_slice(),
        views.as_slice(),
    ];
    names(&all.concat())
}

/// Adds the messages of what the human alone decides in Settings: which programs and plugins may run,
/// which computers are connected to, what this one is called, and whether a newer Bazhen is looked
/// for.
fn settings_messages(generator: &mut SchemaGenerator) -> [Schema; 14] {
    [
        generator.subschema_for::<ConfirmProgramRequest>(),
        generator.subschema_for::<ConnectComputerRequest>(),
        generator.subschema_for::<ChangeComputerRequest>(),
        generator.subschema_for::<NameComputerRequest>(),
        generator.subschema_for::<SwitchApproverRequest>(),
        generator.subschema_for::<SwitchApproverResponse>(),
        generator.subschema_for::<SwitchLookRequest>(),
        generator.subschema_for::<SwitchLookResponse>(),
        generator.subschema_for::<CloseUpdateRequest>(),
        generator.subschema_for::<CloseUpdateResponse>(),
        generator.subschema_for::<ProgramOffer>(),
        generator.subschema_for::<ConfirmPluginRequest>(),
        generator.subschema_for::<PluginOffer>(),
        generator.subschema_for::<TryApproverResponse>(),
    ]
}

/// Adds the daemon's own messages: its start, its state, its settings and its errors.
fn daemon_messages(generator: &mut SchemaGenerator) -> [Schema; 11] {
    [
        generator.subschema_for::<AppStart>(),
        generator.subschema_for::<AppFind>(),
        generator.subschema_for::<AppInstall>(),
        generator.subschema_for::<DoctorResponse>(),
        generator.subschema_for::<EnvRefreshRequest>(),
        generator.subschema_for::<EnvRefreshResponse>(),
        generator.subschema_for::<ErrorResponse>(),
        generator.subschema_for::<HealthResponse>(),
        generator.subschema_for::<ApplyConfigResponse>(),
        generator.subschema_for::<ReloadConfigResponse>(),
        generator.subschema_for::<StopResponse>(),
    ]
}

/// Adds the devices' messages: how one is paired, proves itself and is revoked.
fn device_messages(generator: &mut SchemaGenerator) -> [Schema; 10] {
    [
        generator.subschema_for::<DevicesResponse>(),
        generator.subschema_for::<PairRequest>(),
        generator.subschema_for::<ChallengeResponse>(),
        generator.subschema_for::<PassResponse>(),
        generator.subschema_for::<ComputerPassRequest>(),
        generator.subschema_for::<RemoteLine>(),
        generator.subschema_for::<FileTicketResponse>(),
        generator.subschema_for::<PairResponse>(),
        generator.subschema_for::<PairingCodeResponse>(),
        generator.subschema_for::<RevokeDeviceResponse>(),
    ]
}

/// Adds the theme's messages.
fn theme_messages(generator: &mut SchemaGenerator) -> [Schema; 4] {
    [
        generator.subschema_for::<ChooseThemeRequest>(),
        generator.subschema_for::<ChooseColoursRequest>(),
        generator.subschema_for::<PageLookRequest>(),
        generator.subschema_for::<ThemeResponse>(),
    ]
}

/// Adds the tasks' messages.
fn task_messages(generator: &mut SchemaGenerator) -> [Schema; 6] {
    [
        generator.subschema_for::<AddTaskNoteRequest>(),
        generator.subschema_for::<CreateTaskRequest>(),
        generator.subschema_for::<CreateTaskResponse>(),
        generator.subschema_for::<FinishTaskRequest>(),
        generator.subschema_for::<TaskCommandResponse>(),
        generator.subschema_for::<TaskDetail>(),
    ]
}

/// Adds the views' messages: each view's args and body, and the frames that carry them.
fn view_messages(generator: &mut SchemaGenerator) -> [Schema; 31] {
    [
        generator.subschema_for::<AgentArgs>(),
        generator.subschema_for::<AgentPage>(),
        generator.subschema_for::<AgentListArgs>(),
        generator.subschema_for::<AgentListView>(),
        generator.subschema_for::<AgentNamesArgs>(),
        generator.subschema_for::<AgentNamesView>(),
        generator.subschema_for::<KeysArgs>(),
        generator.subschema_for::<KeysView>(),
        generator.subschema_for::<ConfigArgs>(),
        generator.subschema_for::<ConfigView>(),
        generator.subschema_for::<ComputersArgs>(),
        generator.subschema_for::<ComputersView>(),
        generator.subschema_for::<PluginsArgs>(),
        generator.subschema_for::<PluginsView>(),
        generator.subschema_for::<ProgramsArgs>(),
        generator.subschema_for::<ProgramsView>(),
        generator.subschema_for::<RecentFoldersArgs>(),
        generator.subschema_for::<RecentFoldersView>(),
        generator.subschema_for::<ShellArgs>(),
        generator.subschema_for::<ShellPage>(),
        generator.subschema_for::<ThemeArgs>(),
        generator.subschema_for::<ThemeView>(),
        generator.subschema_for::<UpdatesArgs>(),
        generator.subschema_for::<UpdatesView>(),
        generator.subschema_for::<ShellListArgs>(),
        generator.subschema_for::<ShellListView>(),
        generator.subschema_for::<NeedsYouArgs>(),
        generator.subschema_for::<NeedsYouView>(),
        generator.subschema_for::<ViewClientFrame>(),
        generator.subschema_for::<ViewResponse>(),
        generator.subschema_for::<ViewServerFrame>(),
    ]
}

/// The name of the definition each of `schemas` refers to, as `subschema_for` gives a named type,
/// or the first that refers to none.
fn names(schemas: &[Schema]) -> Result<Vec<String>, String> {
    schemas
        .iter()
        .map(|schema| {
            schema
                .get("$ref")
                .and_then(serde_json::Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
                .map(str::to_owned)
                .ok_or_else(|| format!("a message whose schema isn't named: {}", schema.as_value()))
        })
        .collect()
}

/// Adds the definitions the protocol names that no message holds: what a client checks with.
fn add_definitions(generator: &mut SchemaGenerator) {
    generator.subschema_for::<AgentColor>();
    generator.subschema_for::<AgentIcon>();
    generator.subschema_for::<CompactWindowTokens>();
    generator.subschema_for::<NoticeAction>();
    generator.subschema_for::<ShellCommandLine>();
    generator.subschema_for::<TaskBrief>();
    generator.subschema_for::<TaskTitle>();
}

/// The schema of a field that must be there and may be null, as `Option::deserialize` reads an
/// `Option`: schemars leaves out of `required` only a field whose type is an `Option`, which this
/// isn't, so it stays in.
#[derive(Debug)]
pub struct Required<T>(PhantomData<T>);

impl<T: JsonSchema> JsonSchema for Required<T> {
    fn inline_schema() -> bool {
        Option::<T>::inline_schema()
    }

    fn schema_name() -> Cow<'static, str> {
        Option::<T>::schema_name()
    }

    fn schema_id() -> Cow<'static, str> {
        Option::<T>::schema_id()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        Option::<T>::json_schema(generator)
    }
}

/// A title a request gives a task: trimmed, 1 to 200 long, and fit for a line of mail.
#[derive(Debug)]
pub struct NewTaskTitle;

impl JsonSchema for NewTaskTitle {
    fn schema_name() -> Cow<'static, str> {
        "NewTaskTitle".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-transform": "trim",
            "minLength": 1,
            "maxLength": 200,
            "x-bazhen-check": "newTaskTitle",
        })
    }
}

/// A task's title as a task holds it: trimmed and 1 to 200 long. A request's is [`NewTaskTitle`].
#[derive(Debug)]
pub struct TaskTitle;

impl JsonSchema for TaskTitle {
    fn schema_name() -> Cow<'static, str> {
        "TaskTitle".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-transform": "trim",
            "minLength": 1,
            "maxLength": crate::text::TASK_TITLE_MAX_CHARS,
        })
    }
}

/// A brief a request gives a task: 1 to 20 000 long, and fit for a note, as it is mailed to whoever
/// is given the task.
#[derive(Debug)]
pub struct NewTaskBrief;

impl JsonSchema for NewTaskBrief {
    fn schema_name() -> Cow<'static, str> {
        "NewTaskBrief".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": crate::text::TASK_BRIEF_MAX_CHARS,
            "x-bazhen-check": "briefText",
        })
    }
}

/// Why the human denied an approval, in words for the agent: 1 to 2 000 long, not all blank, and
/// fit for a message.
#[derive(Debug)]
pub struct DenialReason;

impl JsonSchema for DenialReason {
    fn schema_name() -> Cow<'static, str> {
        "DenialReason".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": crate::edge::DENIAL_REASON_MAX_CHARS,
            "x-bazhen-check": "denialReason",
        })
    }
}

/// A task's brief as a task holds it: 1 to 20 000 long. A request's is [`NewTaskBrief`].
#[derive(Debug)]
pub struct TaskBrief;

impl JsonSchema for TaskBrief {
    fn schema_name() -> Cow<'static, str> {
        "TaskBrief".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": crate::text::TASK_BRIEF_MAX_CHARS,
        })
    }
}

/// Tokens of context a harness is given before it compacts: 100 000 to 10 000 000.
#[derive(Debug)]
pub struct CompactWindowTokens;

impl JsonSchema for CompactWindowTokens {
    fn schema_name() -> Cow<'static, str> {
        "CompactWindowTokens".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "integer",
            "format": "uint32",
            "minimum": *crate::agents::COMPACT_WINDOW_TOKENS.start(),
            "maximum": *crate::agents::COMPACT_WINDOW_TOKENS.end(),
        })
    }
}

/// An action a notice offers, as this version names them. A notice's `actions` are strings, so a
/// client of another version reads them.
#[derive(Debug)]
pub struct NoticeAction;

impl JsonSchema for NoticeAction {
    fn schema_name() -> Cow<'static, str> {
        "NoticeAction".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "string", "enum": ["dismiss"] })
    }
}

/// A line kept to type back into a shell's replacement without Enter, as
/// [`shell_command_line`](crate::shells::shell_command_line) keeps it: no leading space, control,
/// bidirectional override or character that draws as nothing, and at most
/// [`COMMAND_LINE_MAX_BYTES`](crate::shells::COMMAND_LINE_MAX_BYTES) of UTF-8.
#[derive(Debug)]
pub struct ShellCommandLine;

impl JsonSchema for ShellCommandLine {
    fn schema_name() -> Cow<'static, str> {
        "ShellCommandLine".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "x-bazhen-check": [
                "commandLineInHistory",
                "commandLineShowable",
                "commandLineVisible",
                "commandLineBytes",
            ],
        })
    }
}

/// A name a person gives a shell: trimmed, 1 to 80 long, with no control character or
/// bidirectional override.
#[derive(Debug)]
pub struct ShellName;

impl JsonSchema for ShellName {
    fn schema_name() -> Cow<'static, str> {
        "ShellName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-transform": "trim",
            "minLength": 1,
            "maxLength": crate::shells::SHELL_NAME_MAX_CHARS,
            "x-bazhen-check": "shellName",
        })
    }
}

/// A name a person gives this computer: trimmed, 1 to 64 long, and with nothing in it that doesn't
/// show.
#[derive(Debug)]
pub struct OwnComputerName;

impl JsonSchema for OwnComputerName {
    fn schema_name() -> Cow<'static, str> {
        "OwnComputerName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-transform": "trim",
            "minLength": 1,
            "maxLength": crate::daemon::COMPUTER_NAME_MAX,
            "x-bazhen-check": "ownComputerName",
        })
    }
}

/// The versions a holder speaks, as the holder protocol's `HolderVersions` bounds them: 1 to 16,
/// each well formed and at most 32 bytes of UTF-8.
#[derive(Debug)]
pub struct HolderVersionList;

impl JsonSchema for HolderVersionList {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "HolderVersionList".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "array",
            "items": { "type": "string", "x-bazhen-check": ["wellFormed", "utf8AtMost32Bytes"] },
            "minItems": 1,
            "maxItems": 16,
        })
    }
}

/// A line a shell reports running, as the report bounds it.
#[derive(Debug)]
pub struct ReportedLine;

impl JsonSchema for ReportedLine {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "ReportedLine".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "maxLength": crate::shells::REPORTED_LINE_MAX_CHARS,
        })
    }
}

/// A terminal's screen as text: well formed, with no control but the newline ending each row.
#[derive(Debug)]
pub struct ScreenText;

impl JsonSchema for ScreenText {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "ScreenText".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-check": ["wellFormed", "screenText"],
        })
    }
}

/// `true`, the one value a flag that can only be set takes.
#[derive(Debug)]
pub struct OnlyTrue;

impl JsonSchema for OnlyTrue {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "OnlyTrue".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "boolean", "const": true })
    }
}

/// What a task note says: trimmed, not empty, and within its UTF-8 budget and fit for a note,
/// which `checks.ts` holds it to.
#[derive(Debug)]
pub struct TaskNoteText;

impl JsonSchema for TaskNoteText {
    fn schema_name() -> Cow<'static, str> {
        "TaskNoteText".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "x-bazhen-transform": "trim",
            "minLength": 1,
            "x-bazhen-check": ["taskNoteBytes", "noteText"],
        })
    }
}

/// What the one who finishes a task says of it: a message's length, and fit for a note.
#[derive(Debug)]
pub struct FinishNoteText;

impl JsonSchema for FinishNoteText {
    fn schema_name() -> Cow<'static, str> {
        "FinishNoteText".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "maxLength": 20_000,
            "x-bazhen-check": "noteText",
        })
    }
}

/// A message's body: 1 to 20000 long, and fit for a note, as it is mailed to an agent.
#[derive(Debug)]
pub struct MessageBody;

impl JsonSchema for MessageBody {
    fn schema_name() -> Cow<'static, str> {
        "MessageBody".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": 20_000,
            "x-bazhen-check": "messageText",
        })
    }
}

/// An agent's labels: each value by its key, both a [`crate::names::LabelWord`].
#[derive(Debug)]
pub struct Labels;

impl JsonSchema for Labels {
    fn schema_name() -> Cow<'static, str> {
        "Labels".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let word = <crate::names::LabelWord as JsonSchema>::json_schema(generator);
        schemars::json_schema!({
            "type": "object",
            "propertyNames": word,
            "additionalProperties": word,
        })
    }
}

/// The key a request is made once by: 1 to 200 long, not starting with `layer:`, which only a
/// layer's keys do.
#[derive(Debug)]
pub struct IdempotencyKey;

/// [`IdempotencyKey`]'s start: any but `layer:`.
pub const KEY_PATTERN: &str = "^(?!layer:)";

impl JsonSchema for IdempotencyKey {
    fn schema_name() -> Cow<'static, str> {
        "IdempotencyKey".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": 200,
            "pattern": KEY_PATTERN,
            "x-bazhen-message": crate::edge::KEY_RULE,
        })
    }
}

/// An instant: [`TIMESTAMP_PATTERN`].
#[derive(Debug)]
pub struct Timestamp;

impl JsonSchema for Timestamp {
    fn schema_name() -> Cow<'static, str> {
        "Timestamp".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "string", "pattern": TIMESTAMP_PATTERN })
    }
}

/// An event's place in the log: from 1, and within what JavaScript reads exactly.
#[derive(Debug)]
pub struct EventId;

impl JsonSchema for EventId {
    fn schema_name() -> Cow<'static, str> {
        "EventId".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({ "type": "integer", "minimum": 1, "maximum": MAX_SAFE_INTEGER })
    }
}

/// A string enum of `variants` as serde writes each, in their order: a derive groups the
/// variants a doc comment describes apart from the rest, which loses the order zod's `.options`
/// keeps.
pub(crate) fn in_order<T: serde::Serialize>(variants: &[T]) -> Schema {
    let names: Vec<serde_json::Value> = variants
        .iter()
        .map(|v| serde_json::to_value(v).unwrap_or_default())
        .collect();
    schemars::json_schema!({ "type": "string", "enum": names })
}

/// What the edge gives back of a request it took, or the rule it broke.
fn given<T: serde::Serialize>(
    taken: Result<T, crate::edge::Refused>,
) -> Result<serde_json::Value, String> {
    serde_json::to_value(taken.map_err(|refused| refused.0)?).map_err(|err| err.to_string())
}

/// The edge's verdict on `body` as the message the schema `name` names, or none where the
/// daemon's edge doesn't read that message.
pub fn verdict(name: &str, body: &[u8]) -> Option<Result<serde_json::Value, String>> {
    use crate::edge::edge;
    Some(match name {
        "AddTaskNoteRequest" => given(edge::<AddTaskNoteRequest>(body)),
        "AnswerAttentionRequest" => given(edge::<AnswerAttentionRequest>(body)),
        "EnvRefreshRequest" => given(edge::<EnvRefreshRequest>(body)),
        "CloseAgentRequest" => given(edge::<CloseAgentRequest>(body)),
        "LaunchAgentRequest" => given(edge::<LaunchAgentRequest>(body)),
        "DefaultAgentNameRequest" => given(edge::<DefaultAgentNameRequest>(body)),
        "CloseShellRequest" => given(edge::<CloseShellRequest>(body)),
        "CreateTaskRequest" => given(edge::<CreateTaskRequest>(body)),
        "DismissAttentionRequest" => given(edge::<DismissAttentionRequest>(body)),
        "ConfirmPluginRequest" => given(edge::<ConfirmPluginRequest>(body)),
        "ConfirmProgramRequest" => given(edge::<ConfirmProgramRequest>(body)),
        "ConnectLauncherRequest" => given(edge::<ConnectLauncherRequest>(body)),
        "ConnectComputerRequest" => given(edge::<ConnectComputerRequest>(body)),
        "ChangeComputerRequest" => given(edge::<ChangeComputerRequest>(body)),
        "NameComputerRequest" => given(edge::<NameComputerRequest>(body)),
        "SwitchApproverRequest" => given(edge::<SwitchApproverRequest>(body)),
        "SwitchLookRequest" => given(edge::<SwitchLookRequest>(body)),
        "CloseUpdateRequest" => given(edge::<CloseUpdateRequest>(body)),
        "DismissNoticeRequest" => given(edge::<DismissNoticeRequest>(body)),
        "ReopenNeedRequest" => given(edge::<ReopenNeedRequest>(body)),
        "EscalateRequest" => given(edge::<EscalateRequest>(body)),
        "FinishTaskRequest" => given(edge::<FinishTaskRequest>(body)),
        "OpenShellRequest" => given(edge::<OpenShellRequest>(body)),
        "PairRequest" => given(edge::<PairRequest>(body)),
        "ComputerPassRequest" => given(edge::<ComputerPassRequest>(body)),
        "RelaunchAgentRequest" => given(edge::<RelaunchAgentRequest>(body)),
        "PinAgentRequest" => given(edge::<PinAgentRequest>(body)),
        "RenameAgentRequest" => given(edge::<RenameAgentRequest>(body)),
        "RemoveWorktreeRequest" => given(edge::<RemoveWorktreeRequest>(body)),
        "RenameShellRequest" => given(edge::<RenameShellRequest>(body)),
        "ReplyAttentionRequest" => given(edge::<ReplyAttentionRequest>(body)),
        "ResendAttentionRequest" => given(edge::<ResendAttentionRequest>(body)),
        "RespawnAgentRequest" => given(edge::<RespawnAgentRequest>(body)),
        "RestartAgentRequest" => given(edge::<RestartAgentRequest>(body)),
        "RestartShellRequest" => given(edge::<RestartShellRequest>(body)),
        "SendMessageRequest" => given(edge::<SendMessageRequest>(body)),
        "ShellDecline" => given(edge::<ShellDecline>(body)),
        "ShellPrompt" => given(edge::<ShellPrompt>(body)),
        "ShellReport" => given(edge::<ShellReport>(body)),
        "SignalAgentRequest" => given(edge::<SignalAgentRequest>(body)),
        "ChooseThemeRequest" => given(edge::<ChooseThemeRequest>(body)),
        "ChooseColoursRequest" => given(edge::<ChooseColoursRequest>(body)),
        "PageLookRequest" => given(edge::<PageLookRequest>(body)),
        "UnlinkShellRequest" => given(edge::<UnlinkShellRequest>(body)),
        "WaitMessagesRequest" => given(edge::<WaitMessagesRequest>(body)),
        "WaitRequest" => given(edge::<WaitRequest>(body)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use schemars::json_schema;

    use super::*;

    #[test]
    fn names_each_message_and_fails_on_one_written_in_place() {
        let named = [
            json_schema!({ "$ref": "#/$defs/One" }),
            json_schema!({ "$ref": "#/$defs/Two" }),
        ];
        assert_eq!(names(&named), Ok(vec!["One".to_owned(), "Two".to_owned()]));
        let in_place = [
            json_schema!({ "$ref": "#/$defs/One" }),
            json_schema!({ "type": "string" }),
        ];
        assert_eq!(
            names(&in_place),
            Err(r#"a message whose schema isn't named: {"type":"string"}"#.to_owned())
        );
        let mut generator = generator();
        let messages = add_messages(&mut generator);
        assert!(
            messages
                .as_ref()
                .is_ok_and(|m| m.contains(&"EventFrame".to_owned())),
            "{messages:?}"
        );
    }

    #[test]
    fn lists_the_core_waits_alone_and_refuses_the_corpus_s_other_tag_as_the_edge_reads_it() {
        let schema = schemars::schema_for!(WaitRequest).to_value();
        let branches = schema
            .pointer("/$defs/WaitCondition/oneOf")
            .and_then(|b| b.as_array());
        let tags: Option<Vec<&str>> = branches.map(|branches| {
            branches
                .iter()
                .filter_map(|b| b.pointer("/properties/on/const")?.as_str())
                .collect()
        });
        let other = r#"{ "condition": { "on": "zz-unplanted" }, "timeoutMs": 0 }"#;
        assert_eq!(
            (
                tags,
                verdict("WaitRequest", other.as_bytes()).map(|v| v.is_err())
            ),
            (Some(crate::waits::SCHEMA_WAITS.to_vec()), Some(true))
        );
    }

    /// A schema whole but for what a root and a type's doc comment give it: its dialect, its name
    /// and its description, which differ between two types that describe one list.
    fn bounds(schema: Schema) -> serde_json::Value {
        let mut value = schema.to_value();
        if let Some(object) = value.as_object_mut() {
            object.remove("$schema");
            object.remove("title");
            object.remove("description");
        }
        value
    }

    #[test]
    fn holds_the_version_list_to_the_holder_protocols_version_bounds() {
        let holder = bounds(schemars::schema_for!(bazhen_holder_proto::body::Versions));
        assert_eq!(bounds(schemars::schema_for!(HolderVersionList)), holder);
        let restart = schemars::schema_for!(crate::events::TerminalNeedsRestart).to_value();
        let field = restart.pointer("/properties/protocol").cloned();
        let field = field.and_then(|f| Schema::try_from(f).ok());
        assert_eq!(field.map(bounds), Some(holder));
    }
}
