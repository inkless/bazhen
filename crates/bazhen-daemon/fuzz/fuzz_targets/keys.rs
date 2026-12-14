#![no_main]

use std::collections::BTreeSet;

use bazhen_daemon::keys::parse_keys;
use bazhen_protocol::keys::TERMINAL_TEXT_MAX;
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as keys.toml could hold them: reading them never panics, a refusal of the whole
// file binds nothing, no chord is served twice, and each text served is one a terminal is sent.
fuzz_target!(|bytes: &[u8]| {
    let read = parse_keys(bytes);
    if read.problems.iter().any(|p| p.key == "keys.toml") {
        assert!(read.app.is_empty() && read.terminal.is_empty());
    }
    let chords: BTreeSet<&str> = read.terminal.iter().map(|k| k.chord.as_str()).collect();
    assert_eq!(chords.len(), read.terminal.len());
    let app: BTreeSet<&str> = read
        .app
        .iter()
        .flat_map(|k| k.chords.iter().map(String::as_str))
        .collect();
    assert_eq!(
        app.len(),
        read.app.iter().map(|k| k.chords.len()).sum::<usize>()
    );
    for key in &read.terminal {
        if let Some(text) = &key.text {
            assert!(!text.is_empty() && text.len() <= TERMINAL_TEXT_MAX);
        }
    }
});
