//! A terminal's stream: what views of it are shown and may type, and how the daemon ends them.

use std::time::Duration;

use bazhen_protocol::events::EventFrame;
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::stream::{AttachmentMode, EndedReason, StreamServerFrame};

use crate::support::{
    Cursor, Daemon, EventStream, Opening, Refused, Res, Size, Upgrade, View, wait_until,
    wait_within,
};

use AttachmentMode::{Interactive, Observe};

/// A program that says it is ready, then echoes the one line typed to it.
const READS_A_LINE: [&str; 3] = [
    "sh",
    "-c",
    "echo program-ready; read line; echo \"got $line\"; exec sleep 600",
];

/// Output fast enough to back up a stalled view: a large screen of distinct lines, which a runtime
/// that redraws a busy screen rather than stream every line still sends a lot of.
const FLOOD: [&str; 3] = ["sh", "-c", "while :; do seq -f '%0990g' 1 100000; done"];
const BIG: Size = Size {
    cols: 1000,
    rows: 500,
};

/// `MAX_CONNECTIONS` in bazhen-holder's server.rs: how many connections a holder serves at once.
const HOLDER_MAX_CONNECTIONS: usize = 16;

/// More output than a stalled view's kernel buffers can hold, many times over: one not evicted by
/// the time another view has had this much never will be.
const PAST_ANY_BUFFER: usize = 256 * 1024 * 1024;

/// Longer than a debug build of the daemon takes to send another view `PAST_ANY_BUFFER`.
const EVICTED_WITHIN: Duration = Duration::from_secs(60);

/// A view of `terminal` once the daemon has attached it.
fn opened(daemon: &Daemon, terminal: &str, mode: AttachmentMode, size: Size) -> Res<View> {
    let view = daemon
        .view_with(
            terminal,
            mode,
            Opening {
                size,
                ..Opening::default()
            },
        )?
        .map_err(|Refused(status)| format!("the view was refused {status}"))?;
    view.attached()?;
    Ok(view)
}

/// The daemon's event stream, from the next event on.
fn events_from_now(daemon: &Daemon) -> Res<EventStream> {
    let stream = daemon.events(&Cursor::of(&daemon.state()?), Upgrade::default())?;
    stream.map_err(|Refused(status)| format!("the events were refused {status}").into())
}

/// Whether `events` has the daemon's word that it ended the attachment `id` for `reason`.
fn ended_for(events: &EventStream, id: &str, reason: &str) -> Res<bool> {
    Ok(events.seen()?.frames.iter().any(|f| match f {
        EventFrame::Event { event } => {
            event.kind == "attachment.ended"
                && event.entity_id == id
                && event
                    .payload
                    .get("reason")
                    .and_then(serde_json::Value::as_str)
                    == Some(reason)
        }
        EventFrame::Reset { .. } => false,
    }))
}

/// Waits until the daemon has published that it ended `stalled` for falling behind. Output on
/// `live` doesn't prove that by any fixed amount, since how far a stalled view falls behind for it
/// depends on how much of its backlog the kernel holds; it only bounds the wait.
fn evicted(events: &EventStream, stalled: &View, live: &View) -> Res<()> {
    let id = stalled.attachment_id()?;
    wait_within(
        "the daemon to publish the stalled view's eviction",
        EVICTED_WITHIN,
        || Ok(ended_for(events, &id, "evicted_slow")? || live.received() > PAST_ANY_BUFFER),
    )?;
    if !ended_for(events, &id, "evicted_slow")? {
        return Err(format!(
            "no eviction published, though another view received {} bytes",
            live.received()
        )
        .into());
    }
    Ok(())
}

