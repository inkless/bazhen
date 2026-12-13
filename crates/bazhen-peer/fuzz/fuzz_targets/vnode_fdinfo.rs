#![no_main]

use bazhen_peer::listener::{VNODE_FDINFO_SIZE, vnode_file};
use libfuzzer_sys::fuzz_target;

// Any bytes, as `proc_pidfdinfo(PROC_PIDFDVNODEPATHINFO)` could write them: no reader may panic.
// A file is read only from a `vnode_fdinfowithpath`'s size exactly, whose `vst_mode` is a regular
// file's and whose `vst_ino` isn't 0, and it is the `vst_dev` and `vst_ino` written there.
fuzz_target!(|data: &[u8]| {
    let Some(file) = vnode_file(data) else {
        return;
    };
    assert_eq!(data.len(), VNODE_FDINFO_SIZE);
    let mode = u16::from_ne_bytes(data[28..30].try_into().unwrap());
    assert_eq!(mode & 0o170_000, 0o100_000);
    assert_ne!(file.ino, 0);
    assert_eq!(
        file.dev,
        u32::from_ne_bytes(data[24..28].try_into().unwrap())
    );
    assert_eq!(
        file.ino,
        u64::from_ne_bytes(data[32..40].try_into().unwrap())
    );
});
