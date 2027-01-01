//! What the agent is doing, read whole from its server each time an event says it may have changed,
//! so an event missed costs little. One is read only for the session it says began a turn, which
//! may be over before the state is read.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use bazhen_protocol::agents::BACKGROUND_MAX;
use serde_json::{Value, json};

use crate::answers;
use crate::api::{Api, ApiError};
use crate::events::{Followed, is_id, watch};
use crate::report::{Hook, Teller};
use crate::screen::{active, is_root};
use crate::usage::UsageCache;

/// The events after which another state may be read.
pub(crate) const EVENTS: &str = "/api/event?types=session.execution.started\
    &types=session.execution.succeeded&types=session.execution.failed\
    &types=session.execution.interrupted&types=permission.asked&types=permission.replied\
    &types=form.created&types=form.replied&types=form.cancelled";

/// Where a server lists its background jobs.
const JOBS: &str = "/api/experimental/job";

/// The most of a job's words that is told, which is what the daemon keeps of them.
const WORDS_MAX: usize = 1_000;

/// How long to wait before the events are asked for again.
const AGAIN: Duration = Duration::from_secs(1);

/// What runs and what waits, of this agent's sessions: on its own server those are all there are.
#[derive(Clone, PartialEq)]
pub(crate) struct State {
    /// The session the agent is on.
    pub(crate) session: String,
    /// Every session at work, a subagent's too, and one that waits for an answer.
    active: Vec<String>,
    usage: Option<Value>,
    /// The permission requests of those that wait, as opencode gives them.
    pub(crate) permissions: Vec<Value>,
    /// The questions of those that wait, as opencode gives them.
    pub(crate) forms: Vec<Value>,
    /// What runs in the background, as the daemon is told it.
    background: Vec<Value>,
    /// Of a server elsewhere: why it can't be reached now, and then nothing else is known.
    pub(crate) away: Option<String>,
    /// Of a server elsewhere: what names the computer it is on, once that is known.
    pub(crate) on: Option<String>,
    /// Of a server elsewhere: where it was found, and the session's folder there as it names that.
    /// None while it can't be reached, or isn't looked for yet.
    pub(crate) there: Option<(SocketAddr, Option<String>)>,
}

impl State {
    /// An agent on `session` that does nothing yet.
    pub(crate) fn idle(session: &str) -> Self {
        Self {
            session: session.to_owned(),
            active: Vec::new(),
            usage: None,
            permissions: Vec::new(),
            forms: Vec::new(),
            background: Vec::new(),
            away: None,
            on: None,
            there: None,
        }
    }

    /// An agent whose server can't be reached: nothing is known but why.
    pub(crate) fn away(session: &str, on: Option<&str>, why: &str) -> Self {
        Self {
            away: Some(why.to_owned()),
            on: on.map(str::to_owned),
            ..Self::idle(session)
        }
    }

    /// The state of an agent on `session`, with those of `active` that are its own at work.
    pub(crate) fn of(
        api: &Api,
        session: &str,
        (root, active): (Value, Vec<String>),
        cache: Option<&mut UsageCache>,
    ) -> Result<Self, ApiError> {
        let mut state = Self::idle(session);
        state.active = active;
        state.read_waiting(api)?;
        // Others' jobs are on that server too.
        state.background = background(api, &format!("?sessionID={session}&descendants=true"))?;
        if let Some(cache) = cache {
            state.measure(api, cache, &root);
        }
        Ok(state)
    }

    fn measure(&mut self, api: &Api, cache: &mut UsageCache, root: &Value) {
        self.usage = root
            .get("data")
            .and_then(|data| cache.report(&self.session, data, |path| api.get(path).ok()));
    }

    /// This state of an agent whose server was found `on` that computer, and `there`.
    pub(crate) fn seen(
        self,
        on: Option<String>,
        there: Option<(SocketAddr, Option<String>)>,
    ) -> Self {
        Self { on, there, ..self }
    }

    /// Reads what waits for an answer in the sessions at work.
    fn read_waiting(&mut self, api: &Api) -> Result<(), ApiError> {
        for id in &self.active {
            let waiting = |what: &str| -> Result<Vec<Value>, ApiError> {
                let mut all = api.get(&format!("/api/session/{id}/{what}"))?;
                let all = all.get_mut("data").map(Value::take);
                Ok(match all {
                    Some(Value::Array(all)) => all,
                    _ => Vec::new(),
                })
            };
            self.permissions.extend(waiting("permission")?);
            self.forms.extend(waiting("form")?);
        }
        Ok(())
    }

    /// The state after this one, once the sessions `started` began a turn. The agent goes over to
    /// another session with that, unless a session started it, as a subagent's is.
    pub(crate) fn next(
        &self,
        api: &Api,
        started: &[String],
        cache: &mut UsageCache,
    ) -> Result<Self, ApiError> {
        let mut next = Self::idle(&self.session);
        next.active = active(api)?;
        // One whose start was missed is at work and wasn't before.
        let missed = next.active.iter().filter(|id| !self.active.contains(id));
        for id in missed.chain(started) {
            if *id != next.session && is_root(api, id)? {
                next.session.clone_from(id);
            }
        }
        next.read_waiting(api)?;
        next.background = background(api, "")?;
        if let Ok(root) = api.get(&format!("/api/session/{}", next.session)) {
            next.measure(api, cache, &root);
        }
        Ok(next)
    }

