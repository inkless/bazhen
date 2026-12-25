//! Tasks made by request: once per idempotency key, and refused under a parent that isn't there or
//! isn't open, or, for an agent, one it has no authority on.

use bazhen_core::roles::RoleBook;
use bazhen_core::task::{TaskRefused, granting_assignment};
use bazhen_daemon::layer::{LayerTx, Unavailable};
use bazhen_protocol::edge::is_task_brief;
use bazhen_protocol::events::TaskCreated;
use bazhen_protocol::ids::{AgentId, AssignmentId, TaskId, kind};
use bazhen_protocol::nullable::Nullable;
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{TaskState, is_task_title};
use bazhen_store::{AppendError, Gated, LayerEvent, OnceError};
use rusqlite::OptionalExtension;
use serde::Serialize;

use super::short_ids::{next_short_id, task_named};
use super::task_events::{fields, int};
use super::task_reads::{TaskReadError, TaskReads};

/// A task the caller asks for, each field already held to the protocol's rules, its title
/// trimmed: the human's, or an agent's, which owns it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewTask {
    pub(crate) caller: Option<AgentId>,
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) brief: String,
    pub(crate) parent: Option<Named<kind::Task>>,
}

/// A brief is text an agent is told: it shows only how long it is.
impl std::fmt::Debug for NewTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewTask")
            .field("caller", &self.caller)
            .field("key", &self.key)
            .field("title", &self.title)
            .field("brief", &self.brief.len())
            .field("parent", &self.parent)
            .finish()
    }
}

/// The request as the TypeScript daemon kept it under its key: its fields after the caller, in
/// the order its schema lists them, the key itself left out.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Kept<'a> {
    caller: Option<&'a str>,
    title: &'a str,
    brief: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assign: Option<&'a Assigning<'a>>,
}

/// The role a request to make a task asks to grant on it, as the request keeps it: the agent as
/// resolved, and the role. The grant itself is the caller's to make, in the same write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Assigning<'a> {
    pub(crate) agent_id: &'a str,
    pub(crate) role: &'a str,
}

/// A task just made, in the write that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MadeTask {
    pub(crate) task_id: TaskId,
    pub(crate) short_id: ShortId,
    /// The `task.created` event's id.
    pub(crate) event: u64,
    /// For an agent's subtask, the assignment on the parent it delegates under; none for one it
    /// makes as the parent's owner, or the human's.
    pub(crate) delegated_from: Option<AssignmentId>,
}

impl NewTask {
    /// The task it is to be part of, by its long id, there or not.
    ///
    /// # Errors
    ///
    /// [`CreateTaskError::NoParent`] for a short id no task has; `SQLite`'s.
    pub(crate) fn parent_in(&self, gated: &Gated<'_>) -> Result<Option<TaskId>, CreateTaskError> {
        let Some(named) = &self.parent else {
            return Ok(None);
        };
        let found = task_named(gated, named)?;
        Ok(Some(found.ok_or_else(|| {
            CreateTaskError::NoParent(named.to_string())
        })?))
    }

    /// The text a repeat of this request must match when it also asks for `assign`.
    ///
    /// # Errors
    ///
    /// `serde_json`'s, which a struct of strings never meets.
    pub(crate) fn request_text_assigning(
        &self,
        assign: Option<&Assigning<'_>>,
    ) -> serde_json::Result<String> {
        serde_json::to_string(&Kept {
            caller: self.caller.as_ref().map(AgentId::as_str),
            title: &self.title,
            brief: &self.brief,
            parent_task_id: self.parent.as_ref().map(ToString::to_string),
            assign,
        })
    }
}

