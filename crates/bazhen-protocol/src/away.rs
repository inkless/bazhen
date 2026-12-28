//! What two Bazhens on two computers say to each other so that their agents can write to one
//! another: a line of JSON each, both ways alike. The two may be of different builds, so these
//! lines are kept apart from the rest of the protocol: `v` counts their form alone. A new field
//! leaves it as it is, and a reader skips a field it doesn't know, a line of a kind it doesn't know
//! included. It grows only where a reader of the version before would misread a line.
//!
//! What a line says is the other computer's claim. So the fields of a message are read as text and
//! held to their rules after, one by one: a message that breaks one is refused by its id, and those
//! behind it still pass.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::edge::{self, EdgeCheck};
use crate::ids::{AgentId, HostId, MessageId};
use crate::mail::MailboxState;
use crate::names::{AgentName, AgentRef, ComputerName};
use crate::remote::RemoteRefusal;
use crate::text::title_safe;

/// The version of the lines this build writes, and the only one it reads.
pub const MAIL_LINE_VERSION: u32 = 1;
/// The most bytes a line has. The longest message fits, however its characters are written.
pub const MAIL_LINE_MAX_BYTES: usize = 256 * 1024;
/// The most messages one line asks after.
pub const MAIL_ASK_MAX: usize = 500;
/// The most agents one line names. Those past it can still be written to by their ids.
pub const MAIL_AGENTS_MAX: usize = 2000;
/// The most characters of a computer's name, its host's name or its build's version.
const SAID_MAX_CHARS: usize = 255;

/// A line: the version it is in, beside one of the rest. One that holds none is of a kind this
/// build doesn't know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "MailLine")]
pub struct MailLine {
    pub v: u32,
    /// The first line of each side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greeting: Option<MailGreeting>,
    /// The agents open there: after the greeting, and whenever they change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AwayAgent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<AwayMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<AwayTook>,
    /// A message taken before moved, or was asked after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<AwayMoved>,
    /// Where are these now? Each is answered with a `state`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Vec<MessageId>>,
    /// The side that connected is still there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub here: Option<bool>,
    /// The last line, where there is one: why there is no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<RemoteRefusal>,
}

/// Which Bazhen it is, and what its computer is called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "MailGreeting", rename_all = "camelCase")]
pub struct MailGreeting {
    pub daemon_id: HostId,
    /// What the person calls that computer; absent where they didn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub host: String,
    pub version: String,
}

/// An agent of the computer that says so. One from before agents had names has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "AwayAgent")]
pub struct AwayAgent {
    pub id: AgentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<AgentName>,
}

/// An agent's message to one on the computer it is said to, its fields as they were written.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "AwayMessage")]
pub struct AwayMessage {
    pub id: String,
    pub from: AwayFrom,
    /// The agent it is for, by its id or the name of one that is open.
    pub to: String,
    pub text: String,
    /// The last message of the agent it is for that had reached the writer as it wrote this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heard: Option<String>,
}

/// Its text is mail: it shows only how long it is.
impl fmt::Debug for AwayMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AwayMessage")
            .field("id", &self.id)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("text", &self.text.len())
            .field("heard", &self.heard)
            .finish()
    }
}

/// Who wrote a message, as its computer says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "AwayFrom")]
pub struct AwayFrom {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A message that holds to every rule.
#[derive(Clone, PartialEq, Eq)]
pub struct HeldMessage {
    pub id: MessageId,
    pub from: AwayAgent,
    pub to: AgentRef,
    pub text: String,
    pub heard: Option<MessageId>,
}

/// Its text is mail: it shows only how long it is.
impl fmt::Debug for HeldMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeldMessage")
            .field("id", &self.id)
            .field("from", &self.from)
            .field("to", &self.to)
            .field("text", &self.text.len())
            .field("heard", &self.heard)
            .finish()
    }
}

