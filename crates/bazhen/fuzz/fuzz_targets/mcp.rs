#![no_main]

use bazhen::mcp::{Message, Unread, message};
use libfuzzer_sys::fuzz_target;

// Any bytes at all, as a client on the MCP server's stdin could send them: reading a message never
// panics, and whatever is answered under an id was given that id as a string or a number.
fuzz_target!(|line: &[u8]| {
    match message(line) {
        Ok(Message::Request { id, .. }) | Err(Unread::NotRequest { id }) => {
            assert!(id.is_string() || id.is_number());
        }
        Ok(Message::Notification) | Err(Unread::NotJson | Unread::Batch) => {}
    }
});
