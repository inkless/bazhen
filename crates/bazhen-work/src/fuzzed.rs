//! What the layer's fuzz targets drive, as values of their own: the crate's decoders read into
//! types it keeps to itself.

/// A task a `POST /v1/tasks` body asks for, as the route takes it.
#[derive(Debug)]
pub struct Asked {
    /// Its idempotency key.
    pub key: String,
    /// Its title, trimmed.
    pub title: String,
    /// The JSON a repeat of the request must match.
    pub kept: String,
}

/// The task `body` asks for, read as `POST /v1/tasks` reads it; `None` for a body the route
/// refuses.
///
/// # Errors
///
/// `serde_json`'s, should the task taken not be kept as JSON.
pub fn asked(body: &[u8]) -> serde_json::Result<Option<Asked>> {
    let Ok((task, _)) = crate::tasks::asked(body) else {
        return Ok(None);
    };
    let kept = task.request_text(None)?;
    Ok(Some(Asked {
        key: task.key,
        title: task.title,
        kept,
    }))
}

/// The note `body` gives with a task to open again, read as `POST /v1/tasks/{id}/reopen` reads
/// it: `None` for a body the route refuses, or one without a note.
pub fn note_reopening(body: &[u8]) -> Option<String> {
    bazhen_protocol::edge::edge::<crate::ReopenTaskRequest>(body)
        .ok()?
        .note
}

/// The idempotency key and the folder, if any, that `body` starts an agent on a task with, read as
/// `POST /v1/tasks/{id}/start` reads it: `None` for a body the route refuses.
pub fn starting(body: &[u8]) -> Option<(String, Option<String>)> {
    bazhen_protocol::edge::edge::<crate::StartTaskRequest>(body)
        .ok()
        .map(|req| (req.idempotency_key, req.cwd))
}

/// The tasks `body` has a task wait for, read as `POST /v1/tasks/{id}/set` reads it: `None` for a
/// body the route refuses, or one that leaves what it waits for.
pub fn waiting_for(body: &[u8]) -> Option<Vec<String>> {
    let set = bazhen_protocol::edge::edge::<crate::SetTaskRequest>(body).ok()?;
    let waits_on = set.waits_on?;
    Some(waits_on.iter().map(ToString::to_string).collect())
}

/// The answer `body` gives to a question, read as `POST /v1/escalations/{id}/answer` reads it:
/// `None` for a body the route refuses.
pub fn answering(body: &[u8]) -> Option<String> {
    bazhen_protocol::edge::edge::<crate::AnswerEscalationRequest>(body)
        .ok()
        .map(|req| req.body)
}

/// The agent `body` passes a question to, read as `POST /v1/escalations/{id}/pass` reads it: `None`
/// for a body the route refuses, or one that passes it to the human.
pub fn passing(body: &[u8]) -> Option<String> {
    bazhen_protocol::edge::edge::<crate::PassEscalationRequest>(body)
        .ok()?
        .agent_id
        .map(|agent| agent.as_str().to_owned())
}

/// What a body asks of the projects: its idempotency key and, for one that makes a project, the
/// project's name.
#[derive(Debug)]
pub struct AskedOfProjects {
    pub key: String,
    pub name: Option<String>,
}

/// Whether `text` is a project's id.
pub fn is_project_id(text: &str) -> bool {
    crate::projects::ProjectId::parse(text).is_some()
}

/// `body` read as each of the routes under `POST /v1/projects` reads it, for those that take it.
pub fn asked_of_projects(body: &[u8]) -> Vec<AskedOfProjects> {
    use crate::projects::{
        ChangeProjectFolderRequest, ChooseProjectPrefixRequest, CreateProjectRequest,
        ForgetProjectRequest, MoveProjectRequest,
    };
    use bazhen_protocol::edge::edge;

    let create = edge::<CreateProjectRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: Some(req.name),
    });
    let folder = edge::<ChangeProjectFolderRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: None,
    });
    let prefix = edge::<ChooseProjectPrefixRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: None,
    });
    let moved = edge::<MoveProjectRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: None,
    });
    let forget = edge::<ForgetProjectRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: None,
    });
    [create, folder, prefix, moved, forget]
        .into_iter()
        .filter_map(Result::ok)
        .collect()
}