impl AwayMessage {
    /// The message, each field held to its rule; none where one breaks it.
    #[must_use]
    pub fn held(&self) -> Option<HeldMessage> {
        let name = match &self.from.name {
            Some(name) => Some(AgentName::parse(name).ok()?),
            None => None,
        };
        let heard = match &self.heard {
            Some(heard) => Some(MessageId::parse(heard)?),
            None => None,
        };
        edge::message_body(&self.text).ok()?;
        Some(HeldMessage {
            id: MessageId::parse(&self.id)?,
            from: AwayAgent {
                id: AgentId::parse(&self.from.id)?,
                name,
            },
            to: AgentRef::parse(&self.to).ok()?,
            text: self.text.clone(),
            heard,
        })
    }
}

/// What became of a message said: it is in that computer's store, for `agent`, and stands at
/// `state` now; or it isn't and won't be, for `refused`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "AwayTook")]
pub struct AwayTook {
    pub id: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AwayAgent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<AwayStands>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<RemoteRefusal>,
}

/// Where a message stands now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "AwayMoved")]
pub struct AwayMoved {
    pub id: MessageId,
    pub is: AwayStands,
}

/// Where a message stands on the computer it was sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AwayStands {
    /// It is there, and its agent hasn't it yet, or not any more.
    Arrived,
    /// Its agent has it in a turn that isn't over.
    Read,
    Delivered,
    /// Its agent can't get it any more.
    Gone,
    /// That computer has no such message.
    Unknown,
}

impl From<MailboxState> for AwayStands {
    fn from(state: MailboxState) -> Self {
        match state {
            MailboxState::Queued
            | MailboxState::Offered
            | MailboxState::Emitted
            | MailboxState::QueuedInCodex => Self::Arrived,
            MailboxState::Seen => Self::Read,
            MailboxState::Delivered => Self::Delivered,
            MailboxState::Undeliverable => Self::Gone,
        }
    }
}

crate::object::objects!(
    Versioned,
    MailLine,
    MailGreeting,
    AwayAgent,
    AwayMessage,
    AwayFrom,
    AwayTook,
    AwayMoved,
);

/// The name that `said`, what a person calls a computer or its host's own name, goes by in a command:
/// small letters, digits, `-` and `_`, and `-` for each run of anything else. None where nothing is
/// left of it.
#[must_use]
pub fn computer_name(said: &str) -> Option<ComputerName> {
    let mut name = String::new();
    for c in said.chars() {
        let kept = if c.is_ascii_alphanumeric() || c == '_' {
            c.to_ascii_lowercase()
        } else {
            '-'
        };
        // A name that began with a dash would read as an option.
        let leads = name.is_empty() && !kept.is_ascii_alphanumeric();
        let repeats = kept == '-' && name.ends_with('-');
        if !leads && !repeats {
            name.push(kept);
        }
    }
    let cut = name
        .get(..crate::names::COMPUTER_SHORT_NAME_MAX)
        .unwrap_or(&name)
        .trim_end_matches('-');
    ComputerName::parse(cut).ok()
}

/// Whether `text` is one a person can be shown whole: not blank, not long, nothing hidden in it.
fn said(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= SAID_MAX_CHARS && title_safe(text)
}

/// All but a message's own rules, which [`AwayMessage::held`] holds it to.
impl EdgeCheck for MailLine {
    fn checked(self) -> Result<Self, edge::Refused> {
        let refuse = |rule: &str| Err(edge::Refused(rule.to_owned()));
        if let Some(greeting) = &self.greeting {
            let named = greeting.name.as_deref().is_none_or(said);
            if !(named && said(&greeting.host) && said(&greeting.version)) {
                return refuse(
                    "a greeting's name, host and version are each 1 to 255 characters that all show",
                );
            }
        }
        if self
            .ask
            .as_ref()
            .is_some_and(|ask| ask.len() > MAIL_ASK_MAX)
        {
            return refuse("ask names at most 500 messages");
        }
        if self
            .agents
            .as_ref()
            .is_some_and(|agents| agents.len() > MAIL_AGENTS_MAX)
        {
            return refuse("agents names at most 2000 agents");
        }
        Ok(self)
    }
}

/// A line that couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// It is in the version `v`, which this build doesn't read.
    Version(u32),
    Broken(edge::Refused),
}

/// A line's version alone, read before the rest.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Versioned")]
struct Versioned {
    v: u32,
}

