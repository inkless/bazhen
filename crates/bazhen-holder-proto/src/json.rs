//! How a JSON body is read so that it means what the zod schema says, where serde alone would
//! say something else: a derived struct accepts a JSON array as its fields in order, a plain
//! `Option` field takes `null` for missing and missing for `null`, and a struct refuses a key
//! given twice where JavaScript keeps the last. Every body is read into a `Value` first, by
//! `read`, which keeps the last of a repeated key and refuses a lone surrogate anywhere, then
//! checked to be an object, and each field of a struct type goes through `object`.
//!
//! `read` and `PlainValue` are the only way this crate makes a `Value`: `serde_json`'s own
//! `Value::deserialize`, with the workspace's `raw_value`, reads an object whose first key is
//! `$serde_json::private::RawValue` as that key's value parsed again as JSON text, so an
//! environment variable or a tag of that name would read as something else.

use std::fmt;

use serde::de::{DeserializeOwned, DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Number, Value};

/// A body's bytes, as JSON, into a `Value` whose every object key is only a key.
pub(crate) fn read(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let value = PlainValue.deserialize(&mut de)?;
    de.end()?;
    Ok(value)
}

/// Reads a `Value` as `serde_json`'s does, but takes each object key as a plain string.
struct PlainValue;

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

/// A body's JSON, as an object, read into `T`.
pub(crate) fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, serde_json::Error> {
    an_object(&value)?;
    T::deserialize(value)
}

/// `from_value`, from a borrow.
pub(crate) fn from_ref<T: DeserializeOwned>(value: &Value) -> Result<T, serde_json::Error> {
    an_object(value)?;
    T::deserialize(value)
}

fn an_object(value: &Value) -> Result<(), serde_json::Error> {
    if value.is_object() {
        Ok(())
    } else {
        Err(serde_json::Error::custom(format!(
            "expected an object, not {}",
            kind(value)
        )))
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// A field of a struct type: an object, never an array.
pub(crate) fn object<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<T, D::Error> {
    from_value(PlainValue.deserialize(d)?).map_err(D::Error::custom)
}

/// An optional field, as zod's `.optional()`: it may be left out, and is never `null`. Taken with
/// `#[serde(default)]`, which is what lets it be left out.
pub(crate) fn optional<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// An optional field of a struct type.
pub(crate) fn optional_object<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    object(d).map(Some)
}

/// A nullable field, as zod's `.nullable()`: it may be `null`, and is never left out. With
/// `deserialize_with` and no default, serde refuses the field missing.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}

/// A nullable field of a struct type.
pub(crate) fn nullable_object<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<Option<T>, D::Error> {
    match PlainValue.deserialize(d)? {
        Value::Null => Ok(None),
        value => from_value(value).map(Some).map_err(D::Error::custom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_kind_of_json_value_as_serde_json_does() {
        let text =
            r#"{"b":[true,false],"n":[-1,18446744073709551615,0.5],"s":"x","z":null,"o":{"k":[]}}"#;
        let expected: Value = serde_json::from_str(text).unwrap();
        assert_eq!(read(text.as_bytes()).unwrap(), expected);
        assert_eq!(PlainValue.deserialize(&expected).unwrap(), expected);
        assert_eq!(PlainValue.deserialize(expected.clone()).unwrap(), expected);
    }
}
