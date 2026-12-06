#![no_main]

use bazhen_soak::worker::{Replies, printable, take_replies};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a soak terminal's input could carry them: nothing panics, a worker that
// got them in two reads, split where the first byte says, reads what one that got them whole
// does, and an echo prints only printable ASCII.
fuzz_target!(|input: &[u8]| {
    let whole = take_replies(input);
    let split = usize::from(input.first().copied().unwrap_or(0)) * input.len() / 256;
    let (first, second) = input.split_at(split);
    assert_eq!(take_replies(first).then(second), whole);
    assert_eq!(Replies::default().then(input), whole);
    assert!(printable(input).bytes().all(|b| (0x20..=0x7e).contains(&b)));
});
