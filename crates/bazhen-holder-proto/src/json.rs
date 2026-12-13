//! How a JSON body is read so that it means what the zod schema says, where serde alone would
//! say something else: a derived struct accepts a JSON array as its fields in order, a plain
//! `Option` field takes `null` for missing and missing for `null`, and a struct refuses a key
//! given twice where JavaScript keeps the last. Every body is read into a `Value` first, by
//! `read`, which keeps the last of a repeated key and refuses a lone surrogate anywhere, then
//! checked to be an object, and each field of a struct type goes through `object`. A refusal
//! names the field and not the value, so `cwd: a value it can't read`.
//!
//! `bazhen_json`'s `from_slice`, through `read`, and `PlainValue` are the only way this crate makes a
//! `Value`, so an environment variable or a tag named like `serde_json`'s raw value token reads as
//! only a name.

use std::fmt;

use bazhen_json::{PlainValue, unquoted};
use serde::de::{DeserializeOwned, DeserializeSeed, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Why a body wasn't read, told as a log or a peer may see it: by the field and the position, and
/// never by a value the body held. A field's refusal keeps none of its words, since serde's quote
/// the value they refuse and a type's own may too; the field's type says what it takes.
pub(crate) enum Refusal {
    NotUtf8 {
        valid_up_to: usize,
    },
    NotObject(&'static str),
    Field {
        path: Option<String>,
        error: serde_json::Error,
    },
}

impl Refusal {
    /// The refusal with serde's words and the value they quote, for a test to tell which rule
    /// refused.
    #[cfg(test)]
    pub(crate) fn quoted(&self) -> String {
        match self {
            Self::Field {
                path: Some(path),
                error,
            } => format!("{path}: {error}"),
            Self::Field { path: None, error } => error.to_string(),
            refusal => refusal.to_string(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 { valid_up_to } => {
                write!(f, "the body isn't valid UTF-8 (byte {valid_up_to})")
            }
            Self::NotObject(kind) => write!(f, "expected an object, not {kind}"),
            Self::Field {
                path: Some(path),
                error,
            } => write!(f, "{path}: {}", unquoted(error)),
            Self::Field { path: None, error } => f.write_str(&unquoted(error)),
        }
    }
}

impl fmt::Debug for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Refusal").field(&self.to_string()).finish()
    }
}

/// `bytes`, as JSON, into a `Value`.
pub(crate) fn read(bytes: &[u8]) -> Result<Value, Refusal> {
    bazhen_json::from_slice(bytes).map_err(|error| match std::str::from_utf8(bytes) {
        Ok(_) => Refusal::Field { path: None, error },
        Err(bad) => Refusal::NotUtf8 {
            valid_up_to: bad.valid_up_to(),
        },
    })
}

/// A body's JSON, as an object, read into `T`.
pub(crate) fn from_value<T: DeserializeOwned>(value: Value) -> Result<T, Refusal> {
    an_object(&value)?;
    located(value)
}

/// `from_value`, from a borrow.
pub(crate) fn from_ref<T: DeserializeOwned>(value: &Value) -> Result<T, Refusal> {
    an_object(value)?;
    located(value)
}

/// `T` read from `d`, a refusal told with the path of the field it came from.
fn located<'de, D, T>(d: D) -> Result<T, Refusal>
where
    D: Deserializer<'de, Error = serde_json::Error>,
    T: DeserializeOwned,
{
    serde_path_to_error::deserialize(d).map_err(|e| {
        let path = e.path().to_string();
        Refusal::Field {
            path: (path != ".").then_some(path),
            error: e.into_inner(),
        }
    })
}

fn an_object(value: &Value) -> Result<(), Refusal> {
    if value.is_object() {
        Ok(())
    } else {
        Err(Refusal::NotObject(kind(value)))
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
