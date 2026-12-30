//! What a folder agents write in holds, as a layer's route lists it for the human.

use serde::{Deserialize, Serialize};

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
    /// The address of each of `files` that the human pinned, in the order they were pinned; left out
    /// where none is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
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

crate::object::objects!(FolderFiles, FolderFile);
