//! `/v1/views`: what one screen of an app shows, built by the daemon, sent whole once and then as
//! the changes that turn the last body sent into the newest.
//!
//! A body is fields and lists of rows; every row is a JSON object with a string `id`, unique in
//! its list, and a list's order is the order the screen shows. A body is held to that as it is
//! made or read, so [`diff`] has ops for any two bodies: [`apply`] of `diff(a, b)` to `a` is `b`.
//! [`diff`] is what the daemon sends; [`apply`] is how an app takes it, and every app's applier
//! is held to the fixtures `cargo xtask schema` writes from this one.
//!
//! No field, list or key of a row is named `__proto__`: a JavaScript app's record skips one, so
//! both sides refuse it. A number past 2^53 reaches a JavaScript app rounded, so what must stay
//! exact there, an id or a count that could grow that far, a builder sends as a string.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::agents::HarnessId;
use crate::ids::AgentId;
use crate::mail::{ApprovalDetail, AskedQuestion, AttentionAction};

mod agent;
mod agent_list;
mod agent_names;
mod computers;
mod plugins;
mod programs;
mod recent_folders;
mod shell;
mod shell_list;

pub use agent::{
    AGENT, ATTENTION_SHOWN, AgentArgs, AgentCard, AgentLive, AgentPage, AgentPageFields,
    AgentPageLists, CARD_TEXT_MAX_BYTES, OBSERVED_SHOWN, ObservedDirection, ObservedRow,
    SHELLS_SHOWN, ShellRow,
};
pub use agent_list::{
    AGENT_LIST, AgentListArgs, AgentListFields, AgentListGroup, AgentListHeadline, AgentListLists,
    AgentListRow, AgentListView, LIVE_SHOWN, ROW_MODEL_MAX_BYTES, ROW_TEXT_MAX_BYTES, ShellCount,
};
pub use agent_names::{
    AGENT_NAMES, AGENT_NAMES_MAX, AgentNameRow, AgentNamesArgs, AgentNamesFields, AgentNamesLists,
    AgentNamesView,
};
mod config;
mod keys;
mod theme;
mod updates;

pub use computers::{
    COMPUTER_TEXT_MAX_BYTES, COMPUTERS, ComputerRow, ComputerState, ComputersArgs, ComputersFields,
    ComputersLists, ComputersView, TURNED_AWAY_SHOWN, TurnedAway, TurnedAwayRow,
};
pub use config::{
    CONFIG, CONFIG_SHOWN, ConfigArgs, ConfigFields, ConfigLists, ConfigMistake, ConfigView,
    ConfigWaiting,
};
pub use keys::{
    KEY_ACTIONS_MAX, KEY_CHORDS_MAX, KEY_PROBLEMS_SHOWN, KEYS, KeyBindingRow, KeyProblemRow,
    KeyTextRow, KeysArgs, KeysFields, KeysLists, KeysView,
};
pub use plugins::{
    PLUGIN_CHANGES_SHOWN, PLUGINS, PluginChangeRow, PluginChanged, PluginConfirmation,
    PluginPartRow, PluginRow, PluginRun, PluginState, PluginsArgs, PluginsFields, PluginsLists,
    PluginsView,
};
pub use programs::{
    PROGRAM_CHANGES_SHOWN, PROGRAMS, ProgramChangeRow, ProgramPart, ProgramRow, ProgramState,
    ProgramsArgs, ProgramsFields, ProgramsLists, ProgramsView,
};
pub use recent_folders::{
    FOLDERS_LISTED, RECENT_FOLDER_MAX_BYTES, RECENT_FOLDERS, RecentFolder, RecentFoldersArgs,
    RecentFoldersFields, RecentFoldersLists, RecentFoldersView,
};
pub use shell::{SHELL, ShellArgs, ShellPage, ShellPageFields, ShellPageLists};
pub use shell_list::{
    SHELL_LIST, SHELLS_LISTED, ShellFolder, ShellListArgs, ShellListFields, ShellListLists,
    ShellListRow, ShellListView,
};
pub use theme::{THEME, ThemeArgs, ThemeFields, ThemeLists, ThemeView};
pub use updates::{
    ThisBazhen, UPDATES, Update, UpdatesArgs, UpdatesFields, UpdatesLists, UpdatesView,
};

/// The largest frame an app sends on `/v1/views`: an open of [`AGENT_NAMES`] with as many agents as
/// it takes.
pub const VIEW_CLIENT_FRAME_MAX_BYTES: usize = 4096;

/// The most views an app may have open on one `/v1/views` socket: an open past them closes the
/// socket.
pub const VIEW_SUBS_PER_SOCKET: usize = 64;

/// The view of what needs the human: attention items and notices.
pub const NEEDS_YOU: &str = "needs_you";

/// How many open rows `needs_you` shows.
pub const OPEN_SHOWN: usize = 50;

/// The most closed rows `needs_you` shows.
pub const CLOSED_MAX: u32 = 100;

/// How long an open row's summary may be, in bytes as JSON writes it, and a closed one's, which
/// nobody decides on any more.
pub const NEED_SUMMARY_MAX_BYTES: usize = 300;
/// The same of an open question, which has to be read whole to be answered: the 500 characters an
/// agent may ask in, each at the six bytes JSON writes the longest as. Its row has no detail, so it
/// stays shorter than an approval's.
pub const NEED_QUESTION_MAX_BYTES: usize = 3000;
pub const CLOSED_SUMMARY_MAX_BYTES: usize = 240;

/// How long each field of a row's detail may be, in bytes as JSON writes it: the tool's name, the
/// command, and each of the path and the directory. The command is what a person decides on, so its
/// bound leaves room for the quotes and lines of the longest a harness keeps, 4096 characters. The
/// names of the files a request would change are what it decides on too, and take the room the
/// command leaves: each is shown whole or left out.
pub const DETAIL_TOOL_MAX_BYTES: usize = 64;
pub const DETAIL_COMMAND_MAX_BYTES: usize = 6080;
pub const DETAIL_PATH_MAX_BYTES: usize = 256;
/// What else a tool is called with takes the room the command and the files leave. They leave it
/// this much, where it takes as much, so that a long command hides no flag.
pub const DETAIL_INPUT_MIN_BYTES: usize = 512;
/// The agent's own words, which nobody is to decide on, take what all the others leave.
pub const DETAIL_SAYS_MAX_BYTES: usize = 300;

