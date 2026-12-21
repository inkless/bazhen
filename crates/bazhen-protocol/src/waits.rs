//! Waiting for an agent, a shell, a task or a reply to reach a condition: `POST /v1/waits`.

use std::fmt;

use serde::de::value::MapDeserializer;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::agents::Agent;
use crate::ids::{AgentId, MessageId, TaskId, TerminalId};
use crate::shells::Shell;
use crate::tasks::Task;

/// What an agent is waited on to be: a lifecycle state; `ended`, closed or failed; `ready`, its
/// harness up, as `running` says; or `idle`, its harness reporting an ended turn that came after
/// every message sent to it reached it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum AgentCondition {
    Starting,
    Running,
    Exited,
    Unknown,
    Lost,
    Closing,
    Closed,
    Failed,
    Ended,
    Ready,
    Idle,
}

impl AgentCondition {
    pub const ALL: [Self; 11] = [
        Self::Starting,
        Self::Running,
        Self::Exited,
        Self::Unknown,
        Self::Lost,
        Self::Closing,
        Self::Closed,
        Self::Failed,
        Self::Ended,
        Self::Ready,
        Self::Idle,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Unknown => "unknown",
            Self::Lost => "lost",
            Self::Closing => "closing",
            Self::Closed => "closed",
            Self::Failed => "failed",
            Self::Ended => "ended",
            Self::Ready => "ready",
            Self::Idle => "idle",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == text)
    }
}

/// What a shell is waited on to be: a lifecycle state, or `ended`, closed or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ShellCondition {
    Creating,
    Running,
    Exited,
    Unknown,
    Lost,
    Closing,
    Closed,
    Failed,
    Ended,
}

impl ShellCondition {
    pub const ALL: [Self; 9] = [
        Self::Creating,
        Self::Running,
        Self::Exited,
        Self::Unknown,
        Self::Lost,
        Self::Closing,
        Self::Closed,
        Self::Failed,
        Self::Ended,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Creating => "creating",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Unknown => "unknown",
            Self::Lost => "lost",
            Self::Closing => "closing",
            Self::Closed => "closed",
            Self::Failed => "failed",
            Self::Ended => "ended",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == text)
    }
}

/// What a task is waited on to be: `done` once it is finished done, or once no one is still on it
/// and someone completed their part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum TaskCondition {
    Done,
}

/// What a wait is on. A reply is the first message the recipient of `message_id` queued back to
/// its sender after it, which only that sender may wait on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitCondition", tag = "on", rename_all = "lowercase")]
pub enum WaitCondition {
    Agent {
        #[serde(rename = "agentId")]
        agent_id: AgentId,
        until: AgentCondition,
    },
    Shell {
        #[serde(rename = "shellId")]
        shell_id: TerminalId,
        until: ShellCondition,
    },
    /// Read as the schema says, and judged by the layer that serves `task`, which
    /// [`WaitCondition::layer`] hands it to.
    Task {
        #[serde(rename = "taskId")]
        task_id: TaskId,
        until: TaskCondition,
    },
    Reply {
        #[serde(rename = "messageId")]
        message_id: MessageId,
    },
    /// A kind of wait a layer serves, which the schema leaves out until a layer ships one.
    #[serde(skip)]
    Layer(LayerWait),
}

/// The kinds of wait the core judges, by the `on` that names each.
pub const CORE_WAITS: [&str; 3] = ["agent", "shell", "reply"];

/// The kinds of wait the schema lists, in its order, each read as it says: the core's, and
/// `task`, which a layer judges.
pub const SCHEMA_WAITS: [&str; 4] = ["agent", "shell", "task", "reply"];

impl WaitCondition {
    /// The condition as the layer that judges it reads it: a layer's wait as it is, and a wait on
    /// a task done as one on `task` with its `taskId` and `until`; `None` for a core wait.
    #[must_use]
    pub fn layer(&self) -> Option<LayerWait> {
        match self {
            Self::Layer(wait) => Some(wait.clone()),
            Self::Task {
                task_id,
                until: TaskCondition::Done,
            } => {
                let mut fields = Map::new();
                fields.insert(
                    "taskId".to_owned(),
                    Value::String(task_id.as_str().to_owned()),
                );
                fields.insert("until".to_owned(), Value::String("done".to_owned()));
                Some(LayerWait {
                    on: "task".to_owned(),
                    fields,
                })
            }
            Self::Agent { .. } | Self::Shell { .. } | Self::Reply { .. } => None,
        }
    }
}

/// The most fields a layer's wait takes, besides its `on`.
pub const LAYER_WAIT_MAX_FIELDS: usize = 16;

