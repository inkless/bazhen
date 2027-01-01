//! What the layer's fuzz targets drive, as values of their own: the crate's decoders read into
//! types it keeps to itself.

use bazhen_protocol::ids::LinkId;

use crate::task_verbs::link::GivenLabel;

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

/// The address `body` links a task to, and the words it says of it, its name and its labels: read as
/// `POST /v1/tasks/{id}/link` reads it. `None` for a body the route refuses.
pub fn linking(body: &[u8]) -> Option<(String, Vec<String>)> {
    let link = bazhen_protocol::edge::edge::<crate::LinkTaskRequest>(body).ok()?;
    Some((link.address, words(link.name, link.labels)))
}

/// The words each answer says, read as what the links script prints of a link: its id, then `rest`.
pub fn answered(rest: &str) -> Vec<Vec<String>> {
    let id = LinkId::mint(1, [7; 16]);
    let (said, _) = crate::link_script::answers(&format!("{{\"id\": \"{id}\", {rest}"), &[&id]);
    let answers = said.into_values();
    answers.map(|it| words(it.name, it.labels)).collect()
}

/// What `bazhen tasks links check` says of `printed`, and whether every line of it can be used.
pub fn checked(printed: &str) -> (String, bool) {
    crate::link_script::checked(printed)
}

/// The idempotency key and the address that `body` says a page was opened with, read as
/// `POST /v1/notebook-opened` reads it: `None` for a body the route refuses.
pub fn opening(body: &[u8]) -> Option<(String, String)> {
    let asked = bazhen_protocol::edge::edge::<crate::OpenNotebookRequest>(body).ok()?;
    Some((asked.idempotency_key, asked.address))
}

/// The idempotency key and the address that `body` pins a file with, or unpins it, read as
/// `POST /v1/notebook-pins` reads it: `None` for a body the route refuses.
pub fn pinning(body: &[u8]) -> Option<(String, String)> {
    let asked = bazhen_protocol::edge::edge::<crate::PinNotebookRequest>(body).ok()?;
    Some((asked.idempotency_key, asked.address))
}

/// Whether `body` says that a page a plugin makes was asked for by its button, read as
/// `POST /v1/notebook-made/{path}` reads it: `None` for a body the route refuses.
pub fn asking_for_a_page(body: &[u8]) -> Option<bool> {
    let asked = bazhen_protocol::edge::edge::<crate::AskMadePageRequest>(body).ok()?;
    Some(asked.pressed)
}

/// The answers `body` sends about a page, read as `POST /v1/notebook-answers` reads it: `None` for a
/// body the route refuses.
pub fn answering(body: &[u8]) -> Option<crate::AnswerPageRequest> {
    bazhen_protocol::edge::edge(body).ok()
}

/// The idempotency key and the folder that `body` says an agent keeps its notes in, read as
/// `POST /v1/agents/{id}/notes-folder` reads it: `None` for a body the route refuses.
pub fn keeping_notes(body: &[u8]) -> Option<(String, Option<String>)> {
    let asked = bazhen_protocol::edge::edge::<crate::SetAgentNotesFolderRequest>(body).ok()?;
    Some((asked.idempotency_key, asked.folder))
}

fn words(name: Option<String>, labels: Option<Vec<GivenLabel>>) -> Vec<String> {
    let labels = labels.into_iter().flatten().map(|label| label.text);
    name.into_iter().chain(labels).collect()
}

/// A file's page as a search reads it: its lines, which of them are its headings, and what it calls
/// itself.
#[derive(Debug)]
pub struct Page {
    pub lines: Vec<String>,
    pub headings: Vec<usize>,
    pub title: Option<String>,
}

/// What a file named `name` that holds `text` says to a search, and the line that search shows of it
/// for `find`, should it have the words.
pub fn searched(name: &str, text: &str, find: &str) -> (Page, Option<String>) {
    crate::search::searched(name, text, find)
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
        ForgetProjectRequest, MoveProjectRequest, SetProjectRequest, SetProjectWorktreesRequest,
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
    let worktrees = edge::<SetProjectWorktreesRequest>(body).map(|req| AskedOfProjects {
        key: req.idempotency_key,
        name: None,
    });
    let set = edge::<SetProjectRequest>(body).map(|req| AskedOfProjects {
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
    [create, folder, prefix, worktrees, set, moved, forget]
        .into_iter()
        .filter_map(Result::ok)
        .collect()
}
