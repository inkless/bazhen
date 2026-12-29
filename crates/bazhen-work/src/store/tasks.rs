//! Tasks made by request: once per idempotency key, and refused under a parent that isn't there or
//! isn't open.

use bazhen_daemon::layer::{LayerTx, Unavailable};
use bazhen_protocol::edge::is_task_brief;
use bazhen_protocol::events::TaskCreated;
use bazhen_protocol::ids::{AgentId, TaskId, kind};
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_protocol::tasks::{Launch, TaskState, is_task_title};
use bazhen_store::{AppendError, Gated, LayerEvent, OnceError};
use serde::Serialize;

use super::projects::{all, labelled, name_key, spelled};
use super::short_ids::{next_short_id, task_named};
use super::task_events::{fields, int};
use super::task_reads::{TaskReadError, TaskReads};
use crate::starts_in::unknown;

/// A task the caller asks for, each field already held to the protocol's rules, its title
/// trimmed: the human's or an agent's.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewTask {
    pub(crate) caller: Option<AgentId>,
    pub(crate) key: String,
    pub(crate) title: String,
    pub(crate) brief: String,
    pub(crate) parent: Option<Named<kind::Task>>,
    /// The project its maker names for it, in any case.
    pub(crate) asked: Option<String>,
    /// The folder its maker makes it in, a full path.
    pub(crate) cwd: Option<String>,
    /// The project it is in when none is asked for and neither its maker nor its parent is in one:
    /// that of the agent it is started on, or for a person of `cwd`.
    pub(crate) project: Option<String>,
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
            .field("asked", &self.asked)
            .field("cwd", &self.cwd)
            .field("project", &self.project)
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
    launch: Option<&'a Launch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<&'a str>,
}

/// A task just made, in the write that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MadeTask {
    pub(crate) task_id: TaskId,
    pub(crate) short_id: ShortId,
    /// The project it is in, if any.
    pub(crate) project: Option<String>,
    /// The `task.created` event's id.
    pub(crate) event: u64,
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

    /// The folder a person makes it in, where nothing else says its project.
    pub(crate) fn folder(&self) -> Option<&str> {
        let said = self.caller.is_some() || self.asked.is_some() || self.parent.is_some();
        self.cwd.as_deref().filter(|_| !said)
    }

    /// The text a repeat of this request must match, when it asks for `launch` too.
    ///
    /// # Errors
    ///
    /// `serde_json`'s, which a struct of strings never meets.
    pub(crate) fn request_text(&self, launch: Option<&Launch>) -> serde_json::Result<String> {
        serde_json::to_string(&Kept {
            caller: self.caller.as_ref().map(AgentId::as_str),
            title: &self.title,
            brief: &self.brief,
            parent_task_id: self.parent.as_ref().map(ToString::to_string),
            launch,
            project: self.asked.as_deref(),
            cwd: self.cwd.as_deref(),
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
    /// No project has the name asked for; the text says which there are.
    #[error("{0}")]
    NoProject(String),
    #[error(
        "the parent task is in the project {parents}, so a part of it can't be made in {asked}"
    )]
    NotTheParents { parents: String, asked: String },
    /// An agent asked for a project its task isn't in.
    #[error(
        "an agent's task is in its own project, or else its parent task's: this one is in {of}, \
         not {asked}"
    )]
    NotTheAgents { of: String, asked: String },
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

/// Makes `task` in `tx`, before any grant. Who made it is kept with it as its event names its
/// maker: the agent, or the human as `human`.
///
/// # Errors
///
/// [`CreateTaskError`]; the write is rolled back then.
pub(crate) fn create_task(tx: &LayerTx<'_>, task: &NewTask) -> Result<MadeTask, CreateTaskError> {
    if let Some(caller) = &task.caller
        && !open(tx, caller)?
    {
        return Err(CreateTaskError::NoCaller(caller.as_str().to_owned()));
    }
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
    }
    let project = match project_of(tx, task, parent.as_ref())? {
        Some(project) => Some(project),
        // It may have been forgotten since it was found.
        None => labelled(tx, task.project.clone())?,
    };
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
        parent_task_id: parent,
    };
    let maker = task.caller.as_ref().map_or("human", AgentId::as_str);
    let (event, short_id) = record_created(tx, &id, &payload, maker, project.as_deref())?;
    Ok(MadeTask {
        task_id: id,
        short_id,
        project,
        event,
    })
}

/// The project `task`, a part of `parent` if of any, is in by what it asks for, who makes it and
/// what it is part of: the one it names, else its maker's, else its parent's; none where none says.
/// A part is in its parent's project, if that is in one, and an agent names only the one its task
/// would be in without.
///
/// # Errors
///
/// [`CreateTaskError`] for a project that isn't there, or that the task can't be in; `SQLite`'s.
pub(crate) fn project_of(
    gated: &Gated<'_>,
    task: &NewTask,
    parent: Option<&TaskId>,
) -> Result<Option<String>, CreateTaskError> {
    let own = match &task.caller {
        Some(agent) => agent_project(gated, agent.as_str())?,
        None => None,
    };
    let parents = match parent {
        Some(parent) => labelled(gated, TaskReads(gated).project(parent)?)?,
        None => None,
    };
    let Some(name) = &task.asked else {
        return Ok(own.or(parents));
    };
    let Some(asked) = spelled(gated, name)? else {
        return Err(CreateTaskError::NoProject(unknown(name, &all(gated)?)));
    };
    let other = |project: &String| name_key(project) != name_key(&asked);
    if let Some(parents) = parents.clone().filter(other) {
        return Err(CreateTaskError::NotTheParents { parents, asked });
    }
    let of = own.or(parents);
    if task.caller.is_some() && of.as_ref().is_none_or(other) {
        let of = of.unwrap_or_else(|| "no project".to_owned());
        return Err(CreateTaskError::NotTheAgents { of, asked });
    }
    Ok(Some(asked))
}

