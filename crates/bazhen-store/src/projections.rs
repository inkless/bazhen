//! The read models each event changes, applied inside the transaction that records it. A type
//! gets its projection here in the change that first appends it.

use bazhen_protocol::events::{EnvironmentHarnessVersion, NoticeClosed};
use bazhen_protocol::ids::{EnvironmentId, Id, NoticeId};
use rusqlite::{OptionalExtension, Transaction};

use crate::events::{AppendError, NewEvent, int};
use crate::{attachments, needs, terminals};

/// The event being applied: its id, when it was recorded, and the host that recorded it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct At<'a> {
    pub(crate) id: u64,
    pub(crate) ts: &'a str,
    pub(crate) host: &'a str,
}

pub(crate) fn project(
    tx: &Transaction<'_>,
    at: &At<'_>,
    event: &NewEvent,
) -> Result<(), AppendError> {
    let id = at.id;
    match event {
        // The devices table carries the token's hash, which no event may, so the store writes it
        // beside these events rather than from them.
        NewEvent::DevicePaired { .. } | NewEvent::DeviceRevoked { .. } => {}
        NewEvent::NoticeOpened { notice, payload } => {
            let device = payload.device.as_ref();
            tx.execute(
                "INSERT INTO notices (id, kind, state, summary, device_id, device_name,
                   device_origin, device_address, created_event_id, updated_event_id)
                 VALUES (?, ?, 'open', ?, ?, ?, ?, ?, ?, ?)",
                (
                    notice.as_str(),
                    &payload.kind,
                    &payload.summary,
                    device.map(|d| d.id.as_str()),
                    device.map(|d| d.name.as_str()),
                    device.map(|d| d.origin.as_str()),
                    device.and_then(|d| d.address.as_deref()),
                    int(id)?,
                    int(id)?,
                ),
            )?;
        }
        NewEvent::NoticeClosed { notice, payload } => {
            notice_closed(tx, id, event, notice, payload)?;
        }
        NewEvent::NoticeReopened { notice, .. } => notice_reopened(tx, id, event, notice)?,
        NewEvent::EnvironmentRegistered {
            environment,
            payload,
        } => {
            tx.execute(
                "INSERT INTO environments (id, kind, created_event_id) VALUES (?, ?, ?)",
                (environment.as_str(), payload.kind.as_str(), int(id)?),
            )?;
        }
        NewEvent::HarnessVersion {
            environment,
            payload,
        } => harness_version(tx, id, environment, payload)?,
        NewEvent::Terminal {
            terminal, change, ..
        } => terminals::project(tx, at, terminal, change)?,
        NewEvent::AttachmentStarted {
            attachment,
            payload,
        } => attachments::started(tx, id, attachment, payload)?,
        NewEvent::AttachmentEnded { attachment, .. } => attachments::ended(tx, id, attachment)?,
        NewEvent::Agent { agent, change, .. } => {
            crate::agent_events::project(tx, at, agent, change)?;
        }
        NewEvent::Mail {
            message, change, ..
        } => crate::mail_events::project_mail(tx, at, message.as_str(), change)?,
        NewEvent::MessageObserved {
            observed, payload, ..
        } => crate::mail_events::project_observed(tx, at, observed.as_str(), payload)?,
        NewEvent::Attention {
            attention, change, ..
        } => crate::mail_events::project_attention(tx, at, attention.as_str(), change)?,
        NewEvent::LeaseGranted { terminal, payload } => {
            attachments::granted(tx, id, terminal, payload)?;
        }
    }
    Ok(())
}

/// The version a harness's server answered on in `environment`, the last one recorded there.
fn harness_version(
    tx: &Transaction<'_>,
    id: u64,
    environment: &EnvironmentId,
    payload: &EnvironmentHarnessVersion,
) -> Result<(), AppendError> {
    tx.execute(
        "INSERT INTO harness_versions (environment_id, harness, version, updated_event_id)
           VALUES (?, ?, ?, ?)
         ON CONFLICT (environment_id, harness)
           DO UPDATE SET version = excluded.version, updated_event_id = excluded.updated_event_id",
        (
            environment.as_str(),
            payload.harness.as_str(),
            &payload.version,
            int(id)?,
        ),
    )?;
    Ok(())
}

/// A notice opens again only from a dismissal, its device not revoked since, and forgets who
/// dismissed it.
fn notice_reopened(
    tx: &Transaction<'_>,
    id: u64,
    event: &NewEvent,
    notice: &NoticeId,
) -> Result<(), AppendError> {
    let closed: Option<(String, Option<String>, bool)> = tx
        .query_row(
            &format!(
                "SELECT state, close_reason, {} FROM notices n WHERE id = ?",
                needs::DEVICE_REVOKED
            ),
            [notice.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let refuse = |reason: String| AppendError::Refused {
        event: event.name(),
        reason,
    };
    let (state, reason, revoked) =
        closed.ok_or_else(|| refuse(format!("no notice {}", notice.as_str())))?;
    if !needs::notice_reopens(&state, reason.as_deref()) {
        return Err(refuse(format!(
            "the notice is {state}, as {}",
            reason.as_deref().unwrap_or("nothing")
        )));
    }
    if revoked {
        return Err(refuse("its device has been revoked".to_owned()));
    }
    tx.execute(
        "UPDATE notices SET state = 'open', close_reason = NULL, closed_by = NULL,
           closed_from_device = NULL, updated_event_id = ? WHERE id = ?",
        (int(id)?, notice.as_str()),
    )?;
    Ok(())
}

/// A notice closes once: a dismissal after a revocation, or the reverse, is refused.
fn notice_closed(
    tx: &Transaction<'_>,
    id: u64,
    event: &NewEvent,
    notice: &NoticeId,
    payload: &NoticeClosed,
) -> Result<(), AppendError> {
    let state: Option<String> = tx
        .query_row(
            "SELECT state FROM notices WHERE id = ?",
            [notice.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    match state.as_deref() {
        Some("open") => {}
        Some(state) => {
            return Err(AppendError::Refused {
                event: event.name(),
                reason: format!("the notice is {state}"),
            });
        }
        None => {
            return Err(AppendError::Refused {
                event: event.name(),
                reason: format!("no notice {}", notice.as_str()),
            });
        }
    }
    tx.execute(
        "UPDATE notices SET state = 'closed', close_reason = ?, closed_by = ?,
           closed_from_device = ?, updated_event_id = ? WHERE id = ?",
        (
            payload.reason.as_str(),
            payload.by.as_str(),
            payload.from_device.as_ref().map(Id::as_str),
            int(id)?,
            notice.as_str(),
        ),
    )?;
    Ok(())
}