/// How far apart the sizes an app asks of a bounded list are, so a few instances of a view serve
/// every app.
pub const LIST_STEP: u32 = 20;

/// The name no field, list or key of a row may have.
const RESERVED: &str = "__proto__";

/// A JSON object: a row, a view's fields, or an open's args.
pub type JsonObject = Map<String, Value>;

/// A view's name: a core view's (`fleet`), or a layer's (`work.tasks`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ViewName(String);

impl ViewName {
    /// `text`, when it is a word of lowercase letters and `_` that starts with a letter, or two
    /// such words joined by one `.`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let word = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        let named = match text.split_once('.') {
            Some((layer, view)) => word(layer) && word(view),
            None => word(text),
        };
        named.then(|| Self(text.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ViewName {
    type Error = crate::names::Refused;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| crate::names::Refused::new("a view's name", value))
    }
}

impl From<ViewName> for String {
    fn from(name: ViewName) -> Self {
        name.0
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ViewName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ViewName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[a-z][a-z_]*(\\.[a-z][a-z_]*)?$",
        })
    }
}

/// What one screen shows: its fields, and its lists of rows, each in the order shown. Made by
/// [`ViewBody::new`] or read, either of which refuses a row without a string id, two rows of a
/// list with one id, and a name `__proto__`.
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(extend("x-bazhen-check" = "viewBodyRows")))]
#[serde(remote = "ViewBody")]
pub struct ViewBody {
    #[serde(deserialize_with = "object")]
    #[cfg_attr(feature = "schema", schemars(with = "ViewFields"))]
    fields: JsonObject,
    #[serde(deserialize_with = "lists")]
    #[cfg_attr(feature = "schema", schemars(with = "ViewLists"))]
    lists: BTreeMap<String, Vec<JsonObject>>,
}

impl ViewBody {
    /// The body of `fields` and `lists`.
    ///
    /// # Errors
    ///
    /// A row without a string id, two rows of a list with one id, or a name `__proto__`.
    pub fn new(
        fields: JsonObject,
        lists: BTreeMap<String, Vec<JsonObject>>,
    ) -> Result<Self, BodyError> {
        let reserved = |object: &JsonObject| object.contains_key(RESERVED);
        if reserved(&fields) || lists.contains_key(RESERVED) {
            return Err(BodyError::Malformed);
        }
        for rows in lists.values() {
            let mut ids = HashSet::with_capacity(rows.len());
            for row in rows {
                if reserved(row) {
                    return Err(BodyError::Malformed);
                }
                let id = row_id(row).ok_or(BodyError::RowWithoutId)?;
                if !ids.insert(id) {
                    return Err(BodyError::DuplicateId);
                }
            }
        }
        Ok(Self { fields, lists })
    }

    #[must_use]
    pub fn fields(&self) -> &JsonObject {
        &self.fields
    }

    #[must_use]
    pub fn lists(&self) -> &BTreeMap<String, Vec<JsonObject>> {
        &self.lists
    }
}

impl<'de> Deserialize<'de> for ViewBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let read = Self::deserialize(crate::object::Object(deserializer))?;
        Self::new(read.fields, read.lists).map_err(serde::de::Error::custom)
    }
}

impl Serialize for ViewBody {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

/// Why a body can't be made or read. Names the rule broken, never a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    /// Not a body's shape, or a name `__proto__`.
    Malformed,
    RowWithoutId,
    DuplicateId,
}

impl BodyError {
    /// The rule's name, as every app's reader names it.
    #[must_use]
    pub fn rule(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::RowWithoutId => "rowWithoutId",
            Self::DuplicateId => "duplicateId",
        }
    }
}

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "a body that isn't one, or a name __proto__",
            Self::RowWithoutId => "a row with no string id",
            Self::DuplicateId => "two rows of a list with one id",
        })
    }
}

impl std::error::Error for BodyError {}

/// The schema of a record whose keys aren't `__proto__`, with values as `values` says.
#[cfg(feature = "schema")]
fn record(values: &serde_json::Value) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "propertyNames": { "type": "string", "pattern": "^(?!(?:__proto__)$)" },
        "additionalProperties": values,
        "x-bazhen-transform": "refusingOwnProto",
    })
}

/// A row as the schema states it: an object of whatever its view has. Its string `id` is the
/// reader's to check, since a schema naming it would have zod keep `id` alone and drop the rest.
#[cfg(feature = "schema")]
struct ViewRow;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ViewRow {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ViewRow".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        record(&serde_json::Value::Bool(true))
    }
}

/// A body's fields, or an open's args.
#[cfg(feature = "schema")]
struct ViewFields;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ViewFields {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ViewFields".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        record(&serde_json::Value::Bool(true))
    }
}

/// A body's lists, by name.
#[cfg(feature = "schema")]
struct ViewLists;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ViewLists {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ViewLists".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let row = generator.subschema_for::<ViewRow>();
        record(&serde_json::json!({ "type": "array", "items": row }))
    }
}

/// The name of a field or a list.
#[cfg(feature = "schema")]
struct ViewKey;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for ViewKey {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ViewKey".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "type": "string", "pattern": "^(?!(?:__proto__)$)" })
    }
}

/// Names each field and each list with how many rows it holds; never a value, which may be any
/// text a person or an agent wrote.
impl fmt::Debug for ViewBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lists: BTreeMap<&str, usize> = self
            .lists
            .iter()
            .map(|(name, rows)| (name.as_str(), rows.len()))
            .collect();
        f.debug_struct("ViewBody")
            .field("fields", &self.fields.keys().collect::<Vec<_>>())
            .field("lists", &lists)
            .finish()
    }
}

