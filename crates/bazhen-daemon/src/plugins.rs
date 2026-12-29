//! The plugins the human keeps, each a folder with a `plugin.toml` and its scripts: in the config
//! directory's `plugins`, or where `[plugins]` in `config.toml` says. They are read beside the
//! daemon's start and again once a Reload was applied. Nothing of one is confirmed, copied or run
//! yet: what a reading found is said in the log where it differs from the one before.

mod folder;
pub mod toml;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_client::errno_name;
use bazhen_protocol::programs::{PROGRAM_NAME_MAX, PROGRAMS_MAX, is_program_name};
use tokio::sync::{Notify, oneshot};
use tokio_util::sync::CancellationToken;

use crate::attention::printable;
use crate::config::{NamedPlugin, NamedPlugins, under_home};
use crate::layer::PluginPart;
use folder::Plugin;

/// The folder of the config directory the plugins are in.
pub(crate) const FOLDER: &str = "plugins";

/// What one reading of every plugin's folder found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// By name, the first [`PROGRAMS_MAX`].
    plugins: BTreeMap<String, Entry>,
    /// How many more there are.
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
        if is_program_name(&name) {
            names.insert(name.into_owned());
        } else if entry.path().is_dir() {
            misnamed += 1;
        }
    }
    let problem = (misnamed > 0).then(|| {
        format!(
            "{misnamed} of the folders in {FOLDER}/ can't be used for their names: a name is 1 to \
             {PROGRAM_NAME_MAX} of a-z, 0-9 and -"
        )
    });
    (names, problem)
}

/// Reads the plugins in the folder `dir` and those `named` in `config.toml`, whose folder there
/// counts over one of the same name in `dir`. `home` is what `~/` leads to, and `parts` are those a
/// plugin may have.
pub(crate) fn find(dir: &Path, home: &Path, named: &NamedPlugins, parts: &[PluginPart]) -> Found {
    let (there, problem) = names_in(dir);
    let names: BTreeSet<_> = there.iter().chain(named.named.keys()).collect();
    let more = names.len().saturating_sub(PROGRAMS_MAX);
    let unset = NamedPlugin::default();
    let plugins = names.into_iter().take(PROGRAMS_MAX).map(|name| {
        let is_there = there.contains(name);
        let mut beside = false;
        let read = match named.named.get(name).map_or(Ok(&unset), Result::as_ref) {
            Err(why) => Err(format!("[{FOLDER}.{name}] in config.toml: {why}")),
            Ok(NamedPlugin {
                folder: Some(folder),
                pages,
            }) => {
                beside = is_there;
                folder::plugin_in(name, &under_home(home, folder), pages, parts)
            }
            Ok(_) if !is_there => Err(format!(
                "there is no {FOLDER}/{name}, and [{FOLDER}.{name}] in config.toml names no folder"
            )),
            Ok(NamedPlugin { pages, .. }) => folder::plugin_in(name, &dir.join(name), pages, parts),
        };
        (name.clone(), Entry { read, beside })
    });
    Found {
        plugins: plugins.collect(),
        more,
        problems: named.problem.clone().into_iter().chain(problem).collect(),
    }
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
            let had = before.plugins.get(name);
            if had == Some(entry) {
                continue;
            }
            lines.push(match &entry.read {
                Ok(plugin) => (false, format!("the plugin {name}: {plugin}")),
                Err(why) => (true, format!("the plugin {name} can't be used: {why}")),
            });
            if entry.beside {
                let used = "isn't used, as config.toml names another folder for it";
                lines.push((false, format!("{FOLDER}/{name} {used}")));
            }
        }
        for name in before.plugins.keys() {
            if !self.plugins.contains_key(name) {
                lines.push((false, format!("the plugin {name} is no longer read")));
            }
        }
        if self.more > 0 && self.more != before.more {
            let first = format!("only the first {PROGRAMS_MAX} plugins by name are read");
            lines.push((true, format!("{first}, and there are {} more", self.more)));
        }
        lines
    }
}

/// What was last read of the plugins, and what asks for them to be read again.
#[derive(Debug, Default)]
pub(crate) struct Plugins {
    found: Mutex<Found>,
    again: Notify,
}

impl Plugins {
    /// Has the folders read again. Asked twice while they are read, they are read once more.
    pub(crate) fn read_again(&self) {
        self.again.notify_one();
    }

    /// Keeps what was `found`, and says in the log what of it is new.
    fn keep(&self, found: Found) {
        let mut kept = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        for (wrong, line) in found.news(&kept) {
            let line = printable(&line);
            if wrong {
                tracing::warn!("bazhen: {line}");
            } else {
                tracing::info!("bazhen: {line}");
            }
        }
        *kept = found;
    }
}

/// Has `look` read the folders now, and again each time `plugins` is asked to, until `stop`.
pub(crate) async fn follow(
    plugins: Arc<Plugins>,
    look: impl Fn() -> Found + Send + Sync + 'static,
    stop: CancellationToken,
) {
    let look = Arc::new(look);
    let following = async {
        loop {
            let (sent, found) = oneshot::channel();
            let look = Arc::clone(&look);
            // A thread of its own: the daemon's end waits for those of the runtime, and a read on a
            // disk that doesn't answer never ends.
            let started = std::thread::Builder::new()
                .name("plugins".to_owned())
                .spawn(move || {
                    // Nobody hears it once the daemon stops.
                    let _ = sent.send(look());
                });
            match (started, found.await) {
                (Ok(_), Ok(found)) => plugins.keep(found),
                (Err(err), _) => tracing::warn!("bazhen: the plugins weren't read: {err}"),
                (Ok(_), Err(_)) => tracing::warn!("bazhen: the plugins weren't read: it panicked"),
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
