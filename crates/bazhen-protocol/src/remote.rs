//! What `bazhen remote app` and the desktop app on another computer say to each other, a line each,
//! over the person's own ssh. These lines are the one thing an app and a Bazhen of different
//! versions must both understand, so they are kept apart from the rest of the protocol: `v` counts
//! their form alone. A new field leaves it as it is, and a reader skips a field it doesn't know. It
//! grows only where a reader of the version before would misread a line, and the prefix, `v` and
//! `refused` with its `message` never change, so either side can always say why it goes no further.

use serde::{Deserialize, Serialize};

use crate::ids::HostId;
use crate::notices::PassResponse;

/// What each line of the command begins with: a shell's startup files may print others first.
pub const REMOTE_PREFIX: &str = "bazhen-remote ";
/// The version of the lines this build writes, and the only one it reads.
pub const REMOTE_VERSION: u32 = 1;
/// How many digits an app's id has.
pub const APP_ID_DIGITS: usize = 32;

/// Whether `id` is written as an app's is: 32 lowercase hex digits, which it drew at random.
#[must_use]
pub fn is_app_id(id: &str) -> bool {
    id.len() == APP_ID_DIGITS && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A line of the command's, after its prefix: one of the three, beside the version it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteLine")]
pub struct RemoteLine {
    pub v: u32,
    /// The first line, unless it is a refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "RemoteGreeting"))]
    pub greeting: Option<RemoteGreeting>,
    /// One at once after a line of the app's, and more by itself. The newest counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "PassResponse"))]
    pub pass: Option<PassResponse>,
    /// The last line, where there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "RemoteRefusal"))]
    pub refused: Option<RemoteRefusal>,
}

/// Who and where the Bazhen on that computer is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteGreeting", rename_all = "camelCase")]
pub struct RemoteGreeting {
    pub daemon_id: HostId,
    /// Where it serves its page, on that computer's `127.0.0.1`.
    pub port: u16,
    pub version: String,
    /// What the person calls that computer; absent where they didn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub name: Option<String>,
}

/// Why the command ends, `message` in words to show. `code` is a string and no enum: a reader shows
/// the message of one it doesn't know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RemoteRefusal")]
pub struct RemoteRefusal {
    pub code: String,
    pub message: String,
}

/// What the app says on the command's input, beside a `v`, and the command to
/// `GET /v1/pass/computer`: which app asks for a pass. Said again, it asks for another.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ComputerPassRequest")]
pub struct ComputerPassRequest {
    /// The app's own, drawn once for that computer.
    #[cfg_attr(feature = "schema", schemars(regex(pattern = "^[0-9a-f]{32}$")))]
    pub id: String,
    /// What the list of devices calls it.
    #[cfg_attr(
        feature = "schema",
        schemars(length(min = 1, max = crate::notices::DEVICE_NAME_MAX))
    )]
    pub name: String,
}

/// Whoever knows an app's id may ask as that app, so it isn't shown.
impl std::fmt::Debug for ComputerPassRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComputerPassRequest")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

crate::object::objects!(
    RemoteLine,
    RemoteGreeting,
    RemoteRefusal,
    ComputerPassRequest,
);

#[cfg(test)]
mod tests {
    use super::*;

    fn line(greeting: Option<RemoteGreeting>, pass: Option<PassResponse>) -> RemoteLine {
        RemoteLine {
            v: REMOTE_VERSION,
            greeting,
            pass,
            refused: None,
        }
    }

    /// An app of another version reads these, so they are written out here to the letter.
    #[test]
    fn writes_each_line_of_version_1_as_apps_of_every_version_read_it() {
        let greeting = RemoteGreeting {
            daemon_id: HostId::parse("host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d").unwrap(),
            port: 7900,
            version: "0.1.0".to_owned(),
            name: Some("Mac".to_owned()),
        };
        let unnamed = RemoteGreeting {
            name: None,
            ..greeting.clone()
        };
        let pass = PassResponse {
            pass: "p".to_owned(),
            expires_in_ms: 600_000,
        };
        let refused = RemoteLine {
            refused: Some(RemoteRefusal {
                code: "revoked".to_owned(),
                message: "m".to_owned(),
            }),
            ..line(None, None)
        };
        let written = [
            line(Some(greeting), None),
            line(Some(unnamed), None),
            line(None, Some(pass)),
            refused,
        ]
        .map(|line| serde_json::to_string(&line).unwrap());
        assert_eq!(
            written,
            [
                r#"{"v":1,"greeting":{"daemonId":"host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d","port":7900,"version":"0.1.0","name":"Mac"}}"#,
                r#"{"v":1,"greeting":{"daemonId":"host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d","port":7900,"version":"0.1.0"}}"#,
                r#"{"v":1,"pass":{"pass":"p","expiresInMs":600000}}"#,
                r#"{"v":1,"refused":{"code":"revoked","message":"m"}}"#,
            ]
        );
    }

    #[test]
    fn shows_no_apps_id_and_no_pass() {
        let asked = ComputerPassRequest {
            id: "s3cret".to_owned(),
            name: "PC".to_owned(),
        };
        let given = line(
            None,
            Some(PassResponse {
                pass: "s3cret".to_owned(),
                expires_in_ms: 1,
            }),
        );
        let shown = format!("{asked:?} {given:?}");
        assert!(shown.contains("PC") && !shown.contains("s3cret"), "{shown}");
    }

    #[test]
    fn knows_an_apps_id_by_its_32_lowercase_hex_digits() {
        let id = "0123456789abcdef".repeat(2);
        assert!(is_app_id(&id));
        for bad in [
            id.get(1..).unwrap(),
            &format!("{id}0"),
            &id.to_uppercase(),
            &id.replace('a', "g"),
            "",
        ] {
            assert!(!is_app_id(bad), "{bad}");
        }
    }
}
