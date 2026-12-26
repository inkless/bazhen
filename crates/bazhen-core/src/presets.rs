//! The presets defined.

use bazhen_protocol::names::Preset;
use bazhen_protocol::presets::PresetDefinition;

/// The presets defined now, by key, in the order they were defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetBook {
    presets: Vec<PresetDefinition>,
    /// Keys no longer in use, each with the key that took its place.
    renames: Vec<(Preset, Preset)>,
}

impl PresetBook {
    pub fn new(presets: Vec<PresetDefinition>) -> Self {
        Self {
            presets,
            renames: Vec::new(),
        }
    }

    /// The same presets, with keys that were renamed, each to the second of its pair. An assignment
    /// or a launch made under an old key keeps the preset that took its place, but the old key is
    /// not a preset to give: [`get`](Self::get) doesn't find it. A definition of the old key comes
    /// before its rename.
    #[must_use]
    pub fn with_renames(mut self, renames: Vec<(Preset, Preset)>) -> Self {
        self.renames = renames;
        self
    }

    pub fn presets(&self) -> &[PresetDefinition] {
        &self.presets
    }

    pub fn get(&self, key: &Preset) -> Option<&PresetDefinition> {
        self.find(key.as_str())
    }

    /// The preset that took the place of `key`, when nothing defines `key` and it was renamed.
    pub fn renamed(&self, key: &Preset) -> Option<&PresetDefinition> {
        if self.get(key).is_some() {
            return None;
        }
        let (_, now) = self.renames.iter().find(|(old, _)| old == key)?;
        self.get(now)
    }

    /// The preset someone given `key` has now: its definition, or that of the preset that took its
    /// place.
    pub fn held(&self, key: &Preset) -> Option<&PresetDefinition> {
        self.get(key).or_else(|| self.renamed(key))
    }

    fn find(&self, key: &str) -> Option<&PresetDefinition> {
        self.presets.iter().find(|r| r.key.as_str() == key)
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::presets::PresetSource;

    use super::*;

    fn key(key: &str) -> Preset {
        Preset::parse(key).unwrap()
    }

    fn definition(name: &str) -> PresetDefinition {
        PresetDefinition {
            key: key(name),
            title: name.to_owned(),
            description: String::new(),
            priority: 0,
            icon: None,
            color: None,
            notes_folder: None,
            prompt: name.to_owned(),
            source: PresetSource::Builtin,
        }
    }

    fn renamed(presets: Vec<PresetDefinition>) -> PresetBook {
        PresetBook::new(presets).with_renames(vec![(key("chief"), key("lead"))])
    }

    #[test]
    fn gives_a_holder_of_a_renamed_role_the_role_that_took_its_place() {
        let book = renamed(vec![definition("lead")]);
        assert_eq!(book.held(&key("chief")), Some(&definition("lead")));
        assert_eq!(book.held(&key("other")), None);
    }

    #[test]
    fn defines_no_role_under_a_renamed_key_and_says_which_took_its_place() {
        let book = renamed(vec![definition("lead")]);
        assert_eq!(book.get(&key("chief")), None);
        assert_eq!(
            [key("chief"), key("lead"), key("other")]
                .map(|k| book.renamed(&k).map(|r| r.key.clone())),
            [Some(key("lead")), None, None]
        );
    }

    #[test]
    fn takes_a_definition_of_a_renamed_key_before_its_rename() {
        let book = renamed(vec![definition("lead"), definition("chief")]);
        assert_eq!(book.renamed(&key("chief")), None);
        assert_eq!(book.held(&key("chief")), Some(&definition("chief")));
    }
}
