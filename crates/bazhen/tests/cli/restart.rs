//! `bazhen restart`: what it asks before it stops anything, what it starts again with, and what it
//! says. The daemon's program is a stand-in that writes down each call and answers from files, and the
//! daemons are the tests' own; a real one is restarted in `crates/bazhen-daemon-bin/tests/api`.

use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::daemon;
#[cfg(target_os = "linux")]
use bazhen_service::unit::Unit;
use serde_json::{Value, json};

use crate::support::fixtures::{doctor, health};
use crate::support::{FakeDaemon, Ran, Res, Running, Scene, cli_beside, hold_lock};

const HEALTH: &str = "GET /v1/health";
const STARTED: &str = "GET /v1/daemon/started";
const DOCTOR: &str = "GET /v1/daemon/doctor";
const STOP: &str = "POST /v1/daemon/stop";
const PAGE: &str = "http://127.0.0.1:7950";
const ADA: &str = "/home/ada";

/// It writes down its verb and what of the settings it was given, fails with what `fail-<verb>` holds,
/// and prints what `<verb>` does. Its start ends once the test has made `up`, or taken the folder away,
/// and `fits` once there is no `hold`.
const STAND_IN: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
echo "$1 port=${BAZHEN_PORT-none} tmp=${TMPDIR-none} mine=${MINE-none} home=${BAZHEN_HOME-none} user=$HOME socket=${BAZHEN_SOCKET:+given}" >> calls
[ -f "fail-$1" ] && { cat "fail-$1" >&2; exit 1; }
[ "$1" = fits ] && while [ -f hold ]; do sleep 0.02; done
[ "$1" = start ] && while [ ! -f up ] && [ -f fits ]; do sleep 0.02; done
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
        it.has("bazhen-holder", "")?;
        answers(&it.scene.daemon, version);
        let terminal = json!({ "terminalId": "term_1", "build": null, "protocol": ["1.2"] });
        let holder = json!({ "binary": null, "build": null, "reason": "x", "holders": [terminal] });
        it.started(&json!(it.bin.join("bazhen-daemon")), &json!({}))
            .takes(None)?
            .answer::<daemon::DoctorResponse>(DOCTOR, doctor(json!({ "holder": holder })))?
            .answer::<daemon::StopResponse>(STOP, json!({}))?;
        Ok(it)
    }

    fn has(&self, name: &str, text: &str) -> Res<()> {
        Ok(fs::write(self.bin.join(name), text)?)
    }

    /// Has the daemon say that it was started by `program`, by a user of another home directory, with a
    /// port and no TMPDIR; and what `over` has in place of that.
    fn started(&self, program: &Value, over: &Value) -> &FakeDaemon {
        let mut says = json!({
            "program": program,
            "names": ["BAZHEN_HOME", "BAZHEN_PORT", "HOME", "TMPDIR", "LATER"],
            "settings": {
                "BAZHEN_HOME": self.scene.home, "BAZHEN_PORT": "7950", "HOME": ADA, "MINE": "no",
            },
            "later": [1],
        });
        if let (Some(says), Some(over)) = (says.as_object_mut(), over.as_object()) {
            says.extend(over.clone());
        }
        self.scene.daemon.raw(STARTED, 200, &says.to_string())
    }

    /// The terminal's environment: this Bazhen's home by its name, and `more` over that.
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

    /// A runtime folder by which the socket is found where no `BAZHEN_HOME` is set, and the data by the
    /// user's home directory.
    fn runtime(&self) -> Res<String> {
        let runtime = self.scene.root.join("rt");
        fs::create_dir(&runtime)?;
        symlink(self.scene.home.join("run"), runtime.join("bazhen"))?;
        Ok(runtime.display().to_string())
    }

    /// The environment of a terminal that names no home but the user's own, with `more`.
    fn env_of_the_user(&self, more: &[(&str, &str)]) -> Vec<(String, String)> {
        let env = self.env(more).into_iter();
        env.filter(|(name, _)| name != "BAZHEN_HOME").collect()
    }

    fn begin(&self) -> Res<Running> {
        self.begin_with(&["restart"], &self.env(&[]))
    }

    fn begin_with(&self, args: &[&str], env: &[(String, String)]) -> Res<Running> {
        self.scene.start_of(&self.cli, args, env)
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
    fn stops_and_starts(&mut self, run: &mut Running, version: &str) -> Res<()> {
        self.is_told_to_stop(run)?;
        self.scene.daemon.stop();
        self.starts(run, version)
    }

    fn is_told_to_stop(&self, run: &mut Running) -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.scene.daemon.calls(STOP).is_empty() {
            assert!(run.still_running()?, "no stop: {:?}", run.ended()?);
            assert!(Instant::now() < deadline, "no stop");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!self.has_started());
        Ok(())
    }

    /// Waits for the end of one that is to stop and start nothing.
    fn ends_with_nothing_stopped(&self, run: &mut Running) -> Res<Ran> {
        loop {
            // Asked first, so what it did last is seen too.
            let runs = run.still_running()?;
            assert_eq!(self.scene.daemon.calls(STOP).len(), 0);
            assert!(!self.has_started());
            if !runs {
                return run.ended();
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn has_started(&self) -> bool {
        self.calls().iter().any(|call| call.starts_with("start"))
    }

    fn starts(&mut self, run: &mut Running, version: &str) -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.has_started() {
            assert!(run.still_running()?, "no start: {:?}", run.ended()?);
            assert!(Instant::now() < deadline, "no start");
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
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?,
        done("bazhen restarted, at http://127.0.0.1:7950; agents and shells keep running\n")
    );
    let home = it.scene.home.display();
    let had = format!("port=7950 tmp=none mine=yes home={home} user={ADA} socket=");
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
    // One that doesn't know TMPDIR for a setting can't say that it had none.
    let program = json!(it.bin.join("bazhen-daemon"));
    it.started(
        &program,
        &json!({ "names": ["BAZHEN_HOME", "BAZHEN_PORT"] }),
    );
    let mut run = it.begin()?;
    it.stops_and_starts(&mut run, "0.2.0")?;
    assert_eq!(
        run.ended()?,
        Ran {
            stderr: "The open terminals couldn't be looked at, so whether 0.2.0 can go on with them isn't \
                     known. bazhen restarts all the same.\n"
                .to_owned(),
            ..done(
                "bazhen restarted, 0.2.0 in place of 0.1.0, at http://127.0.0.1:7950; agents and shells \
                 keep running\nport 7950 was taken\n"
            )
        }
    );
    let calls = it.calls();
    assert!(
        calls.iter().all(|call| call.contains(" tmp=/tmp ")),
        "{calls:?}"
    );
    Ok(())
}

#[test]
fn starts_one_that_didnt_run_as_this_terminal_has_it() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.scene.daemon.stop();
    let mut run = it.begin()?;
    it.starts(&mut run, "0.2.0")?;
    assert_eq!(
        run.ended()?,
        done("bazhen wasn't running, and is now, at http://127.0.0.1:7950\n")
    );
    let calls = it.calls();
    assert_eq!(
        calls.last().map(String::as_str),
        Some(
            format!(
                "start port=7999 tmp=/tmp mine=yes home={} user={} socket=",
                it.scene.home.display(),
                it.scene.root.display()
            )
            .as_str()
        )
    );
    Ok(())
}

#[test]
fn starts_the_home_it_is_given_where_none_runs_there_and_not_the_usual_one() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.scene.daemon.stop();
    let home = it.scene.home.display().to_string();
    let env = it.env(&[("BAZHEN_HOME", "/the/usual/one")]);
    let mut run = it.begin_with(&["restart", "--home", &home], &env)?;
    it.starts(&mut run, "0.2.0")?;
    assert_eq!(
        run.ended()?,
        done("bazhen wasn't running, and is now, at http://127.0.0.1:7950\n")
    );
    let homes: Vec<_> = it
        .calls()
        .iter()
        .map(|call| call.contains(&format!(" home={home} ")))
        .collect();
    assert_eq!(homes, [true; 3], "{:?}", it.calls());
    Ok(())
}

