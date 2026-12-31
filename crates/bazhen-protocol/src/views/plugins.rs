//! `plugins`: each plugin that waits, runs or was stopped, how its last runs ended, and what was last
//! confirmed and stopped. It says where a plugin's folder is, never what is in its files.

use serde::{Deserialize, Serialize};

use crate::ids::DeviceId;

/// The view of the plugins.
pub const PLUGINS: &str = "plugins";

/// How many confirmations and stops the `plugins` view shows, the newest first.
pub const PLUGIN_CHANGES_SHOWN: u32 = 20;

/// The `plugins` view's args: it takes none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginsArgs")]
pub struct PluginsArgs {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginsView")]
pub struct PluginsView {
    pub fields: PluginsFields,
    pub lists: PluginsLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginsFields")]
pub struct PluginsFields {
    /// What is wrong with the folder of plugins, or with `[plugins]` itself.
    pub problems: Vec<String>,
    /// How many more wait to be confirmed than are listed.
    pub more: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginsLists")]
pub struct PluginsLists {
    /// By name.
    pub plugins: Vec<PluginRow>,
    #[cfg_attr(feature = "schema", schemars(length(max = PLUGIN_CHANGES_SHOWN)))]
    pub changes: Vec<PluginChangeRow>,
}

/// What a plugin's folder holds beside what was confirmed: never confirmed; as confirmed; changed in
/// something; missing, its folder gone; unusable, which can't be confirmed as it is; or stopped since
/// it was confirmed, whatever its folder holds. What was confirmed runs in all but the first and the
/// last, unless `wontRun` says why it doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum PluginState {
    Waiting,
    Confirmed,
    Changed,
    Missing,
    Unusable,
    Stopped,
}

/// Something that a person confirms of a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PluginChanged {
    Files,
    Folder,
    LeadsTo,
    Pages,
}

/// While a confirmation is in force, `title`, `folder`, `leadsTo`, `pages` and `parts` are what was
/// confirmed, never what its folder holds now, which `changed` and the offer say. Only where that was
/// changed in the database are the first four the folder's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginRow", rename_all = "camelCase")]
pub struct PluginRow {
    /// The plugin's name.
    pub id: String,
    /// None where what holds it can't be read.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub title: Option<String>,
    pub state: PluginState,
    /// What differs from what was confirmed, when its state is `changed`.
    pub changed: Vec<PluginChanged>,
    /// Why its folder can't be confirmed as it is.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub folder: Option<String>,
    /// Where its folder leads, where that isn't the folder itself.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub leads_to: Option<String>,
    /// Whether the folder of plugins has one of its name too, which isn't used.
    pub beside_unused: bool,
    /// The files it makes, as `config.toml` names them.
    pub pages: Vec<String>,
    /// Those of them that another plugin makes, as that one comes before it by name. Only while it runs,
    /// and of those that run.
    pub made_by_others: Vec<PluginPageMaker>,
    /// What runs of it, or would once it is confirmed.
    pub parts: Vec<PluginPartRow>,
    /// The confirmation in force; none when nothing runs under this name.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<PluginConfirmation>")
    )]
    pub confirmation: Option<PluginConfirmation>,
    /// Why what was confirmed doesn't run.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub wont_run: Option<String>,
}

/// A page of one plugin that another makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginPageMaker")]
pub struct PluginPageMaker {
    /// As `config.toml` names it for the one that doesn't make it.
    pub page: String,
    /// The plugin that makes it.
    pub plugin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginPartRow", rename_all = "camelCase")]
pub struct PluginPartRow {
    pub name: String,
    pub run: String,
    pub time_limit_seconds: u32,
    /// The plugins, by name, that come before it: what one of them and it both want goes to that one.
    /// Only while it runs, and of those that run.
    pub behind: Vec<String>,
    /// How it last ended since the daemon started.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<PluginRun>")
    )]
    pub last_run: Option<PluginRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginRun")]
pub struct PluginRun {
    /// When it ended.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
    /// Why it failed, with the first of what it said then; none where it ended well.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub problem: Option<String>,
}

/// When a plugin was confirmed, and on which device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginConfirmation", rename_all = "camelCase")]
pub struct PluginConfirmation {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
    pub device_id: DeviceId,
    /// The device's name then.
    pub device_name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub device_paired_at: String,
}

/// A confirmation, or a stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginChangeRow", rename_all = "camelCase")]
pub struct PluginChangeRow {
    pub id: String,
    pub name: String,
    pub stopped: bool,
    pub folder: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub at: String,
    pub device_id: DeviceId,
    /// The device's name then.
    pub device_name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub device_paired_at: String,
}

crate::object::objects!(
    PluginsArgs,
    PluginsView,
    PluginsFields,
    PluginsLists,
    PluginRow,
    PluginPageMaker,
    PluginPartRow,
    PluginRun,
    PluginConfirmation,
    PluginChangeRow,
);
