//! The names the API checks: an agent's name, a reference to an agent by its name or id, and a
//! preset's key. Each decodes only from text the protocol accepts, so a reply naming anything else is
//! refused as zod refuses it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{Kind, is_id, kind};

/// The most characters an agent's name has.
pub const AGENT_NAME_MAX: usize = 40;

/// The most characters another computer's name has.
pub const COMPUTER_SHORT_NAME_MAX: usize = 40;

/// Why a computer's name isn't one, as the protocol words it.
pub const COMPUTER_NAME_RULE: &str =
    "a computer's name is 1 to 40 letters, digits, - or _, and starts with a letter or digit";

/// The prefix of every kind of Bazhen id: no name is a whole id of any.
const ID_PREFIXES: [&str; 13] = [
    "host", "env", "agent", "task", "asgn", "attn", "ntc", "msg", "term", "dev", "att", "lease",
    "obs",
];

/// The most characters a model's name has.
pub const MODEL_NAME_MAX: usize = 100;

/// The most characters a launcher's name has.
pub const LAUNCHER_NAME_MAX: usize = 32;

/// Why a launcher's name isn't one, as the protocol words it.
pub const LAUNCHER_NAME_RULE: &str =
    "a launcher's name is 1 to 32 of a-z, 0-9 and -, and starts with a letter or digit";

/// Why a model's name isn't one, as the protocol words it.
pub const MODEL_NAME_RULE: &str = "a model is 1 to 100 letters, digits, '.', '_', ':', '/', '-', '[' or ']', and starts with a letter or digit";

/// The most characters an effort has.
pub const EFFORT_MAX: usize = 40;

/// Why an effort isn't one, as the protocol words it.
pub const EFFORT_RULE: &str =
    "an effort is 1 to 40 letters, digits, '.', '_' or '-', and starts with a letter or digit";

/// The most bytes a label's key or value has.
pub const LABEL_WORD_MAX: usize = 64;

/// The most an agent's labels take together, in bytes as JSON writes them, so a list of agents
/// stays within its size. Any one label fits.
pub const LABELS_MAX_BYTES: usize = 160;

/// Why a label's key or value isn't one, as the protocol words it.
pub const LABEL_WORD_RULE: &str =
    "a label's key or value is 1 to 64 letters, digits, '.', '_' or '-'";

/// Why a past session's id isn't one, as the protocol words it.
pub const PAST_SESSION_ID_RULE: &str =
    "a past session is named by its id, a UUID in lowercase hex with its dashes";

/// Why a name isn't one, as the protocol words it.
pub const AGENT_NAME_RULE: &str =
    "a name is 1 to 40 letters, digits, - or _, starts with a letter or digit, and isn't an id";

/// An agent's name: 1 to 40 letters, digits, `-` or `_`, starting with a letter or digit, and never
/// exactly an id of any kind, so a command line never reads it as an option and a reference is
/// always one or the other.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentName(String);

/// Text that isn't an agent's name; it says the rule, in the protocol's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAName;

impl fmt::Display for NotAName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(AGENT_NAME_RULE)
    }
}

impl std::error::Error for NotAName {}

/// Text that is neither an agent's id nor a name, said as zod says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotARef;

impl fmt::Display for NotARef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invalid input")
    }
}

impl std::error::Error for NotARef {}

impl AgentName {
    /// # Errors
    ///
    /// `NotAName`, saying the rule, when `text` isn't a name.
    pub fn parse(text: &str) -> Result<Self, NotAName> {
        is_agent_name(text)
            .then(|| Self(text.to_owned()))
            .ok_or(NotAName)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_agent_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    let starts = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
    starts
        && text.len() <= AGENT_NAME_MAX
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !ID_PREFIXES.iter().any(|prefix| is_id(prefix, text))
}

/// What another computer goes by here: 1 to 40 letters, digits, `-` or `_`, starting with a letter or
/// digit, so it can stand in a command an agent is told to run.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ComputerName(String);

/// Text that isn't a computer's name; it says the rule, in the protocol's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAComputerName;

impl fmt::Display for NotAComputerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(COMPUTER_NAME_RULE)
    }
}

