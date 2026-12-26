//! The names agents ran under before only what the human made was a project: a migration kept them
//! aside, and the daemon's start makes a project of each.

use std::collections::BTreeMap;
use std::path::PathBuf;

use bazhen_daemon::layer::{HookError, StartTx};

use crate::projects::{PROJECT_FOLDER_MAX_BYTES, is_project_name};
use crate::store::projects::{ProjectError, create, name_key};

/// Makes a project of each name kept aside, in the order of the names, and keeps none aside after.
/// One that is a project already, or can't be one, is passed over, and so is one whose agents all ran
/// in the human's home folder or above it, which would hold the folder of every other.
///
/// # Errors
///
/// `SQLite`'s, or a refusal of the project's event.
pub(crate) fn make(tx: &StartTx<'_, '_>) -> Result<(), HookError> {
    let kept = tx.query_map(
        "SELECT name, folder FROM project_names_to_make ORDER BY started",
        (),
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    if kept.is_empty() {
        return Ok(());
    }
    let homes = homes();
    let mut names = BTreeMap::<(String, String), Vec<String>>::new();
    for (name, folder) in kept {
        if homes.iter().any(|home| home.starts_with(&folder)) {
            continue;
        }
        let folders = names.entry((name_key(&name), name)).or_default();
        let folder = match folder.trim_end_matches('/') {
            "" => "/".to_owned(),
            folder => folder.to_owned(),
        };
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    for ((_, name), folders) in names {
        let Some(folder) = folder_of(&name, &folders) else {
            continue;
        };
        if !is_project_name(&name) || folder.len() > PROJECT_FOLDER_MAX_BYTES {
            continue;
        }
        match create(tx, &name, folder, None, true) {
            Ok(_) | Err(ProjectError::Taken(_)) => {}
            Err(err) => return Err(err.into()),
        }
    }
    tx.execute("DELETE FROM project_names_to_make", ())?;
    Ok(())
}

/// The human's home folder, as it is written and with its links followed.
fn homes() -> Vec<PathBuf> {
    let written = std::env::home_dir().filter(|home| home.is_absolute());
    let real = written.as_ref().and_then(|home| home.canonicalize().ok());
    written.into_iter().chain(real).collect()
}

/// The one of `folders` the name came from, the only one called by it, else the first.
fn folder_of<'f>(name: &str, folders: &'f [String]) -> Option<&'f str> {
    let mut called = folders
        .iter()
        .filter(|folder| folder.rsplit('/').next() == Some(name));
    match (called.next(), called.next()) {
        (Some(only), None) => Some(only),
        _ => folders.first().map(String::as_str),
    }
}

#[cfg(test)]
mod tests;