#[test]
fn waits_for_one_that_is_still_stopping_before_it_starts_the_next() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.scene.daemon.stop();
    let lock = hold_lock(&it.scene.socket)?;
    let mut run = it.begin()?;
    thread::sleep(Duration::from_millis(700));
    assert!(run.still_running()?, "{:?}", run.ended()?);
    assert_eq!(it.calls(), Vec::<String>::new());
    drop(lock);
    it.starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

/// As a busy computer has it: the guard can't tell in time who asks.
#[test]
fn starts_the_next_where_the_one_told_to_stop_answers_with_an_error_until_it_ends() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let mut run = it.begin()?;
    it.is_told_to_stop(&mut run)?;
    let busy = json!({ "error": "unavailable", "message": "try again" });
    it.scene.daemon.fail(HEALTH, 503, busy)?;
    thread::sleep(Duration::from_millis(500));
    it.scene.daemon.stop();
    it.starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

#[test]
fn starts_the_next_however_long_the_one_told_to_stop_goes_on_answering() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let mut run = it.begin()?;
    it.is_told_to_stop(&mut run)?;
    // Past the 5 s after which `bazhen stop` gives up.
    thread::sleep(Duration::from_millis(5500));
    it.scene.daemon.stop();
    it.starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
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
        (
            "fits",
            fits(&json!({ "database": "asLater" })),
            "Bazhen 0.2.0 is installed, and says of the database what this bazhen doesn't know: asLater",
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
    it.has("bazhen-daemon", "")?;
    fs::remove_file(it.bin.join("bazhen-holder"))?;
    let said = it.run(&["restart"], &[])?;
    assert_eq!((said.code, said.stdout.as_str()), (1, ""));
    assert!(
        said.stderr.starts_with("bazhen restart needs its holder: "),
        "{said:?}"
    );
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

#[test]
fn leaves_a_bazhen_of_another_install_or_one_that_cant_say_alone() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    it.started(&json!("/opt/other/bazhen-daemon"), &json!({}));
    let here = it.bin.display();
    let by_hand = "bazhen stop, then bazhen start";
    assert_eq!(
        it.run(&["restart"], &[])?,
        failed(&format!(
            "Bazhen runs from /opt/other, and this is the bazhen of {here}. Nothing was stopped. To restart \
             it: /opt/other/bazhen restart. To change to this one: {by_hand}\n"
        ))
    );
    it.started(&Value::Null, &json!({}));
    let said = it.run(&["restart"], &[])?;
    assert!(
        said.stderr
            .starts_with("The Bazhen that runs can't say where"),
        "{said:?}"
    );
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

/// With the very words of one built before the route was there: to a person, and to an agent, which its
/// guard refuses every path it doesn't know.
#[test]
fn tells_a_person_and_an_agent_how_to_restart_one_that_is_older_than_the_command() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    let older = failed(
        "This Bazhen is older than bazhen restart. This once: bazhen stop, then bazhen start.\n",
    );
    it.scene.daemon.raw(STARTED, 404, "404 Not Found");
    assert_eq!(it.run(&["restart"], &[])?, older);
    it.scene.daemon.raw(
        STARTED,
        403,
        r#"{"error":"forbidden","message":"an agent can't use GET /v1/daemon/started"}"#,
    );
    let agent = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    it.scene.daemon.takes(Some(agent))?;
    assert_eq!(it.run(&["restart"], &[("BAZHEN_AGENT_ID", agent)])?, older);
    // One it doesn't take for that agent is refused every path, whatever its version.
    let refused = json!({ "error": "forbidden", "message": "not that agent's process" });
    it.scene
        .daemon
        .fail("GET /v1/caller", 403, refused.clone())?
        .fail(STARTED, 403, refused)?;
    let said = it.run(&["restart"], &[("BAZHEN_AGENT_ID", agent)])?;
    assert!(
        said.stderr.contains("not that agent's process") && !said.stderr.contains("older"),
        "{said:?}"
    );
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

#[test]
fn stops_nothing_where_the_terminal_names_another_data_folder() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    let program = json!(it.bin.join("bazhen-daemon"));
    let (root, home) = (it.scene.root.display(), it.scene.home.display());
    let socket = it.scene.socket.display().to_string();
    assert_eq!(
        it.run(
            &["restart"],
            &[("BAZHEN_SOCKET", &socket), ("BAZHEN_HOME", "/srv/other")]
        )?,
        failed(&format!(
            "The Bazhen that runs has its data in {home}/data, and BAZHEN_HOME here leads to \
             /srv/other/data. Nothing was stopped.\n\
             To restart the one that runs: env -u BAZHEN_HOME bazhen restart\n\
             To restart the other: BAZHEN_SOCKET= BAZHEN_HOME=/srv/other bazhen restart\n"
        ))
    );
    let runtime = it.runtime()?;
    it.started(&program, &json!({ "settings": { "HOME": ADA } }));
    let env: Vec<_> = it
        .env(&[("XDG_RUNTIME_DIR", &runtime), ("TMPDIR", &runtime)])
        .into_iter()
        .filter(|(name, _)| name != "BAZHEN_HOME")
        .collect();
    assert_eq!(
        it.begin_with(&["restart"], &env)?.ended()?,
        failed(&format!(
            "The Bazhen that runs has its data in {ADA}/.local/share/bazhen, and HOME here leads to \
             {root}/.local/share/bazhen. Nothing was stopped.\n\
             To restart the one that runs: HOME={ADA} bazhen restart\n\
             To change to the other: bazhen stop, then bazhen start\n"
        ))
    );
    assert_eq!((it.calls(), it.scene.daemon.calls(STOP).len()), (vec![], 0));
    Ok(())
}

