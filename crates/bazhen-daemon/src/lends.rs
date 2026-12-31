//! The tools lent to agents on another computer's server, where no `bazhen` command is. Each does what
//! the command does, through what the command's own route runs, as the agent whose session called it,
//! and no more than that: less, where it says so.

use std::sync::Arc;

use bazhen_lent::{Later, Lender, Told, Tool};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::SendMessageRequest;
use serde_json::{Map, Value, json};

use crate::agents_shared::AgentsShared;
use crate::mail::{Sending, send_here};

/// What stands among the instructions of each such session. opencode reads no `<`, `>` or `&` in one
/// as they are written.
const WORDS: &str = "Bazhen runs you beside other agents, and lends you a tool in this session: \
    send, a message to another agent of your project. Call it with execute, as in\n\n\
    return await tools.bazhen.send({ to: \"LK-214\", text: \"The words of the message.\" })\n\n\
    where to is the agent's name or id. There is no bazhen command on this computer: where a \
    message tells you to run bazhen agents send, call this tool instead. An answer comes later, as a \
    message of its own, so don't wait for it. If a call ends with \"Connection closed\", it may have \
    been done all the same. Where there is no such tool, Bazhen has no connection to this session \
    now, or has closed it: go on without, and say so in your own answer.";

/// What stands there of one in no project, whom a send is refused.
const ALONE: &str = "Bazhen runs you beside other agents, whose messages reach you here. There is no \
    bazhen command on this computer, and you belong to no project, so you can send none: where a \
    message asks for an answer or tells you to run bazhen agents send, say in your own answer that \
    you can't. The person can start you in a project.";

/// Only its project is a session's to write to, so one in none has no one.
const NO_ONE: &str = "Nothing was sent: this session belongs to no project, and an agent on \
    another computer sends only within its project. The person can start it in one.";

/// What the daemon lends.
#[derive(Debug)]
pub(crate) struct Lends(AgentsShared);

/// Lends the tools for as long as the daemon runs.
pub(crate) async fn follow(shared: AgentsShared) {
    let (lent, stop) = (shared.lent.clone(), shared.stop.token().clone());
    bazhen_lent::follow(lent, Arc::new(Lends(shared)), stop).await;
}

impl Lender for Lends {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "send",
            description: "Sends a message to another agent of your project.",
            arguments: json!({
                "type": "object",
                "properties": {
                    "to": { "type": "string", "description": "The agent's name or id" },
                    "text": { "type": "string", "description": "The message" },
                },
                "required": ["to", "text"],
                "additionalProperties": false,
            }),
        }]
    }

    fn words<'a>(&'a self, agent: &'a AgentId) -> Later<'a, Result<String, String>> {
        let id = agent.clone();
        Box::pin(async move {
            let read = self.0.store.run(move |store| in_one(store.reads(), &id));
            let own = read.await.map_err(|err| err.to_string())?;
            let own = own.map_err(|err| err.to_string())?;
            Ok(own.map_or(ALONE, |_| WORDS).to_owned())
        })
    }

    fn call<'a>(
        &'a self,
        agent: &'a AgentId,
        _tool: &'a str,
        arguments: Map<String, Value>,
    ) -> Later<'a, Told> {
        Box::pin(async move {
            match self.send(agent, &arguments).await {
                Ok(words) => Told::done(words),
                Err(why) => Told::refused(why),
            }
        })
    }
}

/// The project of `agent`, which the store keeps as an empty one where it is in none.
fn in_one(reads: bazhen_store::Reads<'_>, agent: &AgentId) -> rusqlite::Result<Option<String>> {
    let own = reads.agent_project(agent.as_str())?;
    Ok(own.filter(|own| !own.is_empty()))
}

