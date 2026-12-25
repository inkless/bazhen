//! `work.asked`: who is asked first of the questions agents ask under a name.

use bazhen_daemon::layer::{JsonObject, LayerView, ViewError, ViewReads, view_args};
use serde::{Deserialize, Serialize};

use crate::asked::AskedFirst;
use crate::questions::LISTS;

/// The view of who is asked first, project by project.
pub const ASKED: &str = "work.asked";

/// The most projects the view shows, by name.
pub const ASKED_SHOWN: usize = 500;

pub(super) const VIEW: LayerView = LayerView {
    name: ASKED,
    args: view_args::<AskedArgs>,
    build: asked,
};

/// The `work.asked` view's args.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedArgs {
    /// The name the questions are asked under.
    pub name: String,
}

/// The `work.asked` view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedView {
    pub fields: AskedFields,
    pub lists: AskedLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedFields {
    /// Who is by the lists of `answers.toml`, as in each project the human didn't choose for.
    pub first: AskedFirst,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedLists {
    /// The projects the human chose for, the first by name where there are more.
    #[cfg_attr(feature = "schema", schemars(length(max = ASKED_SHOWN)))]
    pub projects: Vec<AskedRow>,
}

/// Who is asked first in a project, as the human chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskedRow {
    /// The id of the group the project's agents are under in the `agents` view.
    pub id: String,
    pub first: AskedFirst,
}

fn asked(
    gated: ViewReads<'_, '_>,
    args: &JsonObject,
) -> Result<Option<serde_json::Value>, ViewError> {
    let AskedArgs { name } = serde_json::from_value(args.clone().into())?;
    let shown = i64::try_from(ASKED_SHOWN).unwrap_or(i64::MAX);
    let chosen = gated.query_map(
        "SELECT project, first FROM asked_first WHERE name = ? ORDER BY project LIMIT ?",
        (&name, shown),
        |row| {
            let id = gated.group_id(&row.get::<_, String>(0)?)?;
            let first = row.get(1)?;
            Ok(id.map(|id| AskedRow { id, first }))
        },
    )?;
    let view = AskedView {
        fields: AskedFields {
            first: AskedFirst::by(&gated.turns(&LISTS, Some(&name))?),
        },
        lists: AskedLists {
            projects: chosen.into_iter().flatten().collect(),
        },
    };
    Ok(Some(serde_json::to_value(view)?))
}
