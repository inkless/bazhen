#![no_main]

use bazhen_protocol::agents::{
    CloseAgentRequest, ConnectLauncherRequest, DefaultAgentNameRequest, LaunchAgentRequest,
    PinAgentRequest, RelaunchAgentRequest, RenameAgentRequest, RespawnAgentRequest,
    RestartAgentRequest, SignalAgentRequest,
};
use bazhen_protocol::approver::SwitchApproverRequest;
use bazhen_protocol::away::MailLine;
use bazhen_protocol::computers::{
    ChangeComputerRequest, ConnectComputerRequest, NameComputerRequest,
};
use bazhen_protocol::daemon::EnvRefreshRequest;
use bazhen_protocol::edge::{
    EdgeCheck, MAX_SAFE_INTEGER, edge, hook_refusal_logged, is_object, object,
};
use bazhen_protocol::mail::{
    AnswerAttentionRequest, DismissAttentionRequest, HookAck, HookRequest, ReplyAttentionRequest,
    ResendAttentionRequest, SendMessageRequest, WaitMessagesRequest,
};
use bazhen_protocol::notices::{DismissNoticeRequest, PairRequest};
use bazhen_protocol::plugins::ConfirmPluginRequest;
use bazhen_protocol::programs::ConfirmProgramRequest;
use bazhen_protocol::remote::ComputerPassRequest;
use bazhen_protocol::shells::{
    CloseShellRequest, OpenShellRequest, RenameShellRequest, RestartShellRequest, ShellDecline,
    ShellPrompt, ShellReport, UnlinkShellRequest,
};
use bazhen_protocol::tasks::{
    AddTaskNoteRequest, CreateTaskRequest, EscalateRequest, FinishTaskRequest,
};
use bazhen_protocol::theme::{ChooseColoursRequest, ChooseThemeRequest, PageLookRequest};
use bazhen_protocol::updates::{CloseUpdateRequest, SwitchLookRequest};
use bazhen_protocol::views::ReopenNeedRequest;
use bazhen_protocol::waits::{
    LAYER_WAIT_MAX_BYTES, LAYER_WAIT_MAX_DEPTH, LAYER_WAIT_MAX_FIELDS, WaitCondition, WaitRequest,
};
use bazhen_protocol::worktrees::RemoveWorktreeRequest;
use libfuzzer_sys::fuzz_target;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// A request the edge takes, written back out, is taken again as itself. This holds the edge to
/// its own reading, not to zod's: the planted corpus holds it to zod's.
fn settled<T: DeserializeOwned + Serialize + EdgeCheck + PartialEq + std::fmt::Debug>(body: &[u8]) {
    if let Ok(taken) = edge::<T>(body) {
        let written = serde_json::to_vec(&taken).unwrap();
        let again = edge::<T>(&written).unwrap();
        assert!(again == taken, "{again:?} != {taken:?}");
    }
}

/// How deep `value` nests arrays and objects, a scalar none.
fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(fields) => 1 + fields.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// A layer's wait the edge takes holds no more fields, nesting or bytes than its bounds let in.
fn bounded(body: &[u8]) {
    if let Ok(WaitRequest {
        condition: WaitCondition::Layer(wait),
        ..
    }) = edge::<WaitRequest>(body)
    {
        let fields = wait.fields();
        assert!(
            fields.len() <= LAYER_WAIT_MAX_FIELDS,
            "{} fields",
            fields.len()
        );
        assert!(fields.values().all(|v| depth(v) <= LAYER_WAIT_MAX_DEPTH));
        assert!(serde_json::to_vec(fields).unwrap().len() <= LAYER_WAIT_MAX_BYTES);
    }
}

/// A JSON value read as `bazhen_json` reads one, each key only a key.
struct Plain;

impl<'de> serde::Deserialize<'de> for Plain {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        bazhen_json::value(d).map(|_| Plain)
    }
}

/// Whatever JSON `body` is, the edge calls it an object exactly when it is one, and reads exactly
/// those.
fn objects_alone(body: &[u8]) {
    let read = bazhen_json::from_slice(body).ok();
    if let Some(read) = &read {
        assert_eq!(is_object(body), read.is_object(), "{read}");
    }
    assert_eq!(
        object::<Plain>(body).is_ok(),
        read.as_ref().is_some_and(Value::is_object)
    );
}

// Any bytes at all, as a request's body could hold them: nothing panics, only an object is read,
// and what each request takes it takes again unchanged.
fuzz_target!(|body: &[u8]| {
    objects_alone(body);
    settled::<CreateTaskRequest>(body);
    settled::<OpenShellRequest>(body);
    settled::<CloseShellRequest>(body);
    settled::<RestartShellRequest>(body);
    settled::<RenameShellRequest>(body);
    settled::<RemoveWorktreeRequest>(body);
    settled::<ChooseThemeRequest>(body);
    settled::<ChooseColoursRequest>(body);
    settled::<PageLookRequest>(body);
    settled::<UnlinkShellRequest>(body);
    settled::<CloseAgentRequest>(body);
    settled::<SignalAgentRequest>(body);
    settled::<RespawnAgentRequest>(body);
    settled::<RestartAgentRequest>(body);
    settled::<RelaunchAgentRequest>(body);
    settled::<LaunchAgentRequest>(body);
    settled::<DefaultAgentNameRequest>(body);
    settled::<PinAgentRequest>(body);
    settled::<RenameAgentRequest>(body);
    settled::<DismissNoticeRequest>(body);
    settled::<ConfirmPluginRequest>(body);
    settled::<ConfirmProgramRequest>(body);
    settled::<ConnectLauncherRequest>(body);
    settled::<ConnectComputerRequest>(body);
    settled::<ChangeComputerRequest>(body);
    settled::<NameComputerRequest>(body);
    settled::<SwitchApproverRequest>(body);
    settled::<SwitchLookRequest>(body);
    settled::<CloseUpdateRequest>(body);
    settled::<PairRequest>(body);
    settled::<ComputerPassRequest>(body);
    settled::<ShellReport>(body);
    settled::<ShellPrompt>(body);
    settled::<ShellDecline>(body);
    settled::<HookAck>(body);
    settled::<SendMessageRequest>(body);
    settled::<MailLine>(body);
    if let Ok(line) = MailLine::read(body) {
        let _ = line.message.map(|message| message.held());
    }
    settled::<EnvRefreshRequest>(body);
    settled::<AnswerAttentionRequest>(body);
    settled::<ReplyAttentionRequest>(body);
    settled::<DismissAttentionRequest>(body);
    settled::<ResendAttentionRequest>(body);
    settled::<ReopenNeedRequest>(body);
    settled::<WaitMessagesRequest>(body);
    settled::<WaitRequest>(body);
    bounded(body);
    settled::<FinishTaskRequest>(body);
    settled::<AddTaskNoteRequest>(body);
    settled::<EscalateRequest>(body);
    // A hook's payload is any JSON, kept as its text, so a hook taken is held to its bounds rather
    // than compared once written out again. One refused is told for a log without panicking.
    match edge::<HookRequest>(body) {
        Ok(hook) => {
            assert!(hook.pid.unsigned_abs() <= MAX_SAFE_INTEGER);
            assert!(hook.ppid.unsigned_abs() <= MAX_SAFE_INTEGER);
        }
        Err(refused) => {
            hook_refusal_logged(body, refused);
        }
    }
});
