//! Pairing a browser: the code the CLI prints for it, the devices it lists, and whom a daemon
//! serves before they pair.

use bazhen_protocol::notices::{DevicesResponse, PairRequest, PairResponse};

use crate::support::{Cursor, Daemon, Refused, Res, Upgrade, wait_until};

const EXTERNAL: &str = "https://bazhen.example.com";

/// A request a proxy forwarded from another machine on the network.
const FROM_ELSEWHERE: (&str, &str) = ("x-forwarded-for", "192.168.1.30, 127.0.0.1");

/// A terminal no daemon has.
const NO_TERMINAL: &str = "/v1/terminals/term_0190a0b0c0d07e0f8a9b0c1d2e3f4a5b/stream";

/// The code `bazhen devices pair` printed, without its dash.
fn printed_code(daemon: &Daemon) -> Res<String> {
    let printed = daemon.bazhen(&["devices", "pair"])?;
    let code = printed
        .stdout
        .split("pairing code: ")
        .nth(1)
        .and_then(|rest| rest.get(..9))
        .filter(|_| printed.code == Some(0) && printed.stdout.contains("works once, until"))
        .ok_or_else(|| format!("no code printed: {printed:?}"))?;
    Ok(code.replace('-', ""))
}

/// A browser on the daemon's own origin trading `code` for a device named Phone.
fn trade(daemon: &Daemon, code: &str) -> Res<(u16, Option<PairResponse>)> {
    let request = PairRequest {
        code: code.to_owned(),
        name: Some("Phone".to_owned()),
    };
    let url = daemon.url();
    let reply = daemon.browser("POST", "/v1/pairing", &[("Origin", &url)], Some(&request))?;
    let paired = (reply.status == 200).then(|| reply.json()).transpose()?;
    Ok((reply.status, paired))
}

