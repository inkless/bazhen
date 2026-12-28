#![no_main]

use bazhen_daemon::env_sources::{session_of, shell_of};
use libfuzzer_sys::fuzz_target;

// Any text at all, as another program could print it: reading it never panics, a session read
// names every variable it has, and a shell read is the absolute path the text ends with.
fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    if let Some(env) = session_of(text) {
        assert!(!env.is_empty() && env.keys().all(|name| !name.is_empty()));
    }
    if let Some(shell) = shell_of(text) {
        let shell = shell.to_str().unwrap_or_default();
        assert!(shell.starts_with('/') && !shell.contains(':'), "{shell:?}");
        assert!(text.trim_end().ends_with(shell));
    }
});