#[test]
fn restarts_where_the_terminal_names_the_same_home_by_a_link() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    // As it has once it ran.
    fs::create_dir_all(it.scene.home.join("data"))?;
    let link = it.scene.root.join("link");
    symlink(&it.scene.home, &link)?;
    let link = link.display().to_string();
    let mut run = it.begin_with(&["restart"], &it.env(&[("BAZHEN_HOME", &link)]))?;
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

/// The other data folder is `XDG_DATA_HOME`'s then, which this terminal has and the one that runs hasn't.
#[test]
fn doesnt_take_a_home_directory_spelled_otherwise_for_another() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let program = json!(it.bin.join("bazhen-daemon"));
    let user = it.scene.root.display().to_string();
    let says = json!({ "names": ["HOME", "XDG_DATA_HOME"], "settings": { "HOME": user } });
    it.started(&program, &says);
    let runtime = it.runtime()?;
    let link = it.scene.root.join("me");
    symlink(&it.scene.root, &link)?;
    let link = link.display().to_string();
    let env = it.env_of_the_user(&[
        ("HOME", &link),
        ("XDG_RUNTIME_DIR", &runtime),
        ("XDG_DATA_HOME", "/srv/other"),
    ]);
    let mut run = it.begin_with(&["restart"], &env)?;
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

