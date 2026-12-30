//! `bazhen restart`: what it asks before it stops anything, what it starts again with, and what it
//! says. The daemon's program is a stand-in that writes down each call and answers from files, and the
//! daemons are the tests' own; a real one is restarted in `crates/bazhen-daemon-bin/tests/api`.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::daemon;
use serde_json::{Value, json};

use crate::support::fixtures::{doctor, health};
use crate::support::{FakeDaemon, Ran, Res, Running, Scene, cli_beside};

const HEALTH: &str = "GET /v1/health";
const STARTED: &str = "GET /v1/daemon/started";
const DOCTOR: &str = "GET /v1/daemon/doctor";
const STOP: &str = "POST /v1/daemon/stop";
const PAGE: &str = "http://127.0.0.1:7950";

/// It writes down its verb and what of the settings it was given, fails with what `fail-<verb>` holds,
/// and prints what `<verb>` does. Its start ends once the test has made `up`.
const STAND_IN: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
echo "$1 port=${BAZHEN_PORT-none} tmp=${TMPDIR-none} mine=${MINE-none} socket=${BAZHEN_SOCKET:+given}" >> calls
[ -f "fail-$1" ] && { cat "fail-$1" >&2; exit 1; }
[ "$1" = start ] && while [ ! -f up ]; do sleep 0.02; done
[ -f "$1" ] && cat "$1"
exit 0
"#;

struct Restart {
    scene: Scene,
    bin: PathBuf,
    cli: PathBuf,
}

impl Restart {
    /// A Bazhen of `version` that runs from the stand-in's folder, on a port of its own.
    fn of(version: &str) -> Res<Self> {
        let scene = Scene::new()?;
        let cli = cli_beside(&scene.root.join("tools/bazhen"), Some(STAND_IN))?;
        let bin = cli.parent().ok_or("no folder")?.canonicalize()?;
        let it = Self { scene, bin, cli };
        it.has("fits", &fits(&json!({})))?;
        it.has("start", "bazhen is running at a page\n")?;
        answers(&it.scene.daemon, version);
        let terminal = json!({ "terminalId": "term_1", "build": null, "protocol": ["1.2"] });
        let holder = json!({ "binary": null, "build": null, "reason": "x", "holders": [terminal] });
        it.started(&json!(it.bin.join("bazhen-daemon")))
            .takes(None)?
            .answer::<daemon::DoctorResponse>(DOCTOR, doctor(json!({ "holder": holder })))?
            .answer::<daemon::StopResponse>(STOP, json!({}))?;
        Ok(it)
    }

    fn has(&self, name: &str, text: &str) -> Res<()> {
        Ok(fs::write(self.bin.join(name), text)?)
    }

    /// Has the daemon say that it was started by `program`, with a port and no TMPDIR.
    fn started(&self, program: &Value) -> &FakeDaemon {
        let says = json!({
            "program": program,
            "settings": { "BAZHEN_HOME": self.scene.home, "BAZHEN_PORT": "7950", "MINE": "no" },
            "later": [1],
        });
        self.scene.daemon.raw(STARTED, 200, &says.to_string())
    }

