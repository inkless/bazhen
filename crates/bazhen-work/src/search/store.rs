//! What the store knows of what is searched: the tasks and the projects.

use bazhen_protocol::ids::TaskId;
use bazhen_protocol::short_ids::ShortId;
use bazhen_store::Gated;

use super::{SearchStands, SearchTask};
use crate::notebook::SetFolders;
use crate::notebook_file::{Projects, projects};
use crate::store::notes_folders;
use crate::store::projects::name_key;
use crate::views::{TAKEN, id_at, in_millis, minted_at, short_id_at};

/// The tasks and the projects there are.
#[derive(Default)]
pub(crate) struct Known {
    pub tasks: Vec<Task>,
    pub projects: Projects,
    /// The folders set on agents for their own notes.
    pub set: SetFolders,
}

/// A task as a search needs it.
pub(crate) struct Task {
    pub id: TaskId,
    pub short_id: Option<ShortId>,
    pub title: String,
    pub brief: String,
    /// By its name now; none for one no project has any more.
    pub project: Option<String>,
    pub stands: SearchStands,
    /// When it was made, taken or finished, as it stands.
    pub at: Option<String>,
    pub made_at: Option<String>,
}

impl Task {
    /// As an answer has it.
    pub(crate) fn shown(&self) -> SearchTask {
        SearchTask {
            id: self.id.clone(),
            short_id: self.short_id.clone(),
            title: self.title.clone(),
            stands: self.stands,
        }
    }
}

impl Known {
    /// The name now of the project a label or a query names, in any case.
    pub(crate) fn project(&self, named: &str) -> Option<&str> {
        let key = name_key(named);
        let mut projects = self.projects.values();
        projects
            .find(|name| name_key(name) == key)
            .map(String::as_str)
    }
}

pub(crate) fn known(gated: &Gated<'_>) -> rusqlite::Result<Known> {
    let mut known = Known {
        tasks: Vec::new(),
        projects: projects(gated)?,
        set: notes_folders::all(gated)?,
    };
    let tasks = gated.query_map(
        &format!(
            "SELECT t.id, t.short_prefix, t.short_number, t.title, t.brief, t.project, t.state,
                    t.put_off, t.finished_at, {TAKEN}
               FROM tasks t"
        ),
        (),
        |row| {
            let id: TaskId = id_at(row, 0)?;
            let taken: Option<String> = row.get(9)?;
            let made_at = minted_at(&id);
            let (stands, at) = match (row.get::<_, String>(6)?.as_str(), taken) {
                ("open", Some(taken)) => (SearchStands::Held, in_millis(&taken)),
                ("open", None) if row.get(7)? => (SearchStands::PutOff, made_at.clone()),
                ("open", None) => (SearchStands::Available, made_at.clone()),
                ("cancelled", _) => (SearchStands::Cancelled, row.get(8)?),
                _ => (SearchStands::Done, row.get(8)?),
            };
            Ok(Task {
                id,
                short_id: short_id_at(row, 1)?,
                title: row.get(3)?,
                brief: row.get(4)?,
                project: row.get(5)?,
                stands,
                at,
                made_at,
            })
        },
    )?;
    for mut task in tasks {
        task.project = (task.project.as_deref())
            .and_then(|label| known.project(label))
            .map(str::to_owned);
        known.tasks.push(task);
    }
    Ok(known)
}
