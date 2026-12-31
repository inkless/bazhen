#![no_main]

use bazhen_protocol::text::trim;
use bazhen_work_config::preset_file::FILE_MAX;
use bazhen_work_config::skills::{DESCRIPTION_MAX, described};
use libfuzzer_sys::fuzz_target;

// Any text at all, as a person's SKILL.md could hold it: described never panics, and what it reads
// is a description of 1 to DESCRIPTION_MAX code points with no space at either end. The same text
// behind the front matter of a skill reaches the rest, which most random text otherwise doesn't.
fuzz_target!(|text: &str| {
    if text.len() > FILE_MAX {
        return;
    }
    let framed = format!("---\nname: tester\n{text}");
    for text in [text, framed.as_str()] {
        if let Ok(description) = described("tester", text) {
            assert!((1..=DESCRIPTION_MAX).contains(&description.chars().count()));
            assert_eq!(trim(&description), description);
        }
    }
});
