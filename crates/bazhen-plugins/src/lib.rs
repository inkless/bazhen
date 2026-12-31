//! The plugins the human keeps, each a folder with a `plugin.toml` and its scripts: in the config
//! directory's `plugins`, or where `[plugins]` in `config.toml` says. They are read beside the
//! daemon's start and again once a Reload was applied, and what a reading found is said in the log
//! where it differs from the one before. What runs is the daemon's own copy of what a paired device
//! confirmed ([`crate::own_copy`]), until it confirms a change or stops it.

mod asked;
mod confirm;
mod folder;
mod own_copy;
mod part;
mod rows;
mod runs;
#[cfg(test)]
mod testing;
pub mod toml;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bazhen_client::errno_name;
use bazhen_protocol::plugins::{PLUGIN_NAME_MAX, PLUGINS_WAITING_MAX, is_plugin_name};
use bazhen_protocol::views::PluginRun;
use bazhen_store::ConfirmedPlugin;
use tokio::sync::{Notify, oneshot};
use tokio_util::sync::CancellationToken;

use crate::config::{NamedPlugins, PROGRAMS_DO_NOTHING, under_home};
use crate::env::Env;
use crate::in_force::Live;
use crate::nudge::Nudge;
use crate::own_copy::Copies;
use crate::writer::Writer;
use asked::Asks;
pub use asked::{Asked, Ended, Stands, Wanted};
use bazhen_core::text::printable;
pub use confirm::PluginError;
pub use folder::called_filled;
use folder::{ABOUT, Plugin, fingerprint};
pub use part::{ALERTS, LeadsTo, Placing, PluginPart};
use toml::{Part, parse};
pub use view::{Unshown, view};

pub use own_copy::{Outcome, Turn, failure};

pub(crate) use bazhen_config::{config, env, in_force, private_dir};
pub(crate) use bazhen_store::{nudge, writer};

pub use crate::config::PLUGINS_FOLDER as FOLDER;

/// What one reading of every plugin's folder found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// By name: the first [`PLUGINS_WAITING_MAX`] that were never confirmed, and each that was.
    plugins: BTreeMap<String, Entry>,
    /// How many more there are that were never confirmed.
    more: usize,
    /// What is wrong with the folder of plugins, or with `[plugins]` itself.
    problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// What the plugin holds, or why it can't be used.
    read: Result<Plugin, String>,
    /// Whether the folder of plugins has one of its name too, which isn't used.
    beside: bool,
    /// Whether there is no folder where the plugin should be.
    is_missing: bool,
    /// Whether the folder of plugins or `config.toml` has its name at all, if only as a link that
    /// leads nowhere.
    is_named: bool,
}

/// The names in the folder of plugins `dir` that can be plugins', and what is wrong with it.
fn names_in(dir: &Path) -> (BTreeSet<String>, Option<String>) {
    let mut names = BTreeSet::new();
    let unread = |err: &std::io::Error| format!("can't read {FOLDER}/: {}", errno_name(err));
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (names, None),
        Err(err) => return (names, Some(unread(&err))),
    };
    let mut misnamed = 0;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => return (names, Some(unread(&err))),
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // A file beside the plugins, such as a README, is none. A link that leads nowhere may be one.
        if name.starts_with('.') || entry.path().is_file() {
            continue;
        }
        if is_plugin_name(&name) {
            names.insert(name.into_owned());
        } else if entry.path().is_dir() {
            misnamed += 1;
        }
    }
    let problem = (misnamed > 0).then(|| {
        format!(
            "{misnamed} of the folders in {FOLDER}/ can't be used for their names: a name is 1 to \
             {PLUGIN_NAME_MAX} of a-z, 0-9 and -"
        )
    });
    (names, problem)
}

/// Where plugins are looked for.
#[derive(Clone, Copy)]
pub(crate) struct Places<'a> {
    /// The folder of plugins.
    pub(crate) dir: &'a Path,
    /// What `~/` leads to.
    pub(crate) home: &'a Path,
    /// Those in `config.toml`, whose folder there counts over one of the same name in `dir`.
    pub(crate) named: &'a NamedPlugins,
    /// The parts a plugin may have.
    pub(crate) parts: &'a [PluginPart],
    /// Where a page of one leads.
    pub(crate) place: folder::Place<'a>,
}

/// The plugins a device confirmed or stopped, by name: whether it stopped them.
type Decided = BTreeMap<String, bool>;

