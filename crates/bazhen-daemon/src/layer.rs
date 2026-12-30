//! Where code outside the core joins the daemon. A layer is a value its binary hands to
//! [`run`](crate::run): the tables it owns and the migrations that make them, its routes, and what
//! it starts beside the daemon. It reaches the store only through its handles, whose SQL touches
//! only what it owns, and the core's typed reads: [`RouteCore`] for its routes, which writes only
//! as [`ActingCore`], for the caller the guard found, and [`WorkCore`] for what it starts, which
//! writes for the system. Only the daemon makes either, or a [`Caller`], so a layer can't say who
//! what it writes came from. The views it serves the human read only what it owns, through its
//! gate, as [`LayerView`] says. The core reads each layer once, at start-up, and
//! refuses to start when the store refuses its layers as clashing, or a layer's routes would take
//! a path the core or another layer serves. A layer never holds the store, its `Writer` or a
//! connection.

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::response::Response;
use axum::routing::MethodRouter;
use bazhen_fs_trust::{folder_beneath, rename_beneath};
use bazhen_harness::Harnesses;
pub use bazhen_host_guard::OUTPUT_MAX;
use bazhen_protocol::agents::LaunchAgentRequest;
use bazhen_protocol::agents::StateSnapshot;
pub use bazhen_protocol::agents::{HarnessId, LaunchAgentResponse, PermissionMode};
use bazhen_protocol::edge::{LAYER_KEY_PREFIX, is_key_length};
use bazhen_protocol::folders::{FolderFile, FolderFiles};
pub use bazhen_protocol::ids::{AgentId, AttentionId};
pub use bazhen_protocol::mail::{AskedQuestion, AttentionAction, SendMessageResponse};
pub use bazhen_protocol::names::{
    AgentName, ComputerName, Effort, LabelWord, LauncherName, ModelName, NameOrNone, PastSessionId,
};
/// Where a prompt a layer gives names the folder its agent may use beyond its own, and where it says
/// its agent's name. The core puts the folder's path there as it files the prompt, since only the
/// launch knows the agent's project, and the name as it records the launch, which settles it.
pub use bazhen_protocol::presets::{FOLDER, NAME};
pub use bazhen_protocol::shells::TuiTheme;
pub use bazhen_protocol::tools::HarnessVerbs;
pub use bazhen_protocol::views::JsonObject;
use bazhen_protocol::views::ViewName;
use bazhen_protocol::waits::{CORE_WAITS, is_wait_kind};
pub use bazhen_store::{
    AppendError, AttentionItem, AttentionKindSpec, EarlierNote, EventKind, LayerActor, LayerEvent,
    OnceError, Prompt, Recorded, ViewError,
};
use bazhen_store::{Gated, LabelRefused, Migration, Owner, Reader, Segment};
pub use bazhen_worktrees::told_of_new;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use crate::agent_routes::names_preset;
use crate::agents::{AgentError, Agents, Given, Refusal};
pub use crate::attention::{SUMMARY_MAX, printable, printable_lines};
pub use crate::callers::Caller;
use crate::keep::{Rule, copied_from};
pub use crate::keep::{Skips, among, fit};
use crate::listing;
use crate::listing::By;
pub use crate::listing::{Everything, Extent, Level, LevelKind, LevelRow, Most, Reach};
pub use crate::mail::{CLOSED_CALLER, GONE, MAIL_LIMIT, length};
use crate::mail::{Framed, Queued, Sending};
pub use crate::notify::says;
pub use crate::own_copy::Turn;
use crate::own_copy::failure;
pub use crate::plugins::ConfirmedPart;
use crate::plugins::{PluginError, Plugins};
use crate::presence::Presence;
use crate::programs::{ProgramError, Programs};
pub use crate::reading::{FileReader, Stamp, Words};
pub use crate::routes::path_id::PathId;
use crate::routes::{Shared, Stop, http_router_with, socket_router_with};
pub use crate::routes::{fail, fail_fields, internal};
pub use crate::views::{VIEW_BUDGET_BYTES, row_text};
use crate::writer::Writer;
pub use bazhen_protocol::text::whole;
pub use bazhen_store::cut_exact;

/// What a layer brings to the daemon.
#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub name: &'static str,
    /// The tables, views and triggers it made or adopted: its SQL may touch these alone.
    pub owns: &'static [&'static str],
    /// Which of `owns` no schema holds once its migrations have run: a table a migration builds
    /// under a name of its own for the while, and a name its reads give a CTE. Every other name it
    /// owns is in the schema.
    pub scratch: &'static [&'static str],
    /// The core's tables it takes over, and their indexes, each in `owns`: a core migration made
    /// it, no core table acts on a change to its rows, and none proves or answers a caller, or the
    /// daemon refuses to start. Its first migration rebuilds each without foreign keys into the
    /// core's tables, under a name it owns for the while, then names it back.
    pub adopts: &'static [&'static str],
    /// Its migrations, run after the core's in their order. A shipped one never changes.
    pub migrations: &'static [Migration],
    /// The event types it appends, through [`LayerTx::append`]: named as no core type and no other
    /// layer's is, or the daemon refuses to start. A frame of one keeps only the keys it streams.
    pub events: &'static [EventKind],
    /// The kinds of item for the human it raises, through [`LayerTx::raise`]: named as no core
    /// kind and no other layer's is, labelled, and offering only reply and dismiss, or the daemon
    /// refuses to start.
    pub attention: &'static [AttentionKindSpec],
    /// The kinds of wait it serves on `POST /v1/waits`: each `on` named as no core wait and no
    /// other layer's is, or the daemon refuses to start.
    pub waits: &'static [WaitKindSpec],
    /// Its routes, given the handle each request's caller acts through.
    pub routes: fn(RouteCore) -> Routes,
    /// Which of its routes an agent may call, each a method and the path its routes name, as
    /// `/notes/{id}`; an agent is refused every other. A path it doesn't route on that method, or
    /// one only the human may use, refuses the daemon's start.
    pub agent_open: &'static [(&'static str, &'static str)],
    /// Starts what it runs beside the daemon, on `TaskTracker`, which the daemon waits on as it
    /// stops, once the token is cancelled.
    pub start: fn(WorkCore, CancellationToken, &TaskTracker),
    /// Given the config folder, what words what an agent is told at a launch that gives it no
    /// prompt of its own, which the core files as it is given and replays on each restart. At
    /// most one layer gives it, or the daemon refuses to start; with none, such an agent is told
    /// nothing.
    pub told: Option<fn(&Path) -> Told>,
    /// What an agent started again is told after what it was told at its launch, asked at each such
    /// start and kept nowhere. At most one layer gives it, or the daemon refuses to start; with
    /// none, it is told the same as at its launch.
    pub also_told: Option<AlsoToldOf>,
    /// Given the config folder, what words one agent's message to another, which the core delivers
    /// as it is given. At most one layer gives it, or the daemon refuses to start; with none, an
    /// agent is sent the sender's words alone, each line quoted.
    pub mail: Option<fn(&Path) -> WordMail>,
    /// Given the config folder, what an agent is reminded of at a moment of its memory, which the
    /// core sends as it is given and never reads. At most one layer gives it, or the daemon
    /// refuses to start; with none, no agent is reminded of anything.
    pub reminds: Option<fn(&Path) -> Reminds>,
    /// The folder an agent may use beyond the one it is launched in. At most one layer gives it, or
    /// the daemon refuses to start; with none, an agent is given no other.
    pub folder: Option<FolderOf>,
    /// The project an agent starts in, which the core records as a plain label. At most one layer
    /// gives it, or the daemon refuses to start; with none, it is the one the start names, or none.
    pub project: Option<PlaceOf>,
    /// Given the config folder, which folders under the one whose files the daemon serves are left
    /// out of every list of its files, and have no old versions kept. A file in one is still served
    /// at its own address. At most one layer gives it, or the daemon refuses to start; with none,
    /// only those with a hidden name are.
    pub skips: Option<fn(&Path) -> Skips>,
    /// Run in the write that records an agent closed, whoever closed it, its writes the system's;
    /// answers the ids of the events it appended, which join the close's. Where it fails, what it
    /// wrote is undone and said in the daemon's log, and the close goes ahead.
    pub on_close: Option<CloseHook>,
    /// Whether the work a worktree was made for is finished, given the worktree's name, so it goes
    /// as the last agent in it closes, where nothing in it would be lost. At most one layer says so,
    /// or the daemon refuses to start; with none, each stays until it is taken away.
    pub finished: Option<FinishedOf>,
    /// Run in the write that records the human dismissed an item of a kind in `attention`, or
    /// opened one again, its writes the system's; answers the ids of the events it appended, which
    /// join the write's. Where it fails, what it wrote is undone and said in the daemon's log, and
    /// what the human did stands. A daemon that runs no agents doesn't run it.
    pub on_attention: Option<AttentionHook>,
    /// Run once as the daemon starts, in a write of its own, its writes the system's: after the
    /// agents it finds running are read and before `start`. Where it fails, nothing it wrote is
    /// kept, the daemon's log says so, and the start goes on.
    pub at_start: Option<StartHook>,
    /// The views it serves the human on `/v1/views`, as the core serves its own: each named as
    /// no other layer's is, or the daemon refuses to start.
    pub views: &'static [LayerView],
    /// Which of its views an agent may read too, by name, with a GET; an agent is refused every
    /// other view and each stream of them.
    pub agent_views: &'static [&'static str],
    /// What it adds to `/v1/state`: the rows of the sections it fills, read through its gate in
    /// the snapshot's own transaction, so as of the snapshot's `event_id`, which the core places in
    /// those sections. It sees and changes none of the core's. Where it fails, or gives rows of a
    /// section it doesn't fill or a row its section can't take, `/v1/state` answers 500, and so
    /// does every wait whose condition reads the state. It must not panic, as a view's builder
    /// must not: the core catches no panic of it, and the daemon aborts on one.
    pub state: Option<LayerState>,
    /// The parts a plugin may have that are the layer's: each named as none of the core's and no
    /// other layer's is, or the daemon refuses to start.
    pub plugin_parts: &'static [PluginPart],
}

/// One thing a plugin can do, which its `plugin.toml` has as the table `name`. The program each part
/// runs and its time limit are the core's to read.
#[derive(Debug, Clone, Copy)]
pub struct PluginPart {
    pub name: &'static str,
    /// The keys its table takes beside `run` and `time_limit_seconds`.
    pub keys: &'static [&'static str],
    /// Checks the values of `keys` in its table, and says why one can't be used.
    pub check: fn(&toml::Table) -> Result<(), String>,
    /// Whether the tables of two plugins, each one that `check` takes, can both want the same thing,
    /// which then goes to the first by name alone.
    pub both_want: fn(&toml::Table, &toml::Table) -> bool,
}

/// The part that passes on what needs the human.
pub const ALERTS: PluginPart = PluginPart {
    name: "alerts",
    keys: &[],
    check: |_| Ok(()),
    both_want: |_, _| false,
};

/// The parts a plugin may have: the core's own, then those of `layers`.
///
/// # Errors
///
/// A line naming the first part named as an earlier one is, or as a key every plugin has.
pub(crate) fn plugin_parts(layers: &[Layer]) -> Result<Vec<PluginPart>, String> {
    let mut parts = vec![ALERTS];
    for layer in layers {
        for part in layer.plugin_parts {
            let taken = ["api", "title"].contains(&part.name);
            if taken || parts.iter().any(|known| known.name == part.name) {
                return Err(format!(
                    "layer {} brings the part {} of a plugin, whose name is taken",
                    layer.name, part.name
                ));
            }
            parts.push(*part);
        }
    }
    Ok(parts)
}

/// The folders that tools fill with files nobody wrote, by their names. Those that start with a dot,
/// as `.venv`, are hidden already. One that holds what was built, as `dist`, isn't one: a page made
/// for the human may be in it.
const FILLED: [&str; 4] = ["__pycache__", "node_modules", "target", "venv"];

/// Whether `dir` is called as a folder that a tool fills.
#[must_use]
pub fn called_filled(dir: &Path) -> bool {
    let name = dir.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| FILLED.contains(&name))
}

/// Why a layer's hook on the core's own writes failed, which the daemon's log says.
pub type HookError = Box<dyn std::error::Error + Send + Sync>;

/// A layer's hook on an agent's close ([`Layer::on_close`]).
/// It is given the agent closed and the id of the event that recorded it closed.
pub type CloseHook = fn(&LayerTx<'_>, &AgentId, u64) -> Result<Vec<u64>, HookError>;

/// Whether the work a worktree of this name was made for is finished ([`Layer::finished`]). It does
/// its reads and returns.
pub type FinishedOf = fn(&Gated<'_>, &str) -> rusqlite::Result<bool>;

/// What the agent of this id is told after what it was told at its launch ([`Layer::also_told`]).
/// It isn't asked of an agent launched to be told nothing. It does its reads and returns.
pub type AlsoToldOf = fn(&Gated<'_>, &Folders, &str) -> rusqlite::Result<Option<String>>;

/// What the human did to an item, as a layer's hook on it is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionTurn {
    /// Closed it with no answer.
    Dismissed,
    /// Opened it again, after dismissing it.
    Reopened,
}

/// A layer's hook on its own items ([`Layer::on_attention`]).
/// It is given the item as that left it, what the human did to it and the id of the event that recorded that.
pub type AttentionHook =
    fn(&LayerTx<'_>, &AttentionItem, AttentionTurn, u64) -> Result<Vec<u64>, HookError>;

/// A layer's hook on the daemon's start ([`Layer::at_start`]).
pub type StartHook = fn(&StartTx<'_, '_>) -> Result<(), HookError>;

impl Layer {
    /// A layer named `name` that brings nothing yet.
    #[must_use]
    pub const fn named(name: &'static str) -> Self {
        Self {
            name,
            owns: &[],
            scratch: &[],
            adopts: &[],
            migrations: &[],
            events: &[],
            attention: &[],
            waits: &[],
            routes: |_| Routes::default(),
            agent_open: &[],
            start: |_, _, _| {},
            told: None,
            also_told: None,
            mail: None,
            reminds: None,
            folder: None,
            project: None,
            skips: None,
            on_close: None,
            finished: None,
            on_attention: None,
            at_start: None,
            views: &[],
            agent_views: &[],
            state: None,
            plugin_parts: &[],
        }
    }

    pub(crate) const fn segment(&self) -> Segment {
        Segment {
            name: self.name,
            owns: self.owns,
            adopts: self.adopts,
            migrations: self.migrations,
            events: self.events,
            attention: self.attention,
        }
    }
}

/// What gives the wording of one agent's message to another in force now. The send stays the
/// core's route, as the human sends on the same path, so only its wording comes from a layer.
/// Taking the wording may read files, so the core takes it off the routes' threads and before the
/// store's write, once per send.
#[derive(Clone)]
pub struct WordMail(Arc<dyn Fn() -> MailWording + Send + Sync>);

impl WordMail {
    pub fn new(now: impl Fn() -> MailWording + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    /// The wording in force now.
    #[must_use]
    pub fn now(&self) -> MailWording {
        (self.0)()
    }
}

impl fmt::Debug for WordMail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WordMail").finish_non_exhaustive()
    }
}

/// How a layer's view is built from what it reads and its args: [`LayerView::build`].
pub type LayerBuild =
    fn(ViewReads<'_, '_>, &JsonObject) -> Result<Option<serde_json::Value>, ViewError>;

/// A view a layer serves the human on `/v1/views`, opened, kept up to date and sent as the core's
/// views are. Its body is read through the layer's gate, so it shows what the layer owns and no
/// core row: an app joins its rows to the core's by their ids. A pass reads it in a snapshot of its
/// own, so it may be a commit apart from a core view the same pass builds.
///
/// A pass runs when an event commits: a write a view reads must record an event, or the view
/// shows it only at the pass's tick, half a minute on. A builder must not panic: a build that
/// unwinds closes only its instance, but the daemon as it ships aborts.
#[derive(Clone, Copy)]
pub struct LayerView {
    /// Its name: the layer's, a `.`, then a word of lowercase letters and `_`, as
    /// `work.assignments`, or the daemon refuses to start.
    pub name: &'static str,
    /// Its args as it reads them, each it takes named, so two that read alike are one instance;
    /// none for args it doesn't take. [`view_args`] reads them as a type does.
    pub args: fn(&JsonObject) -> Option<JsonObject>,
    /// Its body, given its args as `args` read them: an object of `fields`, an object, and
    /// `lists`, an object of lists of rows, each an object with an `id` unique in its list. It
    /// reads in one snapshot, and only what the layer owns. None when the args name nothing the
    /// layer has, which an app is told as not found.
    pub build: LayerBuild,
}

/// What a layer's view reads: the layer's own tables, through its gate, and nothing of the core's.
/// It has no [`Gated::reads`], whose typed reads of an agent pass no viewer check, so a view
/// shows no core row: an app joins the view's rows to the core's by their ids.
#[derive(Clone, Copy)]
pub struct ViewReads<'a, 'c> {
    gated: &'a Gated<'c>,
}

impl<'a, 'c> ViewReads<'a, 'c> {
    /// What a layer's own route reads as its views do.
    #[must_use]
    pub const fn new(gated: &'a Gated<'c>) -> Self {
        Self { gated }
    }

    /// As [`Gated::query_row`].
    ///
    /// # Errors
    ///
    /// As [`Gated::query_row`]: among them, the gate's refusal of a table the layer doesn't own.
    pub fn query_row<T>(
        self,
        sql: &str,
        params: impl rusqlite::Params,
        read: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        self.gated.query_row(sql, params, read)
    }

    /// As [`Gated::query_map`].
    ///
    /// # Errors
    ///
    /// As [`Gated::query_map`]: among them, the gate's refusal of a table the layer doesn't own.
    pub fn query_map<T>(
        self,
        sql: &str,
        params: impl rusqlite::Params,
        read: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        self.gated.query_map(sql, params, read)
    }
}

impl fmt::Debug for ViewReads<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewReads").finish_non_exhaustive()
    }
}

impl fmt::Debug for LayerView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayerView")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// `args` as `A` reads them and writes them back, every field named, for [`LayerView::args`]; none
/// for args `A` refuses, or names it doesn't take.
#[must_use]
pub fn view_args<A: DeserializeOwned + Serialize>(args: &JsonObject) -> Option<JsonObject> {
    crate::views::canonical::<A>(args)
}

/// The views `layers` serve, each with what its layer owns.
///
/// # Errors
///
/// A line naming the first view named as no view of its layer may be, or as an earlier one is,
/// or a layer the store didn't open with.
pub(crate) fn views(store: &Writer, layers: &[Layer]) -> Result<Vec<(LayerView, Owner)>, String> {
    let mut views: Vec<(LayerView, Owner)> = Vec::new();
    for (layer, owner) in owners(store, layers)? {
        for view in layer.views {
            let named = ViewName::parse(view.name).is_some()
                && view
                    .name
                    .split_once('.')
                    .is_some_and(|(prefix, _)| prefix == layer.name);
            if !named {
                return Err(format!(
                    "layer {} serves a view named {:?}: a layer's view is named {}.<word>",
                    layer.name, view.name, layer.name
                ));
            }
            if views.iter().any(|(served, _)| served.name == view.name) {
                return Err(format!(
                    "layer {} serves the view {} twice",
                    layer.name, view.name
                ));
            }
            views.push((*view, owner));
        }
    }
    Ok(views)
}

/// What each of `layers` adds to `/v1/state`, named for it, with what it owns in `store`.
///
/// # Errors
///
/// A line naming the first section a layer fills that is the core's, or an earlier layer's, or a
/// layer the store didn't open with.
pub(crate) fn states(
    store: &Writer,
    layers: &[Layer],
) -> Result<Vec<(&'static str, LayerState, Owner)>, String> {
    let mut states = Vec::new();
    let mut filled: Vec<(&str, &str)> = Vec::new();
    for (layer, owner) in owners(store, layers)? {
        let Some(state) = layer.state else { continue };
        for section in state.sections {
            if !StateSnapshot::LAYER_SECTIONS.contains(section) {
                return Err(format!(
                    "layer {} fills {section:?}, which is no section of /v1/state a layer fills",
                    layer.name
                ));
            }
            if let Some((_, by)) = filled.iter().find(|(given, _)| given == section) {
                return Err(format!(
                    "layers {by} and {} both fill the section {section} of /v1/state",
                    layer.name
                ));
            }
            filled.push((section, layer.name));
        }
        states.push((layer.name, state, owner));
    }
    Ok(states)
}

/// What a layer adds to `/v1/state` ([`Layer::state`]).
#[derive(Debug, Clone, Copy)]
pub struct LayerState {
    /// The sections it fills, each one the core leaves to a layer
    /// ([`StateSnapshot::LAYER_SECTIONS`]) and no other layer fills, or the daemon refuses to
    /// start.
    pub sections: &'static [&'static str],
    /// Its rows of each section it fills, read through its gate, each section's in the order
    /// `/v1/state` gives them.
    pub rows: fn(ViewReads<'_, '_>) -> Result<StateRows, ViewError>,
}

/// A layer's rows of the sections of `/v1/state` it fills, by section.
pub type StateRows = BTreeMap<&'static str, Vec<JsonObject>>;

/// A folder, given the one whose files the daemon serves and an agent's project, empty for an agent
/// in none ([`Layer::folder`]).
pub type FolderOf = fn(&Path, &str) -> PathBuf;

/// What a start says of the project its agent is in ([`Layer::project`]).
#[derive(Debug, Clone, Copy)]
pub struct PlaceAsked<'a> {
    pub asked: Option<&'a NameOrNone>,
    /// The agent starting it, none for a person.
    pub by: Option<&'a AgentId>,
    /// Where it starts, a full path.
    pub cwd: &'a str,
}

/// The project a start's agent is in, empty for none, or why the start is refused
/// ([`Layer::project`]). It runs off the async threads, and may look at the disk between its reads.
pub type PlaceOf = fn(&PlaceReads<'_>, &PlaceAsked<'_>) -> rusqlite::Result<Result<String, String>>;

/// A layer's reads as it finds a start's project, through its gate.
#[derive(Debug)]
pub struct PlaceReads<'r> {
    reader: &'r Reader,
    owner: Owner,
}

impl PlaceReads<'_> {
    /// What `job` reads, in a transaction it keeps open: it does its reads and returns.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn reading<T>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        self.reader.gated(self.owner, job)?
    }
}

/// The project each agent starts in, as the layer that knows projects says it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Places(Option<(PlaceOf, Owner)>);

impl Places {
    /// The hook of the one of `layers` that has it.
    ///
    /// # Errors
    ///
    /// A line naming the first two layers that both have it, or a layer the store didn't open with.
    pub(crate) fn of(store: &Writer, layers: &[Layer]) -> Result<Self, String> {
        given_by_one(layers, "an agent's project", |layer| layer.project)?;
        let given = owners(store, layers)?
            .into_iter()
            .find_map(|(layer, owner)| layer.project.map(|of| (of, owner)));
        Ok(Self(given))
    }

    /// The project of the agent `start` starts, empty for none. It may look at the disk, so never
    /// call it on the async threads.
    pub(crate) fn find(self, store: &Writer, start: &PlaceAsked<'_>) -> Result<String, AgentError> {
        let Some((of, owner)) = self.0 else {
            return Ok(match start.asked {
                Some(NameOrNone::Name(project)) => project.clone(),
                Some(NameOrNone::None) | None => String::new(),
            });
        };
        let reader = store.reader()?;
        let reads = PlaceReads {
            reader: &reader,
            owner,
        };
        of(&reads, start)?.map_err(AgentError::Invalid)
    }
}

/// What an agent started again is told besides, as the layer that knows says it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AlsoTold(Option<(AlsoToldOf, Owner)>);

impl AlsoTold {
    /// The hook of the one of `layers` that has it.
    ///
    /// # Errors
    ///
    /// A line naming the first two layers that both have it, or a layer the store didn't open with.
    pub(crate) fn of(store: &Writer, layers: &[Layer]) -> Result<Self, String> {
        given_by_one(
            layers,
            "what an agent started again is told besides",
            |layer| layer.also_told,
        )?;
        let given = owners(store, layers)?
            .into_iter()
            .find_map(|(layer, owner)| layer.also_told.map(|of| (of, owner)));
        Ok(Self(given))
    }

    /// What `agent` is told besides, if anything. It reads the store, so never call it on the async
    /// threads.
    pub(crate) fn now(
        self,
        store: &Writer,
        folders: &Folders,
        agent: &AgentId,
    ) -> rusqlite::Result<Option<String>> {
        let Some((of, owner)) = self.0 else {
            return Ok(None);
        };
        (store.reader()?).gated(owner, |gated| of(gated, folders, agent.as_str()))?
    }
}

/// The folder each agent may use beyond the one it is launched in, as the layer that gives one
/// names it.
#[derive(Debug, Clone, Default)]
pub struct Folders(Option<FoldersOf>);

/// What a layer's folders are found and listed by.
#[derive(Clone)]
struct FoldersOf {
    of: FolderOf,
    served: PathBuf,
    /// Answers the rules old versions are kept by, asked at each list.
    rules: KeptBy,
    skips: Skips,
}

/// The folder served, as it is at one look.
struct ServedNow<'a> {
    /// Its canonical path.
    root: PathBuf,
    /// What old versions are kept by.
    rules: Arc<[Rule]>,
    skips: &'a Skips,
}

impl ServedNow<'_> {
    fn by(&self) -> By<'_> {
        By {
            rules: &self.rules,
            skips: self.skips,
        }
    }
}

impl fmt::Debug for FoldersOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FoldersOf")
            .field("served", &self.served)
            .finish_non_exhaustive()
    }
}

/// Answers the rules old versions are kept by, as they are when it is asked.
pub(crate) type KeptBy = Arc<dyn Fn() -> Arc<[Rule]> + Send + Sync>;

impl Folders {
    /// The same, with old versions told by the rules `rules` answers.
    pub(crate) fn kept_by(self, rules: KeptBy) -> Self {
        Self(self.0.map(|given| FoldersOf { rules, ..given }))
    }

    /// The folder of an agent in `project`, made if it isn't there. One it can't be given is said in
    /// the daemon's log, and its agent goes without: it can still do its work.
    pub(crate) fn of(&self, project: &str) -> Option<String> {
        let FoldersOf { of, served, .. } = self.0.as_ref()?;
        made(*of, served, project, Path::new(""))
            .inspect_err(|err| {
                tracing::warn!(
                    "bazhen: an agent of project {project:?} goes without a folder: {err}"
                );
            })
            .ok()
    }

    /// The folder at `below`, plain names, in that of an agent in `project`, empty for none, with
    /// each part made that isn't there. None where no layer gives agents a folder. It writes to the
    /// disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// Why it can't be made, as a part of it that is a link; the parts before that one stay.
    pub fn make(&self, project: &str, below: &Path) -> std::io::Result<Option<String>> {
        let Some(FoldersOf { of, served, .. }) = &self.0 else {
            return Ok(None);
        };
        made(*of, served, project, below).map(Some)
    }

    /// The folder [`Folders::make`] would make, where it is there already.
    #[must_use]
    pub fn there(&self, project: &str, below: &Path) -> Option<String> {
        let FoldersOf { of, served, .. } = self.0.as_ref()?;
        let folder = of(&served.canonicalize().ok()?, project).join(below);
        // An empty `below` would leave a slash at the end.
        let folder: PathBuf = folder.components().collect();
        let same = folder.is_dir() && folder.canonicalize().ok()? == folder;
        folder.into_os_string().into_string().ok().filter(|_| same)
    }

