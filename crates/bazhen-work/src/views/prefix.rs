//! `work.prefix`: the letters the short ids of a project's tasks start with, or would.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, view_args};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::store::short_ids::{CURRENT_PREFIX, PREFIXES, free_prefix, project_key};

/// The view of the letters a project of a name has or would be given.
pub const PREFIX: &str = "work.prefix";

pub(super) const VIEW: LayerView = LayerView {
    name: PREFIX,
    args: view_args::<PrefixArgs>,
    build: prefix,
};

/// The `work.prefix` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PrefixArgs {
    /// The project's name, whether or not there is one.
    pub name: String,
}

/// The `work.prefix` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PrefixView {
    pub fields: PrefixFields,
    pub lists: PrefixLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PrefixFields {
    /// The letters its tasks take, or its first would be given now; left out where none are free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub prefix: Option<String>,
}

/// It has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PrefixLists {}

fn prefix(
    gated: ViewReads<'_, '_>,
    args: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let PrefixArgs { name } = serde_json::from_value(args.clone().into())?;
    let current = gated
        .query_row(CURRENT_PREFIX, [project_key(&name)], |row| row.get(0))
        .optional()?;
    let prefix = match current {
        Some(prefix) => Some(prefix),
        None => free_prefix(&name, &gated.query_map(PREFIXES, (), |row| row.get(0))?),
    };
    let view = PrefixView {
        fields: PrefixFields { prefix },
        lists: PrefixLists {},
    };
    Ok(Some(serde_json::to_value(view)?))
}