/// Why a task wasn't made.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CreateTaskError {
    #[error("no task {0}")]
    NoParent(String),
    /// The calling agent is gone, or was never there.
    #[error("no agent {0} that is open")]
    NoCaller(String),
    /// The parent is done or cancelled.
    #[error("the parent task is {0}")]
    ParentClosed(String),
    /// An agent's subtask under a parent it neither owns nor holds a role on that grants.
    #[error(transparent)]
    Refused(TaskRefused),
    #[error(transparent)]
    Read(#[from] TaskReadError),
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for CreateTaskError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

/// Makes `task` in `tx`, before any grant. An agent's subtask is a delegation, which needs the
/// authority delegating would: it is made under the assignment on the parent that grants, which
/// `granting_assignment` picks, and is refused one where the agent has none and doesn't own the
/// parent. Who made it is kept with it as its event names its maker: the agent, or the human as
/// `human`. `given_to` is the agent the same write gives it to, if any, whose project is the
/// task's where neither its maker nor its parent has one.
///
/// # Errors
///
/// [`CreateTaskError`]; the write is rolled back then.
pub(crate) fn create_task(
    tx: &LayerTx<'_>,
    task: &NewTask,
    given_to: Option<&str>,
    book: &RoleBook,
) -> Result<MadeTask, CreateTaskError> {
    if let Some(caller) = &task.caller
        && !open(tx, caller)?
    {
        return Err(CreateTaskError::NoCaller(caller.as_str().to_owned()));
    }
    let mut delegated_from = None;
    let parent = task.parent_in(tx)?;
    if let Some(parent) = &parent {
        let view = TaskReads(tx)
            .task_view(parent)?
            .ok_or_else(|| CreateTaskError::NoParent(parent.as_str().to_owned()))?;
        if view.state != TaskState::Open {
            return Err(CreateTaskError::ParentClosed(
                view.state.as_str().to_owned(),
            ));
        }
        delegated_from = granting_assignment(&view, task.caller.as_ref(), book)
            .map_err(CreateTaskError::Refused)?
            .map(|from| from.id.clone());
    }
    // As the TypeScript projection parsed it: a title or brief it would refuse is a bug in
    // whatever asked, and nothing of it is recorded.
    if !is_task_title(&task.title) || !is_task_brief(&task.brief) {
        return Err(AppendError::Refused {
            event: "task.created",
            reason: "its title or brief isn't one a task holds".to_owned(),
        }
        .into());
    }
    let id: TaskId = tx.mint()?;
    let payload = TaskCreated {
        title: task.title.clone(),
        brief: task.brief.clone(),
        owner_agent_id: task.caller.clone(),
        parent_task_id: parent,
        delegated_from: delegated_from
            .clone()
            .map_or(Nullable::Null, Nullable::Value),
    };
    let maker = task.caller.as_ref().map_or("human", AgentId::as_str);
    let (event, short_id) = record_created(tx, &id, &payload, maker, given_to)?;
    Ok(MadeTask {
        task_id: id,
        short_id,
        event,
        delegated_from,
    })
}

/// Appends `task.created` for the task `id`, made by `maker` as its event names it, and lays down
/// its row, in the project of the agent that made it, else in its parent's, else in that of the
/// agent it is `given_to`; answers the event's id and the short id it gave the task.
///
/// # Errors
///
/// [`AppendError`] when the event or its row can't be written; the write is rolled back then.
pub(crate) fn record_created(
    tx: &LayerTx<'_>,
    id: &TaskId,
    payload: &TaskCreated,
    maker: &str,
    given_to: Option<&str>,
) -> Result<(u64, ShortId), AppendError> {
    let mut project = match agent_project(tx, maker)? {
        Some(project) => Some(project),
        None => match &payload.parent_task_id {
            Some(parent) => tx
                .query_row(
                    "SELECT project FROM tasks WHERE id = ?",
                    [parent.as_str()],
                    |row| row.get(0),
                )
                .optional()?
                .flatten(),
            None => None,
        },
    };
    if let (None, Some(agent)) = (&project, given_to) {
        project = agent_project(tx, agent)?;
    }
    let short_id = next_short_id(tx, project.as_deref())?;
    let event = tx
        .append(&LayerEvent {
            kind: "task.created",
            entity_id: id.as_str().to_owned(),
            payload: fields(payload)?,
        })?
        .id;
    tx.execute(
        "INSERT INTO tasks (id, title, brief, state, owner_agent_id, parent_task_id,
           delegated_from, created_event_id, updated_event_id, created_by, project,
           short_prefix, short_number)
         VALUES (?, ?, ?, 'open', ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            id.as_str(),
            &payload.title,
            &payload.brief,
            payload.owner_agent_id.as_ref().map(AgentId::as_str),
            payload.parent_task_id.as_ref().map(TaskId::as_str),
            payload.delegated_from.value().map(AssignmentId::as_str),
            int(event)?,
            int(event)?,
            maker,
            project,
            short_id.prefix(),
            short_id.number(),
        ),
    )?;
    Ok((event, short_id))
}

