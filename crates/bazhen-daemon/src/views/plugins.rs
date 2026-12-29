//! The `plugins` view: each plugin as its folder was last read, beside what a paired device
//! confirmed.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::{
    JsonObject, PLUGIN_CHANGES_SHOWN, PluginChangeRow, PluginsLists, PluginsView,
    ProgramConfirmation, ViewBody,
};
use bazhen_store::{PluginChange, Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::plugins::Plugins;

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(reads, &inputs.plugins)?)
}

pub(crate) fn view(reads: Reads<'_>, plugins: &Plugins) -> Result<PluginsView, BuildError> {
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

fn confirmation(confirmed: &PluginChange) -> Result<ProgramConfirmation, BuildError> {
    Ok(ProgramConfirmation {
        at: confirmed.at.clone(),
        device_id: DeviceId::parse(&confirmed.device_id).ok_or(BuildError::Shape)?,
        device_name: confirmed.device_name.clone(),
        device_paired_at: confirmed.device_paired_at.clone(),
    })
}

fn change_row(change: PluginChange) -> Result<PluginChangeRow, BuildError> {
    Ok(PluginChangeRow {
        id: change.id.to_string(),
        name: change.name,
        stopped: change.stopped,
        folder: change.folder,
        at: change.at,
        device_id: DeviceId::parse(&change.device_id).ok_or(BuildError::Shape)?,
        device_name: change.device_name,
        device_paired_at: change.device_paired_at,
    })
}
