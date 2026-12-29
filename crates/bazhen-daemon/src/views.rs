//! The human's views on `/v1/views`: each a body a builder reads from the store, sent whole when
//! an app opens it, then kept up to date by a pass that rebuilds every open view and sends each
//! subscription only what changed.
//!
//! A view's body carries what the human reads: agents' names, summaries, folders. None of it goes
//! anywhere but the human's app: not to a log line, an error's text or anything an agent reads.
//! What the views log is a view's name, its args key, the viewer's class, counts, sizes and an
//! error's kind.

mod computers;
mod config;
mod hub;
mod keys;
mod pass;
pub(crate) mod plugins;
mod programs;
pub(crate) mod route;
mod updates;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::views::{
    AGENT, AGENT_LIST, AGENT_NAMES, AgentArgs, AgentListArgs, AgentNamesArgs, BodyError, COMPUTERS,
    CONFIG, ComputersArgs, ConfigArgs, JsonObject, KEYS, KeysArgs, NEEDS_YOU, NeedsYouArgs,
    PLUGINS, PROGRAMS, PluginsArgs, ProgramsArgs, RECENT_FOLDERS, RecentFoldersArgs, SHELL,
    SHELL_LIST, ShellArgs, ShellListArgs, THEME, ThemeArgs, ThemeFields, ThemeLists, ThemeView,
    UPDATES, UpdatesArgs, ViewBody,
};
use bazhen_store::{AgentSources, AgentView, Kinds, Owner, Reader, Reads, ViewError, ViewerClass};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Notify;
use unicode_segmentation::UnicodeSegmentation as _;

pub(crate) use hub::Views;
pub(crate) use pass::follow;
pub(crate) use route::{one, socket};

use crate::attention::Inbox;
use crate::keys::Keys;
use crate::layer::{LayerBuild, LayerView, ViewReads};
use crate::routes::Shared;

/// A body larger than this, serialized, is not sent: its subscriptions are closed as too large.
const BODY_MAX_BYTES: usize = 1 << 20;

/// What a socket may hold written and not yet sent before whole views are held back, and
/// `changes` that would pass it dropped, their subscription owed its whole view instead: each
/// subscription is sent the whole view it is owed once the socket drains under half of it, and
/// while it owes one, no more than half of it of `changes` is queued.
const SOCKET_CAP_BYTES: usize = 256 << 10;

/// What a layer's view's body is held to at its largest, as JSON writes it: half the socket's cap,
/// under which a socket that owes it the whole view sends it as soon as it drains.
pub const VIEW_BUDGET_BYTES: usize = SOCKET_CAP_BYTES / 2;

/// What a socket may hold written and not yet sent at all: a frame that would take it past this
/// closes the socket, its queue dropped. A whole view is queued only under the cap, so an app
/// that reads is never near it, however many views it opens at once.
const SOCKET_MAX_BYTES: usize = 4 * BODY_MAX_BYTES;

/// The least time from one pass's start to the next's.
const PASS_EVERY: Duration = Duration::from_millis(50);

/// How often a pass runs with nothing else to start it, for what is read from files.
const TICK: Duration = Duration::from_secs(30);

/// A view the daemon serves: its name, how it reads its args, and its builder.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spec {
    pub(crate) name: &'static str,
    /// The args as the view reads them, each it takes named, so two that read alike are one
    /// instance; none for args it doesn't take.
    args: fn(&JsonObject) -> Option<JsonObject>,
    build: Build,
}

