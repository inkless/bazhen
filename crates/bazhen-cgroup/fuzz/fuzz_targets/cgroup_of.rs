#![no_main]

use bazhen_cgroup::{Leaves, cgroup_of};
use libfuzzer_sys::fuzz_target;

// Any bytes, as `/proc/<pid>/cgroup` could hold them: no reader may panic, a cgroup it names is one
// of the text's own lines, and a leaf's scope is a prefix of the cgroup.
fuzz_target!(|data: &[u8]| {
    if let Some(cgroup) = cgroup_of(data) {
        assert!(cgroup.starts_with('/'));
        assert!(
            data.split(|b| *b == b'\n')
                .any(|line| line == [b"0::", cgroup.as_bytes()].concat())
        );
        assert!(cgroup.starts_with(Leaves::TERMINAL.scope_of(cgroup)));
    }
    if let Ok(text) = std::str::from_utf8(data) {
        assert!(text.starts_with(Leaves::TERMINAL.scope_of(text)));
    }
});