/// One change to a body, applied in order with the rest of its frame.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ViewOp", tag = "op", rename_all = "snake_case")]
pub enum ViewOp {
    /// The field takes the value.
    Set {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        field: String,
        #[serde(deserialize_with = "bazhen_json::value")]
        value: Value,
    },
    /// The field goes. Unsetting a field the body doesn't hold is an error.
    Unset {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        field: String,
    },
    /// The list comes, empty. Adding a list the body holds is an error.
    List {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        list: String,
    },
    /// The list goes, with its rows. Removing a list the body doesn't hold is an error.
    Unlist {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        list: String,
    },
    /// The row leaves the list. Dropping an id the list doesn't hold is an error.
    Drop {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        list: String,
        id: String,
    },
    /// The row replaces the one with its id; a new id goes at the end of the list.
    Put {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        list: String,
        #[serde(deserialize_with = "object")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewRow"))]
        row: JsonObject,
    },
    /// The list's order becomes `ids`, which must be exactly the ids it holds.
    Order {
        #[serde(deserialize_with = "key")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewKey"))]
        list: String,
        ids: Vec<String>,
    },
}

/// Names the op, its field or list, and the row's id; never a value.
impl fmt::Debug for ViewOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Set { field, .. } => f.debug_struct("Set").field("field", field).finish(),
            Self::Unset { field } => f.debug_struct("Unset").field("field", field).finish(),
            Self::List { list } => f.debug_struct("List").field("list", list).finish(),
            Self::Unlist { list } => f.debug_struct("Unlist").field("list", list).finish(),
            Self::Drop { list, id } => f
                .debug_struct("Drop")
                .field("list", list)
                .field("id", id)
                .finish(),
            Self::Put { list, row } => f
                .debug_struct("Put")
                .field("list", list)
                .field("id", &row_id(row))
                .finish(),
            Self::Order { list, ids } => f
                .debug_struct("Order")
                .field("list", list)
                .field("ids", &ids.len())
                .finish(),
        }
    }
}

/// A text frame an app sends on `/v1/views`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ViewClientFrame", tag = "type", rename_all = "snake_case")]
pub enum ViewClientFrame {
    /// Opens `view` as `sub`, or replaces what `sub` had open: answered by a whole `view`.
    ///
    /// `gen` is the app's to choose for each open, and every frame for `sub` carries the `gen`
    /// of the open it answers, so an app tells what answers its latest open from what answers
    /// one it replaced: it ignores a sub's frames until the `view` with its latest `gen`, and
    /// those with another `gen` after. It is only compared for equality, so it may wrap.
    Open {
        sub: u32,
        #[serde(rename = "gen")]
        generation: u32,
        view: ViewName,
        #[serde(default, deserialize_with = "object")]
        #[cfg_attr(feature = "schema", schemars(with = "ViewFields"))]
        args: JsonObject,
    },
    Close {
        sub: u32,
    },
    /// Whether the app's page is in sight.
    Visibility {
        visible: bool,
    },
    /// Asks for a `pong`, as an app does to find out whether its socket still reaches the daemon.
    Ping,
}

/// Names the frame, its sub and view, and the args' names; never their values.
impl fmt::Debug for ViewClientFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open {
                sub,
                generation,
                view,
                args,
            } => f
                .debug_struct("Open")
                .field("sub", sub)
                .field("gen", generation)
                .field("view", view)
                .field("args", &args.keys().collect::<Vec<_>>())
                .finish(),
            Self::Close { sub } => f.debug_struct("Close").field("sub", sub).finish(),
            Self::Visibility { visible } => f
                .debug_struct("Visibility")
                .field("visible", visible)
                .finish(),
            Self::Ping => f.write_str("Ping"),
        }
    }
}

/// A text frame the daemon sends on `/v1/views`, each but `pong` with the `gen` of the open it
/// answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ViewServerFrame", tag = "type", rename_all = "snake_case")]
pub enum ViewServerFrame {
    /// The whole view, as it was at event `at`.
    View {
        sub: u32,
        #[serde(rename = "gen")]
        generation: u32,
        at: u64,
        body: ViewBody,
    },
    /// What changed since the last frame for `sub`, applied in order and all at once.
    Changes {
        sub: u32,
        #[serde(rename = "gen")]
        generation: u32,
        at: u64,
        ops: Vec<ViewOp>,
    },
    /// `sub` is closed by the daemon; the app may open it again.
    Gone {
        sub: u32,
        #[serde(rename = "gen")]
        generation: u32,
        reason: GoneReason,
    },
    /// The answer to a `ping`.
    Pong,
}

/// Why the daemon closed a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum GoneReason {
    /// This daemon has no view of that name.
    UnknownView,
    /// The view's args aren't ones it takes.
    BadArgs,
    /// What the view is of doesn't exist.
    NotFound,
    /// The daemon can't build the view now: open it again after a backoff.
    Unavailable,
    /// The view is too large to send.
    TooLarge,
}

/// `GET /v1/views/{name}`: the view, as it was at event `at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ViewResponse")]
pub struct ViewResponse {
    pub at: u64,
    pub body: ViewBody,
}

/// How a row is drawn: one of the app's tones, never a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Neutral,
    Accent,
    Positive,
    Caution,
    Attention,
    Danger,
}

impl Tone {
    pub const ALL: [Self; 6] = [
        Self::Neutral,
        Self::Accent,
        Self::Positive,
        Self::Caution,
        Self::Attention,
        Self::Danger,
    ];
}

/// The `needs_you` view's args.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedsYouArgs")]
pub struct NeedsYouArgs {
    /// How many closed rows to show: 0 to [`CLOSED_MAX`], in steps of [`LIST_STEP`]; read so or
    /// refused.
    #[serde(default, deserialize_with = "stepped::<_, CLOSED_MAX>")]
    #[cfg_attr(
        feature = "schema",
        schemars(range(max = CLOSED_MAX), extend("x-bazhen-check" = "listStep"))
    )]
    pub closed: u32,
}

