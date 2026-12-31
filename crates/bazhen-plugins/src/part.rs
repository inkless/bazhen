//! What a plugin can do: the parts it may have, the core's and those a layer brings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bazhen_store::{Gated, Owner};

use crate::writer::Writer;

/// Where one of a plugin's pages leads, given what the layer reads of its own and the folder whose
/// files the daemon serves: text that is the same for two that lead to one file, but for capitals, or
/// why it can't be used, in words for who wrote it.
pub type LeadsTo = fn(&Gated<'_>, &Path, &str) -> Result<String, String>;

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
    /// For a part that makes the pages `config.toml` gives a plugin: where one leads. Two plugins whose
    /// pages lead to the same want the same, as `both_want` says of their tables.
    pub leads_to: Option<LeadsTo>,
}

/// What a part's [`LeadsTo`] is asked with.
#[derive(Debug, Clone)]
pub struct Placing {
    pub store: Writer,
    /// By the name of each part a layer brings, what that layer reads as.
    pub owners: BTreeMap<&'static str, Owner>,
    /// The folder whose files the daemon serves.
    pub served: PathBuf,
}

impl Placing {
    /// Where `page` leads, of those that `part` makes. It reads the store and the disk.
    pub(crate) fn of(&self, part: &PluginPart, page: &str) -> Result<String, String> {
        let unread = |err: rusqlite::Error| format!("where {page} leads can't be looked up: {err}");
        let (Some(leads_to), Some(owner)) = (part.leads_to, self.owners.get(part.name)) else {
            return Err(format!("[{}] makes no pages", part.name));
        };
        let reader = self.store.reader().map_err(unread)?;
        let led = reader.gated(*owner, |gated| leads_to(gated, &self.served, page));
        led.map_err(unread)?
    }
}

/// The part that passes on what needs the human.
pub const ALERTS: PluginPart = PluginPart {
    name: "alerts",
    keys: &[],
    check: |_| Ok(()),
    both_want: |_, _| true,
    leads_to: None,
};
