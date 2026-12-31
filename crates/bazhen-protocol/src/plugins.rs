//! Plugins the human confirms: each is a folder of up to 32 texts, all of which a paired device shows
//! before the daemon runs its own copy of them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The most characters a plugin's name holds.
pub const PLUGIN_NAME_MAX: usize = 32;

/// The most plugins that wait to be confirmed which are read.
pub const PLUGINS_WAITING_MAX: usize = 16;

/// The largest file that can be confirmed, in bytes: a person reads all of it.
pub const PLUGIN_TEXT_MAX: usize = 64 * 1024;

/// How long a part may run when `plugin.toml` doesn't say, and at most, in seconds.
pub const PLUGIN_SECONDS_DEFAULT: u32 = 10;
pub const PLUGIN_SECONDS_MAX: u32 = 120;

/// The most bytes a web page in the notebook may have to be drawn, and so the most a plugin may make of
/// one: 10 MiB.
pub const PAGE_MAX_BYTES: u64 = 10 << 20;

/// Whether `name` can name a plugin: 1 to [`PLUGIN_NAME_MAX`] of `a-z`, `0-9` and `-`.
#[must_use]
pub fn is_plugin_name(name: &str) -> bool {
    (1..=PLUGIN_NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The most names of what isn't part of a plugin that an offer has; it counts the rest.
pub const PLUGIN_PASSED_OVER_SHOWN: usize = 8;

/// `GET /v1/plugins/:name/offer`: what confirming the plugin now would confirm, and what runs until
/// then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginOffer", rename_all = "camelCase")]
pub struct PluginOffer {
    pub name: String,
    /// Of the name and of `now`: a confirmation carries it back.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{64}$")))]
    pub fingerprint: String,
    pub title: String,
    pub now: PluginContents,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<PluginContents>")
    )]
    pub confirmed: Option<PluginContents>,
    /// Whether what is held as confirmed was changed in the daemon's database: it doesn't run, and
    /// `confirmed` is null.
    pub altered: bool,
    /// What is in the folder and isn't part of the plugin: the first by path, and how many more.
    #[cfg_attr(feature = "schema", schemars(length(max = PLUGIN_PASSED_OVER_SHOWN)))]
    pub passed_over: Vec<String>,
    pub passed_over_more: u32,
}

/// A plugin whole: all that a person confirms besides its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginContents", rename_all = "camelCase")]
pub struct PluginContents {
    pub folder: String,
    /// Where the folder leads, where that isn't the folder itself.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub leads_to: Option<String>,
    /// The files it makes, each as `config.toml` names it and with where that leads.
    pub pages: Vec<String>,
    /// What it does; none where this Bazhen can't read its `plugin.toml`.
    pub parts: Vec<PluginPart>,
    /// By path.
    pub files: Vec<PluginFile>,
}

/// One thing a plugin does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginPart", rename_all = "camelCase")]
pub struct PluginPart {
    pub name: String,
    /// The path in the folder of the script it runs.
    pub run: String,
    pub time_limit_seconds: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PluginFile", rename_all = "camelCase")]
pub struct PluginFile {
    pub path: String,
    pub text: String,
    /// Whether it is marked as a program.
    pub is_program: bool,
}

/// The text is a file of the user's: it shows only how long it is.
impl fmt::Debug for PluginFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginFile")
            .field("path", &self.path)
            .field("text", &self.text.len())
            .field("is_program", &self.is_program)
            .finish()
    }
}

/// `POST /v1/plugins/:name/confirm`, from a paired device: `fingerprint` is the offer's it read, and
/// anything changed since is a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ConfirmPluginRequest")]
pub struct ConfirmPluginRequest {
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{64}$")))]
    pub fingerprint: String,
}

crate::object::objects!(
    PluginOffer,
    PluginContents,
    PluginPart,
    PluginFile,
    ConfirmPluginRequest,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_offer_of_a_plugin_shows_lengths_but_never_a_text() {
        let contents = || PluginContents {
            folder: "/config/plugins/tickets".to_owned(),
            leads_to: None,
            pages: Vec::new(),
            parts: Vec::new(),
            files: vec![PluginFile {
                path: "links.sh".to_owned(),
                text: "s3cret".to_owned(),
                is_program: true,
            }],
        };
        let offer = PluginOffer {
            name: "tickets".to_owned(),
            fingerprint: "0".repeat(64),
            title: "Tickets".to_owned(),
            now: contents(),
            confirmed: Some(contents()),
            altered: false,
            passed_over: Vec::new(),
            passed_over_more: 0,
        };
        hides_the_secret(&offer, &["tickets", "links.sh", "6"]);
    }

    #[test]
    fn takes_only_short_plain_names() {
        for name in ["notify", "a", "find-box-2", &"x".repeat(PLUGIN_NAME_MAX)] {
            assert!(is_plugin_name(name), "{name}");
        }
        for name in ["", "Notify", "a_b", "a/b", "..", "é", &"x".repeat(33)] {
            assert!(!is_plugin_name(name), "{name}");
        }
    }
}
