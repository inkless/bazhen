#![no_main]

use std::cell::Cell;
use std::io::{self, Write};

use bazhen_install::unpack::unpack;
use libfuzzer_sys::fuzz_target;

const FOLDER: &str = "bazhen-0.2.0-x86_64-unknown-linux-gnu";

/// Counts what is written.
struct Counted<'a>(&'a Cell<usize>);

impl Write for Counted<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.set(self.0.get() + bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `tar` with the right checksum in each header, or nearly every change of one ends at that.
fn summed(tar: &[u8]) -> Vec<u8> {
    let mut tar = tar.to_vec();
    let blocks = tar.chunks_exact_mut(512);
    for header in blocks.filter(|block| block[257..].starts_with(b"ustar")) {
        header[148..156].fill(b' ');
        let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
        header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    }
    tar
}

// Any bytes at all, as a tar: no more comes out than went in, each file is opened once, by a plain name,
// and what is taken for an archive has the six files, no more than it may have, and nothing after them.
fuzz_target!(|bytes: &[u8]| {
    unpacked(bytes);
    unpacked(&summed(bytes));
});

fn unpacked(bytes: &[u8]) {
    let written = Cell::new(0);
    let mut opened = Vec::new();
    let mut tar = bytes;
    let read = unpack(&mut tar, FOLDER, |entry| {
        assert!(!opened.contains(&entry.name));
        assert!(!entry.name.starts_with(['.', '-']));
        assert!(
            !entry
                .name
                .contains(|c: char| c == '/' || c.is_uppercase() || c.is_control())
        );
        opened.push(entry.name.clone());
        Ok(Counted(&written))
    });
    assert!(written.get() <= bytes.len());
    assert!(opened.len() <= 32);
    if let Ok(names) = read {
        assert_eq!(names, opened);
        for name in [
            "bazhen",
            "bazhen-daemon",
            "bazhen-holder",
            "bazhen-hook",
            "licences.txt",
            "install.json",
        ] {
            assert!(names.iter().any(|own| own == name));
        }
        assert!(tar.is_empty());
    }
}
