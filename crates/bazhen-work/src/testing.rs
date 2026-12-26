//! What the layer's tests build on: the daemon with two agents running, its store opened with the
//! layer, and the handles the layer's routes and hooks write and read through.

use bazhen_daemon::layer::{ActingCore, LayerEvent, LayerTx, WorkCore};
use bazhen_daemon::testing::{Daemon, pull};
use bazhen_protocol::ids::AgentId;
use bazhen_store::{AppendError, Segment};
use rusqlite::OptionalExtension as _;

/// The layer as the store opens it.
pub(crate) fn segment() -> Segment {
    let work = crate::layer();
    Segment {
        name: work.name,
        owns: work.owns,
        adopts: work.adopts,
        migrations: work.migrations,
        events: work.events,
        attention: work.attention,
    }
}

/// The daemon, its store opened with the layer, and its agents `to` and `peer` running.
pub(crate) fn daemon() -> Daemon {
    Daemon::try_layered(pull(), 100, &[crate::layer()]).unwrap()
}

/// The handle the layer's routes act through for `caller`, the human as `None`.
pub(crate) fn acting(daemon: &Daemon, caller: Option<&AgentId>) -> ActingCore {
    daemon.try_acting("work", caller.cloned()).unwrap()
}

/// The handle the layer writes through as the system.
pub(crate) fn system(daemon: &Daemon) -> WorkCore {
    daemon.try_system("work").unwrap()
}

/// What `job` answers, run on the daemon's store on its writer thread.
pub(crate) fn on_store<T: Send + 'static>(
    daemon: &Daemon,
    job: impl FnOnce(&mut bazhen_store::Store) -> T + Send + 'static,
) -> T {
    daemon.runtime.block_on(daemon.store().run(job)).unwrap()
}

/// The newest event's id.
pub(crate) fn latest_event(daemon: &Daemon) -> u64 {
    on_store(daemon, |store| store.reads().latest_event_id().unwrap())
}

/// Asserts that neither `{:?}` nor `{:#?}` of `value` shows `s3cret`, the secret each test puts in
/// what it hides, as text or as a derive would show its bytes, and that `{:?}` shows each of
/// `shows`, so a `Debug` that showed nothing fails too.
pub(crate) fn hides_the_secret(value: &impl std::fmt::Debug, shows: &[&str]) {
    let flat = format!("{value:?}");
    for text in [&flat, &format!("{value:#?}")] {
        let squashed: String = text.split_whitespace().collect();
        assert!(!squashed.contains("115,51,99,114,101,116"), "{text}");
        assert!(!text.contains("s3cret"), "{text}");
    }
    for part in shows {
        assert!(flat.contains(part), "{part} in {flat}");
    }
}

/// Ends `assignment` alone for `reason`, as only a daemon before this one did, or refuses one not
/// active.
pub(crate) fn end_assignment(
    tx: &LayerTx<'_>,
    assignment: &str,
    reason: &str,
) -> Result<u64, AppendError> {
    let refuse = |reason| AppendError::Refused {
        event: "assignment.ended",
        reason,
    };
    let state = tx
        .query_row(
            "SELECT state FROM assignments WHERE id = ?",
            [assignment],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .ok_or_else(|| refuse(format!("no assignment {assignment}")))?;
    if state != "active" {
        return Err(refuse(format!(
            "assignment cannot handle {reason} while {state}"
        )));
    }
    let payload = serde_json::json!({ "reason": reason });
    let event = tx
        .append(&LayerEvent {
            kind: "assignment.ended",
            entity_id: assignment.to_owned(),
            payload: payload.as_object().unwrap().clone(),
        })?
        .id;
    tx.execute(
        "UPDATE assignments SET state = 'ended', end_reason = ?, updated_event_id = ?
         WHERE id = ?",
        (reason, i64::try_from(event).unwrap(), assignment),
    )?;
    Ok(event)
}