impl std::error::Error for NotAComputerName {}

impl ComputerName {
    /// # Errors
    ///
    /// `NotAComputerName`, saying the rule, when `text` isn't one.
    pub fn parse(text: &str) -> Result<Self, NotAComputerName> {
        let mut bytes = text.bytes();
        let starts = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
        let rest = bytes.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        (starts && rest && text.len() <= COMPUTER_SHORT_NAME_MAX)
            .then(|| Self(text.to_owned()))
            .ok_or(NotAComputerName)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether both name the same computer: how a name is written in capitals doesn't count.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

/// How hard a harness has its model think, by the harness's own word for it: 1 to 40 ASCII letters,
/// digits, `.`, `_` or `-`, starting with a letter or digit, so it is never read as an option. Which
/// words there are is the harness's to say, for each of its models.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Effort(String);

impl Effort {
    pub fn parse(text: &str) -> Option<Self> {
        let mut bytes = text.bytes();
        let starts = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
        let rest = bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        (starts && rest && text.len() <= EFFORT_MAX).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A model a harness is started on, by its name or alias: 1 to 100 ASCII letters, digits, `.`,
/// `_`, `:`, `/`, `-`, `[` or `]`, starting with a letter or digit. It is never read as an option,
/// and it holds no space or other text, so it is shown and recorded as an identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModelName(String);

impl ModelName {
    pub fn parse(text: &str) -> Option<Self> {
        let mut bytes = text.bytes();
        let starts = bytes.next().is_some_and(|b| b.is_ascii_alphanumeric());
        let rest = bytes.all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-' | b'[' | b']')
        });
        (starts && rest && text.len() <= MODEL_NAME_MAX).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A launcher in the user's `config.toml`: 1 to 32 of `a-z`, `0-9` and `-`, starting with a letter
/// or digit, so a command line never reads it as an option.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LauncherName(String);

impl LauncherName {
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (1..=LAUNCHER_NAME_MAX).contains(&text.len())
            && !text.starts_with('-')
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        fits.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A label's key or its value: 1 to 64 ASCII letters, digits, `.`, `_` or `-`. A layer labels the
/// agents it launches with them, so it can find its own again; they hold no space or other text,
/// so they are shown and recorded as identifiers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct LabelWord(String);

impl LabelWord {
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (1..=LABEL_WORD_MAX).contains(&text.len())
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        fits.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A harness's own id for one of its past sessions, a Claude Code session's or a Codex thread's:
/// a UUID in lowercase hex with its dashes, so it is never read as an option or a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PastSessionId(String);

impl PastSessionId {
    pub fn parse(text: &str) -> Option<Self> {
        let groups: Vec<&str> = text.split('-').collect();
        let shaped = groups.len() == 5
            && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, len)| {
                group.len() == len
                    && group
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            });
        shaped.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An agent as a request names it: by its id, or by the name of one not ended.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentRef(String);

impl AgentRef {
    /// # Errors
    ///
    /// `NotARef` when `text` is neither an agent's id nor a name.
    pub fn parse(text: &str) -> Result<Self, NotARef> {
        (is_id(kind::Agent::PREFIX, text) || is_agent_name(text))
            .then(|| Self(text.to_owned()))
            .ok_or(NotARef)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A preset's key: 1 to 32 lowercase letters, digits or `-`, starting with a letter. Which keys are
/// defined is the daemon's to check.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Preset(String);

impl Preset {
    pub fn parse(text: &str) -> Option<Self> {
        let mut bytes = text.bytes();
        let starts = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
        let rest = bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        (starts && rest && text.len() <= 32).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A value the protocol refuses, named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    what: &'static str,
    value: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not {}: {}", self.what, self.value)
    }
}

impl std::error::Error for Refused {}

impl Refused {
    pub(crate) fn new(what: &'static str, value: String) -> Self {
        Self { what, value }
    }
}

/// An agent's name as a JSON Schema pattern: [`AgentName::parse`]'s rule.
#[cfg(feature = "schema")]
fn agent_name_pattern() -> String {
    format!(
        "(?!(?:{})_{}$)[A-Za-z0-9][A-Za-z0-9_-]{{0,{}}}",
        ID_PREFIXES.join("|"),
        crate::ids::ID_BODY_PATTERN,
        AGENT_NAME_MAX - 1,
    )
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ComputerName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ComputerName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!("^[A-Za-z0-9][A-Za-z0-9_-]{{0,{}}}$", COMPUTER_SHORT_NAME_MAX - 1),
            "x-bazhen-message": COMPUTER_NAME_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for AgentName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AgentName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!("^{}$", agent_name_pattern()),
            "x-bazhen-message": AGENT_NAME_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Effort {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Effort".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!(r"^[A-Za-z0-9][A-Za-z0-9\._-]{{0,{}}}$", EFFORT_MAX - 1),
            "x-bazhen-message": EFFORT_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ModelName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ModelName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!(r"^[A-Za-z0-9][A-Za-z0-9\._:/\[\]-]{{0,{}}}$", MODEL_NAME_MAX - 1),
            "x-bazhen-message": MODEL_NAME_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for LauncherName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "LauncherName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!(r"^[a-z0-9][a-z0-9-]{{0,{}}}$", LAUNCHER_NAME_MAX - 1),
            "x-bazhen-message": LAUNCHER_NAME_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for LabelWord {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "LabelWord".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": format!(r"^[A-Za-z0-9\._-]{{1,{LABEL_WORD_MAX}}}$"),
            "x-bazhen-message": LABEL_WORD_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for PastSessionId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PastSessionId".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
            "x-bazhen-message": PAST_SESSION_ID_RULE,
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Preset {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Preset".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "pattern": "^[a-z][a-z0-9-]{0,31}$" })
    }
}

impl TryFrom<String> for AgentName {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).map_err(|_| Refused {
            what: "an agent's name",
            value,
        })
    }
}

impl TryFrom<String> for ComputerName {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).map_err(|_| Refused {
            what: "a computer's name",
            value,
        })
    }
}

impl TryFrom<String> for AgentRef {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).map_err(|_| Refused {
            what: "an agent's name or id",
            value,
        })
    }
}

impl TryFrom<String> for Effort {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "an effort",
            value,
        })
    }
}

impl TryFrom<String> for ModelName {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "a model",
            value,
        })
    }
}

