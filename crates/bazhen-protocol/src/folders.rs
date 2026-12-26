//! What a folder agents write in holds, as a layer's route lists it for the human.

use serde::{Deserialize, Serialize};

use crate::ids::TaskId;
use crate::short_ids::ShortId;

/// `GET /v1/tasks/:id/files` and `GET /v1/agents/:id/files`: what the folder holds, as it is now.
/// One that isn't there holds nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FolderFiles", rename_all = "camelCase")]
pub struct FolderFiles {
    /// Those its agents are told to write first, then the rest of the folder's own files, then
    /// those in its folders, the nearest first.
    pub files: Vec<FolderFile>,
    /// Whether it may hold more than is listed: only so many files are, only so many entries and
    /// folders within folders are looked at, and a part of it may be closed to the daemon.
    pub more: bool,
}

/// One file in such a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FolderFile", rename_all = "camelCase")]
pub struct FolderFile {
    /// Its path in the folder, to show.
    pub path: String,
    /// What follows `/v1/files/` in its address, each part escaped. That route says why where it
    /// won't open the file, as when others may write to it.
    pub address: String,
    pub bytes: u64,
    /// When it was last written to.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub modified_at: String,
    /// Whether it holds old versions of another file, which a rule for keeping those made. It is told
    /// by where it is and what it is called.
    pub kept: bool,
}

/// A folder of the notebook whose files belong together: a task's, an agent's own, or any other as
/// far as it goes, or the files lying directly in one that holds such folders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NotebookFolder", rename_all = "camelCase")]
pub struct NotebookFolder {
    /// Its path in the notebook, to show; empty for the notebook itself.
    pub path: String,
    /// The project it is in, by its name, or by its folder's where the project was forgotten; null for
    /// none.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub project: Option<String>,
    /// Its path below its project's folder, or below the one of the tasks in no project; empty for
    /// that folder itself.
    pub below: String,
    /// The task it is the folder of; null for any other folder, or a task that isn't there.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<FolderTask>")
    )]
    pub task: Option<FolderTask>,
    /// As [`FolderFiles::files`].
    pub files: Vec<FolderFile>,
    /// As [`FolderFiles::more`].
    pub more: bool,
}

/// The task a folder is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FolderTask", rename_all = "camelCase")]
pub struct FolderTask {
    pub id: TaskId,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "ShortId"))]
    pub short_id: Option<ShortId>,
    pub title: String,
}

crate::object::objects!(FolderFiles, FolderFile, NotebookFolder, FolderTask);
