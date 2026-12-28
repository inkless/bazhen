//! The projects' rows: made, given another folder or place and forgotten, each once per idempotency key
//! and each recording its event. One row is no project's: that of No project, for its place in the
//! human's order alone. It has an empty name and folder, and nothing but a move finds it.

use bazhen_daemon::layer::{ActingCore, LayerTx, Unavailable};
use bazhen_protocol::events::{
    FolderChanged, FolderNamed, Noted, PlaceChanged, PrefixChosen, WorktreesSet,
};
use bazhen_protocol::short_ids::is_chosen_prefix;
use bazhen_store::{AppendError, Gated, LayerEvent, OnceError, Recorded};
use rusqlite::OptionalExtension;
use serde::Serialize;

use super::short_ids::{current_prefix, take_prefix};
use super::task_events::fields;
use crate::projects::{ProjectCommandResponse, ProjectId};

/// What the human asks of their projects, each folder already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectChange {
    Create {
        name: String,
        folder: String,
        prefix: Option<String>,
        worktrees: bool,
    },
    SetFolder {
        project: String,
        folder: String,
    },
    ChoosePrefix {
        project: String,
        prefix: String,
    },
    SetWorktrees {
        project: String,
        worktrees: bool,
    },
    /// Each that is given, or none of them: the folder as it was found, or why it wasn't.
    Set {
        project: String,
        folder: Option<Result<String, String>>,
        prefix: Option<String>,
        worktrees: Option<bool>,
    },
    /// `before` is a project's id; none for the end.
    Move {
        project: String,
        before: Option<String>,
    },
    Forget {
        project: String,
    },
}

/// What is wrong with a field of [`ProjectChange::Set`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum WrongField {
    #[error("{0}")]
    Folder(String),
    #[error("use 2 to 4 of the letters A to Z")]
    Prefix,
    /// As [`ProjectError::PrefixTaken`].
    #[error("{prefix} is already used by {by}")]
    PrefixTaken { prefix: String, by: String },
}

impl WrongField {
    /// The field's name in the request.
    pub(crate) const fn field(&self) -> &'static str {
        match self {
            Self::Folder(_) => "folder",
            Self::Prefix | Self::PrefixTaken { .. } => "prefix",
        }
    }
}

/// Why a change to the projects did nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ProjectError {
    /// The name is another project's, in any case: that project's, as it is written.
    #[error("there is a project named {0} already")]
    Taken(String),
    /// The prefix is another project's, or was: that project's name in lower case.
    #[error("{0} is already used by {1}")]
    PrefixTaken(String, String),
    /// Each field that is wrong.
    #[error("{} of what was asked is wrong", .0.len())]
    Wrong(Vec<WrongField>),
    #[error("no project {0}")]
    NoProject(String),
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// A name as no other project's may be: in lower case.
pub(crate) fn name_key(name: &str) -> String {
    name.to_lowercase()
}

/// The id of No project's row, the same in every store.
pub(crate) const NO_PROJECT: &str = "proj_01900000000070008000000000000000";

/// Gives No project its row, after every project, unless it has one.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn place_no_project(tx: &LayerTx<'_>) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO projects (id, name, name_key, folder, created_at, place)
         VALUES (?, '', '', '', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
           (SELECT coalesce(max(place), 0) + 1 FROM projects))",
        [NO_PROJECT],
    )?;
    Ok(())
}

struct Found {
    id: String,
    name: String,
    folder: String,
    worktrees: bool,
}

impl Found {
    /// The project as it is now kept, after `event_ids`.
    fn answer(
        self,
        tx: &LayerTx<'_>,
        event_ids: Vec<u64>,
    ) -> Result<ProjectCommandResponse, ProjectError> {
        Ok(ProjectCommandResponse {
            project_id: self.id,
            prefix: current_prefix(tx, &self.name)?,
            name: self.name,
            folder: self.folder,
            worktrees: self.worktrees,
            event_ids,
        })
    }
}

/// [`find`], where there has to be one.
///
/// # Errors
///
/// [`ProjectError::NoProject`] where it names none.
fn named(gated: &Gated<'_>, reference: &str) -> Result<Found, ProjectError> {
    find(gated, reference)?.ok_or_else(|| ProjectError::NoProject(reference.to_owned()))
}

