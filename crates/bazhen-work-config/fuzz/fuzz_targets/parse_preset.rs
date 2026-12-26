#![no_main]

use bazhen_work_config::preset_file::{
    FILE_MAX, PROMPT_MAX, PresetFile, PresetSource, parse_preset, trim,
};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a user's preset file could hold them: parse_preset never panics, and a preset
// it reads has a title of 1 to 80 code points with no space at either end, as JavaScript's trim
// takes it (so U+0085 may stay, and Rust's own trim would wrongly take it), and a prompt of 1 to
// PROMPT_MAX UTF-16 units. The same bytes behind a front matter opening reach the YAML reader,
// which most random bytes otherwise don't.
fuzz_target!(|bytes: &[u8]| {
    if bytes.len() > FILE_MAX {
        return;
    }
    let mut framed = b"---\n".to_vec();
    framed.extend_from_slice(bytes);
    for text in [bytes, framed.as_slice()] {
        if let Ok(PresetFile { preset, .. }) = parse_preset("tester", text, PresetSource::User) {
            let title = preset.title.chars().count();
            assert!((1..=80).contains(&title));
            assert_eq!(trim(&preset.title), preset.title);
            let prompt = preset.prompt.encode_utf16().count();
            assert!((1..=PROMPT_MAX).contains(&prompt));
        }
    }
});