    /// The full path of the folder at `at`, plain names below the one served, whether it is there or
    /// not; none where no layer gives agents a folder. It reads the disk, so never call it on the
    /// async threads.
    ///
    /// # Errors
    ///
    /// The disk's own, or [`std::io::ErrorKind::NotADirectory`] where a part of it is there and is a
    /// link or a file.
    pub fn way_to(&self, at: &Path) -> std::io::Result<Option<String>> {
        use std::io::{Error, ErrorKind};
        let Some(FoldersOf { served, .. }) = &self.0 else {
            return Ok(None);
        };
        let mut way = match served.canonicalize() {
            Err(err) if err.kind() == ErrorKind::NotFound => served.clone(),
            served => served?,
        };
        let mut is_there = true;
        for part in at {
            way.push(part);
            if !is_there {
                continue;
            }
            match way.symlink_metadata() {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(ErrorKind::NotADirectory.into()),
                Err(err) if err.kind() == ErrorKind::NotFound => is_there = false,
                Err(err) => return Err(err),
            }
        }
        let way = way.into_os_string().into_string();
        way.map(Some)
            .map_err(|_| Error::other("its path isn't UTF-8"))
    }

    /// Moves the folder [`Folders::make`] would make for `from` to the one it would make for `to`, each a
    /// project and the path below its agents' folder, and answers where it then is; none where no layer
    /// gives agents a folder. It replaces nothing and follows no link. It writes to the disk, so never
    /// call it on the async threads.
    ///
    /// # Errors
    ///
    /// Why it can't be moved, as anything already at `to`: it is then still where it was.
    pub fn rename(
        &self,
        from: (&str, &Path),
        to: (&str, &Path),
    ) -> std::io::Result<Option<String>> {
        let Some(FoldersOf { of, served, .. }) = &self.0 else {
            return Ok(None);
        };
        let (project, below) = to;
        let (Some(beside), Some(name)) = (below.parent(), below.file_name()) else {
            return Err(std::io::ErrorKind::InvalidInput.into());
        };
        let folder = Path::new(&made(*of, served, project, beside)?).join(name);
        let folder = folder.into_os_string().into_string();
        let folder = folder.map_err(|_| std::io::Error::other("its path isn't UTF-8"))?;
        let path = |(project, below): (&str, &Path)| of(Path::new(""), project).join(below);
        rename_beneath(&served.canonicalize()?, &path(from), &path(to))?;
        Ok(Some(folder))
    }

    /// The files in the folder [`Folders::make`] would make, those named in `first` before any
    /// other. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: that one may hold more.
    pub fn files(
        &self,
        project: &str,
        below: &Path,
        first: &[&str],
    ) -> std::io::Result<FolderFiles> {
        let Some(FoldersOf { of, .. }) = &self.0 else {
            return Ok(FolderFiles::default());
        };
        let folder = of(Path::new(""), project).join(below);
        self.files_at(&folder, Reach::Whole, first)
    }

    /// The files in the folder at `at`, plain names below the one served, or in that one where it is
    /// empty, as far as `reach` says, those named in `first` before any other. It reads the disk, so
    /// never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: that one may hold more.
    pub fn files_at(
        &self,
        at: &Path,
        reach: Reach,
        first: &[&str],
    ) -> std::io::Result<FolderFiles> {
        let Some(now) = self.served()? else {
            return Ok(FolderFiles::default());
        };
        listing::list(&now.root, at, reach, first, now.by())
    }

    /// The plain file at `path` as [`Folders::files_at`] lists it in the folder at `at`, which it is
    /// below, also where that list leaves it out; none where no such file is there, or only through a
    /// link. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn file_at(&self, at: &Path, path: &Path) -> std::io::Result<Option<FolderFile>> {
        let now = self.served()?;
        Ok(now.and_then(|now| listing::one(&now.root, at, path, now.by())))
    }

    /// What is directly in the folder at `at`, a path below the one served, a part at a time: folders
    /// first, each kind in the order of what `key` makes of each name, after the row `after` names, a
    /// folder's name with a slash at its end. None where no such folder is there, or only through a
    /// link, or no list shows what is in it. It reads the disk, so never call it on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn level_at<K: Ord>(
        &self,
        at: &Path,
        after: Option<&str>,
        key: impl Fn(&str) -> K,
    ) -> std::io::Result<Option<Level>> {
        let Some(now) = self.served()? else {
            return Ok(None);
        };
        listing::level(&now.root, at, after, key, now.by())
    }

    /// Every folder below the one served that holds a file, as [`Folders::files_at`] lists each:
    /// `whole` says of a folder, by its path there, whether all below it is one. Those that aren't
    /// come first, then the others, the one changed last first. It reads the disk, so never call it
    /// on the async threads.
    ///
    /// # Errors
    ///
    /// The disk's own error, but for a folder closed to the daemon: there may be more there.
    pub fn everything(
        &self,
        whole: impl Fn(&Path) -> bool,
        first: &[&str],
    ) -> std::io::Result<Everything> {
        self.everything_within(Extent::of(listing::EVERYTHING), whole, first, || true)
    }

    /// As [`Folders::everything`], but as far as `extent` says, and no further once `goes_on`, asked
    /// before each folder, says no.
    ///
    /// # Errors
    ///
    /// As [`Folders::everything`]'s.
    pub fn everything_within(
        &self,
        extent: Extent,
        whole: impl Fn(&Path) -> bool,
        first: &[&str],
        goes_on: impl Fn() -> bool,
    ) -> std::io::Result<Everything> {
        let Some(now) = self.served()? else {
            return Ok(Everything::default());
        };
        let (root, by) = (&now.root, now.by());
        let now = std::time::SystemTime::now();
        listing::everything(extent, root, whole, first, by, now, goes_on)
    }

    /// What reads the files of the folder served; none where it isn't there, or no layer gives agents
    /// a folder in it.
    ///
    /// # Errors
    ///
    /// The disk's own error.
    pub fn reader(&self) -> std::io::Result<Option<FileReader>> {
        Ok(self.served()?.map(|now| FileReader::of(now.root)))
    }

    /// Which folders under the one served are left out.
    pub(crate) fn skips(&self) -> Skips {
        let given = self.0.as_ref();
        given.map_or_else(Skips::default, |given| given.skips.clone())
    }

    /// The folder served; none where it isn't there, or no layer gives agents a folder in it.
    fn served(&self) -> std::io::Result<Option<ServedNow<'_>>> {
        let Some(FoldersOf {
            served,
            rules,
            skips,
            ..
        }) = &self.0
        else {
            return Ok(None);
        };
        match served.canonicalize() {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            served => Ok(Some(ServedNow {
                root: served?,
                rules: rules(),
                skips,
            })),
        }
    }

    /// The file that the one at `path`, below the folder served, holds old versions of, by the rules
    /// in force; none for a file that is no copy.
    #[must_use]
    pub fn copied_from(&self, path: &Path) -> Option<PathBuf> {
        copied_from(&(self.0.as_ref()?.rules)(), path)
    }

    /// What follows `/v1/files/` in the address of the plain file at `path`, plain names below the
    /// folder served; none where no such file is there, or only through a link. It reads the disk, so
    /// never call it on the async threads.
    #[must_use]
    pub fn address_of(&self, path: &Path) -> Option<String> {
        let served = self.0.as_ref()?.served.canonicalize().ok()?;
        let file = bazhen_fs_trust::open_beneath(&served, path).ok()?;
        file.metadata()
            .ok()?
            .is_file()
            .then(|| listing::address(path))?
    }
}

/// The folder at `below` in the one `of` names under `served`, made if it isn't there. `served` may
/// be a link, as the user may keep it elsewhere, but no part below it: whoever can write there could
/// point one anywhere.
fn made(of: FolderOf, served: &Path, project: &str, below: &Path) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind};
    std::fs::create_dir_all(served)?;
    let served = served.canonicalize()?;
    // An empty `below` would leave a slash at the end.
    let at: PathBuf = of(&served, project).join(below).components().collect();
    let below = at.strip_prefix(&served).map_err(Error::other)?;
    folder_beneath(&served, below).map_err(|err| {
        let link = err.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error());
        if link || err.kind() == ErrorKind::NotADirectory {
            let barred = format!("a part of {} is a link or a file", at.display());
            return Error::other(barred);
        }
        if err.kind() == ErrorKind::CrossesDevices {
            let apart = format!("a part of {} is on another disk", at.display());
            return Error::other(apart);
        }
        err
    })?;
    // A disk may take capitals and small letters for the same, as macOS's does.
    if at.canonicalize()? != at {
        let taken = format!("{} is there in other capitals", at.display());
        return Err(Error::other(taken));
    }
    at.into_os_string()
        .into_string()
        .map_err(|_| Error::other("its path isn't UTF-8"))
}

/// What gives the words an agent is told at a launch that gives it no prompt of its own, in force
/// now. What an agent is told is the core's, as it files and replays it; only its words come from
/// a layer. Taking them may read files, so the core takes them off the routes' threads, once per
/// launch.
///
/// An agent launched before the core kept what it was told is told these words again at its
/// restart, given its labels, which the core reads nothing of: so one the layer labelled with a
/// preset is told that preset's words again, as it was at its launch.
#[derive(Clone)]
pub struct Told {
    words: Arc<ToldWords>,
    plain: Arc<PlainWords>,
}

/// The words of a Plain agent.
type PlainWords = dyn Fn() -> Prompt + Send + Sync;

/// The words, given an agent's labels.
type ToldWords = dyn Fn(&BTreeMap<LabelWord, LabelWord>) -> ToldNow + Send + Sync;

/// What an agent with some labels is told now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToldNow {
    pub prompt: Prompt,
    /// Whether what its labels name is defined no more, so the prompt is what an agent without them
    /// is told.
    pub gone: bool,
}

impl<P: Into<Prompt>> From<P> for ToldNow {
    fn from(prompt: P) -> Self {
        Self {
            prompt: prompt.into(),
            gone: false,
        }
    }
}

impl Told {
    pub fn new<N: Into<ToldNow>>(
        now: impl Fn(&BTreeMap<LabelWord, LabelWord>) -> N + Send + Sync + 'static,
    ) -> Self {
        Self {
            words: Arc::new(move |labels| now(labels).into()),
            plain: Arc::new(Prompt::default),
        }
    }

    /// The same, a Plain agent told `now`'s words in place of nothing.
    #[must_use]
    pub fn and_plain(self, now: impl Fn() -> Prompt + Send + Sync + 'static) -> Self {
        Self {
            plain: Arc::new(now),
            ..self
        }
    }

    /// Nothing, for a daemon no layer words it for.
    pub(crate) fn nothing() -> Self {
        Self::new(|_| String::new())
    }

    /// The words in force now, for an agent labelled `labels`.
    #[must_use]
    pub fn now(&self, labels: &BTreeMap<LabelWord, LabelWord>) -> ToldNow {
        (self.words)(labels)
    }

    /// What a Plain agent launched now is told.
    #[must_use]
    pub fn plain_now(&self) -> Prompt {
        (self.plain)()
    }
}

impl fmt::Debug for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Told").finish_non_exhaustive()
    }
}

/// A moment of an agent's memory at which it may be reminded of something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryMoment {
    /// It filled up to `memory.remind_at`.
    NearlyFull,
    /// Its harness shortened it.
    Shortened,
}

/// What an agent is reminded of, and what the daemon's log calls it.
#[derive(Clone, PartialEq, Eq)]
pub struct Reminder {
    pub text: String,
    pub name: &'static str,
}

/// Its text is the user's own: it shows how long that is.
impl fmt::Debug for Reminder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminder")
            .field("name", &self.name)
            .field("text", &self.text.len())
            .finish()
    }
}

/// What gives the reminder at a moment of an agent's memory, or none: of an agent the core told
/// its words. Taking it may read files, so the core takes it off the async threads, once per
/// moment.
#[derive(Clone)]
pub struct Reminds(Arc<Reminding>);

/// The reminder, given the moment.
type Reminding = dyn Fn(MemoryMoment) -> Option<Reminder> + Send + Sync;

impl Reminds {
    pub fn new(now: impl Fn(MemoryMoment) -> Option<Reminder> + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    /// No reminder, for a daemon no layer gives one.
    pub(crate) fn nothing() -> Self {
        Self::new(|_| None)
    }

    /// The reminder in force now at `moment`.
    #[must_use]
    pub fn now(&self, moment: MemoryMoment) -> Option<Reminder> {
        (self.0)(moment)
    }
}

impl fmt::Debug for Reminds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminds").finish_non_exhaustive()
    }
}

/// What words one agent's message to another from what the core knows of it, as it was when
/// taken. It reads no file.
pub struct MailWording(Box<dyn Fn(&PeerMail<'_>) -> String + Send + Sync>);

impl MailWording {
    pub fn new(word: impl Fn(&PeerMail<'_>) -> String + Send + Sync + 'static) -> Self {
        Self(Box::new(word))
    }

    /// What the agent `mail` is to is sent.
    #[must_use]
    pub fn word(&self, mail: &PeerMail<'_>) -> String {
        (self.0)(mail)
    }
}

impl fmt::Debug for MailWording {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailWording").finish_non_exhaustive()
    }
}

/// One agent's message to another: who sent it, and its words.
#[derive(Clone, Copy)]
pub struct PeerMail<'a> {
    pub from: &'a AgentId,
    /// The sender's name; empty for an agent from before agents had names.
    pub name: &'a str,
    pub place: PeerPlace<'a>,
    pub body: &'a str,
}

/// Where the sender of a message is.
#[derive(Clone, Copy)]
pub enum PeerPlace<'a> {
    Here {
        harness: &'a str,
        /// The folder the sender was started in.
        cwd: &'a str,
    },
    /// On another computer, which goes by this name here.
    Away { on: &'a ComputerName },
}

/// By its harness or its computer: its folder may name what a person typed.
impl fmt::Debug for PeerPlace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Here { harness, .. } => harness,
            Self::Away { on } => on.as_str(),
        })
    }
}

/// Its words are the sender's, and its folder may name what a person typed: it shows the sender
/// and how long the words are.
impl fmt::Debug for PeerMail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerMail")
            .field("from", &self.from)
            .field("place", &self.place)
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// A layer's routes, their paths under `/v1`: those on the socket and loopback HTTP alike, and
/// those on the socket alone. The core's caller guard is on each, so an agent reaches only those
/// the layer opens to agents, and a caller is the human's or refused. Built a route at a time, so
/// the core knows each one's path, which axum doesn't tell.
#[derive(Debug, Default, Clone)]
pub struct Routes {
    pub(crate) both: Router,
    pub(crate) socket_only: Router,
    paths: Vec<String>,
}

impl Routes {
    /// These routes, and `route` on `path`, under `/v1`, on the socket and loopback HTTP alike.
    ///
    /// # Panics
    ///
    /// Where axum's `Router::route` does, which refuses the daemon's start naming the layer.
    #[must_use]
    pub fn both(mut self, path: &str, route: MethodRouter) -> Self {
        self.both = self.both.route(path, route);
        self.paths.push(format!("/v1{path}"));
        self
    }

    /// These routes, and `route` on `path`, under `/v1`, on the socket alone.
    ///
    /// # Panics
    ///
    /// Where axum's `Router::route` does, which refuses the daemon's start naming the layer.
    #[must_use]
    pub fn socket_only(mut self, path: &str, route: MethodRouter) -> Self {
        self.socket_only = self.socket_only.route(path, route);
        self.paths.push(format!("/v1{path}"));
        self
    }
}

/// What every handle of a layer's holds: the store, what the layer owns there, and the agents
/// it launches through, once the daemon runs them.
#[derive(Debug, Clone)]
struct Handle {
    store: Writer,
    owner: Owner,
    layer: &'static str,
    agents: Launcher,
}

/// The daemon's agents, which every layer's handles share: set once the daemon runs them, and
/// never on a daemon that runs no terminals.
pub(crate) type Launcher = Arc<OnceLock<Arc<Agents>>>;

/// What a layer launches an agent with. The core files its prompt and hands it to the harness
/// as given but for its [`FOLDER`] and its [`NAME`], and files it again as it was on each restart: a
/// layer that wants an agent on a new prompt launches another.
pub struct Launch {
    /// A key of the layer's own: a repeat of it answers what the first launch did.
    pub idempotency_key: String,
    pub harness: HarnessId,
    pub cwd: String,
    /// The project it is in, found by [`Layer::project`] when not said.
    pub project: Option<NameOrNone>,
    /// Its name, the next default name of its project, or of its directory in none, when none.
    pub name: Option<AgentName>,
    /// The size its terminal starts at, until a view sizes it.
    pub cols: Option<u16>,
    pub rows: Option<u16>,
    pub compact_window_tokens: Option<u32>,
    pub model: Option<ModelName>,
    pub effort: Option<Effort>,
    pub permission_mode: Option<PermissionMode>,
    /// One of the folder's past sessions on the harness, which the agent starts on a copy of, as
    /// the human's launch takes it; a new session when none.
    pub session: Option<PastSessionId>,
    /// The launcher in `config.toml` to start the harness through. A person's launch is held to
    /// the one they were shown, as the human's is.
    pub launcher: Option<LauncherName>,
    /// The launcher's digest as the person launching was shown it, as the human's launch takes it;
    /// nothing is read from an agent's.
    pub launcher_digest: Option<String>,
    pub prompt: Prompt,
    /// What the agent is labelled with, each label's value by its key, which the snapshot serves
    /// on it so the layer can find its own agents again. Every agent reads every agent's labels,
    /// so a label holds an id or a configuration's name, a task's id or a preset's name, and never
    /// a person's words, not even as a slug. The launch's key remembers them, so one that isn't
    /// the same on a repeat, such as an id minted in the launch's write, is given there instead,
    /// by [`LayerTx::label_launched`]. All an agent has take
    /// at most [`LABELS_MAX_BYTES`](bazhen_protocol::names::LABELS_MAX_BYTES).
    pub labels: BTreeMap<LabelWord, LabelWord>,
    /// The agent that launches it, if one does: the launch is recorded as that agent's, is in
    /// its permission mode, and is answered once it has settled. A launch made for an agent's call is always that agent's own.
    pub by: Option<AgentId>,
    pub worktree: Worktree,
}

/// The git worktree a launch starts its agent in, by the name of the agent it was made for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Worktree {
    /// None: `cwd` itself.
    #[default]
    Folder,
    /// The agent's own, of the repository `cwd` is in: the one an agent of its name had before, or
    /// a new one where [`Naming::worktree`] says so. A new one starts from the commit checked out
    /// in that of `from`, or else from the repository's main branch.
    Own { from: Option<String> },
    /// The one made for this name, in the folder its last agent works in, whatever `cwd` says.
    /// Whether the caller may is the layer's to check.
    Of(String),
}

impl Worktree {
    pub(crate) fn is_folder(&self) -> bool {
        *self == Self::Folder
    }
}

/// What a layer decides of its launch in the write that records it.
#[derive(Debug)]
pub struct Naming<A> {
    /// The agent's name, or none for the one the launch would take. It is refused as any other is,
    /// one in use too.
    pub name: Option<AgentName>,
    /// Whether the agent gets a worktree of its own made where none of its name is there. An agent
    /// not named here gets none.
    pub worktree: bool,
    /// What to run once the agent is recorded, which alone can label it.
    pub also: A,
}

/// The naming of a launch that takes the name it would have, and runs `also`.
fn unnamed<A, E>(also: A) -> impl FnOnce(&LayerTx<'_>, &str) -> Result<Naming<A>, E> {
    |_, _| {
        Ok(Naming {
            name: None,
            worktree: false,
            also,
        })
    }
}

/// What a layer's launch answers.
#[derive(Debug)]
pub struct LaunchedNamed<T> {
    pub answer: LaunchAgentResponse,
    /// What [`Naming::also`] answered, none for a repeat of the key.
    pub wrote: Option<T>,
    /// What there is to say of the agent's folder, which the agent is told too: none where it is
    /// the one asked for, or for a repeat of the key.
    pub folder: Option<String>,
}

impl fmt::Debug for Launch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launch")
            .field("idempotency_key", &self.idempotency_key)
            .field("harness", &self.harness)
            .field("cwd", &self.cwd)
            .field("project", &self.project)
            .field("name", &self.name)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("compact_window_tokens", &self.compact_window_tokens)
            .field("model", &self.model)
            .field("effort", &self.effort)
            .field("permission_mode", &self.permission_mode)
            .field("session", &self.session)
            .field("launcher", &self.launcher)
            .field("launcher_digest", &self.launcher_digest)
            .field("prompt_len", &self.prompt.text().len())
            .field("label_keys", &self.labels.keys().collect::<Vec<_>>())
            .field("by", &self.by)
            .field("worktree", &self.worktree)
            .finish()
    }
}

/// The rule a layer's own key holds to, as a refusal of its launch names it. A launch's key is
/// kept beside the layer's once keys, which start with `once:`.
pub const LAYER_KEY_RULE: &str = "a layer's idempotencyKey is 1 to 200 characters, and a launch's doesn't start with once:, \
     deliver:, by: or send:";

/// Why a layer's launch launched nothing.
#[derive(Debug, thiserror::Error)]
pub enum LaunchError<E> {
    /// The daemon runs no terminals, or doesn't yet.
    #[error("this daemon runs no agents")]
    Unavailable,
    /// The core refused it, as it would the human's launch.
    #[error(transparent)]
    Refused(Refused),
    /// What the launch's own write answered, so the launch recorded nothing.
    #[error("the launch's own write refused it")]
    Also(E),
}

/// The core's refusal of a layer's launch, which a route answers as the core's own launch does.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct Refused(AgentError);

impl Refused {
    /// The response the core's launch gives for this refusal.
    #[must_use]
    pub fn response(&self) -> Response {
        crate::agent_routes::refusal(&self.0)
    }

    /// Whether the agent was recorded and then failed to start, which leaves what the launch's
    /// write wrote.
    #[must_use]
    pub const fn failed_to_start(&self) -> bool {
        matches!(self.0, AgentError::LaunchFailed { .. })
    }
}

/// Why a layer's mail queued nothing, which a route answers as the core's send does.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Undelivered(Sending);

impl Undelivered {
    /// The response the core's send gives for this refusal.
    #[must_use]
    pub fn response(&self) -> Response {
        crate::mail::refusal(&self.0)
    }

    /// Whether it was refused for an agent that takes no mail now, gone or never there, as a
    /// layer that tells agents what it did passes over: what it did happened all the same.
    #[must_use]
    pub const fn to_no_one(&self) -> bool {
        matches!(
            self.0,
            Sending::NoAgent(_) | Sending::Gone { .. } | Sending::Remote(_)
        )
    }

    /// Refuses mail `body` past the mailbox's limit, as a verb checks what it will tell before it
    /// writes anything, so it is refused even when no one it tells takes mail now.
    ///
    /// # Errors
    ///
    /// [`Undelivered`] when `body` is past [`MAIL_LIMIT`].
    pub fn within_limit(body: &str) -> Result<(), Self> {
        crate::mail::within_limit(body).map_err(Self)
    }

    /// No agent the store knows by `reference`, its id or its live name, as the core's send
    /// refuses mail to one.
    #[must_use]
    pub fn unnamed(reference: &str) -> Self {
        Self(Sending::Unnamed(reference.to_owned()))
    }

    /// A request the edge refused, for `reason`, as the core's send refuses a body it can't take.
    #[must_use]
    pub const fn invalid(reason: String) -> Self {
        Self(Sending::Invalid(reason))
    }
}

/// A layer's routes' handle on the daemon's store: it reads, and writes only once
/// [`RouteCore::acting_for`] names the request's caller, so what a route writes is the caller's.
#[derive(Debug, Clone)]
pub struct RouteCore {
    handle: Handle,
    config: Arc<Path>,
}

/// A handle writing for a request's caller, as the caller guard found it: the human, or an agent
/// on a route the layer opens to agents, whose writes name it.
#[derive(Debug, Clone)]
pub struct ActingCore {
    handle: Handle,
    actor: LayerActor,
}

/// The handle of what a layer starts beside the daemon, which writes for the system and runs the
/// programs the human confirmed.
#[derive(Debug, Clone)]
pub struct WorkCore(Handle, Arc<Programs>, Arc<Plugins>, Arc<Presence>);

/// What a run of one of the human's programs printed, up to
/// [`bazhen_host_guard::OUTPUT_MAX`] bytes, and how it failed, if it did.
#[derive(Clone, PartialEq, Eq)]
pub struct Printed {
    pub stdout: String,
    /// In words that hold nothing the program printed.
    pub failure: Option<String>,
}

/// What a program prints is the human's: this shows only how long it is.
impl std::fmt::Debug for Printed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Printed")
            .field("stdout", &self.stdout.len())
            .field("failure", &self.failure)
            .finish()
    }
}

/// The daemon's store has closed, as it does when the daemon stops, or a read panicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the daemon's store isn't open")]
pub struct Unavailable;

/// Why [`LayerTx::label_launched`] labelled nothing.
#[derive(Debug, thiserror::Error)]
pub enum LabelError {
    #[error("no agent to label: only the write that launches an agent labels it")]
    NoLaunch,
    /// Past what an agent's labels may take, those its [`Launch`] gave among them, or `SQLite`'s, a
    /// key's among them for one the agent is already labelled with.
    #[error("the launched agent can't be labelled: {0}")]
    Refused(#[from] LabelRefused),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl Handle {
    async fn write<T, E>(
        &self,
        actor: LayerActor,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        let (owner, layer) = (self.owner, self.layer);
        let mailer = self.agents.get().cloned();
        self.store
            .run(move |store| {
                let queued = RefCell::new(Vec::new());
                let out = store.write(|w| {
                    job(&LayerTx {
                        gated: w.gated(owner),
                        writer: w,
                        owner,
                        layer,
                        actor,
                        launching: None,
                        harnesses: mailer.as_deref().map(Agents::harnesses),
                        queued: &queued,
                    })
                });
                // Handed here, on the writer's thread once it commits, so a caller that leaves
                // before the answer still has its mail sent: what committed is told.
                if let (Ok(_), Some(agents)) = (&out, &mailer) {
                    agents.hand(queued.into_inner());
                }
                out
            })
            .await
            .map_err(|_| Unavailable)
    }

    /// Named so as not to be `read`, which the decoder rule takes, given no closure, for a read of
    /// bytes: this decodes nothing.
    async fn reading<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        let (store, owner) = (self.store.clone(), self.owner);
        tokio::task::spawn_blocking(move || store.reader()?.gated(owner, job)?)
            .await
            .map_err(|_| Unavailable)
    }

    fn committed(&self) -> watch::Receiver<u64> {
        self.store.committed()
    }

