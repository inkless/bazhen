//! The sessions the agent's person begins, or goes over to, on opencode's own screen.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::Plan;
use crate::api::{Api, ApiError};
use crate::events::watch;
use crate::session::give;

const EVENTS: &str = "/api/event?types=session.created&types=session.execution.started";

/// How long to wait before the events are asked for again.
const AGAIN: Duration = Duration::from_secs(1);

/// How long a session may lack them before a person is told: a server that is busy takes them soon.
const LATE: Duration = Duration::from_secs(3);

/// The sessions that have the plan's rules and instructions, and those that are still to get them.
struct Sessions {
    plan: Plan,
    given: Vec<String>,
    /// Each since when.
    due: Vec<(String, Instant)>,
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
    /// a subagent's is, keeps what that one gave it. One the server fails on stays due, and holds
    /// up no other.
    fn see(&mut self, api: &Api, named: Vec<String>) -> Result<(), ApiError> {
        let mut seen = Ok(());
        let named = named.into_iter().map(|session| (session, Instant::now()));
        for (session, since) in std::mem::take(&mut self.due).into_iter().chain(named) {
            let is_due = self.due.iter().any(|(due, _)| *due == session);
            if is_due || self.given.contains(&session) {
                continue;
            }
            match give_if_root(api, &self.plan, &session) {
                // It was deleted meanwhile.
                Ok(()) | Err(ApiError::Status { status: 404, .. }) => self.given.push(session),
                Err(error) => {
                    self.due.push((session, since));
                    seen = Err(error);
                }
            }
        }
        seen
    }

    /// Those that lack them for longer than a server is busy.
    fn late(&self) -> Vec<String> {
        let late = self.due.iter().filter(|(_, since)| since.elapsed() > LATE);
        late.map(|(session, _)| session.clone()).collect()
    }
}

fn give_if_root(api: &Api, plan: &Plan, session: &str) -> Result<(), ApiError> {
    if is_root(api, session)? {
        give(api, plan, session)?;
    }
    Ok(())
}

/// Whether no session started `session`.
pub(crate) fn is_root(api: &Api, session: &str) -> Result<bool, ApiError> {
    let session = api.get(&format!("/api/session/{session}"))?;
    let parent = session.pointer("/data/parentID");
    Ok(parent.is_none_or(Value::is_null))
}

/// The sessions at work on the agent's server.
pub(crate) fn active(api: &Api) -> Result<Vec<String>, ApiError> {
    let running = api.get("/api/session/active")?;
    let running = running.get("data").and_then(Value::as_object);
    Ok(running
        .into_iter()
        .flat_map(|all| all.keys().cloned())
        .collect())
}

/// Gives each session that is made on the agent's server, or begins a turn there, the plan's rules
/// and instructions, until this program ends. Only this agent's sessions run there: those of the
/// person's other opencodes are never touched. Each change in which are late with them is given to
/// `lack`.
pub(crate) fn follow(api: &Arc<Api>, plan: &Plan, lack: impl Fn(Vec<String>) + Send + 'static) {
    let mut sessions = Sessions::new(plan);
    let mut late = Vec::new();
    let api = Arc::clone(api);
    thread::spawn(move || {
        loop {
            // The server ends with this program, so one that is gone isn't asked for long.
            let _ = watch(&api, EVENTS, None, &mut |named| {
                // Those whose event was missed are at work.
                let named = if named.is_empty() {
                    active(&api)?
                } else {
                    named
                };
                let seen = sessions.see(&api, named);
                let now = sessions.late();
                if now != late {
                    late.clone_from(&now);
                    lack(now);
                }
                seen.map(|()| None)
            });
            thread::sleep(AGAIN);
        }
    });
}
