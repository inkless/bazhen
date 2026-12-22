//! `recent_folders`: the folders the human last started an agent or opened a shell in, the latest
//! first, each once, for an app to offer where one is asked for.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::stepped;

/// The view of the folders used lately.
pub const RECENT_FOLDERS: &str = "recent_folders";

/// How many folders the `recent_folders` view shows when its args don't say.
pub const FOLDERS_LISTED: u32 = 20;

/// How long a folder in the `recent_folders` view may be, in bytes. A row's folder is one to
/// open, so a longer one is left out and counted: cut, it would name another.
pub const RECENT_FOLDER_MAX_BYTES: usize = 1000;

fn folders_listed() -> u32 {
    FOLDERS_LISTED
}

/// The `recent_folders` view's args.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RecentFoldersArgs")]
pub struct RecentFoldersArgs {
    /// How many folders to show, the latest used: 0 to 100, in steps of [`super::LIST_STEP`],
    /// [`FOLDERS_LISTED`] when not given; read so or refused.
    #[serde(default = "folders_listed", deserialize_with = "stepped::<_, 100>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = 100), extend("x-bazhen-check" = "listStep"))
    )]
    pub shown: u32,
}

/// The `recent_folders` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RecentFoldersView")]
pub struct RecentFoldersView {
    pub fields: RecentFoldersFields,
    pub lists: RecentFoldersLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RecentFoldersFields", rename_all = "camelCase")]
pub struct RecentFoldersFields {
    /// How many folders there are to show, of which `folders` shows as many as the view's
    /// `shown` args.
    pub folder_count: u64,
    /// How many more are left out, each longer than [`RECENT_FOLDER_MAX_BYTES`].
    pub too_long_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RecentFoldersLists")]
pub struct RecentFoldersLists {
    /// The latest used first.
    pub folders: Vec<RecentFolder>,
}

/// A folder the human started an agent or opened a standalone shell in. One an agent started
/// another in is not among them. It may since have been removed: nothing looks.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RecentFolder", rename_all = "camelCase")]
pub struct RecentFolder {
    /// Stable for the folder, and doesn't say it: an id may be logged.
    pub id: String,
    /// Its whole path, with no trailing slash.
    pub folder: String,
    /// When an agent was last started, again or for the first time, or a shell last opened, in it.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub used_at: String,
}

/// A folder's path is the human's: this shows the id and when.
impl fmt::Debug for RecentFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecentFolder")
            .field("id", &self.id)
            .field("used_at", &self.used_at)
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    RecentFoldersArgs,
    RecentFoldersView,
    RecentFoldersFields,
    RecentFoldersLists,
    RecentFolder,
);

#[cfg(test)]
mod tests;
