//! Which sessions of a server that others use are the agent's: its own, and those that one started.

use std::collections::HashMap;

use serde_json::Value;

use crate::api::{Api, ApiError};
use crate::events::is_id;
use crate::screen::active;

/// How many sessions may have started each other: far more than opencode's subagents do.
const DEEPEST: usize = 32;

pub(crate) struct Kin {
    session: String,
    /// Those seen so far, and whether each is the agent's: which one started it never changes.
    seen: HashMap<String, bool>,
}

impl Kin {
    pub(crate) fn new(session: &str) -> Self {
        Self {
            session: session.to_owned(),
            seen: HashMap::from([(session.to_owned(), true)]),
        }
    }

    /// The agent's sessions that are at work now.
    pub(crate) fn active(&mut self, api: &Api) -> Result<Vec<String>, ApiError> {
        // It is asked for each time: one that was deleted is at work no more, and nothing else
        // would say so.
        api.get(&format!("/api/session/{}", self.session))?;
        let mut own = Vec::new();
        for id in active(api)? {
            if is_id(&id) && self.is_own(api, &id)? {
                own.push(id);
            }
        }
        Ok(own)
    }

    fn is_own(&mut self, api: &Api, id: &str) -> Result<bool, ApiError> {
        let mut line = Vec::new();
        let mut at = id.to_owned();
        let own = loop {
            if let Some(own) = self.seen.get(&at) {
                break *own;
            }
            let session = match api.get(&format!("/api/session/{at}")) {
                Ok(session) => session,
                Err(error @ ApiError::Io(_)) => return Err(error),
                // It was deleted meanwhile, or can't be read now: others' sessions are no reason to
                // know nothing of the agent's. It is asked for again the next time.
                Err(_) => return Ok(false),
            };
            let parent = session.pointer("/data/parentID").and_then(Value::as_str);
            line.push(at);
            match parent {
                Some(parent) if is_id(parent) && line.len() < DEEPEST => at = String::from(parent),
                _ => break false,
            }
        };
        self.seen.extend(line.into_iter().map(|id| (id, own)));
        Ok(own)
    }
}