impl TryFrom<String> for LauncherName {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "a launcher's name",
            value,
        })
    }
}

impl TryFrom<String> for LabelWord {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "a label's key or value",
            value,
        })
    }
}

impl TryFrom<String> for PastSessionId {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "a past session's id",
            value,
        })
    }
}

impl TryFrom<String> for Preset {
    type Error = Refused;
    fn try_from(value: String) -> Result<Self, Refused> {
        Self::parse(&value).ok_or(Refused {
            what: "a preset",
            value,
        })
    }
}

impl From<AgentName> for String {
    fn from(name: AgentName) -> Self {
        name.0
    }
}

impl From<ComputerName> for String {
    fn from(name: ComputerName) -> Self {
        name.0
    }
}

impl From<AgentRef> for String {
    fn from(name: AgentRef) -> Self {
        name.0
    }
}

impl From<Effort> for String {
    fn from(effort: Effort) -> Self {
        effort.0
    }
}

impl From<ModelName> for String {
    fn from(model: ModelName) -> Self {
        model.0
    }
}

impl From<LauncherName> for String {
    fn from(name: LauncherName) -> Self {
        name.0
    }
}

impl From<LabelWord> for String {
    fn from(word: LabelWord) -> Self {
        word.0
    }
}

impl From<PastSessionId> for String {
    fn from(id: PastSessionId) -> Self {
        id.0
    }
}