/// The `needs_you` view: what an app's inbox, its badge and its notifier show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedsYouView")]
pub struct NeedsYouView {
    pub fields: NeedsYouFields,
    pub lists: NeedsYouLists,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedsYouFields", rename_all = "camelCase")]
pub struct NeedsYouFields {
    /// How many items and notices are open, all of them, of which `open` shows the first
    /// [`OPEN_SHOWN`].
    pub open_count: u64,
    /// The `openedEvent` of each of the [`OPEN_SHOWN`] open attention items opened last, the newest
    /// first, whether or not `open` has a row for it. An app that keeps the highest it has read
    /// tells by it what has come since, whatever the order, the cap or a clock does to the rows.
    pub openings: Vec<u64>,
    /// How many items and notices are closed, all of them, of which `closed` shows the newest.
    pub closed_count: u64,
    /// When each item closed with a no because nobody answered it, the newest first, of the
    /// [`CLOSED_MAX`] items closed last other than by the approver. An app counts those of the last
    /// hours by its own clock.
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::Timestamp>"))]
    pub unanswered_at: Vec<String>,
    /// Whether the approver is switched on.
    #[serde(default)]
    pub approver_on: bool,
    /// The rules it answers by while it is on, or would once it is switched on. Absent on a daemon
    /// that has no approver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "ApproverBy"))]
    pub approver_by: Option<ApproverBy>,
    /// The harness that answers by them. Absent on a daemon that has no approver, or that can ask
    /// only Claude Code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "HarnessId"))]
    pub approver_harness: Option<HarnessId>,
    /// Why the user's own rules can't be used, so that each request comes to the human.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub approver_problem: Option<String>,
    /// Where the user's rules are, or would be: `prompts/approver.md` in the config folder. Absent on
    /// a daemon that has no approver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub approver_file: Option<String>,
    /// The folder on the daemon's computer whose files `/v1/files` serves, by which an app knows a
    /// whole path in it that an agent writes. Absent on a daemon that serves none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub files_folder: Option<String>,
}

/// The rules the approver answers by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ApproverBy {
    /// Those Bazhen ships.
    BazhenRules,
    /// The user's `prompts/approver.md`.
    UserRules,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedsYouLists")]
pub struct NeedsYouLists {
    /// What is open, the most urgent first, then the newest, as many as [`OPEN_SHOWN`].
    pub open: Vec<NeedRow>,
    /// The newest closed first, as many as the view's `closed` args.
    pub closed: Vec<NeedRow>,
}

/// Where a row of `needs_you` comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum NeedSource {
    Attention,
    Notice,
}

/// Where an agent works: on the daemon's own computer, or on another, where only its session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AgentPlace {
    Here,
    Elsewhere,
}

/// One thing that needs the human, or did, as an app draws it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NeedRow", rename_all = "camelCase")]
pub struct NeedRow {
    /// The attention item's id, or the notice's.
    pub id: String,
    pub source: NeedSource,
    /// The item's kind, a layer's included, or the notice's.
    pub kind: String,
    /// What the kind is called.
    pub label: String,
    pub tone: Tone,
    /// The agent the item is of; none for a notice.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentId>")
    )]
    pub agent_id: Option<AgentId>,
    /// What the agent is called, as [`agent_label`] says.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub agent_label: Option<String>,
    /// What the agent is called where its project is drawn beside it, as [`agent_short_label`]
    /// says; for an agent the store no longer has, as `agent_label`.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub agent_short_label: Option<String>,
    /// Where the agent works; none for a notice.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<AgentPlace>")
    )]
    pub agent_place: Option<AgentPlace>,
    /// The agent's project, cut as [`ROW_TEXT_MAX_BYTES`] says; none for a notice, for an agent in
    /// no project and for one the store no longer has.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub project: Option<String>,
    /// Cut as [`NEED_SUMMARY_MAX_BYTES`], [`NEED_QUESTION_MAX_BYTES`] and
    /// [`CLOSED_SUMMARY_MAX_BYTES`] say, a closed one never within an address it could end before.
    pub summary: String,
    /// The summary here is only the start of it.
    pub summary_cut: bool,
    /// The event that opened it: later ones are higher, and opening it again doesn't change it.
    pub opened_event: u64,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub opened_at: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub closed_at: Option<String>,
    /// How it closed, worded.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub close_text: Option<String>,
    /// What the viewer can do about it now.
    pub actions: Vec<AttentionAction>,
    /// The viewer can open it again, at `/v1/needs/:id/reopen`: a closed row the human dismissed.
    pub reopenable: bool,
    /// An approval or a question the viewer can answer only in the agent's terminal.
    pub answers_in_terminal: bool,
    /// When the answer to an open approval becomes no, if nobody gives one; later once the machine
    /// has slept, as its time stops meanwhile.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub refuses_at: Option<String>,
    /// Whether it closed with a no because nobody answered it in time.
    pub unanswered: bool,
    /// What an open approval asks to do, each field cut as [`DETAIL_COMMAND_MAX_BYTES`] and its
    /// like say, and named in `cut` where it was; none once closed.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ApprovalDetail>")
    )]
    pub detail: Option<ApprovalDetail>,
    /// What an open question offers to pick from; left out of any other row, and once closed. A page
    /// reads rows a page before it kept, so it stays one that a row may lack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<AskedQuestion>,
}

/// A summary may quote a tool's input or mail, and a label an agent's name: this shows ids, the
/// kind and how long the texts are.
impl fmt::Debug for NeedRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NeedRow")
            .field("id", &self.id)
            .field("source", &self.source)
            .field("kind", &self.kind)
            .field("tone", &self.tone)
            .field("agent_id", &self.agent_id)
            .field("summary", &self.summary.len())
            .field("closed", &self.closed_at.is_some())
            .field("actions", &self.actions)
            .finish_non_exhaustive()
    }
}

/// `POST /v1/needs/:id/reopen`: opens again an attention item or a notice the human dismissed.
/// Only a dismissal is undone: every other close reached the agent, or was the daemon's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReopenNeedRequest", rename_all = "camelCase")]
pub struct ReopenNeedRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ReopenNeedResponse", rename_all = "camelCase")]
pub struct ReopenNeedResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

