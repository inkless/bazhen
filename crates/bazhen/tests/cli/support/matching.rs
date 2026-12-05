//! Comparing what the CLI sent with what a test expects of it.

use serde_json::Value;

use super::Res;

/// What `masked` puts in place of an idempotency key the CLI made fresh, as a UUID v4.
pub(crate) const KEY: &str = "<a fresh UUID v4>";

fn is_uuid_v4(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    let lengths: Vec<usize> = groups.iter().map(|g| g.len()).collect();
    let hex = |g: &&str| g.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let [_, _, version, variant, _] = groups.as_slice() else {
        return false;
    };
    lengths == [8, 4, 4, 4, 12]
        && groups.iter().all(hex)
        && version.starts_with('4')
        && variant.starts_with(['8', '9', 'a', 'b'])
}

/// `value` with each `idempotencyKey` that is a UUID v4 read as `KEY`.
pub(crate) fn masked(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, field)| {
                    let field = match field {
                        Value::String(key) if name == "idempotencyKey" && is_uuid_v4(key) => {
                            Value::String(KEY.into())
                        }
                        other => masked(other),
                    };
                    (name.clone(), field)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(masked).collect()),
        other => other.clone(),
    }
}

fn holds(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(got), Value::Object(want)) => want
            .iter()
            .all(|(name, w)| got.get(name).is_some_and(|g| holds(g, w))),
        (Value::Array(got), Value::Array(want)) => {
            got.len() == want.len() && got.iter().zip(want).all(|(g, w)| holds(g, w))
        }
        _ => actual == expected,
    }
}

/// Whether `actual` holds every field of `expected`, at any depth, with the same value; an
/// array holds exactly as many items, each holding its counterpart's fields. An idempotency key
/// is compared as `masked` reads it.
pub(crate) fn contains(actual: &Value, expected: &Value) -> Res<()> {
    let actual = masked(actual);
    if holds(&actual, expected) {
        return Ok(());
    }
    Err(format!("{actual:#}\ndoesn't hold\n{expected:#}").into())
}
