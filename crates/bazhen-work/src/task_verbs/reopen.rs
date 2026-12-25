//! `POST /v1/tasks/:id/reopen`: a finished task opened again and given back, in one write, so a
//! task that can be given to no one stays finished.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, check_delegate, check_reopen};
use bazhen_daemon::layer::{Caller, LayerTx, PathId, RouteCore, Undelivered};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key};
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::{AgentRef, Role};
use bazhen_protocol::task_events::OpenedAgain;
use bazhen_protocol::tasks::Task;
use bazhen_protocol::text::task_note_text;
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use super::delegate::check_hands_down;
use super::{
    Grant, Granting, Reopening, Under, answer, check_caller, check_role, given, name_of, no_such,
    once_in, roles, task_of,
};
use crate::roles::role_of;
use crate::store::task_reads::TaskReads;
use crate::store::task_verbs::reopen_task;
use crate::task_mail::{Agent, named, owner_opened_mail};
use crate::telling::{Tell, reachable, tell};

/// `POST /v1/tasks/{id}/reopen`: a finished task opened again and given back.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReopenTaskRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// Whom to give it to. Without it, the agent that was on it last.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub agent_id: Option<AgentRef>,
    /// What to change, kept as a note on the task too.
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub note: Option<String>,
}

/// A note is text an agent may have written: it shows only how long it is.
impl std::fmt::Debug for ReopenTaskRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReopenTaskRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("agent_id", &self.agent_id)
            .field("note", &self.note.as_ref().map(String::len))
            .finish()
    }
}

impl EdgeCheck for ReopenTaskRequest {
    fn checked(mut self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        if let Some(note) = &self.note {
            let note = task_note_text(note).map_err(|refused| Refused(refused.to_string()))?;
            self.note = Some(note);
        }
        Ok(self)
    }
}

/// What it answers: the assignment that gives the task back, and the role it was given in, which
/// the request doesn't say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReopenTaskResponse {
    #[cfg_attr(
        feature = "schema",
        schemars(
            schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Assignment>"
        )
    )]
    pub assignment_id: AssignmentId,
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub role: Role,
    pub event_ids: Vec<u64>,
}

/// What the verb's key is kept for: the agent as resolved, and none when the request names none.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptReopen<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    agent_id: Option<&'a str>,
    note: Option<&'a str>,
}

/// `POST /v1/tasks/:id/reopen`: opens a finished task again for the human or the agent that owns
/// it, and gives it to the agent named, by name or id, or to the one that was on it last, mailed
/// its brief again with what to change.
pub(crate) async fn reopen(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(reopened(&core, &caller, &id, &body).await)
}

async fn reopened(
    core: &RouteCore,
    caller: &Caller,
    id: &str,
    body: &[u8],
) -> Result<ReopenTaskResponse, Granting> {
    let req = edge::<ReopenTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    let roles = roles(core).await?;
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let named = match &req.agent_id {
                Some(reference) => {
                    let agent = tx.reads().resolve_agent(reference.as_str())?;
                    Some(agent.ok_or_else(|| Undelivered::unnamed(reference.as_str()))?)
                }
                None => None,
            };
            let kept = serde_json::to_string(&KeptReopen {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                agent_id: named.as_deref(),
                note: req.note.as_deref(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Opening {
                    caller: by.as_ref(),
                    task: &task,
                    named: named.as_deref(),
                    note: req.note.as_deref(),
                    roles: &roles,
                    key: &req.idempotency_key,
                }
                .record(tx)
            })
        })
        .await?
}

/// A finished task a verb opens again, as its caller asks.
struct Opening<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    /// Whom to give it to, as resolved, which may still name no agent that can take a task.
    named: Option<&'a str>,
    note: Option<&'a str>,
    roles: &'a Snapshot,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
}

/// Who gives an open task out: its owner, and the assignment it hands the task on from.
struct Giver {
    owner: Option<AgentId>,
    from: Option<AssignmentId>,
}

