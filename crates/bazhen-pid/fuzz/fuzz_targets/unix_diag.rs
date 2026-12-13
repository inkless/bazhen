#![no_main]

use bazhen_pid::listener::{Reply, ReplyError, reply, socket_inode};
use libfuzzer_sys::fuzz_target;

/// The fewest bytes a listed socket takes: a netlink header and a `unix_diag_msg`.
const SOCKET_LEN: usize = 32;

// Any bytes, as a sock_diag datagram or a `/proc/<pid>/fd/<n>` link could hold them: no reader may
// panic. A datagram lists no more sockets than its bytes can hold, and once read whole, a datagram
// that follows the dump's end is refused. A link names an inode only as `socket:[<inode>]`.
fuzz_target!(|data: &[u8]| {
    match reply(data, 1) {
        Ok(Reply { sockets, done }) => {
            assert!(sockets.len() * SOCKET_LEN <= data.len());
            if done {
                let after = [data, data].concat();
                assert!(matches!(reply(&after, 1), Err(ReplyError::Malformed(_))));
            }
        }
        Err(ReplyError::Refused(errno)) => assert!(errno > 0),
        Err(ReplyError::Malformed(_)) => {}
    }
    if let Some(inode) = socket_inode(data) {
        assert!(data.starts_with(b"socket:[") && data.ends_with(b"]"));
        assert_eq!(
            socket_inode(format!("socket:[{inode}]").as_bytes()),
            Some(inode)
        );
    }
});
