//! `config`: what of `config.toml`, as the daemon was last asked to read it, doesn't count: the
//! mistakes that kept the whole file from counting, or the settings that wait for a restart or do
//! nothing any more. It never says what the file holds.

use serde::{Deserialize, Serialize};

/// The view of the config file.
pub const CONFIG: &str = "config";

/// The most mistakes, and the most settings waiting, the `config` view shows; its counts have them
/// all.
pub const CONFIG_SHOWN: usize = 20;

/// The `config` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigArgs")]
pub struct ConfigArgs {}

/// The `config` view, empty where the file counts as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigView")]
pub struct ConfigView {
    pub fields: ConfigFields,
    pub lists: ConfigLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigFields", rename_all = "camelCase")]
pub struct ConfigFields {
    /// Whether there is a file that couldn't be read, which has no mistakes to show.
    pub unread: bool,
    /// How many mistakes the file has, any of which keeps all of it from counting.
    pub mistake_count: u64,
    /// How many settings changed that wait for a restart.
    pub waiting_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigLists")]
pub struct ConfigLists {
    #[cfg_attr(feature = "schema", schemars(length(max = CONFIG_SHOWN)))]
    pub mistakes: Vec<ConfigMistake>,
    #[cfg_attr(feature = "schema", schemars(length(max = CONFIG_SHOWN)))]
    pub waiting: Vec<ConfigWaiting>,
    /// What the file in force sets that does nothing any more, to be deleted.
    #[cfg_attr(feature = "schema", schemars(length(max = CONFIG_SHOWN)))]
    pub unused: Vec<ConfigUnused>,
}

/// Where a mistake is; `bazhen config check` says what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigMistake")]
pub struct ConfigMistake {
    /// Its place among the file's mistakes.
    pub id: String,
    /// Its line, from 1; null when it is in no one line.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<u64>"))]
    pub line: Option<u64>,
    /// The setting's name, as `memory.remind_at`; null for the whole file, or for a key that isn't
    /// a setting.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub setting: Option<String>,
}

/// A setting the file changed that counts once Bazhen is started again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigWaiting")]
pub struct ConfigWaiting {
    /// Its place among those that wait.
    pub id: String,
    /// The setting's name, as `daemon.port`.
    pub setting: String,
}

/// A setting that does nothing any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfigUnused")]
pub struct ConfigUnused {
    /// The setting's name, as `computers`.
    pub id: String,
}

crate::object::objects!(
    ConfigArgs,
    ConfigView,
    ConfigFields,
    ConfigLists,
    ConfigMistake,
    ConfigWaiting,
    ConfigUnused,
);
