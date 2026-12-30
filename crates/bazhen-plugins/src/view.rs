//! The `plugins` view: each plugin as its folder was last read, beside what a paired device
//! confirmed.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::{
    PLUGIN_CHANGES_SHOWN, PluginChangeRow, PluginConfirmation, PluginsLists, PluginsView,
};
use bazhen_store::{PluginChange, Reads};

use super::Plugins;

/// Why the view couldn't be built: never a row's content.
#[derive(Debug, thiserror::Error)]
pub enum Unshown {
    #[error(transparent)]
    Store(#[from] rusqlite::Error),
    #[error("a change's device has no id of one")]
    Device,
}

/// The view, as of what `reads` sees.
///
/// # Errors
///
/// The store's, or that a change it has names no device.
pub fn view(reads: Reads<'_>, plugins: &Plugins) -> Result<PluginsView, Unshown> {
    let (fields, rows) = plugins.rows(&reads.newest_plugin_changes()?, confirmation)?;
    let changes = reads.latest_plugin_changes(PLUGIN_CHANGES_SHOWN)?;
    Ok(PluginsView {
        fields,
        lists: PluginsLists {
            plugins: rows,
            changes: changes
                .into_iter()
                .map(change_row)
                .collect::<Result<_, _>>()?,
        },
    })
}

fn confirmation(confirmed: &PluginChange) -> Result<PluginConfirmation, Unshown> {
    Ok(PluginConfirmation {
        at: confirmed.at.clone(),
        device_id: DeviceId::parse(&confirmed.device_id).ok_or(Unshown::Device)?,
        device_name: confirmed.device_name.clone(),
        device_paired_at: confirmed.device_paired_at.clone(),
    })
}

fn change_row(change: PluginChange) -> Result<PluginChangeRow, Unshown> {
    Ok(PluginChangeRow {
        id: change.id.to_string(),
        name: change.name,
        stopped: change.stopped,
        folder: change.folder,
        at: change.at,
        device_id: DeviceId::parse(&change.device_id).ok_or(Unshown::Device)?,
        device_name: change.device_name,
        device_paired_at: change.device_paired_at,
    })
}