/// The line `bazhen devices` prints for `device`, if it lists it.
fn listed(daemon: &Daemon, device: &str) -> Res<Option<String>> {
    let printed = daemon.bazhen(&["devices"])?;
    Ok(printed
        .stdout
        .lines()
        .find(|line| line.starts_with(device))
        .map(str::to_owned))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn trades_a_printed_code_once_for_a_device_the_cli_lists_as_new_until_dismissed_and_revokes() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let code = printed_code(&daemon).unwrap();
    let (status, paired) = trade(&daemon, &code).unwrap();
    let device = paired.unwrap().device_id.to_string();
    let traded_again = trade(&daemon, &code).unwrap().0;
    let before = listed(&daemon, &device).unwrap().unwrap_or_default();
    let dismissed = daemon.bazhen(&["devices", "dismiss", &device]).unwrap();
    let dismissed_again = daemon.bazhen(&["devices", "dismiss", &device]).unwrap();
    let after = listed(&daemon, &device).unwrap().unwrap_or_default();
    let revoked = daemon.bazhen(&["devices", "revoke", &device]).unwrap();
    assert_eq!((status, traded_again), (200, 401));
    assert!(
        before.starts_with(&format!("{device}  Phone")) && before.contains("(new:"),
        "{before}"
    );
    assert_eq!((dismissed.code, dismissed_again.code), (Some(0), Some(1)));
    assert!(
        after.starts_with(&format!("{device}  Phone")) && !after.contains("(new:"),
        "{after}"
    );
    assert_eq!(revoked.code, Some(0), "{revoked:?}");
    assert_eq!(listed(&daemon, &device).unwrap(), None);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_pairing_code_to_a_caller_that_says_it_is_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let asked = daemon
        .bazhen_with(&["devices", "pair"], &[("BAZHEN_AGENT_ID", "agent_x")])
        .unwrap();
    assert_eq!(asked.code, Some(1), "{asked:?}");
    assert!(
        format!("{}{}", asked.stdout, asked.stderr).contains("can't pair"),
        "{asked:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_an_unpaired_browser_on_loopback_by_default_refusing_other_hosts_origins_and_paths() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let state = daemon
        .browser("GET", "/v1/state", &[], None::<&()>)
        .unwrap();
    let cursor = Cursor::of(&state.json().unwrap());
    let stream = |upgrade| daemon.events(&cursor, upgrade).unwrap().map(drop);
    let launch = daemon
        .browser(
            "POST",
            "/v1/agents",
            &[("Origin", "http://evil.example")],
            Some(&serde_json::json!({})),
        )
        .unwrap();
    let doctor = daemon.bazhen(&["doctor"]).unwrap().stdout;
    assert_eq!(state.status, 200);
    assert_eq!(
        [
            stream(Upgrade::default()),
            stream(Upgrade {
                host: Some("evil.example"),
                ..Upgrade::default()
            }),
            stream(Upgrade {
                origin: Some("http://evil.example"),
                ..Upgrade::default()
            }),
            stream(Upgrade {
                path: Some("/v1/eventz"),
                ..Upgrade::default()
            }),
        ],
        [
            Ok(()),
            Err(Refused(421)),
            Err(Refused(403)),
            Err(Refused(404))
        ]
    );
    assert_eq!(launch.status, 403);
    assert!(
        doctor.contains("pairing: not required on loopback (web.pairing = \"auto\"")
            && doctor.contains("other user of this machine who can reach the daemon's port"),
        "{doctor}"
    );
    assert!(
        daemon.log().contains("pairing not required on loopback"),
        "{}",
        daemon.log()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_a_request_a_proxy_forwarded_from_another_machine_to_pair_even_with_a_loopback_device() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let cookie = daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    let status = |headers: &[(&str, &str)]| {
        daemon
            .browser("GET", "/v1/state", headers, None::<&()>)
            .unwrap()
            .status
    };
    assert_eq!(
        [
            status(&[FROM_ELSEWHERE]),
            status(&[("x-forwarded-for", "127.0.0.1")]),
            status(&[FROM_ELSEWHERE, ("cookie", &cookie)]),
        ],
        [401, 200, 401]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_only_its_page_to_an_unpaired_browser_when_pairing_is_always_required_or_an_origin_is_external()
 {
    bazhen_test_signal::require_sandbox().unwrap();
    for env in [
        ("BAZHEN_PAIRING", "always"),
        ("BAZHEN_EXTERNAL_ORIGINS", EXTERNAL),
    ] {
        let daemon = Daemon::start_with(&[env]).unwrap();
        let get = |path, headers: &[(&str, &str)]| {
            daemon.browser("GET", path, headers, None::<&()>).unwrap()
        };
        let page = get("/", &[FROM_ELSEWHERE]);
        let doctor = daemon.bazhen(&["doctor"]).unwrap().stdout;
        assert_eq!(
            [
                get("/v1/health", &[]).status,
                get("/v1/state", &[]).status,
                page.status
            ],
            [401, 401, 404],
            "{env:?}"
        );
        assert!(
            page.text().contains("make build"),
            "{env:?}: {}",
            page.text()
        );
        assert!(
            doctor.contains("pairing: required on every origin"),
            "{env:?}: {doctor}"
        );
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_an_unpaired_browser_s_streams_before_it_looks_for_the_terminal() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start_with(&[("BAZHEN_PAIRING", "always")]).unwrap();
    let cursor = Cursor::of(&daemon.state().unwrap());
    let paired = daemon.pair_browser("Phone", &daemon.url()).unwrap();
    let open = |path, cookie| {
        let upgrade = Upgrade {
            path,
            cookie: Some(cookie),
            ..Upgrade::default()
        };
        daemon.events(&cursor, upgrade).unwrap().map(drop)
    };
    let unknown = "bazhen_device=unknown";
    assert_eq!(open(None, unknown), Err(Refused(401)));
    assert_eq!(open(Some(NO_TERMINAL), unknown), Err(Refused(401)));
    assert_ne!(open(Some(NO_TERMINAL), &paired), Err(Refused(401)));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_revoked_browser_s_open_stream_and_refuses_its_requests_but_no_other_browser_s() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start_with(&[("BAZHEN_PAIRING", "always")]).unwrap();
    let phone = daemon.pair_browser("Phone", &daemon.url()).unwrap();
    let laptop = daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    let cursor = Cursor::of(&daemon.state().unwrap());
    let stream = daemon
        .events(
            &cursor,
            Upgrade {
                cookie: Some(&phone),
                ..Upgrade::default()
            },
        )
        .unwrap()
        .unwrap();
    let devices: DevicesResponse = daemon
        .call("GET", "/v1/devices", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let id = devices
        .devices
        .iter()
        .find(|d| d.name == "Phone")
        .unwrap()
        .id
        .to_string();
    let revoked = daemon.bazhen(&["devices", "revoke", &id]).unwrap();
    assert_eq!(revoked.code, Some(0), "{revoked:?}");
    wait_until("the revoked browser's stream to end", || {
        Ok(stream.seen()?.ended)
    })
    .unwrap();
    let state = |cookie: &str| {
        daemon
            .browser("GET", "/v1/state", &[("cookie", cookie)], None::<&()>)
            .unwrap()
            .status
    };
    assert_eq!([state(&phone), state(&laptop)], [401, 200]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn opens_again_a_pairing_notice_the_owner_dismissed_for_the_owner_alone() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let url = daemon.url();
    let cookie = daemon.pair_browser("Laptop", &url)?;
    let notice = daemon.state()?.notices[0].id.to_string();
    let key = |key: &str| serde_json::json!({ "idempotencyKey": key });
    let dismissed = daemon.call(
        "POST",
        &format!("/v1/notices/{notice}/dismiss"),
        Some(&key("d")),
    )?;
    let path = format!("/v1/needs/{notice}/reopen");
    let by_browser = daemon.browser(
        "POST",
        &path,
        &[("cookie", &cookie), ("Origin", &url)],
        Some(&key("r1")),
    )?;
    let by_agent = daemon.call_with(
        "POST",
        &path,
        &[("bazhen-agent-id", "agent_x")],
        Some(&key("r2")),
    )?;
    let by_owner = daemon.call("POST", &path, Some(&key("r3")))?;
    let view: bazhen_protocol::views::ViewResponse = daemon
        .call("GET", "/v1/views/needs_you", None::<&()>)?
        .json()?;
    let ids = |list: &str| -> Vec<String> {
        view.body
            .lists()
            .get(list)
            .into_iter()
            .flatten()
            .filter_map(|row| row.get("id")?.as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(
        (
            dismissed.status,
            by_browser.status,
            by_agent.status,
            by_owner.status,
            ids("open"),
            ids("closed"),
        ),
        (200, 409, 403, 200, vec![notice], Vec::<String>::new()),
        "{} {} {}",
        by_browser.text(),
        by_agent.text(),
        by_owner.text()
    );
    Ok(())
}