crate::object::objects!(
    ViewOp,
    ViewClientFrame,
    ViewServerFrame,
    ViewResponse,
    NeedsYouArgs,
    NeedsYouView,
    NeedsYouFields,
    NeedsYouLists,
    NeedRow,
    ReopenNeedRequest,
    ReopenNeedResponse,
);

/// What a screen calls an agent: its name after an `@`, which tells it from the task of that short
/// id. A live agent's name is unique among live agents, so it is enough; closing frees a name for
/// another agent to take, so an ended agent's carries its short id, and an agent with no name is
/// its project's. The short id is its last six characters, as Unicode scalar values.
///
/// The web labels agents too, with `agentLabel` in `subjects/agent-name.tsx`, and both are held to
/// `fixtures/views/agent_labels.json`. Its copy goes once the fleet, agent and shells views
/// replace the web's folding of the event stream.
#[must_use]
pub fn agent_label(id: &str, name: &str, project: &str, ended: bool) -> String {
    if name.is_empty() {
        format!("{project} ({})", short_id(id))
    } else {
        agent_short_label(id, name, ended)
    }
}

/// What a screen calls an agent where its project is drawn beside it: as [`agent_label`] says,
/// but an agent with no name is its short id alone, since its project is already there.
#[must_use]
pub fn agent_short_label(id: &str, name: &str, ended: bool) -> String {
    if name.is_empty() {
        short_id(id).to_owned()
    } else if ended {
        format!("@{name} ({})", short_id(id))
    } else {
        format!("@{name}")
    }
}

/// An id's last six characters, as Unicode scalar values, or the whole of a shorter one.
#[must_use]
pub fn short_id(id: &str) -> &str {
    let start = id.char_indices().rev().nth(5).map_or(0, |(at, _)| at);
    id.get(start..).unwrap_or(id)
}

/// Why a body can't take an op. Names the rule broken, never a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyError {
    UnsetOfUnheld,
    ListHeld,
    ListNotHeld,
    DropOfUnheld,
    PutWithoutId,
    OrderNotHeld,
    /// An op that names a field or a list `__proto__`, or puts a row with that key: no frame
    /// carries one, since the reader refuses it, so only an op built in Rust can.
    Reserved,
}

impl ApplyError {
    /// The rule's name, as every app's applier names it.
    #[must_use]
    pub fn rule(self) -> &'static str {
        match self {
            Self::UnsetOfUnheld => "unsetOfUnheld",
            Self::ListHeld => "listHeld",
            Self::ListNotHeld => "listNotHeld",
            Self::DropOfUnheld => "dropOfUnheld",
            Self::PutWithoutId => "putWithoutId",
            Self::OrderNotHeld => "orderNotHeld",
            Self::Reserved => "reserved",
        }
    }
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsetOfUnheld => "an unset of a field the body doesn't hold",
            Self::ListHeld => "a list the body holds already",
            Self::ListNotHeld => "a change to a list the body doesn't hold",
            Self::DropOfUnheld => "a drop of a row the list doesn't hold",
            Self::PutWithoutId => "a put of a row with no string id",
            Self::OrderNotHeld => "an order that isn't exactly the ids the list holds",
            Self::Reserved => "a field, a list or a row's key named __proto__",
        })
    }
}

impl std::error::Error for ApplyError {}

/// Whether `op` names a field or a list `__proto__`, or puts a row with that key, which would
/// make a body its own reader refuses.
fn names_reserved(op: &ViewOp) -> bool {
    match op {
        ViewOp::Set { field, .. } | ViewOp::Unset { field } => field == RESERVED,
        ViewOp::Put { list, row } => list == RESERVED || row.contains_key(RESERVED),
        ViewOp::List { list }
        | ViewOp::Unlist { list }
        | ViewOp::Drop { list, .. }
        | ViewOp::Order { list, .. } => list == RESERVED,
    }
}

/// `body` with `ops` applied in order, as every app applies a `changes` frame.
///
/// # Errors
///
/// The first op that breaks the applier's rules; the body is then no use, and an app opens the
/// view again.
pub fn apply(mut body: ViewBody, ops: &[ViewOp]) -> Result<ViewBody, ApplyError> {
    for op in ops {
        if names_reserved(op) {
            return Err(ApplyError::Reserved);
        }
        match op {
            ViewOp::Set { field, value } => {
                body.fields.insert(field.clone(), value.clone());
            }
            ViewOp::Unset { field } => {
                body.fields.remove(field).ok_or(ApplyError::UnsetOfUnheld)?;
            }
            ViewOp::List { list } => {
                if body.lists.contains_key(list) {
                    return Err(ApplyError::ListHeld);
                }
                body.lists.insert(list.clone(), Vec::new());
            }
            ViewOp::Unlist { list } => {
                body.lists.remove(list).ok_or(ApplyError::ListNotHeld)?;
            }
            ViewOp::Drop { list, id } => {
                let rows = held(&mut body, list)?;
                let at = rows
                    .iter()
                    .position(|row| row_id(row) == Some(id))
                    .ok_or(ApplyError::DropOfUnheld)?;
                rows.remove(at);
            }
            ViewOp::Put { list, row } => {
                let id = row_id(row).ok_or(ApplyError::PutWithoutId)?;
                let rows = held(&mut body, list)?;
                match rows.iter_mut().find(|held| row_id(held) == Some(id)) {
                    Some(held) => held.clone_from(row),
                    None => rows.push(row.clone()),
                }
            }
            ViewOp::Order { list, ids } => {
                let rows = held(&mut body, list)?;
                let mut by_id: HashMap<&str, &JsonObject> = rows
                    .iter()
                    .filter_map(|row| Some((row_id(row)?, row)))
                    .collect();
                if ids.len() != rows.len() {
                    return Err(ApplyError::OrderNotHeld);
                }
                let ordered = ids
                    .iter()
                    .map(|id| by_id.remove(id.as_str()).cloned())
                    .collect::<Option<Vec<_>>>()
                    .ok_or(ApplyError::OrderNotHeld)?;
                *rows = ordered;
            }
        }
    }
    Ok(body)
}

