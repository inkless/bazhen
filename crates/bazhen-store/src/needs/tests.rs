use bazhen_protocol::events::{NoticeOpened, NoticeReopened};
use bazhen_protocol::ids::{AgentId, AttentionId, DeviceId, NoticeId};
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::{ApprovalDecision, AttentionClosedReason};
use bazhen_protocol::notices::NoticeReopener;

use super::{ReopenError, Reopening};
use crate::attention::raised;
use crate::events::{AppendError, NewEvent, Writer};
use crate::testing::TempDir;
use crate::{Dismissal, NewDevice, OnceError, Store, Viewer};

const AGENT: &str = "agent_01900000000070008000000000000001";
const ENV: &str = "env_01900000000070008000000000000009";

/// Tells no one that an item opened again.
const UNTOLD: fn(&Writer<'_>, &AttentionId, u64) -> rusqlite::Result<Vec<u64>> =
    |_, _, _| Ok(Vec::new());

fn store(dir: &TempDir) -> Store {
    let store = Store::open(&dir.db("needs.db")).unwrap();
    store
        .db
        .execute_batch(&format!(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-12-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
             INSERT INTO environments (id, kind, created_event_id) VALUES ('{ENV}', 'local', 1);
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
               created_event_id, updated_event_id)
               VALUES ('{AGENT}', '{ENV}', 'claude-code', 'p', '/w', 'running', 1, 1);"
        ))
        .unwrap();
    store
}

fn open(store: &mut Store, kind: AttentionKind) -> AttentionId {
    let agent = AgentId::parse(AGENT).unwrap();
    store
        .write(|w| w.open_attention(raised(&agent, kind, "s", None)))
        .unwrap()
        .0
}

fn close(store: &mut Store, item: &AttentionId, reason: AttentionClosedReason) {
    store
        .write(|w| w.close_attention(item, reason, "user"))
        .unwrap();
}

