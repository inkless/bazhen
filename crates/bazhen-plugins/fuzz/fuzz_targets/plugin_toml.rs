#![no_main]

use bazhen_plugins::PluginPart;
use bazhen_plugins::toml::parse;
use libfuzzer_sys::fuzz_target;

const KNOWN: [PluginPart; 2] = [
    PluginPart {
        name: "alerts",
        keys: &[],
        check: |_| Ok(()),
        both_want: |_, _| false,
        leads_to: None,
    },
    PluginPart {
        name: "links",
        keys: &["every_minutes", "patterns"],
        check: |_| Ok(()),
        both_want: |_, _| false,
        leads_to: None,
    },
];

// Any text at all, as a plugin.toml could hold it: reading it never panics, and one that is taken has
// a title that shows, and one or more parts, each once, with a program and a time limit in bounds.
fuzz_target!(|text: &str| {
    let Ok(read) = parse(text, &KNOWN) else {
        return;
    };
    assert!((1..=32).contains(&read.title.chars().count()));
    assert!(!read.title.chars().any(char::is_control));
    assert!((1..=KNOWN.len()).contains(&read.parts.len()));
    for part in &read.parts {
        assert!((1..=120).contains(&part.time_limit_seconds), "{part:?}");
        assert!(!part.run.chars().any(char::is_control), "{part:?}");
        let same = read.parts.iter().filter(|other| other.name == part.name);
        assert_eq!(same.count(), 1, "{read:?}");
    }
});
