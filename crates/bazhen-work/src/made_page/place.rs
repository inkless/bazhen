//! Where a page that a plugin makes leads, from what `config.toml` says of it: a project and a file in
//! it. The rules are those of an agent's own folder, but that a page may stand right in the project's
//! folder, and in a task's.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bazhen_daemon::layer::{Folders, Skips};
use bazhen_fs_trust::{open_beneath, put_beneath};
use bazhen_protocol::text::literal;
use bazhen_store::Gated;

use crate::notebook::folder;
use crate::notes_folder::{Unfit, in_project, unfit};
use crate::store::projects::{Named, all};

/// The most bytes in the name of a page's file: `put_beneath` writes it first under a name that is 5
/// longer, and a disk takes 255.
const NAME_MAX: usize = 250;

/// The project that `page` is in, one of `projects`, and the page's path in the notebook.
///
/// # Errors
///
/// Why it can't be made, in words for who wrote it.
pub(super) fn named<'a>(
    projects: &'a [Named],
    page: &'a str,
) -> Result<(&'a Named, PathBuf), String> {
    let written = literal(page);
    let (project, below) = in_project(projects, page).map_err(|first| match first {
        "projects" => format!("{written} starts with no project's name: leave out projects/"),
        _ => format!("no project is called {}", literal(first)),
    })?;
    let name = &project.name;
    if below.is_empty() {
        return Err(format!(
            "{written} names no file: write one in {name}, as {name}/status.html"
        ));
    }
    match unfit(below) {
        Some(Unfit::Unnamed) => {
            return Err(format!(
                "{written} can't be a page: no name in it may be empty or start with a dot"
            ));
        }
        None if below.contains('\\') => {
            return Err(format!(
                "{written} can't be a page: it has a backslash in it"
            ));
        }
        Some(Unfit::Filled) => {
            return Err(format!(
                "{written} is in a folder that tools fill, which no list shows: name another"
            ));
        }
        None => {}
    }
    let file = below.rsplit('/').next().unwrap_or(below);
    if file.len() > NAME_MAX {
        return Err(format!(
            "{written} can't be a page: the name of its file is longer than {NAME_MAX} bytes"
        ));
    }
    if Path::new(below)
        .extension()
        .is_none_or(|kind| kind != "html")
    {
        return Err(format!("{written} doesn't end in .html"));
    }
    Ok((project, folder(Path::new(""), name).join(below)))
}

/// Where a page leads on the disk, as it was when that was looked at.
#[derive(Debug)]
pub(super) struct Way {
    /// The notebook's folder, by its real path.
    root: PathBuf,
    /// The page's path in it.
    at: PathBuf,
}

impl Way {
    /// The way to `at`, a page's path in the notebook. It reads the disk, so never call it on the async
    /// threads.
    ///
    /// # Errors
    ///
    /// Why nothing could be written there: a part of it is a link or a file, or the page is no file.
    pub(super) fn to(folders: &Folders, at: &Path) -> Result<Self, String> {
        let shown = literal(&at.display().to_string());
        let unread = |err| format!("{shown} can't be looked at: {err}");
        let way = |at: &Path| match folders.way_to(at) {
            Ok(Some(way)) => Ok(PathBuf::from(way)),
            Ok(None) => Err("this Bazhen can't open the notebook's files".to_owned()),
            Err(err) if err.kind() == ErrorKind::NotADirectory => Err(format!(
                "a part of the path of {shown} is a link or a file: name another"
            )),
            Err(err) => Err(unread(err)),
        };
        way(at.parent().unwrap_or(at))?;
        let root = way(Path::new(""))?;
        match root.join(at).symlink_metadata() {
            Ok(found) if !found.is_file() => {
                Err(format!("{shown} is a link or a folder: name another"))
            }
            Err(err) if err.kind() != ErrorKind::NotFound => Err(unread(err)),
            _ => Ok(Self {
                root,
                at: at.to_owned(),
            }),
        }
    }

    /// The page's whole path on the disk.
    pub(super) fn whole(&self) -> PathBuf {
        self.root.join(&self.at)
    }

    /// Refuses a page whose folder isn't there, which nothing makes for it.
    pub(super) fn has_folder(&self) -> Result<(), String> {
        let folder = self.at.parent().unwrap_or(&self.at);
        let shown = literal(&folder.display().to_string());
        let found = open_beneath(&self.root, folder).and_then(|found| found.metadata());
        match found {
            Ok(found) if found.is_dir() => Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                Err(format!("the notebook has no folder {shown}: make it first"))
            }
            Ok(_) => Err(format!("{shown} is a file: name another")),
            Err(err) => Err(format!("the folder {shown} can't be used: {err}")),
        }
    }

    /// When the page that is there was made, by the file's own time; none where there is none.
    ///
    /// # Errors
    ///
    /// Why that can't be told of what is there.
    pub(super) fn made(&self) -> Result<Option<SystemTime>, String> {
        let found = open_beneath(&self.root, &self.at).and_then(|found| found.metadata());
        match found.and_then(|found| found.modified()) {
            Ok(made) => Ok(Some(made)),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
            Err(err) => {
                let shown = literal(&self.at.display().to_string());
                Err(format!("{shown} is there and can't be read: {err}"))
            }
        }
    }

    /// Puts `html` in the page's place, whole or not at all, following no link, also one put on the way
    /// since that was looked at.
    pub(super) fn put(&self, html: &str) -> Result<(), String> {
        self.has_folder()?;
        put_beneath(&self.root, &self.at, html.as_bytes(), SystemTime::now()).map_err(|err| {
            let shown = literal(&self.at.display().to_string());
            format!("{shown} couldn't be written: {err}")
        })
    }
}

/// Where `page` leads in the notebook `served`: what [`PluginPart::leads_to`] is for the part that makes
/// pages.
///
/// [`PluginPart::leads_to`]: bazhen_daemon::layer::PluginPart::leads_to
pub(crate) fn leads_to(gated: &Gated<'_>, served: &Path, page: &str) -> Result<String, String> {
    let projects = all(gated).map_err(|err| format!("the projects can't be read: {err}"))?;
    let (_, at) = named(&projects, page)?;
    Way::to(&Folders::new(Some(folder), served, Skips::default()), &at)?;
    Ok(at.display().to_string())
}

#[cfg(test)]
mod tests;