/// The most bytes a layer's wait's fields take, written as JSON.
pub const LAYER_WAIT_MAX_BYTES: usize = 4096;

/// How deep a layer's wait's field may nest: an object or array is one level.
pub const LAYER_WAIT_MAX_DEPTH: usize = 4;

/// The rule a layer's wait's kind holds to, as a refusal names it.
pub const LAYER_WAIT_KIND_RULE: &str =
    "on names a kind of wait: 1 to 64 lowercase letters, digits, _ and ., starting with a letter";

/// The rule a layer's wait's fields hold to, as a refusal names it.
pub const LAYER_WAIT_FIELDS_RULE: &str = "a layer's wait takes at most 16 fields, each named \
                                          once, of at most 4096 bytes, nesting at most 4 deep";

/// A wait on a kind a layer serves: the kind, and the fields the layer reads. Only the decoder
/// makes one, held to the bounds above; its `Debug` shows the kind and how many fields it has.
#[derive(Clone, PartialEq, Eq)]
pub struct LayerWait {
    on: String,
    fields: Map<String, Value>,
}

impl LayerWait {
    /// The kind of wait it names.
    #[must_use]
    pub fn on(&self) -> &str {
        &self.on
    }

    /// The fields the layer reads, `on` not among them.
    #[must_use]
    pub fn fields(&self) -> &Map<String, Value> {
        &self.fields
    }
}

impl fmt::Debug for LayerWait {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayerWait")
            .field("on", &self.on)
            .field("fields", &self.fields.len())
            .finish()
    }
}

/// Whether `name` is a kind of wait's name: a lowercase word, dotted.
#[must_use]
pub fn is_wait_kind(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// How deep `value` nests: a scalar not at all, an object or array one level past its deepest.
fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(fields) => 1 + fields.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// A layer's wait from a condition's entries, in the order they came, held to its bounds.
fn layer_wait(on: String, entries: Vec<(String, Value)>) -> Result<LayerWait, &'static str> {
    if !is_wait_kind(&on) {
        return Err(LAYER_WAIT_KIND_RULE);
    }
    let mut fields = Map::new();
    for (key, value) in entries {
        if key == "on" {
            continue;
        }
        if fields.len() == LAYER_WAIT_MAX_FIELDS
            || depth(&value) > LAYER_WAIT_MAX_DEPTH
            || fields.insert(key, value).is_some()
        {
            return Err(LAYER_WAIT_FIELDS_RULE);
        }
    }
    let bytes = serde_json::to_vec(&fields).map_err(|_| LAYER_WAIT_FIELDS_RULE)?;
    if bytes.len() > LAYER_WAIT_MAX_BYTES {
        return Err(LAYER_WAIT_FIELDS_RULE);
    }
    Ok(LayerWait { on, fields })
}

/// A condition read so far: a layer's wait, or the entries of a core one, every one kept in
/// order, a key sent twice too, for the derived decoder to read.
enum Read {
    Layer(LayerWait),
    Core(Vec<(String, Value)>),
}

/// The entries as the derived decoder reads them.
fn derived(entries: Vec<(String, Value)>) -> Result<WaitCondition, serde_json::Error> {
    let core: MapDeserializer<'_, _, serde_json::Error> = MapDeserializer::new(entries.into_iter());
    WaitCondition::deserialize(crate::object::Object(core))
}

/// Reads a condition's entries, and settles its `on` as the derived decoder does while it reads
/// them, so that what refuses one is said where the derived decoder says it.
struct Entries;

impl<'de> Visitor<'de> for Entries {
    type Value = Read;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("internally tagged enum WaitCondition")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<Self::Value, A::Error> {
        Err(de::Error::invalid_type(de::Unexpected::Seq, &self))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut entries = Vec::new();
        let mut on = None;
        while let Some(key) = map.next_key::<String>()? {
            if key == "on" {
                if on.is_some() {
                    return Err(de::Error::duplicate_field("on"));
                }
                let Tag(tag) = map.next_value()?;
                on = Some(tag.clone());
                entries.push((key, Value::String(tag)));
            } else {
                let value = map.next_value::<Value>()?;
                entries.push((key, value));
            }
        }
        match on {
            Some(on) if SCHEMA_WAITS.contains(&on.as_str()) => Ok(Read::Core(entries)),
            Some(on) => layer_wait(on, entries)
                .map(Read::Layer)
                .map_err(de::Error::custom),
            None => Err(de::Error::missing_field("on")),
        }
    }
}

