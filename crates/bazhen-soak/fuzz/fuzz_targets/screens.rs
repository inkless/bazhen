#![no_main]

use bazhen_soak::screen::{SIZE, attach_markers, screen_of, split_at_cursor};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a holder's snapshot or a view's stream could carry them, split where the
// first byte says: nothing panics, the same bytes draw the same screen, the lines above the cursor
// each end in a newline, and the cursor's own line has none.
fuzz_target!(|input: &[u8]| {
    let split = usize::from(input.first().copied().unwrap_or(0)) * input.len() / 256;
    let (snapshot, stream) = input.split_at(split);
    assert_eq!(screen_of(input, SIZE), screen_of(input, SIZE));
    let (above, line) = split_at_cursor(snapshot, SIZE);
    assert!(above.is_empty() || above.ends_with('\n'));
    assert!(!line.contains('\n'));
    let _ = attach_markers("r1", snapshot, stream, SIZE);
});
