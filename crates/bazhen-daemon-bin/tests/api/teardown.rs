//! The end of a run that leaves its daemon and its terminals running, as the browser suite's
//! does: the daemon is stopped over its socket, and every terminal by its holder's protocol.

use std::thread;
use std::time::{Duration, Instant};

use bazhen_testkit::holders::{close_holder, holder_sockets};

use crate::support::{BOUND, Daemon};

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stops_the_daemon_and_closes_every_terminal_it_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::start().unwrap();
    for key in ["teardown-a", "teardown-b"] {
        let body = serde_json::json!({ "idempotencyKey": key });
        let opened = daemon.call("POST", "/v1/shells", Some(&body)).unwrap();
        assert_eq!(opened.status, 200, "{}", opened.text());
    }
    let begun = Instant::now();
    while holder_sockets(&daemon.home).len() < 2 && begun.elapsed() < BOUND {
        thread::sleep(Duration::from_millis(50));
    }
    let sockets = holder_sockets(&daemon.home);
    assert_eq!(sockets.len(), 2, "{sockets:?}");

    bazhen_testkit::daemon::teardown(&[&daemon.home]).unwrap();

    assert_eq!(daemon.ended().unwrap(), Some(0), "{}", daemon.log());
    for socket in sockets {
        assert!(
            !close_holder(&socket).unwrap(),
            "{} still answers",
            socket.display()
        );
    }
}
