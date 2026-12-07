#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::Value;

/// The key `serde_json`'s `Value` takes for a raw value's: `serde_json::raw::TOKEN`, which it
/// doesn't export.
const RAW_VALUE_KEY: &str = "$serde_json::private::RawValue";

fn names_the_token(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(names_the_token),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key == RAW_VALUE_KEY || names_the_token(value)),
        _ => false,
    }
}

// Any bytes at all: the reader takes exactly the JSON serde_json takes, reads it as serde_json does
// wherever no key is the raw value's, and reads what it writes back as the same value.
fuzz_target!(|bytes: &[u8]| {
    let theirs = serde_json::from_slice::<Value>(bytes);
    match bazhen_json::from_slice(bytes) {
        Err(_) => assert!(theirs.is_err(), "{theirs:?}"),
        Ok(ours) => {
            if !names_the_token(&ours) {
                assert_eq!(theirs.ok().as_ref(), Some(&ours));
            }
            let written = serde_json::to_vec(&ours).unwrap();
            assert_eq!(bazhen_json::from_slice(&written).ok(), Some(ours));
        }
    }
});
