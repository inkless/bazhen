//! `bazhen remote app` on a real daemon: the passes it gives the desktop app on another computer,
//! across a restart of the daemon and until the device is revoked, and that none stands anywhere.

use bazhen_protocol::notices::{DeviceKind, DevicesResponse};

use crate::support::{Cursor, Daemon, Refused, RemoteApp, Res, Upgrade, fresh_id, wait_until};

/// A daemon that lets no browser in unpaired, on a computer its person named.
fn daemon() -> Res<Daemon> {
    Daemon::configured_with(
        &[("BAZHEN_PAIRING", "always")],
        "[computer]\nname = \"Mac\"\n",
    )
}

/// The command for the app `id`, greeted.
fn greeted(daemon: &Daemon, id: &str) -> Res<RemoteApp> {
    let mut app = RemoteApp::start(daemon.cli_command(&["remote", "app"]), id)?;
    let greeting = app.greeting()?;
    assert_eq!(greeting.name.as_deref(), Some("Mac"));
    assert_eq!(format!("http://127.0.0.1:{}", greeting.port), daemon.url());
    Ok(app)
}

fn state(daemon: &Daemon, pass: &str) -> Res<u16> {
    let headers = [("authorization", pass)];
    Ok(daemon
        .browser("GET", "/v1/state", &headers, None::<&()>)?
        .status)
}

/// The one device `daemon` knows.
fn device(daemon: &Daemon) -> Res<String> {
    let known = devices(daemon)?.devices;
    let device = known.first().ok_or("no device")?;
    Ok(device.id.to_string())
}

fn devices(daemon: &Daemon) -> Res<DevicesResponse> {
    daemon.call("GET", "/v1/devices", None::<&()>)?.json()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_another_computers_app_a_pass_as_it_asks_and_a_new_one_once_the_daemon_is_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = daemon().unwrap();
    let mut app = greeted(&daemon, &fresh_id().unwrap()).unwrap();
    assert_eq!(devices(&daemon).unwrap().devices, []);
    app.ask().unwrap();
    let first = app.pass().unwrap();
    app.ask().unwrap();
    let second = app.pass().unwrap();
    let before = [&first, &second].map(|pass| state(&daemon, pass).unwrap());
    daemon.crash().unwrap();
    daemon.restart_in_place().unwrap();
    let third = app.pass().unwrap();
    let after = [&first, &second, &third].map(|pass| state(&daemon, pass).unwrap());
    assert_eq!((before, after), ([200; 2], [401, 401, 200]));
    let known = devices(&daemon).unwrap().devices;
    let shown: Vec<_> = known
        .iter()
        .map(|d| (d.name.as_str(), d.kind, d.expires_at.as_deref()))
        .collect();
    assert_eq!(shown, [("PC", DeviceKind::Computer, None)]);
    assert_eq!(app.hang_up().unwrap(), (Some(0), String::new()));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_another_computers_passes_streams_and_command_as_it_is_revoked_and_refuses_it_from_then_on()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = daemon().unwrap();
    let id = fresh_id().unwrap();
    let mut app = greeted(&daemon, &id).unwrap();
    app.ask().unwrap();
    let pass = app.pass().unwrap();
    let mut other = greeted(&daemon, &fresh_id().unwrap()).unwrap();
    let device = device(&daemon).unwrap();
    other.ask().unwrap();
    let others = other.pass().unwrap();
    let cursor = Cursor::of(&daemon.state().unwrap());
    let open = |pass: &str| {
        let upgrade = Upgrade {
            pass: Some(pass),
            ..Upgrade::default()
        };
        daemon.events(&cursor, upgrade).unwrap()
    };
    let stream = open(&pass).unwrap();
    let revoked = daemon.bazhen(&["devices", "revoke", &device]).unwrap();
    assert_eq!(revoked.code, Some(0), "{revoked:?}");
    wait_until("the revoked app's stream to end", || {
        Ok(stream.seen()?.ended)
    })
    .unwrap();
    assert_eq!(app.refusal().unwrap().code, "revoked");
    assert_eq!(app.ended().unwrap(), (Some(1), String::new()));
    let mut again = greeted(&daemon, &id).unwrap();
    again.ask().unwrap();
    assert_eq!(again.refusal().unwrap().code, "revoked");
    assert_eq!(open(&pass).map(drop), Err(Refused(401)));
    assert_eq!(
        [&pass, &others].map(|pass| state(&daemon, pass).unwrap()),
        [401, 200]
    );
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_to_run_in_a_terminal_where_a_pass_would_stay_on_the_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = daemon().unwrap();
    let mut shown = daemon.bazhen_in_a_terminal(&["remote", "app"]).unwrap();
    assert_eq!(shown.exited().unwrap(), Some(1));
    let shown = shown.shown();
    assert!(
        shown.contains("\"code\":\"terminal\"") && !shown.contains("greeting"),
        "{shown:?}"
    );
}