impl Places<'_> {
    /// Reads the plugin `name`.
    fn one(&self, name: &str) -> Entry {
        let there = self.dir.join(name);
        // One that can't be looked at is there: reading it says why it can't be used.
        let is_there = match std::fs::symlink_metadata(&there) {
            Ok(_) => !there.is_file(),
            Err(err) => err.kind() != std::io::ErrorKind::NotFound,
        };
        let is_named = is_there || self.named.named.contains_key(name);
        let entry = |read, beside, is_missing| Entry {
            read,
            beside,
            is_missing,
            is_named,
        };
        let plugin = match self.named.named.get(name).map(Result::as_ref).transpose() {
            Err(why) => {
                let why = format!("[{FOLDER}.{name}] in config.toml: {why}");
                return entry(Err(why), false, false);
            }
            Ok(plugin) => plugin,
        };
        let elsewhere = plugin.and_then(|plugin| plugin.folder.as_deref());
        if elsewhere.is_none() && !is_there {
            let why = if plugin.is_some() {
                format!(
                    "there is no {FOLDER}/{name}, and [{FOLDER}.{name}] in config.toml names no folder"
                )
            } else {
                format!("there is no {FOLDER}/{name}")
            };
            return entry(Err(why), false, true);
        }
        let folder = elsewhere.map_or(there, |folder| under_home(self.home, folder));
        let is_missing =
            std::fs::metadata(&folder).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
        let pages = plugin.map_or(&[][..], |plugin| &plugin.pages);
        let read = folder::plugin_in(name, &folder, pages, self.parts, self.place);
        entry(read, elsewhere.is_some() && is_there, is_missing)
    }

    /// Reads every plugin that is listed: those `decided` on, but for a stopped one whose folder is
    /// gone, and the first others.
    fn find(&self, decided: &Decided) -> Found {
        let (there, problem) = names_in(self.dir);
        let all: BTreeSet<&String> = there.iter().chain(self.named.named.keys()).collect();
        let (waiting, more): (Vec<_>, Vec<_>) = all
            .into_iter()
            .filter(|name| !decided.contains_key(*name))
            .enumerate()
            .partition(|(at, _)| *at < PLUGINS_WAITING_MAX);
        let listed = waiting
            .into_iter()
            .map(|(_, name)| name)
            .chain(decided.keys());
        let plugins = listed.map(|name| (name.clone(), self.one(name)));
        Found {
            plugins: plugins
                .filter(|(name, entry)| !(entry.is_missing && decided.get(name) == Some(&true)))
                .collect(),
            more: more.len(),
            problems: self
                .named
                .problem
                .clone()
                .into_iter()
                .chain(problem)
                .chain(
                    self.named
                        .has_programs
                        .then(|| format!("[programs] in config.toml: {PROGRAMS_DO_NOTHING}")),
                )
                .collect(),
        }
    }
}

/// What a device confirmed of a plugin, as this Bazhen reads it.
#[derive(Debug)]
struct Held {
    confirmed: ConfirmedPlugin,
    /// Its title and its parts, or why it doesn't run.
    read: Result<(String, Vec<Part>), WontRun>,
    /// Where its pages lead, of those that can be used, as they did when it was read last.
    places: Vec<String>,
}

/// Why a confirmed plugin doesn't run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum WontRun {
    /// It isn't what was confirmed.
    #[error("Bazhen's record of what you confirmed was changed. Read it and confirm it again")]
    Altered,
    /// This Bazhen doesn't take it, as after an update that raised the number of the rules.
    #[error("{0}")]
    Unfit(String),
}

impl Held {
    fn of(confirmed: ConfirmedPlugin, parts: &[PluginPart]) -> Self {
        let read = if fingerprint(&confirmed.plugin) == confirmed.fingerprint {
            let about = confirmed.plugin.files.get(ABOUT);
            about
                .ok_or_else(|| format!("it has no {ABOUT}"))
                .and_then(|about| parse(&about.text, parts))
                .map(|contents| (contents.title, contents.parts))
                .map_err(WontRun::Unfit)
        } else {
            Err(WontRun::Altered)
        };
        Self {
            confirmed,
            read,
            places: Vec::new(),
        }
    }

