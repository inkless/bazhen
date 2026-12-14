#![no_main]

use std::net::IpAddr;

use bazhen_peer::listener::unix_listener;
use bazhen_peer::tcp::{MAC_TIME_WAIT, SOCKET_FDINFO_SIZE, TcpSocket, socket_ends};
use libfuzzer_sys::fuzz_target;

// Any bytes, as `proc_pidfdinfo(PROC_PIDFDSOCKETINFO)` could write them: no reader may panic. A
// socket is read only from a `socket_fdinfo`'s size exactly, of kind TCP, protocol 6, family
// `AF_INET` or `AF_INET6` and a vflag naming one, with a generation count, a state up to
// TIME_WAIT, and both ends of one family; and written back over the bytes it came from, as
// `socket_fdinfo` lays it out, it reads as itself. A description of kind TCP is read as no socket
// only where it is one torn down as it closes: protocol 6, family `AF_INET` or `AF_INET6`, a vflag
// of 0 and state 0.
//
// A listener is read only from a `socket_fdinfo`'s size exactly, of kind `SOCKINFO_UN`, family
// and `sun_family` `AF_UNIX`, type `SOCK_STREAM`, `SO_ACCEPTCONN` set, a `sun_len` within
// `sun_path`, and a path up to its first NUL that is the name asked for; under no name, never.
fuzz_target!(|data: &[u8]| {
    listener(data);
    let read = socket_ends(data);
    if data.len() != SOCKET_FDINFO_SIZE {
        assert!(read.is_err());
        return;
    }
    let int = |at: usize| i32::from_ne_bytes(data[at..at + 4].try_into().unwrap());
    match read {
        Ok(Some(socket)) => {
            assert_eq!(int(256), 2);
            assert_eq!(int(180), 6);
            assert!(matches!(int(184), 2 | 30));
            assert_ne!(data[288] & 3, 0);
            assert_ne!(socket.id, 0);
            assert!(socket.state <= MAC_TIME_WAIT);
            assert_eq!(socket.local.is_ipv4(), socket.remote.is_ipv4());
            assert_eq!(socket_ends(&written(socket, data)), Ok(Some(socket)));
        }
        Ok(None) if int(256) == 2 => {
            assert_eq!(int(180), 6);
            assert!(matches!(int(184), 2 | 30));
            assert_eq!(data[288], 0);
            assert_eq!(int(344), 0);
        }
        Ok(None) | Err(_) => {}
    }
});

/// `socket` written over `background` at `struct socket_fdinfo`'s offsets, as the macOS SDK's
/// `sys/proc_info.h` lays them out.
fn written(socket: TcpSocket, background: &[u8]) -> Vec<u8> {
    let mut info = background.to_vec();
    let mut put = |at: usize, bytes: &[u8]| info[at..at + bytes.len()].copy_from_slice(bytes);
    let (family, vflag) = if socket.local.is_ipv4() {
        (2i32, 1u8)
    } else {
        (30, 2)
    };
    put(256, &2i32.to_ne_bytes());
    put(184, &family.to_ne_bytes());
    put(180, &6i32.to_ne_bytes());
    put(288, &[vflag]);
    put(344, &i32::from(socket.state).to_ne_bytes());
    put(272, &socket.id.to_ne_bytes());
    for (end, address, port) in [(socket.local, 312, 268), (socket.remote, 296, 264)] {
        put(port, &i32::from(end.port().to_be()).to_ne_bytes());
        match end.ip() {
            IpAddr::V4(v4) => put(address + 12, &v4.octets()),
            IpAddr::V6(v6) => put(address, &v6.octets()),
        }
    }
    info
}

/// What `unix_listener` must hold of `data`.
fn listener(data: &[u8]) {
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
}