/// The item's state, close reason and the event it was last changed by.
fn item_row(store: &Store, item: &AttentionId) -> (String, Option<String>, i64) {
    store
        .db
        .query_row(
            "SELECT state, close_reason, updated_event_id FROM attention_items WHERE id = ?",
            [item.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

/// The notice's state, close reason, closer and the device it was closed from.
fn notice_row(store: &Store, notice: &str) -> [Option<String>; 4] {
    store
        .db
        .query_row(
            "SELECT state, close_reason, closed_by, closed_from_device FROM notices WHERE id = ?",
            [notice],
            |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]),
        )
        .unwrap()
}

fn paired(store: &mut Store) -> (DeviceId, String) {
    let device = store
        .pair_device(&NewDevice {
            name: "Phone".to_owned(),
            token_hash: "a".repeat(64),
            secure: true,
            origin: "http://127.0.0.1:7900".to_owned(),
            address: None,
            forwarded: false,
        })
        .unwrap()
        .device_id;
    let notice = store
        .db
        .query_row(
            "SELECT id FROM notices WHERE device_id = ?",
            [device.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    (device, notice)
}

fn reopening(key: &str, need: &str, by: Viewer) -> Reopening {
    Reopening {
        need: need.to_owned(),
        key: key.to_owned(),
        by,
        from_device: None,
    }
}

fn latest(store: &Store) -> u64 {
    store.reads().latest_event_id().unwrap()
}

#[test]
fn opens_again_an_item_the_human_dismissed_for_any_viewer_and_answers_a_repeat_as_the_first() {
    let dir = TempDir::new("reopen-item");
    let mut store = store(&dir);
    let item = open(&mut store, AttentionKind::Escalation);
    close(&mut store, &item, AttentionClosedReason::Dismissed);
    let device = Viewer::Device(DeviceId::mint(1, [7; 16]));
    let first = store
        .reopen_need(&reopening("k", item.as_str(), device.clone()), UNTOLD)
        .unwrap();
    let event = latest(&store);
    assert_eq!(first.event_ids, [event]);
    assert_eq!(
        item_row(&store, &item),
        ("open".to_owned(), None, i64::try_from(event).unwrap())
    );
    let again = store.reopen_need(&reopening("k", item.as_str(), device), UNTOLD);
    assert_eq!(again.unwrap(), first);
    let other = store.reopen_need(&reopening("k", item.as_str(), Viewer::OwnerSocket), UNTOLD);
    assert!(
        matches!(other, Err(ReopenError::Once(OnceError::Conflict(_)))),
        "{other:?}"
    );
    assert_eq!(latest(&store), event);
    close(&mut store, &item, AttentionClosedReason::Dismissed);
    assert_eq!(item_row(&store, &item).0, "closed");
}

#[test]
fn refuses_to_open_again_an_item_open_or_closed_any_way_but_dismissed() {
    let dir = TempDir::new("reopen-refused");
    let mut store = store(&dir);
    let open_now = open(&mut store, AttentionKind::Escalation);
    let answered = open(&mut store, AttentionKind::Approval);
    store
        .write(|w| w.answer_attention(&answered, ApprovalDecision::Allow, None, "user", None))
        .unwrap();
    let mut items = vec![open_now, answered];
    for reason in [
        AttentionClosedReason::AnsweredInTui,
        AttentionClosedReason::TimedOut,
        AttentionClosedReason::Superseded,
        AttentionClosedReason::AgentClosed,
        AttentionClosedReason::Stale,
        AttentionClosedReason::Replied,
        AttentionClosedReason::Resent,
    ] {
        let item = open(&mut store, AttentionKind::Failed);
        close(&mut store, &item, reason);
        items.push(item);
    }
    let before = latest(&store);
    let rows: Vec<_> = items.iter().map(|item| item_row(&store, item)).collect();
    for (n, item) in items.iter().enumerate() {
        let refused = store.reopen_need(
            &reopening(&format!("k{n}"), item.as_str(), Viewer::OwnerSocket),
            UNTOLD,
        );
        assert!(
            matches!(&refused, Err(ReopenError::NotDismissed(id)) if id == item.as_str()),
            "{item}: {refused:?}"
        );
    }
    let unknown = AttentionId::mint(1, [7; 16]);
    for id in [unknown.as_str(), "attn_nope", "nope"] {
        let refused = store.reopen_need(&reopening(id, id, Viewer::OwnerSocket), UNTOLD);
        assert!(
            matches!(&refused, Err(ReopenError::NotFound(n)) if n == id),
            "{refused:?}"
        );
    }
    assert_eq!(latest(&store), before);
    let after: Vec<_> = items.iter().map(|item| item_row(&store, item)).collect();
    assert_eq!(after, rows);
}

#[test]
fn opens_again_a_notice_the_owner_dismissed_forgetting_who_did_and_refuses_a_paired_device() {
    let dir = TempDir::new("reopen-notice");
    let mut store = Store::open(&dir.db("needs.db")).unwrap();
    let (device, notice) = paired(&mut store);
    store
        .dismiss_notice(&Dismissal {
            notice: notice.clone(),
            key: "d".to_owned(),
            by: Viewer::OwnerSocket,
            from_device: Some(device.clone()),
        })
        .unwrap();
    assert_eq!(
        notice_row(&store, &notice),
        [
            Some("closed".to_owned()),
            Some("dismissed".to_owned()),
            Some("owner-socket".to_owned()),
            Some(device.to_string())
        ]
    );
    let dismissed = latest(&store);
    let by_device = store.reopen_need(&reopening("v", &notice, Viewer::Device(device)), UNTOLD);
    assert!(
        matches!(&by_device, Err(ReopenError::ByDevice(n)) if *n == notice),
        "{by_device:?}"
    );
    assert_eq!(latest(&store), dismissed);
    let reopened = store
        .reopen_need(&reopening("k", &notice, Viewer::OwnerLoopback), UNTOLD)
        .unwrap();
    assert_eq!(reopened.event_ids, [dismissed + 1]);
    assert_eq!(
        notice_row(&store, &notice),
        [Some("open".to_owned()), None, None, None]
    );
    let open_now = store.reopen_need(&reopening("k2", &notice, Viewer::OwnerLoopback), UNTOLD);
    assert!(
        matches!(&open_now, Err(ReopenError::NotDismissed(n)) if *n == notice),
        "{open_now:?}"
    );
}

#[test]
fn refuses_to_open_again_a_notice_its_device_s_revocation_closed_or_one_never_opened() {
    let dir = TempDir::new("reopen-revoked");
    let mut store = Store::open(&dir.db("needs.db")).unwrap();
    let (device, notice) = paired(&mut store);
    store.revoke_device(device.as_str()).unwrap();
    let revoked = latest(&store);
    let refused = store.reopen_need(&reopening("k", &notice, Viewer::OwnerSocket), UNTOLD);
    assert!(
        matches!(&refused, Err(ReopenError::NotDismissed(n)) if *n == notice),
        "{refused:?}"
    );
    let unknown = NoticeId::mint(1, [7; 16]);
    let never = store.reopen_need(
        &reopening("k2", unknown.as_str(), Viewer::OwnerSocket),
        UNTOLD,
    );
    assert!(
        matches!(&never, Err(ReopenError::NotFound(n)) if n == unknown.as_str()),
        "{never:?}"
    );
    assert_eq!(latest(&store), revoked);
    assert_eq!(notice_row(&store, &notice)[1].as_deref(), Some("revoked"));
}

#[test]
fn keeps_a_reopening_under_its_key_by_the_row_and_the_viewer() {
    let device = DeviceId::mint(1, [7; 16]);
    let need = "ntc_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    let texts = [Viewer::OwnerSocket, Viewer::Device(device.clone())]
        .map(|by| reopening("k", need, by).request_text().unwrap());
    assert_eq!(
        texts,
        [
            format!(r#"{{"need":"{need}","reopen":true,"by":"owner-socket"}}"#),
            format!(r#"{{"need":"{need}","reopen":true,"by":"{device}"}}"#),
        ]
    );
}

#[test]
fn records_who_opened_a_notice_again_and_from_which_device_s_shell_only_if_paired_here() {
    let dir = TempDir::new("reopen-by");
    let mut store = Store::open(&dir.db("needs.db")).unwrap();
    let (device, notice) = paired(&mut store);
    let stranger = DeviceId::mint(1, [9; 16]);
    let mut payloads = Vec::new();
    for (n, (by, from)) in [
        (Viewer::OwnerSocket, Some(device.clone())),
        (Viewer::OwnerSocket, Some(stranger)),
        (Viewer::OwnerLoopback, Some(device.clone())),
        (Viewer::OwnerSocket, None),
    ]
    .into_iter()
    .enumerate()
    {
        store
            .dismiss_notice(&Dismissal {
                notice: notice.clone(),
                key: format!("d{n}"),
                by: Viewer::OwnerSocket,
                from_device: None,
            })
            .unwrap();
        store
            .reopen_need(
                &Reopening {
                    from_device: from,
                    ..reopening(&format!("r{n}"), &notice, by)
                },
                UNTOLD,
            )
            .unwrap();
        let payload: String = store
            .db
            .query_row(
                "SELECT payload FROM events WHERE type = 'notice.reopened' ORDER BY id DESC",
                [],
                |row| row.get(0),
            )
            .unwrap();
        payloads.push(serde_json::from_str::<serde_json::Value>(&payload).unwrap());
    }
    assert_eq!(
        payloads,
        [
            serde_json::json!({"by": "owner-socket", "fromDevice": device.as_str()}),
            serde_json::json!({"by": "owner-socket"}),
            serde_json::json!({"by": "owner-loopback"}),
            serde_json::json!({"by": "owner-socket"}),
        ]
    );
}

/// Each event a reopening appends, refused by its projection where the store's own checks would
/// have stopped it first: what a log replayed must refuse too. A notice open, its device kept,
/// is refused for not being dismissed alone.
#[test]
fn its_projections_refuse_an_item_answered_and_a_notice_open_or_revoked_appended_past_the_store() {
    let dir = TempDir::new("reopen-projected");
    let mut store = store(&dir);
    let answered = open(&mut store, AttentionKind::Approval);
    store
        .write(|w| w.answer_attention(&answered, ApprovalDecision::Allow, None, "user", None))
        .unwrap();
    let (device, revoked) = paired(&mut store);
    store.revoke_device(device.as_str()).unwrap();
    let kept = store
        .pair_device(&NewDevice {
            name: "Tablet".to_owned(),
            token_hash: "b".repeat(64),
            secure: true,
            origin: "http://127.0.0.1:7900".to_owned(),
            address: None,
            forwarded: false,
        })
        .unwrap()
        .device_id;
    let open: String = store
        .db
        .query_row(
            "SELECT id FROM notices WHERE device_id = ?",
            [kept.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    let before = latest(&store);
    let item = store.write(|w| w.reopen_attention(&answered, "user"));
    let notices = [&revoked, &open].map(|notice| {
        store.write(|w| {
            w.append(&NewEvent::NoticeReopened {
                notice: NoticeId::parse(notice).unwrap(),
                payload: NoticeReopened {
                    by: NoticeReopener::OwnerSocket,
                    from_device: None,
                },
            })
        })
    });
    assert!(
        matches!(
            &item,
            Err(AppendError::Refused {
                event: "attention.reopened",
                ..
            })
        ),
        "{item:?}"
    );
    for notice in &notices {
        assert!(
            matches!(
                notice,
                Err(AppendError::Refused {
                    event: "notice.reopened",
                    ..
                })
            ),
            "{notice:?}"
        );
    }
    assert_eq!(latest(&store), before);
}

/// Revoking a device closes only its notices still open: one the owner dismissed before stays
/// dismissed, and opening it again would show a new device that is gone.
#[test]
fn refuses_to_open_again_a_dismissed_notice_whose_device_was_revoked_since() {
    let dir = TempDir::new("reopen-revoked-since");
    let mut store = Store::open(&dir.db("needs.db")).unwrap();
    let (device, notice) = paired(&mut store);
    store
        .dismiss_notice(&Dismissal {
            notice: notice.clone(),
            key: "d".to_owned(),
            by: Viewer::OwnerSocket,
            from_device: None,
        })
        .unwrap();
    store.revoke_device(device.as_str()).unwrap();
    let before = latest(&store);
    let refused = store.reopen_need(&reopening("k", &notice, Viewer::OwnerSocket), UNTOLD);
    let appended = store.write(|w| {
        w.append(&NewEvent::NoticeReopened {
            notice: NoticeId::parse(&notice).unwrap(),
            payload: NoticeReopened {
                by: NoticeReopener::OwnerSocket,
                from_device: None,
            },
        })
    });
    assert!(
        matches!(&refused, Err(ReopenError::DeviceRevoked(n)) if *n == notice),
        "{refused:?}"
    );
    assert!(
        matches!(
            &appended,
            Err(AppendError::Refused {
                event: "notice.reopened",
                ..
            })
        ),
        "{appended:?}"
    );
    assert_eq!(
        (latest(&store), notice_row(&store, &notice)[1].as_deref()),
        (before, Some("dismissed"))
    );
}

/// A notice no device raised names none, so no revocation can stand in its way.
#[test]
fn opens_again_a_dismissed_notice_that_names_no_device() {
    let dir = TempDir::new("reopen-deviceless");
    let mut store = Store::open(&dir.db("needs.db")).unwrap();
    let notice = NoticeId::mint(1, [9; 16]);
    store
        .write(|w| {
            w.append(&NewEvent::NoticeOpened {
                notice: notice.clone(),
                payload: NoticeOpened {
                    kind: "update".to_owned(),
                    summary: "s".to_owned(),
                    device: None,
                },
            })
        })
        .unwrap();
    store
        .dismiss_notice(&Dismissal {
            notice: notice.to_string(),
            key: "d".to_owned(),
            by: Viewer::OwnerSocket,
            from_device: None,
        })
        .unwrap();
    let reopened = store.reopen_need(
        &reopening("k", notice.as_str(), Viewer::OwnerSocket),
        UNTOLD,
    );
    assert!(reopened.is_ok(), "{reopened:?}");
    assert_eq!(
        notice_row(&store, notice.as_str())[0].as_deref(),
        Some("open")
    );
}