    /// The same, with where its pages lead looked up by `world`, which reads the disk.
    fn placed(mut self, world: &World) -> Self {
        let has = |maker: &&PluginPart| self.parts().iter().any(|part| part.name == maker.name);
        let makers = world.parts.iter().filter(|part| part.leads_to.is_some());
        if let Some(maker) = makers.clone().find(has) {
            let pages = self.confirmed.plugin.pages.iter();
            self.places = pages
                .filter_map(|page| world.place(maker, page).ok())
                .collect();
        }
        self
    }

    /// Whether a page of it leads where one of `other` does: a disk may take capitals and small letters
    /// for the same.
    fn shares_a_page(&self, other: &Self) -> bool {
        let same = |one: &String| {
            let one = one.to_lowercase();
            other.places.iter().any(|other| other.to_lowercase() == one)
        };
        self.places.iter().any(same)
    }

    fn is_altered(&self) -> bool {
        self.read == Err(WontRun::Altered)
    }

    fn parts(&self) -> &[Part] {
        self.read.as_ref().map_or(&[], |(_, parts)| parts)
    }

    /// Its part `name`, if it runs and has one.
    fn part(&self, name: &'static str) -> Option<ConfirmedPart> {
        self.parts().iter().find(|part| part.name == name)?;
        let plugin = &self.confirmed.plugin;
        let mut about: ::toml::Table = plugin.files.get(ABOUT)?.text.parse().ok()?;
        match about.remove(name)? {
            ::toml::Value::Table(table) => Some(ConfirmedPart {
                plugin: plugin.name.clone(),
                fingerprint: self.confirmed.fingerprint.clone(),
                table,
                pages: plugin.pages.clone(),
            }),
            _ => None,
        }
    }
}

/// A part of a plugin in force.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmedPart {
    /// The plugin's name.
    pub plugin: String,
    /// The fingerprint it was confirmed by, which another confirmation of anything else changes.
    pub fingerprint: String,
    /// The part's table in the `plugin.toml` that was confirmed.
    pub table: ::toml::Table,
    /// The pages the plugin was confirmed with, as `config.toml` had them.
    pub pages: Vec<String>,
}

/// What the store has of all plugins.
#[derive(Debug, Default)]
pub struct Stored {
    decided: Decided,
    /// Each that is confirmed.
    held: Vec<Held>,
}

/// A confirmed plugin that this Bazhen doesn't take.
#[derive(Debug)]
pub struct Unfit {
    name: String,
    fingerprint: String,
    why: String,
}

/// A line for the log: whether it says that something can't be used, and its words.
type Line = (bool, String);

impl Found {
    /// What to say of this reading after the one `before`: each thing that wasn't so then.
    fn news(&self, before: &Self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for problem in &self.problems {
            if !before.problems.contains(problem) {
                lines.push((true, problem.clone()));
            }
        }
        for (name, entry) in &self.plugins {
            lines.extend(news_of(name, before.plugins.get(name), entry));
        }
        for name in before.plugins.keys() {
            if !self.plugins.contains_key(name) {
                lines.push((false, format!("the plugin {name} is no longer read")));
            }
        }
        if self.more > 0 && self.more != before.more {
            let first = format!("only the first {PLUGINS_WAITING_MAX} plugins that wait are read");
            lines.push((true, format!("{first}, and there are {} more", self.more)));
        }
        lines
    }
}

/// What to say of the plugin `name`, which was `had` before.
fn news_of(name: &str, had: Option<&Entry>, entry: &Entry) -> Vec<Line> {
    if had == Some(entry) {
        return Vec::new();
    }
    let mut lines = vec![match &entry.read {
        Ok(plugin) => (false, format!("the plugin {name}: {plugin}")),
        Err(why) => (true, format!("the plugin {name} can't be used: {why}")),
    }];
    if entry.beside {
        let used = "isn't used, as config.toml names another folder for it";
        lines.push((false, format!("{FOLDER}/{name} {used}")));
    }
    lines
}

fn say(lines: Vec<Line>) {
    for (wrong, line) in lines {
        let line = printable(&line);
        if wrong {
            tracing::warn!("bazhen: {line}");
        } else {
            tracing::info!("bazhen: {line}");
        }
    }
}