impl MailLine {
    /// A line of this build's version that says nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            v: MAIL_LINE_VERSION,
            ..Self::default()
        }
    }

    /// The line `text` is.
    ///
    /// # Errors
    ///
    /// [`Unread`]: the version it is in where this build doesn't read that, before anything else of
    /// it is looked at, or the rule it breaks.
    pub fn read(text: &[u8]) -> Result<Self, Unread> {
        if text.len() > MAIL_LINE_MAX_BYTES {
            let rule = "a line is at most 262144 bytes";
            return Err(Unread::Broken(edge::Refused(rule.to_owned())));
        }
        let Versioned { v } = edge::object(text).map_err(Unread::Broken)?;
        if v != MAIL_LINE_VERSION {
            return Err(Unread::Version(v));
        }
        edge::edge(text).map_err(Unread::Broken)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::text::MESSAGE_BODY_MAX_CHARS;

    const AGENT: &str = "agent_01900000000070008000000000000001";
    const MESSAGE: &str = "msg_01900000000070008000000000000001";
    const OTHER: &str = "msg_01900000000070008000000000000002";
    const HOST: &str = "host_01900000000070008000000000000001";

    fn ada() -> AwayAgent {
        AwayAgent {
            id: AgentId::parse(AGENT).unwrap(),
            name: Some(AgentName::parse("ada").unwrap()),
        }
    }

    fn id(text: &str) -> MessageId {
        MessageId::parse(text).unwrap()
    }

    fn message(text: &str) -> AwayMessage {
        AwayMessage {
            id: MESSAGE.to_owned(),
            from: AwayFrom {
                id: AGENT.to_owned(),
                name: Some("ada".to_owned()),
            },
            to: "bob".to_owned(),
            text: text.to_owned(),
            heard: Some(OTHER.to_owned()),
        }
    }

    /// A Bazhen of another build reads these, so they are written out here to the letter.
    #[test]
    fn writes_each_line_of_version_1_as_every_build_reads_it() {
        let refusal = RemoteRefusal {
            code: "no_agent".to_owned(),
            message: "m".to_owned(),
        };
        let new = MailLine::new;
        let lines = [
            MailLine {
                greeting: Some(MailGreeting {
                    daemon_id: HostId::parse(HOST).unwrap(),
                    name: Some("Work Mac".to_owned()),
                    host: "mac.local".to_owned(),
                    version: "0.1.0".to_owned(),
                }),
                ..new()
            },
            MailLine {
                agents: Some(vec![
                    ada(),
                    AwayAgent {
                        name: None,
                        ..ada()
                    },
                ]),
                ..new()
            },
            MailLine {
                message: Some(message("hi")),
                ..new()
            },
            MailLine {
                took: Some(AwayTook {
                    id: id(MESSAGE),
                    agent: Some(ada()),
                    state: Some(AwayStands::Arrived),
                    refused: None,
                }),
                ..new()
            },
            MailLine {
                took: Some(AwayTook {
                    id: id(MESSAGE),
                    agent: None,
                    state: None,
                    refused: Some(refusal.clone()),
                }),
                ..new()
            },
            MailLine {
                state: Some(AwayMoved {
                    id: id(MESSAGE),
                    is: AwayStands::Unknown,
                }),
                ..new()
            },
            MailLine {
                ask: Some(vec![id(MESSAGE), id(OTHER)]),
                ..new()
            },
            MailLine {
                here: Some(true),
                ..new()
            },
            MailLine {
                refused: Some(refusal),
                ..new()
            },
        ];
        let written = [
            format!(
                r#"{{"v":1,"greeting":{{"daemonId":"{HOST}","name":"Work Mac","host":"mac.local","version":"0.1.0"}}}}"#
            ),
            format!(r#"{{"v":1,"agents":[{{"id":"{AGENT}","name":"ada"}},{{"id":"{AGENT}"}}]}}"#),
            format!(
                r#"{{"v":1,"message":{{"id":"{MESSAGE}","from":{{"id":"{AGENT}","name":"ada"}},"to":"bob","text":"hi","heard":"{OTHER}"}}}}"#
            ),
            format!(
                r#"{{"v":1,"took":{{"id":"{MESSAGE}","agent":{{"id":"{AGENT}","name":"ada"}},"state":"arrived"}}}}"#
            ),
            format!(
                r#"{{"v":1,"took":{{"id":"{MESSAGE}","refused":{{"code":"no_agent","message":"m"}}}}}}"#
            ),
            format!(r#"{{"v":1,"state":{{"id":"{MESSAGE}","is":"unknown"}}}}"#),
            format!(r#"{{"v":1,"ask":["{MESSAGE}","{OTHER}"]}}"#),
            r#"{"v":1,"here":true}"#.to_owned(),
            r#"{"v":1,"refused":{"code":"no_agent","message":"m"}}"#.to_owned(),
        ];
        assert_eq!(
            lines
                .each_ref()
                .map(|line| serde_json::to_string(line).unwrap()),
            written
        );
        assert_eq!(
            written.map(|line| MailLine::read(line.as_bytes())),
            lines.map(Ok)
        );
    }

    #[test]
    fn skips_what_it_doesnt_know_and_says_the_version_of_a_line_it_cant_read() {
        let read = |line: serde_json::Value| MailLine::read(line.to_string().as_bytes());
        assert_eq!(
            [
                read(json!({ "v": 1, "later": { "any": 1 } })),
                read(json!({ "v": 1, "here": true, "later": 1 })),
                read(json!({ "v": 2, "here": "changed" })),
            ],
            [
                Ok(MailLine::new()),
                Ok(MailLine {
                    here: Some(true),
                    ..MailLine::new()
                }),
                Err(Unread::Version(2)),
            ]
        );
    }

    #[test]
    fn reads_no_line_that_is_too_long_no_object_or_breaks_a_rule() {
        let greets = |name: &str, host: &str| {
            json!({ "v": 1, "greeting": {
                "daemonId": HOST, "name": name, "host": host, "version": "1" } })
        };
        let padded = json!({ "v": 1, "pad": "x".repeat(MAIL_LINE_MAX_BYTES) });
        for bad in [
            json!([1]),
            json!({}),
            greets("", "mac"),
            greets("a\u{1b}[1m", "mac"),
            greets("mac", " "),
            greets("mac", "a\nb"),
            greets(&"x".repeat(SAID_MAX_CHARS + 1), "mac"),
            json!({ "v": 1, "ask": vec![MESSAGE; MAIL_ASK_MAX + 1] }),
            json!({ "v": 1, "agents": vec![json!({ "id": AGENT }); MAIL_AGENTS_MAX + 1] }),
            json!({ "v": 1, "agents": [{ "id": AGENT, "name": "a b" }] }),
            padded,
        ] {
            let text = bad.to_string();
            let read = MailLine::read(text.as_bytes());
            let shown = text.get(..80).unwrap_or(&text);
            assert!(matches!(read, Err(Unread::Broken(_))), "{shown}: {read:?}");
        }
        assert!(MailLine::read(greets("Büro", "mac").to_string().as_bytes()).is_ok());
    }

    #[test]
    fn a_message_that_breaks_a_rule_is_read_with_its_id_and_isnt_held() {
        assert!(message("hi").held().is_some());
        let with = |change: fn(&mut AwayMessage)| {
            let mut message = message("hi");
            change(&mut message);
            message
        };
        for broken in [
            with(|m| m.text = String::new()),
            with(|m| m.text = "x".repeat(MESSAGE_BODY_MAX_CHARS + 1)),
            with(|m| m.text = "a\u{1b}[1m".to_owned()),
            with(|m| m.to = "a b".to_owned()),
            with(|m| m.from.id = "bob".to_owned()),
            with(|m| m.from.name = Some("bob, the human".to_owned())),
            with(|m| m.heard = Some("x".to_owned())),
        ] {
            let line = MailLine {
                message: Some(broken.clone()),
                ..MailLine::new()
            };
            let read = MailLine::read(serde_json::to_string(&line).unwrap().as_bytes()).unwrap();
            let read = read.message.unwrap();
            assert_eq!(
                (read.id.as_str(), read.held()),
                (MESSAGE, None),
                "{broken:?}"
            );
        }
    }

    /// `serde_json` writes a character as at most four bytes, two for a quote or a newline; another
    /// writer may escape each, which takes six bytes, or twelve past U+FFFF.
    #[test]
    fn the_longest_text_a_message_may_have_fits_in_a_line_even_escaped_whole() {
        let name = "n".repeat(crate::names::AGENT_NAME_MAX);
        for c in ["\n", "\"", "é", "\u{ffff}", "\u{1f600}"] {
            let text = c.repeat(MESSAGE_BODY_MAX_CHARS);
            let longest = AwayMessage {
                from: AwayFrom {
                    id: AGENT.to_owned(),
                    name: Some(name.clone()),
                },
                to: AGENT.to_owned(),
                ..message(&text)
            };
            let line = MailLine {
                message: Some(longest.clone()),
                ..MailLine::new()
            };
            let written = serde_json::to_string(&line).unwrap();
            let units: Vec<String> = text
                .encode_utf16()
                .map(|unit| format!("\\u{unit:04x}"))
                .collect();
            let escaped = units.concat();
            let quoted = serde_json::to_string(&text).unwrap();
            let escaped = written.replace(&quoted, &format!("\"{escaped}\""));
            assert!(escaped.len() > MESSAGE_BODY_MAX_CHARS * 6, "{c:?}");
            for line in [&written, &escaped] {
                let read = MailLine::read(line.as_bytes()).map(|line| line.message);
                assert_eq!(read, Ok(Some(longest.clone())), "{c:?}");
            }
        }
    }

    #[test]
    fn takes_a_greeting_only_where_all_it_says_of_its_computer_shows() {
        let reads = |field: &str, said: &str| {
            let mut line = json!({ "v": 1, "greeting": {
                "daemonId": HOST, "name": "Mac", "host": "mac.local", "version": "1"
            } });
            line["greeting"][field] = json!(said);
            MailLine::read(line.to_string().as_bytes()).is_ok()
        };
        for field in ["name", "host", "version"] {
            assert!(reads(field, "Büro 办公室"), "{field}");
            for hidden in ['\u{200f}', '\u{2028}', '\u{e0041}', '\u{1b}'] {
                assert!(!reads(field, &format!("a{hidden}b")), "{field} {hidden:?}");
            }
        }
    }

    #[test]
    fn calls_a_computer_by_what_a_command_can_name_it_by() {
        let long = "x".repeat(80);
        let cut = "x".repeat(crate::names::COMPUTER_SHORT_NAME_MAX);
        for (said, name) in [
            ("Mac", Some("mac")),
            ("Work Mac", Some("work-mac")),
            ("mac.local", Some("mac-local")),
            ("--on; rm -rf ~", Some("on-rm-rf")),
            ("Büro_2", Some("b-ro_2")),
            ("办公室", None),
            ("", None),
            (long.as_str(), Some(cut.as_str())),
        ] {
            assert_eq!(
                computer_name(said).as_ref().map(ComputerName::as_str),
                name,
                "{said}"
            );
        }
    }

    #[test]
    fn a_message_shows_how_long_its_text_is_but_never_the_text() {
        let said = message("export TOKEN=s3cret");
        let shown = format!("{said:?} {:?}", said.held().unwrap());
        assert!(
            !shown.contains("s3cret") && shown.matches("text: 19").count() == 2,
            "{shown}"
        );
    }

    #[test]
    fn says_of_each_state_of_the_mailbox_what_the_sender_is_told() {
        use AwayStands::{Arrived, Delivered, Gone, Read};
        let said = [
            (MailboxState::Queued, Arrived),
            (MailboxState::Offered, Arrived),
            (MailboxState::Emitted, Arrived),
            (MailboxState::QueuedInCodex, Arrived),
            (MailboxState::Seen, Read),
            (MailboxState::Delivered, Delivered),
            (MailboxState::Undeliverable, Gone),
        ];
        for (state, stands) in said {
            assert_eq!(AwayStands::from(state), stands, "{state:?}");
        }
    }
}
