#![no_main]

use bazhen_work::fuzzed::{
    answered, answering, asked, checked, linking, note_reopening, passing, starting, waiting_for,
};
use bazhen_work::{LINK_ADDRESS_MAX_CHARS, LINK_LABELS_MAX, LINK_WORDS_MAX_CHARS, WAITS_ON_MAX};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a body POST /v1/tasks could be sent: reading them never panics, and a task
// taken holds to the rules, its title trimmed, and is kept as JSON that names the human as its
// caller. As one that starts an agent on a task, a folder taken names one; as one that opens a task again, a note taken is trimmed and says something;
// as one that answers a question, a text taken is one a message may hold; as one that says what a
// task waits for, it names each once and no more than a task may; as one that links a task, its
// address is one line of ASCII, and what is said of it is trimmed and says something. As the rest of
// a line the links script prints, what it says of its address holds to the same. As all the script
// prints, what is said of the lines that can't be used names one a line, in text a terminal may show.
fuzz_target!(|bytes: &[u8]| {
    if let Some(task) = asked(bytes).unwrap() {
        assert!((1..=200).contains(&task.key.chars().count()));
        assert!((1..=200).contains(&task.title.chars().count()));
        assert_eq!(task.title.trim(), task.title);
        let kept = bazhen_json::from_slice(task.kept.as_bytes()).unwrap();
        assert_eq!(kept["caller"], serde_json::Value::Null);
    }
    if let Some((key, cwd)) = starting(bytes) {
        assert!((1..=200).contains(&key.chars().count()));
        assert!(cwd.is_none_or(|cwd| !cwd.is_empty()));
    }
    if let Some(note) = note_reopening(bytes) {
        assert!(!note.is_empty());
        assert_eq!(note.trim(), note);
    }
    if let Some(mut on) = waiting_for(bytes) {
        let named = on.len();
        assert!(named <= WAITS_ON_MAX);
        on.sort();
        on.dedup();
        assert_eq!(on.len(), named);
    }
    if let Some((address, said)) = linking(bytes) {
        assert!(address.starts_with("http"));
        assert!(address.len() <= LINK_ADDRESS_MAX_CHARS);
        assert!(address.bytes().all(|b| b.is_ascii_graphic()));
        holds(&said);
    }
    if let Ok(rest) = std::str::from_utf8(bytes) {
        for said in answered(rest) {
            holds(&said);
        }
        let (said, usable) = checked(rest);
        assert!(said.ends_with('\n'));
        assert!(said.lines().all(|line| !line.contains(char::is_control)));
        assert!(usable || said.lines().all(|line| line.starts_with("line ")));
    }
    if let Some(text) = answering(bytes) {
        assert!((1..=20_000).contains(&text.chars().count()));
    }
    if let Some(agent) = passing(bytes) {
        assert!(!agent.is_empty());
        assert_eq!(agent.trim(), agent);
    }
});

/// Asserts that a link may hold a name and labels of these words.
fn holds(said: &[String]) {
    assert!(said.len() <= 1 + LINK_LABELS_MAX);
    for words in said {
        assert!((1..=LINK_WORDS_MAX_CHARS).contains(&words.chars().count()));
        assert_eq!(words.trim(), words);
    }
}