impl Opening<'_> {
    /// Opens the task and grants the role on it, then tells the agent that stays its owner, when
    /// the human opened it, unless it is the one given it.
    fn record(&self, tx: &LayerTx<'_>) -> Result<ReopenTaskResponse, Granting> {
        check_caller(tx, self.caller)?;
        let reads = TaskReads(tx);
        let book = self.roles.book();
        let view = reads
            .task_view(self.task)?
            .ok_or_else(|| no_such(self.task))?;
        let task = reads.task(self.task)?.ok_or_else(|| no_such(self.task))?;
        let parent = match &task.parent_task_id {
            Some(id) => Some(reads.task(id)?.ok_or_else(|| no_such(id))?),
            None => None,
        };
        check_reopen(
            &view,
            self.caller,
            parent.as_ref().map(|parent| (&parent.id, parent.state)),
        )?;
        let agent = self.to(tx)?;
        let role = self.role(tx, &agent, book)?;
        check_role(book, &role)?;
        let giver = self.giver(tx, &task, &agent, &role, book)?;
        // An agent whose task was cancelled was told so without the note, so whoever gets it is.
        let said = reads
            .task_detail(self.task)?
            .and_then(|task| task.note)
            .filter(|note| !note.trim().is_empty());
        let opened = reopen_task(
            tx,
            self.task,
            self.caller,
            OpenedAgain {
                owner_agent_id: giver.owner.clone(),
                delegated_from: giver.from,
                note: self.note.map(str::to_owned),
            },
        )?;
        let granted = Grant {
            caller: self.caller,
            task: self.task,
            agent: &agent,
            role: &role,
            roles: self.roles,
            key: self.key,
            under: match (&task.parent_task_id, &giver.owner) {
                (Some(parent), Some(by)) => Under::Delegated { parent, by },
                _ => Under::Checked,
            },
            reopening: Some(Reopening {
                note: self.note,
                said: said.as_deref(),
            }),
        }
        .record(tx)?;
        let mut event_ids = vec![opened];
        event_ids.extend(granted.event_ids);
        if let (None, Some(owner)) = (self.caller, giver.owner)
            && owner.as_str() != agent
            && let Some(id) = AgentId::parse(&agent)
        {
            let name = name_of(tx, Some(&id))?;
            let body = owner_opened_mail(
                &task,
                Agent {
                    id: &id,
                    name: &name,
                },
            );
            event_ids.extend(tell(tx, opened, vec![Tell { agent: owner, body }], None)?);
        }
        Ok(ReopenTaskResponse {
            assignment_id: granted.assignment_id,
            role,
            event_ids,
        })
    }

    /// The agent it goes to: the one named, or the last on it, while that one can take work.
    fn to(&self, gated: &Gated<'_>) -> Result<String, Granting> {
        if let Some(named) = self.named {
            return Ok(named.to_owned());
        }
        let Some(last) = TaskReads(gated).last_on(self.task)? else {
            return Err(conflict(format!(
                "no agent was ever on task {}: name one to give it to, with --to",
                TaskReads(gated).called(self.task)?
            )));
        };
        if reachable(gated, &last)? {
            return Ok(last.as_str().to_owned());
        }
        Err(conflict(format!(
            "{} was the last on task {}, and is gone: name another to give it to, with --to",
            named(last.as_str(), &name_of(gated, Some(&last))?),
            TaskReads(gated).called(self.task)?
        )))
    }

    /// The role `agent` last had on the task, else the one it was launched in, each by the name it
    /// has now and passed over when nothing defines it, else the default: the request names no
    /// role, so its caller couldn't name another.
    fn role(&self, gated: &Gated<'_>, agent: &str, book: &RoleBook) -> Result<Role, Granting> {
        let held = match AgentId::parse(agent) {
            Some(agent) => TaskReads(gated).last_role(self.task, &agent)?,
            None => None,
        };
        let now = |role: Role| book.held(&role).map(|now| now.key.clone());
        if let Some(role) = held.and_then(now) {
            return Ok(role);
        }
        let launched = gated.reads().launched_with(agent)?;
        Ok(launched
            .and_then(|launch| role_of(&launch.labels))
            .and_then(now)
            .unwrap_or_default())
    }

    /// Who gives the task out from now on. An agent that opens its own subtask must be able to
    /// delegate it to `agent` now. When the human opens an agent's task, that agent stays its owner
    /// while it could give it out itself, a subtask only to an agent below it, and otherwise the
    /// human takes it.
    fn giver(
        &self,
        tx: &LayerTx<'_>,
        task: &Task,
        agent: &str,
        role: &Role,
        book: &RoleBook,
    ) -> Result<Giver, Granting> {
        const HUMAN: Giver = Giver {
            owner: None,
            from: None,
        };
        let Some(owner) = &task.owner_agent_id else {
            return Ok(HUMAN);
        };
        if self.caller.is_none() && !reachable(tx, owner)? {
            return Ok(HUMAN);
        }
        let from = match &task.parent_task_id {
            None => None,
            Some(parent) => {
                let view = TaskReads(tx)
                    .task_view(parent)?
                    .ok_or_else(|| no_such(parent))?;
                let from = match (check_delegate(&view, owner, role, book), self.caller) {
                    (Err(_), None) => return Ok(HUMAN),
                    (from, _) => from?,
                };
                let down = check_hands_down(tx, owner, agent, parent, from.as_ref(), book);
                match (down, self.caller) {
                    (Err(Granting::Refused(_)), None) => return Ok(HUMAN),
                    (down, _) => down?,
                }
                from
            }
        };
        Ok(Giver {
            owner: Some(owner.clone()),
            from,
        })
    }
}

fn conflict(message: String) -> Granting {
    Granting::Refused(TaskRefused {
        refusal: Refusal::Conflict,
        message,
    })
}
