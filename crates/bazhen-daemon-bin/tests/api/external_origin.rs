//! An external origin the user configured, such as an HTTPS proxy a phone reaches the daemon
//! through.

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
    let cookie = daemon.pair_browser("Phone", EXTERNAL).unwrap();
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
            cookie: Some(&cookie),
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