/// A core view's builder, given its args as it reads them and its viewer's class.
type CoreBuild = fn(Reads<'_>, &Inputs, &JsonObject, ViewerClass) -> Result<ViewBody, BuildError>;

/// How a view is built: by the core, from what it reads of the store and its inputs, or by a
/// layer, from what the layer owns alone.
#[derive(Debug, Clone, Copy)]
enum Build {
    Core(CoreBuild),
    Layer(LayerBuild, Owner),
}

impl Spec {
    /// A layer's `view`, read through the gate of what `owner` owns.
    fn layer(view: LayerView, owner: Owner) -> Self {
        Self {
            name: view.name,
            args: view.args,
            build: Build::Layer(view.build, owner),
        }
    }

    /// The core's builder of the view, which a pass runs with the core's others in one read;
    /// none for a layer's.
    const fn core(&self) -> Option<CoreBuild> {
        match self.build {
            Build::Core(build) => Some(build),
            Build::Layer(..) => None,
        }
    }
}

/// The core's views.
const CORE: &[Spec] = &[
    Spec {
        name: NEEDS_YOU,
        args: canonical::<NeedsYouArgs>,
        build: Build::Core(needs_you),
    },
    Spec {
        name: KEYS,
        args: canonical::<KeysArgs>,
        build: Build::Core(keys::build),
    },
    Spec {
        name: CONFIG,
        args: canonical::<ConfigArgs>,
        build: Build::Core(config::build),
    },
    Spec {
        name: COMPUTERS,
        args: canonical::<ComputersArgs>,
        build: Build::Core(computers::build),
    },
    Spec {
        name: PLUGINS,
        args: canonical::<PluginsArgs>,
        build: Build::Core(plugins::build),
    },
    Spec {
        name: PROGRAMS,
        args: canonical::<ProgramsArgs>,
        build: Build::Core(programs::build),
    },
    Spec {
        name: AGENT_LIST,
        args: canonical::<AgentListArgs>,
        build: Build::Core(agent_list),
    },
    Spec {
        name: AGENT_NAMES,
        args: canonical::<AgentNamesArgs>,
        build: Build::Core(agent_names),
    },
    Spec {
        name: AGENT,
        args: canonical::<AgentArgs>,
        build: Build::Core(agent),
    },
    Spec {
        name: SHELL_LIST,
        args: canonical::<ShellListArgs>,
        build: Build::Core(shell_list),
    },
    Spec {
        name: SHELL,
        args: canonical::<ShellArgs>,
        build: Build::Core(shell),
    },
    Spec {
        name: RECENT_FOLDERS,
        args: canonical::<RecentFoldersArgs>,
        build: Build::Core(recent_folders),
    },
    Spec {
        name: THEME,
        args: canonical::<ThemeArgs>,
        build: Build::Core(theme),
    },
    Spec {
        name: UPDATES,
        args: canonical::<UpdatesArgs>,
        build: Build::Core(updates::build),
    },
];

/// What a builder reads besides the store: what the hooks hold for each open item, the event
/// types the store's events may have, the human's key bindings, what applies the config file, and
/// what the daemon holds of its agents and shells, read as each view is built.
pub(crate) struct Inputs {
    inbox: Inbox,
    kinds: Arc<Kinds>,
    keys: Arc<Keys>,
    programs: Arc<crate::programs::Programs>,
    plugins: Arc<crate::plugins::Plugins>,
    lines: crate::away::Lines,
    applier: Option<Arc<crate::in_force::Applier>>,
    own: Option<Arc<crate::approver::Own>>,
    host: Arc<str>,
    shells: Option<Arc<crate::shells::Shells>>,
    agents: Option<Arc<crate::agents::Agents>>,
    files: Option<Arc<crate::files::Tree>>,
    updates: Arc<crate::updates::Updates>,
}

/// The inputs by what they are, not what they hold.
impl std::fmt::Debug for Inputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inputs").finish_non_exhaustive()
    }
}

impl Inputs {
    /// Inputs reading `kinds`, with no item held, no shells and no agents.
    #[cfg(test)]
    pub(crate) fn bare(kinds: Arc<Kinds>) -> Self {
        Self {
            inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
            kinds,
            keys: Arc::default(),
            programs: Arc::default(),
            plugins: Arc::default(),
            lines: crate::away::Lines::default(),
            applier: None,
            own: None,
            host: Arc::from("testhost"),
            shells: None,
            agents: None,
            files: None,
            updates: Arc::default(),
        }
    }

    pub(crate) fn of(shared: &Shared) -> Self {
        let kinds = shared.store.kinds();
        Self {
            inbox: Inbox(Arc::clone(&shared.hooks.approvals), Arc::clone(&kinds)),
            kinds,
            keys: Arc::clone(&shared.keys),
            programs: Arc::clone(&shared.programs),
            plugins: Arc::clone(&shared.plugins),
            lines: shared.lines.clone(),
            applier: shared.applier.clone(),
            own: shared.own.clone(),
            host: Arc::clone(&shared.host),
            shells: shared.shells.clone(),
            agents: shared.agents.clone(),
            files: shared.files.clone(),
            updates: Arc::clone(&shared.updates),
        }
    }
}

/// Why a view couldn't be built, by its kind: never a row's content.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BuildError {
    #[error(transparent)]
    Store(#[from] ViewError),
    #[error("the view isn't a body: {0}")]
    Body(BodyError),
    #[error("the view doesn't serialize as fields and lists")]
    Shape,
    #[error("the args don't read as the view's")]
    Args,
    #[error("the view's builder ended")]
    Ended,
    /// A layer's builder panicked: in a build that unwinds, only its instance closes; the
    /// daemon as it ships aborts on a panic, so a builder must not panic.
    #[error("the layer's builder panicked")]
    Panicked,
    #[error("the view shows nothing the store has")]
    NotFound,
    #[error("the daemon holds no agents to show")]
    NoAgents,
}

impl From<rusqlite::Error> for BuildError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Store(err.into())
    }
}