/// The project `reference` names, by its id or by its name in any case.
fn find(gated: &Gated<'_>, reference: &str) -> rusqlite::Result<Option<Found>> {
    gated
        .query_row(
            "SELECT id, name, folder, worktrees FROM projects
             WHERE (id = ? OR name_key = ?) AND name_key <> ''",
            (reference, name_key(reference)),
            |row| {
                Ok(Found {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    folder: row.get(2)?,
                    worktrees: row.get(3)?,
                })
            },
        )
        .optional()
}

/// A project, by its name and folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) name: String,
    pub(crate) folder: String,
}

/// Every project, in the human's order.
pub(crate) fn all(gated: &Gated<'_>) -> rusqlite::Result<Vec<Named>> {
    gated.query_map(
        "SELECT name, folder FROM projects WHERE name_key <> '' ORDER BY place, name_key",
        (),
        |row| {
            Ok(Named {
                name: row.get(0)?,
                folder: row.get(1)?,
            })
        },
    )
}

/// The project named `name` in any case, as it is written, if there is one.
pub(crate) fn spelled(gated: &Gated<'_>, name: &str) -> rusqlite::Result<Option<String>> {
    gated
        .query_row(
            "SELECT name FROM projects WHERE name_key = ? AND name_key <> ''",
            [name_key(name)],
            |row| row.get(0),
        )
        .optional()
}

/// `label`, what an agent or a task says its project is, where a project has that name still.
pub(crate) fn labelled(
    gated: &Gated<'_>,
    label: Option<String>,
) -> rusqlite::Result<Option<String>> {
    match label {
        Some(label) => Ok(spelled(gated, &label)?.map(|_| label)),
        None => Ok(None),
    }
}

/// The folder of `project`, none where there is no such project or it has none.
pub(crate) fn folder_of(gated: &Gated<'_>, project: &str) -> rusqlite::Result<Option<String>> {
    let found = find(gated, project)?.map(|found| found.folder);
    Ok(found.filter(|folder| !folder.is_empty()))
}

/// Whether an agent started on a task in `project` gets a git worktree: as the project says, or
/// yes in none.
pub(crate) fn gives_worktrees(gated: &Gated<'_>, project: &str) -> rusqlite::Result<bool> {
    Ok(find(gated, project)?.is_none_or(|found| found.worktrees))
}

fn append(
    tx: &LayerTx<'_>,
    kind: &'static str,
    id: &str,
    payload: &impl Serialize,
) -> Result<Recorded, AppendError> {
    tx.append(&LayerEvent {
        kind,
        entity_id: id.to_owned(),
        payload: fields(payload)?,
    })
}

/// What `request` first answered under `key`, if it was made before.
///
/// # Errors
///
/// [`ProjectError::Once`] for a key first used for another request.
pub(crate) async fn answered(
    acting: &ActingCore,
    key: &str,
    request: &str,
) -> Result<Option<ProjectCommandResponse>, ProjectError> {
    let (of, request) = (key.to_owned(), request.to_owned());
    acting
        .write(move |tx| tx.replay(&of, &request))
        .await?
        .map_err(|err| as_given(err.into(), key))
}

/// Makes `change` once for `key`, `request` being what a repeat of it must match.
///
/// # Errors
///
/// [`ProjectError`]; nothing is recorded then.
pub(crate) async fn change(
    acting: &ActingCore,
    key: &str,
    request: &str,
    change: ProjectChange,
) -> Result<ProjectCommandResponse, ProjectError> {
    acting
        .once(key, request, move |tx| made(tx, &change))
        .await?
        .map_err(|err| as_given(err, key))
}

/// `err` naming the key as its caller gave it, not as the layer keeps it.
fn as_given(err: ProjectError, key: &str) -> ProjectError {
    match err {
        ProjectError::Once(OnceError::Conflict(_)) => OnceError::Conflict(key.to_owned()).into(),
        err => err,
    }
}