    /// Whether nothing runs.
    pub(crate) fn is_idle(&self) -> bool {
        self.active.is_empty()
    }

    /// As the daemon is told it: which sessions, and which requests of theirs, by their ids, and
    /// the sessions `lacking` the agent's mode and instructions. With messages opencode took it
    /// always says there is work: a turn that is over by now still began, and the daemon is to hear
    /// of that before it hears of the messages.
    pub(crate) fn said(&self, lacking: &[String], took: &[String]) -> String {
        let ids = |all: &[Value]| -> Vec<String> {
            let ids = all.iter().filter_map(|one| one.get("id")?.as_str());
            ids.filter(|id| is_id(id)).map(str::to_owned).collect()
        };
        let mut said = json!({
            "session_id": self.session,
            "active": self.active,
            "permissions": ids(&self.permissions),
            "forms": ids(&self.forms),
            "background": self.background,
            "lacking": lacking,
        });
        if let (Some(usage), Some(fields)) = (&self.usage, said.as_object_mut()) {
            fields.insert("usage".to_owned(), usage.clone());
        }
        for (name, value) in [("away", &self.away), ("box", &self.on)] {
            if let (Some(value), Some(fields)) = (value, said.as_object_mut()) {
                fields.insert(name.to_owned(), json!(value));
            }
        }
        if let (Some((at, folder)), Some(fields)) = (&self.there, said.as_object_mut()) {
            fields.insert("at".to_owned(), json!(at));
            fields.insert("folder".to_owned(), json!(folder));
        }
        if let (false, Some(fields)) = (took.is_empty(), said.as_object_mut()) {
            fields.insert("messages".to_owned(), json!(took));
            if self.is_idle() {
                fields.insert("active".to_owned(), json!([self.session]));
            }
        }
        said.to_string()
    }
}

/// The jobs that run in the background, of those `asked` for; none where the server doesn't say.
fn background(api: &Api, asked: &str) -> Result<Vec<Value>, ApiError> {
    let listed = match api.get(&format!("{JOBS}{asked}")) {
        Ok(listed) => listed,
        Err(error @ ApiError::Io(_)) => return Err(error),
        Err(_) => return Ok(Vec::new()),
    };
    let jobs = listed.get("data").and_then(Value::as_array);
    let running = jobs.into_iter().flatten().filter_map(running);
    Ok(running.take(BACKGROUND_MAX).collect())
}

/// `job` as the daemon is told it, while it runs.
fn running(job: &Value) -> Option<Value> {
    let words = |name: &str| {
        let words = job.get(name)?.as_str()?;
        Some(words.chars().take(WORDS_MAX).collect::<String>())
    };
    (words("status")? == "running").then(|| {
        json!({
            "id": words("id"),
            "kind": words("kind"),
            "title": words("title"),
            "command": words("command"),
        })
    })
}

/// Tells the daemon each state of the agent on `session`, from now until this program ends.
/// Gives back what tells it which sessions lack the agent's mode and instructions.
pub(crate) fn follow(
    api: &Arc<Api>,
    hook: &Hook,
    session: &str,
) -> impl Fn(Vec<String>) + Send + use<> {
    let (to_tell, changes) = channel();
    let (to_ask, states) = channel();
    let teller = Arc::new(Teller::new(hook.clone(), State::idle(session), to_ask));
    let (asking, hook) = (Arc::clone(api), hook.clone());
    thread::spawn(move || answers::pass_on(&asking, &hook, &states));
    let (lacking, tell_lacking) = (Arc::clone(&teller), to_tell.clone());
    let (waiting, api, latest) = (Arc::clone(api), Arc::clone(api), Arc::clone(&teller));
    thread::spawn(move || {
        let mut events = Followed::new(EVENTS);
        loop {
            // The server ends with this program, so one that is gone isn't asked for long.
            let ended = watch(&api, &events.path(), None, &mut |started| {
                if latest.look(&api, &started)? {
                    let _ = to_tell.send(());
                }
                Ok(None)
            });
            if !events.drops_jobs(&ended) {
                thread::sleep(AGAIN);
            }
        }
    });
    tell_each(Arc::clone(&teller), changes);
    thread::spawn(move || teller.hold(&waiting));
    move |sessions| {
        lacking.lack(sessions);
        let _ = tell_lacking.send(());
    }
}

/// Tells the daemon the state there is now, and the latest after each of `changes`.
pub(crate) fn tell_each(teller: Arc<Teller>, changes: Receiver<()>) {
    thread::spawn(move || {
        teller.tell();
        while changes.recv().is_ok() {
            // Those that came meanwhile are told as one.
            while changes.try_recv().is_ok() {}
            teller.tell();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_requests_that_wait_by_ids_and_by_nothing_else() {
        let mut state = State::idle("ses_one");
        let long = "p".repeat(200);
        state.permissions = [json!("per_a"), json!("a b"), json!(long), json!({ "a": 1 })]
            .map(|id| json!({ "id": id, "words": "theirs" }))
            .to_vec();
        state.forms = vec![json!({ "id": "form_a" }), json!({ "id": 7 }), json!({})];
        let said: Value = serde_json::from_str(&state.said(&[], &[])).unwrap();
        assert_eq!(said["permissions"], json!(["per_a"]));
        assert_eq!(said["forms"], json!(["form_a"]));
    }
}
