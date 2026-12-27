//! The sessions the agent's person begins, or goes over to, on opencode's own screen.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::Plan;
use crate::api::{Api, ApiError};
use crate::events::watch;
use crate::session::give;

const EVENTS: &str = "/api/event?types=session.created&types=session.execution.started";

/// How long to wait before the events are asked for again.
const AGAIN: Duration = Duration::from_secs(1);

/// The sessions that have the plan's rules and instructions, and those that are still to get them.
struct Sessions {
    plan: Plan,
    given: Vec<String>,
    due: Vec<String>,
}

impl Sessions {
    fn new(plan: &Plan) -> Self {
        Self {
            plan: plan.clone(),
            given: vec![plan.session.clone()],
            due: Vec::new(),
        }
    }

    /// Gives each of `named` what the plan's own session has, once. One that a session started, as
    /// a subagent's is, keeps what that one gave it.
    fn see(&mut self, api: &Api, named: Vec<String>) -> Result<(), ApiError> {
        self.due.extend(named);
        while let Some(session) = self.due.last() {
            if !self.given.contains(session) {
                match give_if_root(api, &self.plan, session) {
                    // It was deleted meanwhile.
                    Ok(()) | Err(ApiError::Status { status: 404, .. }) => {}
                    Err(error) => return Err(error),
                }
                self.given.push(session.clone());
            }
            self.due.pop();
        }
        Ok(())
    }
}

fn give_if_root(api: &Api, plan: &Plan, session: &str) -> Result<(), ApiError> {
    let held = api.get(&format!("/api/session/{session}"))?;
    let parent = held.pointer("/data/parentID");
    if parent.is_none_or(Value::is_null) {
        give(api, plan, session)?;
    }
    Ok(())
}

/// The sessions at work on the agent's server.
fn active(api: &Api) -> Result<Vec<String>, ApiError> {
    let running = api.get("/api/session/active")?;
    let running = running.get("data").and_then(Value::as_object);
    Ok(running
        .into_iter()
        .flat_map(|all| all.keys().cloned())
        .collect())
}

/// Gives each session that is made on the agent's server, or begins a turn there, the plan's rules
/// and instructions, until this program ends. Only this agent's sessions run there: those of the
/// person's other opencodes are never touched.
pub(crate) fn follow(api: &Arc<Api>, plan: &Plan) {
    let mut sessions = Sessions::new(plan);
    let api = Arc::clone(api);
    thread::spawn(move || {
        loop {
            // The server ends with this program, so one that is gone isn't asked for long.
            let _ = watch(&api, EVENTS, &mut |named| {
                // Those whose event was missed are at work.
                let named = if named.is_empty() {
                    active(&api)?
                } else {
                    named
                };
                sessions.see(&api, named)
            });
            thread::sleep(AGAIN);
        }
    });
}
