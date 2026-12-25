#![no_main]

use bazhen_daemon::config::{DEFAULT_PORT, mistakes, parse_config, resolve_config};
use libfuzzer_sys::fuzz_target;

const FILE: &str = "/home/u/.config/bazhen/config.toml";

// Any bytes at all, as config.toml could hold them: reading them never panics, a refusal names
// the file, and what is taken resolves, with nothing set in the environment, without panicking,
// to the file's port or the default. A check of the same bytes finds a mistake whenever a daemon
// would refuse them, each on a line the file has.
fuzz_target!(|bytes: &[u8]| {
    let refused = match parse_config(FILE, bytes) {
        Err(refused) => {
            assert!(refused.0.starts_with(&format!("{FILE}: ")), "{refused}");
            true
        }
        Ok(file) => match resolve_config(&file, &|_| None) {
            Err(_) => true,
            Ok(config) => {
                assert_eq!(config.port, file.port.unwrap_or(DEFAULT_PORT));
                false
            }
        },
    };
    let found = mistakes(bytes, &|_| None);
    assert!(
        !refused || !found.is_empty(),
        "refused, and no mistake found"
    );
    let lines = bytes.iter().filter(|&&b| b == b'\n').count() + 1;
    for mistake in &found {
        assert!(
            mistake.line.is_none_or(|line| (1..=lines).contains(&line)),
            "{mistake:?}"
        );
    }
});
