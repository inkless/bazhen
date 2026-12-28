#![no_main]

use bazhen_peer::listener::{SOCKET_FDINFO_SIZE, unix_listener};
use libfuzzer_sys::fuzz_target;

// Any bytes, as `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` could write them: the reader may not panic.
//
// A listener is read only from a `socket_fdinfo`'s size exactly, of kind `SOCKINFO_UN`, family
// and `sun_family` `AF_UNIX`, type `SOCK_STREAM`, `SO_ACCEPTCONN` set, a `sun_len` within
// `sun_path`, and a path up to its first NUL that is the name asked for; under no name, never.
fuzz_target!(|data: &[u8]| {
    const NAME: &[u8] = b"term_0.sock";
    assert_eq!(unix_listener(data, &[]), None);
    let Some(read) = unix_listener(data, &[NAME]) else {
        return;
    };
    assert_eq!(data.len(), SOCKET_FDINFO_SIZE);
    let int = |at: usize| i32::from_ne_bytes(data[at..at + 4].try_into().unwrap());
    let short = |at: usize| i16::from_ne_bytes(data[at..at + 2].try_into().unwrap());
    assert_eq!((int(256), int(184), int(176)), (3, 1, 1));
    assert_ne!(short(188) & 0x2, 0);
    assert_eq!((read.queued, read.limit), (short(194), short(198)));
    let sun_len = usize::from(data[280]);
    assert_eq!(data[281], 1);
    assert!((2..=106).contains(&sun_len));
    let path = &data[282..280 + sun_len];
    assert_eq!(path.split(|&b| b == 0).next(), Some(NAME));
});