impl From<Preset> for String {
    fn from(preset: Preset) -> Self {
        preset.0
    }
}

impl fmt::Display for AgentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ComputerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for AgentRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ModelName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for LauncherName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for LabelWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The name of something asked for, or `{ "none": true }` for none at all: said outright, as a
/// field left out takes a default and a null could be a client's spelling of one left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "NameOrNoneWire", into = "NameOrNoneWire")]
pub enum NameOrNone {
    Name(String),
    None,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged, expecting = "expected a name, or {\"none\": true}")]
enum NameOrNoneWire {
    Name(String),
    None(SaidNone),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SaidNone")]
struct SaidNone {
    none: bool,
}

crate::object::objects!(SaidNone);

impl TryFrom<NameOrNoneWire> for NameOrNone {
    type Error = &'static str;
    fn try_from(wire: NameOrNoneWire) -> Result<Self, Self::Error> {
        match wire {
            NameOrNoneWire::Name(name) => Ok(Self::Name(name)),
            NameOrNoneWire::None(SaidNone { none: true }) => Ok(Self::None),
            NameOrNoneWire::None(SaidNone { none: false }) => Err("none is only ever true"),
        }
    }
}

impl From<NameOrNone> for NameOrNoneWire {
    fn from(asked: NameOrNone) -> Self {
        match asked {
            NameOrNone::Name(name) => Self::Name(name),
            NameOrNone::None => Self::None(SaidNone { none: true }),
        }
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for NameOrNone {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "NameOrNone".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "string", "minLength": 1 },
                {
                    "type": "object",
                    "properties": { "none": generator.subschema_for::<crate::schema::OnlyTrue>() },
                    "required": ["none"],
                },
            ]
        })
    }
}

/// The longest base a default name keeps, leaving room within a name's 40 characters for `-` and
/// a seven-digit number. A fixed length, rather than one that shrinks as the number grows, keeps
/// one base per project, so two long projects can't share a counter's numbers.
const BASE_MAX: usize = 32;

/// The most letters a base of nothing else has when it is given `-agent`.
const FEW_LETTERS: usize = 4;

/// `project` in the characters of a name: each run of any others becomes `-`, and the ends lose
/// their `-` and `_`.
pub fn in_name_characters(project: &str) -> String {
    let mut replaced = String::with_capacity(project.len());
    let mut in_run = false;
    for c in project.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            replaced.push(c);
            in_run = false;
        } else if !in_run {
            replaced.push('-');
            in_run = true;
        }
    }
    let ends = |c: char| c == '-' || c == '_';
    let base: String = replaced.trim_matches(ends).chars().take(BASE_MAX).collect();
    let base = base.trim_matches(ends);
    if base.is_empty() { "agent" } else { base }.to_owned()
}

/// A project made into the start of a default name: `project` in the characters of a name, a few
/// letters alone given `-agent`, as a few letters and a number is the form of short ids a layer may
/// give what it keeps, and a name can be one. A default name ends `-<n>`, which no id does. The
/// daemon keys its never-reused name counters by this, so a change to it moves them.
pub fn name_base(project: &str) -> String {
    let base = in_name_characters(project);
    if base.len() <= FEW_LETTERS && base.bytes().all(|b| b.is_ascii_alphabetic()) {
        format!("{base}-agent")
    } else {
        base
    }
}

/// The start of the default name of an agent in `project`, or in none, when it is empty: its
/// folder's name then stands in.
pub fn default_name_base(project: &str, cwd: &str) -> String {
    name_base(if project.is_empty() {
        folder_name(cwd)
    } else {
        project
    })
}

/// The last part of `path`, as Node's `basename` gives it: a trailing slash is no part.
pub fn folder_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

#[cfg(test)]
mod name_base_tests {
    use proptest::prelude::*;

    use super::{AgentName, default_name_base, name_base};

    #[test]
    fn starts_the_default_name_of_an_agent_in_no_project_with_its_folders() {
        assert_eq!(
            [
                default_name_base("bazhen", "/src/scratch"),
                default_name_base("", "/src/my scratch/"),
                default_name_base("", "/"),
            ],
            ["bazhen", "my-scratch", "agent"]
        );
    }

