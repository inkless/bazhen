#![no_main]

use bazhen_opencode::{address_in, answer, found_in, session_in};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as an opencode server could print or answer them: no decoder may panic, an
// address taken is one on this machine's loopback, a session's id is one step of a path, and what
// names a box is one line.
fuzz_target!(|bytes: &[u8]| {
    let _ = answer("/api/info", bytes);
    if let Some(found) = found_in(bytes) {
        assert!(found.at.ip().is_loopback());
        assert!(
            found
                .on
                .is_none_or(|on| !on.is_empty() && !on.contains(char::is_control))
        );
    }
    if let Ok(line) = std::str::from_utf8(bytes)
        && let Some((url, at)) = address_in(line)
    {
        assert!(at.ip().is_loopback());
        assert_eq!(url, format!("http://{at}"));
    }
    if let Ok(line) = std::str::from_utf8(bytes)
        && let Some(id) = session_in(line)
    {
        assert!(!id.is_empty() && !id.contains(['/', '?', '.', '%']));
    }
});
