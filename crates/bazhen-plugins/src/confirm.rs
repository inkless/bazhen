//! What a paired device is shown of a plugin, and what it decides: to confirm it as it was shown, or
//! to stop it.

use std::sync::Arc;

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::plugins::is_plugin_name;
use bazhen_protocol::plugins::{
    PLUGIN_PASSED_OVER_SHOWN, PluginContents, PluginFile, PluginOffer, PluginPart,
};
use bazhen_store::{ConfirmedPlugin, WholePlugin};

use super::folder::Plugin;
use super::toml::Part;
use super::{Held, Plugins, WontRun, aside};
use crate::own_copy::{CopyFile, Meant, Ready};
use crate::writer::Writer;
use bazhen_answers::NotPaired;
use bazhen_core::text::printable;

/// Why a plugin wasn't offered, confirmed, stopped or run.
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("there is no plugin {0}")]
    Unknown(String),
    #[error("{name} can't be confirmed: {why}")]
    Unusable { name: String, why: String },
    #[error("{0} has changed since it was shown: read it again")]
    Changed(String),
    #[error("no plugin {0} is confirmed")]
    NotConfirmed(String),
    #[error("the plugin {name} doesn't run: {why}")]
    WontRun { name: String, why: String },
    #[error("the plugin {name} has no [{part}]")]
    NoPart { name: String, part: &'static str },
    #[error(transparent)]
    NotPaired(#[from] NotPaired),
    #[error("{0}")]
    Internal(String),
}

pub(super) fn internal(err: impl std::fmt::Display) -> PluginError {
    PluginError::Internal(err.to_string())
}

fn of_the_store(err: bazhen_store::PluginError) -> PluginError {
    match err {
        bazhen_store::PluginError::NotConfirmed(name) => PluginError::NotConfirmed(name),
        // Revoked since the gate let it through.
        bazhen_store::PluginError::NotPaired(_) => NotPaired.into(),
        err => internal(err),
    }
}

pub(super) fn wont_run(name: &str, why: &WontRun) -> PluginError {
    PluginError::WontRun {
        name: name.to_owned(),
        why: printable(&why.to_string()),
    }
}

fn contents(plugin: WholePlugin, parts: &[Part]) -> PluginContents {
    PluginContents {
        folder: plugin.folder,
        leads_to: plugin.leads_to,
        pages: plugin.pages,
        parts: parts
            .iter()
            .map(|part| PluginPart {
                name: part.name.to_owned(),
                run: part.run.clone(),
                time_limit_seconds: part.time_limit_seconds,
            })
            .collect(),
        files: plugin
            .files
            .into_iter()
            .map(|(path, file)| PluginFile {
                path,
                text: file.text,
                is_program: file.is_program,
            })
            .collect(),
    }
}

/// What a device is shown of `plugin`, beside what is `held`. One changed in the database isn't shown
/// as confirmed: it doesn't run, and all of what is there now is to be read.
fn offered(plugin: Plugin, held: Option<Held>) -> PluginOffer {
    let altered = held.as_ref().is_some_and(Held::is_altered);
    let passed_over = plugin.passed_over.iter();
    PluginOffer {
        name: plugin.whole.name.clone(),
        fingerprint: plugin.fingerprint,
        title: plugin.title,
        passed_over: passed_over
            .take(PLUGIN_PASSED_OVER_SHOWN)
            .map(|path| printable(path))
            .collect(),
        passed_over_more: plugin
            .passed_over
            .len()
            .saturating_sub(PLUGIN_PASSED_OVER_SHOWN)
            .try_into()
            .unwrap_or(u32::MAX),
        now: contents(plugin.whole, &plugin.parts),
        confirmed: held.filter(|_| !altered).map(|held| {
            let parts = held.parts().to_vec();
            contents(held.confirmed.plugin, &parts)
        }),
        altered,
    }
}

impl Plugins {
    /// Runs `work`, which reads or writes files, on a thread of its own.
    pub(super) async fn aside<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> Result<T, PluginError> + Send + 'static,
    ) -> Result<T, PluginError> {
        let plugins = Arc::clone(self);
        aside(move || work(&plugins)).await.map_err(internal)?
    }

    /// What runs as `name`, if anything does, as the store has it now.
    pub(super) fn held(&self, store: &Writer, name: &str) -> Result<Option<Held>, PluginError> {
        let reader = store.reader().map_err(internal)?;
        let confirmed = reader.reads().plugin_in_force(name).map_err(internal)?;
        Ok(confirmed.map(|confirmed| Held::of(confirmed, &self.world.parts)))
    }

    /// The plugin `name` as its folder is now, read afresh, and what is confirmed of it.
    fn now(&self, store: &Writer, name: &str) -> Result<(Plugin, Option<Held>), PluginError> {
        let unknown = || PluginError::Unknown(name.to_owned());
        if !is_plugin_name(name) {
            return Err(unknown());
        }
        let held = self.held(store, name)?;
        let entry = self.in_places(|places| places.one(name));
        if !entry.is_named && held.is_none() {
            return Err(unknown());
        }
        self.keep_one(name, &entry);
        let plugin = entry.read.map_err(|why| PluginError::Unusable {
            name: name.to_owned(),
            why: printable(&why),
        })?;
        Ok((plugin, held))
    }

    /// What confirming `name` now would confirm, beside what runs until then.
    ///
    /// # Errors
    ///
    /// Why it can't be confirmed, or that there is none.
    pub async fn offer(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
    ) -> Result<PluginOffer, PluginError> {
        let store = store.clone();
        self.aside(move |plugins| {
            let (plugin, held) = plugins.now(&store, &name)?;
            Ok(offered(plugin, held))
        })
        .await
    }

    /// Confirms `name` from `device`, if it is still what the offer of `shown` showed. The bytes held
    /// to it are the ones copied and recorded: the folder is read once.
    ///
    /// # Errors
    ///
    /// Why it can't be confirmed, that it has changed since, or that the device is paired no more.
    pub async fn confirm(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
        shown: String,
        device: DeviceId,
    ) -> Result<(), PluginError> {
        let (reads, asked) = (store.clone(), name.clone());
        let confirmed = self
            .aside(move |plugins| {
                let (plugin, _) = plugins.now(&reads, &name)?;
                if plugin.fingerprint != shown {
                    return Err(PluginError::Changed(name));
                }
                let confirmed = ConfirmedPlugin {
                    plugin: plugin.whole,
                    fingerprint: plugin.fingerprint,
                };
                // Both before the row, so no row is ever without its copy, or without its parts in
                // the view.
                plugins.copy(&confirmed)?;
                let held = Held::of(confirmed.clone(), &plugins.world.parts);
                let held = held.placed(&plugins.world);
                plugins.known().held.insert(shown, held);
                Ok(confirmed)
            })
            .await?;
        store
            .run(move |store| store.confirm_plugin(&confirmed, &device))
            .await
            .map_err(internal)?
            .map_err(of_the_store)?;
        self.asks.confirmed(&asked);
        // It waits no more, so another may be listed.
        self.read_again();
        Ok(())
    }

    /// Starts `name` no more until it is confirmed again. A run under way ends within its limit.
    ///
    /// # Errors
    ///
    /// That it isn't confirmed, or that the device is paired no more.
    pub async fn stop(
        self: &Arc<Self>,
        store: &Writer,
        name: String,
        device: DeviceId,
    ) -> Result<(), PluginError> {
        store
            .run(move |store| store.stop_plugin(&name, &device))
            .await
            .map_err(internal)?
            .map_err(of_the_store)?;
        self.read_again();
        Ok(())
    }

    /// The copy of what was `confirmed`, written unless it is there and holds just that.
    pub(super) fn copy(&self, confirmed: &ConfirmedPlugin) -> Result<Ready, PluginError> {
        let files = confirmed.plugin.files.iter();
        let files: Vec<_> = files
            .map(|(path, file)| CopyFile {
                path,
                text: &file.text,
                is_program: file.is_program,
            })
            .collect();
        self.copies
            .ready(&Meant {
                name: &confirmed.plugin.name,
                folder: &confirmed.fingerprint,
                files: &files,
            })
            .map_err(internal)
    }
}

#[cfg(test)]
pub(crate) mod tests;
