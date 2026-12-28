//! The permission requests and questions of the agent, each held open at the daemon until it is
//! answered in Bazhen or on opencode's own screen, whichever is first.

use std::collections::HashMap;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread;

use serde_json::{Value, json};

use crate::api::Api;
use crate::children;
use crate::report::Hook;
use crate::state::State;

/// Asks for each request once, when a state first has it, and lets go of it when one no longer
/// does: opencode has its answer by then.
pub(crate) fn pass_on(api: &Arc<Api>, hook: &Hook, states: &Receiver<State>) {
    let mut open: HashMap<String, Asked> = HashMap::new();
    for state in states {
        let all = || state.permissions.iter().chain(&state.forms);
        open.retain(|id, _| all().any(|one| text(one, "/id") == Some(id)));
        for request in all() {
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
        let (kept, theirs) = children::pair()?;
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

/// What the daemon is told of a request: a question's form, or a permission request, the tool call
/// it is for, where that is found, and the folder of the session that asks.
fn said(api: &Api, session: &str, request: &Value) -> Value {
    if request.get("fields").is_some() {
        return json!({ "session_id": session, "form": request });
    }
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
    let answer: Result<Value, _> = bazhen_json::from_slice(answer);
    if let ((Some(session), Some(id)), Ok(answer)) = (ids, answer) {
        let (kind, answer) = match (text(request, "/fields/0/key"), answer.get("text")) {
            (Some(field), Some(said)) => ("form", json!({ "answer": { field: said } })),
            (Some(_), None) => return,
            (None, _) => ("permission", answer),
        };
        let _ = api.post(
            &format!("/api/session/{session}/{kind}/{id}/reply"),
            &answer,
        );
    }
}

fn text<'a>(value: &'a Value, at: &str) -> Option<&'a str> {
    value.pointer(at)?.as_str()
}
