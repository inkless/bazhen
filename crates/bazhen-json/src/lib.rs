//! JSON read into a `serde_json::Value` that means what a JavaScript peer reads.
//!
//! `serde_json`'s own `Value::deserialize`, with the `raw_value` feature the workspace and axum
//! turn on, reads an object whose first key is `$serde_json::private::RawValue` as that key's
//! value parsed again as JSON text, and does so from bytes and from another `Value` alike. So a
//! key a peer or a user names, once it sorts first, would change what the object says. Every
//! `Value` read from bytes from outside goes through `from_slice`, and every `Value` field of a
//! type read from them through `value`. A refusal of such JSON goes to a log through `unquoted`.

use std::fmt;

use serde::Deserializer;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::error::Category;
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

/// `err` as a log may tell it, which is never a value the JSON held: serde's words for broken
/// syntax or a text cut short are its own, and so is a missing field's name, which the type wrote.
/// A value of the wrong type, an unknown field or variant, or a type's own refusal quotes what it
/// refused, which may be text a person typed or a message.
pub fn unquoted(err: &serde_json::Error) -> String {
    match err.classify() {
        Category::Syntax | Category::Eof => err.to_string(),
        Category::Io => match err.io_error_kind() {
            Some(kind) => format!("an I/O error: {kind}"),
            None => "an I/O error".to_owned(),
        },
        Category::Data => {
            let said = missing_field(err).map_or_else(
                || "a value it can't read".to_owned(),
                |field| format!("missing field `{field}`"),
            );
            if err.line() == 0 {
                said
            } else {
                format!("{said}, at line {} column {}", err.line(), err.column())
            }
        }
    }
}

/// The field a data error says is missing: serde writes ``missing field `name` `` from the name the
/// type gave the field, never from the JSON. Only a name of letters, digits, `_` and `-` is taken,
/// so a type's own refusal worded the same way can't carry other text through.
fn missing_field(err: &serde_json::Error) -> Option<String> {
    let text = err.to_string();
    let said = if err.line() == 0 {
        text.as_str()
    } else {
        text.strip_suffix(&format!(" at line {} column {}", err.line(), err.column()))?
    };
    let field = said.strip_prefix("missing field `")?.strip_suffix('`')?;
    let named = !field.is_empty()
        && field
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    named.then(|| field.to_owned())
}

/// A `serde_json` error that tells itself only as [`unquoted`] does, in its Display and its Debug
/// alike, and gives no source: one that kept serde's error as its source would hand the quoted
/// value to whatever walks the chain.
pub struct Unquoted(serde_json::Error);

impl From<serde_json::Error> for Unquoted {
    fn from(err: serde_json::Error) -> Self {
        Self(err)
    }
}

impl fmt::Display for Unquoted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&unquoted(&self.0))
    }
}

impl fmt::Debug for Unquoted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Unquoted").field(&unquoted(&self.0)).finish()
    }
}

impl std::error::Error for Unquoted {}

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
    fn tells_where_each_kind_of_error_lay_and_never_a_value_the_json_held() {
        #[derive(Debug, Deserialize)]
        enum Kind {
            Known,
        }
        struct Failing;
        impl std::io::Read for Failing {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "s3cret",
                ))
            }
        }
        let data =
            serde_json::from_str::<std::collections::BTreeMap<String, u64>>(r#"{"pid":"s3cret"}"#)
                .unwrap_err();
        let variant = serde_json::from_str::<Kind>(r#""s3cret""#).unwrap_err();
        let syntax = serde_json::from_str::<Value>(r#"{"a":"s3cret" x}"#).unwrap_err();
        let eof = serde_json::from_str::<Value>(r#"{"a":"s3cret""#).unwrap_err();
        let io = serde_json::from_reader::<_, Value>(Failing).unwrap_err();
        let told = [&data, &variant, &syntax, &eof, &io].map(unquoted);
        for quoted in [&data, &variant, &io] {
            assert!(quoted.to_string().contains("s3cret"), "{quoted}");
        }
        assert!(told.iter().all(|told| !told.contains("s3cret")), "{told:?}");
        assert_eq!(
            told,
            [
                "a value it can't read, at line 1 column 15",
                "a value it can't read, at line 1 column 8",
                "expected `,` or `}` at line 1 column 15",
                "EOF while parsing an object at line 1 column 13",
                "an I/O error: permission denied",
            ]
        );
        let unplaced = from_slice(b"\xff").unwrap_err();
        assert_eq!(unquoted(&unplaced), "a value it can't read");
    }

    #[test]
    fn an_unquoted_error_tells_no_value_however_it_is_formatted() {
        let quoted =
            serde_json::from_str::<std::collections::BTreeMap<String, u64>>(r#"{"pid":"s3cret"}"#)
                .unwrap_err();
        assert!(format!("{quoted:?}").contains("s3cret"), "{quoted:?}");
        let held = Unquoted::from(quoted);
        let told = [format!("{held}"), format!("{held:?}"), format!("{held:#?}")];
        assert!(told.iter().all(|told| !told.contains("s3cret")), "{told:?}");
        assert!(
            told.iter().all(|told| told.contains("line 1 column 15")),
            "{told:?}"
        );
        assert!(std::error::Error::source(&held).is_none());
    }

    #[test]
    fn names_a_missing_field_as_its_type_names_it() {
        #[derive(Debug, Deserialize)]
        struct Hello {
            protocol: Vec<String>,
        }
        let read: Hello = serde_json::from_value(json!({ "protocol": ["1.0"] })).unwrap();
        assert_eq!(read.protocol, ["1.0"]);
        let placed = serde_json::from_str::<Hello>("{}").unwrap_err();
        let unplaced = serde_json::from_value::<Hello>(json!({})).unwrap_err();
        assert_eq!(
            [&placed, &unplaced].map(unquoted),
            [
                "missing field `protocol`, at line 1 column 2",
                "missing field `protocol`"
            ]
        );
    }

    #[test]
    fn refuses_an_unknown_field_without_naming_it() {
        #[derive(Debug, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Hello {}
        let refused = serde_json::from_str::<Hello>(r#"{"s3cret":1}"#).unwrap_err();
        assert!(refused.to_string().contains("s3cret"), "{refused}");
        let told = unquoted(&refused);
        assert!(!told.contains("s3cret"), "{told}");
        assert_eq!(told, "a value it can't read, at line 1 column 9");
    }

    #[test]
    fn names_a_missing_field_only_by_a_name_a_type_could_give_it() {
        let told = |said: &str| unquoted(&<serde_json::Error as serde::de::Error>::custom(said));
        assert_eq!(
            ["exit_code", "exit-code", "Code2"]
                .map(|name| told(&format!("missing field `{name}`"))),
            ["exit_code", "exit-code", "Code2"].map(|name| format!("missing field `{name}`"))
        );
        for said in [
            "missing field `a: s3cret`",
            "missing field `s3cret.`",
            "missing field ``",
            "missing field `s3cret` and more",
        ] {
            let told = told(said);
            assert!(!told.contains("s3cret"), "{told}");
            assert_eq!(told, "a value it can't read", "{said}");
        }
    }

    #[test]
    fn refuses_an_unknown_variant_without_naming_it() {
        #[derive(Debug, Deserialize)]
        enum Status {
            Exited,
        }
        let refused = serde_json::from_value::<Status>(json!("s3cret")).unwrap_err();
        assert!(refused.to_string().contains("s3cret"), "{refused}");
        let told = unquoted(&refused);
        assert!(!told.contains("s3cret"), "{told}");
        assert_eq!(told, "a value it can't read");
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
