//! Bazhen's own presets and prompts: the same files a user writes, shipped in the binary. A user's
//! file of the same name replaces one whole.

use crate::preset_file::{PresetSource, parse_preset};
use bazhen_protocol::names::Preset;
use bazhen_protocol::presets::PresetDefinition;

use crate::template::{Kind, Template};

/// Bazhen's presets, by key, as [`bazhen_protocol::presets::BUILTIN_PRESETS`] orders them.
const PRESETS: [(&str, &str); 3] = [
    ("lead", include_str!("../config/presets/lead.md")),
    ("worker", include_str!("../config/presets/worker.md")),
    ("reviewer", include_str!("../config/presets/reviewer.md")),
];

/// The presets Bazhen shipped once under another key, each with its key now: whoever was given one
/// then holds the preset it became.
const RENAMES: [(&str, &str); 1] = [("coordinator", "lead")];

const PROMPTS: [(Kind, &str); 4] = [
    (Kind::Bazhen, include_str!("../config/prompts/bazhen.md")),
    (Kind::Preset, include_str!("../config/prompts/preset.md")),
    (Kind::Minimal, include_str!("../config/prompts/minimal.md")),
    (
        Kind::AgentMail,
        include_str!("../config/prompts/agent-mail.md"),
    ),
];

/// Bazhen's presets. One that doesn't parse is a bug in Bazhen, which a test here catches: at run
/// time it is logged and left out.
pub(crate) fn presets() -> Vec<PresetDefinition> {
    PRESETS
        .iter()
        .filter_map(|(key, text)| {
            parse_preset(key, text.as_bytes(), PresetSource::Builtin)
                .map_err(|_| tracing::error!(preset = key, "bazhen: a built-in preset is broken"))
                .ok()
                .map(|file| file.preset)
        })
        .collect()
}

/// Bazhen's renamed presets, as a preset book takes them.
pub(crate) fn renames() -> Vec<(Preset, Preset)> {
    RENAMES
        .iter()
        .filter_map(|(old, now)| Some((Preset::parse(old)?, Preset::parse(now)?)))
        .collect()
}

/// Bazhen's prompt of `kind`. One that doesn't parse is a bug in Bazhen, which a test here
/// catches: at run time it is logged and says nothing.
pub(crate) fn prompt(kind: Kind) -> Template {
    PROMPTS
        .iter()
        .find(|(k, _)| *k == kind)
        .and_then(|(_, text)| Template::parse(kind, text.as_bytes()).ok())
        .unwrap_or_else(|| {
            tracing::error!(prompt = kind.name(), "bazhen: a built-in prompt is broken");
            Template::empty(kind)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ships_every_built_in_role_parsed_in_the_protocol_s_order() {
        let keys: Vec<String> = presets()
            .iter()
            .map(|r| r.key.as_str().to_owned())
            .collect();
        assert_eq!(keys, bazhen_protocol::presets::BUILTIN_PRESETS);
    }

    #[test]
    fn ships_no_role_file_with_a_line_the_role_goes_without() {
        for (key, text) in PRESETS {
            let file = parse_preset(key, text.as_bytes(), PresetSource::Builtin).unwrap();
            assert_eq!(file.notices, Vec::<String>::new(), "{key}");
        }
    }

    #[test]
    fn renames_only_keys_it_no_longer_ships_each_to_a_role_it_does() {
        let shipped = bazhen_protocol::presets::BUILTIN_PRESETS;
        let renames = renames();
        assert_eq!(renames.len(), RENAMES.len());
        for (old, now) in renames {
            assert_eq!(
                [&old, &now].map(|key| shipped.contains(&key.as_str())),
                [false, true],
                "{old} to {now}"
            );
        }
    }

    #[test]
    fn ships_every_prompt_parsed_using_every_placeholder_its_kind_fills_in() {
        for (kind, text) in PROMPTS {
            let template = Template::parse(kind, text.as_bytes()).unwrap();
            assert_eq!(template.omits(), Vec::<&str>::new(), "{}", kind.name());
        }
        assert_eq!(
            PROMPTS.map(|(kind, _)| kind),
            Kind::ALL,
            "one shipped prompt for each kind"
        );
    }
}
