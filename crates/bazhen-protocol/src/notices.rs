//! Notices for the human that no agent raised, and the devices paired to the daemon.

use serde::{Deserialize, Serialize};

use crate::ids::{DeviceId, HostId, NoticeId};

/// RFC 4648 base32: what a pairing code is drawn from.
pub const PAIRING_ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
pub const PAIRING_CODE_LENGTH: usize = 10;

/// The most code points a code has as typed, with the spaces and dashes a person adds, as zod's
/// `.max(32)` counts them.
pub const PAIRING_CODE_TYPED_MAX: usize = 32;

/// The most characters a device's name holds, as zod's `.max` counts them: code points.
pub const DEVICE_NAME_MAX: usize = 64;

/// The kinds of notice a daemon opened of the programs a person confirmed, before plugins took their
/// place: a store may hold them.
pub const PROGRAM_CONFIRMED: &str = "program_confirmed";
pub const PROGRAM_STOPPED: &str = "program_stopped";
/// Of those programs too; and what is asked for the human by itself, the automatic approver, kept
/// failing.
pub const PROGRAM_FAILED: &str = "program_failed";
/// A paired device changed who is asked.
pub const ASKED_CHANGED: &str = "asked_changed";
/// A paired device confirmed a plugin, or stopped one; and one that was confirmed doesn't run any
/// more, or fails at what it is for.
pub const PLUGIN_CONFIRMED: &str = "plugin_confirmed";
pub const PLUGIN_STOPPED: &str = "plugin_stopped";
pub const PLUGIN_FAILED: &str = "plugin_failed";

/// Why a notice closed: the human put it away, or, in events from when a pairing opened one, the
/// device it was about was revoked.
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

/// Who opened a dismissed notice again: the owner, on the Unix socket, or, in older events, from a
/// loopback browser that hadn't paired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum NoticeReopener {
    OwnerSocket,
    OwnerLoopback,
}

/// Who closed a notice: the owner on the Unix socket, a paired device, or, in older events, the
/// owner from a loopback browser that hadn't paired, or the revocation of the device it was about.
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

/// The device a notice was about, in events from when a pairing opened one.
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

/// `POST /v1/pairing`: a browser has a key of its own paired, by a code and a proof that it holds the
/// key. The code is as typed: case, spaces and dashes don't matter.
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

/// `POST /v1/pairing`: the device just paired, under the key that signed the request's proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PairResponse", rename_all = "camelCase")]
pub struct PairResponse {
    pub device_id: DeviceId,
    pub name: String,
}

/// `POST /v1/pass/challenge`: what a proof is made for. The nonce it must name is in the answer's
/// `DPoP-Nonce` header (RFC 9449 §8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ChallengeResponse", rename_all = "camelCase")]
pub struct ChallengeResponse {
    /// Which daemon asks, so that a browser that knows several at one address uses the right key.
    pub daemon_id: HostId,
}

/// `POST /v1/pass`, `POST /v1/pass/desktop`, and each frame `GET /v1/pass/computer` sends: what lets a device's requests in for a while.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PassResponse", rename_all = "camelCase")]
pub struct PassResponse {
    pub pass: String,
    pub expires_in_ms: u32,
}

/// Whoever reads a pass may use it, so none is shown.
impl std::fmt::Debug for PassResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassResponse")
            .field("expires_in_ms", &self.expires_in_ms)
            .finish_non_exhaustive()
    }
}

/// `POST /v1/files/*`: what opens that one file by a link, for a minute, as its query's `ticket`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "FileTicketResponse", rename_all = "camelCase")]
pub struct FileTicketResponse {
    pub ticket: String,
}

/// Whoever reads a ticket may use it, so none is shown.
impl std::fmt::Debug for FileTicketResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTicketResponse").finish_non_exhaustive()
    }
}

/// `POST /v1/pairing/codes`: a fresh code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PairingCodeResponse", rename_all = "camelCase")]
pub struct PairingCodeResponse {
    #[cfg_attr(feature = "schema", schemars(length(min = PAIRING_CODE_LENGTH, max = PAIRING_CODE_LENGTH)))]
    pub code: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub expires_at: String,
    pub origins: Vec<String>,
}

/// What a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    /// A browser, paired with a code.
    Browser,
    /// The desktop app on another computer, which the person's own ssh lets in.
    Computer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "Device", rename_all = "camelCase")]
pub struct Device {
    pub id: DeviceId,
    pub kind: DeviceKind,
    pub name: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub paired_at: String,
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Timestamp"))]
    pub last_seen_at: String,
    /// When it lapses unless it is used before then; null for one that never does, a computer.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<crate::schema::Timestamp>")
    )]
    pub expires_at: Option<String>,
    /// The origin it paired from; null for a computer, and for one from before the daemon kept that.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub origin: Option<String>,
}

/// `GET /v1/devices`: every device not revoked, expired ones too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "DevicesResponse", rename_all = "camelCase")]
pub struct DevicesResponse {
    pub devices: Vec<Device>,
    /// The one of them that asks; null for the owner on the socket.
    #[cfg_attr(
        feature = "schema",
        schemars(with = "crate::schema::Required<DeviceId>")
    )]
    pub this_device: Option<DeviceId>,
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
    ChallengeResponse,
    PassResponse,
    FileTicketResponse,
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
    fn a_pass_and_a_ticket_show_nothing_of_what_they_let_in_by() {
        let pass = PassResponse {
            pass: "s3cret".to_owned(),
            expires_in_ms: 600_000,
        };
        let ticket = FileTicketResponse {
            ticket: "s3cret".to_owned(),
        };
        assert_eq!(
            [format!("{pass:?}"), format!("{ticket:?}")],
            [
                "PassResponse { expires_in_ms: 600000, .. }",
                "FileTicketResponse { .. }"
            ]
        );
    }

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
