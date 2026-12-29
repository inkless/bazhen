#![no_main]

use bazhen_protocol::latest::{LATEST_MAX_BYTES, Latest, NEWS_MAX_CHARS, NEWS_MAX_LINES, Released};
use libfuzzer_sys::fuzz_target;

// Whatever GitHub, or whoever answers in its place, sends: a file that is taken names a version as it
// is written, holds nothing past its bounds and nothing a terminal or a page would act on, and reads
// the same again once the daemon has kept it.
fuzz_target!(|bytes: &[u8]| {
    let Ok(read) = Latest::read(bytes) else {
        return;
    };
    assert!(bytes.len() <= LATEST_MAX_BYTES);
    let version = read.checked().expect("what was read holds");
    assert_eq!(version.to_string(), read.version);
    assert_eq!(Released::parse(&read.version), Some(version));
    assert!(read.news.len() <= NEWS_MAX_LINES);
    for line in &read.news {
        assert!((1..=NEWS_MAX_CHARS).contains(&line.chars().count()));
        assert!(!line.chars().any(char::is_control));
    }
    let kept = serde_json::to_vec(&read).expect("it writes as JSON");
    assert_eq!(Latest::read(&kept), Ok(read));
});
