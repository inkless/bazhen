#![no_main]

use bazhen_install::sums::sum_of;
use libfuzzer_sys::fuzz_target;

const NAME: &str = "bazhen-0.2.0-aarch64-apple-darwin.tar.gz";

// Any bytes at all: a sum that is found is a whole SHA-256 in hex, on a line with the file's name, and
// that name is on no other line.
fuzz_target!(|bytes: &[u8]| {
    if let Some(sum) = sum_of(bytes, NAME) {
        assert_eq!(sum.len(), 64);
        assert!(sum.bytes().all(|b| b"0123456789abcdef".contains(&b)));
        let text = std::str::from_utf8(bytes).unwrap();
        // A name is all that comes after a line's first two spaces, so one with more before it is another.
        let its: Vec<_> = text
            .lines()
            .filter_map(|line| line.split_once("  "))
            .filter(|(_, name)| *name == NAME)
            .collect();
        assert_eq!(its, [(sum, NAME)]);
    }
});
