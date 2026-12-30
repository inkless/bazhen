//! The port a daemon serves on where none is named, on 6226 itself: another is kept only by a first
//! start that finds it in use. `.config/nextest.toml` runs these one at a time.

use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;

use bazhen_daemon::testing::Browser;
use bazhen_protocol::daemon::ApplyConfigResponse;
use bazhen_protocol::notices::{PairRequest, PairingCodeResponse, PassResponse};
use bazhen_testkit::port;
use serde::Serialize;

use crate::support::{Daemon, Ran, Reply, Res, wait_until};

const USUAL: u16 = 6226;

fn hold(port: u16) -> Res<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("holding {port}: {e}").into())
}

fn kept(daemon: &Daemon) -> PathBuf {
    daemon.home.join("state/port")
}

fn stop(daemon: &Daemon) -> Res<()> {
    let stopped = daemon.bazhen(&["stop"])?;
    if stopped.code == Some(0) {
        Ok(())
    } else {
        Err(format!("{stopped:?}").into())
    }
}

/// Whether `ran` is a start that refused as `port` was in use, whatever more it said.
fn refused(ran: &Ran, port: u16) -> bool {
    ran.code == Some(1) && port::taken(&ran.out(), port)
}

/// The status of an act, over HTTP, that names `host` as where it goes and `origin` as its page's.
fn acting(daemon: &Daemon, host: &str, origin: &str) -> Res<u16> {
    let headers = [("host", host), ("origin", origin)];
    let reply = daemon.browser("POST", "/v1/pass/challenge", &headers, None::<&()>)?;
    Ok(reply.status)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_first_start_that_finds_the_usual_port_in_use_serves_on_another_port_that_every_later_start_keeps()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let held = hold(USUAL).unwrap();
    let first = daemon.cli_start_unnamed().unwrap();
    assert_eq!(first.code, Some(0), "{first:?}");
    let url = daemon.url();
    let at = url.rsplit_once(':').unwrap().1.to_owned();
    assert_ne!(at, USUAL.to_string());
    let says = format!(
        "bazhen is running at {url}\nport {USUAL} is in use by something else, so Bazhen took {at}, \
         and keeps it for every later start\n"
    );
    assert_eq!(first.stdout, says);
    assert_eq!(
        std::fs::read_to_string(kept(&daemon)).unwrap(),
        format!("{at}\n")
    );

    // Its own address is the one it took: a page at its other name may act there, and no page of
    // another port or host.
    let own = format!("127.0.0.1:{at}");
    let acts = |host: &str, origin: &str| acting(&daemon, host, origin).unwrap();
    let admitted = acts(&own, &format!("http://localhost:{at}"));
    assert!(!matches!(admitted, 403 | 421), "{admitted}");
    assert_eq!(acts(&own, &format!("http://localhost:{USUAL}")), 403);
    assert_eq!(acts("evil.example", &url), 421);
    daemon.pair_browser("Laptop", &url).unwrap();

    let status = daemon.bazhen(&["status"]).unwrap();
    assert!(
        status.stdout.contains(&format!("\npage: {url}\n")),
        "{status:?}"
    );
    let applied = daemon
        .call("POST", "/v1/config/apply", None::<&()>)
        .unwrap();
    let applied: ApplyConfigResponse = applied.json().unwrap();
    assert_eq!(applied.after_restart, [""; 0]);
    let again = daemon.cli_start_unnamed().unwrap();
    assert_eq!(
        again.stdout,
        format!("bazhen is already running at {url}\n")
    );

    stop(&daemon).unwrap();
    let second = daemon.cli_start_unnamed().unwrap();
    assert_eq!(second.stdout, format!("bazhen is running at {url}\n"));
    stop(&daemon).unwrap();
    drop(held);
    let third = daemon.cli_start_unnamed().unwrap();
    assert_eq!(third.stdout, format!("bazhen is running at {url}\n"));
    let devices = daemon.bazhen(&["devices"]).unwrap();
    assert!(devices.stdout.contains("Laptop"), "{devices:?}");

    stop(&daemon).unwrap();
    let _held = hold(at.parse().unwrap()).unwrap();
    let kept_in_use = daemon.cli_start_unnamed().unwrap();
    assert!(
        refused(&kept_in_use, at.parse().unwrap()),
        "{kept_in_use:?}"
    );
    let file = kept(&daemon).display().to_string();
    assert!(kept_in_use.out().contains(&file), "{kept_in_use:?}");
    assert_eq!(
        std::fs::read_to_string(kept(&daemon)).unwrap(),
        format!("{at}\n")
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_bazhen_that_served_on_the_usual_port_refuses_while_it_is_in_use_and_is_back_there_once_it_is_free()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let first = daemon.cli_start_unnamed().unwrap();
    let running = "bazhen is running at http://127.0.0.1:6226\n";
    assert_eq!(first.stdout, running);
    daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    stop(&daemon).unwrap();

    let held = hold(USUAL).unwrap();
    let in_use = daemon.cli_start_unnamed().unwrap();
    assert!(refused(&in_use, USUAL), "{in_use:?}");
    let way_out = "set daemon.port in config.toml";
    assert!(in_use.out().contains(way_out), "{in_use:?}");
    assert!(!kept(&daemon).exists());
    drop(held);
    let back = daemon.cli_start_unnamed().unwrap();
    assert_eq!(back.stdout, running);
    let devices = daemon.bazhen(&["devices"]).unwrap();
    assert!(devices.stdout.contains("Laptop"), "{devices:?}");
}

/// `POST path` with a proof of `browser`'s key, from its page at `origin`, whatever port the daemon
/// serves on: as through a forward from that address.
fn proving(
    daemon: &Daemon,
    browser: &Browser,
    origin: &str,
    path: &str,
    body: Option<&impl Serialize>,
) -> Res<Reply> {
    let from = [
        ("host", origin.trim_start_matches("http://")),
        ("origin", origin),
    ];
    let asked = daemon.browser("POST", "/v1/pass/challenge", &from, None::<&()>)?;
    let nonce = asked.header("dpop-nonce").ok_or("no nonce was given")?;
    let proof = browser.proof(&format!("{origin}{path}"), nonce)?;
    let headers = [from[0], from[1], ("dpop", proof.as_str())];
    daemon.browser("POST", path, &headers, body)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_bazhen_that_kept_no_port_moves_to_the_usual_one_with_its_shells_and_pairings_by_a_forward() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::by_cli("").unwrap();
    let first = daemon.cli_start(&[]).unwrap();
    assert_eq!(first.code, Some(0), "{first:?}");
    let before = daemon.url();
    let shell = daemon.open_shell(serde_json::json!({})).unwrap();
    let browser = Browser::try_new().unwrap();
    let code: PairingCodeResponse = daemon
        .call("POST", "/v1/pairing/codes", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let asks = PairRequest {
        code: code.code,
        name: Some("Phone".to_owned()),
    };
    let paired = proving(&daemon, &browser, &before, "/v1/pairing", Some(&asks)).unwrap();
    assert_eq!(paired.status, 200, "{}", paired.text());
    stop(&daemon).unwrap();
    assert!(!kept(&daemon).exists());

    let moved = daemon.cli_start_unnamed().unwrap();
    let running = format!("bazhen is running at http://127.0.0.1:{USUAL}\n");
    assert_eq!(moved.stdout, running);
    assert!(!kept(&daemon).exists());

    daemon
        .type_on_holder(&shell, "echo went-on-$((40 + 2))\r")
        .unwrap();
    wait_until("the shell to answer", || {
        Ok(daemon.screen(&shell)?.contains("went-on-42"))
    })
    .unwrap();

    // The forward's own port stays, so the page's address does, and its pairing with it. At the new
    // address it has none.
    let pass = |origin: &str| proving(&daemon, &browser, origin, "/v1/pass", None::<&()>).unwrap();
    let given = pass(&before);
    assert_eq!(given.status, 200, "{}", given.text());
    let bearer = format!("Bearer {}", given.json::<PassResponse>().unwrap().pass);
    let host = before.trim_start_matches("http://");
    let shown = [
        ("host", host),
        ("origin", &before),
        ("authorization", &bearer),
    ];
    let state = daemon
        .browser("GET", "/v1/state", &shown, None::<&()>)
        .unwrap();
    assert_eq!(state.status, 200, "{}", state.text());
    let at_new = pass(&daemon.url());
    assert_eq!(at_new.status, 401, "{}", at_new.text());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_first_start_on_a_named_port_in_use_refuses_and_makes_no_database() {
    bazhen_test_signal::require_sandbox().unwrap();
    let _held = hold(USUAL).unwrap();
    let by_variable = Daemon::by_cli("").unwrap();
    let mut by_file = Daemon::by_cli("[daemon]\nport = 6226\n").unwrap();
    let starts = [
        by_variable.cli_start_on(USUAL).unwrap(),
        by_file.cli_start_unnamed().unwrap(),
    ];
    for (start, daemon) in starts.iter().zip([&by_variable, &by_file]) {
        assert!(refused(start, USUAL), "{start:?}");
        assert!(!kept(daemon).exists());
        assert!(!daemon.home.join("data/bazhen.db").exists());
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_start_on_a_data_folder_in_use_speaks_of_the_folder_and_not_of_the_port_in_use_with_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut first = Daemon::by_cli("").unwrap();
    let mut second = Daemon::by_cli("").unwrap();
    second.link_data_of(&first).unwrap();
    let started = first.cli_start_unnamed().unwrap();
    assert_eq!(started.code, Some(0), "{started:?}");
    let start = second.cli_start_unnamed().unwrap();
    assert_eq!(start.code, Some(1), "{start:?}");
    let says = "another Bazhen uses the data folder ";
    assert!(start.stderr.contains(says), "{start:?}");
    assert!(!port::taken(&start.out(), USUAL), "{start:?}");
    assert!(!kept(&second).exists());
}