/// What `count` reads once it has read the same for 3 s: longer than the daemon keeps the client
/// of a terminal no view shows (2 s), so none is parked and any closing has closed.
#[cfg(target_os = "linux")]
fn steady(count: impl Fn() -> usize) -> Res<usize> {
    let mut reads = Vec::new();
    wait_until("a steady count", || {
        reads.push(count());
        Ok(reads.len() > 30 && reads.iter().rev().take(31).all(|r| Some(r) == reads.last()))
    })?;
    reads.last().copied().ok_or_else(|| "no count".into())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_a_view_the_program_and_types_what_its_driver_types_but_not_what_an_observer_types() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let (_, terminal) = daemon.program(&READS_A_LINE).unwrap();
    let driver = daemon.view(&terminal, Interactive).unwrap();
    driver
        .wait_for("the program", |seen| seen.text().contains("program-ready"))
        .unwrap();
    let late = daemon.view(&terminal, Observe).unwrap();
    let snapshot = late
        .wait_for("the late view's snapshot", |seen| seen.snapshot().is_some())
        .unwrap();
    late.type_text("observer-typed-this\r").unwrap();
    late.wait_for("input dropped", |seen| {
        seen.frames.contains(&StreamServerFrame::InputDropped)
    })
    .unwrap();
    driver.drive().unwrap();
    driver.type_text("from the browser\r").unwrap();
    wait_until("the program's answer", || {
        Ok(daemon.screen(&terminal)?.contains("got from the browser"))
    })
    .unwrap();
    assert!(
        String::from_utf8_lossy(snapshot.snapshot().unwrap_or_default()).contains("program-ready"),
        "a view that joins later is shown the screen as it already is"
    );
    assert!(
        !daemon
            .screen(&terminal)
            .unwrap()
            .contains("observer-typed-this")
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delivers_a_line_typed_just_before_its_view_closes() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.shell_program(&READS_A_LINE).unwrap();
    wait_until("the program", || {
        Ok(daemon.screen(&terminal)?.contains("program-ready"))
    })
    .unwrap();
    let view = daemon.view(&terminal, Interactive).unwrap();
    view.drive().unwrap();
    view.type_text("last words\r").unwrap();
    view.close();
    view.ended().unwrap();
    wait_until("the line typed", || {
        Ok(daemon.screen(&terminal)?.contains("got last words"))
    })
    .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn carries_the_program_s_switches_of_screen_in_a_view_s_bytes() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon
        .shell_program(&[
            "sh",
            "-c",
            "read go; printf '\\033[?1049hfull screen'; read go; printf '\\033[?1049lback'; sleep 600",
        ])
        .unwrap();
    let view = opened(&daemon, &terminal, Interactive, Size::default()).unwrap();
    view.drive().unwrap();
    // Each switch comes only once the view is attached, so it is in the view's bytes, not its
    // snapshot.
    view.type_text("\r").unwrap();
    view.wait_for("the full screen", |seen| {
        seen.text().contains("full screen")
    })
    .unwrap();
    view.type_text("\r").unwrap();
    let seen = view
        .wait_for("the way back", |seen| seen.text().contains("back"))
        .unwrap();
    let text = seen.text();
    let after = seen.snapshot_end.unwrap_or_default();
    let entered = text.find("\x1b[?1049hfull screen");
    let left = text.find("\x1b[?1049lback");
    assert!(
        entered.is_some_and(|at| at >= after) && left > entered,
        "{text:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_view_whose_socket_stops_reading_and_keeps_serving_the_others() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.shell_program(&FLOOD).unwrap();
    let stalled = opened(&daemon, &terminal, Observe, BIG).unwrap();
    let live = opened(&daemon, &terminal, Interactive, BIG).unwrap();
    let events = events_from_now(&daemon).unwrap();
    stalled.stall();
    evicted(&events, &stalled, &live).unwrap();
    let served = live.received();
    wait_until("output for the live view after the eviction", || {
        Ok(live.received() > served)
    })
    .unwrap();
    drop(live);
    stalled.resume();
    let seen = stalled.ended().unwrap();
    assert_eq!(
        seen.frames.last(),
        Some(&StreamServerFrame::Ended {
            reason: EndedReason::EvictedSlow
        })
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_view_as_disconnected_when_its_holder_drops_the_daemon_s_stream_and_serves_the_next() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.shell_program(&["sleep", "600"]).unwrap();
    let lost = opened(&daemon, &terminal, Observe, Size::default()).unwrap();
    let id = lost.attachment_id().unwrap();
    let events = events_from_now(&daemon).unwrap();
    daemon
        .crowd_holder(&terminal, || lost.has_ended(), 2 * HOLDER_MAX_CONNECTIONS)
        .unwrap();
    wait_until("the daemon to publish the view's end", || {
        ended_for(&events, &id, "disconnected")
    })
    .unwrap();
    let next = opened(&daemon, &terminal, Observe, Size::default()).unwrap();
    next.wait_for("the next view's snapshot", |seen| seen.snapshot().is_some())
        .unwrap();
    assert_eq!(
        lost.seen().unwrap().frames.last(),
        Some(&StreamServerFrame::Ended {
            reason: EndedReason::Disconnected
        })
    );
    assert_eq!(
        daemon.shell_of(&terminal).unwrap().map(|s| s.state),
        Some(TerminalState::Running)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_view_of_a_terminal_whose_holder_is_gone_saying_so() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.shell_program(&["sleep", "600"]).unwrap();
    daemon.end_terminal(&terminal).unwrap();
    let view = daemon.view(&terminal, Observe).unwrap();
    let seen = view.ended().unwrap();
    assert!(
        matches!(
            seen.frames.last(),
            Some(StreamServerFrame::Error { message })
                if message.contains(&format!("terminal {terminal}: gone"))
        ),
        "{:?}",
        seen.frames
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_its_holder_no_connection_of_a_view_after_views_come_go_and_fall_behind() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let terminal = daemon.shell_program(&FLOOD).unwrap();
    drop(opened(&daemon, &terminal, Observe, Size::default()).unwrap());
    let sockets = daemon.holder_socket_count(&terminal).unwrap();
    let settled = steady(&sockets).unwrap();
    for _ in 0..20 {
        drop(opened(&daemon, &terminal, Observe, Size::default()).unwrap());
    }
    let stalled = opened(&daemon, &terminal, Interactive, BIG).unwrap();
    let events = events_from_now(&daemon).unwrap();
    stalled.stall();
    let live = opened(&daemon, &terminal, Observe, BIG).unwrap();
    evicted(&events, &stalled, &live).unwrap();
    drop(live);
    stalled.resume();
    stalled.ended().unwrap();
    wait_until("the holder's sockets to settle back", || {
        Ok(sockets() == settled)
    })
    .unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_view_from_another_host_or_origin_and_one_unpaired_where_pairing_is_always_required() {
    bazhen_test_signal::require_sandbox().unwrap();
    for (env, unpaired) in [
        (&[][..], None),
        (&[("BAZHEN_PAIRING", "always")][..], Some(401)),
    ] {
        let daemon = Daemon::start_with(env).unwrap();
        let terminal = daemon
            .shell_program(&["sh", "-c", "echo on-the-socket; exec sleep 600"])
            .unwrap();
        let socket = daemon.socket_view(&terminal, Interactive).unwrap();
        socket
            .wait_for("the program's output", |seen| {
                seen.attached() && seen.text().contains("on-the-socket")
            })
            .unwrap();
        let url = daemon.url();
        let refused = |opening| {
            daemon
                .view_with(&terminal, Interactive, opening)
                .unwrap()
                .err()
                .map(|Refused(status)| status)
        };
        assert_eq!(
            [
                refused(Opening {
                    host: Some("evil.example"),
                    origin: Some(&url),
                    ..Opening::default()
                }),
                refused(Opening {
                    origin: Some("http://evil.example"),
                    ..Opening::default()
                }),
                refused(Opening::default()),
            ],
            [Some(421), Some(403), unpaired],
            "{env:?}"
        );
    }
}
