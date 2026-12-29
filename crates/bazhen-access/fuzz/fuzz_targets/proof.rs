#![no_main]

use bazhen_access::proof::{PROOF_MAX, check};
use libfuzzer_sys::fuzz_target;

// Any text at all, as a DPoP header could carry it: checking it never panics, and one that is taken
// is short enough, names a whole key, and is refused for another address.
fuzz_target!(|raw: &str| {
    if let Ok(proof) = check(raw, "http://127.0.0.1:7900/v1/pass") {
        assert!(raw.len() <= PROOF_MAX);
        assert_eq!(proof.key.first(), Some(&4));
        assert!(check(raw, "http://127.0.0.1:7900/v1/pairing").is_err());
    }
});
