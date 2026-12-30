//! One look at a server elsewhere, for the daemon: what a person or an agent may choose from there.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::{Api, encoded};
use crate::events::is_id;
use crate::find::{LINE_MAX, Word, said_by_it};
use crate::joined::{JoinError, check_folder, is_folder, plain_models, seek};
use crate::models::Offered;
use crate::plain::one_line;
use crate::screen::active;

/// The most sessions that are listed, the newest first.
const SESSIONS_MAX: usize = 100;

/// The longest title that is told.
const TITLE_MAX: usize = 200;

/// What to look for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ask {
    /// The launcher's command, which says where the server is.
    pub server: Vec<String>,
    /// Words that the sessions listed have in their titles.
    #[serde(default)]
    pub search: Option<String>,
    /// One session to look up by its id, listed or not.
    #[serde(default)]
    pub session: Option<String>,
    /// Whether the models are asked for: in `folder`, or in the one repository there is.
    #[serde(default)]
    pub models: bool,
    /// A folder that has to be there.
    #[serde(default)]
    pub folder: Option<String>,
}

/// The command and the words are a person's: they show only their length.
impl fmt::Debug for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ask")
            .field("server", &self.server.len())
            .field("search", &self.search.as_ref().map(String::len))
            .field("session", &self.session)
            .field("models", &self.models)
            .field("folder", &self.folder)
            .finish()
    }
}

/// What the program of a look exits with when the server was reached, and what was asked for isn't
/// to be had there: trying again won't help.
pub const REACHED: u8 = 10;

/// Why a look failed, for a person: its words, and whether the server was reached.
#[must_use]
pub fn why_not(error: &JoinError) -> (String, bool) {
    match error {
        JoinError::Command(words) => (said_by_it(words), false),
        JoinError::Away(why) => (why.clone(), false),
        other => (other.to_string(), true),
    }
}

/// What was seen.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Looked {
    /// What names the computer, where the command says it.
    #[serde(rename = "box")]
    pub on: Option<String>,
    /// The sessions a person began, the newest first.
    pub sessions: Vec<Seen>,
    /// The one looked up, where it is there.
    pub session: Option<Seen>,
    /// The repositories of the sessions listed, that of the newest first. Where no session is in one,
    /// the folder the server was started in.
    pub repositories: Vec<String>,
    /// The models, where they were asked for and it is clear in which folder.
    pub models: Option<Vec<Offered>>,
}

/// Titles and folders are the person's: only how many there are shows.
impl fmt::Debug for Looked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Looked")
            .field("on", &self.on)
            .field("sessions", &self.sessions.len())
            .field("session", &self.session.is_some())
            .field("repositories", &self.repositories.len())
            .field("models", &self.models.as_ref().map(Vec::len))
            .finish()
    }
}

/// A session there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seen {
    pub id: String,
    /// One plain line, whatever its title is.
    pub title: String,
    /// One plain line, whatever its folder is called.
    pub folder: String,
    /// When it last changed, in milliseconds since 1970.
    pub updated: u64,
    pub working: bool,
}

impl fmt::Debug for Seen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Seen")
            .field("id", &self.id)
            .field("title", &self.title.len())
            .field("folder", &self.folder.len())
            .field("updated", &self.updated)
            .field("working", &self.working)
            .finish()
    }
}

