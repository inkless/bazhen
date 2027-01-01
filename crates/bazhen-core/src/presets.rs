//! The presets defined.

use bazhen_protocol::names::Preset;
use bazhen_protocol::presets::PresetDefinition;

/// The presets defined now, by key, in the order they were defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetBook {
    presets: Vec<PresetDefinition>,
}

impl PresetBook {
    pub fn new(presets: Vec<PresetDefinition>) -> Self {
        Self { presets }
    }

    pub fn presets(&self) -> &[PresetDefinition] {
        &self.presets
    }

    pub fn get(&self, key: &Preset) -> Option<&PresetDefinition> {
        self.presets.iter().find(|preset| &preset.key == key)
    }
}