/// What every process this user may read was started with: its command line and environment.
#[cfg(target_os = "linux")]
fn processes() -> Res<Vec<(String, Vec<u8>)>> {
    let mut read = Vec::new();
    for entry in std::fs::read_dir("/proc")?.flatten() {
        for part in ["cmdline", "environ"] {
            let path = entry.path().join(part);
            if let Ok(bytes) = std::fs::read(&path) {
                read.push((path.display().to_string(), bytes));
            }
        }
    }
    Ok(read)
}

/// Every file under `dir`, less the programs the test laid out there.
#[cfg(target_os = "linux")]
fn files(dir: &std::path::Path, read: &mut Vec<(String, Vec<u8>)>) -> Res<()> {
    for entry in std::fs::read_dir(dir)?.flatten() {
        let (path, kind) = (entry.path(), entry.file_type()?);
        if kind.is_dir() && entry.file_name() != "target" {
            files(&path, read)?;
        } else if kind.is_file() {
            read.push((path.display().to_string(), std::fs::read(&path)?));
        }
    }
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_no_pass_of_another_computers_app_nor_its_id_in_a_log_an_event_a_file_or_a_process() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = daemon().unwrap();
    let id = fresh_id().unwrap();
    let mut app = greeted(&daemon, &id).unwrap();
    app.ask().unwrap();
    let pass = app.pass().unwrap();
    // What the daemon starts after it gave one, and what it answers to one that is nearly right.
    let (_, _) = daemon.running_program(&["/bin/sleep", "60"]).unwrap();
    let near = daemon
        .browser(
            "GET",
            "/v1/state",
            &[("authorization", &format!("{pass}A"))],
            None::<&()>,
        )
        .unwrap();
    assert_eq!((near.status, state(&daemon, &pass).unwrap()), (401, 200));
    let mut read = processes().unwrap();
    assert!(
        read.iter()
            .any(|(_, bytes)| bytes.starts_with(b"/bin/sleep\x0060"))
    );
    read.push(("the answer to a wrong one".into(), near.text().into()));
    read.push(("the log".into(), daemon.log().into()));
    daemon.crash().unwrap();
    daemon.restart_in_place().unwrap();
    app.pass().unwrap();
    let device = device(&daemon).unwrap();
    for args in [
        &["devices"][..],
        &["doctor"],
        &["devices", "revoke", &device],
    ] {
        read.push((args.join(" "), daemon.bazhen(args).unwrap().out().into()));
    }
    assert_eq!(app.refusal().unwrap().code, "revoked");
    read.push(("the command's stderr".into(), app.ended().unwrap().1.into()));
    read.push(("the log after a restart".into(), daemon.log().into()));
    files(&daemon.home_dir(), &mut read).unwrap();
    assert!(read.iter().any(|(name, _)| name.ends_with("bazhen.db")));
    assert_eq!(app.passes.len(), 2);
    let secrets = app.passes.iter().chain([&id]);
    let found: Vec<&str> = secrets
        .flat_map(|secret| {
            let holds = |bytes: &[u8]| bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
            read.iter()
                .filter(move |(_, bytes)| holds(bytes))
                .map(|(name, _)| name.as_str())
        })
        .collect();
    assert_eq!(found, [""; 0]);
}