/// Looks once at the server that `ask`'s command finds. `tell` is given what the command says.
///
/// # Errors
///
/// [`JoinError`] when it can't be reached, or hasn't the folder.
pub fn look(ask: &Ask, tell: &mut dyn FnMut(&str)) -> Result<Looked, JoinError> {
    let mut said = |word: Word<'_>| {
        if let Word::Said(line) = word {
            tell(line);
        }
    };
    let there = seek(&ask.server, None, false, &mut said)?;
    let api = Api::open_at(there.at);
    if let Some(folder) = &ask.folder {
        check_folder(&api, folder)?;
    }
    let at_work: HashSet<String> = active(&api)?.into_iter().collect();
    let search = ask
        .search
        .as_ref()
        .map_or_else(String::new, |words| format!("&search={}", encoded(words)));
    let path = format!("/api/session?parentID=null&limit={SESSIONS_MAX}{search}");
    let listed = api.get(&path)?;
    let listed = listed.get("data").and_then(Value::as_array);
    let listed =
        listed.ok_or_else(|| JoinError::Away("it did not list its sessions".to_owned()))?;
    // One that another started isn't a person's to pick.
    let roots = listed
        .iter()
        .filter(|session| session.get("parentID").is_none_or(Value::is_null));
    let roots: Vec<&Value> = roots.take(SESSIONS_MAX).collect();
    let session = match &ask.session {
        Some(id) if is_id(id) => match api.get(&format!("/api/session/{id}")) {
            Ok(found) => found.get("data").and_then(|one| seen(one, &at_work)),
            Err(crate::ApiError::Status { status: 404, .. }) => None,
            Err(error) => return Err(error.into()),
        },
        _ => None,
    };
    let mut repositories = repositories(&api, &roots)?;
    // A search that finds nothing says nothing of what is there.
    if repositories.is_empty() && ask.search.is_none() {
        repositories.extend(own_folder(&api)?);
    }
    let folder = match (&ask.folder, repositories.as_slice()) {
        (Some(folder), _) => Some(folder),
        (None, [one]) => Some(one),
        _ => None,
    };
    let models = match folder {
        Some(folder) if ask.models => Some(plain_models(&api, folder)?),
        _ => None,
    };
    Ok(Looked {
        on: there.on,
        sessions: roots.iter().filter_map(|one| seen(one, &at_work)).collect(),
        session,
        repositories,
        models,
    })
}

fn seen(session: &Value, at_work: &HashSet<String>) -> Option<Seen> {
    let text = |at: &str| session.pointer(at).and_then(Value::as_str);
    let id = text("/id").filter(|id| is_id(id))?;
    Some(Seen {
        id: id.to_owned(),
        title: one_line(text("/title").unwrap_or_default(), TITLE_MAX),
        folder: folder_of(text("/location/directory").unwrap_or_default()),
        updated: session
            .pointer("/time/updated")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        working: at_work.contains(id),
    })
}

/// A session's `folder` as it is, where it can be named. Else what can be shown of it, after a mark
/// that lets nothing take it for a path: made plain, it could be another folder's.
fn folder_of(folder: &str) -> String {
    if is_folder(folder) {
        return folder.to_owned();
    }
    format!("…{}", one_line(folder, LINE_MAX))
}

/// The folder the server was started in, where it can be named: the only one opencode works in behind
/// a connection that passes no folder on.
fn own_folder(api: &Api) -> Result<Option<String>, JoinError> {
    let said = api.get("/api/location")?;
    let own = said.get("directory").and_then(Value::as_str);
    Ok(own.filter(|own| is_folder(own)).map(str::to_owned))
}

/// The repositories that `sessions` are in, each once: a session in a worktree or a folder of one is
/// in that. One whose path isn't a plain line can't be named, so it is left out.
fn repositories(api: &Api, sessions: &[&Value]) -> Result<Vec<String>, JoinError> {
    let projects = api.get("/api/project")?;
    // opencode 2.6 gives the list bare, where its other lists are in `data`.
    let projects = projects
        .as_array()
        .or_else(|| projects.get("data")?.as_array());
    let projects = projects.map_or(&[][..], Vec::as_slice);
    let mut found: Vec<String> = Vec::new();
    for session in sessions {
        let project = session.get("projectID");
        let of = projects.iter().find(|one| one.get("id") == project);
        let path = of.and_then(|one| one.get("canonical")?.as_str());
        if let Some(path) = path.filter(|path| is_folder(path))
            && !found.iter().any(|one| one == path)
        {
            found.push(path.to_owned());
        }
    }
    Ok(found)
}