    fn env<'a>(&self, more: &[(&'a str, &'a str)]) -> Vec<(String, String)> {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        let home = self.scene.home.display().to_string();
        let root = self.scene.root.display().to_string();
        [
            ("PATH", path.as_str()),
            ("HOME", root.as_str()),
            ("BAZHEN_HOME", home.as_str()),
            ("BAZHEN_PORT", "7999"),
            ("TMPDIR", "/tmp"),
            ("MINE", "yes"),
        ]
        .iter()
        .chain(more)
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
    }

    fn begin(&self) -> Res<Running> {
        self.scene.start_of(&self.cli, &["restart"], &self.env(&[]))
    }

    /// Runs it to its end, for one that starts nothing.
    fn run(&self, args: &[&str], more: &[(&str, &str)]) -> Res<Ran> {
        let env = self.env(more);
        let env: Vec<_> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        self.scene.run_of(&self.cli, args, &env)
    }

    fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.bin.join("calls")).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }

    /// Waits for the stop, ends the daemon, and has another of `version` answer at the start.
    fn stops_and_starts(&mut self, version: &str) -> Res<()> {
        self.scene
            .daemon
            .until("a stop", |d| !d.calls(STOP).is_empty())?;
        assert!(!self.calls().iter().any(|call| call.starts_with("start")));
        self.scene.daemon.stop();
        self.starts(version)
    }

    fn starts(&mut self, version: &str) -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.calls().iter().any(|call| call.starts_with("start")) {
            if Instant::now() > deadline {
                return Err(format!("no start; asked: {:?}", self.calls()).into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        self.scene.daemon_back(|d| {
            let says = health(json!({ "appVersion": version, "page": PAGE }));
            d.answer::<daemon::HealthResponse>(HEALTH, says)?;
            Ok(())
        })?;
        self.has("up", "")
    }
}

/// Has `daemon` say what every version does of itself, and no more.
fn answers(daemon: &FakeDaemon, version: &str) {
    let says = json!({ "status": "ok", "appVersion": version });
    daemon.raw(HEALTH, 200, &says.to_string());
}

fn fits(over: &Value) -> String {
    let mut fits = json!({ "version": "0.2.0", "holder": ["1.9"], "database": "opens" });
    if let (Some(fits), Some(over)) = (fits.as_object_mut(), over.as_object()) {
        fits.extend(over.clone());
    }
    fits.to_string()
}

fn done(stdout: &str) -> Ran {
    Ran {
        code: 0,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

fn failed(stderr: &str) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr: stderr.to_owned(),
    }
}

#[test]
fn starts_it_again_with_the_settings_it_had_and_all_else_from_this_terminal() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let mut run = it.begin()?;
    it.stops_and_starts("0.1.0")?;
    assert_eq!(
        run.ended()?,
        done("bazhen restarted, at http://127.0.0.1:7950; agents and shells keep running\n")
    );
    let had = "port=7950 tmp=none mine=yes socket=";
    assert_eq!(
        it.calls(),
        ["check", "fits", "start"].map(|verb| format!("{verb} {had}"))
    );
    Ok(())
}

#[test]
fn names_both_versions_where_another_is_installed_and_passes_on_what_its_start_says() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.has(
        "start",
        "bazhen is running at a page\nport 7950 was taken\n",
    )?;
    // As one whose store is gone answers, or a version of another form: a reason to restart.
    it.scene.daemon.raw(DOCTOR, 500, "{}");
    let mut run = it.begin()?;
    it.stops_and_starts("0.2.0")?;
    assert_eq!(
        run.ended()?,
        done(
            "bazhen restarted, 0.2.0 in place of 0.1.0, at http://127.0.0.1:7950; agents and shells \
             keep running\nport 7950 was taken\n"
        )
    );
    Ok(())
}

#[test]
fn starts_one_that_didnt_run_as_this_terminal_has_it() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.scene.daemon.stop();
    let mut run = it.begin()?;
    it.starts("0.2.0")?;
    assert_eq!(
        run.ended()?,
        done("bazhen wasn't running, and is now, at http://127.0.0.1:7950\n")
    );
    let calls = it.calls();
    assert_eq!(
        calls.last().map(String::as_str),
        Some("start port=7999 tmp=/tmp mine=yes socket=")
    );
    Ok(())
}

#[test]
fn stops_nothing_where_the_installed_one_couldnt_go_on() -> Res<()> {
    let (tail, too_new) = ("\nNothing was stopped.\n", json!({ "database": "tooNew" }));
    for (file, text, says) in [
        (
            "fail-check",
            "config.toml line 3: no such key\n".to_owned(),
            "config.toml line 3: no such key",
        ),
        (
            "fail-fits",
            "bazhen.db can't be read\n".to_owned(),
            "bazhen.db can't be read",
        ),
        (
            "fits",
            "{}".to_owned(),
            "The installed Bazhen didn't say whether it can go on with what is here.",
        ),
        (
            "fits",
            fits(&json!({ "holder": ["2.0"] })),
            "0.2.0 can't go on with these terminals:\n  term_1",
        ),
    ] {
        let it = Restart::of("0.3.0")?;
        it.has(file, &text)?;
        assert_eq!(it.run(&["restart"], &[])?, failed(&format!("{says}{tail}")));
        assert!(it.scene.daemon.calls(STOP).is_empty(), "stopped: {says}");
    }
    let it = Restart::of("0.3.0")?;
    it.has("fits", &fits(&too_new))?;
    assert_eq!(
        it.run(&["restart"], &[])?,
        failed(
            "Bazhen 0.2.0 is installed, and can't open the database that 0.3.0 changed. Nothing was stopped.\n"
        )
    );
    assert!(it.scene.daemon.calls(STOP).is_empty());
    Ok(())
}