    #[test]
    fn makes_a_project_the_start_of_a_default_name() {
        for (project, base) in [
            ("bazhen", "bazhen"),
            ("my project!", "my-project"),
            ("__x__", "x-agent"),
            ("repo", "repo-agent"),
            ("pulse", "pulse"),
            ("k8s", "k8s"),
            ("t", "t-agent"),
            ("ux", "ux-agent"),
            ("bazhen_web-2", "bazhen_web-2"),
            (" my.app (copy) ", "my-app-copy"),
            ("..·..", "agent"),
            ("agent_tools", "agent_tools"),
            (".agent_tools", "agent_tools"),
            ("-x", "x-agent"),
            ("(x)", "x-agent"),
            ("", "agent"),
            ("--", "agent"),
            ("a  b", "a-b"),
            ("日本", "agent"),
            ("a日本b", "a-b"),
            (&"x".repeat(40), &"x".repeat(32)),
            (&format!("{}-y", "x".repeat(31)), &"x".repeat(31)),
        ] {
            assert_eq!(name_base(project), base, "{project}");
        }
    }

    proptest! {
        #[test]
        fn makes_a_valid_name_with_a_seven_digit_number_from_any_project(
            project in prop_oneof![
                "\\PC{0,60}",
                "(agent_|019a7b2c3d4e7f00a1b2c3d4e5f60718|-|_|\\.| |a|Z|7|é){0,30}",
            ],
        ) {
            let name = format!("{}-9999999", name_base(&project));
            prop_assert!(AgentName::parse(&name).is_ok(), "{}", name);
        }
    }
}

#[cfg(test)]
mod computer_name_tests {
    use super::{COMPUTER_SHORT_NAME_MAX, ComputerName};

