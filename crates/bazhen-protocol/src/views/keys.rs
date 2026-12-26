//! `keys`: the human's key bindings from `[keys]` in `config.toml`, the app's and its terminals',
//! under which each app keeps its defaults, and what of the section wasn't used.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The view of the key bindings.
pub const KEYS: &str = "keys";

/// The most problems the `keys` view shows; its count has them all.
pub const KEY_PROBLEMS_SHOWN: usize = 20;

/// The most actions the `keys` view serves, the first by name; a problem says how many it left out.
pub const KEY_ACTIONS_MAX: usize = 200;

/// The most terminal chords the `keys` view serves, the first by name; a problem says how many it
/// left out.
pub const KEY_CHORDS_MAX: usize = 200;

/// The `keys` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysArgs")]
pub struct KeysArgs {}

/// The `keys` view: what an app lays over its default keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysView")]
pub struct KeysView {
    pub fields: KeysFields,
    pub lists: KeysLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysFields", rename_all = "camelCase")]
pub struct KeysFields {
    /// How many problems the section has, all of them, of which `problems` shows the first
    /// [`KEY_PROBLEMS_SHOWN`].
    pub problem_count: u64,
    /// Whether a `keys.toml` is still there, which isn't read any more.
    #[serde(default)]
    pub keys_file_left: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeysLists")]
pub struct KeysLists {
    /// The actions the section binds, by name. An app says which it has none of.
    #[cfg_attr(feature = "schema", schemars(length(max = KEY_ACTIONS_MAX)))]
    pub app: Vec<KeyBindingRow>,
    /// The chords the section binds for terminals, by name.
    #[cfg_attr(feature = "schema", schemars(length(max = KEY_CHORDS_MAX)))]
    pub terminal: Vec<KeyTextRow>,
    #[cfg_attr(feature = "schema", schemars(length(max = KEY_PROBLEMS_SHOWN)))]
    pub problems: Vec<KeyProblemRow>,
}

/// An app action's chords, which replace the app's default ones; none unbinds the action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeyBindingRow")]
pub struct KeyBindingRow {
    /// The action's name.
    #[cfg_attr(feature = "schema", schemars(length(max = crate::keys::ACTION_NAME_MAX)))]
    pub id: String,
    #[cfg_attr(
        feature = "schema",
        schemars(length(max = crate::keys::ACTION_CHORDS_MAX), inner(length(max = crate::keys::CHORD_MAX)))
    )]
    pub chords: Vec<String>,
}

/// A chord and the text a terminal is sent for it, or null to leave the key to the terminal.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeyTextRow")]
pub struct KeyTextRow {
    /// The chord, one way however it was written.
    #[cfg_attr(feature = "schema", schemars(length(max = crate::keys::CHORD_MAX)))]
    pub id: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<String>", length(max = crate::keys::TERMINAL_TEXT_MAX))
    )]
    pub text: Option<String>,
}

/// The text is what the human wrote for a terminal: it shows only how long it is.
impl fmt::Debug for KeyTextRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyTextRow")
            .field("id", &self.id)
            .field("text", &self.text.as_ref().map(String::len))
            .finish()
    }
}

/// An entry of `[keys]` that was skipped, or the whole section, and why; never what it held.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "KeyProblemRow")]
pub struct KeyProblemRow {
    /// Its place among the section's problems, since two entries may be shown under one key, or
    /// `keys.app` for the actions past [`KEY_ACTIONS_MAX`] and `keys.terminal` for the chords past
    /// [`KEY_CHORDS_MAX`].
    pub id: String,
    /// As [`crate::keys::KeysProblem`]'s, cut to fit a row.
    pub key: String,
    /// Why, cut to fit a row.
    pub problem: String,
}

/// A key the section got wrong is what the human wrote, and may be anything: this shows its place.
impl fmt::Debug for KeyProblemRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyProblemRow")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    KeysArgs,
    KeysView,
    KeysFields,
    KeysLists,
    KeyBindingRow,
    KeyTextRow,
    KeyProblemRow,
);

#[cfg(test)]
mod tests {
    use super::{KeyProblemRow, KeyTextRow};
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_key_problem_shows_its_place_but_never_the_key_or_why() {
        let row = KeyProblemRow {
            id: "7".to_owned(),
            key: "app.s3cret".to_owned(),
            problem: "\"s3cret\" isn't a key".to_owned(),
        };
        hides_the_secret(&row, &["7"]);
    }

    #[test]
    fn a_terminal_chord_shows_how_long_its_text_is_but_never_the_text() {
        let row = KeyTextRow {
            id: "ctrl+a".to_owned(),
            text: Some("s3cret".to_owned()),
        };
        hides_the_secret(&row, &["ctrl+a", "6"]);
    }
}
