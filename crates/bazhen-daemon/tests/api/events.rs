//! The event stream as the CLI reads it over the socket, with tasks the human makes as its events.

use bazhen_protocol::events::{EventFrame, ResetReason};
use bazhen_protocol::tasks::{CreateTaskRequest, CreateTaskResponse};

use crate::support::{Cursor, Daemon, Refused, Res, Upgrade};

fn create(daemon: &Daemon, key: &str) -> Res<CreateTaskResponse> {
    let request = CreateTaskRequest {
        idempotency_key: key.to_owned(),
        title: format!("task {key}"),
        brief: "the brief".to_owned(),
        parent_task_id: None,
        assign: None,
    };
    daemon.call("POST", "/v1/tasks", Some(&request))?.json()
}

/// The ids from just after `after` up to `last`.
fn after(after: u64, last: u64) -> Vec<u64> {
    (after + 1..=last).collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn sends_every_event_after_the_snapshot_in_order_and_none_for_a_retried_create() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let before = daemon.state().unwrap();
    let stream = daemon.socket_events(&Cursor::of(&before)).unwrap();
    let created = create(&daemon, "streamed").unwrap();
    let retried = create(&daemon, "streamed").unwrap();
    create(&daemon, "streamed after").unwrap();
    daemon.caught_up(&stream).unwrap();
    let seen = stream.seen().unwrap();
    let task = |title: &str| {
        serde_json::json!({
            "title": title,
            "ownerAgentId": null,
            "parentTaskId": null,
            "delegatedFrom": null,
        })
    };
    assert_eq!(retried, created);
    assert!(
        created.event_ids.iter().all(|id| seen.ids().contains(id)),
        "{:?} not all in {:?}",
        created.event_ids,
        seen.ids()
    );
    assert_eq!(seen.ids(), after(before.event_id, seen.last()));
    assert_eq!(
        seen.payloads("task.created"),
        [task("task streamed"), task("task streamed after")]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn resumes_a_client_that_reconnects_with_exactly_the_events_after_its_cursor() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    for key in ["resumed 1", "resumed 2", "resumed 3"] {
        create(&daemon, key).unwrap();
    }
    let epoch = daemon.state().unwrap().epoch;
    let all = daemon.socket_events(&Cursor::at(&epoch, 0)).unwrap();
    daemon.caught_up(&all).unwrap();
    let last = all.seen().unwrap().last();
    let cut = last / 2;
    let resumed = daemon.socket_events(&Cursor::at(&epoch, cut)).unwrap();
    daemon.caught_up(&resumed).unwrap();
    assert_eq!(all.seen().unwrap().ids(), after(0, last));
    assert_eq!(resumed.seen().unwrap().ids(), after(cut, last));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_client_whose_cursor_this_store_never_issued_to_start_again_and_ends_its_stream() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let now = daemon.state().unwrap();
    for cursor in [
        Cursor::at(&"0".repeat(32), 0),
        Cursor::at(&now.epoch, now.event_id + 1000),
    ] {
        let stream = daemon.socket_events(&cursor).unwrap();
        let seen = stream.ended().unwrap();
        assert_eq!(
            seen.frames,
            [EventFrame::Reset {
                reason: ResetReason::Foreign
            }],
            "{cursor:?}"
        );
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_stream_from_another_origin_and_one_on_a_path_it_doesnt_serve() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let cursor = Cursor::of(&daemon.state().unwrap());
    // The Host and Origin guard answers before pairing would, so no browser need pair.
    let foreign = daemon.events(
        &cursor,
        Upgrade {
            origin: Some("http://evil.example"),
            ..Upgrade::default()
        },
    );
    let misnamed = daemon.socket_upgrade(
        &cursor,
        Upgrade {
            path: Some("/v1/eventz"),
            ..Upgrade::default()
        },
    );
    assert_eq!(
        [foreign.unwrap().err(), misnamed.unwrap().err()],
        [Some(Refused(403)), Some(Refused(404))]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn loses_nothing_a_client_saw_across_a_kill_and_resumes_it_where_it_stopped() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    create(&daemon, "before the crash").unwrap();
    let before = daemon.state().unwrap();
    let stream = daemon.socket_events(&Cursor::at(&before.epoch, 0)).unwrap();
    daemon.caught_up(&stream).unwrap();
    let saw = stream.seen().unwrap();
    let stopped = saw.last();
    let saw = saw.ids();
    daemon.crash().unwrap();
    stream.ended().unwrap();
    daemon.restart().unwrap();
    create(&daemon, "after the restart").unwrap();
    let after_restart = daemon.state().unwrap();
    let resumed = daemon
        .socket_events(&Cursor::at(&before.epoch, stopped))
        .unwrap();
    let full = daemon.socket_events(&Cursor::at(&before.epoch, 0)).unwrap();
    daemon.caught_up(&resumed).unwrap();
    daemon.caught_up(&full).unwrap();
    let (resumed, full) = (resumed.seen().unwrap(), full.seen().unwrap());
    assert_eq!(after_restart.epoch, before.epoch);
    assert_eq!(full.ids().get(..saw.len()), Some(saw.as_slice()));
    assert!(resumed.last() > stopped);
    assert_eq!(resumed.ids(), after(stopped, resumed.last()));
}
