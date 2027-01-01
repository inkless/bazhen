//! The plugins paired devices confirmed: what runs under each name until a device confirms another
//! or stops it. A row is never changed, so each confirmation stays for the human to see, and each
//! opens a notice in the same transaction.

use std::collections::BTreeMap;

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::notices::{PLUGIN_CONFIRMED, PLUGIN_FAILED, PLUGIN_STOPPED};
use rusqlite::{OptionalExtension as _, Row};
use serde::{Deserialize, Serialize};

use crate::events::Reads;
use crate::notices::{paired, tell};
use crate::{AppendError, NewEvent, Store, Writer};

/// All that a device confirms of a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WholePlugin {
    pub name: String,
    /// The folder it is in, as the config directory or `config.toml` names it, and where that leads
    /// where it isn't the folder itself.
    pub folder: String,
    pub leads_to: Option<String>,
    /// By path in the folder.
    pub files: BTreeMap<String, PluginFile>,
    /// The files it makes.
    pub pages: Vec<PluginPage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPage {
    /// As `config.toml` names it.
    pub page: String,
    /// Where that leads.
    pub leads_to: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct PluginFile {
    pub text: String,
    pub is_program: bool,
}

/// The text is a file of the user's: it shows only how long it is.
impl std::fmt::Debug for PluginFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginFile")
            .field("text", &self.text.len())
            .field("is_program", &self.is_program)
            .finish()
    }
}

/// What a device confirms, and its fingerprint, which the daemon takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedPlugin {
    pub plugin: WholePlugin,
    pub fingerprint: String,
}

/// A confirmation or a stop, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginChange {
    pub id: i64,
    pub name: String,
    pub fingerprint: String,
    pub folder: String,
    /// Whether it stopped the plugin.
    pub stopped: bool,
    pub at: String,
    pub device_id: String,
    pub device_name: String,
    pub device_paired_at: String,
}

/// Why a plugin was neither confirmed nor stopped.
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("device {0} isn't paired")]
    NotPaired(DeviceId),
    #[error("no plugin {0} is confirmed")]
    NotConfirmed(String),
    #[error("a plugin's pages don't write as JSON: {0}")]
    Pages(#[from] serde_json::Error),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

const CHANGE: &str = "SELECT id, name, fingerprint, folder, stopped, at, device_id,
    device_name, device_paired_at FROM plugin_confirmations";

fn change(row: &Row<'_>) -> rusqlite::Result<PluginChange> {
    Ok(PluginChange {
        id: row.get(0)?,
        name: row.get(1)?,
        fingerprint: row.get(2)?,
        folder: row.get(3)?,
        stopped: row.get(4)?,
        at: row.get(5)?,
        device_id: row.get(6)?,
        device_name: row.get(7)?,
        device_paired_at: row.get(8)?,
    })
}

impl Store {
    /// Records that `device` confirmed a plugin, flushed to disk as it commits, with its notice.
    /// What is in force already is confirmed again without a row or a notice.
    ///
    /// # Errors
    ///
    /// [`PluginError`]; nothing is recorded then.
    pub fn confirm_plugin(
        &mut self,
        confirmed: &ConfirmedPlugin,
        device: &DeviceId,
    ) -> Result<(), PluginError> {
        self.write_durable(|w| {
            let in_force = Reads(w.connection()).plugin_in_force(&confirmed.plugin.name)?;
            if in_force.as_ref() == Some(confirmed) {
                return Ok(());
            }
            let id = record(w, confirmed, false, device)?;
            let mut put = w.connection().prepare(
                "INSERT INTO plugin_files (confirmation_id, path, text, is_program)
                 VALUES (?, ?, ?, ?)",
            )?;
            for (path, file) in &confirmed.plugin.files {
                put.execute((id, path, &file.text, file.is_program))?;
            }
            Ok(())
        })
    }

    /// Records that `device` stopped the plugin `name`, flushed to disk as it commits: lost to a
    /// crash, a stop would start the plugin again.
    ///
    /// # Errors
    ///
    /// [`PluginError::NotConfirmed`] when none is in force; nothing is recorded then.
    pub fn stop_plugin(&mut self, name: &str, device: &DeviceId) -> Result<(), PluginError> {
        self.write_durable(|w| {
            let stopped = Reads(w.connection())
                .plugin_in_force(name)?
                .ok_or_else(|| PluginError::NotConfirmed(name.to_owned()))?;
            record(w, &stopped, true, device)?;
            Ok(())
        })
    }

    /// Opens a notice that the plugin `name` fails, as it last ended as `how` says, unless the human has
    /// one of its failures open already; whether it opened one.
    ///
    /// # Errors
    ///
    /// The append's; no notice is opened then.
    pub fn plugin_failed(&mut self, name: &str, how: &str) -> Result<bool, AppendError> {
        self.fails(PLUGIN_FAILED, &format!("The plugin {name}"), how)
    }

    /// Opens a notice that the plugin `name`, confirmed as `fingerprint`, no longer runs, for `why`,
    /// unless one in these words was opened since it was confirmed, which the human may have dismissed;
    /// whether it opened one. None is opened where that isn't what is in force: another may have been
    /// confirmed since this one was looked at.
    ///
    /// # Errors
    ///
    /// [`PluginError`]; no notice is opened then.
    pub fn plugin_no_longer_runs(
        &mut self,
        name: &str,
        fingerprint: &str,
        why: &str,
    ) -> Result<bool, PluginError> {
        self.write(|w| {
            let summary = format!("The plugin {name} no longer runs: {why}");
            let told: Option<bool> = w
                .connection()
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM notices n WHERE n.kind = ? AND n.summary = ?
                       AND n.created_event_id > p.created_event_id)
                     FROM plugin_confirmations p
                     WHERE p.id = (SELECT max(id) FROM plugin_confirmations WHERE name = ?)
                       AND NOT p.stopped AND p.fingerprint = ?",
                    (PLUGIN_FAILED, &summary, name, fingerprint),
                    |row| row.get(0),
                )
                .optional()?;
            if told != Some(false) {
                return Ok(false);
            }
            w.append(&NewEvent::NoticeOpened {
                notice: w.mint()?,
                payload: NoticeOpened {
                    kind: PLUGIN_FAILED.to_owned(),
                    summary,
                    device: None,
                },
            })?;
            Ok(true)
        })
    }
}