fn made(tx: &LayerTx<'_>, change: &ProjectChange) -> Result<ProjectCommandResponse, ProjectError> {
    match change {
        ProjectChange::Create {
            name,
            folder,
            prefix,
            worktrees,
        } => create(tx, name, folder, prefix.as_deref(), *worktrees),
        ProjectChange::SetFolder { project, folder } => set_folder(tx, project, folder),
        ProjectChange::ChoosePrefix { project, prefix } => choose_prefix(tx, project, prefix),
        ProjectChange::SetWorktrees { project, worktrees } => {
            set_worktrees(tx, project, *worktrees)
        }
        ProjectChange::Set {
            project,
            folder,
            prefix,
            worktrees,
        } => set(tx, project, folder.as_ref(), prefix.as_deref(), *worktrees),
        ProjectChange::Move { project, before } => move_before(tx, project, before.as_deref()),
        ProjectChange::Forget { project } => forget(tx, project),
    }
}

pub(crate) fn create(
    tx: &LayerTx<'_>,
    name: &str,
    folder: &str,
    prefix: Option<&str>,
    worktrees: bool,
) -> Result<ProjectCommandResponse, ProjectError> {
    if let Some(taken) = find(tx, name)? {
        return Err(ProjectError::Taken(taken.name));
    }
    let id: ProjectId = tx.mint()?;
    let recorded = append(
        tx,
        "project.created",
        id.as_str(),
        &FolderNamed {
            name: name.to_owned(),
            folder: folder.to_owned(),
        },
    )?;
    // No project stays last while it is last.
    tx.execute(
        "UPDATE projects SET place = place + 1
         WHERE name_key = '' AND place = (SELECT max(place) FROM projects)",
        (),
    )?;
    tx.execute(
        "INSERT INTO projects (id, name, name_key, folder, created_at, place)
         VALUES (?, ?, ?, ?, ?,
           (SELECT coalesce(max(place), 0) + 1 FROM projects WHERE name_key <> ''))",
        (id.as_str(), name, name_key(name), folder, recorded.ts),
    )?;
    let mut event_ids = vec![recorded.id];
    if let Some(prefix) = prefix {
        event_ids.extend(give_prefix(tx, id.as_str(), name, prefix)?);
    }
    let mut made = named(tx, id.as_str())?;
    event_ids.extend(give_worktrees(tx, &mut made, worktrees)?);
    made.answer(tx, event_ids)
}

/// Gives `found` the folder `folder`, and says so in the event answered; none where it is its own
/// already.
fn give_folder(
    tx: &LayerTx<'_>,
    found: &mut Found,
    folder: &str,
) -> Result<Option<u64>, ProjectError> {
    if found.folder == folder {
        return Ok(None);
    }
    let changed = FolderChanged {
        folder: folder.to_owned(),
    };
    let recorded = append(tx, "project.folder_changed", &found.id, &changed)?;
    tx.execute(
        "UPDATE projects SET folder = ? WHERE id = ?",
        (folder, &found.id),
    )?;
    folder.clone_into(&mut found.folder);
    Ok(Some(recorded.id))
}

fn set_folder(
    tx: &LayerTx<'_>,
    project: &str,
    folder: &str,
) -> Result<ProjectCommandResponse, ProjectError> {
    let mut found = named(tx, project)?;
    let event_ids = give_folder(tx, &mut found, folder)?.into_iter().collect();
    found.answer(tx, event_ids)
}

/// Gives the project `id`, named `name`, the letters `prefix`, and says so in the event answered;
/// none where they are its own already.
fn give_prefix(
    tx: &LayerTx<'_>,
    id: &str,
    name: &str,
    prefix: &str,
) -> Result<Option<u64>, ProjectError> {
    if current_prefix(tx, name)?.as_deref() == Some(prefix) {
        return Ok(None);
    }
    if let Err(other) = take_prefix(tx, name, prefix)? {
        return Err(ProjectError::PrefixTaken(prefix.to_owned(), other));
    }
    let chosen = PrefixChosen {
        prefix: prefix.to_owned(),
    };
    Ok(Some(append(tx, "project.prefix_chosen", id, &chosen)?.id))
}

fn choose_prefix(
    tx: &LayerTx<'_>,
    project: &str,
    prefix: &str,
) -> Result<ProjectCommandResponse, ProjectError> {
    let found = named(tx, project)?;
    let event_ids = give_prefix(tx, &found.id, &found.name, prefix)?
        .into_iter()
        .collect();
    found.answer(tx, event_ids)
}

