//! The presets in force, from the built-ins and the user's preset files.

use std::collections::HashMap;

use bazhen_core::presets::PresetBook;
use bazhen_protocol::names::Preset;
use bazhen_protocol::presets::PresetDefinition;

use crate::builtin;

/// A user's preset file, read and parsed, named from the config directory (`presets/lead.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserPreset {
    pub file: String,
    pub preset: PresetDefinition,
}

/// The presets in force: the built-ins, each replaced whole by a user file of its key, and the user
/// files of new keys.
pub fn resolve_presets(builtins: &[PresetDefinition], user: &[UserPreset]) -> PresetBook {
    // The last file of a key replaces its built-in, as a map built from them in order would.
    let replaced: HashMap<&Preset, &PresetDefinition> =
        user.iter().map(|u| (&u.preset.key, &u.preset)).collect();
    let shipped = |key: &Preset| builtins.iter().any(|b| b.key == *key);
    let presets = builtins
        .iter()
        .map(|b| replaced.get(&b.key).copied().unwrap_or(b).clone())
        .chain(
            user.iter()
                .map(|u| u.preset.clone())
                .filter(|r| !shipped(&r.key)),
        )
        .collect();
    PresetBook::new(presets).with_renames(builtin::renames())
}