/// The project `agent` was launched in; none for one in no project, or one the store doesn't know.
pub(crate) fn agent_project(gated: &Gated<'_>, agent: &str) -> rusqlite::Result<Option<String>> {
    let project = gated.reads().agent_project(agent)?;
    Ok(project.filter(|project| !project.is_empty()))
}

/// Whether `agent` can act: it is known, and not closing or gone.
pub(crate) fn open(gated: &Gated<'_>, agent: &AgentId) -> rusqlite::Result<bool> {
    let state = gated.reads().agent_state(agent.as_str())?;
    Ok(state
        .as_deref()
        .is_some_and(|s| !matches!(s, "closing" | "closed" | "failed" | "lost")))
}

#[cfg(test)]
mod tests {
    use bazhen_daemon::testing::Daemon;
    use serde_json::Value;

    use bazhen_daemon::layer::ActingCore;
    use bazhen_protocol::tasks::CreateTaskResponse;

    use super::*;
    use crate::testing::{acting, daemon, hides_the_secret, latest_event, on_store, system};

    /// Makes `task` for its caller through `acting`, the caller's handle, as `POST /v1/tasks` makes
    /// one it is asked to assign no one, or answers what its key was first answered. An agent that can't act, closing or gone, makes none. A key first used for
    /// another request is refused naming the key as the caller gave it.
    ///
    /// # Errors
    ///
    /// [`CreateTaskError`]; nothing is recorded then.
    async fn create(
        acting: &ActingCore,
        task: NewTask,
        book: RoleBook,
    ) -> Result<CreateTaskResponse, CreateTaskError> {
        let request = task.request_text_assigning(None)?;
        let key = task.key.clone();
        acting
            .once(&key, &request, move |tx| {
                let made = create_task(tx, &task, None, &book)?;
                Ok(CreateTaskResponse {
                    short_id: Some(made.short_id),
                    task_id: made.task_id,
                    assignment_id: None,
                    event_ids: vec![made.event],
                })
            })
            .await?
            .map_err(|err| match err {
                // The key as the caller gave it, as the core named it, not as the layer keeps it.
                CreateTaskError::Once(OnceError::Conflict(_)) => OnceError::Conflict(key).into(),
                err => err,
            })
    }

