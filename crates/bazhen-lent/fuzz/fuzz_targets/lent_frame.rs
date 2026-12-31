#![no_main]

use bazhen_lent::{Heard, heard};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as the server could send them in a text frame: reading them never panics, what is
// to be answered has an id of the message's own, and a call names no session but the one that stands
// where opencode puts it.
fuzz_target!(|bytes: &[u8]| {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let id = match heard(text) {
        Heard::Nothing => return,
        Heard::Begins { id, .. }
        | Heard::Lists { id }
        | Heard::Pings { id }
        | Heard::Other { id } => id,
        Heard::Calls(call) => {
            let said = bazhen_json::from_slice(text.as_bytes()).unwrap();
            assert_eq!(said["params"]["name"], call.tool.as_str());
            if let Some(session) = &call.session {
                let named = &said["params"]["_meta"]["ai.opencode/sessionID"];
                assert_eq!(*named, session.as_str());
            }
            call.id
        }
    };
    let said = bazhen_json::from_slice(text.as_bytes()).unwrap();
    assert_eq!(said["id"], id);
});