    async fn launch<A, T, E>(
        &self,
        actor: LayerActor,
        launch: Launch,
        naming: impl FnOnce(&LayerTx<'_>, &str) -> Result<Naming<A>, E> + Send + 'static,
    ) -> Result<LaunchedNamed<T>, LaunchError<E>>
    where
        A: FnOnce(&LayerTx<'_>, &AgentId) -> Result<T, E>,
        T: Send + 'static,
        E: Send + 'static,
    {
        let key = &launch.idempotency_key;
        let kept_apart = ["once:", "deliver:", "by:", "send:"];
        if !is_key_length(key) || kept_apart.iter().any(|start| key.starts_with(start)) {
            let rule = LAYER_KEY_RULE.to_owned();
            return Err(LaunchError::Refused(Refused(AgentError::Invalid(rule))));
        }
        let by = match (&actor, launch.by) {
            (LayerActor::Agent(caller), Some(by)) if &by != caller => {
                let only =
                    format!("an agent's call launches only as that agent, {caller}, not {by}");
                return Err(LaunchError::Refused(Refused(AgentError::Invalid(only))));
            }
            (LayerActor::Agent(caller), _) => Some(caller.clone()),
            (_, by) => by,
        };
        let agents = Arc::clone(self.agents.get().ok_or(LaunchError::Unavailable)?);
        let req = LaunchAgentRequest {
            // An agent's key is its own: another agent giving the same one launches an agent of
            // its own, never answered with the first's.
            idempotency_key: match &by {
                Some(by) => format!("layer:{}:by:{by}:{}", self.layer, launch.idempotency_key),
                None => format!("layer:{}:{}", self.layer, launch.idempotency_key),
            },
            harness: launch.harness,
            cwd: launch.cwd,
            project: launch.project,
            cols: launch.cols,
            rows: launch.rows,
            name: launch.name,
            compact_window_tokens: launch.compact_window_tokens,
            model: launch.model,
            effort: launch.effort,
            permission_mode: launch.permission_mode,
            session: launch.session,
            instructions: None,
            launcher: launch.launcher,
            launcher_digest: launch.launcher_digest,
            remote: None,
        };
        let (owner, layer) = (self.owner, self.layer);
        let given = Given {
            prompt: launch.prompt,
            labels: launch.labels,
            by_person: matches!(actor, LayerActor::User) && by.is_none(),
            worktree: launch.worktree,
        };
        let mailer = Arc::clone(&agents);
        let naming = move |w: &bazhen_store::Writer<'_>, project: &str| {
            let queued = RefCell::new(Vec::new());
            let tx = LayerTx {
                gated: w.gated(owner),
                writer: w,
                owner,
                layer,
                actor: actor.clone(),
                launching: None,
                harnesses: Some(mailer.harnesses()),
                queued: &queued,
            };
            let named = naming(&tx, project)?;
            let also = move |w: &bazhen_store::Writer<'_>, agent: &AgentId| {
                let tx = LayerTx {
                    gated: w.gated(owner),
                    writer: w,
                    owner,
                    layer,
                    actor,
                    launching: Some(agent),
                    harnesses: Some(mailer.harnesses()),
                    queued: &queued,
                };
                let out = (named.also)(&tx, agent)?;
                Ok((out, queued.into_inner()))
            };
            Ok(Naming {
                name: named.name,
                worktree: named.worktree,
                also,
            })
        };
        // Handed in the launch's own task, which runs on when its caller leaves, as a write's
        // mail is: what committed is told.
        let launched = agents
            .completing(move |agents| async move {
                let launched = agents.launch_given(&req, given, by.as_ref(), naming).await;
                Ok(launched.map(|launched| LaunchedNamed {
                    answer: launched.answer,
                    wrote: launched.wrote.map(|(out, queued)| {
                        agents.hand(queued);
                        out
                    }),
                    folder: launched.said,
                }))
            })
            .await;
        match launched {
            Ok(Ok(launched)) => Ok(launched),
            Ok(Err(Refusal::Also(err))) => Err(LaunchError::Also(err)),
            Ok(Err(Refusal::Agent(err))) | Err(err) => Err(LaunchError::Refused(Refused(err))),
        }
    }
}

impl RouteCore {
    pub(crate) const fn new(
        store: Writer,
        owner: Owner,
        layer: &'static str,
        agents: Launcher,
        config: Arc<Path>,
    ) -> Self {
        Self {
            handle: Handle {
                store,
                owner,
                layer,
                agents,
            },
            config,
        }
    }

    /// The daemon's config folder, where a layer reads its own configuration, as the layer's
    /// [`Layer::told`] and [`Layer::mail`] are given it.
    #[must_use]
    pub fn config(&self) -> &Path {
        &self.config
    }

    /// The folder each agent may use beyond its own, which a layer makes others in; none on a daemon
    /// that runs no agents.
    #[must_use]
    pub fn folders(&self) -> Folders {
        let agents = self.handle.agents.get();
        agents.map_or_else(Folders::default, |agents| agents.folders().clone())
    }

    /// What agents on each harness run without asking, as its adapter gives it; none on a daemon that
    /// runs no agents.
    #[must_use]
    pub fn verbs(&self) -> Vec<HarnessVerbs> {
        let agents = self.handle.agents.get();
        let harnesses = agents.map(|agents| agents.harnesses());
        let on = |harness| {
            let adapter = harnesses?.get(harness)?;
            Some(HarnessVerbs {
                harness,
                opening: adapter.opening(),
                verbs: adapter.verbs(),
            })
        };
        HarnessId::ALL.into_iter().filter_map(on).collect()
    }

    /// A handle writing for `caller`, the request's as the caller guard found it: the human, or an
    /// agent, which the guard lets through only to a route its layer opens to agents
    /// ([`Layer::agent_open`]).
    #[must_use]
    pub fn acting_for(&self, caller: &Caller) -> ActingCore {
        ActingCore {
            handle: self.handle.clone(),
            actor: caller
                .agent()
                .map_or(LayerActor::User, |agent| LayerActor::Agent(agent.clone())),
        }
    }

    /// The folder `asked` names, as a launch would start an agent in it: a leading `~` is the
    /// daemon user's home, and anything else must be a full path to a directory that is there.
    ///
    /// # Errors
    ///
    /// [`LaunchError::Refused`], as a launch refuses the folder, or [`LaunchError::Unavailable`].
    pub async fn folder(&self, asked: String) -> Result<String, LaunchError<Infallible>> {
        let agents = Arc::clone(self.handle.agents.get().ok_or(LaunchError::Unavailable)?);
        self.blocking(move || agents.folder(&asked))
            .await
            .map_err(|_| LaunchError::Unavailable)?
            .map_err(|err| LaunchError::Refused(Refused(err)))
    }

    /// Whether `at` belongs to the project in `folder`: it is in that folder, or in a git worktree of
    /// a repository that is, or that the folder is in. One no agent could start in belongs to none.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] on a daemon that runs no agents.
    pub async fn belongs(&self, at: &str, folder: &str) -> Result<bool, Unavailable> {
        let agents = Arc::clone(self.handle.agents.get().ok_or(Unavailable)?);
        match self.folder(at.to_owned()).await {
            Ok(at) => Ok(agents.worktrees().belongs(&at, folder).await),
            Err(LaunchError::Refused(_)) => Ok(false),
            Err(LaunchError::Unavailable) => Err(Unavailable),
            Err(LaunchError::Also(never)) => match never {},
        }
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.handle.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.handle.committed()
    }

    /// What `job` answers, run off the routes' threads and the store's: what may read files, as a
    /// layer's configuration in force now, which a route takes before its write, as the core
    /// takes an agent's mail wording.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]: the job didn't finish, as when the daemon stops.
    pub async fn blocking<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Unavailable> {
        tokio::task::spawn_blocking(job)
            .await
            .map_err(|_| Unavailable)
    }
}

impl ActingCore {
    /// Runs `job` in one write transaction on the writer's thread, committed only when it answers
    /// `Ok`. What it appends came from the caller.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered.
    pub async fn write<T, E>(
        &self,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        self.handle.write(self.actor.clone(), job).await
    }