    #[test]
    fn takes_a_name_that_can_stand_in_a_command_and_nothing_else() {
        let longest = "m".repeat(COMPUTER_SHORT_NAME_MAX);
        for name in ["mac", "Work-Mac", "7", "a_b", longest.as_str()] {
            let parsed = ComputerName::parse(name).unwrap();
            assert_eq!(parsed.as_str(), name);
        }
        let over = "m".repeat(COMPUTER_SHORT_NAME_MAX + 1);
        for text in [
            "", "-x", "--on", "_a", "a b", "a;b", "a\n", "$(a)", "a.b", "é", &over,
        ] {
            assert!(ComputerName::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn is_the_same_name_however_it_is_written_in_capitals() {
        let name = |text| ComputerName::parse(text).unwrap();
        assert!(name("Mac").is(&name("mAC")));
        assert!(!name("mac").is(&name("mac2")));
    }
}

#[cfg(test)]
mod launcher_name_tests {
    use super::{LAUNCHER_NAME_MAX, LauncherName};

    #[test]
    fn takes_a_short_lowercase_name_and_nothing_a_command_line_would_misread() {
        let longest = "l".repeat(LAUNCHER_NAME_MAX);
        for name in ["gateway", "claude-2", "7", longest.as_str()] {
            assert_eq!(
                LauncherName::parse(name).map(|n| n.as_str().to_owned()),
                Some(name.to_owned())
            );
        }
        let over = "l".repeat(LAUNCHER_NAME_MAX + 1);
        for text in [
            "",
            "-x",
            "--x",
            "Mine",
            "a_b",
            "a b",
            "a\n",
            "é",
            over.as_str(),
        ] {
            assert_eq!(LauncherName::parse(text), None, "{text:?}");
        }
    }
}

#[cfg(test)]
mod model_name_tests {
    use super::{MODEL_NAME_MAX, ModelName};

    #[test]
    fn takes_the_names_and_aliases_harnesses_use() {
        for model in [
            "opus",
            "claude-opus-5-5",
            "claude-opus-5-5[1m]",
            "gpt-5.5",
            "us.anthropic.claude-sonnet-5-5:0",
            "openrouter/some_model",
            &"m".repeat(MODEL_NAME_MAX),
        ] {
            assert_eq!(
                ModelName::parse(model).map(|m| m.as_str().to_owned()),
                Some(model.to_owned())
            );
        }
    }

    #[test]
    fn refuses_text_that_is_not_one_identifier() {
        for text in [
            "",
            "-m",
            "--model",
            ".opus",
            "op us",
            "opus\n",
            "opus;rm",
            "opus\u{0}",
            "öpus",
            "opus\u{200b}",
            &"m".repeat(MODEL_NAME_MAX + 1),
        ] {
            assert_eq!(ModelName::parse(text), None, "{text:?}");
        }
    }
}

#[cfg(test)]
mod label_word_tests {
    use super::{LABEL_WORD_MAX, LabelWord};

    #[test]
    fn takes_identifiers_of_letters_digits_dots_underscores_and_dashes_up_to_its_most_bytes() {
        for word in [
            "t",
            "task",
            "work.task-id_2",
            "-",
            ".x",
            "0",
            &"w".repeat(LABEL_WORD_MAX),
        ] {
            assert_eq!(
                LabelWord::parse(word).map(|w| w.as_str().to_owned()),
                Some(word.to_owned())
            );
        }
    }

    #[test]
    fn refuses_text_that_is_not_one_identifier() {
        for text in [
            "",
            "a b",
            "a:b",
            "a/b",
            "a=b",
            "a\n",
            "a\u{0}",
            "é",
            "a\u{200b}",
            &"w".repeat(LABEL_WORD_MAX + 1),
        ] {
            assert_eq!(LabelWord::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn refuses_to_read_a_label_that_is_not_one() {
        let read = |text: &str| serde_json::from_str::<LabelWord>(text).map_err(|e| e.to_string());
        assert_eq!(read(r#""task""#), Ok(LabelWord::parse("task").unwrap()));
        assert!(read(r#""a b""#).is_err());
    }
}

#[cfg(test)]
mod past_session_id_tests {
    use super::PastSessionId;

    #[test]
    fn takes_a_claude_code_session_and_a_codex_thread_as_they_name_them() {
        for id in [
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b",
            "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52",
        ] {
            assert_eq!(
                PastSessionId::parse(id).map(|i| i.as_str().to_owned()),
                Some(id.to_owned())
            );
        }
    }

    #[test]
    fn refuses_anything_but_a_uuid_in_lowercase_hex_with_its_dashes() {
        for text in [
            "",
            "4B8A3C21-6F0E-4D2A-9C7B-1E5F0A2D3C4B",
            "4b8a3c216f0e4d2a9c7b1e5f0a2d3c4b",
            "-4b8a3c2-6f0e-4d2a-9c7b-1e5f0a2d3c4b",
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4",
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4bb",
            "4b8a3c21-6f0e-4d2a-9c7b1-e5f0a2d3c4b",
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4g",
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b\n",
            "../4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c",
        ] {
            assert_eq!(PastSessionId::parse(text), None, "{text:?}");
        }
    }
}

#[cfg(test)]
mod effort_tests {
    use super::{EFFORT_MAX, Effort};

    #[test]
    fn takes_a_harnesss_word_for_an_effort_and_no_option_or_other_text() {
        let longest = "e".repeat(EFFORT_MAX);
        let longer = "e".repeat(EFFORT_MAX + 1);
        for word in [
            "low",
            "xhigh",
            "extra-high",
            "v1.5_b",
            "1",
            longest.as_str(),
        ] {
            let read = Effort::parse(word).map(String::from);
            assert_eq!(read.as_deref(), Some(word));
        }
        for text in [
            "",
            "-e",
            "--max",
            ".5",
            "x high",
            "high\n",
            "hö",
            "a/b",
            longer.as_str(),
        ] {
            assert_eq!(Effort::parse(text), None, "{text:?}");
        }
    }
}
