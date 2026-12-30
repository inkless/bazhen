#![no_main]

use bazhen_opencode::{Folders, goes_straight, makes_terminal, passed_on};
use libfuzzer_sys::fuzz_target;

const LOGIN: &str = "Basic b3BlbmNvZGU6c2VjcmV0";

const FOLDERS: Folders<'_> = Folders {
    here: "/a b",
    there: "/work/c d",
};

// Any bytes at all, as a program on this machine could send them to the door: none is let in without
// the login, and what is passed on holds one head, in which nobody else's login or address is left.
fuzz_target!(|bytes: &[u8]| {
    let at = ([127, 0, 0, 1], 9).into();
    if let Some(on) = passed_on(bytes, LOGIN, at, Some(FOLDERS)) {
        assert!(bytes.windows(LOGIN.len()).any(|w| w == LOGIN.as_bytes()));
        let end = on.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&on[..end]).unwrap();
        let named = |name: &str| {
            head.split(['\r', '\n'])
                .skip(1)
                .filter(|line| line.to_ascii_lowercase().trim_start().starts_with(name))
                .count()
        };
        assert_eq!((named("authorization:"), named("host:")), (0, 1));
        assert!(!head.replace("\r\n", "").contains(['\r', '\n']));
        // What the server reads as one that makes a terminal is seen to be one.
        if head.starts_with("POST /api/pty ") {
            assert!(makes_terminal(bytes));
        }
    }
    // What goes to a server unasked only reads, or names a session there in a path read one way.
    if goes_straight(bytes, |session| session == "ses_a") && !bytes.starts_with(b"GET /api/") {
        let path = bytes.split(|byte| *byte == b' ').nth(1).unwrap();
        let path = path.split(|byte| *byte == b'?').next().unwrap();
        let below = path.strip_prefix(b"/api/session/ses_a").unwrap();
        assert!(below.is_empty() || below.starts_with(b"/"));
        assert!(!below.contains(&b'.') && !below.contains(&b'%'));
    }
    if makes_terminal(bytes) {
        assert!(bytes.starts_with(b"POST /api/"));
    }
});
