//! `POST /v1/tasks/:id/reopen`: a task opened again, and given back to its own agent while that one
//! is still there and on no other task, in one write. Otherwise it is open with nobody on it, to
//! start a new one on.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::roles::RoleBook;
use bazhen_core::task::{Refusal, TaskRefused, check_delegate, check_reopen, granting_assignment};
use bazhen_daemon::layer::{Caller, Folders, LayerTx, PathId, RouteCore, Undelivered};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, Refused, edge, is_key};
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::short_ids::called;
use bazhen_protocol::task_events::{OpenedAgain, TaskNoted};
use bazhen_protocol::tasks::{Task, TaskState};
use bazhen_protocol::text::task_note_text;
use bazhen_store::Gated;
use bazhen_work_config::Snapshot;
use serde::{Deserialize, Serialize};

use super::{
    Grant, Granting, Reopening, Under, answer, check_caller, check_role, given, name_of,
    names_no_agent, no_such, once_in, roles, task_of,
};
use crate::roles::check_needs;
use crate::store::task_reads::TaskReads;
use crate::store::task_verbs::{add_note, reopen_task};
use crate::task_mail::{Agent, owner_opened_mail, start_command};
use crate::telling::{Tell, reachable, tell};

/// `POST /v1/tasks/{id}/reopen`: a task opened again, and given back to the agent that had it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReopenTaskRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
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

/// What it answers: the assignment that gives the task back and the role it was given in, or
/// neither when its agent can't take it back and nobody is on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReopenTaskResponse {
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(
            schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Assignment>"
        )
    )]
    pub assignment_id: Option<AssignmentId>,
    #[serde(
        default,
        deserialize_with = "bazhen_protocol::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub role: Option<Role>,
    pub event_ids: Vec<u64>,
}

/// What the verb's key is kept for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptReopen<'a> {
    caller: Option<&'a str>,
    task_id: &'a str,
    note: Option<&'a str>,
}

/// `POST /v1/tasks/:id/reopen`: opens a task again for the human or the agent that owns it, and
/// gives it to the agent that was on it last, while that one is there, mailed its brief again with
/// what to change.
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
    names_no_agent(body, "agentId")?;
    let req = edge::<ReopenTaskRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let given = given(id)?;
    let by = caller.agent().cloned();
    let (roles, folders) = (roles(core).await?, core.folders());
    core.acting_for(caller)
        .write(move |tx| {
            let task = task_of(tx, &given)?;
            let kept = serde_json::to_string(&KeptReopen {
                caller: by.as_ref().map(AgentId::as_str),
                task_id: task.as_str(),
                note: req.note.as_deref(),
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Opening {
                    caller: by.as_ref(),
                    task: &task,
                    note: req.note.as_deref(),
                    roles: &roles,
                    key: &req.idempotency_key,
                    folders: &folders,
                }
                .record(tx)
            })
        })
        .await?
}

/// A task a verb opens again, as its caller asks.
struct Opening<'a> {
    caller: Option<&'a AgentId>,
    task: &'a TaskId,
    note: Option<&'a str>,
    roles: &'a Snapshot,
    /// The verb's key, which the mail's keys are derived from.
    key: &'a str,
    /// Where the task's own folder is made.
    folders: &'a Folders,
}

/// Who gives an open task out: its owner, and the assignment it hands the task on from.
struct Giver {
    owner: Option<AgentId>,
    from: Option<AssignmentId>,
}