/// `spec`'s body with `args`, for `viewer`, read in one transaction of `reader`'s, with the event
/// it is as of: a core view's through the core's reads, a layer's through its gate.
fn build(
    reader: &Reader,
    spec: Spec,
    inputs: &Inputs,
    args: &JsonObject,
    viewer: ViewerClass,
) -> rusqlite::Result<(u64, Result<ViewBody, BuildError>)> {
    match spec.build {
        Build::Core(core) => reader
            .reads()
            .as_of(|at, reads| (at, core(reads, inputs, args, viewer))),
        Build::Layer(layered, owner) => reader.gated(owner, |gated| {
            let at = gated.reads().latest_event_id()?;
            let built = catch_unwind(AssertUnwindSafe(|| layered(ViewReads::new(gated), args)));
            let body = built
                .map_err(|_| BuildError::Panicked)
                .and_then(|built| built.map_err(BuildError::Store))
                .and_then(|built| built.ok_or(BuildError::NotFound))
                .and_then(|body| body_of(&body));
            Ok((at, body))
        })?,
    }
}

/// The core's view `name` with `args`, for the owner.
#[cfg(test)]
pub(crate) fn built(
    reader: &Reader,
    name: &str,
    inputs: &Inputs,
    args: &Value,
) -> Result<ViewBody, BuildError> {
    let spec = CORE.iter().find(|spec| spec.name == name);
    let (spec, args) = spec.zip(args.as_object()).ok_or(BuildError::Args)?;
    let args = (spec.args)(args).ok_or(BuildError::Args)?;
    build(reader, *spec, inputs, &args, ViewerClass::Owner)?.1
}

/// `args` as `A` reads them and writes them back, every field named; none for args it refuses or
/// one it doesn't take.
pub(crate) fn canonical<A: DeserializeOwned + Serialize>(args: &JsonObject) -> Option<JsonObject> {
    let read = serde_json::from_value::<A>(Value::Object(args.clone())).ok()?;
    let Ok(Value::Object(canonical)) = serde_json::to_value(read) else {
        return None;
    };
    args.keys()
        .all(|name| canonical.contains_key(name))
        .then_some(canonical)
}

/// `text` cut to `max_bytes` as JSON writes it, at a grapheme's edge, each control character a
/// space: text one row of a view shows, which may be anything a person or an agent wrote.
#[must_use]
pub fn row_text(text: &str, max_bytes: usize) -> String {
    let mut cut = String::new();
    let mut written = 0;
    for grapheme in text.graphemes(true) {
        let grapheme: String = grapheme
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        written += grapheme.len() + grapheme.matches(['"', '\\']).count();
        if written > max_bytes {
            break;
        }
        cut.push_str(&grapheme);
    }
    cut
}

