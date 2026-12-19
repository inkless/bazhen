#![no_main]

use std::fmt;

use libfuzzer_sys::fuzz_target;
use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

/// The key `serde_json`'s `Value` takes for a raw value's: `serde_json::raw::TOKEN`, which it
/// doesn't export.
const RAW_VALUE_KEY: &str = "$serde_json::private::RawValue";

/// Whether any object key in the JSON is the raw value's, a value that a repeated key later
/// replaces included: serde_json reads such a value all the same, though no read keeps it.
struct NamesToken;

impl<'de> DeserializeSeed<'de> for NamesToken {
    type Value = bool;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<bool, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for NamesToken {
    type Value = bool;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_i64<E>(self, _: i64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_u64<E>(self, _: u64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_f64<E>(self, _: f64) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_str<E>(self, _: &str) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_unit<E>(self) -> Result<bool, E> {
        Ok(false)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
        let mut named = false;
        while let Some(item) = seq.next_element_seed(NamesToken)? {
            named |= item;
        }
        Ok(named)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
        let mut named = false;
        while let Some(key) = map.next_key::<String>()? {
            named |= key == RAW_VALUE_KEY;
            named |= map.next_value_seed(NamesToken)?;
        }
        Ok(named)
    }
}

fn names_the_token(bytes: &[u8]) -> bool {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    NamesToken.deserialize(&mut de).unwrap()
}

// Any bytes at all: the reader takes exactly the JSON serde_json takes, reads it as serde_json does
// wherever no key in the input is the raw value's, and reads what it writes back as the same value.
fuzz_target!(|bytes: &[u8]| {
    let theirs = serde_json::from_slice::<Value>(bytes);
    match bazhen_json::from_slice(bytes) {
        Err(_) => assert!(theirs.is_err(), "{theirs:?}"),
        Ok(ours) => {
            if !names_the_token(bytes) {
                assert_eq!(theirs.ok().as_ref(), Some(&ours));
            }
            let written = serde_json::to_vec(&ours).unwrap();
            assert_eq!(bazhen_json::from_slice(&written).ok(), Some(ours));
        }
    }
});