    /// Runs `job` as [`ActingCore::write`] does, once per the layer's idempotency `key`: a repeat
    /// of the same `request`, the request's JSON text, is answered what the first was without
    /// running `job`, and the same key for another request is refused.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or [`OnceError`] as `E`.
    pub async fn once<R, E>(
        &self,
        key: &str,
        request: &str,
        job: impl FnOnce(&LayerTx<'_>) -> Result<R, E> + Send + 'static,
    ) -> Result<Result<R, E>, Unavailable>
    where
        R: Serialize + DeserializeOwned + Send + 'static,
        E: From<OnceError> + From<rusqlite::Error> + Send + 'static,
    {
        let (key, request) = (key.to_owned(), request.to_owned());
        self.write(move |tx| {
            if let Some(prior) = tx.replay(&key, &request)? {
                return Ok(prior);
            }
            let response = job(tx)?;
            tx.answered(&key, &request, &response)?;
            Ok(response)
        })
        .await
    }

    /// Launches an agent with `launch`'s prompt, as the human's launch does, and runs `also` in
    /// the transaction that records it, its writes the caller's: a refusal of either records
    /// nothing. Its answer is the launch's, and what `also` answered, none for a repeat of the
    /// key, which answers what the first launch did without running `also` again.
    ///
    /// # Errors
    ///
    /// [`LaunchError`].
    pub async fn launch<T, E>(
        &self,
        launch: Launch,
        also: impl FnOnce(&LayerTx<'_>, &AgentId) -> Result<T, E> + Send + 'static,
    ) -> Result<(LaunchAgentResponse, Option<T>), LaunchError<E>>
    where
        T: Send + 'static,
        E: Send + 'static,
    {
        let launched = self.launch_named(launch, unnamed(also)).await?;
        Ok((launched.answer, launched.wrote))
    }

    /// Launches an agent as [`ActingCore::launch`] does, named in the write that records it, so
    /// its name can come from something that write makes. `naming` runs first there, told the
    /// project the agent is in, empty for none. A refusal before that write commits leaves nothing
    /// either wrote; an agent that fails to start after it, refused too, leaves all of it.
    ///
    /// # Errors
    ///
    /// [`LaunchError`].
    pub async fn launch_named<A, T, E>(
        &self,
        launch: Launch,
        naming: impl FnOnce(&LayerTx<'_>, &str) -> Result<Naming<A>, E> + Send + 'static,
    ) -> Result<LaunchedNamed<T>, LaunchError<E>>
    where
        A: FnOnce(&LayerTx<'_>, &AgentId) -> Result<T, E>,
        T: Send + 'static,
        E: Send + 'static,
    {
        self.handle.launch(self.actor.clone(), launch, naming).await
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.handle.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.handle.committed()
    }
}

impl WorkCore {
    pub(crate) fn new(
        store: Writer,
        owner: Owner,
        layer: &'static str,
        agents: Launcher,
        programs: Arc<Programs>,
    ) -> Self {
        Self(
            Handle {
                store,
                owner,
                layer,
                agents,
            },
            programs,
            Arc::default(),
            Arc::default(),
        )
    }

    /// The same, running the human's `plugins`.
    pub(crate) fn with_plugins(mut self, plugins: Arc<Plugins>) -> Self {
        self.2 = plugins;
        self
    }

    /// The same, told by `presence` which pages are in sight.
    pub(crate) fn with_presence(mut self, presence: Arc<Presence>) -> Self {
        self.3 = presence;
        self
    }

    /// Whether some page of the web app is in sight at `now`.
    #[must_use]
    pub fn seen(&self, now: tokio::time::Instant) -> bool {
        self.3.seen(now)
    }

    /// The turn to run the program `name`, once a run of it under way has ended.
    pub async fn program_turn(&self, name: &'static str) -> Turn {
        self.1.next_turn(name).await
    }

    /// Opens a notice that what the program `name` is run for wasn't done, as it last ended as `how`
    /// says, unless the human has one of its failures open already.
    ///
    /// # Errors
    ///
    /// Why none was opened.
    pub async fn program_failed(&self, name: &'static str, how: String) -> Result<(), HookError> {
        let opened = self.0.store.run(move |s| s.program_failed(name, &how));
        opened.await??;
        Ok(())
    }

    /// Runs the program the human confirmed as `name` once, with `words` on its stdin, after any
    /// run of it under way; none where no program is confirmed by that name. Dropping what this
    /// answers ends the run.
    pub async fn run_program(&self, name: &'static str, words: &str) -> Option<Printed> {
        let turn = self.program_turn(name).await;
        self.run_program_in_turn(name, words, turn).await
    }

    /// The same, for who holds its `turn`.
    pub async fn run_program_in_turn(
        &self,
        name: &'static str,
        words: &str,
        turn: Turn,
    ) -> Option<Printed> {
        let ran = self.1.run_in_turn(&self.0.store, name, words, turn);
        match ran.await {
            Ok(ended) => Some(Printed {
                failure: failure(&ended),
                stdout: ended.stdout,
            }),
            Err(ProgramError::NotConfirmed(_)) => None,
            Err(err) => Some(Printed {
                stdout: String::new(),
                failure: Some(err.to_string()),
            }),
        }
    }

    /// Runs `part` of the plugin the human confirmed as `name` once, with `words` on its stdin, after
    /// any run of the same part under way, and keeps the first `kept` bytes of what it prints; none
    /// where no plugin is confirmed by that name, or the one that is has no such part. Another part of
    /// it, and any other plugin, may run meanwhile. Dropping what this answers ends the run.
    pub async fn run_plugin(
        &self,
        name: &str,
        part: &'static str,
        words: &str,
        kept: usize,
    ) -> Option<Printed> {
        let turn = self.plugin_turn(name, part).await;
        self.run_plugin_in_turn(name, part, words, kept, turn).await
    }

    /// The turn to run `part` of the plugin `name`, once a run of it under way has ended.
    pub async fn plugin_turn(&self, name: &str, part: &'static str) -> Turn {
        self.2.next_turn(name, part).await
    }

    /// The same as [`Self::run_plugin`], for who holds the `turn` of that part.
    pub async fn run_plugin_in_turn(
        &self,
        name: &str,
        part: &'static str,
        words: &str,
        kept: usize,
        turn: Turn,
    ) -> Option<Printed> {
        let (store, words) = (&self.0.store, words.as_bytes());
        let ran = self.2.run_in_turn(store, name, part, words, kept, turn);
        match ran.await {
            Ok(ended) => Some(Printed {
                failure: failure(&ended),
                stdout: ended.stdout,
            }),
            Err(PluginError::NotConfirmed(_) | PluginError::NoPart { .. }) => None,
            Err(err) => Some(Printed {
                stdout: String::new(),
                failure: Some(err.to_string()),
            }),
        }
    }

    /// Opens a notice that the plugin `name` fails, as [`Self::program_failed`] does of a program.
    ///
    /// # Errors
    ///
    /// Why none was opened.
    pub async fn plugin_failed(&self, name: String, how: String) -> Result<(), HookError> {
        let opened = self.0.store.run(move |s| s.plugin_failed(&name, &how));
        opened.await??;
        Ok(())
    }

    /// By name, each plugin that is confirmed, runs and has `part`, as it is confirmed now.
    ///
    /// # Errors
    ///
    /// Why the store wasn't read.
    pub async fn confirmed_plugins(
        &self,
        part: &'static str,
    ) -> Result<Vec<ConfirmedPart>, HookError> {
        Ok(self.2.with_part(&self.0.store, part).await?)
    }

    /// Runs `job` in one write transaction on the writer's thread, committed only when it answers
    /// `Ok`. What it appends came from the system.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered.
    pub async fn write<T, E>(
        &self,
        job: impl FnOnce(&LayerTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<Result<T, E>, Unavailable>
    where
        T: Send + 'static,
        E: From<rusqlite::Error> + Send + 'static,
    {
        self.0.write(LayerActor::System, job).await
    }

    /// Launches an agent with `launch`'s prompt, as the human's launch does, and runs `also` in
    /// the transaction that records it, its writes the system's: a refusal of either records
    /// nothing. Its answer is the launch's, and what `also` answered, none for a repeat of the
    /// key, which answers what the first launch did without running `also` again.
    ///
    /// It takes [`Launch::by`] as given, so never launch for a route's caller through it: an
    /// agent's call launches through [`ActingCore::launch`], which launches only as that agent.
    ///
    /// # Errors
    ///
    /// [`LaunchError`].
    pub async fn launch<T, E>(
        &self,
        launch: Launch,
        also: impl FnOnce(&LayerTx<'_>, &AgentId) -> Result<T, E> + Send + 'static,
    ) -> Result<(LaunchAgentResponse, Option<T>), LaunchError<E>>
    where
        T: Send + 'static,
        E: Send + 'static,
    {
        let launched = self
            .0
            .launch(LayerActor::System, launch, unnamed(also))
            .await?;
        Ok((launched.answer, launched.wrote))
    }

    /// Runs `job` on a read-only connection of its own, off the async threads.
    ///
    /// # Errors
    ///
    /// [`Unavailable`]; otherwise what `job` answered, or `SQLite`'s opening the connection.
    pub async fn read<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<rusqlite::Result<T>, Unavailable> {
        self.0.reading(job).await
    }

    /// The id of the newest event committed, changing as each commit adds one.
    #[must_use]
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.0.committed()
    }
}

/// A layer's write transaction at the daemon's start, which only the core makes and only a
/// layer's hook at start ([`Layer::at_start`]) is given: a [`LayerTx`], and what a layer may do
/// only once, before the daemon takes any command.
#[derive(Debug)]
pub struct StartTx<'t, 'a>(&'t LayerTx<'a>);

impl StartTx<'_, '_> {
    /// Files the notes agents wrote before the layer filed each with the core, from the layer's
    /// own record of them, each at the time it kept. It passes over a note on an event that is
    /// there and isn't one of the layer's types, one whose event has a note already, one whose
    /// agent the store no longer has, and one about something that isn't an id. Answers how many
    /// it filed.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused, filing none, for a note on an event after the store's latest;
    /// `SQLite`'s.
    pub fn file_earlier_notes(&self, notes: &[EarlierNote]) -> Result<usize, AppendError> {
        self.0.writer.file_earlier_notes(self.0.owner, notes)
    }
}

impl<'a> Deref for StartTx<'_, 'a> {
    type Target = LayerTx<'a>;

    fn deref(&self) -> &LayerTx<'a> {
        self.0
    }
}

/// A layer's write transaction: its own SQL, and the core's typed reads.
#[derive(Debug)]
pub struct LayerTx<'a> {
    gated: Gated<'a>,
    writer: &'a bazhen_store::Writer<'a>,
    owner: Owner,
    layer: &'static str,
    actor: LayerActor,
    /// The agent this transaction has recorded the launch of, if it has.
    launching: Option<&'a AgentId>,
    /// The harnesses the daemon's agents run, none on a daemon that runs no terminals or before
    /// it runs them.
    harnesses: Option<&'a Harnesses>,
    /// The mail this transaction queued, handed over once it commits and dropped if it doesn't.
    queued: &'a RefCell<Vec<Queued>>,
}

impl LayerTx<'_> {
    /// Appends `event`, of a type the layer appends, in this transaction, from the human, the
    /// system or the agent its handle writes for, answering its id and the time it records, for
    /// the layer's rows to keep: what the layer shows of it can't read the event back, which the
    /// store may retire. Once it commits, the event stream sends it, its payload cut to the keys
    /// its type streams.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a type the layer doesn't append.
    pub fn append(&self, event: &LayerEvent) -> Result<Recorded, AppendError> {
        self.writer.append_layer(self.owner, &self.actor, event)
    }

    /// Labels the agent this transaction launches with each of `labels`, beside those its
    /// [`Launch`] gave and by the same rule for what a label holds. No other transaction labels an
    /// agent, so its labels never change once its launch commits. Refused, it writes none of them.
    ///
    /// # Errors
    ///
    /// [`LabelError`]: a transaction that launches no agent or hasn't recorded it yet, more than
    /// an agent's labels may take, or a key the agent is already labelled with.
    pub fn label_launched(
        &self,
        labels: &BTreeMap<LabelWord, LabelWord>,
    ) -> Result<(), LabelError> {
        let agent = self.launching.ok_or(LabelError::NoLaunch)?;
        self.writer
            .undoable(|w| w.label_launched(agent.as_str(), labels))??;
        Ok(())
    }

    /// Opens an item for the human of `kind`, one of the layer's kinds, about `agent`, in this
    /// transaction; answers its id. It says `summary` on one line, cut short as the core's items
    /// are, and offers the kind's actions.
    ///
    /// The human and agents reading items see `summary`, so it is in Bazhen's own words: never
    /// words a person typed, nor a caller's. A title it names is quoted as
    /// [`bazhen_protocol::text::literal`] writes one.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a kind the layer doesn't raise, or a summary with nothing
    /// printable.
    pub fn raise(
        &self,
        kind: &str,
        agent: &AgentId,
        summary: &str,
    ) -> Result<AttentionId, AppendError> {
        self.raise_saying(kind, agent, &printable(summary), Vec::new())
    }

    /// Opens an item as [`Self::raise`] does, but in the lines of `asked`, a question in `agent`'s
    /// own words, with the answers it offers in `asks`, each of them [`printable`]. Only for a kind
    /// that is shown as a question everywhere: in any other, a line of a caller's could pass for one
    /// of Bazhen's.
    ///
    /// # Errors
    ///
    /// As [`Self::raise`]'s.
    pub fn raise_asked(
        &self,
        kind: &str,
        agent: &AgentId,
        asked: &str,
        asks: Vec<AskedQuestion>,
    ) -> Result<AttentionId, AppendError> {
        self.raise_saying(kind, agent, &printable_lines(asked), asks)
    }

    /// Opens an item that says `summary`, which is printable.
    fn raise_saying(
        &self,
        kind: &str,
        agent: &AgentId,
        summary: &str,
        asks: Vec<AskedQuestion>,
    ) -> Result<AttentionId, AppendError> {
        if summary.is_empty() {
            return Err(AppendError::Refused {
                event: "attention.opened",
                reason: "the summary has nothing printable".to_owned(),
            });
        }
        self.writer
            .raise_layer_attention(self.owner, &self.actor, kind, agent, summary, asks)
    }

    /// Files `text` as a note `agent` wrote about `about`, an id of the layer's, in this
    /// transaction, with `noted`, the id of the event the layer appended for it, at that event's
    /// time. `agent`'s headline is its latest note, cut to one line of a list.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for an event that isn't one of the layer's types or has a note
    /// already, an agent the store doesn't have, or an `about` that isn't an id.
    pub fn note_agent(
        &self,
        noted: u64,
        agent: &AgentId,
        about: &str,
        text: &str,
    ) -> Result<(), AppendError> {
        self.writer
            .note_agent(self.owner, noted, agent, about, text)
    }

    /// The answer first given to the layer's idempotency `key`, if it was given for `request`,
    /// for a request whose answer comes after work it does outside the transaction. A layer's keys
    /// are its own: no other layer's, none of its launches' and none of the core's meet them.
    ///
    /// But a layer that adopts a core table took over the routes that wrote it, and the keys
    /// their callers gave the core: a key it hasn't answered is answered as the core first
    /// answered it, so a repeat of a request the core took before the layer was there is
    /// answered as it was, and runs nothing twice. No key the core took starts as a layer's
    /// do, so one that does is never read this way: it would be another layer's, or a launch's.
    ///
    /// # Errors
    ///
    /// [`OnceError::Conflict`] when the key was first used for another request.
    pub fn replay<R: DeserializeOwned>(
        &self,
        key: &str,
        request: &str,
    ) -> Result<Option<R>, OnceError> {
        match self.writer.replay(&self.keyed(key), request)? {
            None if self.owner.adopts() && !key.starts_with(LAYER_KEY_PREFIX) => {
                self.writer.replay(key, request)
            }
            answered => Ok(answered),
        }
    }

    /// Records `response` as the answer to the layer's idempotency `key` for `request`, in this
    /// transaction, for [`LayerTx::replay`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or `serde_json`'s writing the answer.
    pub fn answered<R: Serialize>(
        &self,
        key: &str,
        request: &str,
        response: &R,
    ) -> Result<(), OnceError> {
        self.writer.answered(&self.keyed(key), request, response)
    }

    /// The layer's `key` as the store keeps it, under the layer's name, which holds no `:`, apart
    /// from the keys of the layer's launches and its mail.
    fn keyed(&self, key: &str) -> String {
        format!("layer:{}:once:{key}", self.layer)
    }

    /// The key of the layer's mail as the store keeps it, apart from its other keys.
    fn delivered(&self, key: &str) -> String {
        format!("layer:{}:deliver:{key}", self.layer)
    }

    /// The key of a sender's mail the layer sends as the store keeps it, apart from its other keys.
    fn sent(&self, key: &str) -> String {
        format!("layer:{}:send:{key}", self.layer)
    }

    /// Queues `text` for `agent` in this transaction, as Bazhen's mail, once for the layer's
    /// idempotency `key`: a repeat of the key queues nothing and answers what the first did. Once
    /// the transaction commits, the mail goes to the agent as the core's does; if it rolls back,
    /// none goes.
    ///
    /// `text` is in Bazhen's own words: never words a person typed, nor a caller's. A title it
    /// names is quoted as [`bazhen_protocol::text::literal`] writes one.
    ///
    /// # Errors
    ///
    /// [`Undelivered`]: refused for mail past the mailbox's limit, an agent that takes none now
    /// or is gone, a key first used for another request, or a daemon that runs no agents.
    pub fn deliver(
        &self,
        agent: &AgentId,
        key: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_under(
            self.writer,
            harnesses,
            agent,
            &self.delivered(key),
            text,
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// Queues the own `words` of whoever this transaction acts for to `agent`, in it, once for
    /// the layer's idempotency `key`, as that sender's message: from the agent whose call it is,
    /// never another, or from the human. The agent reads `text`, under the sender's name, and
    /// `text` carries nothing of the sender's but `words`: it is only the layer's own wording
    /// around them. The message keeps `words` as they were written, which is what the human sees.
    /// A repeat of the key answers what the first did. Once the transaction commits, the mail
    /// goes to the agent as the core's does; if it rolls back, none goes.
    ///
    /// # Errors
    ///
    /// [`Undelivered`]: refused for the system, which has no words of its own to send (Bazhen's
    /// go through [`LayerTx::deliver`]); for a sender that isn't open, or that sends to itself;
    /// for words that aren't a message's body by the edge's rule, an agent that takes no mail now
    /// or is gone, a key first used for another request, or a daemon that runs no agents.
    pub fn send(
        &self,
        agent: &AgentId,
        key: &str,
        words: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let from = match &self.actor {
            LayerActor::Agent(caller) => Some(caller),
            LayerActor::User => None,
            LayerActor::System => {
                let none = "the system sends no one's words: Bazhen's own go as delivered mail";
                return Err(Undelivered(Sending::Invalid(none.to_owned())));
            }
        };
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_as(
            self.writer,
            harnesses,
            from,
            agent,
            &self.sent(key),
            Framed {
                text,
                words,
                answers: None,
            },
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// Queues the human's own `words` to the agent that raised the open item `id`, of one of the
    /// layer's kinds, as [`LayerTx::send`] does, as what answers that item. The item stays open:
    /// [`LayerTx::close_answered`] closes it.
    ///
    /// # Errors
    ///
    /// As [`LayerTx::send`]'s; refused too for anyone but the human, whose items these are, and for
    /// an item that isn't open or isn't of the layer's kinds.
    pub fn send_answering(
        &self,
        id: &AttentionId,
        key: &str,
        words: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let refused = |why: String| Undelivered(Sending::Invalid(why));
        if self.actor != LayerActor::User {
            return Err(refused("only the human answers an item".to_owned()));
        }
        let item = (self.writer.reads().attention_item(id.as_str()))
            .map_err(|err| Undelivered(Sending::from(err)))?;
        let raises = |item: &AttentionItem| item.open && self.owner.raises(&item.kind);
        let Some(item) = item.filter(raises) else {
            return Err(refused(format!("no open item {id} of the layer's")));
        };
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_as(
            self.writer,
            harnesses,
            None,
            &item.agent,
            &self.sent(key),
            Framed {
                text,
                words,
                answers: Some(id),
            },
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// A new id of kind `K` for an entity the layer makes, minted now as the core mints its own.
    ///
    /// # Errors
    ///
    /// [`AppendError::NoId`] when the kernel gives no random bytes.
    pub fn mint<K: bazhen_protocol::ids::Kind>(
        &self,
    ) -> Result<bazhen_protocol::ids::Id<K>, AppendError> {
        self.writer.mint()
    }

    /// Withdraws the open item `id`, of one of the layer's kinds, in this transaction: it no
    /// longer needs the human, and closes as stale.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for an item of a core kind or another layer's, or one not open.
    pub fn withdraw(&self, id: &AttentionId) -> Result<u64, AppendError> {
        self.writer
            .close_layer_attention(self.owner, &self.actor, id)
    }

    /// Closes the open item `id`, of one of the layer's kinds, in this transaction, as answered;
    /// answers its event's id. Only in a call of the human's: no agent and no work of the system's
    /// answers for them.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for any other caller, an item that isn't open, or one that isn't of
    /// the layer's kinds.
    pub fn close_answered(&self, id: &AttentionId) -> Result<u64, AppendError> {
        self.writer
            .close_layer_attention_replied(self.owner, &self.actor, id)
    }
}

impl<'a> Deref for LayerTx<'a> {
    type Target = Gated<'a>;

    fn deref(&self) -> &Gated<'a> {
        &self.gated
    }
}

/// A kind of wait a layer serves: a wait whose condition's `on` names it is judged by `judge`, on
/// each commit while it is open.
#[derive(Debug, Clone, Copy)]
pub struct WaitKindSpec {
    /// The kind's name, a condition's `on`: lowercase letters, digits, `_` and `.`.
    pub on: &'static str,
    /// Where a wait stands, from what the call shows. It runs on a reader of its own, off the
    /// async threads, once a commit for each open wait of its kind, so it reads little.
    pub judge: fn(&WaitCall<'_>) -> Result<LayerJudged, WaitRefused>,
}

/// What a layer's judge sees of a wait: the fields its condition holds, who waits, and reads of
/// the core's typed rows and the layer's own tables.
pub struct WaitCall<'a> {
    /// The condition's fields besides `on`, which the layer reads as its own type.
    pub fields: &'a serde_json::Map<String, serde_json::Value>,
    /// The agent waiting, or none for the human.
    pub caller: Option<&'a AgentId>,
    /// Whether the caller waited on this condition before, and the daemon answered.
    pub resumed: bool,
    /// Whether this is the wait's first judgement.
    pub first: bool,
    /// The layer's tables, and the core's typed reads through [`Gated::reads`].
    pub store: &'a Gated<'a>,
}

/// The condition's fields may hold what a human wrote: by how many there are alone.
impl fmt::Debug for WaitCall<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WaitCall")
            .field("fields", &self.fields.len())
            .field("caller", &self.caller)
            .field("resumed", &self.resumed)
            .field("first", &self.first)
            .finish_non_exhaustive()
    }
}

/// Where a layer's wait stands. The waiting caller is told the verdict and `said`, after the
/// subject's id or else the kind: text fixed in the layer and an id. A person's words only ever
/// come as the subject's name, quoted as one value, so they can't say how the wait stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerJudged {
    pub verdict: LayerVerdict,
    pub said: &'static str,
    /// The id of what the wait is on, if it says it: an id as the daemon's are, or the wait fails.
    pub subject: Option<String>,
    /// What the subject is named, said quoted before its id; none for no name, or no subject.
    pub named: Option<String>,
}

/// A layer's wait's verdict: met and can't be, which answer it, or not yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerVerdict {
    Met,
    Never,
    Pending,
}

/// Why a layer won't judge a wait, said in text fixed in the layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitRefused {
    /// Its fields aren't the kind's: 400.
    Invalid(&'static str),
    /// The caller may not wait on it: 403.
    Forbidden(&'static str),
    /// What it waits on doesn't exist: 404 at a first judgement not resumed, after which the wait
    /// can never be met.
    Unknown(&'static str),
    /// Its reads failed: the wait fails, as one whose reads of the core's rows fail does.
    Failed(&'static str),
}

/// How many layers' judgements run at once, each on a blocking thread: a slow judge holds up the
/// layers' other waits alone, and leaves the rest of the blocking pool to the core's. A judge that
/// never returns holds its turn for good, so the lane is a turn narrower from then on; the
/// slow-judge warning names its kind once it has run past `SLOW_JUDGE`.
pub(crate) const LAYER_JUDGES: usize = 4;

/// The kinds of wait the layers serve, each with the layer's owner, which its judge reads under;
/// the lane their judgements take turns on; the readers the judgements read through; and the kinds
/// a judge was logged slow for, each once.
#[derive(Debug, Clone)]
pub(crate) struct WaitKinds {
    kinds: Arc<[(WaitKindSpec, Owner)]>,
    lane: Arc<tokio::sync::Semaphore>,
    readers: Arc<std::sync::Mutex<Vec<bazhen_store::Reader>>>,
    slow: Arc<std::sync::Mutex<std::collections::HashSet<&'static str>>>,
    /// How many readers the judgements have opened.
    #[cfg(test)]
    pub(crate) opened: Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for WaitKinds {
    fn default() -> Self {
        Self {
            kinds: Arc::new([]),
            lane: Arc::new(tokio::sync::Semaphore::new(LAYER_JUDGES)),
            readers: Arc::default(),
            slow: Arc::default(),
            #[cfg(test)]
            opened: Arc::default(),
        }
    }
}

impl WaitKinds {
    /// A turn on the layers' lane, held while one judgement runs.
    pub(crate) async fn turn(&self) -> Option<tokio::sync::OwnedSemaphorePermit> {
        Arc::clone(&self.lane).acquire_owned().await.ok()
    }

    /// A reader for one judgement: one an earlier judgement gave back, else one of `store`'s
    /// opened for it. Each open wait on a layer's kind is judged once a commit, so a reader opened
    /// for each would be opened that many times a commit; kept, as many are opened as judgements
    /// run at once on the lane. A reader kept reads each commit as it lands, from the file it
    /// opened, which [`Writer::reader`] let open as the store's.
    ///
    /// # Errors
    ///
    /// [`Writer::reader`]'s.
    pub(crate) fn reader(&self, store: &Writer) -> rusqlite::Result<bazhen_store::Reader> {
        let kept = self
            .readers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop();
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let opened = store.reader();
        #[cfg(test)]
        if opened.is_ok() {
            self.opened
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        opened
    }

    /// Gives back `reader`, which a judgement read through without failing, for the next.
    pub(crate) fn give_back(&self, reader: bazhen_store::Reader) {
        let mut readers = self
            .readers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if readers.len() < LAYER_JUDGES {
            readers.push(reader);
        }
    }

    /// The kind named `on`, if a layer serves it.
    pub(crate) fn kind(&self, on: &str) -> Option<(WaitKindSpec, Owner)> {
        self.kinds.iter().find(|(spec, _)| spec.on == on).copied()
    }

    /// Notes that a judgement of `on` has run past
    /// [`SLOW_JUDGE`](crate::waits::condition::SLOW_JUDGE), logging the kind the first time.
    pub(crate) fn slow(&self, on: &'static str) {
        let first = self
            .slow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(on);
        if first {
            tracing::warn!(
                "bazhen: layer wait {on}'s judge has run past {} ms; it runs once a commit for \
                 each open wait on {on}",
                crate::waits::condition::SLOW_JUDGE.as_millis()
            );
        }
    }
}

/// The kinds of wait `layers` serve.
///
/// # Errors
///
/// A line naming the first kind named as no kind may be, as a core wait is or as an earlier
/// layer's is, or a layer the store didn't open with.
pub(crate) fn wait_kinds(store: &Writer, layers: &[Layer]) -> Result<WaitKinds, String> {
    let mut kinds: Vec<(WaitKindSpec, Owner)> = Vec::new();
    for (layer, owner) in owners(store, layers)? {
        for spec in layer.waits {
            if !is_wait_kind(spec.on) || CORE_WAITS.contains(&spec.on) {
                return Err(format!(
                    "layer {} serves a wait on {:?}, a core wait's kind or no kind's name",
                    layer.name, spec.on
                ));
            }
            if kinds.iter().any(|(kind, _)| kind.on == spec.on) {
                return Err(format!(
                    "layer {} serves a wait on {}, which an earlier layer serves",
                    layer.name, spec.on
                ));
            }
            kinds.push((*spec, owner));
        }
    }
    Ok(WaitKinds {
        kinds: kinds.into(),
        ..WaitKinds::default()
    })
}

/// Each of `layers`, with what it owns in the store.
///
/// # Errors
///
/// A line naming a layer the store didn't open with, which owns nothing there.
fn owners<'l>(store: &Writer, layers: &'l [Layer]) -> Result<Vec<(&'l Layer, Owner)>, String> {
    layers
        .iter()
        .map(|layer| match store.owner(layer.name) {
            Some(owner) => Ok((layer, owner)),
            None => Err(format!(
                "layer {} isn't one its store opened with",
                layer.name
            )),
        })
        .collect()
}

/// What axum said as it refused to merge routes, when it said it in a string.
fn said(refusal: &(dyn Any + Send)) -> &str {
    refusal
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| refusal.downcast_ref::<&str>().copied())
        .unwrap_or("routes that overlap")
}

/// Whether `routes` join both of the core's routers. axum panics at a path served twice; its
/// panic is caught here, said in the line it returns, so a layer's routes refuse the daemon's
/// start instead of ending it.
fn joining(store: &Writer, routes: &Routes) -> Result<(), String> {
    let shared = Shared::new("", Stop::default(), store.clone());
    let allow = crate::guard::allowlists(0, &[], &[]);
    let (socket, http) = (routes.clone(), routes.both.clone());
    catch_unwind(AssertUnwindSafe(move || {
        drop(socket_router_with(shared.clone(), socket));
        drop(http_router_with(&shared, allow, http));
    }))
    .map_err(|refusal| said(refusal.as_ref()).to_owned())
}

/// Each layer's routes, each layer given a handle of its own, joined, in `layers`' order.
///
/// # Errors
///
/// A line naming the first layer the store didn't open with, or whose routes take a path the core
/// or an earlier layer serves.
pub(crate) fn routes(
    store: &Writer,
    layers: &[Layer],
    agents: &Launcher,
    config: &Path,
) -> Result<(Routes, AgentOpen), String> {
    let mut all = Routes::default();
    let mut built = Vec::new();
    for (layer, owner) in owners(store, layers)? {
        let core = RouteCore::new(
            store.clone(),
            owner,
            layer.name,
            Arc::clone(agents),
            Arc::from(config),
        );
        let own = catch_unwind(AssertUnwindSafe(|| (layer.routes)(core))).map_err(|refusal| {
            format!(
                "layer {}'s routes can't be built: {}",
                layer.name,
                said(refusal.as_ref())
            )
        })?;
        joining(store, &own).map_err(|said| {
            format!(
                "layer {}'s routes clash with the core's: {said}",
                layer.name
            )
        })?;
        let joined = catch_unwind(AssertUnwindSafe(|| Routes {
            both: all.both.clone().merge(own.both.clone()),
            socket_only: all.socket_only.clone().merge(own.socket_only.clone()),
            paths: [all.paths.clone(), own.paths.clone()].concat(),
        }))
        .map_err(|refusal| said(refusal.as_ref()).to_owned())
        .and_then(|joined| joining(store, &joined).map(|()| joined))
        .map_err(|said| {
            format!(
                "layer {}'s routes clash with an earlier layer's: {said}",
                layer.name
            )
        })?;
        all = joined;
        built.push((layer, own));
    }
    let served = [crate::routes::core_paths(), all.paths.clone()].concat();
    let mut open = Vec::new();
    for (layer, own) in &built {
        open.extend(opened(layer, own, &served)?);
    }
    Ok((all, open.into()))
}

/// The routes of the layers an agent may call, each a method and a path pattern under `/v1` as
/// the caller guard matches one.
pub(crate) type AgentOpen = Arc<[(String, String)]>;

/// What of `own`, `layer`'s routes, it opens to agents, under `/v1`, given the path of every route
/// the daemon `served`.
///
/// # Errors
///
/// A line naming the first it doesn't route on its method, the first only the human may use, and
/// the first some of whose paths another route serves, which refuses an agent, unless the layer
/// opens that route to agents too.
fn opened(layer: &Layer, own: &Routes, served: &[String]) -> Result<Vec<(String, String)>, String> {
    if layer.agent_open.is_empty() {
        return Ok(Vec::new());
    }
    let probe = catch_unwind(AssertUnwindSafe(|| {
        own.both
            .clone()
            .merge(own.socket_only.clone())
            .route_layer(axum::middleware::from_fn(
                |_: axum::extract::Request, _: axum::middleware::Next| async {
                    axum::http::StatusCode::IM_A_TEAPOT
                },
            ))
            .method_not_allowed_fallback(|| async { axum::http::StatusCode::METHOD_NOT_ALLOWED })
    }))
    .ok();
    layer
        .agent_open
        .iter()
        .map(|&(method, path)| {
            let refused = |why: &str| {
                format!(
                    "layer {} opens {method} {path} to agents, {why}",
                    layer.name
                )
            };
            let segments: Option<Vec<(String, &str)>> = path
                .split('/')
                .map(|segment| match segment.strip_prefix('{') {
                    None => Some((segment.to_owned(), segment)),
                    Some(param) => param
                        .strip_suffix('}')
                        .filter(|name| !name.is_empty() && !name.starts_with('*'))
                        .map(|name| (format!(":{name}"), "x")),
                })
                .collect();
            let Some(segments) = segments.filter(|_| path.starts_with('/')) else {
                return Err(refused("a path the guard can't match"));
            };
            let (pattern, sample): (Vec<String>, Vec<&str>) = segments.into_iter().unzip();
            let (pattern, sample) = (format!("/v1{}", pattern.join("/")), sample.join("/"));
            if !probe
                .as_ref()
                .is_some_and(|probe| routed(probe, method, &sample))
            {
                return Err(refused("which it doesn't route"));
            }
            if crate::callers::HUMANS_ONLY
                .iter()
                .any(|(human, _)| crate::callers::matches(human, &format!("/v1{sample}")))
            {
                return Err(refused("which only the human may use"));
            }
            // A route the layer opens to agents itself takes them as meant: the guard then holds
            // each to the method and route it opens.
            let its_own = |route: &str| {
                layer
                    .agent_open
                    .iter()
                    .any(|(_, opened)| route.strip_prefix("/v1") == Some(*opened))
            };
            if let Some(route) = served
                .iter()
                .find(|route| lands_elsewhere(&pattern, route) && !its_own(route))
            {
                return Err(refused(&format!("where {route} serves some of its paths")));
            }
            Ok((method.to_owned(), pattern))
        })
        .collect()
}

/// Whether some path `pattern` admits, as the guard matches one, lands on `route` instead, as axum
/// routes a path: a segment it names where the pattern takes any, before any the pattern names
/// where it takes any, which axum prefers. A catch-all is taken last.
fn lands_elsewhere(pattern: &str, route: &str) -> bool {
    let pattern: Vec<&str> = pattern.split('/').collect();
    let mut steals = None;
    for (at, segment) in route.split('/').enumerate() {
        if segment.starts_with("{*") {
            return at < pattern.len() && steals == Some(true);
        }
        let Some(admitted) = pattern.get(at) else {
            return false;
        };
        match (admitted.starts_with(':'), segment.starts_with('{')) {
            (false, false) if admitted != &segment => return false,
            (true, false) => {
                steals.get_or_insert(true);
            }
            (false, true) => {
                steals.get_or_insert(false);
            }
            _ => {}
        }
    }
    route.split('/').count() == pattern.len() && steals == Some(true)
}

/// Whether `probe`, a layer's routes each answering a teapot past a method's refusal, routes
/// `method` on `path`. Its routes answer at once, so one poll answers.
fn routed(probe: &Router, method: &str, path: &str) -> bool {
    use std::future::Future as _;
    use tower::ServiceExt as _;
    let Ok(request) = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .body(axum::body::Body::empty())
    else {
        return false;
    };
    let answer = std::pin::pin!(probe.clone().oneshot(request))
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()));
    matches!(answer, std::task::Poll::Ready(Ok(response))
        if response.status() == axum::http::StatusCode::IM_A_TEAPOT)
}

/// What words what an agent is told at a launch that gives it no prompt, from the config folder
/// `config`, for the one of `layers` that gives it, if one does.
///
/// # Errors
///
/// A line naming the first two layers that both give it.
pub(crate) fn told(layers: &[Layer], config: &Path) -> Result<Option<Told>, String> {
    given_by_one(layers, "what an agent is told", |layer| layer.told)
        .map(|told| told.map(|told| told(config)))
}

/// What words one agent's message to another, from the config folder `config`, for the one of
/// `layers` that gives it, if one does.
///
/// # Errors
///
/// A line naming the first two layers that both give it.
pub(crate) fn mail(layers: &[Layer], config: &Path) -> Result<Option<WordMail>, String> {
    given_by_one(layers, "the mail's wording", |layer| layer.mail)
        .map(|word| word.map(|word| word(config)))
}

/// What an agent is reminded of, from the config folder `config`, for the one of `layers` that
/// gives it, if one does.
///
/// # Errors
///
/// A line naming the first two layers that both give it.
pub(crate) fn reminds(layers: &[Layer], config: &Path) -> Result<Option<Reminds>, String> {
    given_by_one(layers, "what an agent is reminded of", |layer| {
        layer.reminds
    })
    .map(|reminds| reminds.map(|reminds| reminds(config)))
}

/// The folders agents may use beyond their own, from `served`, the folder whose files the daemon
/// serves, for the one of `layers` that names them, if one does, with those left out that one of them
/// says so of by what is in the folder `config`. None on a system that isn't
/// `linkless`, which can't make one without following a link an agent put there
/// ([`bazhen_fs_trust::beneath_supported`]): its agents do their work without.
///
/// # Errors
///
/// A line naming the first two layers that both give it, or what is left out.
pub(crate) fn folders(
    layers: &[Layer],
    served: &Path,
    config: &Path,
    linkless: bool,
) -> Result<Folders, String> {
    let of = given_by_one(layers, "an agent's folder", |layer| layer.folder)?;
    let skips = given_by_one(layers, "which folders are left out", |layer| layer.skips)?;
    let skips = skips.map_or_else(Skips::default, |skips| skips(config));
    Ok(Folders(of.filter(|_| linkless).map(|of| FoldersOf {
        of,
        served: served.to_owned(),
        rules: Arc::new(|| Arc::new([])),
        skips,
    })))
}

/// What `given` reads from the one of `layers` that gives `what`, if one does.
fn given_by_one<T>(
    layers: &[Layer],
    what: &str,
    given: impl Fn(&Layer) -> Option<T>,
) -> Result<Option<T>, String> {
    let mut giving = layers.iter().filter(|layer| given(layer).is_some());
    match (giving.next(), giving.next()) {
        (Some(first), Some(second)) => Err(format!(
            "layers {} and {} both give {what}, which one layer gives",
            first.name, second.name
        )),
        (first, _) => Ok(first.and_then(given)),
    }
}

/// Starts each layer's work on `tracker`.
///
/// # Errors
///
/// As [`owners`], before any layer's work starts. The layers' handles launch on `ran`, the
/// daemon's agents, from here on, and on none when the daemon runs no terminals.
/// The layers' hooks on an agent's close, each with the owner its writes are checked as, and what
/// says whether its worktree's work is finished.
#[derive(Debug, Clone, Default)]
pub(crate) struct OnCloses(Arc<[OnClose]>, Option<(FinishedOf, Owner)>);

#[derive(Debug, Clone, Copy)]
struct OnClose {
    owner: Owner,
    layer: &'static str,
    run: CloseHook,
}

impl OnCloses {
    /// The hooks of `layers` that have one, in their order.
    ///
    /// # Errors
    ///
    /// A layer the store didn't open with, or a line naming the first two that both say whether a
    /// worktree's work is finished.
    pub(crate) fn of(store: &Writer, layers: &[Layer]) -> Result<Self, String> {
        given_by_one(layers, "whether a worktree's work is finished", |layer| {
            layer.finished
        })?;
        let owned = owners(store, layers)?;
        let finished = owned
            .iter()
            .find_map(|(layer, owner)| layer.finished.map(|of| (of, *owner)));
        let hooks = owned
            .into_iter()
            .filter_map(|(layer, owner)| {
                layer.on_close.map(|run| OnClose {
                    owner,
                    layer: layer.name,
                    run,
                })
            })
            .collect();
        Ok(Self(hooks, finished))
    }

    /// Whether the work the worktree `name` was made for is finished. It reads the store, so never
    /// call it on the async threads.
    pub(crate) fn finished(&self, store: &Writer, name: &str) -> rusqlite::Result<bool> {
        match self.1 {
            Some((of, owner)) => store.reader()?.gated(owner, |gated| of(gated, name))?,
            None => Ok(false),
        }
    }

    /// Runs each hook on `agent`'s close, in the close's write, adding the mail it queued to
    /// `queued`; answers the ids of the events they appended. One that fails is undone alone.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, in undoing a hook: the close's write can't be trusted then.
    pub(crate) fn run(
        &self,
        w: &bazhen_store::Writer<'_>,
        harnesses: &Harnesses,
        agent: &AgentId,
        closed: u64,
        queued: &mut Vec<Queued>,
    ) -> rusqlite::Result<Vec<u64>> {
        let mut ids = Vec::new();
        for hook in self.0.iter() {
            let ran = run_hook(w, harnesses, (hook.owner, hook.layer), queued, |tx| {
                (hook.run)(tx, agent, closed)
            })?;
            match ran {
                Some(appended) => ids.extend(appended),
                None => hook_failed(hook.layer, Hooked::Close(agent)),
            }
        }
        Ok(ids)
    }
}

/// The layers' hooks on their own items, each with the owner its writes are checked as.
#[derive(Debug, Clone, Default)]
pub(crate) struct OnItems(Arc<[OnItem]>);

#[derive(Debug, Clone, Copy)]
struct OnItem {
    owner: Owner,
    layer: &'static str,
    kinds: &'static [AttentionKindSpec],
    run: AttentionHook,
}

impl OnItems {
    /// The hooks of `layers` that have one, in their order.
    ///
    /// # Errors
    ///
    /// A layer the store didn't open with.
    pub(crate) fn of(store: &Writer, layers: &[Layer]) -> Result<Self, String> {
        let hooks = owners(store, layers)?
            .into_iter()
            .filter_map(|(layer, owner)| {
                layer.on_attention.map(|run| OnItem {
                    owner,
                    layer: layer.name,
                    kinds: layer.attention,
                    run,
                })
            })
            .collect();
        Ok(Self(hooks))
    }

    /// Runs the hook of the layer that raises `item`'s kind, if it has one, on `turn`, recorded by
    /// `event`, in that event's write, adding the mail it queued to `queued`; answers the ids of
    /// the events it appended. Where it fails, it alone is undone.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, in undoing the hook: the write can't be trusted then.
    pub(crate) fn run(
        &self,
        w: &bazhen_store::Writer<'_>,
        harnesses: &Harnesses,
        item: &AttentionItem,
        (turn, event): (AttentionTurn, u64),
        queued: &mut Vec<Queued>,
    ) -> rusqlite::Result<Vec<u64>> {
        let kind = item.kind.as_str();
        let raises = |hook: &&OnItem| hook.kinds.iter().any(|raised| raised.name == kind);
        let Some(hook) = self.0.iter().find(raises) else {
            return Ok(Vec::new());
        };
        let ran = run_hook(w, harnesses, (hook.owner, hook.layer), queued, |tx| {
            (hook.run)(tx, item, turn, event)
        })?;
        if ran.is_none() {
            hook_failed(hook.layer, Hooked::Item(&item.id));
        }
        Ok(ran.unwrap_or_default())
    }
}

/// Runs `hook` for the layer `layer` in `w`'s write, as the system's, adding the mail it queued to
/// `queued`; answers the ids of the events it appended, or none where it failed and was undone.
///
/// # Errors
///
/// `SQLite`'s, in undoing the hook.
fn run_hook(
    w: &bazhen_store::Writer<'_>,
    harnesses: &Harnesses,
    (owner, layer): (Owner, &'static str),
    queued: &mut Vec<Queued>,
    hook: impl FnOnce(&LayerTx<'_>) -> Result<Vec<u64>, HookError>,
) -> rusqlite::Result<Option<Vec<u64>>> {
    let mine = RefCell::new(Vec::new());
    let ran = w.undoable(|w| {
        hook(&LayerTx {
            gated: w.gated(owner),
            writer: w,
            owner,
            layer,
            actor: LayerActor::System,
            launching: None,
            harnesses: Some(harnesses),
            queued: &mine,
        })
    })?;
    Ok(ran.ok().inspect(|_| queued.extend(mine.into_inner())))
}

/// What a layer's hook ran in.
#[derive(Clone, Copy)]
enum Hooked<'a> {
    Close(&'a AgentId),
    Item(&'a AttentionId),
    Start,
}

/// Logs that `layer` kept nothing of what its hook did in `hooked`, as the hook failed. It takes
/// no text, so the hook's error, whose words may be a person's, can't reach the log.
fn hook_failed(layer: &'static str, hooked: Hooked<'_>) {
    match hooked {
        Hooked::Close(agent) => tracing::warn!(
            "bazhen: layer {layer} kept nothing of what it did as agent {agent} closed: its hook \
             failed"
        ),
        Hooked::Item(item) => tracing::warn!(
            "bazhen: layer {layer} kept nothing of what it did as the human dismissed or reopened \
             {item}: its hook failed"
        ),
        Hooked::Start => {
            tracing::warn!("bazhen: layer {layer} kept nothing of its start: its hook failed");
        }
    }
}

/// Runs each layer's hook at start, in `layers`' order, each in a write of its own whose mail
/// `agents` are handed once it commits.
///
/// # Errors
///
/// A layer the store didn't open with.
pub(crate) async fn at_start(
    store: &Writer,
    layers: &[Layer],
    agents: Option<&Arc<Agents>>,
) -> Result<(), String> {
    let launcher = Launcher::default();
    if let Some(agents) = agents {
        launcher.get_or_init(|| Arc::clone(agents));
    }
    for (layer, owner) in owners(store, layers)? {
        let Some(hook) = layer.at_start else {
            continue;
        };
        let handle = Handle {
            store: store.clone(),
            owner,
            layer: layer.name,
            agents: Arc::clone(&launcher),
        };
        match handle
            .write(LayerActor::System, move |tx| hook(&StartTx(tx)))
            .await
        {
            Ok(Ok(())) => {}
            Ok(Err(_)) => hook_failed(layer.name, Hooked::Start),
            Err(Unavailable) => {
                tracing::warn!(
                    "bazhen: layer {} didn't start: its store is gone",
                    layer.name
                );
            }
        }
    }
    Ok(())
}

pub(crate) fn start(
    store: &Writer,
    layers: &[Layer],
    agents: &Launcher,
    ran: Option<&Arc<Agents>>,
    (programs, plugins, presence): (&Arc<Programs>, &Arc<Plugins>, &Arc<Presence>),
    token: &CancellationToken,
    tracker: &TaskTracker,
) -> Result<(), String> {
    if let Some(ran) = ran {
        agents.get_or_init(|| Arc::clone(ran));
    }
    for (layer, owner) in owners(store, layers)? {
        let (agents, programs) = (Arc::clone(agents), Arc::clone(programs));
        let core = WorkCore::new(store.clone(), owner, layer.name, agents, programs)
            .with_plugins(Arc::clone(plugins))
            .with_presence(Arc::clone(presence));
        (layer.start)(core, token.clone(), tracker);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::Extension;
    use axum::body::{Body, Bytes, to_bytes};
    use axum::extract::{Request, State};
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use std::sync::OnceLock;

    use bazhen_protocol::agents::CloseAgentRequest;
    use bazhen_protocol::ids::{AgentId, MessageId};
    use bazhen_protocol::mail::MessageSender;
    use tower::ServiceExt as _;

    use super::*;
    use crate::agents::tests::{Fixture, Setup, request, setup_with};
    use crate::events::{Cursor, Feed, Next};
    use crate::routes::{Shared, Stop, http_router_with, socket_router_with};
    use crate::testing::stub_harness::{StubHarness, pull};
    use crate::testing::{TempDir, runtime};
    use bazhen_protocol::edge::MESSAGE_BODY_RULE;
    use bazhen_protocol::text::MESSAGE_BODY_MAX_CHARS;

    const NOTES: &[Migration] = &[Migration {
        name: "2026-12-13-notes",
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL)",
        run: None,
    }];

    const KEPT: EventKind = EventKind {
        name: "note.kept",
        entity: "note",
        streamed: &["title"],
        human: bazhen_protocol::events::HumanActor::User,
    };

    const LAYER: Layer = Layer {
        owns: &["notes"],
        migrations: NOTES,
        events: &[KEPT],
        attention: &[AttentionKindSpec {
            name: "note.stale",
            label: "Stale note",
            tone: bazhen_protocol::views::Tone::Caution,
            actions: &[AttentionAction::Reply, AttentionAction::Dismiss],
            held: false,
        }],
        routes: notes,
        views: &[
            LayerView {
                name: "notes.all",
                args: view_args::<NoArgs>,
                build: all_notes,
            },
            LayerView {
                name: "notes.terminals",
                args: view_args::<NoArgs>,
                build: terminals_seen,
            },
            LayerView {
                name: "notes.cwds",
                args: view_args::<NoArgs>,
                build: agents_cwds,
            },
            LayerView {
                name: "notes.attention",
                args: view_args::<NoArgs>,
                build: open_attention,
            },
            LayerView {
                name: "notes.none",
                args: view_args::<NoArgs>,
                build: |_, _| Ok(None),
            },
        ],
        ..Layer::named("notes")
    };

    /// A view's args: it takes none.
    #[derive(serde::Deserialize, Serialize)]
    struct NoArgs {}

    /// Every note, with how many there are.
    fn all_notes(
        gated: ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<Option<serde_json::Value>, ViewError> {
        let notes = gated.query_map("SELECT id, body FROM notes ORDER BY id", (), |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?.to_string(),
                "body": row.get::<_, String>(1)?,
            }))
        })?;
        Ok(Some(serde_json::json!({
            "fields": { "count": notes.len() },
            "lists": { "notes": notes },
        })))
    }

    /// A core table, which the layer doesn't own.
    fn terminals_seen(
        gated: ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<Option<serde_json::Value>, ViewError> {
        let seen: i64 = gated.query_row("SELECT count(*) FROM terminals", (), |row| row.get(0))?;
        Ok(Some(
            serde_json::json!({ "fields": { "seen": seen }, "lists": {} }),
        ))
    }

    /// Where each agent runs: a core row, which no layer's view may show.
    fn agents_cwds(
        gated: ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<Option<serde_json::Value>, ViewError> {
        let cwds: Option<String> =
            gated.query_row("SELECT group_concat(cwd) FROM agent_sessions", (), |row| {
                row.get(0)
            })?;
        Ok(Some(
            serde_json::json!({ "fields": { "cwds": cwds }, "lists": {} }),
        ))
    }

    /// The attention open on any agent: a core row, which no layer's view may show.
    fn open_attention(
        gated: ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<Option<serde_json::Value>, ViewError> {
        let open: i64 = gated.query_row(
            "SELECT count(*) FROM attention_items WHERE state = 'open'",
            (),
            |row| row.get(0),
        )?;
        Ok(Some(
            serde_json::json!({ "fields": { "open": open }, "lists": {} }),
        ))
    }

    fn notes(core: RouteCore) -> Routes {
        Routes::default()
            .both("/notes", get(count).post(add).with_state(core.clone()))
            .both("/notes/kept", post(keep).with_state(core.clone()))
            .both("/notes/config", get(config_of).with_state(core.clone()))
            .both("/notes/aside", get(aside).with_state(core.clone()))
            .socket_only("/notes/terminals", post(reach).with_state(core))
    }

    async fn config_of(State(core): State<RouteCore>) -> String {
        core.config().display().to_string()
    }

    /// Whether a blocking job ran off the route's thread and the store's.
    async fn aside(State(core): State<RouteCore>) -> String {
        let route = std::thread::current().id();
        let ran = core.blocking(std::thread::current).await;
        ran.map_or_else(
            |_| "unavailable".to_owned(),
            |ran| (ran.id() != route && ran.name() != Some("store-writer")).to_string(),
        )
    }

    async fn add(
        State(core): State<RouteCore>,
        Extension(caller): Extension<Caller>,
    ) -> StatusCode {
        let acting = core.acting_for(&caller);
        match acting
            .write(|tx| tx.execute("INSERT INTO notes (body) VALUES ('a')", ()))
            .await
        {
            Ok(Ok(_)) => StatusCode::CREATED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// A `note.kept` event, about the one note.
    fn kept() -> LayerEvent {
        let payload = serde_json::json!({"title": "Ship", "body": "kept back"});
        LayerEvent {
            kind: "note.kept",
            entity_id: "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b".to_owned(),
            payload: payload.as_object().unwrap().clone(),
        }
    }

    async fn keep(
        State(core): State<RouteCore>,
        Extension(caller): Extension<Caller>,
    ) -> StatusCode {
        let acting = core.acting_for(&caller);
        match acting.write(|tx| tx.append(&kept())).await {
            Ok(Ok(_)) => StatusCode::CREATED,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    async fn count(State(core): State<RouteCore>) -> String {
        let read = core
            .read(|db| db.query_row("SELECT count(*) FROM notes", (), |row| row.get::<_, i64>(0)))
            .await;
        format!("{read:?}")
    }

    /// A core table, which the layer doesn't own.
    async fn reach(State(core): State<RouteCore>, Extension(caller): Extension<Caller>) -> String {
        let acting = core.acting_for(&caller);
        let wrote = acting
            .write(|tx| tx.execute("DELETE FROM terminals", ()))
            .await;
        format!(
            "{:?}",
            wrote.map(|done| done.map_err(|e| e.sqlite_error_code()))
        )
    }

    /// The status and body `router` answers `method` on `path` with, sent with `headers`.
    async fn sent(
        router: &Router,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (u16, String) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:7900");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    async fn send(router: &Router, method: &str, path: &str) -> (u16, String) {
        sent(router, method, path, &[]).await
    }

    /// A writer on a store migrated for `LAYER`, in `dir`.
    fn layered_store(dir: &TempDir) -> Writer {
        let path = dir.path().join("bazhen.db");
        let store = bazhen_store::Store::open_layered(&path, &[LAYER.segment()]).unwrap();
        crate::writer::start(store, &path).unwrap().0
    }

    /// The socket's router and loopback HTTP's, the human's caller on each, with `LAYER`'s
    /// routes.
    fn routers(writer: &Writer) -> (Router, Router) {
        let (layered, open) =
            routes(writer, &[LAYER], &Launcher::default(), Path::new("/config")).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer.clone())
            .with_agent_open(open);
        let allow = crate::guard::allowlists(7900, &[], &[]);
        let http = crate::testing::let_in(shared.clone(), |shared| {
            http_router_with(&shared, allow, layered.both.clone())
        });
        (socket_router_with(shared, layered), http)
    }

    #[test]
    fn hands_a_layer_s_routes_the_config_folder_the_daemon_was_given() {
        let dir = TempDir::new("layer-config");
        let writer = layered_store(&dir);
        let (layered, _) = routes(
            &writer,
            &[LAYER],
            &Launcher::default(),
            Path::new("/home/someone/.config/bazhen"),
        )
        .unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer.clone());
        let socket = socket_router_with(shared, layered);
        let seen = runtime().block_on(send(&socket, "GET", "/v1/notes/config"));
        assert_eq!(seen, (200, "/home/someone/.config/bazhen".to_owned()));
    }

    #[test]
    fn runs_a_layer_s_blocking_job_off_the_route_s_thread_and_the_store_s() {
        let dir = TempDir::new("layer-aside");
        let (socket, _) = routers(&layered_store(&dir));
        let seen = runtime().block_on(send(&socket, "GET", "/v1/notes/aside"));
        assert_eq!(seen, (200, "true".to_owned()));
    }

    #[test]
    fn serves_a_layer_s_routes_on_its_own_tables_and_refuses_it_the_core_s() {
        let dir = TempDir::new("layer-routes");
        let (socket, http) = routers(&layered_store(&dir));
        let seen = runtime().block_on(async {
            [
                send(&socket, "POST", "/v1/notes").await,
                send(&http, "POST", "/v1/notes").await,
                send(&socket, "GET", "/v1/notes").await,
                send(&socket, "POST", "/v1/notes/terminals").await,
                send(&http, "POST", "/v1/notes/terminals").await,
                send(&http, "POST", "/v1/nowhere").await,
                send(&socket, "DELETE", "/v1/notes").await,
            ]
        });
        assert_eq!(
            seen,
            [
                (201, String::new()),
                (201, String::new()),
                (200, "Ok(Ok(2))".to_owned()),
                (
                    200,
                    "Ok(Err(Some(AuthorizationForStatementDenied)))".to_owned()
                ),
                (404, "404 Not Found".to_owned()),
                (404, "404 Not Found".to_owned()),
                (404, "404 Not Found".to_owned()),
            ]
        );
    }

    #[test]
    fn mints_a_layer_an_id_of_the_kind_it_asks_for_and_a_new_one_each_time() {
        let dir = TempDir::new("layer-mint");
        let writer = layered_store(&dir);
        let core = RouteCore::new(
            writer.clone(),
            writer.owner("notes").unwrap(),
            "notes",
            Launcher::default(),
            Arc::from(Path::new("/config")),
        )
        .acting_for(&Caller(None));
        let (one, two) = runtime()
            .block_on(core.write(|tx| {
                Ok::<_, bazhen_store::AppendError>((
                    tx.mint::<bazhen_protocol::ids::kind::Task>()?,
                    tx.mint::<bazhen_protocol::ids::kind::Task>()?,
                ))
            }))
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                bazhen_protocol::ids::TaskId::parse(one.as_str()).is_some(),
                one == two
            ),
            (true, false),
            "{one:?} then {two:?}"
        );
    }

    #[test]
    fn streams_the_event_a_layer_s_job_appends_with_only_the_keys_its_type_streams() {
        let dir = TempDir::new("layer-events");
        let writer = layered_store(&dir);
        let core = RouteCore::new(
            writer.clone(),
            writer.owner("notes").unwrap(),
            "notes",
            Launcher::default(),
            Arc::from(Path::new("/config")),
        )
        .acting_for(&Caller(None));
        let id = runtime()
            .block_on(core.write(|tx| tx.append(&kept()).map(|r| r.id)))
            .unwrap()
            .unwrap();
        let reader = writer.reader().unwrap();
        let cursor = Cursor {
            epoch: reader.reads().epoch().unwrap(),
            after: id - 1,
        };
        let mut feed = Feed::new(cursor, 10, writer.kinds());
        let Next::Send(frames) = feed.next(reader.reads()).unwrap() else {
            panic!("no page");
        };
        let frame: serde_json::Value = serde_json::from_str(&frames[0]).unwrap();
        assert_eq!(frame["event"]["type"], "note.kept");
        assert_eq!(
            frame["event"]["payload"],
            serde_json::json!({"title": "Ship"})
        );
    }

    #[test]
    fn answers_the_id_and_time_the_store_recorded_for_a_layer_s_event() {
        let dir = TempDir::new("layer-recorded");
        let writer = layered_store(&dir);
        let core = RouteCore::new(
            writer.clone(),
            writer.owner("notes").unwrap(),
            "notes",
            Launcher::default(),
            Arc::from(Path::new("/config")),
        )
        .acting_for(&Caller(None));
        let recorded = runtime()
            .block_on(core.write(|tx| tx.append(&kept())))
            .unwrap()
            .unwrap();
        let reader = writer.reader().unwrap();
        let stored = reader.reads().events(recorded.id - 1, 1).unwrap().remove(0);
        assert_eq!((recorded.id, recorded.ts), (stored.id, stored.ts));
    }

    #[test]
    fn switches_no_connection_on_a_layer_s_route() {
        let dir = TempDir::new("layer-upgrade");
        let (socket, http) = routers(&layered_store(&dir));
        let upgrade = [
            ("connection", "upgrade"),
            ("upgrade", "websocket"),
            ("sec-websocket-version", "13"),
            ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ];
        let seen = runtime().block_on(async {
            [
                sent(&socket, "GET", "/v1/notes", &upgrade).await.0,
                sent(&http, "GET", "/v1/notes", &upgrade).await.0,
                sent(&socket, "GET", "/v1/notes", &[]).await.0,
            ]
        });
        assert_eq!(seen, [404, 404, 200]);
    }

    /// Notes one note once `token` is cancelled, on `tasks`.
    fn note_once_cancelled(core: WorkCore, token: CancellationToken, tasks: &TaskTracker) {
        tasks.spawn(async move {
            token.cancelled().await;
            core.write(|tx| tx.execute("INSERT INTO notes (body) VALUES ('b')", ()))
                .await
        });
    }

    fn keep_once_cancelled(core: WorkCore, token: CancellationToken, tasks: &TaskTracker) {
        tasks.spawn(async move {
            token.cancelled().await;
            core.write(|tx| tx.append(&kept())).await
        });
    }

    /// How many notes `writer`'s store holds.
    fn notes_in(writer: &Writer) -> Result<rusqlite::Result<i64>, Unavailable> {
        runtime().block_on(
            RouteCore::new(
                writer.clone(),
                writer.owner(LAYER.name).unwrap(),
                LAYER.name,
                Launcher::default(),
                Arc::from(Path::new("/config")),
            )
            .read(|db| db.query_row("SELECT count(*) FROM notes", (), |row| row.get(0))),
        )
    }

    #[test]
    fn starts_each_layer_s_work_on_the_daemon_s_tracker() {
        let dir = TempDir::new("layer-start");
        let writer = layered_store(&dir);
        let working = Layer {
            start: note_once_cancelled,
            ..LAYER
        };
        let token = CancellationToken::new();
        let tracker = TaskTracker::new();
        runtime().block_on(async {
            start(
                &writer,
                &[working],
                &Launcher::default(),
                None,
                (&Arc::default(), &Arc::default(), &Arc::default()),
                &token,
                &tracker,
            )
            .unwrap();
            tracker.close();
            token.cancel();
            tracker.wait().await;
        });
        assert_eq!(notes_in(&writer), Ok(Ok(1)));
    }

    /// Who each event `writer`'s store holds came from, in order.
    fn actors(writer: &Writer) -> Vec<String> {
        writer
            .reader()
            .unwrap()
            .reads()
            .events(0, 10)
            .unwrap()
            .into_iter()
            .map(|event| event.actor)
            .collect()
    }

    #[test]
    fn tells_agents_from_the_config_folder_through_the_one_layer_that_gives_it() {
        fn giving(config: &Path) -> Told {
            let config = config.display().to_string();
            Told::new(move |_| config.clone())
        }
        const fn layer(name: &'static str, gives: bool) -> Layer {
            Layer {
                told: if gives { Some(giving) } else { None },
                ..Layer::named(name)
            }
        }
        let config = Path::new("/config");
        let read = |layers: &[Layer]| {
            told(layers, config).map(|told| told.map(|told| told.now(&BTreeMap::new())))
        };
        assert_eq!(
            [
                read(&[layer("a", false)]),
                read(&[layer("a", false), layer("b", true)]),
                read(&[layer("a", true), layer("b", false), layer("c", true)]),
            ],
            [
                Ok(None),
                Ok(Some("/config".into())),
                Err(
                    "layers a and c both give what an agent is told, which one layer gives"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn projects_that_differ_only_in_capitals_never_share_a_folder() {
        let served = crate::testing::TempDir::new("served");
        let layer = Layer {
            folder: Some(|served, project| served.join(project)),
            ..Layer::named("work")
        };
        let folders = folders(&[layer], served.path(), Path::new("/none"), true).unwrap();
        let given = ["Larkspur", "larkspur"].map(|project| folders.of(project).is_some());
        let one_on_this_disk = served.path().join("LARKSPUR").exists();
        assert_eq!(given, [true, !one_on_this_disk]);
    }

    #[test]
    fn makes_no_folder_on_a_system_that_could_follow_a_link_there() {
        let served = crate::testing::TempDir::new("served");
        let layer = || Layer {
            folder: Some(|served, project| served.join(project)),
            ..Layer::named("work")
        };
        let made = [true, false].map(|linkless| {
            let folders = folders(&[layer()], served.path(), Path::new("/none"), linkless).unwrap();
            folders.make("p", Path::new("t")).unwrap().is_some()
        });
        assert_eq!(made, [true, false]);
    }

    #[test]
    fn says_the_way_to_a_folder_whether_it_is_there_or_not_but_never_through_a_link_or_a_file() {
        let served = crate::testing::TempDir::new("served");
        let layer = Layer {
            folder: Some(|served, project| served.join(project)),
            ..Layer::named("work")
        };
        let folders = folders(&[layer], served.path(), Path::new("/none"), true).unwrap();
        let root = served.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("p/there")).unwrap();
        std::fs::write(root.join("p/file"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("p/there"), root.join("p/link")).unwrap();
        for at in ["p/there", "p/there/not/yet", "q/not"] {
            let way = folders.way_to(Path::new(at)).unwrap();
            assert_eq!(way.as_deref(), root.join(at).to_str(), "{at}");
        }
        for at in ["p/link", "p/link/deep", "p/file", "p/file/deep"] {
            let refused = folders.way_to(Path::new(at)).unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::NotADirectory, "{at}");
        }
        assert_eq!(Folders::default().way_to(Path::new("p")).unwrap(), None);
    }

    #[test]
    fn refuses_two_layers_that_both_tell_an_agent_started_again_more() {
        const fn layer(name: &'static str) -> Layer {
            Layer {
                also_told: Some(|_, _, _| Ok(None)),
                ..Layer::named(name)
            }
        }
        let both = [layer("a"), layer("b")];
        let started = crate::testing::try_start_layers(&both).map_err(|err| err.to_string());
        let clash = "layers a and b both give what an agent started again is told besides";
        assert!(
            matches!(&started, Err(why) if why.contains(clash)),
            "{started:?}"
        );
    }

    #[test]
    fn marks_old_versions_by_the_rules_in_force_and_none_without_one() {
        let served = crate::testing::TempDir::new("served");
        let layer = Layer {
            folder: Some(|served, project| served.join(project)),
            ..Layer::named("work")
        };
        let folders = folders(&[layer], served.path(), Path::new("/none"), true).unwrap();
        for beside in ["old", "mine"] {
            let folder = folders.make("p", Path::new(beside)).unwrap().unwrap();
            std::fs::write(Path::new(&folder).join("2026-12-24.md"), "x").unwrap();
        }
        let kept = |folders: &Folders| -> Vec<String> {
            let listed = folders.files("p", Path::new(""), &[]).unwrap();
            let kept = listed.files.into_iter().filter(|file| file.kept);
            kept.map(|file| file.path).collect()
        };
        assert_eq!(kept(&folders), [""; 0]);
        let mine = Rule::new("**/notes.md", "mine/{date}.md", crate::keep::When::Daily).unwrap();
        let rules: Arc<[Rule]> = Arc::new([mine]);
        let folders = folders.kept_by(Arc::new(move || Arc::clone(&rules)));
        assert_eq!(kept(&folders), ["mine/2026-12-24.md"]);
    }

    // Each Linux has a disk of its own at /dev. macOS doesn't tell a mount from a folder here.
    #[cfg(target_os = "linux")]
    #[test]
    fn says_so_where_a_part_of_a_folder_is_on_another_disk() {
        let layer = Layer {
            folder: Some(|served, project| served.join(project)),
            ..Layer::named("work")
        };
        let folders = folders(&[layer], Path::new("/"), Path::new("/none"), true).unwrap();
        let refused = folders.make("dev", Path::new("t")).unwrap_err();
        assert_eq!(refused.to_string(), "a part of /dev/t is on another disk");
    }

    #[test]
    fn refuses_two_layers_that_both_say_which_project_an_agent_is_in() {
        const fn layer(name: &'static str) -> Layer {
            Layer {
                project: Some(|_, _| Ok(Ok(String::new()))),
                ..Layer::named(name)
            }
        }
        let both = [layer("a"), layer("b")];
        let started = crate::testing::try_start_layers(&both).map_err(|err| err.to_string());
        let clash = "layers a and b both give an agent's project, which one layer gives";
        assert!(
            matches!(&started, Err(why) if why.contains(clash)),
            "{started:?}"
        );
    }

    #[test]
    fn refuses_two_layers_that_both_say_whether_a_worktrees_work_is_finished() {
        const fn layer(name: &'static str) -> Layer {
            Layer {
                finished: Some(|_, _| Ok(true)),
                ..Layer::named(name)
            }
        }
        let both = [layer("a"), layer("b")];
        let dir = crate::testing::TempDir::new("finished-by-two");
        let path = dir.path().join("bazhen.db");
        let segments: Vec<_> = both.iter().map(Layer::segment).collect();
        let opened = bazhen_store::Store::open_layered(&path, &segments).unwrap();
        let (store, thread) = crate::writer::start(opened, &path).unwrap();
        let refused = OnCloses::of(&store, &both).map(drop);
        drop(store);
        thread.finish();
        let clash =
            "layers a and b both give whether a worktree's work is finished, which one layer gives";
        assert_eq!(refused, Err(clash.to_owned()));
    }

    #[test]
    fn refuses_two_layers_that_both_name_the_agents_folder() {
        const fn layer(name: &'static str) -> Layer {
            Layer {
                folder: Some(|served, project| served.join(project)),
                ..Layer::named(name)
            }
        }
        assert_eq!(
            folders(
                &[layer("a"), layer("b")],
                Path::new("/served"),
                Path::new("/none"),
                true
            )
            .map(drop),
            Err("layers a and b both give an agent's folder, which one layer gives".to_owned())
        );
    }

    #[test]
    fn reminds_agents_from_the_config_folder_through_the_one_layer_that_gives_it() {
        fn giving(config: &Path) -> Reminds {
            let text = config.display().to_string();
            Reminds::new(move |_| {
                let text = text.clone();
                Some(Reminder { text, name: "a.md" })
            })
        }
        const fn layer(name: &'static str, gives: bool) -> Layer {
            Layer {
                reminds: if gives { Some(giving) } else { None },
                ..Layer::named(name)
            }
        }
        let read = |layers: &[Layer]| {
            let given = reminds(layers, Path::new("/config"))?;
            let given = given.and_then(|r| r.now(MemoryMoment::Shortened));
            Ok(given.map(|reminder| reminder.text))
        };
        assert_eq!(
            [
                read(&[layer("a", false)]),
                read(&[layer("a", false), layer("b", true)]),
                read(&[layer("a", true), layer("b", false), layer("c", true)]),
            ],
            [
                Ok(None),
                Ok(Some("/config".to_owned())),
                Err(
                    "layers a and c both give what an agent is reminded of, which one layer gives"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn words_agents_mail_from_the_config_folder_through_the_one_layer_that_gives_it() {
        fn giving(config: &Path) -> WordMail {
            let config = config.display().to_string();
            WordMail::new(move || {
                let config = config.clone();
                MailWording::new(move |mail| format!("{config}: {}", mail.body))
            })
        }
        const fn layer(name: &'static str, gives: bool) -> Layer {
            Layer {
                mail: if gives { Some(giving) } else { None },
                ..Layer::named(name)
            }
        }
        let from = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap();
        let said = PeerMail {
            from: &from,
            name: "ada",
            place: PeerPlace::Here {
                harness: "codex",
                cwd: "/w",
            },
            body: "hi",
        };
        let word = |layers: &[Layer]| {
            mail(layers, Path::new("/config")).map(|word| word.map(|word| word.now().word(&said)))
        };
        assert_eq!(
            [
                word(&[layer("a", false)]),
                word(&[layer("a", false), layer("b", true)]),
                word(&[layer("a", true), layer("b", false), layer("c", true)]),
            ],
            [
                Ok(None),
                Ok(Some("/config: hi".to_owned())),
                Err(
                    "layers a and c both give the mail's wording, which one layer gives".to_owned()
                ),
            ]
        );
    }

    /// `LAYER`'s routes on the socket, with its views served beside the core's.
    fn viewing(writer: &Writer) -> Router {
        viewing_as(writer, &LAYER)
    }

    /// The same, `layer` in `LAYER`'s place.
    fn viewing_as(writer: &Writer, layer: &Layer) -> Router {
        let layers = std::slice::from_ref(layer);
        let (layered, open) =
            routes(writer, layers, &Launcher::default(), Path::new("/config")).unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), writer.clone())
            .with_agent_open(open)
            .with_views(crate::views::Views::of(writer, layers).unwrap());
        socket_router_with(shared, layered)
    }

    /// The id of the task [`noted`] adds.
    const NOTED: &str = "task_0190000000007000800000000000000a";

    /// One task, titled with how many notes there are, read through the layer's gate.
    fn noted(reads: ViewReads<'_, '_>) -> Result<StateRows, ViewError> {
        let count: i64 = reads.query_row("SELECT count(*) FROM notes", (), |row| row.get(0))?;
        Ok(row_of(
            "tasks",
            serde_json::json!({
                "id": NOTED,
                "title": format!("{count} notes"),
                "state": "open",
                "createdBy": null,
                "parentTaskId": null,
            }),
        ))
    }

    /// The task [`noted`] adds, and an assignment to it, which a layer filling only the tasks
    /// gives.
    fn assigned(reads: ViewReads<'_, '_>) -> Result<StateRows, ViewError> {
        let mut rows = noted(reads)?;
        rows.extend(row_of(
            "assignments",
            serde_json::json!({
                "id": "asgn_0190000000007000800000000000000a",
                "taskId": NOTED,
                "agentId": "agent_0190000000007000800000000000000a",
                "preset": "lead",
                "state": "active",
                "endReason": null,
            }),
        ));
        Ok(rows)
    }

    /// The task [`noted`] adds, in a state no task is in.
    fn badly_stated(reads: ViewReads<'_, '_>) -> Result<StateRows, ViewError> {
        let mut rows = noted(reads)?;
        for task in rows.values_mut().flatten() {
            task.insert("state".to_owned(), "pondering".into());
        }
        Ok(rows)
    }

    /// `row`, the one row of `section`.
    fn row_of(section: &'static str, row: serde_json::Value) -> StateRows {
        StateRows::from([(section, vec![serde_json::from_value(row).unwrap()])])
    }

    /// A core table's rows, which the layer doesn't own.
    fn terminals_counted(reads: ViewReads<'_, '_>) -> Result<StateRows, ViewError> {
        let _: i64 = reads.query_row("SELECT count(*) FROM terminals", (), |row| row.get(0))?;
        Ok(StateRows::new())
    }

    /// `LAYER`, filling `sections` of `/v1/state` with `rows`.
    const fn filling(sections: &'static [&'static str], rows: StateRead) -> Layer {
        Layer {
            state: Some(LayerState { sections, rows }),
            ..LAYER
        }
    }

    type StateRead = fn(ViewReads<'_, '_>) -> Result<StateRows, ViewError>;

    #[test]
    fn adds_to_v1_state_what_a_layer_reads_of_its_own_and_answers_500_where_it_cant() {
        let answered = |rows: StateRead| {
            let dir = TempDir::new("layer-state");
            let writer = layered_store(&dir);
            let router = viewing_as(&writer, &filling(&["tasks"], rows));
            runtime().block_on(async {
                send(&router, "POST", "/v1/notes").await;
                let (status, body) = send(&router, "GET", "/v1/state").await;
                let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                (status, body["tasks"].clone())
            })
        };
        let task = serde_json::json!([{
            "id": NOTED,
            "title": "1 notes",
            "state": "open",
            "createdBy": null,
            "parentTaskId": null,
        }]);
        assert_eq!(
            [
                answered(noted),
                answered(terminals_counted),
                answered(assigned),
                answered(badly_stated)
            ],
            [
                (200, task),
                (500, serde_json::Value::Null),
                (500, serde_json::Value::Null),
                (500, serde_json::Value::Null)
            ]
        );
    }

    #[test]
    fn serves_a_layers_view_of_what_it_owns_as_of_the_latest_event_and_none_of_a_core_table() {
        let dir = TempDir::new("layer-views");
        let writer = layered_store(&dir);
        let router = viewing(&writer);
        let answered = runtime().block_on(async {
            send(&router, "POST", "/v1/notes").await;
            send(&router, "POST", "/v1/notes/kept").await;
            let mut answered = Vec::new();
            for path in [
                "/v1/views/notes.all",
                "/v1/views/notes.all?closed=0",
                "/v1/views/notes.terminals",
                "/v1/views/notes.other",
            ] {
                let (status, body) = send(&router, "GET", path).await;
                let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                answered.push((status, body["body"].clone(), body["error"].clone()));
            }
            let at = send(&router, "GET", "/v1/views/notes.all").await.1;
            let at = serde_json::from_str::<serde_json::Value>(&at).unwrap()["at"].clone();
            (answered, at)
        });
        let latest = writer.reader().unwrap().reads().latest_event_id().unwrap();
        let refused =
            |status, error: &str| (status, serde_json::Value::Null, serde_json::json!(error));
        assert_eq!(
            answered,
            (
                vec![
                    (
                        200,
                        serde_json::json!({
                            "fields": { "count": 1 },
                            "lists": { "notes": [{ "id": "1", "body": "a" }] },
                        }),
                        serde_json::Value::Null
                    ),
                    refused(400, "invalid_request"),
                    refused(503, "unavailable"),
                    refused(404, "not_found"),
                ],
                serde_json::json!(latest)
            )
        );
    }

    #[test]
    fn answers_a_layers_view_that_shows_nothing_as_not_found() {
        let dir = TempDir::new("layer-views-none");
        let router = viewing(&layered_store(&dir));
        let (status, body) =
            runtime().block_on(async { send(&router, "GET", "/v1/views/notes.none").await });
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (status, &body["error"], &body["message"]),
            (
                404,
                &serde_json::json!("not_found"),
                &serde_json::json!("the view notes.none shows nothing with those args")
            )
        );
    }

    #[test]
    fn shows_a_layers_view_no_core_row_of_where_an_agent_runs_or_what_needs_its_human() {
        let dir = TempDir::new("layer-views-core");
        let writer = layered_store(&dir);
        let router = viewing(&writer);
        let answered = runtime().block_on(async {
            let mut answered = Vec::new();
            for path in ["/v1/views/notes.cwds", "/v1/views/notes.attention"] {
                let (status, body) = send(&router, "GET", path).await;
                let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                answered.push((status, body["error"].clone()));
            }
            answered
        });
        assert_eq!(
            answered,
            [
                (503, serde_json::json!("unavailable")),
                (503, serde_json::json!("unavailable")),
            ]
        );
    }

    #[test]
    fn refuses_a_layer_filling_a_section_of_v1_state_that_is_the_cores_or_an_earlier_layers() {
        let filled = |layers: &[Layer]| {
            let dir = TempDir::new("layer-state-sections");
            states(&two_layered_store(&dir), layers).map(|states| {
                states
                    .iter()
                    .map(|(name, state, _)| (*name, state.sections))
                    .collect::<Vec<_>>()
            })
        };
        let other = Layer {
            name: "other",
            owns: &["others"],
            migrations: OTHERS,
            ..filling(&["tasks"], noted)
        };
        assert_eq!(
            [
                filled(&[filling(&["tasks"], noted)]),
                filled(&[filling(&["tasks", "agents"], noted)]),
                filled(&[filling(&["tasks"], noted), other]),
            ],
            [
                Ok(vec![("notes", &["tasks"] as &[&str])]),
                Err(
                    "layer notes fills \"agents\", which is no section of /v1/state a layer fills"
                        .to_owned()
                ),
                Err("layers notes and other both fill the section tasks of /v1/state".to_owned()),
            ]
        );
    }

    #[test]
    fn refuses_a_layer_whose_part_of_a_plugin_is_named_as_another_or_as_what_every_plugin_has() {
        const fn part(name: &'static str) -> PluginPart {
            PluginPart {
                name,
                keys: &[],
                check: |_| Ok(()),
                both_want: |_, _| false,
            }
        }
        const OWN: &[PluginPart] = &[part("notes")];
        const CORES: &[PluginPart] = &[part("alerts")];
        const TITLE: &[PluginPart] = &[part("title")];
        let brought = |parts: &[&'static [PluginPart]]| {
            let layers: Vec<_> = parts
                .iter()
                .map(|plugin_parts| Layer {
                    plugin_parts,
                    ..LAYER
                })
                .collect();
            plugin_parts(&layers)
                .map(|parts| parts.iter().map(|part| part.name).collect::<Vec<_>>())
        };
        let taken = |name| {
            Err(format!(
                "layer notes brings the part {name} of a plugin, whose name is taken"
            ))
        };
        assert_eq!(brought(&[OWN]), Ok(vec!["alerts", "notes"]));
        assert_eq!(brought(&[OWN, OWN]), taken("notes"));
        assert_eq!(brought(&[CORES]), taken("alerts"));
        assert_eq!(brought(&[TITLE]), taken("title"));
    }

    #[test]
    fn refuses_a_layer_serving_a_view_named_as_no_view_of_its_own_or_twice() {
        const fn named(names: &'static [LayerView]) -> Layer {
            Layer {
                views: names,
                ..LAYER
            }
        }
        const fn view(name: &'static str) -> LayerView {
            LayerView {
                name,
                args: view_args::<NoArgs>,
                build: all_notes,
            }
        }
        const OWN: &[LayerView] = &[view("notes.all")];
        const OTHERS: &[LayerView] = &[view("work.all")];
        const BARE: &[LayerView] = &[view("notes")];
        const TWICE: &[LayerView] = &[view("notes.all"), view("notes.all")];
        let served = |layer: Layer| {
            let dir = TempDir::new("layer-view-names");
            views(&layered_store(&dir), &[layer])
                .map(|views| views.iter().map(|(view, _)| view.name).collect::<Vec<_>>())
        };
        assert_eq!(
            [OWN, OTHERS, BARE, TWICE].map(|names| served(named(names))),
            [
                Ok(vec!["notes.all"]),
                Err(
                    "layer notes serves a view named \"work.all\": a layer's view is named \
                     notes.<word>"
                        .to_owned()
                ),
                Err(
                    "layer notes serves a view named \"notes\": a layer's view is named \
                     notes.<word>"
                        .to_owned()
                ),
                Err("layer notes serves the view notes.all twice".to_owned()),
            ]
        );
    }

    #[test]
    fn refuses_a_layer_serving_a_wait_on_a_core_kind_an_earlier_layer_s_or_no_kind_s_name() {
        const fn judge(_: &WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
            Err(WaitRefused::Invalid("none"))
        }
        const fn serving(name: &'static str, on: &'static [WaitKindSpec]) -> Layer {
            Layer {
                waits: on,
                ..Layer::named(name)
            }
        }
        const fn kind(on: &'static str) -> WaitKindSpec {
            WaitKindSpec { on, judge }
        }
        const A: &[WaitKindSpec] = &[kind("note.read")];
        const CORE: &[WaitKindSpec] = &[kind("agent")];
        const NAMELESS: &[WaitKindSpec] = &[kind("Note")];
        let refused = |layers: &[Layer]| {
            let dir = TempDir::new("layer-waits");
            let path = dir.path().join("bazhen.db");
            let segments: Vec<Segment> = layers.iter().map(Layer::segment).collect();
            let store = bazhen_store::Store::open_layered(&path, &segments).unwrap();
            let writer = crate::writer::start(store, &path).unwrap().0;
            wait_kinds(&writer, layers).map(|kinds| kinds.kind("note.read").is_some())
        };
        assert_eq!(
            [
                refused(&[serving("a", A)]),
                refused(&[serving("a", A), serving("b", A)]),
                refused(&[serving("a", CORE)]),
                refused(&[serving("a", NAMELESS)]),
            ],
            [
                Ok(true),
                Err("layer b serves a wait on note.read, which an earlier layer serves".to_owned()),
                Err(
                    "layer a serves a wait on \"agent\", a core wait's kind or no kind's name"
                        .to_owned()
                ),
                Err(
                    "layer a serves a wait on \"Note\", a core wait's kind or no kind's name"
                        .to_owned()
                ),
            ]
        );
    }

    #[test]
    fn credits_what_a_route_appends_for_the_human_s_call_to_the_human() {
        let dir = TempDir::new("layer-actor-route");
        let writer = layered_store(&dir);
        let (socket, _) = routers(&writer);
        let sent = runtime().block_on(send(&socket, "POST", "/v1/notes/kept"));
        assert_eq!(sent, (201, String::new()));
        assert_eq!(actors(&writer), ["user"]);
    }

    #[test]
    fn credits_what_a_layer_s_started_work_appends_to_the_system() {
        let dir = TempDir::new("layer-actor-start");
        let writer = layered_store(&dir);
        let keeping = Layer {
            start: keep_once_cancelled,
            ..LAYER
        };
        let token = CancellationToken::new();
        let tracker = TaskTracker::new();
        runtime().block_on(async {
            start(
                &writer,
                &[keeping],
                &Launcher::default(),
                None,
                (&Arc::default(), &Arc::default(), &Arc::default()),
                &token,
                &tracker,
            )
            .unwrap();
            tracker.close();
            token.cancel();
            tracker.wait().await;
        });
        assert_eq!(actors(&writer), ["system"]);
    }

    static IN_SIGHT: OnceLock<[bool; 2]> = OnceLock::new();

    fn looks_who_is_in_sight(core: WorkCore, _: CancellationToken, _: &TaskTracker) {
        let now = tokio::time::Instant::now();
        let gone = now + std::time::Duration::from_secs(120);
        let seen = move |at| core.seen(at);
        IN_SIGHT.get_or_init(|| [now, gone].map(seen));
    }

    #[test]
    fn tells_what_a_layer_starts_whether_a_page_of_the_daemon_s_is_in_sight() {
        let dir = TempDir::new("layer-in-sight");
        let writer = layered_store(&dir);
        let looking = Layer {
            start: looks_who_is_in_sight,
            ..LAYER
        };
        let presence = Arc::new(Presence::default());
        let page = presence.view();
        page.report(true, tokio::time::Instant::now());
        start(
            &writer,
            &[looking],
            &Launcher::default(),
            None,
            (&Arc::default(), &Arc::default(), &presence),
            &CancellationToken::new(),
            &TaskTracker::new(),
        )
        .unwrap();
        assert_eq!(IN_SIGHT.get(), Some(&[true, false]));
    }

    #[test]
    fn answers_a_repeat_of_a_layer_s_key_as_first_refuses_it_for_another_request_and_keeps_it_apart_from_the_core_s()
     {
        let dir = TempDir::new("layer-once");
        let writer = layered_store(&dir);
        let acting = RouteCore::new(
            writer.clone(),
            writer.owner(LAYER.name).unwrap(),
            LAYER.name,
            Launcher::default(),
            Arc::from(Path::new("/config")),
        )
        .acting_for(&Caller(None));
        let note = |request: &'static str| {
            let noting = acting.once("k", request, |tx| {
                tx.execute("INSERT INTO notes (body) VALUES ('a')", ())?;
                Ok::<_, OnceError>(
                    tx.query_row("SELECT count(*) FROM notes", (), |row| row.get::<_, i64>(0))?,
                )
            });
            runtime()
                .block_on(noting)
                .unwrap()
                .map_err(|e| e.to_string())
        };
        let noted = [note("{}"), note("{}"), note("{\"b\":1}")];
        let core = runtime()
            .block_on(writer.run(|store| store.once::<i64, OnceError>("k", "{}", |_| Ok(7))))
            .unwrap()
            .map_err(|e| e.to_string());
        assert_eq!(
            (noted, core),
            (
                [
                    Ok(1),
                    Ok(1),
                    Err(
                        "idempotency key \"layer:notes:once:k\" was already used for another request"
                            .to_owned()
                    )
                ],
                Ok(7)
            )
        );
    }

    #[test]
    fn credits_what_a_route_appends_for_an_agent_s_call_to_the_agent() {
        let dir = TempDir::new("layer-actor-agent");
        let writer = layered_store(&dir);
        let core = RouteCore::new(
            writer.clone(),
            writer.owner(LAYER.name).unwrap(),
            LAYER.name,
            Launcher::default(),
            Arc::from(Path::new("/config")),
        );
        let agent = AgentId::mint(1, [1; 16]);
        let status = runtime().block_on(keep(State(core), Extension(Caller(Some(agent.clone())))));
        assert_eq!(
            (status, actors(&writer)),
            (StatusCode::CREATED, vec![agent.as_str().to_owned()])
        );
    }

    const OTHERS: &[Migration] = &[Migration {
        name: "2026-12-13-others",
        sql: "CREATE TABLE others (id INTEGER PRIMARY KEY)",
        run: None,
    }];

    /// A writer on a store migrated for `LAYER` and a layer named `other` owning `others`.
    fn two_layered_store(dir: &TempDir) -> Writer {
        let path = dir.path().join("bazhen.db");
        let other = Segment {
            name: "other",
            owns: &["others"],
            adopts: &[],
            migrations: OTHERS,
            events: &[],
            attention: &[],
        };
        let store = bazhen_store::Store::open_layered(&path, &[LAYER.segment(), other]).unwrap();
        crate::writer::start(store, &path).unwrap().0
    }

    #[test]
    fn answers_a_key_the_core_answered_before_as_it_did_for_a_layer_adopting_a_core_table_alone() {
        const ADOPTING: Layer = Layer {
            owns: &["task_notes"],
            adopts: &["task_notes"],
            ..Layer::named("adopting")
        };
        let dir = TempDir::new("layer-adopted-keys");
        let path = dir.path().join("bazhen.db");
        let mut before = bazhen_store::Store::open_layered(&path, &[]).unwrap();
        before
            .write(|w| w.answered("k-1", "{}", &serde_json::json!({ "n": 1 })))
            .unwrap();
        drop(before);
        let store =
            bazhen_store::Store::open_layered(&path, &[LAYER.segment(), ADOPTING.segment()])
                .unwrap();
        let writer = crate::writer::start(store, &path).unwrap().0;
        let replayed = |layer: &'static str, request: &'static str| {
            let owner = writer.owner(layer).unwrap();
            let core = WorkCore::new(
                writer.clone(),
                owner,
                layer,
                Launcher::default(),
                Arc::default(),
            );
            runtime()
                .block_on(core.write(move |tx| {
                    Ok::<_, rusqlite::Error>(
                        tx.replay::<serde_json::Value>("k-1", request)
                            .map_err(|err| err.to_string()),
                    )
                }))
                .unwrap()
                .unwrap()
        };
        assert_eq!(
            [
                replayed("adopting", "{}"),
                replayed("adopting", "{\"other\":1}"),
                replayed("notes", "{}"),
            ],
            [
                Ok(Some(serde_json::json!({ "n": 1 }))),
                Err(OnceError::Conflict("k-1".to_owned()).to_string()),
                Ok(None),
            ],
            "a layer adopting a core table answers a key the core answered as it did, and \
             refuses it for another request; a layer adopting none meets none of the core's keys"
        );
    }

    #[test]
    fn answers_no_key_kept_as_a_layer_s_or_a_launch_s_to_a_layer_adopting_a_core_table() {
        const ADOPTING: Layer = Layer {
            owns: &["task_notes"],
            adopts: &["task_notes"],
            ..Layer::named("adopting")
        };
        let kept = [
            "layer:notes:once:k-1",
            "layer:notes:by:agent_0190a1b2c3d47abc8def0123456789ab:k-1",
        ];
        let dir = TempDir::new("layer-adopted-layer-keys");
        let path = dir.path().join("bazhen.db");
        let mut before = bazhen_store::Store::open_layered(&path, &[]).unwrap();
        for key in kept {
            before
                .write(|w| w.answered(key, "{}", &serde_json::json!({ "n": 1 })))
                .unwrap();
        }
        drop(before);
        let store =
            bazhen_store::Store::open_layered(&path, &[LAYER.segment(), ADOPTING.segment()])
                .unwrap();
        let writer = crate::writer::start(store, &path).unwrap().0;
        let owner = writer.owner("adopting").unwrap();
        let core = WorkCore::new(
            writer.clone(),
            owner,
            "adopting",
            Launcher::default(),
            Arc::default(),
        );
        let replayed = kept.map(|key| {
            runtime()
                .block_on(core.write(move |tx| {
                    Ok::<_, rusqlite::Error>(
                        tx.replay::<serde_json::Value>(key, "{}")
                            .map_err(|err| err.to_string()),
                    )
                }))
                .unwrap()
                .unwrap()
        });
        assert_eq!(
            replayed,
            [Ok(None), Ok(None)],
            "a key kept as another layer's or a launch's is no key the core took, so an adopting \
             layer giving it reads neither its answer nor that it was used"
        );
    }

    async fn made() -> StatusCode {
        StatusCode::CREATED
    }

    fn on_health(_: RouteCore) -> Routes {
        Routes::default().both("/health", get(made))
    }

    fn on_notes(_: RouteCore) -> Routes {
        Routes::default().socket_only("/notes", post(made))
    }

    #[test]
    fn refuses_a_layer_serving_a_path_the_core_or_an_earlier_layer_serves_naming_it() {
        let dir = TempDir::new("layer-clash");
        let writer = two_layered_store(&dir);
        let other = |routes| Layer {
            owns: &["others"],
            migrations: OTHERS,
            routes,
            ..Layer::named("other")
        };
        let refusals = [
            routes(
                &writer,
                &[LAYER, other(on_health)],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(drop),
            routes(
                &writer,
                &[LAYER, other(on_notes)],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(drop),
            routes(
                &writer,
                &[LAYER, Layer::named("ghost")],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(drop),
        ];
        assert_eq!(
            refusals,
            [
                Err("layer other's routes clash with the core's: Overlapping method route. \
                     Handler for `GET /health` already exists"
                    .to_owned()),
                Err(
                    "layer other's routes clash with an earlier layer's: Overlapping method route. \
                     Handler for `POST /notes` already exists"
                        .to_owned()
                ),
                Err("layer ghost isn't one its store opened with".to_owned()),
            ]
        );
    }

    fn opening(_: RouteCore) -> Routes {
        Routes::default()
            .both("/others/{id}", post(made))
            .both("/agents/{id}/{what}", get(made))
            .both("/notes/{id}", get(made))
            .socket_only("/devices/mine/revoke", post(made))
            .both("/kept/{id}", get(made))
            .both("/kept/mine", post(made))
    }

    #[test]
    fn opens_to_agents_only_a_path_a_layer_routes_on_its_method_that_no_other_route_takes_or_the_human_keeps()
     {
        let dir = TempDir::new("layer-agent-open");
        let writer = two_layered_store(&dir);
        let opened = |agent_open| {
            let other = Layer {
                owns: &["others"],
                migrations: OTHERS,
                routes: opening,
                agent_open,
                ..Layer::named("other")
            };
            routes(
                &writer,
                &[LAYER, other],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(|(_, open)| open.to_vec())
        };
        let refused =
            |what: &str, why: &str| Err(format!("layer other opens {what} to agents, {why}"));
        assert_eq!(
            [
                opened(&[("POST", "/others/{id}")]),
                opened(&[("GET", "/others/{id}")]),
                opened(&[("POST", "/others")]),
                opened(&[("POST", "/others/{*rest}")]),
                opened(&[("POST", "/devices/mine/revoke")]),
                opened(&[("GET", "/agents/{id}/{what}")]),
                opened(&[("GET", "/notes/{id}")]),
                opened(&[("GET", "/kept/{id}")]),
                opened(&[("GET", "/kept/{id}"), ("POST", "/kept/mine")]),
            ],
            [
                Ok(vec![("POST".to_owned(), "/v1/others/:id".to_owned())]),
                refused("GET /others/{id}", "which it doesn't route"),
                refused("POST /others", "which it doesn't route"),
                refused("POST /others/{*rest}", "a path the guard can't match"),
                refused("POST /devices/mine/revoke", "which only the human may use"),
                refused(
                    "GET /agents/{id}/{what}",
                    "where /v1/agents/{id}/rename serves some of its paths",
                ),
                refused(
                    "GET /notes/{id}",
                    "where /v1/notes/kept serves some of its paths",
                ),
                refused(
                    "GET /kept/{id}",
                    "where /v1/kept/mine serves some of its paths",
                ),
                Ok(vec![
                    ("GET".to_owned(), "/v1/kept/:id".to_owned()),
                    ("POST".to_owned(), "/v1/kept/mine".to_owned()),
                ]),
            ]
        );
    }

    #[test]
    fn opens_a_path_to_agents_for_one_layer_alone() {
        let dir = TempDir::new("layer-agent-open-twice");
        let writer = two_layered_store(&dir);
        let notes = Layer {
            agent_open: &[("POST", "/notes")],
            ..LAYER
        };
        let other = Layer {
            owns: &["others"],
            migrations: OTHERS,
            routes: opening,
            agent_open: &[("POST", "/notes")],
            ..Layer::named("other")
        };
        assert_eq!(
            routes(
                &writer,
                &[notes, other],
                &Launcher::default(),
                Path::new("/config")
            )
            .map(drop),
            Err("layer other opens POST /notes to agents, which it doesn't route".to_owned())
        );
    }

    fn unrooted(_: RouteCore) -> Routes {
        Routes::default().both("notes", get(made))
    }

    fn twice(_: RouteCore) -> Routes {
        Routes::default()
            .both("/others", get(made))
            .both("/others", get(made))
    }

    #[test]
    fn refuses_a_layer_whose_own_routes_cant_be_built_naming_it() {
        let dir = TempDir::new("layer-unbuilt");
        let writer = two_layered_store(&dir);
        let other = |routes| Layer {
            owns: &["others"],
            migrations: OTHERS,
            routes,
            ..Layer::named("other")
        };
        let refusals = [
            routes(
                &writer,
                &[LAYER, other(unrooted)],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(drop),
            routes(
                &writer,
                &[LAYER, other(twice)],
                &Launcher::default(),
                Path::new("/config"),
            )
            .map(drop),
        ];
        assert_eq!(
            refusals,
            [
                Err("layer other's routes can't be built: Paths must start with a `/`".to_owned()),
                Err(
                    "layer other's routes can't be built: Overlapping method route. Handler for \
                     `GET /others` already exists"
                        .to_owned()
                ),
            ]
        );
    }

    const SEGMENTS: &[bazhen_store::Segment] = &[LAYER.segment()];

    /// The agents, on a store opened with `LAYER`, `stub` serving their harness, and the handle of
    /// what `LAYER` starts, launching on them.
    fn launching(stub: &StubHarness) -> (Fixture, WorkCore) {
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            layers: SEGMENTS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
        (f, core)
    }

    /// A layer's own launch, its route's for a person, and that one's by an agent, each through a
    /// launcher that isn't as the launch says it was shown: whether it launched.
    #[test]
    fn holds_only_a_person_s_own_launch_to_the_launcher_they_were_shown() {
        let through = |key: &str, by: Option<AgentId>| Launch {
            launcher: LauncherName::parse("gateway"),
            launcher_digest: Some(crate::agents::tests::gateway_digest(&["another"])),
            by,
            ..launch(key)
        };
        let f = setup_with(Setup {
            harnesses: StubHarness::new(pull()).served_as(HarnessId::ClaudeCode),
            launchers: crate::agents::tests::gateway(&["wrapper"]),
            layers: SEGMENTS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let own = WorkCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            Arc::clone(&agents),
            Arc::default(),
        );
        let config = Arc::from(Path::new("/config"));
        let route = RouteCore::new(f.store.clone(), owner, LAYER.name, agents, config);
        let person = route.acting_for(&Caller(None));
        let by = launcher(&f, "k-0", None);
        runtime().block_on(async {
            let mut refused = Vec::new();
            for launched in [
                own.launch(through("k-1", None), keeping).await,
                person
                    .launch(through("k-2", Some(by.clone())), keeping)
                    .await,
                person.launch(through("k-3", None), keeping).await,
            ] {
                refused.push(matches!(
                    refusal(launched),
                    Some(AgentError::LauncherChanged(_))
                ));
            }
            assert_eq!(refused, [false, false, true]);
        });
    }

    #[test]
    fn keeps_a_layer_s_once_keys_apart_from_its_launches() {
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            layers: SEGMENTS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let acting = RouteCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            agents,
            Arc::from(Path::new("/config")),
        )
        .acting_for(&Caller(None));
        runtime()
            .block_on(acting.launch(launch("k-1"), |_, _| Ok::<_, OnceError>(())))
            .unwrap();
        let once = runtime()
            .block_on(acting.once("k-1", "{}", |_| Ok::<_, OnceError>(5)))
            .unwrap()
            .map_err(|e| e.to_string());
        assert_eq!(once, Ok(5));
    }

    fn launch(key: &str) -> Launch {
        Launch {
            idempotency_key: key.to_owned(),
            harness: HarnessId::ClaudeCode,
            cwd: "~/repo".to_owned(),
            project: None,
            name: None,
            cols: None,
            rows: None,
            compact_window_tokens: None,
            model: None,
            effort: None,
            permission_mode: None,
            session: None,
            launcher: None,
            launcher_digest: None,
            prompt: "Keep the notes short.".into(),
            labels: BTreeMap::new(),
            by: None,
            worktree: Worktree::Folder,
        }
    }

    /// `LAYER` with a hook on an agent's close and one on the daemon's start.
    const HOOKED: Layer = Layer {
        on_close: Some(noting_close),
        at_start: Some(noting_start),
        ..LAYER
    };

    const HOOKED_LAYERS: &[Layer] = &[HOOKED];

    /// The agent `noting_close` tells of each close.
    static CLOSE_TOLD: OnceLock<AgentId> = OnceLock::new();

    /// The agent `noting_start` tells of each start.
    static START_TOLD: OnceLock<AgentId> = OnceLock::new();

    /// Adds a note naming the event that recorded `agent` closed, tells `CLOSE_TOLD` that it
    /// closed, and appends `note.kept`.
    fn noting_close(tx: &LayerTx<'_>, agent: &AgentId, closed: u64) -> Result<Vec<u64>, HookError> {
        tx.execute(
            "INSERT INTO notes (body) VALUES (?)",
            [format!("closed:{closed}")],
        )?;
        let to = CLOSE_TOLD.get().ok_or("no agent to tell")?;
        tx.deliver(to, &format!("closed:{agent}"), "An agent closed.")?;
        Ok(vec![tx.append(&kept())?.id])
    }

    /// Adds a note and tells `START_TOLD` the daemon started, then fails on any start after the
    /// first.
    fn noting_start(tx: &StartTx<'_, '_>) -> Result<(), HookError> {
        let before: i64 = tx.query_row(
            "SELECT count(*) FROM notes WHERE body = 'started'",
            (),
            |row| row.get(0),
        )?;
        tx.execute("INSERT INTO notes (body) VALUES ('started')", ())?;
        let to = START_TOLD.get().ok_or("no agent to tell")?;
        tx.deliver(to, &format!("started:{before}"), "The daemon started.")?;
        if before > 0 {
            return Err("started before".into());
        }
        Ok(())
    }

    /// `LAYER` with a hook on what the human does to its items.
    const HEARING: Layer = Layer {
        on_attention: Some(noting_item),
        ..LAYER
    };

    /// Adds a note naming the item, what the human did to it and the event that recorded that, and
    /// tells its agent, appending `note.kept`; then fails for an item about the daemon's `peer`.
    fn noting_item(
        tx: &LayerTx<'_>,
        item: &AttentionItem,
        turn: AttentionTurn,
        event: u64,
    ) -> Result<Vec<u64>, HookError> {
        tx.execute(
            "INSERT INTO notes (body) VALUES (?)",
            [format!("{} {turn:?} {event}", item.id)],
        )?;
        tx.deliver(&item.agent, &format!("item:{event}"), "Seen to.")?;
        let appended = tx.append(&kept())?.id;
        if ITEM_FAILS.get() == Some(&item.agent) {
            return Err("this agent's fails".into());
        }
        Ok(vec![appended])
    }

    /// The agent whose items `noting_item` fails on.
    static ITEM_FAILS: OnceLock<AgentId> = OnceLock::new();

    /// A daemon with `HEARING`, and an item its layer raised about each of its agents, `to`, then
    /// `peer`.
    fn hearing() -> (crate::testing::Daemon, [AttentionId; 2]) {
        let d =
            crate::testing::Daemon::try_layered(crate::testing::pull(), 100, &[HEARING]).unwrap();
        let (to, peer) = (d.to.clone(), d.peer.clone());
        let raising = d.try_system(LAYER.name).unwrap();
        let raised = d
            .runtime
            .block_on(raising.write(move |tx| {
                Ok::<_, AppendError>([
                    tx.raise("note.stale", &to, "s")?,
                    tx.raise("note.stale", &peer, "s")?,
                ])
            }))
            .unwrap()
            .unwrap();
        (d, raised)
    }

    /// Has the human dismiss `item`, or open it again, under `key`: the status, and the events.
    fn turned(
        d: &crate::testing::Daemon,
        item: &str,
        turn: AttentionTurn,
        key: &str,
    ) -> (u16, Vec<u64>) {
        let shared = State(d.shared.clone());
        let id = PathId(item.to_owned());
        let body = Bytes::from(serde_json::json!({ "idempotencyKey": key }).to_string());
        d.runtime.block_on(async {
            let answer = match turn {
                AttentionTurn::Dismissed => crate::attention::dismiss(shared, id, body).await,
                AttentionTurn::Reopened => {
                    crate::needs::reopen(shared, id, None, HeaderMap::new(), body).await
                }
            };
            let status = answer.status().as_u16();
            let body = to_bytes(answer.into_body(), 1 << 20).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let ids = serde_json::from_value(body["eventIds"].clone()).unwrap_or_default();
            (status, ids)
        })
    }

    /// The notes `d`'s layer keeps, in order.
    fn notes_kept(d: &crate::testing::Daemon) -> Vec<String> {
        let owner = d.shared.store.owner(LAYER.name).unwrap();
        let reader = d.shared.store.reader().unwrap();
        reader
            .gated(owner, |gated| {
                gated.query_map("SELECT body FROM notes ORDER BY rowid", (), |row| {
                    row.get::<_, String>(0)
                })
            })
            .unwrap()
            .unwrap()
    }

    #[test]
    fn tells_a_layer_once_of_each_dismissal_and_undo_of_its_item_and_answers_the_events_it_adds() {
        let (d, [item, _]) = hearing();
        let mut notes = Vec::new();
        for (n, turn) in [
            AttentionTurn::Dismissed,
            AttentionTurn::Reopened,
            AttentionTurn::Dismissed,
        ]
        .into_iter()
        .enumerate()
        {
            let first = turned(&d, item.as_str(), turn, &format!("k-{n}"));
            let again = turned(&d, item.as_str(), turn, &format!("k-{n}"));
            assert_eq!(again, first);
            assert_eq!((first.0, first.1.len()), (200, 2), "{turn:?}: {first:?}");
            notes.push(format!("{item} {turn:?} {}", first.1[0]));
        }
        assert_eq!(
            (notes_kept(&d), d.handed_to()),
            (notes, vec![d.to.clone(); 3])
        );
    }

    #[test]
    fn keeps_what_the_human_did_to_an_item_and_nothing_of_its_layer_s_hook_where_that_fails() {
        let (d, [_, item]) = hearing();
        ITEM_FAILS.set(d.peer.clone()).unwrap();
        let said = crate::testing::Said::default();
        let hears = said.clone();
        // The hook runs on the store's thread, whose log is its own.
        let on_writer = d
            .shared
            .store
            .run(move |_| std::mem::forget(hears.logging()));
        d.runtime.block_on(on_writer).unwrap();
        let open = || {
            let reader = d.shared.store.reader().unwrap();
            let read = reader.reads().attention_item(item.as_str()).unwrap();
            read.unwrap().open
        };
        let dismissed = turned(&d, item.as_str(), AttentionTurn::Dismissed, "k-1");
        let after_dismissal = open();
        let reopened = turned(&d, item.as_str(), AttentionTurn::Reopened, "k-2");
        assert_eq!(
            (dismissed.0, after_dismissal, reopened.0, open()),
            (200, false, 200, true)
        );
        assert_eq!(
            (
                dismissed.1.len(),
                reopened.1.len(),
                notes_kept(&d),
                d.handed_to()
            ),
            (1, 1, vec![], vec![])
        );
        let log = "layer notes kept nothing of what it did as the human dismissed or reopened";
        assert_eq!((said.times(log), said.times("this agent's fails")), (2, 0));
    }

    #[test]
    fn tells_a_layer_nothing_of_a_core_item_or_where_the_daemon_runs_no_agents() {
        let (mut d, [item, _]) = hearing();
        let agent = d.to.clone();
        let core = d
            .runtime
            .block_on(d.shared.store.run(move |store| {
                store.write(|w| {
                    w.turn_failed(&agent, Some("overloaded"))?;
                    let open = w.reads().open_attention(agent.as_str())?;
                    let failed = open.into_iter().find(|i| i.kind.as_str() == "failed");
                    Ok::<_, AppendError>(failed.unwrap().id)
                })
            }))
            .unwrap()
            .unwrap();
        let of_core = turned(&d, core.as_str(), AttentionTurn::Dismissed, "k-1");
        d.shared.agents = None;
        let unserved = turned(&d, item.as_str(), AttentionTurn::Dismissed, "k-2");
        let undone = turned(&d, item.as_str(), AttentionTurn::Reopened, "k-3");
        assert_eq!(
            [of_core, unserved, undone].map(|(status, ids)| (status, ids.len())),
            [(200, 1); 3]
        );
        assert_eq!(notes_kept(&d), [] as [String; 0]);
    }

    fn closing(key: &str) -> CloseAgentRequest {
        CloseAgentRequest {
            idempotency_key: key.to_owned(),
            generation: 0,
            force: None,
            keep_shells: None,
            confirm_busy: None,
            confirmed_busy: None,
        }
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn runs_a_layer_s_hook_in_a_close_s_write_keeping_its_events_and_mail_or_none_of_it_where_it_fails()
     {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            layers: SEGMENTS,
            closing: HOOKED_LAYERS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
        let [first, told] = ["k-1", "k-2"].map(|key| {
            runtime()
                .block_on(core.launch(launch(key), keeping))
                .unwrap()
                .0
                .agent_id
        });
        CLOSE_TOLD.set(told.clone()).unwrap();
        f.handed();
        let close = |agent: &AgentId| {
            runtime()
                .block_on(
                    f.agents
                        .close(agent.as_str(), &closing(&format!("c-{agent}")), None),
                )
                .unwrap()
        };
        let closed = close(&first);
        let kept_id = f
            .store
            .reader()
            .unwrap()
            .reads()
            .last_event_id("note", &kept().entity_id, "note.kept")
            .unwrap();
        let after_first = (
            closed.event_ids.last().copied() == kept_id,
            notes_of(&f),
            f.handed(),
        );
        // Its hook tells the agent closing, which takes no mail, so the hook fails.
        let closed = close(&told);
        let after_told = (closed.agent_id == told, notes_of(&f), f.handed());
        assert_eq!(
            (after_first, after_told),
            ((true, 3, vec![told.clone()]), (true, 3, vec![]))
        );
    }

    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn gives_a_layer_s_hook_on_a_close_the_id_of_the_event_that_recorded_it() {
        bazhen_test_signal::require_sandbox().unwrap();
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            layers: SEGMENTS,
            closing: HOOKED_LAYERS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
        let [closing_one, told] = ["k-1", "k-2"].map(|key| {
            runtime()
                .block_on(core.launch(launch(key), keeping))
                .unwrap()
                .0
                .agent_id
        });
        CLOSE_TOLD.set(told).unwrap();
        runtime()
            .block_on(f.agents.close(
                closing_one.as_str(),
                &closing(&format!("c-{closing_one}")),
                None,
            ))
            .unwrap();
        let recorded = f
            .store
            .reader()
            .unwrap()
            .reads()
            .last_event_id("agent", closing_one.as_str(), "agent.closed")
            .unwrap();
        assert_eq!(
            last_note(&f),
            recorded.map(|id| format!("closed:{id}")),
            "the hook is given the id of the agent.closed event, not one of those after it"
        );
    }

    #[test]
    fn runs_a_layer_s_hook_on_a_close_in_the_write_that_records_its_agent_failed_to_start() {
        let stub = StubHarness::new(pull());
        let f = setup_with(Setup {
            harnesses: stub.served_as(HarnessId::ClaudeCode),
            layers: SEGMENTS,
            closing: HOOKED_LAYERS,
            ..Setup::default()
        });
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
        let (told, _) = runtime()
            .block_on(core.launch(launch("k-1"), keeping))
            .unwrap();
        CLOSE_TOLD.set(told.agent_id.clone()).unwrap();
        f.handed();
        f.fake()
            .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
        let refused = runtime()
            .block_on(core.launch(launch("k-2"), keeping))
            .is_err();
        let reads = f.store.reader().unwrap();
        let failed = reads
            .reads()
            .events(0, 1000)
            .unwrap()
            .into_iter()
            .rev()
            .find(|e| e.kind == "agent.failed")
            .map(|e| e.id);
        assert_eq!(
            (refused, last_note(&f), f.handed()),
            (
                true,
                failed.map(|id| format!("closed:{id}")),
                vec![told.agent_id]
            ),
            "an agent that failed to start has ended: its write runs the hook, given its event"
        );
    }

    #[test]
    fn runs_a_layer_s_hook_at_start_in_a_write_of_its_own_keeping_none_of_it_where_it_fails() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (launched, _) = runtime()
            .block_on(core.launch(launch("k-1"), keeping))
            .unwrap();
        START_TOLD.set(launched.agent_id.clone()).unwrap();
        f.handed();
        let start = || {
            runtime()
                .block_on(at_start(&f.store, HOOKED_LAYERS, Some(&f.agents)))
                .map(|()| (notes_of(&f), f.handed()))
        };
        let [first, again] = [start(), start()];
        assert_eq!(
            (first, again),
            (Ok((2, vec![launched.agent_id])), Ok((2, vec![])))
        );
    }

    /// `LAYER` with a hook at start that fails, saying words a person might have typed.
    const FAILING_AT_START: Layer = Layer {
        at_start: Some(failing_start),
        ..LAYER
    };

    fn failing_start(_: &StartTx<'_, '_>) -> Result<(), HookError> {
        Err("no task \"Fix the build\"".into())
    }

    #[test]
    fn logs_a_failed_start_hook_by_its_layer_s_name_and_never_its_error_s_words() {
        let stub = StubHarness::new(pull());
        let (f, _) = launching(&stub);
        let said = crate::testing::Said::default();
        let logging = said.logging();
        let started = runtime().block_on(at_start(&f.store, &[FAILING_AT_START], None));
        drop(logging);
        let text = said.text();
        assert_eq!(
            (
                started,
                text.contains("layer notes kept nothing of its start"),
                text.contains("Fix the build")
            ),
            (Ok(()), true, false)
        );
    }

    /// How a test's write of a layer's mail ended, when it didn't commit.
    #[derive(Debug, PartialEq, Eq)]
    enum Mailing {
        Undelivered(String),
        Sql,
        RolledBack,
    }

    impl From<rusqlite::Error> for Mailing {
        fn from(_: rusqlite::Error) -> Self {
            Self::Sql
        }
    }

    #[test]
    fn hands_a_layer_s_mail_over_once_its_write_or_launch_commits_and_none_of_one_that_rolls_back()
    {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (launched, _) = runtime()
            .block_on(core.launch(launch("k-1"), keeping))
            .unwrap();
        let agent = launched.agent_id;
        f.handed();
        let sent = |core: &WorkCore, key: &'static str, text: &'static str, keep: bool| {
            let agent = agent.clone();
            runtime()
                .block_on(core.write(move |tx| {
                    let sent = tx
                        .deliver(&agent, key, text)
                        .map_err(|e| Mailing::Undelivered(e.to_string()))?;
                    if keep {
                        Ok(sent.message_id)
                    } else {
                        Err(Mailing::RolledBack)
                    }
                }))
                .unwrap()
        };
        let first = sent(&core, "m-1", "Pick up the notes.", true);
        let again = sent(&core, "m-1", "Pick up the notes.", true);
        let after_first = f.handed();
        let back = sent(&core, "m-2", "Gone with its write.", false);
        let after_back = f.handed();
        let kept = sent(&core, "m-2", "Kept this time.", true);
        let after_kept = f.handed();
        let launched_with = |key: &'static str, keep: bool| {
            let to = agent.clone();
            let also = move |tx: &LayerTx<'_>, _: &AgentId| {
                tx.deliver(&to, key, "Another agent started.")
                    .map_err(|e| e.to_string())?;
                if keep {
                    Ok(())
                } else {
                    Err("rolled back".to_owned())
                }
            };
            let launched = runtime().block_on(core.launch(launch(key), also));
            (launched.is_ok(), f.handed())
        };
        let by_launch = [launched_with("k-2", true), launched_with("k-3", false)];
        let owner = f.store.owner(LAYER.name).unwrap();
        let idle = WorkCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            Launcher::default(),
            Arc::default(),
        );
        let unrun = sent(&idle, "m-3", "No agents run here.", true);
        assert_eq!(
            (
                (again == first, first.is_ok(), kept.is_ok() && kept != first),
                (after_first, back, after_back, after_kept),
                by_launch,
                unrun
            ),
            (
                (true, true, true),
                (
                    vec![agent.clone()],
                    Err(Mailing::RolledBack),
                    vec![],
                    vec![agent.clone()]
                ),
                [(true, vec![agent.clone()]), (false, vec![])],
                Err(Mailing::Undelivered(
                    "this daemon runs no terminals".to_owned()
                ))
            ),
            "a write's mail handed once, a repeat of its key queuing none, a rolled-back write's \
             none and its key free again; a launch's mail as its write's; no agents, no mail"
        );
    }

    /// Adds a note and appends `note.kept`, answering the event's id.
    fn keeping(tx: &LayerTx<'_>, _: &AgentId) -> Result<u64, AppendError> {
        tx.execute("INSERT INTO notes (body) VALUES ('kept')", ())
            .map_err(AppendError::from)?;
        tx.append(&kept()).map(|r| r.id)
    }

    #[test]
    fn raises_and_withdraws_its_own_kind_of_item_in_its_launch_s_write_and_no_core_kind() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (launched, raised) = runtime()
            .block_on(core.launch(launch("k-1"), |tx, agent| {
                let refused = tx.raise("escalation", agent, "s").is_err();
                tx.raise("note.stale", agent, "s").map(|id| (id, refused))
            }))
            .unwrap();
        let (id, refused_core_kind) = raised.unwrap();
        let agent = launched.agent_id;
        let escalation = bazhen_protocol::mail_events::AttentionOpened {
            agent_id: agent.clone(),
            summary: "s".to_owned(),
            asks: Vec::new(),
            kind: Some(bazhen_protocol::mail::AttentionKind::Escalation),
            task_id: None,
            message_id: None,
            tool_use_id: None,
            main_agent: true,
            detail: None,
        };
        let core_item = runtime()
            .block_on(
                f.store
                    .run(move |store| store.write(|w| w.open_attention(escalation))),
            )
            .unwrap()
            .unwrap()
            .0;
        let closes = runtime()
            .block_on(core.write(move |tx| {
                let refused = tx.withdraw(&core_item).is_err();
                tx.withdraw(&id).map(|_| refused)
            }))
            .unwrap()
            .unwrap();
        let reader = f.store.reader().unwrap();
        let open: Vec<String> = reader
            .reads()
            .open_attention(agent.as_str())
            .unwrap()
            .into_iter()
            .map(|item| item.kind.as_str().to_owned())
            .collect();
        assert_eq!(
            (refused_core_kind, closes, open),
            (true, true, vec!["escalation".to_owned()])
        );
    }

    #[test]
    fn files_an_agent_s_note_with_the_layer_s_own_event_as_its_headline_and_none_with_a_core_one() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (launched, noted) = runtime()
            .block_on(core.launch(launch("k-1"), |tx, agent| {
                let about = "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b";
                let kept = tx.append(&kept())?;
                // The store's first event is the core's.
                let core_refused = tx.note_agent(1, agent, about, "on a core event").is_err();
                tx.note_agent(kept.id, agent, about, "Kept it\nback")
                    .map(|()| core_refused)
            }))
            .unwrap();
        let rows = f
            .store
            .reader()
            .unwrap()
            .reads()
            .agent_list(bazhen_protocol::views::AgentListArgs::default(), None)
            .unwrap()
            .lists
            .agents;
        let headline: Vec<(String, Option<String>)> = rows
            .into_iter()
            .map(|row| (row.id.to_string(), row.headline.map(|h| h.text)))
            .collect();
        assert_eq!(
            (noted.unwrap(), headline),
            (
                true,
                vec![(launched.agent_id.to_string(), Some("Kept it".to_owned()))]
            )
        );
    }

    #[test]
    fn raises_an_item_saying_its_summary_on_one_line_and_none_saying_nothing_printable() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (_, raised) = runtime()
            .block_on(core.launch(launch("k-1"), |tx, agent| {
                let blank = tx.raise("note.stale", agent, " \u{200b}\n").is_err();
                tx.raise("note.stale", agent, "Note 4\nwent\u{7f}stale ")
                    .map(|_| blank)
            }))
            .unwrap();
        let reader = f.store.reader().unwrap();
        let said: Vec<serde_json::Value> = reader
            .reads()
            .events(0, 100)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "attention.opened")
            .map(|e| {
                serde_json::from_str::<serde_json::Value>(&e.payload).unwrap()["summary"].clone()
            })
            .collect();
        assert_eq!(
            (raised.unwrap(), said),
            (true, vec![serde_json::json!("Note 4 went stale")])
        );
    }

    #[test]
    fn raises_only_what_an_agent_asks_in_its_lines() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let said = "Go?\n\n- yes\n- no";
        let (_, raised) = runtime()
            .block_on(core.launch(launch("k-1"), |tx, agent| {
                let blank = tx
                    .raise_asked("note.stale", agent, "\n\u{200b}\n", Vec::new())
                    .is_err();
                tx.raise("note.stale", agent, said)?;
                tx.raise_asked("note.stale", agent, said, Vec::new())
                    .map(|_| blank)
            }))
            .unwrap();
        assert!(raised.unwrap());
        let events = f.store.reader().unwrap().reads().events(0, 100).unwrap();
        let summaries: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "attention.opened")
            .map(|e| {
                serde_json::from_str::<serde_json::Value>(&e.payload).unwrap()["summary"].clone()
            })
            .collect();
        assert_eq!(summaries, ["Go? - yes - no", said]);
    }

    /// The body of the newest note.
    fn last_note(f: &Fixture) -> Option<String> {
        let owner = f.store.owner(LAYER.name).unwrap();
        f.store
            .reader()
            .unwrap()
            .gated(owner, |gated| {
                gated
                    .query_row(
                        "SELECT body FROM notes ORDER BY rowid DESC LIMIT 1",
                        (),
                        |row| row.get(0),
                    )
                    .ok()
            })
            .unwrap()
    }

    fn notes_of(f: &Fixture) -> i64 {
        let owner = f.store.owner(LAYER.name).unwrap();
        f.store
            .reader()
            .unwrap()
            .gated(owner, |gated| {
                gated.query_row("SELECT count(*) FROM notes", (), |row| row.get(0))
            })
            .unwrap()
            .unwrap()
    }

    fn kinds_and_actors(f: &Fixture) -> Vec<(String, String)> {
        let reader = f.store.reader().unwrap();
        let events = reader.reads().events(0, 100).unwrap();
        events
            .into_iter()
            .filter(|e| e.kind.starts_with("agent.") || e.kind.starts_with("note."))
            .map(|e| (e.kind, e.actor))
            .collect()
    }

    #[test]
    fn launches_on_the_prompt_given_with_what_its_write_adds_in_the_same_transaction_once() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let [first, again] = [(); 2].map(|()| {
            runtime()
                .block_on(core.launch(launch("k-1"), keeping))
                .unwrap()
        });
        let started = stub.launches.lock().unwrap().clone();
        let filed = started
            .iter()
            .map(|l| std::fs::read_to_string(l.instructions_file.as_ref().unwrap()).unwrap())
            .collect::<Vec<_>>();
        let given = f
            .store
            .reader()
            .unwrap()
            .reads()
            .given_prompt(first.0.agent_id.as_str())
            .unwrap();
        assert_eq!(
            (
                started
                    .iter()
                    .map(|l| (l.instructions.clone(), l.instructions_changed))
                    .collect::<Vec<_>>(),
                filed,
                given,
                first.1.is_some(),
                again.0 == first.0,
                again.1,
                notes_of(&f),
                kinds_and_actors(&f),
            ),
            (
                vec![(Some("Keep the notes short.".to_owned()), false)],
                vec!["Keep the notes short.".to_owned()],
                Some("Keep the notes short.".to_owned()),
                true,
                true,
                None,
                1,
                vec![
                    ("agent.launched".to_owned(), "system".to_owned()),
                    ("note.kept".to_owned(), "system".to_owned()),
                    ("agent.running".to_owned(), "system".to_owned()),
                ],
            )
        );
    }

    /// `launch`, its agent named `named` in the launch's write, which keeps a note as it is named
    /// and another once it is recorded; answers the project it was told.
    async fn launch_naming(
        core: &ActingCore,
        launch: Launch,
        named: &'static str,
    ) -> Result<(LaunchAgentResponse, Option<String>), LaunchError<AppendError>> {
        let naming = move |tx: &LayerTx<'_>, project: &str| {
            tx.execute("INSERT INTO notes (body) VALUES (?)", [project])
                .map_err(AppendError::from)?;
            let project = project.to_owned();
            let also = move |tx: &LayerTx<'_>, agent: &AgentId| {
                keeping(tx, agent)?;
                Ok(project)
            };
            Ok(Naming {
                name: AgentName::parse(named).ok(),
                worktree: true,
                also,
            })
        };
        let launched = core.launch_named(launch, naming).await?;
        Ok((launched.answer, launched.wrote))
    }

    /// The names of the agents there are, in the order they were launched.
    fn names_of(f: &Fixture) -> Vec<String> {
        let reader = f.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .into_iter()
            .filter(|e| e.kind == "agent.launched")
            .map(|e| serde_json::from_str::<serde_json::Value>(&e.payload).unwrap())
            .map(|payload| payload["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn names_the_agent_in_the_write_that_records_it_once_told_its_project() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let core = ActingCore {
            handle: core.0,
            actor: LayerActor::User,
        };
        let [first, again] = [(); 2].map(|()| {
            let launch = Launch {
                project: Some(NameOrNone::Name("lark".to_owned())),
                ..launch("k-1")
            };
            runtime()
                .block_on(launch_naming(&core, launch, "T-1"))
                .unwrap()
        });
        assert_eq!(
            (
                names_of(&f),
                first.1,
                again.0 == first.0,
                again.1,
                notes_of(&f)
            ),
            (
                vec!["T-1".to_owned()],
                Some("lark".to_owned()),
                true,
                None,
                2
            )
        );
    }

    #[test]
    fn launches_nothing_and_keeps_nothing_its_naming_wrote_where_the_name_is_in_use() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let core = ActingCore {
            handle: core.0,
            actor: LayerActor::User,
        };
        let named = |key: &str| launch_naming(&core, launch(key), "T-1");
        runtime().block_on(named("k-1")).unwrap();
        let refused = refusal(runtime().block_on(named("k-2")));
        assert_eq!(
            (refused, names_of(&f).len(), notes_of(&f)),
            (Some(AgentError::NameTaken("T-1".to_owned())), 1, 2)
        );
    }

    #[test]
    fn hands_over_the_mail_its_naming_queued_once_the_launch_commits_and_none_of_one_refused() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let core = ActingCore {
            handle: core.0,
            actor: LayerActor::User,
        };
        let to = launcher(&f, "k-1", None);
        f.handed();
        let mailing = |key: &'static str| {
            let to = to.clone();
            let naming = move |tx: &LayerTx<'_>, _: &str| {
                tx.deliver(&to, key, "Another agent starts.")
                    .map_err(|e| e.to_string())?;
                let also = |_: &LayerTx<'_>, _: &AgentId| Ok::<(), String>(());
                Ok(Naming {
                    name: AgentName::parse("T-1").ok(),
                    worktree: false,
                    also,
                })
            };
            let launched = runtime().block_on(core.launch_named(launch(key), naming));
            (launched.is_ok(), f.handed())
        };
        assert_eq!(
            [mailing("k-2"), mailing("k-3")],
            [(true, vec![to.clone()]), (false, vec![])],
            "the second launch's name is in use"
        );
    }

    /// An agent the human launched in `~/repo`, in permission mode `mode`, for a layer's launch to
    /// be by.
    fn launcher(f: &Fixture, key: &str, mode: Option<PermissionMode>) -> AgentId {
        let asked = LaunchAgentRequest {
            permission_mode: mode,
            ..request(key)
        };
        runtime().block_on(f.launch(asked)).unwrap().agent_id
    }

    /// The agent that launched `agent`, as its launch recorded it, and its permission mode.
    fn launched_as(f: &Fixture, agent: &AgentId) -> (Option<String>, Option<PermissionMode>) {
        let reader = f.store.reader().unwrap();
        let reads = reader.reads();
        let event = reads
            .events(0, 1000)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == "agent.launched" && e.entity_id == agent.as_str())
            .unwrap();
        let payload: serde_json::Value = serde_json::from_str(&event.payload).unwrap();
        let launch = reads.agent_launch(agent.as_str()).unwrap().unwrap();
        (
            payload["launchedBy"].as_str().map(str::to_owned),
            launch.permission_mode,
        )
    }

    /// What the core refused a layer's launch with, if it refused it.
    fn refusal<T>(launched: Result<T, LaunchError<AppendError>>) -> Option<AgentError> {
        match launched {
            Err(LaunchError::Refused(Refused(err))) => Some(err),
            _ => None,
        }
    }

    #[test]
    fn launches_an_agent_by_another_as_its_own_in_its_mode_on_the_prompt_given() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let by = launcher(&f, "k-0", Some(PermissionMode::Plan));
        let ours = Launch {
            by: Some(by.clone()),
            ..launch("k-1")
        };
        let agent = runtime()
            .block_on(core.launch(ours, keeping))
            .unwrap()
            .0
            .agent_id;
        let instructions = stub
            .launches
            .lock()
            .unwrap()
            .last()
            .and_then(|l| l.instructions.clone());
        assert_eq!(
            (launched_as(&f, &agent), instructions),
            (
                (Some(by.as_str().to_owned()), Some(PermissionMode::Plan)),
                Some("Keep the notes short.".to_owned())
            )
        );
    }

    #[test]
    fn launches_by_an_agent_in_a_stricter_mode_it_picks_and_refuses_it_a_looser_one() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let by = launcher(&f, "k-0", Some(PermissionMode::Ask));
        let picking = |key: &str, mode| {
            let asked = Launch {
                by: Some(by.clone()),
                permission_mode: Some(mode),
                ..launch(key)
            };
            runtime().block_on(core.launch(asked, keeping))
        };
        let stricter = picking("k-1", PermissionMode::Plan).unwrap().0.agent_id;
        let before = f.types().len();
        let looser = refusal(picking("k-2", PermissionMode::AcceptEdits));
        assert_eq!(
            (launched_as(&f, &stricter).1, looser, f.types().len()),
            (
                Some(PermissionMode::Plan),
                Some(AgentError::Invalid(format!(
                    "{by} runs in permission mode ask, so it can't start an agent in \
                     acceptEdits, which is looser"
                ))),
                before
            )
        );
    }

    /// An agent in each mode a harness takes starts one on another harness, naming no mode or `auto`:
    /// the mode that one is in. None leaves it to the person's own settings, which may be looser, so
    /// only an agent in `auto` starts one so.
    #[test]
    fn launches_by_an_agent_in_auto_alone_are_in_no_mode_on_a_harness_that_lacks_it() {
        use HarnessId::{ClaudeCode, Codex};
        use PermissionMode::{AcceptEdits, Ask, Auto, Plan, ReadOnly};

        let by_mode = |on: HarnessId, mode: PermissionMode, names: Option<PermissionMode>| {
            let stub = StubHarness::new(pull());
            let f = setup_with(Setup {
                harnesses: [HarnessId::Codex, HarnessId::Opencode].into_iter().fold(
                    stub.served_as(HarnessId::ClaudeCode),
                    |all, id| {
                        all.and(
                            bazhen_core::server::ServerId::own(id),
                            Box::new(stub.clone()),
                        )
                    },
                ),
                layers: SEGMENTS,
                ..Setup::default()
            });
            let agents = Launcher::default();
            agents.get_or_init(|| Arc::clone(&f.agents));
            let owner = f.store.owner(LAYER.name).unwrap();
            let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
            let by = LaunchAgentRequest {
                harness: on,
                permission_mode: Some(mode),
                ..request("k-0")
            };
            let by = runtime().block_on(f.launch(by)).unwrap().agent_id;
            let asked = Launch {
                harness: HarnessId::Opencode,
                permission_mode: names,
                by: Some(by),
                ..launch("k-1")
            };
            let started = runtime().block_on(core.launch(asked, keeping)).unwrap();
            launched_as(&f, &started.0.agent_id).1
        };
        assert_eq!(
            [
                (ClaudeCode, Auto, None),
                (Codex, Auto, None),
                (ClaudeCode, Auto, Some(Auto)),
                (Codex, ReadOnly, None),
                (ClaudeCode, AcceptEdits, None),
                (ClaudeCode, Plan, None),
                (Codex, Ask, None),
            ]
            .map(|(on, mode, names)| by_mode(on, mode, names)),
            [
                None,
                None,
                None,
                Some(Plan),
                Some(AcceptEdits),
                Some(Plan),
                Some(Ask)
            ]
        );
    }

    #[test]
    fn launches_for_an_agent_s_call_only_as_that_agent_and_for_the_human_s_as_given() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let [caller, other] = ["k-0", "k-00"].map(|key| launcher(&f, key, None));
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let route = RouteCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            agents,
            Arc::from(Path::new("/config")),
        );
        let (agent, human) = (
            route.acting_for(&Caller(Some(caller.clone()))),
            route.acting_for(&Caller(None)),
        );
        let launched = |acting: &ActingCore, asked: Launch| {
            runtime()
                .block_on(acting.launch(asked, keeping))
                .map(|(answer, _)| answer.agent_id)
        };
        let as_itself = launched(&agent, launch("k-1")).unwrap();
        let naming_itself = launched(
            &agent,
            Launch {
                by: Some(caller.clone()),
                ..launch("k-5")
            },
        )
        .unwrap();
        let as_other = launched(
            &agent,
            Launch {
                by: Some(other.clone()),
                ..launch("k-2")
            },
        );
        let wider = launched(
            &agent,
            Launch {
                permission_mode: Some(PermissionMode::AcceptEdits),
                ..launch("k-3")
            },
        );
        let for_other = launched(
            &human,
            Launch {
                by: Some(other.clone()),
                ..launch("k-4")
            },
        )
        .unwrap();
        drop(core);
        assert_eq!(
            (
                launched_as(&f, &as_itself).0,
                launched_as(&f, &naming_itself).0,
                refusal(as_other),
                refusal(wider),
                launched_as(&f, &for_other).0,
            ),
            (
                Some(caller.as_str().to_owned()),
                Some(caller.as_str().to_owned()),
                Some(AgentError::Invalid(format!(
                    "an agent's call launches only as that agent, {caller}, not {other}"
                ))),
                Some(AgentError::Invalid(format!(
                    "{caller} was started in no permission mode, so for an agent it starts it \
                     can pick only plan or readOnly, not acceptEdits"
                ))),
                Some(other.as_str().to_owned()),
            )
        );
    }

    /// The handles acting for `caller`'s call and for the human's, on `f`'s agents.
    fn acting(f: &Fixture, caller: &AgentId) -> (ActingCore, ActingCore) {
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let route = RouteCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            agents,
            Arc::from(Path::new("/config")),
        );
        (
            route.acting_for(&Caller(Some(caller.clone()))),
            route.acting_for(&Caller(None)),
        )
    }

    /// Sends `words`, read as `text`, to `agent` under `key` in a write of `write`'s, answering
    /// the message's id or the refusal's words.
    fn sending<W>(
        write: W,
        agent: &AgentId,
        key: &'static str,
        (words, text): (&'static str, &'static str),
    ) -> Result<MessageId, String>
    where
        W: AsyncFnOnce(
            Box<dyn FnOnce(&LayerTx<'_>) -> Result<MessageId, Mailing> + Send>,
        ) -> Result<Result<MessageId, Mailing>, Unavailable>,
    {
        let agent = agent.clone();
        let job = Box::new(move |tx: &LayerTx<'_>| {
            tx.send(&agent, key, words, text)
                .map(|sent| sent.message_id)
                .map_err(|e| Mailing::Undelivered(e.to_string()))
        });
        match runtime().block_on(write(job)).unwrap() {
            Ok(id) => Ok(id),
            Err(Mailing::Undelivered(why)) => Err(why),
            Err(other) => panic!("{other:?}"),
        }
    }

    /// Who the stored message `id` is from, what it says, and the words it keeps.
    fn stored(f: &Fixture, id: &MessageId) -> (MessageSender, String, Option<String>) {
        let reader = f.store.reader().unwrap();
        let message = reader.reads().message(id.as_str()).unwrap().unwrap();
        (message.sender, message.body, message.words)
    }

    #[test]
    fn sends_the_words_of_whoever_its_call_is_from_as_theirs_once_per_key() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let [caller, to] = ["k-0", "k-00"].map(|key| launcher(&f, key, None));
        f.handed();
        let (agent, human) = acting(&f, &caller);
        let from_agent = sending(
            async |job| agent.write(job).await,
            &to,
            "s-1",
            ("Pick up the notes.", "From the agent: Pick up the notes."),
        )
        .unwrap();
        let again = sending(
            async |job| agent.write(job).await,
            &to,
            "s-1",
            ("Pick up the notes.", "From the agent: Pick up the notes."),
        );
        let after_agent = f.handed();
        let from_human = sending(
            async |job| human.write(job).await,
            &to,
            "s-2",
            ("Hello.", "To everyone: Hello."),
        )
        .unwrap();
        let after_human = f.handed();
        let from_system = sending(
            async |job| core.write(job).await,
            &to,
            "s-3",
            ("Hello.", "Hello."),
        );
        assert_eq!(
            (
                stored(&f, &from_agent),
                again,
                after_agent,
                stored(&f, &from_human),
                after_human,
                from_system,
            ),
            (
                (
                    MessageSender::Agent {
                        agent_id: caller.clone()
                    },
                    "From the agent: Pick up the notes.".to_owned(),
                    Some("Pick up the notes.".to_owned())
                ),
                Ok(from_agent.clone()),
                vec![to.clone()],
                (
                    MessageSender::Human,
                    "To everyone: Hello.".to_owned(),
                    Some("Hello.".to_owned())
                ),
                vec![to.clone()],
                Err(
                    "the system sends no one's words: Bazhen's own go as delivered mail".to_owned()
                ),
            ),
            "an agent's call sends as that agent and the human's as the human, each once per key; \
             the system sends no one's words"
        );
    }

    /// What an answer to an item of the layer's comes to in a write of `write`'s: whether its words
    /// were sent, and whether the item was closed.
    fn answering(write: &ActingCore, id: &AttentionId) -> (Option<MessageId>, bool) {
        let id = id.clone();
        let job = move |tx: &LayerTx<'_>| {
            let sent = tx.send_answering(&id, "a-1", "Yes.", "They say: Yes.").ok();
            let closed = tx.close_answered(&id).is_ok();
            Ok::<_, AppendError>((sent.map(|sent| sent.message_id), closed))
        };
        runtime().block_on(write.write(job)).unwrap().unwrap()
    }

    #[test]
    fn sends_and_closes_an_answer_to_its_item_in_the_human_s_call_and_in_no_agent_s() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let [caller, asker] = ["k-0", "k-00"].map(|key| launcher(&f, key, None));
        let by = asker.clone();
        let id = runtime()
            .block_on(core.write(move |tx| tx.raise("note.stale", &by, "Go?")))
            .unwrap()
            .unwrap();
        f.handed();
        let (agent, human) = acting(&f, &caller);
        let by_agent = answering(&agent, &id);
        let (sent, closed) = answering(&human, &id);
        let sent = sent.unwrap();
        let message = {
            let reader = f.store.reader().unwrap();
            reader.reads().message(sent.as_str()).unwrap().unwrap()
        };
        assert_eq!(
            (by_agent, closed, f.handed()),
            ((None, false), true, vec![asker])
        );
        assert_eq!(
            (message.sender, message.words, message.answers),
            (
                MessageSender::Human,
                Some("Yes.".to_owned()),
                Some(id.clone())
            )
        );
        assert_eq!(answering(&human, &id), (None, false));
    }

    /// Records `agent` lost, as the core does when its holder is.
    fn lose(f: &Fixture, agent: &AgentId) {
        let ended = agent.clone();
        runtime()
            .block_on(f.store.run(move |store| {
                store.write(|w| {
                    w.append(&bazhen_store::NewEvent::Agent {
                        agent: ended,
                        actor: "system".to_owned(),
                        change: bazhen_store::AgentChange::Lost,
                    })
                })
            }))
            .unwrap()
            .unwrap();
    }

    #[test]
    fn refuses_a_send_from_an_agent_not_open_to_itself_past_the_limit_or_on_a_key_s_other_request()
    {
        let stub = StubHarness::new(pull());
        let (f, _core) = launching(&stub);
        let [caller, to, lost] = ["k-0", "k-00", "k-000"].map(|key| launcher(&f, key, None));
        let unknown = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap();
        lose(&f, &lost);
        let (agent, _) = acting(&f, &caller);
        let (stranger, _) = acting(&f, &unknown);
        let (gone, _) = acting(&f, &lost);
        let long: &'static str = "x".repeat(MESSAGE_BODY_MAX_CHARS + 1).leak();
        // Each takes two UTF-16 units but is one character, so these are within a body's length.
        let astral: &'static str = "\u{1F600}".repeat(MESSAGE_BODY_MAX_CHARS / 2 + 1).leak();
        let first = sending(
            async |job| agent.write(job).await,
            &to,
            "s-1",
            ("Hi.", "Hi."),
        );
        let wide = sending(
            async |job| agent.write(job).await,
            &to,
            "s-5",
            (astral, astral),
        );
        let refused = [
            sending(
                async |job| stranger.write(job).await,
                &to,
                "s-2",
                ("Hi.", "Hi."),
            ),
            sending(
                async |job| gone.write(job).await,
                &to,
                "s-6",
                ("Hi.", "Hi."),
            ),
            sending(
                async |job| agent.write(job).await,
                &caller,
                "s-3",
                ("Hi.", "Hi."),
            ),
            sending(async |job| agent.write(job).await, &to, "s-4", (long, long)),
            sending(
                async |job| agent.write(job).await,
                &to,
                "s-1",
                ("Bye.", "Bye."),
            ),
            // The same text framing other words is another request.
            sending(
                async |job| agent.write(job).await,
                &to,
                "s-1",
                ("Yo.", "Hi."),
            ),
        ];
        let reader = f.store.reader().unwrap();
        let queued = reader
            .reads()
            .agent_messages(to.as_str(), 10)
            .unwrap()
            .len();
        assert_eq!(
            (
                first.is_ok(),
                wide.is_ok(),
                refused.map(Result::err),
                queued
            ),
            (
                true,
                true,
                [
                    Some(format!("no agent {unknown} that is open")),
                    Some(format!("no agent {lost} that is open")),
                    Some(Sending::ToSelf.to_string()),
                    Some(MESSAGE_BODY_RULE.to_owned()),
                    Some(
                        Sending::Once(OnceError::Conflict(format!(
                            "layer:{}:send:s-1",
                            LAYER.name
                        )))
                        .to_string()
                    ),
                    Some(
                        Sending::Once(OnceError::Conflict(format!(
                            "layer:{}:send:s-1",
                            LAYER.name
                        )))
                        .to_string()
                    ),
                ],
                2
            )
        );
    }

    #[test]
    fn launches_an_agent_of_its_own_for_each_agent_giving_one_key() {
        let stub = StubHarness::new(pull());
        let (f, _core) = launching(&stub);
        let [first, second] = ["k-0", "k-00"].map(|key| launcher(&f, key, None));
        let agents = Launcher::default();
        agents.get_or_init(|| Arc::clone(&f.agents));
        let owner = f.store.owner(LAYER.name).unwrap();
        let route = RouteCore::new(
            f.store.clone(),
            owner,
            LAYER.name,
            agents,
            Arc::from(Path::new("/config")),
        );
        let [by_first, by_second, again] = [&first, &second, &first].map(|by| {
            runtime()
                .block_on(
                    route
                        .acting_for(&Caller(Some(by.clone())))
                        .launch(launch("k-1"), keeping),
                )
                .unwrap()
                .0
                .agent_id
        });
        assert_eq!(
            (
                by_first != by_second,
                again == by_first,
                launched_as(&f, &by_first).0,
                launched_as(&f, &by_second).0,
            ),
            (
                true,
                true,
                Some(first.as_str().to_owned()),
                Some(second.as_str().to_owned()),
            ),
            "each agent's key its own, a repeat of it answered with its own launch"
        );
    }

    #[test]
    fn refuses_a_launch_by_an_agent_that_has_ended_and_answers_its_repeat_as_first() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let by = launcher(&f, "k-0", Some(PermissionMode::AcceptEdits));
        let launched = |key: &str| {
            runtime()
                .block_on(core.launch(
                    Launch {
                        by: Some(by.clone()),
                        ..launch(key)
                    },
                    keeping,
                ))
                .map(|(answer, _)| answer.agent_id)
        };
        let first = launched("k-1").unwrap();
        lose(&f, &by);
        assert_eq!(
            (launched("k-1").ok(), refusal(launched("k-2"))),
            (
                Some(first),
                Some(AgentError::Conflict(format!(
                    "{by} is lost, so it launches no agent"
                )))
            ),
            "a repeat answered as first, in the mode first launched in; a new launch refused"
        );
    }

    #[test]
    fn answers_a_repeat_of_an_agent_s_launch_still_starting_once_it_has_settled() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let by = launcher(&f, "k-0", None);
        let held = crate::terminals::fake::Held::shut();
        let holding = held.clone();
        f.fake().set(|state| state.hold_creates = Some(holding));
        let asked = || Launch {
            by: Some(by.clone()),
            ..launch("k-1")
        };
        let (first, again) = runtime().block_on(async {
            let tracker = TaskTracker::new();
            let run = |core: WorkCore, asked: Launch| {
                tracker.spawn(async move { core.launch(asked, keeping).await })
            };
            let first = run(core.clone(), asked());
            held.reached().await;
            let starting = f
                .store
                .reader()
                .unwrap()
                .reads()
                .events(0, 1000)
                .unwrap()
                .into_iter()
                .rev()
                .find(|e| e.kind == "agent.launched")
                .unwrap()
                .entity_id;
            let again = run(core.clone(), asked());
            // Until the repeat waits on the first's turn, or, held to no settling, has answered.
            while !f.agents.waits_on(&starting) && !again.is_finished() {
                tokio::task::yield_now().await;
            }
            held.go.add_permits(1);
            (first.await.unwrap().unwrap(), again.await.unwrap().unwrap())
        });
        assert_eq!((again.0, again.1), (first.0, None));
    }

    #[test]
    fn refuses_a_repeat_of_a_launch_s_key_with_another_prompt_as_another_request() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let other = Launch {
            prompt: "Keep the notes long.".into(),
            ..launch("k-1")
        };
        let [first, changed, same] = [launch("k-1"), other, launch("k-1")].map(|asked| {
            match runtime().block_on(core.launch(asked, keeping)) {
                Ok((answer, _)) => Ok(answer.agent_id),
                Err(LaunchError::Refused(refused)) => Err(refused.response().status()),
                Err(other) => panic!("{other:?}"),
            }
        });
        assert_eq!(
            (
                changed,
                same,
                stub.launches.lock().unwrap().len(),
                notes_of(&f)
            ),
            (Err(StatusCode::CONFLICT), first, 1, 1)
        );
    }

    fn labelled(pairs: &[(&str, &str)]) -> BTreeMap<LabelWord, LabelWord> {
        pairs
            .iter()
            .map(|(key, value)| {
                (
                    LabelWord::parse(key).unwrap(),
                    LabelWord::parse(value).unwrap(),
                )
            })
            .collect()
    }

    /// The labels the snapshot serves on the agent `id`, none for one it doesn't hold.
    fn labels_of(f: &Fixture, id: &AgentId) -> Option<BTreeMap<LabelWord, LabelWord>> {
        let view = bazhen_store::SnapshotView {
            host: "h".to_owned(),
            restart_holders: std::collections::HashMap::new(),
            shells_report: false,
            opening_give_up: None,
        };
        f.store
            .reader()
            .unwrap()
            .reads()
            .snapshot_with_agents(&view, &f.agents.view(), None)
            .unwrap()
            .agents
            .into_iter()
            .find(|agent| &agent.id == id)
            .map(|agent| agent.labels)
    }

    #[test]
    fn labels_the_agent_it_launches_as_given_and_a_human_s_launch_with_none() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let labels = labelled(&[("task", "t-1"), ("work.preset", "dev")]);
        let ours = Launch {
            labels: labels.clone(),
            ..launch("k-1")
        };
        let ours = runtime().block_on(core.launch(ours, keeping)).unwrap().0;
        let human = runtime()
            .block_on(f.launch(crate::agents::tests::request("k-2")))
            .unwrap();
        assert_eq!(
            (
                labels_of(&f, &ours.agent_id),
                labels_of(&f, &human.agent_id)
            ),
            (Some(labels), Some(BTreeMap::new()))
        );
    }

    #[test]
    fn labels_the_agent_it_launches_in_the_launch_s_write_beside_those_given() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let asked = Launch {
            labels: labelled(&[("role", "dev")]),
            ..launch("k-1")
        };
        let (launched, _) = runtime()
            .block_on(core.launch(asked, |tx, _| {
                tx.label_launched(&labelled(&[("task", "t-1")]))
            }))
            .unwrap();
        assert_eq!(
            labels_of(&f, &launched.agent_id),
            Some(labelled(&[("role", "dev"), ("task", "t-1")]))
        );
    }

    #[test]
    fn writes_none_of_the_labels_it_is_given_where_the_agent_has_one_s_key() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let asked = Launch {
            labels: labelled(&[("role", "dev")]),
            ..launch("k-1")
        };
        // Its write goes on past the refusal, and the key it has comes last of the three.
        let (launched, refused) = runtime()
            .block_on(core.launch(asked, |tx, _| {
                let given = labelled(&[("area", "web"), ("lane", "a"), ("role", "lead")]);
                Ok::<_, LabelError>(tx.label_launched(&given).is_err())
            }))
            .unwrap();
        assert_eq!(
            (refused, labels_of(&f, &launched.agent_id)),
            (Some(true), Some(labelled(&[("role", "dev")])))
        );
    }

    #[test]
    fn labels_its_agent_up_to_the_most_its_labels_take_and_no_further() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let (long, fits, over) = ("v".repeat(64), "k".repeat(18), "k".repeat(19));
        let asked = Launch {
            labels: labelled(&[("a", &long)]),
            ..launch("k-1")
        };
        let (key, value) = (fits.clone(), long.clone());
        let (launched, refused) = runtime()
            .block_on(core.launch(asked, move |tx, _| {
                let refused = tx.label_launched(&labelled(&[(&over, &value)]));
                tx.label_launched(&labelled(&[(&key, &value)]))?;
                Ok::<_, LabelError>(refused.map_err(|err| err.to_string()))
            }))
            .unwrap();
        let labels = labels_of(&f, &launched.agent_id).unwrap();
        assert_eq!(
            (
                refused,
                serde_json::to_string(&labels).unwrap().len(),
                labels
            ),
            (
                Some(Err(
                    "the launched agent can't be labelled: an agent's labels take at most 160 bytes"
                        .to_owned()
                )),
                160,
                labelled(&[("a", &long), (&fits, &long)])
            )
        );
    }

    #[test]
    fn launches_nothing_given_more_than_an_agent_s_labels_may_take() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let long = "v".repeat(64);
        let asked = Launch {
            labels: labelled(&[("a", &long), ("b", &long), ("c", &long)]),
            ..launch("k-1")
        };
        let refused = match runtime().block_on(core.launch(asked, keeping)) {
            Err(LaunchError::Refused(refused)) => refused.response().status(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            (refused, stub.launches.lock().unwrap().len(), notes_of(&f)),
            (StatusCode::BAD_REQUEST, 0, 0)
        );
    }

    #[test]
    fn refuses_to_label_in_a_write_that_launches_no_agent() {
        let stub = StubHarness::new(pull());
        let (_f, core) = launching(&stub);
        let refused = runtime()
            .block_on(core.write(|tx| tx.label_launched(&labelled(&[("task", "t-1")]))))
            .unwrap()
            .map_err(|err| err.to_string());
        assert_eq!(
            refused,
            Err("no agent to label: only the write that launches an agent labels it".to_owned())
        );
    }

    #[test]
    fn refuses_a_repeat_of_a_launch_s_key_with_other_labels_as_another_request() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let labelled_as = |value: &str| Launch {
            labels: labelled(&[("task", value)]),
            ..launch("k-1")
        };
        let [first, changed, same] = [labelled_as("t-1"), labelled_as("t-2"), labelled_as("t-1")]
            .map(
                |asked| match runtime().block_on(core.launch(asked, keeping)) {
                    Ok((answer, _)) => Ok(answer.agent_id),
                    Err(LaunchError::Refused(refused)) => Err(refused.response().status()),
                    Err(other) => panic!("{other:?}"),
                },
            );
        assert_eq!(
            (
                changed,
                same,
                stub.launches.lock().unwrap().len(),
                notes_of(&f)
            ),
            (Err(StatusCode::CONFLICT), first, 1, 1)
        );
    }

    #[test]
    fn refuses_a_launch_whose_own_key_starts_as_the_layer_s_once_keys_do() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let said = [
            "once:k-1",
            "deliver:k-1",
            "by:k-1",
            "send:k-1",
            "once",
            "k-1:once:",
        ]
        .map(
            |key| match runtime().block_on(core.launch(launch(key), keeping)) {
                Ok(_) => Ok(()),
                Err(LaunchError::Refused(refused)) => Err(refused.to_string()),
                Err(other) => panic!("{other:?}"),
            },
        );
        let refused = Err(LAYER_KEY_RULE.to_owned());
        assert_eq!(
            (said, stub.launches.lock().unwrap().len(), notes_of(&f)),
            (
                [
                    refused.clone(),
                    refused.clone(),
                    refused.clone(),
                    refused,
                    Ok(()),
                    Ok(())
                ],
                2,
                2
            )
        );
    }

    #[test]
    fn refuses_a_launch_whose_own_key_is_empty_or_longer_than_a_request_s_may_be() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let said = ["", &"k".repeat(201), &"k".repeat(200)].map(|key| {
            match runtime().block_on(core.launch(launch(key), keeping)) {
                Ok(_) => Ok(()),
                Err(LaunchError::Refused(refused)) => Err(refused.to_string()),
                Err(other) => panic!("{other:?}"),
            }
        });
        let refused = Err(LAYER_KEY_RULE.to_owned());
        assert_eq!(
            (said, stub.launches.lock().unwrap().len(), notes_of(&f)),
            ([refused.clone(), refused, Ok(())], 1, 1)
        );
    }

    #[test]
    fn records_and_starts_nothing_when_the_launch_s_own_write_refuses_it() {
        let stub = StubHarness::new(pull());
        let (f, core) = launching(&stub);
        let refused = runtime().block_on(core.launch(launch("k-1"), |tx, agent| {
            keeping(tx, agent)?;
            Err::<(), _>(AppendError::Refused {
                event: "note.kept",
                reason: "not this one".to_owned(),
            })
        }));
        assert!(
            matches!(refused, Err(LaunchError::Also(AppendError::Refused { .. }))),
            "{refused:?}"
        );
        assert_eq!(
            (
                kinds_and_actors(&f),
                notes_of(&f),
                stub.launches.lock().unwrap().len(),
                f.prompt_files(),
            ),
            (Vec::new(), 0, 0, Vec::<String>::new())
        );
    }

    #[test]
    fn answers_a_launch_unavailable_while_the_daemon_runs_no_agents() {
        let dir = TempDir::new("layer-no-agents");
        let writer = layered_store(&dir);
        let owner = writer.owner(LAYER.name).unwrap();
        let core = WorkCore::new(
            writer.clone(),
            owner,
            LAYER.name,
            Launcher::default(),
            Arc::default(),
        );
        let refused = runtime().block_on(core.launch(launch("k-1"), keeping));
        assert!(
            matches!(refused, Err(LaunchError::Unavailable)),
            "{refused:?}"
        );
        assert_eq!(actors(&writer), Vec::<String>::new());
    }

    #[test]
    fn launches_through_the_agents_the_daemon_starts_its_layers_on_and_none_without() {
        let stub = StubHarness::new(pull());
        let (f, _) = launching(&stub);
        let launches = [Some(&f.agents), None].map(|ran| {
            let agents = Launcher::default();
            let (token, tracker) = (CancellationToken::new(), TaskTracker::new());
            let (programs, plugins, presence) = Default::default();
            start(
                &f.store,
                &[LAYER],
                &agents,
                ran,
                (&programs, &plugins, &presence),
                &token,
                &tracker,
            )
            .unwrap();
            let owner = f.store.owner(LAYER.name).unwrap();
            let core = WorkCore::new(f.store.clone(), owner, LAYER.name, agents, Arc::default());
            let key = if ran.is_some() { "k-1" } else { "k-2" };
            match runtime().block_on(core.launch(launch(key), keeping)) {
                Ok(_) => "launched",
                Err(LaunchError::Unavailable) => "unavailable",
                Err(_) => "refused",
            }
        });
        assert_eq!(launches, ["launched", "unavailable"]);
    }

    #[test]
    fn says_no_word_of_a_launch_s_prompt_in_its_debug_or_its_refusal() {
        let stub = StubHarness::new(pull());
        let (_f, core) = launching(&stub);
        let codex = Launch {
            harness: HarnessId::Codex,
            ..launch("k-1")
        };
        let shown = format!("{codex:?}");
        let refused = runtime().block_on(core.launch(codex, keeping)).unwrap_err();
        let said = [shown.clone(), refused.to_string(), format!("{refused:?}")];
        assert!(shown.contains("prompt_len: 21"), "{shown}");
        assert_eq!(
            said.iter()
                .filter(|said| said.contains("notes short"))
                .collect::<Vec<_>>(),
            Vec::<&String>::new()
        );
    }
}
