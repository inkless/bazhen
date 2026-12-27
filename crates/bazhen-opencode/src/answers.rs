//! The permission requests of the agent, each held open at the daemon until it is answered in
//! Bazhen or on opencode's own screen, whichever is first.

use std::collections::HashMap;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread;

use serde_json::{Value, json};

use crate::api::Api;
use crate::report::Hook;
use crate::state::State;

/// Asks for each request once, when a state first has it, and lets go of it when one no longer
/// does: opencode has its answer by then.
pub(crate) fn pass_on(api: &Arc<Api>, hook: &Hook, states: &Receiver<State>) {
    let mut open: HashMap<String, Asked> = HashMap::new();
    for state in states {
        let waits = |id: &String| {
            state
                .permissions
                .iter()
                .any(|one| text(one, "/id") == Some(id))
        };
        open.retain(|id, _| waits(id));
        for request in &state.permissions {
            let Some(id) = text(request, "/id").filter(|id| !open.contains_key(*id)) else {
                continue;
            };
            // One that can't be asked in Bazhen still stands on opencode's screen.
            if let Ok(asked) = Asked::new(api, hook, &state.session, request) {
                open.insert(id.to_owned(), asked);
            }
        }
    }
}

/// A request the daemon holds for as long as this is kept.
struct Asked(UnixStream);

impl Asked {
    fn new(api: &Arc<Api>, hook: &Hook, session: &str, request: &Value) -> io::Result<Self> {
        let (kept, theirs) = UnixStream::pair()?;
        let ours = kept.try_clone()?;
        let (api, hook) = (Arc::clone(api), hook.clone());
        let (session, request) = (session.to_owned(), request.clone());
        thread::spawn(move || {
            let said = said(&api, &session, &request).to_string();
            let answer = hook.ask("PermissionRequest", &said, (ours, theirs));
            answer.map(|answer| reply(&api, &request, &answer))
        });
        Ok(Self(kept))
    }
}

impl Drop for Asked {
    /// The hook client ends once nothing can read its answer.
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// What the daemon is told of a request: itself, the tool call it is for, where that is found, and
/// the folder of the session that asks.
fn said(api: &Api, session: &str, request: &Value) -> Value {
    let asker = text(request, "/sessionID");
    let asker = asker.and_then(|id| api.get(&format!("/api/session/{id}")).ok());
    let cwd = asker
        .as_ref()
        .and_then(|asker| text(asker, "/data/location/directory"));
    let call = input(api, request).map(|input| json!({ "input": input }));
    json!({ "session_id": session, "cwd": cwd, "permission": request, "call": call })
}

/// What the tool call that `request` is for was called with.
fn input(api: &Api, request: &Value) -> Option<Value> {
    let (session, message) = (
        text(request, "/sessionID")?,
        text(request, "/source/messageID")?,
    );
    let call = text(request, "/source/id")?;
    let message = api
        .get(&format!("/api/session/{session}/message/{message}"))
        .ok()?;
    let parts = message.pointer("/data/content")?.as_array()?;
    let is_call =
        |part: &&Value| text(part, "/type") == Some("tool") && text(part, "/id") == Some(call);
    parts.iter().find(is_call)?.pointer("/state/input").cloned()
}

/// Gives opencode the daemon's answer to `request`. None came when the daemon let go of it, and
/// opencode refuses one to a request that was answered meanwhile.
fn reply(api: &Api, request: &Value, answer: &[u8]) {
    let ids = (text(request, "/sessionID"), text(request, "/id"));
    if let ((Some(session), Some(id)), Ok(answer)) = (ids, bazhen_json::from_slice(answer)) {
        let _ = api.post(
            &format!("/api/session/{session}/permission/{id}/reply"),
            &answer,
        );
    }
}

fn text<'a>(value: &'a Value, at: &str) -> Option<&'a str> {
    value.pointer(at)?.as_str()
}
