#![no_main]

use bazhen_protocol::remote::{Printed, REMOTE_PREFIX, TooMuch};
use libfuzzer_sys::fuzz_target;

/// The longest line of Bazhen's here, small enough that an input passes it.
const MAX: usize = 64;

// Whatever a login there prints: the lines meant for Bazhen are the same however the bytes came cut,
// none is longer than one may be, and each was printed with its prefix.
fuzz_target!(|input: (u8, Vec<u8>)| {
    let (every, printed) = input;
    let whole = Printed::new(MAX).take(&printed);
    let mut cut = Printed::new(MAX);
    let parts: Result<Vec<Vec<String>>, TooMuch> = printed
        .chunks(usize::from(every).max(1))
        .map(|part| cut.take(part))
        .collect();
    assert_eq!(parts.map(|lines| lines.concat()), whole);
    let text = String::from_utf8_lossy(&printed);
    for line in whole.into_iter().flatten() {
        // A mark stands for up to three bytes that are no text, and has three itself.
        assert!(line.chars().count() <= MAX);
        assert!(text.contains(&format!("{REMOTE_PREFIX}{line}")));
    }
});
