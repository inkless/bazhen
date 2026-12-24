//! Notices for the human that no agent raised, and the devices paired to the daemon.

use serde::{Deserialize, Serialize};

use crate::ids::{DeviceId, NoticeId};

/// RFC 4648 base32: what a pairing code is drawn from.
pub const PAIRING_ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
pub const PAIRING_CODE_LENGTH: usize = 8;

/// The most code points a code has as typed, with the spaces and dashes a person adds, as zod's
/// `.max(32)` counts them.
pub const PAIRING_CODE_TYPED_MAX: usize = 32;

/// The most characters a device's name holds, as zod's `.max` counts them: code points.
pub const DEVICE_NAME_MAX: usize = 64;

/// The kinds of notice a daemon opens: a device paired; a paired device confirmed a program or
/// stopped one, or did either to the list of who is asked; and a program the daemon runs by itself
/// kept failing.
pub const DEVICE_PAIRED: &str = "device_paired";
pub const PROGRAM_CONFIRMED: &str = "program_confirmed";
pub const PROGRAM_STOPPED: &str = "program_stopped";
pub const PROGRAM_FAILED: &str = "program_failed";
pub const ASKED_CHANGED: &str = "asked_changed";

/// Whether a paired device may dismiss a notice of `kind`: what was done to a program or the list
/// stays listed once its notice is gone, and a failure is news only once, where a pairing's notice
/// is what shows a stolen code's.
#[must_use]
pub fn device_dismisses(kind: &str) -> bool {
    [
        PROGRAM_CONFIRMED,
        PROGRAM_STOPPED,
        PROGRAM_FAILED,
        ASKED_CHANGED,
    ]
    .contains(&kind)
}

/// Why a notice closed: the human put it away, or the device it is about was revoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum NoticeCloseReason {
    Dismissed,
    Revoked,
}

impl NoticeCloseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dismissed => "dismissed",
            Self::Revoked => "revoked",
        }
    }
}

/// Who opened a dismissed notice again: the owner, on the Unix socket or from a loopback browser
/// where no device must pair, as the owner alone dismisses one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum NoticeReopener {
    OwnerSocket,
    OwnerLoopback,
}

/// Who closed a notice: the owner on the Unix socket, the owner from a loopback browser where no
/// device must pair, a paired device, or the device's revocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum NoticeCloser {
    OwnerSocket,
    OwnerLoopback,
    PairedDevice,
    Revoke,
}

impl NoticeCloser {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OwnerSocket => "owner-socket",
            Self::OwnerLoopback => "owner-loopback",
            Self::PairedDevice => "paired-device",
            Self::Revoke => "revoke",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum NoticeState {
    Open,
    Closed,
}

/// The device a notice is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "NoticeDevice")]
pub struct NoticeDevice {
    pub id: DeviceId,
    pub name: String,
    pub origin: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ClosedFrom")]
pub struct ClosedFrom {
    pub id: DeviceId,
    pub name: String,
}

/// A notice. `kind`, `close_reason` and `actions` are strings, not enums: a value a later daemon
/// adds must not fail an older client's whole snapshot.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Notice", rename_all = "camelCase")]
pub struct Notice {
    pub id: NoticeId,
    pub kind: String,
    pub state: NoticeState,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub close_reason: Option<String>,
    pub summary: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub opened_at: String,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<NoticeDevice>")
    )]
    pub device: Option<NoticeDevice>,
    pub actions: Vec<String>,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub closed_by: Option<String>,
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<ClosedFrom>")
    )]
    pub closed_from: Option<ClosedFrom>,
}

/// A summary may quote what raised the notice: it shows only how long it is.
impl std::fmt::Debug for Notice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notice")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .field("close_reason", &self.close_reason)
            .field("summary", &self.summary.len())
            .field("opened_at", &self.opened_at)
            .field("device", &self.device)
            .field("actions", &self.actions)
            .field("closed_by", &self.closed_by)
            .field("closed_from", &self.closed_from)
            .finish()
    }
}

/// `POST /v1/notices/:id/dismiss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DismissNoticeRequest", rename_all = "camelCase")]
pub struct DismissNoticeRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DismissNoticeResponse", rename_all = "camelCase")]
pub struct DismissNoticeResponse {
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::schema::EventId>"))]
    pub event_ids: Vec<u64>,
}

/// `POST /v1/pairing`: a browser trades a code for a device cookie. The code is as typed: case,
/// spaces and dashes don't matter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PairRequest")]
pub struct PairRequest {
    #[cfg_attr(feature = "schema", schemars(length(max = PAIRING_CODE_TYPED_MAX)))]
    pub code: String,
    #[serde(
        default,
        deserialize_with = "crate::nullable::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "String", length(max = DEVICE_NAME_MAX)))]
    pub name: Option<String>,
}

/// The token itself travels only in the `Set-Cookie` header of this response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PairResponse", rename_all = "camelCase")]
pub struct PairResponse {
    pub device_id: DeviceId,
    pub name: String,
}

/// `POST /v1/pairing/codes`: a fresh code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PairingCodeResponse", rename_all = "camelCase")]
pub struct PairingCodeResponse {
    #[cfg_attr(feature = "schema", schemars(length(min = 8, max = 8)))]
    pub code: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub expires_at: String,
    pub origins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Device", rename_all = "camelCase")]
pub struct Device {
    pub id: DeviceId,
    pub name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub paired_at: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub last_seen_at: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub expires_at: String,
}

/// `GET /v1/devices`: every device not revoked, expired ones too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DevicesResponse")]
pub struct DevicesResponse {
    pub devices: Vec<Device>,
}

/// `POST /v1/devices/:id/revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "RevokeDeviceResponse")]
pub struct RevokeDeviceResponse {}

crate::object::objects!(
    NoticeDevice,
    ClosedFrom,
    Notice,
    DismissNoticeRequest,
    DismissNoticeResponse,
    PairRequest,
    PairResponse,
    PairingCodeResponse,
    Device,
    DevicesResponse,
    RevokeDeviceResponse,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_notice_shows_how_long_its_summary_is_but_never_the_summary() {
        let value: Notice = serde_json::from_str(
            r#"{
                "id": "ntc_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d",
                "kind": "device_paired",
                "state": "open",
                "closeReason": null,
                "summary": "export TOKEN=s3cret",
                "openedAt": "2026-11-16T12:00:00.000Z",
                "device": null,
                "actions": ["dismiss"],
                "closedBy": null,
                "closedFrom": null
            }"#,
        )
        .unwrap();
        hides_the_secret(&value, &["summary: 19", "device_paired"]);
    }
}