/// The rows of `body`'s list `list`, which it must hold.
fn held<'b>(body: &'b mut ViewBody, list: &str) -> Result<&'b mut Vec<JsonObject>, ApplyError> {
    body.lists.get_mut(list).ok_or(ApplyError::ListNotHeld)
}

/// The ops that turn `old` into `new`, two bodies: an `unset` for each field that went and a
/// `set` for each that came or changed; an `unlist` for each list that went; a `list` and a `put`
/// of each row for each list that came; and per list both hold, its drops, its puts, and an
/// `order` only when the order after them isn't `new`'s. Empty when the two are equal.
#[must_use]
pub fn diff(old: &ViewBody, new: &ViewBody) -> Vec<ViewOp> {
    let mut ops: Vec<ViewOp> = old
        .fields
        .keys()
        .filter(|field| !new.fields.contains_key(*field))
        .map(|field| ViewOp::Unset {
            field: field.clone(),
        })
        .collect();
    ops.extend(
        new.fields
            .iter()
            .filter(|(field, value)| old.fields.get(*field) != Some(value))
            .map(|(field, value)| ViewOp::Set {
                field: field.clone(),
                value: value.clone(),
            }),
    );
    ops.extend(
        old.lists
            .keys()
            .filter(|list| !new.lists.contains_key(*list))
            .map(|list| ViewOp::Unlist { list: list.clone() }),
    );
    for (list, after) in &new.lists {
        if let Some(before) = old.lists.get(list) {
            list_diff(list, before, after, &mut ops);
        } else {
            ops.push(ViewOp::List { list: list.clone() });
            ops.extend(after.iter().map(|row| put(list, row)));
        }
    }
    ops
}

fn list_diff(list: &str, before: &[JsonObject], after: &[JsonObject], ops: &mut Vec<ViewOp>) {
    let held: HashMap<&str, &JsonObject> = before
        .iter()
        .filter_map(|row| Some((row_id(row)?, row)))
        .collect();
    let kept: HashSet<&str> = after.iter().filter_map(row_id).collect();
    let mut order: Vec<&str> = Vec::with_capacity(after.len());
    for row in before {
        let Some(id) = row_id(row) else { continue };
        if kept.contains(id) {
            order.push(id);
        } else {
            ops.push(ViewOp::Drop {
                list: list.to_owned(),
                id: id.to_owned(),
            });
        }
    }
    for row in after {
        let Some(id) = row_id(row) else { continue };
        match held.get(id) {
            Some(was) if *was == row => {}
            Some(_) => ops.push(put(list, row)),
            None => {
                ops.push(put(list, row));
                order.push(id);
            }
        }
    }
    let wanted: Vec<&str> = after.iter().filter_map(row_id).collect();
    if order != wanted {
        ops.push(ViewOp::Order {
            list: list.to_owned(),
            ids: wanted.into_iter().map(str::to_owned).collect(),
        });
    }
}

fn put(list: &str, row: &JsonObject) -> ViewOp {
    ViewOp::Put {
        list: list.to_owned(),
        row: row.clone(),
    }
}

/// A row's id, when it has a string one.
fn row_id(row: &JsonObject) -> Option<&str> {
    row.get("id").and_then(Value::as_str)
}

/// A JSON object, read as [`bazhen_json::value`] reads a value, with no key `__proto__`.
fn object<'de, D: Deserializer<'de>>(d: D) -> Result<JsonObject, D::Error> {
    match bazhen_json::value(d)? {
        Value::Object(object) if !object.contains_key(RESERVED) => Ok(object),
        Value::Object(_) => Err(serde::de::Error::custom("__proto__ is reserved")),
        _ => Err(serde::de::Error::custom("expected a JSON object")),
    }
}

/// The name of a field or a list: any but `__proto__`.
fn key<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let name = String::deserialize(d)?;
    if name == RESERVED {
        return Err(serde::de::Error::custom("__proto__ is reserved"));
    }
    Ok(name)
}

/// A list's size an app asks: up to `MAX`, in steps of [`LIST_STEP`].
fn stepped<'de, D: Deserializer<'de>, const MAX: u32>(d: D) -> Result<u32, D::Error> {
    let size = u32::deserialize(d)?;
    if size > MAX || !size.is_multiple_of(LIST_STEP) {
        return Err(serde::de::Error::custom(format!(
            "goes in steps of {LIST_STEP} up to {MAX}"
        )));
    }
    Ok(size)
}

/// A body's lists: each an array of JSON objects.
fn lists<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Vec<JsonObject>>, D::Error> {
    let Value::Object(lists) = bazhen_json::value(d)? else {
        return Err(serde::de::Error::custom("expected a JSON object of lists"));
    };
    lists
        .into_iter()
        .map(|(name, rows)| {
            let Value::Array(rows) = rows else {
                return Err(serde::de::Error::custom("expected a list of rows"));
            };
            let rows = rows
                .into_iter()
                .map(|row| match row {
                    Value::Object(row) => Ok(row),
                    _ => Err(serde::de::Error::custom(
                        "expected a row to be a JSON object",
                    )),
                })
                .collect::<Result<_, _>>()?;
            Ok((name, rows))
        })
        .collect()
}

/// Bodies drawn at random, two at a time over a few fields, lists and ids, for the applier's
/// properties: a field or a list each holds or not, and a list may be empty.
#[cfg(test)]
mod strategy {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::{JsonObject, ViewBody};

    const FIELDS: [&str; 3] = ["count", "title", "flag"];
    const LISTS: [&str; 3] = ["open", "closed", "later"];
    const IDS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