/// Where the daemon keeps and runs plugins.
#[derive(Default)]
pub struct World {
    /// The config directory's folder of plugins.
    pub dir: PathBuf,
    /// The user's home, which `~/` in a plugin's folder is.
    pub home: PathBuf,
    pub live: Live,
    pub parts: Vec<PluginPart>,
    /// What says where a page leads; none where no part makes any.
    pub placing: Option<Placing>,
    /// The folder the copies are kept in.
    pub folder: PathBuf,
    pub uid: u32,
    /// The environment captured for agents, of which a plugin is given few.
    pub env: Env,
    /// The daemon's own socket, which every run is given.
    pub socket: String,
    /// What has the open views built again, as no event says what was read or how a run ended.
    pub nudge: Nudge,
}

impl World {
    /// Where `page` leads, of those that `part` makes, or why it can't be used.
    fn place(&self, part: &PluginPart, page: &str) -> Result<String, String> {
        let placing = self.placing.as_ref();
        let placing = placing.ok_or_else(|| format!("[{}] makes no pages here", part.name))?;
        placing.of(part, page)
    }
}

/// The environment is the user's: this shows only where the plugins are.
impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

/// What the daemon knows of the plugins now.
#[derive(Debug, Default)]
struct Known {
    /// None before the first reading ended.
    found: Option<Found>,
    /// What is confirmed, by its fingerprint, which has its name in it.
    held: BTreeMap<String, Held>,
    /// How each part of a plugin last ended, by the plugin's name and the part's.
    runs: BTreeMap<(String, &'static str), PluginRun>,
}

/// The plugins: what was last read of them, what is confirmed, and what asks for them to be read
/// again.
#[derive(Default)]
pub struct Plugins {
    world: World,
    copies: Copies,
    known: Mutex<Known>,
    again: Notify,
    asks: Asks,
}

/// By the names it holds: the environment may hold a secret of the user's.
impl std::fmt::Debug for Plugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known = self.known();
        let found = known.found.as_ref();
        f.debug_struct("Plugins")
            .field("found", &found.map(|found| found.plugins.keys()))
            .finish_non_exhaustive()
    }
}