    fn fixture() -> Value {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/protocol/fixtures/store/events.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn asked(request: &Value) -> NewTask {
        NewTask {
            caller: None,
            key: request["idempotencyKey"].as_str().unwrap().to_owned(),
            title: request["title"].as_str().unwrap().trim().to_owned(),
            brief: request["brief"].as_str().unwrap().to_owned(),
            parent: request["parentTaskId"]
                .as_str()
                .map(|id| Named::parse(id).unwrap()),
        }
    }

    fn task(key: &str, caller: Option<&AgentId>) -> NewTask {
        NewTask {
            caller: caller.cloned(),
            key: key.to_owned(),
            title: "T".to_owned(),
            brief: "b".to_owned(),
            parent: None,
        }
    }

    fn made(daemon: &Daemon, task: &NewTask) -> Result<CreateTaskResponse, CreateTaskError> {
        let acting = acting(daemon, task.caller.as_ref());
        daemon
            .runtime
            .block_on(create(&acting, task.clone(), RoleBook::new(Vec::new())))
    }

    /// The request kept under the store's `key`.
    fn kept_request(daemon: &Daemon, key: &str) -> String {
        let key = key.to_owned();
        on_store(daemon, move |store| {
            let kept: String = store
                .write(|w| {
                    w.connection().query_row(
                        "SELECT response FROM idempotency_keys WHERE key = ?",
                        [&key],
                        |row| row.get(0),
                    )
                })
                .unwrap();
            let kept: Value = serde_json::from_str(&kept).unwrap();
            kept["request"].as_str().unwrap().to_owned()
        })
    }

    /// Who made task `task`, as its row keeps it, and its owner.
    fn made_by(daemon: &Daemon, task: &TaskId) -> (String, Option<String>) {
        let task = task.clone();
        daemon
            .runtime
            .block_on(system(daemon).read(move |db| {
                db.query_row(
                    "SELECT created_by, owner_agent_id FROM tasks WHERE id = ?",
                    [task.as_str()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            }))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn keeps_each_request_as_the_typescript_daemon_recorded_it() {
        let log = &fixture()["log"];
        let recorded: Vec<(String, String)> = log["tables"]["idempotency_keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let kept: Value = serde_json::from_str(row["response"].as_str().unwrap()).unwrap();
                let request = kept["request"].as_str().unwrap().to_owned();
                (row["key"].as_str().unwrap().to_owned(), request)
            })
            .collect();
        for request in log["requests"].as_array().unwrap() {
            let task = asked(request);
            let expected = &recorded.iter().find(|(key, _)| *key == task.key).unwrap().1;
            assert_eq!(task.request_text_assigning(None).unwrap(), *expected);
        }
        let daemon = daemon();
        let parent = asked(&log["requests"][0]);
        made(&daemon, &parent).unwrap();
        assert_eq!(
            kept_request(&daemon, &format!("layer:work:once:{}", parent.key)),
            parent.request_text_assigning(None).unwrap()
        );
    }

    #[test]
    fn answers_a_key_the_core_kept_for_the_same_request_as_it_answered_it() {
        let daemon = daemon();
        let parent = asked(&fixture()["log"]["requests"][0]);
        let answered = CreateTaskResponse {
            task_id: TaskId::mint(1, [7; 16]),
            short_id: None,
            assignment_id: None,
            event_ids: vec![1],
        };
        let (key, request, response) = (
            parent.key.clone(),
            parent.request_text_assigning(None).unwrap(),
            answered.clone(),
        );
        on_store(&daemon, move |store| {
            store
                .write(|w| w.answered(&key, &request, &response))
                .unwrap();
        });
        let before = latest_event(&daemon);
        let other = NewTask {
            brief: "else".to_owned(),
            ..parent.clone()
        };
        assert_eq!(made(&daemon, &parent).unwrap(), answered);
        assert!(matches!(
            made(&daemon, &other),
            Err(CreateTaskError::Once(OnceError::Conflict(_)))
        ));
        assert_eq!(latest_event(&daemon), before);
    }

    #[test]
    fn makes_a_task_once_per_key_and_refuses_the_key_for_another_request() {
        let daemon = daemon();
        let task = asked(&fixture()["log"]["requests"][0]);
        let first = made(&daemon, &task).unwrap();
        let after = latest_event(&daemon);
        assert_eq!(
            (first.assignment_id.as_ref(), first.event_ids.as_slice()),
            (None, &[after][..])
        );
        assert_eq!(made(&daemon, &task).unwrap(), first);
        let other = NewTask {
            brief: "else".to_owned(),
            ..task
        };
        assert!(matches!(
            made(&daemon, &other),
            Err(CreateTaskError::Once(OnceError::Conflict(key))) if key == "create parent"
        ));
        assert_eq!(latest_event(&daemon), after);
    }

    #[test]
    fn refuses_a_parent_that_isnt_there_or_isnt_open_and_records_nothing() {
        let daemon = daemon();
        let parent = made(&daemon, &asked(&fixture()["log"]["requests"][0]))
            .unwrap()
            .task_id;
        let under = |key: &str, parent: &TaskId| NewTask {
            parent: Some(Named::Long(parent.clone())),
            ..task(key, None)
        };
        let missing = TaskId::mint(1, [9; 16]);
        assert!(matches!(
            made(&daemon, &under("a", &missing)),
            Err(CreateTaskError::NoParent(id)) if id == missing.as_str()
        ));
        let done = parent.clone();
        daemon
            .runtime
            .block_on(system(&daemon).write(move |tx| {
                tx.execute(
                    "UPDATE tasks SET state = 'done' WHERE id = ?",
                    [done.as_str()],
                )
            }))
            .unwrap()
            .unwrap();
        let before = latest_event(&daemon);
        let refused = made(&daemon, &under("b", &parent));
        assert!(
            matches!(refused, Err(CreateTaskError::ParentClosed(ref state)) if state == "done"),
            "{refused:?}"
        );
        assert_eq!(latest_event(&daemon), before);
        let keys: i64 = on_store(&daemon, |store| {
            store
                .write(|w| {
                    w.connection().query_row(
                        "SELECT count(*) FROM idempotency_keys WHERE key LIKE 'layer:work:%'",
                        (),
                        |row| row.get(0),
                    )
                })
                .unwrap()
        });
        assert_eq!(keys, 1);
    }

    #[test]
    fn makes_an_agents_task_owned_by_it_and_none_for_an_agent_that_cant_act() {
        let daemon = daemon();
        let mine = made(&daemon, &task("mine", Some(&daemon.to)))
            .unwrap()
            .task_id;
        assert_eq!(
            made_by(&daemon, &mine),
            (
                daemon.to.as_str().to_owned(),
                Some(daemon.to.as_str().to_owned())
            )
        );
        assert_eq!(
            kept_request(&daemon, "layer:work:once:mine"),
            format!(
                r#"{{"caller":"{}","title":"T","brief":"b"}}"#,
                daemon.to.as_str()
            )
        );
        daemon.try_set_state(&daemon.peer, "closing").unwrap();
        let unknown = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a4").unwrap();
        let before = latest_event(&daemon);
        for (key, caller) in [("closing", daemon.peer.clone()), ("unknown", unknown)] {
            let refused = made(&daemon, &task(key, Some(&caller)));
            assert!(
                matches!(&refused, Err(CreateTaskError::NoCaller(id)) if id == caller.as_str()),
                "{refused:?}"
            );
        }
        daemon.try_set_state(&daemon.to, "lost").unwrap();
        let after_lost = latest_event(&daemon);
        assert!(matches!(
            made(&daemon, &task("lost", Some(&daemon.to))),
            Err(CreateTaskError::NoCaller(_))
        ));
        assert_eq!(
            (latest_event(&daemon), before <= after_lost),
            (after_lost, true)
        );
    }

    #[test]
    fn reads_a_brief_as_written_by_whoever_made_the_task_whoever_owns_it_now() {
        let daemon = daemon();
        let humans = made(&daemon, &task("human", None)).unwrap().task_id;
        let agents = made(&daemon, &task("agent", Some(&daemon.to)))
            .unwrap()
            .task_id;
        let moved = agents.clone();
        daemon
            .runtime
            .block_on(
                system(&daemon).write(move |tx| {
                    super::super::task_verbs::change_owner(tx, &moved, None, None)
                }),
            )
            .unwrap()
            .unwrap();
        assert_eq!(made_by(&daemon, &humans).0, "human");
        let missing = TaskId::mint(1, [9; 16]);
        let to = daemon.to.clone();
        let authors = daemon
            .runtime
            .block_on(system(&daemon).read(move |db| {
                let reads = TaskReads(db);
                Ok((
                    reads.brief_author(&humans).unwrap(),
                    reads.brief_author(&agents).unwrap(),
                    reads.brief_author(&missing).is_err(),
                ))
            }))
            .unwrap()
            .unwrap();
        assert_eq!(authors, (None, Some(to), true));
    }

    #[test]
    fn a_task_to_store_shows_how_long_its_brief_is_but_never_the_brief() {
        let task = NewTask {
            caller: None,
            key: "k1".to_owned(),
            title: "Port events".to_owned(),
            brief: "export TOKEN=s3cret".to_owned(),
            parent: None,
        };
        hides_the_secret(&task, &["brief: 19", "Port events"]);
    }
}
