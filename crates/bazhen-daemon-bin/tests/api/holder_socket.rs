//! A holder socket this user may no longer connect to.

use std::thread;
use std::time::Duration;

use bazhen_protocol::agents::AgentState;
use bazhen_protocol::daemon::{ErrorCode, HealthResponse, RuntimeReportState};
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::stream::{AttachmentMode, StreamErrorCode, StreamServerFrame};
use serde_json::json;

use crate::support::{Daemon, Reply, Res, terminal, wait_until};

/// Past the daemon's server watch tick, and several of its holder process polls.
const WATCHED: Duration = Duration::from_secs(6);

/// Long enough for a screen read to be refused first, well short of how long it asks again.
const BRIEFLY: Duration = Duration::from_secs(1);

fn refusal(reply: &Reply) -> Res<(u16, ErrorCode)> {
    Ok((reply.status, reply.error()?.error))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_an_agent_closing_while_its_holder_cant_be_reached_and_closes_it_once_it_can() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let launched = daemon.launch_agent("unreachable").unwrap();
    let agent = launched.agent_id.to_string();
    let terminal = terminal(&launched).unwrap();
    daemon.agent_running(&agent).unwrap();
    let command = |name: &str, body: serde_json::Value| {
        let mut request =
            json!({ "idempotencyKey": format!("unreachable-{name}"), "generation": 0 });
        if let (Some(request), serde_json::Value::Object(body)) = (request.as_object_mut(), body) {
            request.extend(body);
        }
        daemon.call(
            "POST",
            &format!("/v1/agents/{agent}/{name}"),
            Some(&request),
        )
    };
    let seen = {
        let _blocked = daemon.block_holder(&terminal).unwrap();
        let signalled = command("signal", json!({ "signal": "SIGTERM" })).unwrap();
        let screen = daemon
            .call(
                "GET",
                &format!("/v1/terminals/{terminal}/screen"),
                None::<&()>,
            )
            .unwrap();
        let closed = command("close", json!({})).unwrap();
        thread::sleep(WATCHED);
        let health: HealthResponse = daemon
            .call("GET", "/v1/health", None::<&()>)
            .unwrap()
            .json()
            .unwrap();
        (
            [&signalled, &screen, &closed].map(|r| refusal(r).unwrap()),
            daemon.shown_agent(&agent).unwrap().state,
            health
                .runtimes
                .into_iter()
                .find(|r| r.kind == "holder")
                .map(|r| r.state),
        )
    };
    let unavailable = (503, ErrorCode::Unavailable);
    assert_eq!(
        seen,
        (
            [unavailable; 3],
            AgentState::Closing,
            Some(RuntimeReportState::Unreachable)
        )
    );
    let closed = command("close", json!({})).unwrap();
    assert_eq!(
        (closed.status, daemon.shown_agent(&agent).unwrap().state),
        (200, AgentState::Closed)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_a_view_it_already_has_refuses_a_new_one_and_serves_new_ones_once_reachable() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let watched = daemon.open_shell(json!({})).unwrap();
    let unwatched = daemon.open_shell(json!({})).unwrap();
    for shell in [&watched, &unwatched] {
        wait_until("the shell running", || {
            Ok(daemon.shell_of(shell)?.map(|s| s.state) == Some(TerminalState::Running))
        })
        .unwrap();
    }
    let view = daemon.view(&watched, AttachmentMode::Interactive).unwrap();
    view.drive().unwrap();
    let refused = {
        let _blocked = [
            daemon.block_holder(&watched).unwrap(),
            daemon.block_holder(&unwatched).unwrap(),
        ];
        // The shell echoes what is typed, so only the shell having run it shows 42.
        view.type_text("echo held-$((6 * 7))\r").unwrap();
        view.wait_for("the command's output", |seen| {
            seen.text().contains("held-42")
        })
        .unwrap();
        let fresh = daemon.view(&unwatched, AttachmentMode::Observe).unwrap();
        fresh.ended().unwrap().frames
    };
    assert!(
        matches!(
            refused.as_slice(),
            [StreamServerFrame::Error { code: StreamErrorCode::Unavailable, message }] if message.contains("can't be reached")
        ),
        "a new view refused while the holder can't be reached: {refused:?}"
    );
    let after = daemon.view(&unwatched, AttachmentMode::Observe).unwrap();
    after.attached().unwrap();
    after.close();
    view.close();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_screen_once_its_holder_is_reachable_again_and_fails_while_it_stays_unreachable() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let shell = daemon.open_shell(json!({})).unwrap();
    wait_until("the shell running", || {
        Ok(daemon.shell_of(&shell)?.map(|s| s.state) == Some(TerminalState::Running))
    })
    .unwrap();
    let blocked = daemon.block_holder(&shell).unwrap();
    let stuck = daemon.screen(&shell).map_err(|e| e.to_string());
    let again = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(BRIEFLY);
            drop(blocked);
        });
        daemon.screen(&shell).map_err(|e| e.to_string())
    });
    assert!(
        stuck
            .as_ref()
            .is_err_and(|e| e.contains("answered 503") && e.contains("can't be reached"))
            && again.is_ok(),
        "the last answer while its holder stays unreachable, then its screen: {stuck:?}, {again:?}"
    );
}