#[test]
fn stops_nothing_where_the_one_that_runs_hangs_or_the_installed_one_is_not_whole() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    it.scene.daemon.hang(HEALTH);
    let said = it.run(&["restart"], &[])?;
    assert_eq!((said.code, said.stdout.as_str()), (1, ""));
    assert!(said.stderr.contains("may be stuck or busy"), "{said:?}");
    assert!(
        said.stderr.ends_with(". Nothing was stopped.\n"),
        "{said:?}"
    );
    answers(&it.scene.daemon, "0.1.0");
    fs::remove_file(it.bin.join("bazhen-daemon"))?;
    let said = it.run(&["restart"], &[])?;
    assert_eq!((said.code, said.stdout.as_str()), (1, ""));
    assert!(said.stderr.starts_with("bazhen restart "), "{said:?}");
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

#[test]
fn leaves_a_bazhen_of_another_install_or_one_that_cant_say_alone() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    it.started(&json!("/opt/other/bazhen-daemon"));
    let here = it.bin.display();
    let by_hand = "bazhen stop, then bazhen start";
    assert_eq!(
        it.run(&["restart"], &[])?,
        failed(&format!(
            "Bazhen runs from /opt/other, and this is the bazhen of {here}. Nothing was stopped. To restart \
             it: /opt/other/bazhen restart. To change to this one: {by_hand}\n"
        ))
    );
    it.started(&Value::Null);
    let said = it.run(&["restart"], &[])?;
    assert!(
        said.stderr
            .starts_with("The Bazhen that runs can't say where"),
        "{said:?}"
    );
    it.scene.daemon.fail(
        STARTED,
        404,
        json!({ "error": "not_found", "message": "no route" }),
    )?;
    assert_eq!(
        it.run(&["restart"], &[])?,
        failed(&format!(
            "This Bazhen is older than bazhen restart. This once: {by_hand}.\n"
        ))
    );
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

#[test]
fn starts_no_other_bazhen_from_a_shell_whose_own_is_down() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    let socket = it.scene.root.join("gone.sock").display().to_string();
    assert_eq!(
        it.run(&["restart"], &[("BAZHEN_SOCKET", &socket)])?,
        failed(
            "The Bazhen of this shell isn't running, and which home it had isn't known here. Start it with: \
             bazhen start --home <its folder>\n"
        )
    );
    assert_eq!(it.calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn says_that_none_runs_where_it_doesnt_start_again_and_what_to_do() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.has("fail-start", "port 7950 is taken\n")?;
    let mut run = it.begin()?;
    it.scene
        .daemon
        .until("a stop", |d| !d.calls(STOP).is_empty())?;
    it.scene.daemon.stop();
    let left = "bazhen isn't running now. Agents and shells run on. Once that is put right: bazhen start\n";
    assert_eq!(run.ended()?, failed(&format!("port 7950 is taken\n{left}")));

    let mut it = Restart::of("0.1.0")?;
    let mut run = it.begin()?;
    it.stops_and_starts("0.1.0")?;
    it.scene.daemon.stop();
    assert_eq!(
        run.ended()?,
        failed(&format!("It answered, then ended.\n{left}"))
    );
    Ok(())
}

#[test]
fn starts_nothing_where_the_stop_is_refused_and_takes_no_port() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    it.scene
        .daemon
        .fail(STOP, 403, json!({ "error": "forbidden", "message": "no" }))?;
    let said = it.run(&["restart"], &[])?;
    assert_eq!((said.code, said.stdout.as_str()), (1, ""));
    assert!(
        said.stderr.contains("/v1/daemon/stop: HTTP 403"),
        "{said:?}"
    );
    assert!(!it.calls().iter().any(|call| call.starts_with("start")));
    let said = it.run(&["restart", "--port", "7951"], &[])?;
    assert_eq!(
        (said.code, said.stderr.as_str()),
        (
            2,
            "restart takes no --port: Bazhen starts again on the one it had\n"
        )
    );
    Ok(())
}