/// A Bazhen that was started by hand without `XDG_DATA_HOME`, or with that of `data`, beside a service
/// whose unit has one: the terminal's environment, and the unit.
#[cfg(target_os = "linux")]
fn beside_a_service(it: &Restart, data: Option<&str>) -> Res<(Vec<(String, String)>, PathBuf)> {
    let user = it.scene.root.display().to_string();
    let mut settings = json!({ "HOME": user });
    if let (Some(settings), Some(data)) = (settings.as_object_mut(), data) {
        settings.insert("XDG_DATA_HOME".into(), json!(data));
    }
    let names = ["BAZHEN_HOME", "BAZHEN_PORT", "HOME", "XDG_DATA_HOME"];
    it.started(
        &json!(it.bin.join("bazhen-daemon")),
        &json!({ "names": names, "settings": settings }),
    );
    let unit = it.scene.root.join(".config/systemd/user/bazhen.service");
    fs::create_dir_all(unit.parent().ok_or("no folder")?)?;
    Unit {
        program: it.bin.join("bazhen").display().to_string(),
        env: vec![("XDG_DATA_HOME".into(), "/srv/service".into())],
    }
    .write(&unit)?;
    // A systemd that can be asked, and does what it is told.
    let systemctl = it.scene.root.join("bin/systemctl");
    fs::create_dir(it.scene.root.join("bin"))?;
    fs::write(&systemctl, "#!/bin/sh\necho ActiveState=inactive\n")?;
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755))?;
    let path = format!("{user}/bin:/usr/bin:/bin");
    let runtime = it.runtime()?;
    let mut env = it.env_of_the_user(&[("PATH", &path), ("XDG_RUNTIME_DIR", &runtime)]);
    env.retain(|(name, _)| name != "BAZHEN_PORT");
    Ok((env, unit))
}

