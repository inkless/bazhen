//! `updates`: the newer Bazhen the daily look found, for the line in the page, and whether it looks,
//! for Settings.

use serde::{Deserialize, Serialize};

use crate::updates::Looking;

/// The view of the daily look for a newer Bazhen.
pub const UPDATES: &str = "updates";

/// The `updates` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdatesArgs")]
pub struct UpdatesArgs {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdatesView")]
pub struct UpdatesView {
    pub fields: UpdatesFields,
    pub lists: UpdatesLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdatesFields")]
pub struct UpdatesFields {
    pub looking: Looking,
    /// The newer version; null where none is known of, or where it doesn't look.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<Update>"))]
    pub newer: Option<Update>,
}

/// A newer version of Bazhen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Update")]
pub struct Update {
    pub version: String,
    /// The day it was released, as `2027-02-14`.
    pub date: String,
    /// What is new, in lines of plain text.
    #[cfg_attr(
        feature = "schema",
        schemars(
            length(max = crate::latest::NEWS_MAX_LINES),
            inner(length(max = crate::latest::NEWS_MAX_CHARS))
        )
    )]
    pub news: Vec<String>,
    /// What installs it, to be run on the daemon's computer; null where no package manager installed
    /// this one.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub command: Option<String>,
    /// The address of its page on GitHub.
    pub page: String,
    /// Whether the human closed the line that says it is here.
    pub closed: bool,
}

/// It has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdatesLists")]
pub struct UpdatesLists {}

crate::object::objects!(
    UpdatesArgs,
    UpdatesView,
    UpdatesFields,
    Update,
    UpdatesLists
);