/// Sets whether agents on tasks in `found` get worktrees, and says so in the event answered; none
/// where it was so already.
fn give_worktrees(
    tx: &LayerTx<'_>,
    found: &mut Found,
    worktrees: bool,
) -> Result<Option<u64>, ProjectError> {
    if found.worktrees == worktrees {
        return Ok(None);
    }
    let set = append(
        tx,
        "project.worktrees_set",
        &found.id,
        &WorktreesSet { worktrees },
    )?;
    tx.execute(
        "UPDATE projects SET worktrees = ? WHERE id = ?",
        (worktrees, &found.id),
    )?;
    found.worktrees = worktrees;
    Ok(Some(set.id))
}

fn set_worktrees(
    tx: &LayerTx<'_>,
    project: &str,
    worktrees: bool,
) -> Result<ProjectCommandResponse, ProjectError> {
    let mut found = named(tx, project)?;
    let event_ids = give_worktrees(tx, &mut found, worktrees)?
        .into_iter()
        .collect();
    found.answer(tx, event_ids)
}

/// Gives `project` all of what is asked. An error rolls back what was given before it, so every
/// field is looked at before any is refused.
fn set(
    tx: &LayerTx<'_>,
    project: &str,
    folder: Option<&Result<String, String>>,
    prefix: Option<&str>,
    worktrees: Option<bool>,
) -> Result<ProjectCommandResponse, ProjectError> {
    let mut found = named(tx, project)?;
    let mut event_ids = Vec::new();
    let mut wrong = Vec::new();
    match folder {
        Some(Ok(folder)) => event_ids.extend(give_folder(tx, &mut found, folder)?),
        Some(Err(why)) => wrong.push(WrongField::Folder(why.clone())),
        None => {}
    }
    match prefix {
        Some(prefix) if !is_chosen_prefix(prefix) => wrong.push(WrongField::Prefix),
        Some(prefix) => match give_prefix(tx, &found.id, &found.name, prefix) {
            Ok(event) => event_ids.extend(event),
            Err(ProjectError::PrefixTaken(prefix, by)) => {
                wrong.push(WrongField::PrefixTaken { prefix, by });
            }
            Err(err) => return Err(err),
        },
        None => {}
    }
    if !wrong.is_empty() {
        return Err(ProjectError::Wrong(wrong));
    }
    if let Some(worktrees) = worktrees {
        event_ids.extend(give_worktrees(tx, &mut found, worktrees)?);
    }
    found.answer(tx, event_ids)
}

/// Puts `project`, or No project by its id, right before the one whose id is `before`, or last, and
/// numbers them all anew.
/// Where it is there already it records nothing.
fn move_before(
    tx: &LayerTx<'_>,
    project: &str,
    before: Option<&str>,
) -> Result<ProjectCommandResponse, ProjectError> {
    let found = match find(tx, project)? {
        None if project == NO_PROJECT => Found {
            id: project.to_owned(),
            name: String::new(),
            folder: String::new(),
            worktrees: true,
        },
        found => found.ok_or_else(|| ProjectError::NoProject(project.to_owned()))?,
    };
    let was = tx.query_map(
        "SELECT id FROM projects ORDER BY place, name_key",
        (),
        |row| row.get::<_, String>(0),
    )?;
    let mut order = was.clone();
    if before != Some(found.id.as_str()) {
        order.retain(|id| *id != found.id);
        let at = match before {
            None => order.len(),
            Some(before) => order
                .iter()
                .position(|id| id == before)
                .ok_or_else(|| ProjectError::NoProject(before.to_owned()))?,
        };
        order.insert(at, found.id.clone());
    }
    let mut event_ids = Vec::new();
    if order != was {
        let moved = PlaceChanged {
            before: before.map(ToOwned::to_owned),
        };
        event_ids.push(append(tx, "project.moved", &found.id, &moved)?.id);
        for (place, id) in (1_i64..).zip(&order) {
            tx.execute("UPDATE projects SET place = ? WHERE id = ?", (place, id))?;
        }
    }
    found.answer(tx, event_ids)
}

fn forget(tx: &LayerTx<'_>, project: &str) -> Result<ProjectCommandResponse, ProjectError> {
    let found = named(tx, project)?;
    let recorded = append(tx, "project.forgotten", &found.id, &Noted {})?;
    tx.execute("DELETE FROM projects WHERE id = ?", [&found.id])?;
    found.answer(tx, vec![recorded.id])
}