impl Plugins {
    pub fn new(mut world: World) -> Self {
        let env = std::mem::take(&mut world.env);
        let copies =
            Copies::new(world.folder.clone(), world.uid, env).given("BAZHEN_SOCKET", &world.socket);
        Self {
            world,
            copies,
            ..Self::default()
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the folders read again. Asked twice while they are read, they are read once more.
    pub fn read_again(&self) {
        self.again.notify_one();
    }

    /// Whether they were asked to be read again since this was last asked.
    #[cfg(feature = "testing")]
    pub async fn were_asked_for(&self) -> bool {
        tokio::time::timeout(std::time::Duration::ZERO, self.again.notified())
            .await
            .is_ok()
    }

    /// Reads what a device decided of each plugin, and what is confirmed, with where its pages lead now.
    ///
    /// # Errors
    ///
    /// Why the store wasn't read.
    pub fn stored(&self, store: &Writer) -> rusqlite::Result<Stored> {
        let Stored { decided, held } = self.read(store)?;
        let held = held.into_iter().map(|held| held.placed(&self.world));
        let held = held.collect();
        Ok(Stored { decided, held })
    }

    /// The same, without where the pages lead.
    fn read(&self, store: &Writer) -> rusqlite::Result<Stored> {
        let reader = store.reader()?;
        let mut decided = Decided::new();
        let mut held = Vec::new();
        for change in reader.reads().newest_plugin_changes()? {
            if !change.stopped
                && let Some(confirmed) = reader.reads().plugin_in_force(&change.name)?
            {
                held.push(Held::of(confirmed, &self.world.parts));
            }
            decided.insert(change.name, change.stopped);
        }
        Ok(Stored { decided, held })
    }

    /// By name, each plugin in force that runs and has `part`, as the store has it now.
    ///
    /// # Errors
    ///
    /// Why the store wasn't read.
    pub async fn with_part(
        self: &Arc<Self>,
        store: &Writer,
        part: &'static str,
    ) -> Result<Vec<ConfirmedPart>, PluginError> {
        let store = store.clone();
        self.aside(move |plugins| {
            let held = plugins.read(&store).map_err(confirm::internal)?.held;
            Ok(held.iter().filter_map(|held| held.part(part)).collect())
        })
        .await
    }

    /// Reads the folder of every plugin that is listed, which on a disk that doesn't answer never
    /// ends.
    pub fn find(&self, decided: &Decided) -> Found {
        self.in_places(|places| places.find(decided))
    }

    fn in_places<T>(&self, look: impl FnOnce(&Places<'_>) -> T) -> T {
        let now = self.world.live.now();
        look(&Places {
            dir: &self.world.dir,
            home: &self.world.home,
            named: &now.plugins,
            parts: &self.world.parts,
            place: &|part, page| self.world.place(part, page),
        })
    }

    /// Keeps what is confirmed, and answers which of it this Bazhen doesn't take.
    fn keep_held(&self, held: Vec<Held>) -> Vec<Unfit> {
        let unfit = held.iter().filter_map(|held| match &held.read {
            Err(WontRun::Unfit(why)) => Some(Unfit {
                name: held.confirmed.plugin.name.clone(),
                fingerprint: held.confirmed.fingerprint.clone(),
                why: why.clone(),
            }),
            Err(WontRun::Altered) | Ok(_) => None,
        });
        let unfit = unfit.collect();
        self.known().held = held
            .into_iter()
            .map(|held| (held.confirmed.fingerprint.clone(), held))
            .collect();
        self.world.nudge.nudge();
        unfit
    }

    /// Keeps what a reading of the folders found, and says in the log what of it is new.
    fn keep_found(&self, found: Found) {
        let mut known = self.known();
        let before = known.found.take().unwrap_or_default();
        say(found.news(&before));
        known.found = Some(found);
        drop(known);
        self.world.nudge.nudge();
    }

    /// Keeps what `name` was just read as, where it is listed: one that isn't stays among those that
    /// are only counted.
    fn keep_one(&self, name: &str, entry: &Entry) {
        let mut known = self.known();
        let listed = known.found.as_mut();
        let Some(had) = listed.and_then(|found| found.plugins.get_mut(name)) else {
            return;
        };
        let news = news_of(name, Some(had), entry);
        if news.is_empty() {
            return;
        }
        had.clone_from(entry);
        drop(known);
        say(news);
        self.world.nudge.nudge();
    }

    /// Tells the human of each confirmed plugin that no longer runs, once for each reason.
    pub async fn tell(store: &Writer, unfit: Vec<Unfit>) {
        for of in unfit {
            let why = printable(&of.why);
            let told = store
                .run(move |store| store.plugin_no_longer_runs(&of.name, &of.fingerprint, &why))
                .await;
            let failed = match told {
                Ok(Ok(_)) => continue,
                Ok(Err(err)) => err.to_string(),
                Err(err) => err.to_string(),
            };
            tracing::warn!("bazhen: no notice says that a plugin no longer runs: {failed}");
        }
    }
}

/// What `work` answers, on a thread of its own: the daemon's end waits for those of the runtime, and
/// a read on a disk that doesn't answer never ends.
///
/// # Errors
///
/// Why it gave nothing.
async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (sent, answer) = oneshot::channel();
    std::thread::Builder::new()
        .name("plugins".to_owned())
        .spawn(move || {
            // Nobody hears it once the daemon stops.
            let _ = sent.send(work());
        })
        .map_err(|err| err.to_string())?;
    answer.await.map_err(|_| "it panicked".to_owned())
}

/// Reads the plugins now, and again each time `plugins` is asked to, until `stop`: first what the
/// store has, by `stored`, of which `tell` is given each confirmed one that this Bazhen doesn't take;
/// then their folders, by `find`. One that doesn't answer holds up later readings, but no notice.
pub async fn follow<E: std::fmt::Display + Send + 'static>(
    plugins: Arc<Plugins>,
    stored: impl Fn() -> Result<Stored, E> + Send + Sync + 'static,
    find: impl Fn(&Decided) -> Found + Send + Sync + 'static,
    tell: impl AsyncFn(Vec<Unfit>),
    stop: CancellationToken,
) {
    let (stored, find) = (Arc::new(stored), Arc::new(find));
    let once = async || {
        let stored = Arc::clone(&stored);
        let Stored { decided, held } =
            aside(move || stored().map_err(|err| err.to_string())).await??;
        tell(plugins.keep_held(held)).await;
        let find = Arc::clone(&find);
        plugins.keep_found(aside(move || find(&decided)).await?);
        Ok::<_, String>(())
    };
    let following = async {
        loop {
            if let Err(why) = once().await {
                tracing::warn!("bazhen: the plugins weren't read: {why}");
            }
            plugins.again.notified().await;
        }
    };
    tokio::select! {
        biased;
        () = stop.cancelled() => {}
        () = following => {}
    }
}

#[cfg(test)]
mod tests;
