//! JSON read into a `serde_json::Value` that means what a JavaScript peer reads.
//!
//! `serde_json`'s own `Value::deserialize`, with the `raw_value` feature the workspace and axum
//! turn on, reads an object whose first key is `$serde_json::private::RawValue` as that key's
//! value parsed again as JSON text, and does so from bytes and from another `Value` alike. So a
//! key a peer or a user names, once it sorts first, would change what the object says. Every
//! `Value` read from bytes from outside goes through `from_slice`, and every `Value` field of a
//! type read from them through `value`.

use std::fmt;

use serde::Deserializer;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// `bytes`, as JSON, into a `Value` whose every object key is only a key. Everything else
/// `serde_json` checks still holds: a repeated key keeps its last value, a lone surrogate is
/// refused, the nesting is limited, and nothing may follow the value.
///
/// # Errors
///
/// `serde_json`'s, when `bytes` isn't one JSON value; or, when `bytes` isn't UTF-8, an error that
/// says so, where `serde_json` would call the byte `expected value`.
pub fn from_slice(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let value = PlainValue.deserialize(&mut de).and_then(|value| {
        de.end()?;
        Ok(value)
    });
    value.map_err(|e| match std::str::from_utf8(bytes) {
        Ok(_) => e,
        Err(bad) => <serde_json::Error as serde::de::Error>::custom(format!(
            "the body isn't valid UTF-8 (byte {})",
            bad.valid_up_to()
        )),
    })
}

/// A `Value` field of a derived type, for `#[serde(deserialize_with = "bazhen_json::value")]`.
///
/// # Errors
///
/// The deserializer's, when what it holds isn't a JSON value.
pub fn value<'de, D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
    PlainValue.deserialize(d)
}

/// Reads a `Value` as `serde_json`'s does, but takes each object key as a plain string.
#[derive(Debug, Clone, Copy)]
pub struct PlainValue;

impl<'de> DeserializeSeed<'de> for PlainValue {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for PlainValue {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any valid JSON value")
    }

    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(Value::Bool(b))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(Value::Number(n.into()))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(Value::Number(n.into()))
    }

    fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
        Ok(Number::from_f64(n).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(Value::String(s.to_owned()))
    }

    fn visit_string<E>(self, s: String) -> Result<Value, E> {
        Ok(Value::String(s))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(PlainValue)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(PlainValue)?;
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    const TOKEN: &str = "$serde_json::private::RawValue";

    fn token_keyed(inner: &str) -> String {
        format!(
            "{{{}:{}}}",
            serde_json::to_string(TOKEN).unwrap(),
            serde_json::to_string(inner).unwrap()
        )
    }

    #[test]
    fn says_so_when_the_bytes_are_not_utf8_and_refuses_them_all_the_same() {
        for bytes in [&b"\xff"[..], b"{\"a\":\"\xc3\"}", b"[1] \xff"] {
            let refused = from_slice(bytes).unwrap_err().to_string();
            assert!(
                refused.starts_with("the body isn't valid UTF-8 (byte "),
                "{refused}"
            );
        }
        let refused = from_slice(b"{\"a\":\xff").unwrap_err().to_string();
        assert_eq!(refused, "the body isn't valid UTF-8 (byte 5)");
        assert!(
            from_slice(b"[1,")
                .unwrap_err()
                .to_string()
                .starts_with("EOF while parsing")
        );
    }

    #[test]
    fn reads_every_kind_of_json_value_as_serde_json_does() {
        let text =
            r#"{"b":[true,false],"n":[-1,18446744073709551615,0.5],"s":"x","z":null,"o":{"k":[]}}"#;
        let expected: Value = serde_json::from_str(text).unwrap();
        assert_eq!(from_slice(text.as_bytes()).unwrap(), expected);
        assert_eq!(PlainValue.deserialize(&expected).unwrap(), expected);
        assert_eq!(PlainValue.deserialize(expected.clone()).unwrap(), expected);
    }

    #[test]
    fn reads_a_key_named_like_serde_json_raw_value_as_only_a_key() {
        let text = token_keyed(r#"{"a":1}"#);
        let expected = json!({ TOKEN: r#"{"a":1}"# });
        assert_eq!(from_slice(text.as_bytes()).unwrap(), expected);
        let nested = format!(r#"[{text},{{"o":{text}}}]"#);
        assert_eq!(
            from_slice(nested.as_bytes()).unwrap(),
            json!([expected, { "o": expected }])
        );
        assert_eq!(PlainValue.deserialize(&expected).unwrap(), expected);
    }

    #[test]
    fn a_value_field_read_with_value_keeps_a_key_named_like_serde_json_raw_value() {
        #[derive(Deserialize)]
        struct Holds {
            #[serde(deserialize_with = "value")]
            payload: Value,
        }
        let text = format!(r#"{{"payload":{}}}"#, token_keyed("[1]"));
        let held: Holds = serde_json::from_str(&text).unwrap();
        assert_eq!(held.payload, json!({ TOKEN: "[1]" }));
    }

    #[test]
    fn refuses_what_serde_json_refuses() {
        for text in ["", "{", r#"{"a":1} 2"#, r#""\ud83d""#, "[1,]"] {
            assert!(from_slice(text.as_bytes()).is_err(), "{text}");
        }
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(from_slice(deep.as_bytes()).is_err());
        assert_eq!(from_slice(br#"{"a":1,"a":2}"#).unwrap(), json!({ "a": 2 }));
    }
}
