#![no_main]

use std::time::Duration;

use bazhen_daemon::answers::parse_answers;
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as answers.toml could hold them: reading them never panics, a refusal says at
// which key and why, and a time taken is one a held request outlasts.
fuzz_target!(|bytes: &[u8]| match parse_answers(bytes) {
    Ok(asks) => assert!(asks.no_after.is_none_or(|time| {
        (Duration::from_mins(1)..=Duration::from_hours(21)).contains(&time)
    })),
    Err(refused) => assert!(!refused.key.is_empty() && !refused.why.is_empty()),
});