    fn value() -> impl Strategy<Value = serde_json::Value> {
        prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::from),
            (0u32..4).prop_map(serde_json::Value::from),
            "[xyz]{0,2}".prop_map(serde_json::Value::from),
        ]
    }

    fn row(id: &str, value: Option<serde_json::Value>) -> JsonObject {
        let mut row = JsonObject::from_iter([("id".to_owned(), id.into())]);
        if let Some(value) = value {
            row.insert("v".to_owned(), value);
        }
        row
    }

    fn list() -> impl Strategy<Value = Vec<JsonObject>> {
        proptest::sample::subsequence(IDS.to_vec(), 0..=IDS.len())
            .prop_shuffle()
            .prop_flat_map(|ids| {
                let n = ids.len();
                (
                    Just(ids),
                    proptest::collection::vec(proptest::option::of(value()), n),
                )
            })
            .prop_map(|(ids, values)| {
                ids.into_iter()
                    .zip(values)
                    .map(|(id, v)| row(id, v))
                    .collect()
            })
    }

    /// One body of the view these draw from.
    pub(super) fn body() -> impl Strategy<Value = ViewBody> {
        (
            proptest::collection::vec(proptest::option::of(value()), FIELDS.len()),
            proptest::collection::vec(proptest::option::of(list()), LISTS.len()),
        )
            .prop_map(|(fields, lists)| {
                let fields: JsonObject = FIELDS
                    .iter()
                    .zip(fields)
                    .filter_map(|(f, v)| Some(((*f).to_owned(), v?)))
                    .collect();
                let lists: BTreeMap<String, Vec<JsonObject>> = LISTS
                    .iter()
                    .zip(lists)
                    .filter_map(|(l, rows)| Some(((*l).to_owned(), rows?)))
                    .collect();
                ViewBody::new(fields, lists).unwrap()
            })
    }

    /// Two bodies of one view. Their rows are drawn from a few ids and values, so most pairs
    /// share rows, some of them changed, kept or moved, and fields and lists come and go.
    pub(super) fn pair() -> impl Strategy<Value = (ViewBody, ViewBody)> {
        (body(), body())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use serde_json::{Value, json};

    use super::strategy;
    use super::{
        ApplyError, BodyError, JsonObject, NeedRow, NeedsYouArgs, RESERVED, ViewBody,
        ViewClientFrame, ViewName, ViewOp, ViewServerFrame, agent_label, agent_short_label, apply,
        diff,
    };
    use crate::redaction::hides_the_secret;

    fn body(value: Value) -> ViewBody {
        serde_json::from_value(value).unwrap()
    }

    fn json_of<T: serde::Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    proptest! {
        #[test]
        fn the_changes_from_one_body_to_another_applied_to_the_first_are_the_second(
            (old, new) in strategy::pair()
        ) {
            let applied = apply(old.clone(), &diff(&old, &new)).map(|body| json_of(&body));
            prop_assert_eq!(applied, Ok(json_of(&new)));
        }

        #[test]
        fn a_body_has_no_changes_from_itself(body in strategy::body()) {
            prop_assert_eq!(json_of(&diff(&body, &body)), json!([]));
        }
    }

    #[test]
    fn a_new_row_goes_at_the_end_without_an_order_when_that_is_where_it_belongs() {
        let old = body(json!({ "fields": {}, "lists": { "open": [{ "id": "a" }] } }));
        let new =
            body(json!({ "fields": {}, "lists": { "open": [{ "id": "a" }, { "id": "b" }] } }));
        assert_eq!(
            json_of(&diff(&old, &new)),
            json!([{ "op": "put", "list": "open", "row": { "id": "b" } }])
        );
    }

    #[test]
    fn a_field_or_a_list_that_goes_is_unset_or_unlisted_and_one_that_comes_empty_is_listed() {
        let old = body(json!({ "fields": { "n": 1 }, "lists": { "open": [{ "id": "a" }] } }));
        let new = body(json!({ "fields": {}, "lists": { "closed": [] } }));
        assert_eq!(
            json_of(&diff(&old, &new)),
            json!([
                { "op": "unset", "field": "n" },
                { "op": "unlist", "list": "open" },
                { "op": "list", "list": "closed" },
            ])
        );
    }

    #[test]
    fn refuses_an_order_that_leaves_out_a_held_row_or_names_one_twice() {
        let held =
            body(json!({ "fields": {}, "lists": { "open": [{ "id": "a" }, { "id": "b" }] } }));
        let order = |ids: &[&str]| ViewOp::Order {
            list: "open".to_owned(),
            ids: ids.iter().map(|id| (*id).to_owned()).collect(),
        };
        let refused = [&["a"][..], &["a", "a"], &["a", "b", "c"], &["a", "c"]]
            .map(|ids| apply(held.clone(), &[order(ids)]).map(|body| json_of(&body)));
        assert_eq!(refused, [const { Err(ApplyError::OrderNotHeld) }; 4]);
    }

    #[test]
    fn refuses_a_body_with_a_row_without_a_string_id_two_rows_of_one_id_or_a_name_proto() {
        let made = [
            json!({ "fields": {}, "lists": { "open": [{ "summary": "x" }] } }),
            json!({ "fields": {}, "lists": { "open": [{ "id": 7 }] } }),
            json!({ "fields": {}, "lists": { "open": [{ "id": "a" }, { "id": "a" }] } }),
            json!({ "fields": { "__proto__": 1 }, "lists": {} }),
            json!({ "fields": {}, "lists": { "__proto__": [] } }),
            json!({ "fields": {}, "lists": { "open": [{ "id": "a", "__proto__": 1 }] } }),
            json!({ "fields": {}, "lists": { "open": [{ "id": "a" }], "closed": [{ "id": "a" }] } }),
        ]
        .map(|value| {
            let fields = serde_json::from_value(value["fields"].clone()).unwrap();
            let lists = serde_json::from_value(value["lists"].clone()).unwrap();
            ViewBody::new(fields, lists).map(|body| json_of(&body))
        });
        assert_eq!(
            made.map(Result::err),
            [
                Some(BodyError::RowWithoutId),
                Some(BodyError::RowWithoutId),
                Some(BodyError::DuplicateId),
                Some(BodyError::Malformed),
                Some(BodyError::Malformed),
                Some(BodyError::Malformed),
                None,
            ]
        );
    }

    #[test]
    fn reads_no_field_list_row_key_or_arg_named_proto() {
        let read = [
            json!({ "op": "set", "field": "__proto__", "value": 1 }),
            json!({ "op": "unset", "field": "__proto__" }),
            json!({ "op": "list", "list": "__proto__" }),
            json!({ "op": "put", "list": "__proto__", "row": { "id": "a" } }),
            json!({ "op": "put", "list": "open", "row": { "id": "a", "__proto__": 1 } }),
            json!({ "op": "put", "list": "open", "row": { "id": "a" } }),
        ]
        .map(|op| serde_json::from_value::<ViewOp>(op).is_ok());
        let opened = serde_json::from_value::<ViewClientFrame>(json!({
            "type": "open", "sub": 1, "gen": 1, "view": "needs_you", "args": { "__proto__": 1 }
        }));
        assert_eq!(
            (read, opened.is_ok()),
            ([false, false, false, false, false, true], false)
        );
    }

    #[test]
    fn applies_no_op_built_with_a_field_a_list_or_a_row_key_named_proto() {
        let held = body(json!({ "fields": {}, "lists": { "open": [{ "id": "a" }] } }));
        let proto = || RESERVED.to_owned();
        let row = |extra: &str| {
            let mut row = JsonObject::new();
            row.insert("id".to_owned(), json!("b"));
            row.insert(extra.to_owned(), json!({}));
            row
        };
        let ops = [
            ViewOp::Set {
                field: proto(),
                value: json!({}),
            },
            ViewOp::Unset { field: proto() },
            ViewOp::List { list: proto() },
            ViewOp::Unlist { list: proto() },
            ViewOp::Drop {
                list: proto(),
                id: "a".to_owned(),
            },
            ViewOp::Put {
                list: proto(),
                row: row("v"),
            },
            ViewOp::Put {
                list: "open".to_owned(),
                row: row(RESERVED),
            },
            ViewOp::Order {
                list: proto(),
                ids: Vec::new(),
            },
            ViewOp::Put {
                list: "open".to_owned(),
                row: row("v"),
            },
        ];
        let applied = ops.map(|op| apply(held.clone(), &[op]).err());
        let mut wanted = [Some(ApplyError::Reserved); 9];
        wanted[8] = None;
        assert_eq!(applied, wanted);
    }

    #[test]
    fn reads_closed_only_in_steps_of_20_up_to_100() {
        let read = [0, 20, 100, 10, 1, 120]
            .map(|closed| serde_json::from_value::<NeedsYouArgs>(json!({ "closed": closed })))
            .map(|args| args.ok().map(|args| args.closed));
        assert_eq!(read, [Some(0), Some(20), Some(100), None, None, None]);
    }

    #[test]
    fn names_a_view_by_lowercase_words_each_from_a_letter_with_at_most_one_layer() {
        let parsed = [
            "fleet",
            "work.tasks",
            "needs_you",
            "",
            "Fleet",
            "a.b.c",
            "a.",
            ".a",
            "a-b",
            "_",
            "_._",
            "_fleet",
            "work._tasks",
        ]
        .map(|name| ViewName::parse(name).is_some());
        assert_eq!(
            parsed,
            [
                true, true, true, false, false, false, false, false, false, false, false, false,
                false
            ]
        );
    }

    #[test]
    fn labels_an_agent_by_its_name_its_ended_names_with_a_short_id_and_a_nameless_one_by_project() {
        let id = "agent_0190000000007000800000abcdef";
        assert_eq!(
            [
                agent_label(id, "dev", "bazhen", false),
                agent_label(id, "dev", "bazhen", true),
                agent_label(id, "", "bazhen", false),
                agent_label("agent_éé😀ab", "dev", "bazhen", true),
                agent_label("ab", "", "bazhen", false),
            ],
            [
                "@dev",
                "@dev (abcdef)",
                "bazhen (abcdef)",
                "@dev (_éé😀ab)",
                "bazhen (ab)"
            ]
        );
    }

    #[test]
    fn labels_an_agent_beside_its_project_by_its_name_and_a_nameless_one_by_its_short_id_alone() {
        let id = "agent_0190000000007000800000abcdef";
        assert_eq!(
            [
                agent_short_label(id, "dev", false),
                agent_short_label(id, "dev", true),
                agent_short_label(id, "", false),
                agent_short_label(id, "", true),
                agent_short_label("ab", "", false),
            ],
            ["@dev", "@dev (abcdef)", "abcdef", "abcdef", "ab"]
        );
    }

    #[test]
    fn view_frames_never_show_their_content() {
        let secret_row = json!({ "id": "attn_1", "summary": "s3cret", "agentLabel": "s3cret" });
        let held = body(
            json!({ "fields": { "title": "s3cret" }, "lists": { "open": [secret_row.clone()] } }),
        );
        hides_the_secret(&held, &["title", "open"]);
        let ops = diff(&ViewBody::default(), &held);
        hides_the_secret(&ops, &["attn_1", "title"]);
        let frame = ViewServerFrame::Changes {
            sub: 3,
            generation: 4,
            at: 9,
            ops,
        };
        hides_the_secret(&frame, &["sub: 3", "generation: 4", "at: 9"]);
        let open: ViewClientFrame = serde_json::from_value(json!({
            "type": "open", "sub": 1, "gen": 2, "view": "needs_you", "args": { "q": "s3cret" }
        }))
        .unwrap();
        hides_the_secret(&open, &["needs_you", "\"q\""]);
        let row: NeedRow = serde_json::from_value(json!({
            "id": "attn_1", "source": "attention", "kind": "approval", "label": "Approval",
            "tone": "attention", "agentId": null, "agentLabel": "s3cret", "summary": "s3cret",
            "openedAt": "2026-12-14T10:00:00.000Z", "closedAt": null, "closeText": null,
            "actions": [], "reopenable": false, "summaryCut": false, "openedEvent": 1, "answersInTerminal": true, "unanswered": false, "detail": null,
            "asks": [{ "question": "s3cret", "many": false,
                "options": [{ "label": "s3cret", "why": "s3cret", "recommended": true }] }],
            "device": null
        }))
        .unwrap();
        hides_the_secret(&row, &["attn_1", "approval"]);
    }
}