/// `view`, a view's typed body, as the body the frames carry.
fn body_of(view: &impl Serialize) -> Result<ViewBody, BuildError> {
    let Ok(Value::Object(mut whole)) = serde_json::to_value(view) else {
        return Err(BuildError::Shape);
    };
    let (Some(Value::Object(fields)), Some(Value::Object(lists))) =
        (whole.remove("fields"), whole.remove("lists"))
    else {
        return Err(BuildError::Shape);
    };
    let lists = lists
        .into_iter()
        .map(|(name, rows)| {
            let Value::Array(rows) = rows else {
                return Err(BuildError::Shape);
            };
            let rows = rows.into_iter().map(|row| match row {
                Value::Object(row) => Ok(row),
                _ => Err(BuildError::Shape),
            });
            Ok((name, rows.collect::<Result<Vec<_>, _>>()?))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    ViewBody::new(fields, lists).map_err(BuildError::Body)
}

pub(crate) fn needs_you(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    viewer: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<NeedsYouArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let mut view = reads.needs_you(viewer, args, &inputs.kinds, &inputs.inbox)?;
    (view.fields.approver_by, view.fields.approver_problem) =
        crate::approver::shown(inputs.own.as_ref());
    view.fields.approver_harness = inputs.own.as_ref().map(|own| own.harness());
    let served = inputs.files.as_deref().and_then(crate::files::Tree::folder);
    view.fields.files_folder = served.map(str::to_owned);
    body_of(&view)
}

fn agent_list(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<AgentListArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let agents = inputs.agents.as_ref().map(crate::agents::Agents::view);
    body_of(&reads.agent_list(args, agents.as_ref().map(|agents| agents as &dyn AgentView))?)
}

fn agent(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<AgentArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let Some(agents) = &inputs.agents else {
        return Err(BuildError::NoAgents);
    };
    let snapshot = crate::routes::snapshot_view(&inputs.host, inputs.shells.as_deref());
    let sources = AgentSources {
        snapshot: &snapshot,
        agents: &agents.view(),
        kinds: &inputs.kinds,
        attention: &inputs.inbox,
    };
    body_of(&reads.agent(&args, sources)?.ok_or(BuildError::NotFound)?)
}

fn agent_names(
    reads: Reads<'_>,
    _: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<AgentNamesArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    body_of(&reads.agent_names(&args)?)
}

fn shell_list(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<ShellListArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let snapshot = crate::routes::snapshot_view(&inputs.host, inputs.shells.as_deref());
    body_of(&reads.shell_list(args, &snapshot)?)
}

fn recent_folders(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<RecentFoldersArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let worktrees = inputs
        .agents
        .as_ref()
        .map(|agents| agents.worktrees().root());
    body_of(&reads.recent_folders(args, &worktrees.unwrap_or_default())?)
}

fn shell(
    reads: Reads<'_>,
    inputs: &Inputs,
    args: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let args = serde_json::from_value::<ShellArgs>(Value::Object(args.clone()))
        .map_err(|_| BuildError::Args)?;
    let snapshot = crate::routes::snapshot_view(&inputs.host, inputs.shells.as_deref());
    body_of(
        &reads
            .shell_page(&args, &snapshot)?
            .ok_or(BuildError::NotFound)?,
    )
}

fn theme(
    reads: Reads<'_>,
    _: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    let themed = reads.themed()?;
    body_of(&ThemeView {
        fields: ThemeFields {
            theme: themed.chosen,
            look: themed.look,
            colours: reads.drawn()?.colours,
        },
        lists: ThemeLists {},
    })
}

/// What starts a pass when state a view shows changes with no event: one the pass waits on, which
/// anything may nudge. Nudges while a pass runs fold into one more after it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Nudge(Arc<Notify>);

impl Nudge {
    pub(crate) fn nudge(&self) {
        self.0.notify_one();
    }

    pub(crate) async fn nudged(&self) {
        self.0.notified().await;
    }

    /// Whether this was nudged since it was last asked or awaited.
    #[cfg(test)]
    pub(crate) fn was_nudged(&self) -> bool {
        use std::future::Future as _;
        let mut nudged = std::pin::pin!(self.nudged());
        nudged
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_ready()
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::views::JsonObject;
    use serde_json::json;

    use super::canonical;

    fn object(value: serde_json::Value) -> JsonObject {
        match value {
            serde_json::Value::Object(object) => object,
            _ => JsonObject::new(),
        }
    }

    #[test]
    fn builds_no_agent_page_while_the_daemon_holds_no_agents_as_unavailable_not_not_found() {
        let dir = crate::testing::TempDir::new("views-no-agents");
        let store = bazhen_store::Store::open(&dir.path().join("bazhen.db")).unwrap();
        let inputs = super::Inputs::bare(store.kinds());
        let args = object(json!({ "id": "agent_0190a1b2c3d47abc8def0123456789a1" }));
        let built = super::agent(
            store.reads(),
            &inputs,
            &args,
            bazhen_store::ViewerClass::Owner,
        );
        assert!(
            matches!(built, Err(super::BuildError::NoAgents)),
            "{built:?}"
        );
    }

    #[test]
    fn names_the_folder_whose_files_are_served_in_what_needs_the_human_and_none_where_none_is() {
        let dir = crate::testing::TempDir::new("views-files");
        let store = bazhen_store::Store::open(&dir.path().join("bazhen.db")).unwrap();
        let bare = || super::Inputs::bare(store.kinds());
        let writers = bazhen_fs_trust::Writers::Owner;
        let tree = crate::files::Tree::new("/home/dev/files".into(), 1000, writers);
        let served = super::Inputs {
            files: Some(std::sync::Arc::new(tree)),
            ..bare()
        };
        let said = [served, bare()].map(|inputs| {
            let owner = bazhen_store::ViewerClass::Owner;
            let built = super::needs_you(store.reads(), &inputs, &JsonObject::new(), owner);
            let body = serde_json::to_value(built.unwrap()).unwrap();
            body.pointer("/fields/filesFolder").cloned()
        });
        assert_eq!(said, [Some(json!("/home/dev/files")), None]);
    }

    #[test]
    fn reads_two_args_alike_as_one_and_refuses_args_a_view_doesnt_take() {
        let read = [
            json!({}),
            json!({ "closed": 0 }),
            json!({ "closed": 20 }),
            json!({ "closed": 10 }),
            json!({ "closed": 20, "open": 1 }),
            json!({ "closed": "20" }),
        ]
        .map(|args| {
            canonical::<bazhen_protocol::views::NeedsYouArgs>(&object(args))
                .map(serde_json::Value::Object)
        });
        assert_eq!(
            read,
            [
                Some(json!({ "closed": 0 })),
                Some(json!({ "closed": 0 })),
                Some(json!({ "closed": 20 })),
                None,
                None,
                None,
            ]
        );
    }
}
