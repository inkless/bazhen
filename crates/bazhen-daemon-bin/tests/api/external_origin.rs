//! An external origin the user configured, such as an HTTPS proxy a phone reaches the daemon
//! through.

use bazhen_daemon::testing::Browser;
use bazhen_protocol::notices::{PairRequest, PairingCodeResponse, PassResponse};

use crate::support::{Cursor, Daemon, Refused, Res, Upgrade};

const EXTERNAL: &str = "https://bazhen.example.com";

fn daemon() -> Res<Daemon> {
    Daemon::start_with(&[("BAZHEN_EXTERNAL_ORIGINS", EXTERNAL)])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn opens_a_stream_for_a_page_paired_on_it_under_its_name_and_refuses_near_misses() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = daemon().unwrap();
    let cursor = Cursor::of(&daemon.state().unwrap());
    let pass = daemon.pair_browser("Phone", EXTERNAL).unwrap();
    let outcomes: Vec<_> = [
        (EXTERNAL, "bazhen.example.com"),
        ("http://bazhen.example.com", "bazhen.example.com"),
        (EXTERNAL, "other.example.com"),
    ]
    .into_iter()
    .map(|(origin, host)| {
        let upgrade = Upgrade {
            origin: Some(origin),
            host: Some(host),
            pass: Some(&pass),
            ..Upgrade::default()
        };
        daemon.events(&cursor, upgrade).unwrap().map(drop)
    })
    .collect();
    assert_eq!(outcomes, [Ok(()), Err(Refused(403)), Err(Refused(421))]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_so_at_start_and_in_doctor_with_pairing_required() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = daemon().unwrap();
    let doctor = daemon.bazhen(&["doctor"]).unwrap();
    assert!(
        daemon.log().contains(&format!(
            "admitting external origins from BAZHEN_EXTERNAL_ORIGINS: {EXTERNAL}"
        )),
        "{}",
        daemon.log()
    );
    assert!(
        doctor.stdout.contains(&format!(
            "external origins: {EXTERNAL} (from BAZHEN_EXTERNAL_ORIGINS)"
        )) && doctor.stdout.contains("pairing: required on every origin"),
        "{doctor:?}"
    );
}

/// The `X-Forwarded-For` a proxy on this machine passes on for a phone at 192.168.1.30, to which it
/// adds the phone's address: from a phone that sent none, and from one that claimed to be this
/// machine.
const HONEST: &str = "192.168.1.30";
const FORGED: &str = "127.0.0.1, 192.168.1.30";

/// What a browser that sends `headers` is answered: reading the state, which it does with no
/// Origin, as from the daemon's own page, then acting and opening the event stream, from `origin`.
/// The action is a shell asked for with no body, refused 400 once past the gate.
fn answers(daemon: &Daemon, origin: &str, headers: &[(&str, &str)]) -> Res<[u16; 3]> {
    let cursor = Cursor::of(&daemon.state()?);
    let read = daemon.browser("GET", "/v1/state", headers, None::<&()>)?;
    let acting = [headers, &[("origin", origin)]].concat();
    let act = daemon.browser("POST", "/v1/shells", &acting, None::<&()>)?;
    let upgrade = Upgrade {
        headers: &acting,
        ..Upgrade::default()
    };
    let stream = match daemon.events(&cursor, upgrade)? {
        Ok(_) => 101,
        Err(Refused(status)) => status,
    };
    Ok([read.status, act.status, stream])
}

const SERVED: [u16; 3] = [200, 400, 101];
const UNPAIRED: [u16; 3] = [401; 3];

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_only_the_phone_paired_through_a_proxy_whatever_address_it_forges() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = daemon().unwrap();
    let host = ("host", "bazhen.example.com");
    let code: PairingCodeResponse = daemon
        .call("POST", "/v1/pairing/codes", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let asked = PairRequest {
        code: code.code,
        name: Some("Phone".to_owned()),
    };
    let browser = Browser::try_new().unwrap();
    let ask = |path, body: Option<&PairRequest>| {
        let proof = daemon.proof(&browser, EXTERNAL, path).unwrap();
        let from = ("x-forwarded-for", HONEST);
        let headers = [host, from, ("origin", EXTERNAL), ("dpop", &proof)];
        daemon.browser("POST", path, &headers, body).unwrap()
    };
    assert_eq!(ask("/v1/pairing", Some(&asked)).status, 200);
    let given: PassResponse = ask("/v1/pass", None).json().unwrap();
    let phone = format!("Bearer {}", given.pass);
    let laptop = daemon.pair_browser("Laptop", &daemon.url()).unwrap();
    for from in [HONEST, FORGED] {
        let with = |pass: &str| {
            let headers = [host, ("x-forwarded-for", from), ("authorization", pass)];
            answers(&daemon, EXTERNAL, &headers).unwrap()
        };
        assert_eq!(
            [with(&phone), with(""), with(&laptop)],
            [SERVED, UNPAIRED, UNPAIRED],
            "{from}"
        );
    }
}

/// Without an external origin the daemon trusts this machine's own browser, so here a forged
/// address could make a phone pass for it.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_no_phone_for_this_machine_s_browser_whatever_address_it_forges() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let with = |headers: &[(&str, &str)]| answers(&daemon, &daemon.url(), headers).unwrap();
    assert_eq!(
        [
            with(&[]),
            with(&[("x-forwarded-for", HONEST)]),
            with(&[("x-forwarded-for", FORGED)]),
        ],
        [SERVED, UNPAIRED, UNPAIRED]
    );
}