/// A condition's `on`, read as the derived decoder reads its tag: a string, refused otherwise
/// where it stands.
struct Tag(String);

impl<'de> Deserialize<'de> for Tag {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_identifier(Tag(String::new()))
    }
}

impl Visitor<'_> for Tag {
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("variant identifier")
    }

    fn visit_str<E: de::Error>(self, tag: &str) -> Result<Self, E> {
        Ok(Self(tag.to_owned()))
    }
}

/// A condition's `on` reads one of the core's kinds by the derived decoder, which reads its
/// entries as it always did, each sent twice and each unknown included. Any other string names a
/// layer's kind, whose fields the daemon hands that layer.
impl<'de> Deserialize<'de> for WaitCondition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match deserializer.deserialize_any(Entries)? {
            Read::Layer(wait) => Ok(Self::Layer(wait)),
            Read::Core(entries) => derived(entries).map_err(de::Error::custom),
        }
    }
}

impl Serialize for WaitCondition {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Layer(wait) => {
                let mut map = serializer.serialize_map(Some(1 + wait.fields.len()))?;
                map.serialize_entry("on", &wait.on)?;
                for (key, value) in &wait.fields {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
            _ => Self::serialize(self, serializer),
        }
    }
}

/// `POST /v1/waits`: answered once the condition is met or can't be, or at `timeout_ms`, which is
/// at most `MESSAGE_WAIT_MAX_MS`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitRequest", rename_all = "camelCase")]
pub struct WaitRequest {
    pub condition: WaitCondition,
    #[cfg_attr(feature = "schema", schemars(range(max = crate::mail::MESSAGE_WAIT_MAX_MS)))]
    #[serde(deserialize_with = "crate::js_number::whole")]
    pub timeout_ms: u64,
    /// The caller waited on this condition before, and the daemon answered: a target gone from
    /// the state since then is judged gone, rather than refused as unknown.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::nullable::optional"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "bool"))]
    pub resumed: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum WaitVerdict {
    Met,
    /// It ended otherwise, or the task was cancelled.
    Never,
    /// A reply's message will never reach its recipient.
    Bounced,
    /// The timeout ran out first.
    Pending,
}

/// Where the condition stands, `said` as one line for a person, with what it is on as the
/// caller's `/v1/state` shows it: the agent (for a reply, its message's recipient), the shell or
/// the task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "WaitResponse", rename_all = "camelCase")]
pub struct WaitResponse {
    pub verdict: WaitVerdict,
    pub said: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Agent"))]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Shell"))]
    pub shell: Option<Shell>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "Task"))]
    pub task: Option<Task>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "MessageId"))]
    pub reply_id: Option<MessageId>,
}

