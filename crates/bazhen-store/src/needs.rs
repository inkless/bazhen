//! Opening again a row of `needs_you` the human dismissed, an attention item or a notice. Only a
//! dismissal is undone: it answered nothing, where every other close reached the agent or was the
//! daemon's own finding that the request or the device is gone. Whoever was told of the dismissal
//! can be told of the undo in its write.

use bazhen_core::attention;
use bazhen_protocol::events::NoticeReopened;
use bazhen_protocol::ids::{AttentionId, DeviceId, NoticeId};
use bazhen_protocol::mail::{AttentionCloseReason, AttentionState};
use bazhen_protocol::notices::{NoticeCloseReason, NoticeReopener};
use bazhen_protocol::views::ReopenNeedResponse;
use rusqlite::OptionalExtension;
use serde::Serialize;

use crate::events::{AppendError, NewEvent, OnceError, Writer};
use crate::{Reads, Store, Viewer};

/// A request to open a row again, by its id as the request named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reopening {
    pub need: String,
    pub key: String,
    pub by: Viewer,
    /// Advisory, as a dismissal's: the device whose shell a socket call came from, as that shell's
    /// environment claimed. Recorded only from the Unix socket, and only for a device this daemon
    /// paired.
    pub from_device: Option<DeviceId>,
}

#[derive(Serialize)]
struct Kept<'a> {
    need: &'a str,
    reopen: bool,
    by: &'a str,
}

impl Reopening {
    /// The text a repeat of this request must match.
    ///
    /// # Errors
    ///
    /// `serde_json`'s, which a struct of strings never meets.
    pub fn request_text(&self) -> serde_json::Result<String> {
        serde_json::to_string(&Kept {
            need: &self.need,
            reopen: true,
            by: self.by.as_str(),
        })
    }
}

/// Why a row wasn't opened again.
#[derive(Debug, thiserror::Error)]
pub enum ReopenError {
    /// No item or notice has that id.
    #[error("no attention item or notice {0}")]
    NotFound(String),
    /// It is open, or closed some way other than by the human's dismissal.
    #[error("{0} wasn't dismissed, so it can't be opened again")]
    NotDismissed(String),
    /// A notice about a device revoked since it was dismissed: there's nothing left to see to.
    #[error("notice {0}'s device has been revoked, so it can't be opened again")]
    DeviceRevoked(String),
    /// A paired device asked about a notice, which only the owner dismisses.
    #[error("notice {0} can't be opened again by this device")]
    ByDevice(String),
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for ReopenError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

/// Whether an attention item closed for `reason` opens again.
pub(crate) fn attention_reopens(reason: Option<AttentionCloseReason>) -> bool {
    attention::reopen(AttentionState::Closed, reason).is_ok()
}

/// Whether a notice in `state`, closed for `reason`, could open again, its device aside.
pub(crate) fn notice_reopens(state: &str, reason: Option<&str>) -> bool {
    state == "closed" && reason == Some(NoticeCloseReason::Dismissed.as_str())
}

/// Whether the device a notice names has been revoked, as SQL over the notice's row `n`: its
/// notice then never opens again. A revocation closes only the notices still open.
pub(crate) const DEVICE_REVOKED: &str = "EXISTS (SELECT 1 FROM devices d
       WHERE d.id = n.device_id AND d.revoked_at IS NOT NULL)";

impl Store {
    /// Opens again the item or notice the request names, if the human dismissed it, or answers
    /// what its key was first answered. A notice is the owner's: a paired device opens none,
    /// as it dismisses none. `reopened` runs in the write that opens an item again, given the item
    /// and the event that recorded it, and answers the ids of the events it appended; a notice or
    /// a repeat of a request doesn't run it.
    ///
    /// # Errors
    ///
    /// [`ReopenError`], `reopened`'s among them; nothing is recorded then.
    pub fn reopen_need(
        &mut self,
        reopening: &Reopening,
        reopened: impl FnOnce(&Writer<'_>, &AttentionId, u64) -> rusqlite::Result<Vec<u64>>,
    ) -> Result<ReopenNeedResponse, ReopenError> {
        self.once(&reopening.key, &reopening.request_text()?, |w| {
            let event = if let Some(item) = AttentionId::parse(&reopening.need) {
                let event = reopen_item(w, &item)?;
                let mut event_ids = vec![event];
                event_ids.extend(reopened(w, &item, event)?);
                return Ok(ReopenNeedResponse { event_ids });
            } else if let Some(notice) = NoticeId::parse(&reopening.need) {
                reopen_notice(w, &notice, &reopening.by, reopening.from_device.as_ref())?
            } else {
                return Err(ReopenError::NotFound(reopening.need.clone()));
            };
            Ok(ReopenNeedResponse {
                event_ids: vec![event],
            })
        })
    }
}

fn reopen_item(w: &Writer<'_>, item: &AttentionId) -> Result<u64, ReopenError> {
    let found: Option<(String, Option<String>)> = w
        .connection()
        .query_row(
            "SELECT state, close_reason FROM attention_items WHERE id = ?",
            [item.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (state, reason) = found.ok_or_else(|| ReopenError::NotFound(item.to_string()))?;
    let state: AttentionState = word(state)?;
    let reason: Option<AttentionCloseReason> = reason.map(word).transpose()?;
    if attention::reopen(state, reason).is_err() {
        return Err(ReopenError::NotDismissed(item.to_string()));
    }
    Ok(w.reopen_attention(item, "user")?)
}

/// A column's word as the enum it names.
fn word<T: serde::de::DeserializeOwned>(text: String) -> serde_json::Result<T> {
    serde_json::from_value(serde_json::Value::String(text))
}

fn reopen_notice(
    w: &Writer<'_>,
    notice: &NoticeId,
    by: &Viewer,
    from_device: Option<&DeviceId>,
) -> Result<u64, ReopenError> {
    let closed: Option<(String, Option<String>, bool)> = w
        .connection()
        .query_row(
            &format!("SELECT state, close_reason, {DEVICE_REVOKED} FROM notices n WHERE id = ?"),
            [notice.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (state, reason, revoked) =
        closed.ok_or_else(|| ReopenError::NotFound(notice.to_string()))?;
    if !notice_reopens(&state, reason.as_deref()) {
        return Err(ReopenError::NotDismissed(notice.to_string()));
    }
    if revoked {
        return Err(ReopenError::DeviceRevoked(notice.to_string()));
    }
    let by_whom = match by {
        Viewer::OwnerSocket => NoticeReopener::OwnerSocket,
        Viewer::OwnerLoopback => NoticeReopener::OwnerLoopback,
        Viewer::Device(_) => return Err(ReopenError::ByDevice(notice.to_string())),
    };
    let from_device = match (by, from_device) {
        (Viewer::OwnerSocket, Some(device))
            if Reads(w.connection()).paired_ever(device.as_str())? =>
        {
            Some(device.clone())
        }
        _ => None,
    };
    Ok(w.append(&NewEvent::NoticeReopened {
        notice: notice.clone(),
        payload: NoticeReopened {
            by: by_whom,
            from_device,
        },
    })?)
}

#[cfg(test)]
mod tests;