/// The row of a change `device` made to `of`, with its notice, which carries no device id; its id.
fn record(
    w: &Writer<'_>,
    of: &ConfirmedPlugin,
    stopped: bool,
    device: &DeviceId,
) -> Result<i64, PluginError> {
    let now = crate::now();
    let by = paired(w, device)?.ok_or_else(|| PluginError::NotPaired(device.clone()))?;
    let plugin = &of.plugin;
    let (kind, done) = if stopped {
        (PLUGIN_STOPPED, "stopped")
    } else {
        (PLUGIN_CONFIRMED, "confirmed")
    };
    let change = format!("The plugin {} was {done}", plugin.name);
    let event = tell(w, kind, &change, &by, &now)?;
    w.connection().execute(
        "INSERT INTO plugin_confirmations (name, fingerprint, folder, leads_to, pages, stopped, at,
           device_id, device_name, device_paired_at, created_event_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            &plugin.name,
            &of.fingerprint,
            &plugin.folder,
            &plugin.leads_to,
            serde_json::to_string(&plugin.pages)?,
            stopped,
            &now,
            device.as_str(),
            &by.name,
            &by.paired_at,
            crate::events::int(event)?,
        ),
    )?;
    Ok(w.connection().last_insert_rowid())
}

impl Reads<'_> {
    /// The newest change of each name, by name.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn newest_plugin_changes(self) -> rusqlite::Result<Vec<PluginChange>> {
        self.0
            .prepare(&format!(
                "{CHANGE} WHERE id IN (SELECT max(id) FROM plugin_confirmations GROUP BY name)
                 ORDER BY name"
            ))?
            .query_map((), change)?
            .collect()
    }

    /// The latest `limit` changes, the newest first.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn latest_plugin_changes(self, limit: u32) -> rusqlite::Result<Vec<PluginChange>> {
        self.0
            .prepare(&format!("{CHANGE} ORDER BY id DESC LIMIT ?"))?
            .query_map([limit], change)?
            .collect()
    }

    /// What runs as `name`: its newest confirmation, unless it was stopped since. What the database
    /// holds isn't taken for what was confirmed: whoever runs or shows it holds it to its fingerprint.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn plugin_in_force(self, name: &str) -> rusqlite::Result<Option<ConfirmedPlugin>> {
        let newest = self
            .0
            .query_row(
                "SELECT id, fingerprint, folder, leads_to, pages, stopped FROM plugin_confirmations
                 WHERE name = ? ORDER BY id DESC LIMIT 1",
                [name],
                |row| {
                    let pages: String = row.get(4)?;
                    let confirmed = ConfirmedPlugin {
                        plugin: WholePlugin {
                            name: name.to_owned(),
                            folder: row.get(2)?,
                            leads_to: row.get(3)?,
                            files: BTreeMap::new(),
                            // Changed so that it isn't such a list, or kept before a page's place was,
                            // it is none, and the fingerprint differs.
                            pages: serde_json::from_str(&pages).unwrap_or_default(),
                        },
                        fingerprint: row.get(1)?,
                    };
                    Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(5)?, confirmed))
                },
            )
            .optional()?;
        let Some((id, false, mut confirmed)) = newest else {
            return Ok(None);
        };
        confirmed.plugin.files = self
            .0
            .prepare("SELECT path, text, is_program FROM plugin_files WHERE confirmation_id = ?")?
            .query_map([id], |row| {
                let file = PluginFile {
                    text: row.get(1)?,
                    is_program: row.get(2)?,
                };
                Ok((row.get(0)?, file))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Some(confirmed))
    }
}

#[cfg(test)]
mod tests;