impl Lends {
    /// Sends as `bazhen agents send` does, but only to an agent of the sender's own project here.
    async fn send(&self, agent: &AgentId, given: &Map<String, Value>) -> Result<String, String> {
        let unsent = |why: String| format!("Nothing was sent: {why}");
        let text = |name: &str| given.get(name).and_then(Value::as_str);
        let (Some(to), Some(body)) = (text("to"), text("text")) else {
            return Err(unsent("it takes a to and a text, both as text".to_owned()));
        };
        let key = bazhen_secret::random_bytes::<32>().map_err(|err| unsent(err.to_string()))?;
        let asked = json!({ "idempotencyKey": bazhen_secret::token_of(key), "body": body });
        let request = edge::<SendMessageRequest>(asked.to_string().as_bytes());
        let request = request.map_err(|refused| unsent(refused.0))?;
        let (from, named) = (agent.clone(), to.to_owned());
        let beside = self.0.store.run(move |store| -> rusqlite::Result<_> {
            let reads = store.reads();
            let Some(own) = in_one(reads, &from)? else {
                return Ok(Err(NO_ONE.to_owned()));
            };
            let found = reads.resolve_agent(&named)?;
            let project = found
                .as_ref()
                .map(|id| reads.agent_project(id))
                .transpose()?;
            Ok(Ok(found.filter(|_| project.flatten() == Some(own))))
        });
        let beside = beside.await.map_err(|err| unsent(err.to_string()))?;
        let Some(id) = beside.map_err(|err| unsent(err.to_string()))?? else {
            // One of another project isn't told from one that isn't there.
            return Err(unsent(format!("your project has no agent {to}")));
        };
        match send_here(&self.0, Some(agent.clone()), id, request).await {
            Ok(sent) => Ok(format!("Sent to {to}, as {}.", sent.message_id)),
            // The store may have it, or not.
            Err(Sending::Internal(why)) => {
                Err(format!("It isn't known whether it was sent: {why}"))
            }
            Err(why) => Err(unsent(why.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use bazhen_agents::testing::{Daemon, pull};
    use bazhen_store::AppendError;

    use super::*;

    /// A daemon with the agents `to` and `peer`, in these projects, or in none where it is empty.
    fn with(to: &'static str, peer: &'static str) -> Daemon {
        let f = Daemon::try_with(pull(), 100, &[]).unwrap();
        for (agent, project) in [(&f.to, to), (&f.peer, peer)] {
            let id = agent.as_str().to_owned();
            let set = f.shared.store.run(move |store| {
                store.write(|w| {
                    let sql = "UPDATE agent_sessions SET project = ? WHERE id = ?";
                    w.connection().execute(sql, (project, id))?;
                    Ok::<_, AppendError>(())
                })
            });
            f.runtime.block_on(set).unwrap().unwrap();
        }
        f
    }

    fn calls(f: &Daemon, arguments: Value) -> Told {
        let Value::Object(arguments) = arguments else {
            panic!("{arguments}");
        };
        let lends = Lends(f.shared.clone());
        f.runtime.block_on(lends.call(&f.peer, "send", arguments))
    }

    fn queued(f: &Daemon) -> Vec<Value> {
        let mail = f.try_mail().unwrap().into_iter();
        mail.filter(|(kind, _)| kind == "mailbox.queued")
            .map(|(_, said)| said)
            .collect()
    }

    #[test]
    fn sends_as_the_agent_that_called_to_one_of_its_project() {
        let f = with("a", "a");
        let told = calls(&f, json!({ "to": f.to.as_str(), "text": "the words" }));
        assert!(!told.failed, "{}", told.words);
        let mail = queued(&f);
        assert_eq!(mail.len(), 1);
        assert_eq!(mail[0]["agentId"], json!(f.to.as_str()));
        let body = mail[0]["body"].as_str().unwrap();
        assert!(
            body.contains("the words") && body.contains(f.peer.as_str()),
            "{body}"
        );
    }

    #[test]
    fn sends_nothing_past_its_project_or_without_one_and_says_so() {
        let to_one = |f: &Daemon| calls(f, json!({ "to": f.to.as_str(), "text": "t" }));
        for (to, peer) in [("b", "a"), ("", "a")] {
            let f = with(to, peer);
            let no_agent = |name: &str| {
                Told::refused(format!(
                    "Nothing was sent: your project has no agent {name}"
                ))
            };
            assert_eq!(to_one(&f), no_agent(f.to.as_str()));
            let nobody = calls(&f, json!({ "to": "nobody", "text": "t" }));
            assert_eq!(nobody, no_agent("nobody"));
            assert_eq!(queued(&f), Vec::<Value>::new());
        }
        for to in ["a", ""] {
            let f = with(to, "");
            assert_eq!(to_one(&f), Told::refused(NO_ONE));
            assert_eq!(queued(&f), Vec::<Value>::new());
        }
    }

    #[test]
    fn sends_nothing_for_an_agent_that_has_closed_or_with_words_that_are_none() {
        let f = with("a", "a");
        for arguments in [
            json!({}),
            json!({ "to": f.to.as_str() }),
            json!({ "to": f.to.as_str(), "text": "" }),
            json!({ "to": 7, "text": "t" }),
        ] {
            let told = calls(&f, arguments.clone());
            assert!(
                told.failed && told.words.starts_with("Nothing was sent: "),
                "{arguments}: {}",
                told.words
            );
        }
        f.try_set_state(&f.peer, "closed").unwrap();
        let told = calls(&f, json!({ "to": f.to.as_str(), "text": "t" }));
        assert!(told.failed, "{}", told.words);
        assert_eq!(queued(&f), Vec::<Value>::new());
    }

    #[test]
    fn tells_a_session_of_each_tool_in_words_opencode_leaves_as_they_are() {
        let f = with("", "");
        let lends = Lends(f.shared.clone());
        for tool in lends.tools() {
            assert!(WORDS.contains(&format!("tools.bazhen.{}(", tool.name)));
        }
        for words in [WORDS, ALONE] {
            assert!(!words.contains(['<', '>', '&']), "{words}");
        }
    }

    #[test]
    fn tells_of_the_tool_only_an_agent_that_may_send() {
        for (project, words) in [("a", WORDS), ("", ALONE)] {
            let f = with("a", project);
            let lends = Lends(f.shared.clone());
            let told = f.runtime.block_on(lends.words(&f.peer));
            assert_eq!(told.as_deref(), Ok(words));
        }
        assert!(!ALONE.contains("tools."));
    }
}