impl Opening<'_> {
    /// Opens the task and gives it back to its agent, then tells the agent that stays its owner,
    /// when the human opened it, unless it is the one given it.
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
        let parent_called = parent
            .as_ref()
            .map(|parent| (called(parent.short_id.as_ref(), &parent.id), parent.state));
        check_reopen(
            &view,
            self.caller,
            parent_called
                .as_ref()
                .map(|(called, state)| (called.as_str(), *state)),
        )?;
        let finished = view.state != TaskState::Open;
        let back = self.back(tx, book)?;
        if back.is_none() && !finished {
            let called = reads.called(self.task)?;
            return Err(Granting::Refused(TaskRefused {
                refusal: Refusal::Conflict,
                message: format!(
                    "task {called} is open already, with nobody on it: start a new agent on it with \
                     {}",
                    start_command(&called)
                ),
            }));
        }
        let giver = self.giver(tx, &task, back.as_ref(), book)?;
        // An agent whose task was cancelled was told so without the note, so whoever gets it is.
        let said = reads
            .task_detail(self.task)?
            .and_then(|task| task.note)
            .filter(|note| !note.trim().is_empty());
        let opened = self.open(tx, finished, &giver)?;
        let mut event_ids: Vec<u64> = opened.into_iter().collect();
        let mut response = ReopenTaskResponse {
            assignment_id: None,
            role: None,
            event_ids: Vec::new(),
        };
        if let Some((agent, role)) = &back {
            let granted = Grant {
                caller: self.caller,
                task: self.task,
                agent,
                role,
                roles: self.roles,
                key: self.key,
                under: match (&task.parent_task_id, &giver.owner) {
                    (Some(parent), Some(by)) => Under::Delegated { parent, by },
                    _ => Under::Checked,
                },
                reopening: Some(Reopening {
                    finished,
                    note: self.note,
                    said: said.as_deref(),
                }),
                folders: self.folders,
            }
            .record(tx)?;
            event_ids.extend(granted.event_ids);
            response.assignment_id = Some(granted.assignment_id);
            response.role = Some(role.clone());
        }
        let to = back.map(|(agent, _)| agent);
        if let (None, Some(owner), Some(opened)) = (self.caller, giver.owner, opened)
            && Some(&owner) != to.as_ref()
        {
            let name = name_of(tx, to.as_ref())?;
            let body = owner_opened_mail(&task, to.as_ref().map(|id| Agent { id, name: &name }));
            event_ids.extend(tell(tx, opened, vec![Tell { agent: owner, body }], None)?);
        }
        response.event_ids = event_ids;
        Ok(response)
    }

    /// Opens the task, if it is `finished`, keeping what to change as a note on it; one that is
    /// open already only gets the note.
    fn open(
        &self,
        tx: &LayerTx<'_>,
        finished: bool,
        giver: &Giver,
    ) -> Result<Option<u64>, Granting> {
        if finished {
            let opened = OpenedAgain {
                owner_agent_id: giver.owner.clone(),
                delegated_from: giver.from.clone(),
                note: self.note.map(str::to_owned),
            };
            return Ok(Some(reopen_task(tx, self.task, self.caller, opened)?));
        }
        let Some(note) = self.note else {
            return Ok(None);
        };
        let noted = TaskNoted {
            text: note.to_owned(),
            role: None,
        };
        Ok(Some(add_note(tx, self.task, self.caller, noted)?))
    }

    /// Its own agent, the last on it, while that one can take it back, and the role it had: by the
    /// name the role has now, or the default when nothing defines it any more. One on another task,
    /// or without what its role needs now, can't.
    fn back(
        &self,
        gated: &Gated<'_>,
        book: &RoleBook,
    ) -> Result<Option<(AgentId, Role)>, Granting> {
        let reads = TaskReads(gated);
        let Some(last) = reads.last_on(self.task)? else {
            return Ok(None);
        };
        if !reachable(gated, &last)? || !reads.active_assignments_of(&last)?.is_empty() {
            return Ok(None);
        }
        let role = reads
            .last_role(self.task, &last)?
            .and_then(|role| book.held(&role).map(|now| now.key.clone()))
            .unwrap_or_default();
        check_role(book, &role)?;
        let able = check_needs(gated, book, &role, &last)?.is_ok();
        Ok(able.then_some((last, role)))
    }

    /// Who gives the task out from now on. An agent that opens its own subtask must be able to
    /// hand it to the agent it goes `back` to now, or to a new one. When the human opens an
    /// agent's task, that agent stays its owner while it could, and otherwise the human takes it.
    fn giver(
        &self,
        tx: &LayerTx<'_>,
        task: &Task,
        back: Option<&(AgentId, Role)>,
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
                let from = match back {
                    Some((_, role)) => check_delegate(&view, owner, role, book),
                    None => granting_assignment(&view, Some(owner), book)
                        .map(|from| from.map(|from| from.id.clone())),
                };
                match (from, self.caller) {
                    (Err(_), None) => return Ok(HUMAN),
                    (from, _) => from?,
                }
            }
        };
        Ok(Giver {
            owner: Some(owner.clone()),
            from,
        })
    }
}
