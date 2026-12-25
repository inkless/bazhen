#![no_main]

use std::collections::BTreeSet;
use std::time::Duration;

use bazhen_daemon::answers::{AskTable, parse_answers};
use libfuzzer_sys::fuzz_target;

const QUESTIONS: AskTable = AskTable {
    name: "questions",
    word: "lead",
    means: "whoever gave the task",
    time: Duration::from_mins(15),
    names: |name| name != "Bad",
};

fn fits(time: Option<Duration>) -> bool {
    time.is_none_or(|time| (Duration::from_mins(1)..=Duration::from_hours(21)).contains(&time))
}

// Any bytes at all, as answers.toml could hold them: reading them never panics, a refusal says at
// which key and why, a time taken is one a held request outlasts, and no agent is twice in a list,
// whatever the case of its name.
fuzz_target!(
    |bytes: &[u8]| match parse_answers(bytes, Some(&QUESTIONS)) {
        Ok(answers) => {
            assert!(fits(answers.permissions.no_after));
            for turns in answers.lists.values() {
                assert!(turns.iter().all(|turn| fits(turn.time)));
                let names: BTreeSet<_> = turns
                    .iter()
                    .map(|turn| turn.who.to_ascii_lowercase())
                    .collect();
                assert_eq!(names.len(), turns.len());
            }
        }
        Err(refused) => assert!(!refused.key.is_empty() && !refused.why.is_empty()),
    }
);
