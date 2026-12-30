//! The daily look for a newer Bazhen as people hear of it: what the human sets of it in Settings, and
//! what doctor says.

use serde::{Deserialize, Serialize};

use crate::daemon::InstalledBy;
use crate::latest::Released;

/// Whether the daemon looks for a newer Bazhen once a day: `never`, whatever is set, where it runs in a
/// checkout or is a build between releases; `off` by the switch in Settings; or `on`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Looking {
    Never,
    Off,
    On,
}

/// `POST /v1/updates/look`: the switch in Settings, for a paired device alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SwitchLookRequest")]
pub struct SwitchLookRequest {
    pub on: bool,
}

/// `POST /v1/updates/look`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "SwitchLookResponse")]
pub struct SwitchLookResponse {}

/// `POST /v1/updates/close`: the human closed the line that says a newer Bazhen is here. For a paired
/// device alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CloseUpdateRequest")]
pub struct CloseUpdateRequest {
    /// The version the line named. Where another one is the newest by now, nothing is closed.
    #[cfg_attr(
        feature = "schema",
        schemars(regex(pattern = crate::latest::RELEASED_PATTERN))
    )]
    pub version: String,
}

/// `POST /v1/updates/close`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "CloseUpdateResponse")]
pub struct CloseUpdateResponse {}

/// `POST /v1/updates/restart`: Bazhen restarts, into the version that is installed. It is answered once the
/// command that does it runs. For a paired device alone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RestartResponse")]
pub struct RestartResponse {}

/// What doctor says of the look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Updates", rename_all = "camelCase")]
pub struct Updates {
    pub looking: Looking,
    /// When the last look began; none before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub looked_at: Option<String>,
    /// Why that look failed, in the daemon's own words; none where it didn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub failed: Option<String>,
    /// The newer version that is known of, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "NewerVersion"))]
    pub newer: Option<NewerVersion>,
}

/// A version newer than the daemon's, and how the person gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NewerVersion")]
pub struct NewerVersion {
    pub version: String,
    /// What installs it, where a package manager installed this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub command: Option<String>,
    /// The address of its page on GitHub.
    pub page: String,
}

crate::object::objects!(
    SwitchLookRequest,
    SwitchLookResponse,
    CloseUpdateRequest,
    CloseUpdateResponse,
    RestartResponse,
    Updates,
    NewerVersion,
);

impl NewerVersion {
    /// `version`, for an install put there `by`; none where that isn't known.
    pub fn of(version: Released, by: Option<InstalledBy>) -> Self {
        let command = by.and_then(|by| match by {
            InstalledBy::Homebrew => Some("brew upgrade bazhen"),
            InstalledBy::Npm => Some("npm install -g bazhen@latest"),
            InstalledBy::Cargo => Some("cargo binstall bazhen"),
            InstalledBy::Bazhen | InstalledBy::Archive => None,
        });
        Self {
            version: version.to_string(),
            command: command.map(str::to_owned),
            page: format!("https://github.com/inkless/bazhen/releases/tag/v{version}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_command_of_the_package_manager_that_installed_it_and_the_page_of_the_version() {
        let newer = |by| NewerVersion::of(Released::parse("0.3.0-beta.2").unwrap(), by);
        let commands = [
            Some(InstalledBy::Homebrew),
            Some(InstalledBy::Npm),
            Some(InstalledBy::Cargo),
            Some(InstalledBy::Bazhen),
            Some(InstalledBy::Archive),
            None,
        ]
        .map(|by| newer(by).command);
        assert_eq!(
            commands.each_ref().map(Option::as_deref),
            [
                Some("brew upgrade bazhen"),
                Some("npm install -g bazhen@latest"),
                Some("cargo binstall bazhen"),
                None,
                None,
                None,
            ]
        );
        assert_eq!(
            newer(None).page,
            "https://github.com/inkless/bazhen/releases/tag/v0.3.0-beta.2"
        );
    }
}
