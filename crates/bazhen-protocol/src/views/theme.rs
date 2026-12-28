//! `theme`: what the human chose for every page and terminal, and what terminals look like now.

use serde::{Deserialize, Serialize};

use crate::shells::TuiTheme;
use crate::theme::{Colours, Theme};

/// The view of the theme.
pub const THEME: &str = "theme";

/// The `theme` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThemeArgs")]
pub struct ThemeArgs {}

/// The `theme` view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThemeView")]
pub struct ThemeView {
    pub fields: ThemeFields,
    pub lists: ThemeLists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThemeFields", rename_all = "camelCase")]
pub struct ThemeFields {
    pub theme: Theme,
    /// What terminals are drawn in and new ones start in: under `system`, the look of the page last
    /// used.
    pub look: TuiTheme,
    /// Whose colours every page and terminal is drawn in.
    pub colours: Colours,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThemeLists")]
pub struct ThemeLists {}

crate::object::objects!(ThemeArgs, ThemeView, ThemeFields, ThemeLists);
