//! What `bazhen remote app` and the desktop app on another computer say to each other, a line each,
//! over the person's own ssh. These lines are the one thing an app and a Bazhen of different
//! versions must both understand, so they are kept apart from the rest of the protocol, and `v`
//! counts what the app needs of a Bazhen: their form, and on its own computer, where it asks the
//! daemon by the socket, that of the health answer and of the pass. Health says the same number.
//!
//! Each side speaks its own version and the one before ([`spoken`]), so the two may be one apart,
//! whichever is older, and then both speak the lower. A new field leaves `v` as it is, and a reader
//! skips a field it doesn't know. It grows only where a reader of the version before would misread
//! a line. What is said before the other side's version is known stays readable by the version
//! before: the greeting, and all that the daemon answers on the socket, where the app never says
//! its own. The prefix, `v`, `refused` with its `message`, and health's `protocolId` and `v` never
//! change, so either side can always say why it goes no further.

mod printed;

use serde::{Deserialize, Serialize};

pub use self::printed::{PRINTED_BEFORE_MAX, Printed, TooMuch};

use crate::ids::HostId;
use crate::notices::PassResponse;

/// What each line of the command begins with: a shell's startup files may print others first.
pub const REMOTE_PREFIX: &str = "bazhen-remote ";
/// The version this build speaks, beside the one before. The app's own is in
/// `apps/electron/src/version.ts`, and a test holds the two equal.
pub const REMOTE_VERSION: u32 = 1;
/// The version of a daemon whose health answer has none: it is of before health said it.
pub const REMOTE_VERSION_UNSAID: u32 = 1;

/// Which of two sides is too old for the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Older {
    Ours,
    Theirs,
}

/// The version that sides of `ours` and `theirs` both speak: the lower, as each speaks its own and
/// the one before.
///
/// # Errors
/// Which side is too old, where they are two or more apart.
pub const fn spoken(ours: u32, theirs: u32) -> Result<u32, Older> {
    let (lower, older) = if ours < theirs {
        (ours, Older::Ours)
    } else {
        (theirs, Older::Theirs)
    };
    if ours.abs_diff(theirs) <= 1 {
        Ok(lower)
    } else {
        Err(older)
    }
}
/// How many digits an app's id has.
pub const APP_ID_DIGITS: usize = 32;

/// Whether `id` is written as an app's is: 32 lowercase hex digits, which it drew at random.
#[must_use]
pub fn is_app_id(id: &str) -> bool {
    id.len() == APP_ID_DIGITS && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The most characters of what stands for a computer after `ssh`.
pub const DESTINATION_MAX: usize = 255;

/// [`is_destination`] as the schema says it, but for its length.
#[cfg(any(test, feature = "schema"))]
pub(crate) const DESTINATION_PATTERN: &str = r"^(?:ssh:\/\/(?:[A-Za-z0-9_\.][A-Za-z0-9_\.-]*@)?[A-Za-z0-9_\.:\[][A-Za-z0-9_\.:\[\]-]*|(?:[A-Za-z0-9_\.][A-Za-z0-9_\.-]*@)?[A-Za-z0-9_\.:\[][A-Za-z0-9_\.:\[\]%-]*)$";

/// Whether `text` may stand for a computer after `ssh`: a name of the person's own config, `host`,
/// `user@host` or `ssh://user@host:port`, and never what ssh reads as an option. A `%` is for a plain
/// address alone, as in `fe80::1%eth0`: ssh decodes one in an `ssh://` name.
#[must_use]
pub fn is_destination(text: &str) -> bool {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'.';
    let (host, is_url) = match text.strip_prefix("ssh://") {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let (user, host) = match host.split_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, host),
    };
    let starts = |part: &str, more: &[u8]| {
        part.bytes()
            .next()
            .is_some_and(|b| word(b) || more.contains(&b))
    };
    let user =
        user.is_none_or(|user| starts(user, b"") && user.bytes().all(|b| word(b) || b == b'-'));
    let inside = |b: u8| word(b) || b":[]-".contains(&b) || (b == b'%' && !is_url);
    text.len() <= DESTINATION_MAX && user && starts(host, b":[") && host.bytes().all(inside)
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

    #[test]
    fn speaks_the_lower_of_two_versions_one_apart_and_says_which_is_older_beyond() {
        assert_eq!(
            [3, 4, 5, 6, 7].map(|theirs| spoken(5, theirs)),
            [Err(Older::Theirs), Ok(4), Ok(5), Ok(5), Err(Older::Ours)]
        );
        assert_eq!(spoken(1, u32::MAX), Err(Older::Ours));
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

    proptest::proptest! {
        #[test]
        fn the_schema_s_pattern_takes_exactly_what_may_stand_after_ssh(
            text in r"(ssh://)?([a_.-]{1,2}@)?[a:.\[-]?[a:\]%@/é\n-]{0,3}",
        ) {
            let pattern = regex_automata::meta::Regex::new(DESTINATION_PATTERN).unwrap();
            proptest::prop_assert_eq!(pattern.is_match(&text), is_destination(&text), "{}", text);
        }
    }

    /// The desktop app's own rule for the same text (`isDestination`), by its own cases.
    #[test]
    fn takes_what_a_person_types_after_ssh_and_never_what_it_reads_as_an_option() {
        for good in [
            "my-mac",
            "mac",
            "me@my-mac",
            "a.b_c@10.0.0.2",
            "fe80::1%eth0",
            "[fe80::1]",
            "ssh://me@my-mac:2222",
            "ssh://[fe80::1]:22",
            &"a".repeat(DESTINATION_MAX),
        ] {
            assert!(is_destination(good), "{good}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "me@-oProxyCommand=x",
            "-me@my-mac",
            "@my-mac",
            "me@",
            "me@you@my-mac",
            "my mac",
            "my-mac;x",
            "my-mac\n",
            "$(x)",
            "m\u{e4}c",
            "a/b",
            "%h",
            "ssh://",
            "ssh://-x",
            "ssh://my%2dmac",
            "ssh://my-mac/x",
            &"a".repeat(DESTINATION_MAX + 1),
        ] {
            assert!(!is_destination(bad), "{bad}");
        }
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