crate::object::objects!(WaitRequest, WaitResponse,);

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::json;

    use super::{LayerWait, WaitCondition, WaitRequest};
    use crate::redaction::hides_the_secret;

    fn read(text: &str) -> Result<WaitCondition, String> {
        serde_json::from_str::<WaitCondition>(text).map_err(|err| err.to_string())
    }

    /// The condition as the derived decoder alone reads it, an array refused.
    fn derived(text: &str) -> Result<WaitCondition, String> {
        let mut de = serde_json::Deserializer::from_str(text);
        WaitCondition::deserialize(crate::object::Object(&mut de))
            .and_then(|condition| de.end().map(|()| condition))
            .map_err(|err| err.to_string())
    }

    fn layer(condition: &WaitCondition) -> &LayerWait {
        let WaitCondition::Layer(wait) = condition else {
            panic!("not a layer's wait: {condition:?}");
        };
        wait
    }

    #[test]
    fn reads_a_kind_no_core_wait_names_as_a_layer_s_with_its_fields_and_writes_it_back() {
        let text = r#"{"on":"note.kept","noteId":"note_1","depth":{"a":[1,{"b":null}]}}"#;
        let condition = read(text).unwrap();
        let wait = layer(&condition);
        assert_eq!(
            (wait.on(), serde_json::to_value(wait.fields()).unwrap()),
            (
                "note.kept",
                json!({"noteId": "note_1", "depth": {"a": [1, {"b": null}]}})
            )
        );
        let written = serde_json::to_string(&condition).unwrap();
        assert_eq!(read(&written).unwrap(), condition);
        let request = format!(r#"{{"condition":{text},"timeoutMs":0}}"#);
        assert_eq!(
            serde_json::from_str::<WaitRequest>(&request)
                .unwrap()
                .condition,
            condition
        );
    }

    #[test]
    fn shows_a_layer_s_wait_s_kind_and_how_many_fields_it_has_but_never_a_field() {
        let condition = read(r#"{"on":"note.kept","body":"export TOKEN=s3cret"}"#).unwrap();
        hides_the_secret(layer(&condition), &["\"note.kept\"", "fields: 1"]);
    }

    #[test]
    fn refuses_a_layer_s_wait_past_its_bounds_naming_the_bound_and_no_value() {
        let fields = |n: usize| {
            (0..n)
                .flat_map(|i| {
                    [
                        r#","f"#.to_owned(),
                        i.to_string(),
                        r#"":"s3cret""#.to_owned(),
                    ]
                })
                .collect::<String>()
        };
        let nested = |n: usize| format!("{}1{}", "[".repeat(n), "]".repeat(n));
        let long = "x".repeat(super::LAYER_WAIT_MAX_BYTES);
        let refused = [
            r#"{"on":"Note"}"#.to_owned(),
            r#"{"on":""}"#.to_owned(),
            format!(r#"{{"on":"{}"}}"#, "n".repeat(65)),
            r#"{"on":"note-kept","x":"s3cret"}"#.to_owned(),
            format!(r#"{{"on":"note.kept"{}}}"#, fields(17)),
            r#"{"on":"note.kept","x":"s3cret","x":"s3cret"}"#.to_owned(),
            format!(r#"{{"on":"note.kept","x":{}}}"#, nested(5)),
            format!(r#"{{"on":"note.kept","x":"{long}"}}"#),
        ]
        .map(|text| {
            let refusal = read(&text).unwrap_err();
            assert!(!refusal.contains("s3cret"), "{refusal}");
            refusal.split(" at line").next().unwrap().to_owned()
        });
        let (kind, fields_rule) = (
            super::LAYER_WAIT_KIND_RULE.to_owned(),
            super::LAYER_WAIT_FIELDS_RULE.to_owned(),
        );
        assert_eq!(
            refused,
            [
                kind.clone(),
                kind.clone(),
                kind.clone(),
                kind,
                fields_rule.clone(),
                fields_rule.clone(),
                fields_rule.clone(),
                fields_rule,
            ]
        );
        assert!(read(&format!(r#"{{"on":"note.kept"{}}}"#, fields(16))).is_ok());
        assert!(read(&format!(r#"{{"on":"note.kept","x":{}}}"#, nested(4))).is_ok());
    }

    /// A key a core wait reads, or one it doesn't.
    fn key() -> impl Strategy<Value = &'static str> {
        prop::sample::select(
            &[
                "on",
                "agentId",
                "until",
                "shellId",
                "taskId",
                "messageId",
                "x",
            ][..],
        )
    }

    /// A value, of the kinds a core wait reads and others.
    fn value() -> impl Strategy<Value = &'static str> {
        prop::sample::select(
            &[
                r#""agent""#,
                r#""shell""#,
                r#""task""#,
                r#""reply""#,
                r#""agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d""#,
                r#""term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d""#,
                r#""task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d""#,
                r#""msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d""#,
                r#""running""#,
                r#""idle""#,
                r#""done""#,
                "5",
                "null",
                "{}",
                "[]",
            ][..],
        )
    }

    proptest! {
        /// Every condition but one whose first `on` is a string no core wait names, which is a
        /// layer's wait, or refused as one.
        #[test]
        fn reads_every_core_wait_as_the_derived_decoder_does_and_any_other_on_as_a_layer_s(
            entries in prop::collection::vec((key(), value()), 0..6),
            array in any::<bool>(),
        ) {
            let text = if array {
                format!("[{}]", entries.iter().map(|(_, v)| *v).collect::<Vec<_>>().join(","))
            } else {
                let body: Vec<String> = entries.iter().map(|(k, v)| format!(r#""{k}":{v}"#)).collect();
                format!("{{{}}}", body.join(","))
            };
            let first_on = entries.iter().find(|(k, _)| *k == "on").map(|(_, v)| *v);
            let layer = !array
                && first_on.is_some_and(|on| on.starts_with('"') && !super::SCHEMA_WAITS.contains(&on.trim_matches('"')));
            if layer {
                let read = read(&text);
                prop_assert!(
                    matches!(&read, Ok(WaitCondition::Layer(_)))
                        || read.as_ref().is_err_and(|e| {
                            e.starts_with(super::LAYER_WAIT_FIELDS_RULE)
                                || e.starts_with("duplicate field `on`")
                        }),
                    "{} read {:?}", text, read
                );
            } else {
                prop_assert_eq!(read(&text), derived(&text), "{}", text);
            }
        }
    }
}
