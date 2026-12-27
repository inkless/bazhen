#![no_main]

use bazhen_opencode::{address_in, answer};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as an opencode server could print or answer them: neither decoder may panic,
// and an address taken is one on this machine's loopback.
fuzz_target!(|bytes: &[u8]| {
    let _ = answer("/api/info", bytes);
    if let Ok(line) = std::str::from_utf8(bytes)
        && let Some((url, at)) = address_in(line)
    {
        assert!(at.ip().is_loopback());
        assert_eq!(url, format!("http://{at}"));
    }
});
