#![no_main]

use bazhen_work::fuzzed::{asked_of_projects, is_project_id};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a body the routes under POST /v1/projects could be sent: reading them never
// panics, and one taken holds to the rules, a name trimmed, no longer than a
// project's may be and in no case a project's id.
fuzz_target!(|bytes: &[u8]| {
    for asked in asked_of_projects(bytes) {
        assert!((1..=200).contains(&asked.key.chars().count()));
        if let Some(name) = asked.name {
            assert!((1..=60).contains(&name.chars().count()));
            assert_eq!(name.trim(), name);
            assert!(!is_project_id(&name.to_lowercase()));
        }
    }
});