/// Appends `task.created` for the task `id`, made by `maker` as its event names it, and lays down
/// its row, in `project`; answers the event's id and the short id it gave the task.
///
/// # Errors
///
/// [`AppendError`] when the event or its row can't be written; the write is rolled back then.
pub(crate) fn record_created(
    tx: &LayerTx<'_>,
    id: &TaskId,
    payload: &TaskCreated,
    maker: &str,
    project: Option<&str>,
) -> Result<(u64, ShortId), AppendError> {
    let short_id = next_short_id(tx, project)?;
    let event = tx
        .append(&LayerEvent {
            kind: "task.created",
            entity_id: id.as_str().to_owned(),
            payload: fields(payload)?,
        })?
        .id;
    tx.execute(
        "INSERT INTO tasks (id, title, brief, state, parent_task_id,
           created_event_id, updated_event_id, created_by, project,
           short_prefix, short_number)
         VALUES (?, ?, ?, 'open', ?, ?, ?, ?, ?, ?, ?)",
        (
            id.as_str(),
            &payload.title,
            &payload.brief,
            payload.parent_task_id.as_ref().map(TaskId::as_str),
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

/// The project `agent` was launched in; none for one in no project or in one forgotten since, or
/// one the store doesn't know.
pub(crate) fn agent_project(gated: &Gated<'_>, agent: &str) -> rusqlite::Result<Option<String>> {
    labelled(gated, gated.reads().agent_project(agent)?)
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
    /// one with no agent to start, or answers what its key was first answered. An agent that can't
    /// act, closing or gone, makes none. A key first used for another request is refused naming the
    /// key as the caller gave it.
    ///
    /// # Errors
    ///
    /// [`CreateTaskError`]; nothing is recorded then.
    async fn create(
        acting: &ActingCore,
        task: NewTask,
    ) -> Result<CreateTaskResponse, CreateTaskError> {
        let request = task.request_text(None)?;
        let key = task.key.clone();
        acting
            .once(&key, &request, move |tx| {
                let made = create_task(tx, &task)?;
                Ok(CreateTaskResponse {
                    short_id: Some(made.short_id),
                    project: Some(made.project.unwrap_or_default()),
                    task_id: made.task_id,
                    assignment_id: None,
                    agent_id: None,
                    event_ids: vec![made.event],
                    notice: None,
                    model: None,
                    effort: None,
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
            asked: None,
            cwd: None,
            project: None,
        }
    }

    fn task(key: &str, caller: Option<&AgentId>) -> NewTask {
        NewTask {
            caller: caller.cloned(),
            key: key.to_owned(),
            title: "T".to_owned(),
            brief: "b".to_owned(),
            parent: None,
            asked: None,
            cwd: None,
            project: None,
        }
    }

    fn made(daemon: &Daemon, task: &NewTask) -> Result<CreateTaskResponse, CreateTaskError> {
        let acting = acting(daemon, task.caller.as_ref());
        daemon.runtime.block_on(create(&acting, task.clone()))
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

    /// Who made task `task`, as its row keeps it.
    fn made_by(daemon: &Daemon, task: &TaskId) -> String {
        let task = task.clone();
        daemon
            .runtime
            .block_on(system(daemon).read(move |db| {
                db.query_row(
                    "SELECT created_by FROM tasks WHERE id = ?",
                    [task.as_str()],
                    |row| row.get(0),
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
            assert_eq!(task.request_text(None).unwrap(), *expected);
        }
        let daemon = daemon();
        let parent = asked(&log["requests"][0]);
        made(&daemon, &parent).unwrap();
        assert_eq!(
            kept_request(&daemon, &format!("layer:work:once:{}", parent.key)),
            parent.request_text(None).unwrap()
        );
    }

    #[test]
    fn answers_a_key_the_core_kept_for_the_same_request_as_it_answered_it() {
        let daemon = daemon();
        let parent = asked(&fixture()["log"]["requests"][0]);
        let answered = CreateTaskResponse {
            task_id: TaskId::mint(1, [7; 16]),
            short_id: None,
            project: None,
            assignment_id: None,
            agent_id: None,
            event_ids: vec![1],
            notice: None,
            model: None,
            effort: None,
        };
        let (key, request, response) = (
            parent.key.clone(),
            parent.request_text(None).unwrap(),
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
    fn keeps_the_agent_that_made_a_task_and_makes_none_for_an_agent_that_cant_act() {
        let daemon = daemon();
        let mine = made(&daemon, &task("mine", Some(&daemon.to)))
            .unwrap()
            .task_id;
        assert_eq!(made_by(&daemon, &mine), daemon.to.as_str());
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
    fn reads_a_brief_as_written_by_whoever_made_the_task() {
        let daemon = daemon();
        let humans = made(&daemon, &task("human", None)).unwrap().task_id;
        let agents = made(&daemon, &task("agent", Some(&daemon.to)))
            .unwrap()
            .task_id;
        assert_eq!(made_by(&daemon, &humans), "human");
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
            asked: None,
            cwd: None,
            project: None,
        };
        hides_the_secret(&task, &["brief: 19", "Port events"]);
    }
}
