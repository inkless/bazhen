//! `updates`: the newer Bazhen the daily look found, for the line in the page, and whether it looks,
//! for Settings, which also says which Bazhen this is.

use serde::{Deserialize, Serialize};

use crate::daemon::InstalledBy;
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
    /// The Bazhen that says so; null where it can't tell where it runs.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ThisBazhen>")
    )]
    pub this: Option<ThisBazhen>,
    /// The version that is installed where this one came from, where that is another: a restart brings
    /// it. Null else.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub installed: Option<String>,
    /// The update or restart that goes on; null else. The daemon it stops is gone with it: who saw it go
    /// on hears no more until the next one answers.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<UpdateGoing>")
    )]
    pub going: Option<UpdateGoing>,
    /// What the last one came to, where it failed; null else.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<UpdateFailure>")
    )]
    pub failure: Option<UpdateFailure>,
}

/// An update or a restart that goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdateGoing")]
pub struct UpdateGoing {
    /// The version an update is to; null for a restart.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub to: Option<String>,
}

/// An update or a restart that came to nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UpdateFailure", rename_all = "camelCase")]
pub struct UpdateFailure {
    /// The version an update was to; null for a restart.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub to: Option<String>,
    /// Whether that version was tried and didn't start, so that the one before it runs again.
    pub went_back: bool,
    /// Why, in the command's own words; null where it said nothing, or the daemon that heard it is gone.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub why: Option<String>,
}

/// The Bazhen that runs, and where its programs are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThisBazhen")]
pub struct ThisBazhen {
    pub version: String,
    /// The folder of its programs, on the daemon's computer.
    pub folder: String,
    /// Who put it there; absent where that isn't known, and for a checkout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "InstalledBy"))]
    pub by: Option<InstalledBy>,
    /// Whether that folder is a checkout's, where it was built.
    pub checkout: bool,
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
    ThisBazhen,
    UpdateGoing,
    UpdateFailure,
    Update,
    UpdatesLists
);