#[cfg(target_os = "linux")]
#[test]
fn stops_nothing_where_its_service_would_start_it_on_another_data_folder() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let (env, unit) = beside_a_service(&it, None)?;
    let with = |name: &str, value: &str| {
        let mut env = env.clone();
        env.push((name.to_owned(), value.to_owned()));
        env
    };
    let refused = format!(
        "The Bazhen that runs has its data in {}/.local/share/bazhen, and its service would start it on \
         /srv/service/bazhen. Nothing was stopped.\n\
         To restart the one that runs: XDG_DATA_HOME=/srv/service bazhen service remove, then bazhen \
         restart\n",
        it.scene.root.display()
    );
    let change = "To change to the service's: bazhen stop, then bazhen start\n";
    assert_eq!(
        it.ends_with_nothing_stopped(&mut it.begin_with(&["restart"], &env)?)?,
        failed(&format!("{refused}{change}"))
    );
    // A start with another port wouldn't be the service's.
    let ported = with("BAZHEN_PORT", "7999");
    assert_eq!(
        it.ends_with_nothing_stopped(&mut it.begin_with(&["restart"], &ported)?)?,
        failed(&refused)
    );
    assert_eq!(it.calls(), Vec::<String>::new());

    // What it says to type does what it says.
    let plain = it.begin_with(&["service", "remove"], &env)?.ended()?;
    assert_eq!((plain.code, unit.exists()), (1, true), "{plain:?}");
    let named = with("XDG_DATA_HOME", "/srv/service");
    let removed = it.begin_with(&["service", "remove"], &named)?.ended()?;
    assert_eq!((removed.code, unit.exists()), (0, false), "{removed:?}");
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    let mut run = it.begin_with(&["restart"], &env)?;
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

/// As it has an `XDG_DATA_HOME` that the unit hasn't, its start goes without the service.
#[cfg(target_os = "linux")]
#[test]
fn restarts_one_whose_start_passes_the_service_over() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let (env, _) = beside_a_service(&it, Some("/srv/its"))?;
    let mut run = it.begin_with(&["restart"], &env)?;
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    Ok(())
}

/// As a service does that crashed and is brought back.
#[test]
fn leaves_one_alone_that_came_up_after_none_was_found() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    it.scene.daemon.stop();
    it.has("hold", "")?;
    let mut run = it.begin()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !it.calls().iter().any(|call| call.starts_with("fits")) {
        assert!(run.still_running()? && Instant::now() < deadline, "no fits");
        thread::sleep(Duration::from_millis(5));
    }
    it.scene.daemon_back(|d| {
        answers(d, "0.1.0");
        d.takes(None)?
            .answer::<daemon::StopResponse>(STOP, json!({}))?;
        Ok(())
    })?;
    fs::remove_file(it.bin.join("hold"))?;
    assert_eq!(
        it.ends_with_nothing_stopped(&mut run)?,
        failed("Bazhen has started meanwhile. Nothing was stopped.\n")
    );
    Ok(())
}

/// Such a shell has the socket of its Bazhen, and nothing of the home.
#[test]
fn restarts_the_bazhen_of_a_shell_whose_home_is_its_own() -> Res<()> {
    let mut it = Restart::of("0.1.0")?;
    let user = it.scene.root.display().to_string();
    let home = it.scene.home.display().to_string();
    let program = json!(it.bin.join("bazhen-daemon"));
    let settings = json!({ "BAZHEN_HOME": home, "HOME": user });
    it.started(&program, &json!({ "settings": settings }));
    let socket = it.scene.socket.display().to_string();
    let env: Vec<_> = it
        .env(&[("BAZHEN_SOCKET", &socket)])
        .into_iter()
        .filter(|(name, _)| name != "BAZHEN_HOME")
        .collect();
    let mut run = it.begin_with(&["restart"], &env)?;
    it.stops_and_starts(&mut run, "0.1.0")?;
    assert_eq!(run.ended()?.code, 0);
    let calls = it.calls();
    let its = format!(" home={home} user={user} ");
    assert!(calls.iter().all(|call| call.contains(&its)), "{calls:?}");
    Ok(())
}

#[test]
fn starts_no_other_bazhen_from_a_shell_whose_own_is_down() -> Res<()> {
    let it = Restart::of("0.1.0")?;
    it.has("up", "")?;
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
    it.stops_and_starts(&mut run, "0.1.0")?;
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
    it.has("up", "")?;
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
