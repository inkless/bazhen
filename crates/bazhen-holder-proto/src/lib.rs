//! `holder/1`: what the daemon and a `bazhen-holder` say over the holder's Unix socket, as
//! `packages/protocol/src/holder.ts` and `holder-frame.ts` speak it too. This crate's
//! `emit_fixtures` example writes the current version's fixtures to
//! `packages/protocol/fixtures/holder/`, which hold every other speaker to it; an older version's
//! are what its peers really sent, frozen, and hold this crate to them.
//!
//! Bytes ↔ values only, with no I/O. Three things a peer could send are refused here and accepted
//! there, and no conforming encoder sends any: an integer spelled as a float (`80.0`, `8e1`,
//! `-0`), a number past a double's range (`1e400`), even in a field nobody reads, and JSON nested
//! deeper than 128 levels.

pub mod body;
mod frame;
mod json;
#[cfg(feature = "schema")]
pub mod schema;
mod terminal_colours;
mod version;

pub use frame::{
    EncodeError, FrameDecoder, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, MOST_SNAPSHOT_TEXT, Malformed,
    Reply, Request, RequestId, SNAPSHOT_HEAD, SnapshotFrame, reply_code, reply_decoder,
    request_code, request_decoder, request_name,
};
pub use version::{PROTOCOL_VERSION, Version, negotiate};

use body::{FrozenProtocol, SpawnSpec, Versions};
use thiserror::Error;

/// Why a holder won't start from a spawn spec.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SpawnSpecError {
    /// The daemon speaks no major this build does; the rest of the spec, in a schema this build
    /// doesn't know, is left unread.
    #[error("the daemon shares no major with this holder")]
    NoSharedVersion { protocol: Versions },
    #[error("invalid spawn spec: {0}")]
    Invalid(Malformed),
}

/// The spawn spec a holder reads from its stdin: `protocol` first, which is frozen, then the rest
/// in this build's schema. The holder bounds what it reads; a spec fits in `MAX_REQUEST_BYTES`.
///
/// # Errors
///
/// `NoSharedVersion` when the daemon's versions share no major with this build, `Invalid` when
/// the spec isn't one.
pub fn decode_spawn_spec(bytes: &[u8]) -> Result<SpawnSpec, SpawnSpecError> {
    let invalid = |e: json::Refusal| SpawnSpecError::Invalid(Malformed::new(e.to_string()));
    let value = json::read(bytes).map_err(invalid)?;
    let frozen: FrozenProtocol = json::from_ref(&value).map_err(invalid)?;
    if !version::speaks(&frozen.protocol.texts()) {
        return Err(SpawnSpecError::NoSharedVersion {
            protocol: frozen.protocol,
        });
    }
    json::from_value(value).map_err(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The name `serde_json`'s `Value` gives a raw value: with the workspace's `raw_value`, it
    /// reads an object whose first key is this as that key's value, read again as JSON text.
    const RAW_VALUE_TOKEN: &str = "$serde_json::private::RawValue";

    fn spec_with(env: &str, size: &str) -> Vec<u8> {
        format!(
            r#"{{"protocol":["1.0"],"terminalId":"t","socket":"/s","tags":{{}},"size":{size},"argv":["sh"],"cwd":"/","env":{env},"generation":1}}"#
        )
        .into_bytes()
    }

    fn spec_with_env(env: &str) -> Vec<u8> {
        spec_with(env, r#"{"cols":1,"rows":1}"#)
    }

    #[test]
    fn an_env_name_equal_to_serde_json_raw_value_token_is_only_a_name() {
        let token = serde_json::to_string(RAW_VALUE_TOKEN).unwrap();
        for (env, value) in [
            (format!(r#"{{"A":"1",{token}:"[2e233t"}}"#), "[2e233t"),
            (format!(r#"{{{token}:"[2e233t","A":"1"}}"#), "[2e233t"),
            (
                format!(r#"{{{token}:"{{\"A\":\"1\"}}","A":"1"}}"#),
                r#"{"A":"1"}"#,
            ),
        ] {
            let spec = decode_spawn_spec(&spec_with_env(&env)).expect(&env);
            let expected = BTreeMap::from([
                ("A".to_owned(), "1".to_owned()),
                (RAW_VALUE_TOKEN.to_owned(), value.to_owned()),
            ]);
            assert_eq!(spec.env.as_map(), &expected, "{env}");
            let json = serde_json::to_vec(&spec).unwrap();
            assert_eq!(decode_spawn_spec(&json), Ok(spec), "{env}");
        }
    }

    #[test]
    fn a_struct_field_keyed_by_serde_json_raw_value_token_is_not_json_text() {
        let token = serde_json::to_string(RAW_VALUE_TOKEN).unwrap();
        let size = format!(r#"{{{token}:"{{\"cols\":1,\"rows\":1}}"}}"#);
        assert!(
            decode_spawn_spec(&spec_with("{}", &size)).is_err(),
            "{size}"
        );
    }
}
