#![no_main]

use bazhen_config::env_frame::{Whole, framed, read};
use libfuzzer_sys::fuzz_target;

const MARK: &[u8] = b"m";

// Any bytes at all, as rc files could print them around and between the marks: reading them never
// panics, no variable read has an empty name, one holding `=` or a NUL, or a value holding a NUL,
// and what was read is read again the same from a frame of its own. Shown the bytes a few at a time,
// `Whole` says they hold an environment exactly once `read` would read one.
fuzz_target!(|bytes: &[u8]| {
    let mut whole = Whole::new(MARK);
    for end in (0..bytes.len()).step_by(3).chain([bytes.len()]) {
        let so_far = &bytes[..end];
        assert_eq!(whole.is_in(so_far), read(so_far, MARK).is_some());
    }
    let Some(env) = read(bytes, MARK) else {
        return;
    };
    for (name, value) in &env {
        let (name, value) = (name.as_encoded_bytes(), value.as_encoded_bytes());
        assert!(!name.is_empty() && !name.contains(&b'=') && !name.contains(&0));
        assert!(!value.contains(&0));
    }
    let again = read(&framed(MARK, env.clone().into_iter()), MARK);
    assert_eq!(again, Some(env));
});
