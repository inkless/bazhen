//! `bazhen update`: what it asks before it stops anything, how it restarts into the new version, how it
//! goes back, and what it leaves to Homebrew, npm and Cargo. The versions are stand-ins put in the scene's
//! own home, so nothing is downloaded, and a stand-in for `curl` says which is the newest.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::{agents, daemon};
use bazhen_install::places::Places;
use bazhen_install::put::{Ended, Install, Update, before, last_update};
#[cfg(target_os = "linux")]
use bazhen_service::unit::Unit;
use serde_json::{Value, json};

use crate::restart::{STAND_IN, answers, done, failed, fits};
#[cfg(target_os = "linux")]
use crate::service::{GAVE_UP, RESTARTING, RUNNING, STAND_IN as SYSTEMD};
use crate::support::fixtures::{AGENT, doctor, health, snapshot};
use crate::support::{CLI, Ran, Res, Running, Scene, hold_lock};

mod rollback;

const HEALTH: &str = "GET /v1/health";
const STARTED: &str = "GET /v1/daemon/started";
const DOCTOR: &str = "GET /v1/daemon/doctor";
const STOP: &str = "POST /v1/daemon/stop";
const PAGE: &str = "http://127.0.0.1:7950";
const HERE: &str = "Bazhen 0.2.0 is here. You have 0.1.0.\n  One press less.\nGetting it.\n";
const MOMENT: &str =
    "Bazhen will stop and start again, which takes a moment. Agents and shells run on.\n";
const ITSELF: &str = "From here on it finishes by itself.\n";
const GO_BACK: &str = "To go back to 0.1.0: bazhen rollback\n";

/// The Bazhen 0.1.0 of the scene's home, which runs, and 0.2.0 there beside it, not in use.
struct Updating {
    scene: Scene,
    places: Places,
}

impl Updating {
    fn new() -> Res<Self> {
        let scene = Scene::new()?;
        let places = Places::of_home(&scene.root.canonicalize()?);
        let it = Self { scene, places };
        let install = Install::begin(&it.places)?;
        // The program is big, so only the version whose files `update` looks at is put there with it.
        let without = it.scene.root.join("without");
        filled(&without)?;
        fs::write(without.join("bazhen"), "")?;
        let with = it.scene.root.join("with");
        filled(&with)?;
        symlink(CLI, with.join("bazhen"))?;
        for version in ["0.0.9", "0.1.0", "0.2.0"] {
            let from = if version == "0.2.0" { &with } else { &without };
            install.put(from, version)?;
            it.has(version, "fits", &fits(&json!({ "version": version })))?;
            it.has(version, "start", "bazhen is running at a page\n")?;
            it.has(version, "put-back", r#"{"aside": null}"#)?;
        }
        install.turn("0.0.9")?;
        install.turn("0.1.0")?;
        drop(install);
        fs::remove_file(it.of("0.1.0").join("bazhen"))?;
        fs::copy(CLI, it.of("0.1.0").join("bazhen"))?;
        it.newest("0.2.0")?;
        answers(&it.scene.daemon, "0.1.0");
        it.started(&it.places.in_use("bazhen-daemon"));
        it.scene.daemon.takes(None)?;
        it.scene
            .daemon
            .answer::<daemon::DoctorResponse>(DOCTOR, terminals("1.2"))?
            .answer::<daemon::StopResponse>(STOP, json!({}))?;
        Ok(it)
    }

    fn of(&self, version: &str) -> PathBuf {
        self.places.root.join(version)
    }

    fn has(&self, version: &str, name: &str, text: &str) -> Res<()> {
        Ok(fs::write(self.of(version).join(name), text)?)
    }

    /// Has the daemon say that `program` started it, with the scene's home.
    fn started(&self, program: &Path) {
        let says = json!({
            "program": program,
            "names": ["BAZHEN_HOME", "BAZHEN_PORT"],
            "settings": { "BAZHEN_HOME": self.scene.home, "BAZHEN_PORT": "7950" },
        });
        self.scene.daemon.raw(STARTED, 200, &says.to_string());
    }

    /// Puts the program `name` first on the `PATH`.
    fn tool(&self, name: &str, script: &str) -> Res<()> {
        let bin = self.scene.root.join("bin");
        fs::create_dir_all(&bin)?;
        let tool = bin.join(name);
        fs::write(&tool, script)?;
        Ok(fs::set_permissions(
            tool,
            fs::Permissions::from_mode(0o755),
        )?)
    }

    /// Has `curl` bring the `latest.json` of `version`, and keep that it was asked.
    fn newest(&self, version: &str) -> Res<()> {
        let latest = json!({
            "version": version, "date": "2027-02-14", "news": ["One press less."], "holder": "1.0",
        });
        let asked = self.scene.root.join("asked");
        self.tool(
            "curl",
            &format!(
                "#!/bin/sh\necho x >> '{}'\nprintf '%s' '{latest}'\nprintf '\\n200 ' >&2\n",
                asked.display()
            ),
        )
    }

    /// Has nothing be written down from here on, as on a full disk, which still has room for a link.
    fn has_no_room_for_notes(&self) -> Res<()> {
        let notes = self.places.root.join("turned.json");
        fs::remove_file(&notes)?;
        Ok(fs::create_dir(notes)?)
    }

    fn was_asked(&self) -> bool {
        self.scene.root.join("asked").exists()
    }

    fn env(&self, more: &[(&str, &str)]) -> Vec<(String, String)> {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        let path = format!("{}:{path}", self.scene.root.join("bin").display());
        let home = self.scene.home.display().to_string();
        let root = self.scene.root.display().to_string();
        [
            ("PATH", path.as_str()),
            ("HOME", &root),
            ("BAZHEN_HOME", &home),
        ]
        .iter()
        .chain(more)
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
    }

    fn begin(&self) -> Res<Running> {
        let cli = self.places.in_use("bazhen");
        self.scene
            .start_of(&cli, &["update", "--yes"], &self.env(&[]))
    }

    /// Runs one that restarts nothing to its end.
    fn run(&self, args: &[&str]) -> Res<Ran> {
        self.run_of(&self.places.in_use("bazhen"), args, &[])
    }

    fn run_of(&self, cli: &Path, args: &[&str], more: &[(&str, &str)]) -> Res<Ran> {
        let env = self.env(more);
        let env: Vec<_> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        self.scene.run_of(cli, args, &env)
    }

    /// The verbs that the daemon's program of `version` was run with.
    fn calls(&self, version: &str) -> Vec<String> {
        let calls = fs::read_to_string(self.of(version).join("calls")).unwrap_or_default();
        let verb = |call: &str| call.split(' ').next().unwrap_or_default().to_owned();
        calls.lines().map(verb).collect()
    }

    fn is_told_to_stop(&self, run: &mut Running) -> Res<()> {
        waited(run, "stop", || !self.scene.daemon.calls(STOP).is_empty())
    }

    fn is_stopped(&mut self, run: &mut Running) -> Res<()> {
        self.is_told_to_stop(run)?;
        self.scene.daemon.stop();
        Ok(())
    }

    /// Has a daemon of `version` answer once that is started, and stay.
    fn runs(&mut self, run: &mut Running, version: &str) -> Res<()> {
        self.runs_as(run, version, version)
    }

    /// Has one that `says` it is another answer once `version` is started, and stay.
    fn runs_as(&mut self, run: &mut Running, version: &str, says: &str) -> Res<()> {
        waited(run, "start", || {
            self.calls(version).contains(&"start".to_owned())
        })?;
        self.answers_as(says)?;
        self.has(version, "up", "")
    }

    fn answers_as(&mut self, version: &str) -> Res<()> {
        self.scene.daemon_back(|d| {
            let says = health(json!({ "appVersion": version, "page": PAGE }));
            d.answer::<daemon::HealthResponse>(HEALTH, says)?
                .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
            Ok(())
        })
    }

    /// Has it be the service of a stand-in for systemd, which shows the service as `systemd` last said.
    #[cfg(target_os = "linux")]
    fn is_a_service(&self) -> Res<()> {
        let unit = self.scene.root.join(".config/systemd/user/bazhen.service");
        fs::create_dir_all(unit.parent().ok_or("no folder")?)?;
        let home = self.scene.home.display().to_string();
        Unit {
            program: self.places.in_use("bazhen").display().to_string(),
            env: vec![
                ("BAZHEN_HOME".into(), home),
                ("BAZHEN_PORT".into(), "7950".into()),
            ],
        }
        .write(&unit)?;
        self.tool("systemctl", SYSTEMD)?;
        self.systemd(RUNNING)
    }

    #[cfg(target_os = "linux")]
    fn systemd(&self, shows: &str) -> Res<()> {
        let bin = self.scene.root.join("bin");
        // A start has it run. Each in one step, as it is read meanwhile: an empty one says that it is stopped.
        for (name, shows) in [("show-started", RUNNING), ("show", shows)] {
            fs::write(bin.join("show-next"), shows)?;
            fs::rename(bin.join("show-next"), bin.join(name))?;
        }
        Ok(())
    }

    /// Waits until systemd was told to start it for the `nth` time.
    #[cfg(target_os = "linux")]
    fn is_started_by_systemd(&self, run: &mut Running, nth: usize) -> Res<()> {
        let calls = self.scene.root.join("bin/calls");
        waited(run, "start by systemd", || {
            let calls = fs::read_to_string(&calls).unwrap_or_default();
            calls.matches(" start bazhen.service").count() == nth
        })
    }

    /// Which version is in use, which was before it, and how the last update ended.
    fn stands(&self) -> (Option<String>, Option<String>, Option<Ended>) {
        (
            self.places.version_in_use(),
            before(&self.places),
            last_update(&self.places).map(|last| last.ended),
        )
    }
}

fn waited(run: &mut Running, what: &str, seen: impl Fn() -> bool) -> Res<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !seen() {
        assert!(run.still_running()?, "no {what}: {:?}", run.ended()?);
        assert!(Instant::now() < deadline, "no {what}");
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Puts the files of a Bazhen in `folder`, but for `bazhen`, the daemon's program a stand-in.
fn filled(folder: &Path) -> Res<()> {
    fs::create_dir_all(folder)?;
    for name in ["bazhen-daemon", "bazhen-holder", "bazhen-hook"] {
        let program = folder.join(name);
        fs::write(&program, STAND_IN)?;
        fs::set_permissions(program, fs::Permissions::from_mode(0o755))?;
    }
    Ok(fs::write(folder.join("licences.txt"), "all of them\n")?)
}

/// The same with its `bazhen`, which it gives.
fn unpacked(folder: &Path) -> Res<PathBuf> {
    filled(folder)?;
    let cli = folder.join("bazhen");
    fs::copy(CLI, &cli)?;
    Ok(cli)
}

/// What a daemon with one terminal says, whose holder speaks `protocol`.
fn terminals(protocol: &str) -> Value {
    let terminal = json!({ "terminalId": "term_1", "build": null, "protocol": [protocol] });
    let holder = json!({ "binary": null, "build": null, "reason": "x", "holders": [terminal] });
    doctor(json!({ "holder": holder }))
}

fn stand(
    in_use: &str,
    before: &str,
    ended: Option<Ended>,
) -> (Option<String>, Option<String>, Option<Ended>) {
    (Some(in_use.to_owned()), Some(before.to_owned()), ended)
}

#[test]
fn restarts_into_the_newest_once_its_own_program_says_that_it_can() -> Res<()> {
    let mut it = Updating::new()?;
    let changes = json!({ "version": "0.2.0", "database": "changes" });
    it.has("0.2.0", "fits", &fits(&changes))?;
    fs::create_dir_all(it.scene.home.join("data"))?;
    fs::write(it.scene.home.join("data/bazhen.db"), "small")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.2.0")?;
    let database =
        "It changes its database (1 MB) first, after a copy, which may take a minute or two.\n";
    assert_eq!(
        run.ended()?,
        done(&format!(
            "{HERE}{MOMENT}{database}{ITSELF}Bazhen 0.2.0 runs, at {PAGE}. {GO_BACK}"
        ))
    );
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Updated)));
    let twice = ["check", "fits", "check", "fits", "start"];
    assert_eq!(it.calls("0.2.0"), twice, "it looks again after the yes");
    assert_eq!(it.calls("0.1.0").len(), 0);
    assert!(!it.of("0.0.9").exists(), "only the one before is kept");
    let calls = fs::read_to_string(it.of("0.2.0").join("calls"))?;
    assert!(
        calls.lines().all(|call| call.contains(" port=7950 ")),
        "{calls}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn asks_at_a_terminal_and_holds_up_no_other_change_meanwhile() -> Res<()> {
    let it = Updating::new()?;
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of_at_terminal(&cli, &["update"], &it.env(&[]))?;
    run.printed("Restart now? [Y/n] ")?;
    assert!(Install::begin(&it.places).is_ok(), "it holds the install");
    run.feed("n\n")?;
    let ran = run.ended()?;
    let ready = "Not restarted. 0.2.0 is ready: run bazhen update again when it suits you.";
    assert_eq!(ran.code, 0);
    assert!(ran.stdout.contains(ready), "{}", ran.stdout);
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", None));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn takes_an_empty_line_for_a_no_where_terminals_would_be_lost() -> Res<()> {
    let it = Updating::new()?;
    it.has("0.2.0", "fits", &fits(&json!({ "holder": ["2.0"] })))?;
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of_at_terminal(&cli, &["update"], &it.env(&[]))?;
    run.printed("Restart all the same? [y/N] ")?;
    run.feed("\n")?;
    let ran = run.ended()?;
    assert!(ran.stdout.contains("Not restarted."), "{}", ran.stdout);
    assert!(!ran.stdout.contains("Restart now?"), "{}", ran.stdout);
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn goes_back_to_the_old_one_where_the_new_one_doesnt_start_and_status_says_so() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "fail-start", "it has no legs\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?,
        Ran {
            stdout: format!("{HERE}{MOMENT}{ITSELF}"),
            ..failed("it has no legs\n0.2.0 didn't start, so 0.1.0 runs again. Nothing was lost.\n")
        }
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::WentBack)));
    assert_eq!(it.calls("0.1.0"), ["put-back", "start"]);
    let status = it.run(&["status"])?.stdout;
    let line = "\nlast update: 0.2.0 didn't start, so 0.1.0 runs on\n";
    assert!(status.contains(line), "{status}");
    Ok(())
}

#[test]
fn has_the_old_one_put_the_new_copy_of_the_database_back_where_it_was_changed() -> Res<()> {
    let mut it = Updating::new()?;
    let data = it.scene.home.join("data");
    fs::create_dir_all(&data)?;
    let copy = |day: &str| data.join(format!("bazhen-before-upgrade-{day}T000000000Z.db"));
    fs::write(copy("20270101"), "an older one")?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    it.has("0.1.0", "put-back", r#"{"aside": "/data/aside.db"}"#)?;
    it.has("0.1.0", "hold-put-back", "")?;
    // As the stand-in is given it, which writes down only its verb.
    let script = STAND_IN.replace(
        "cd \"$(dirname",
        "[ \"$1\" = put-back ] && echo \"$2\" > \"$0.copy\"\ncd \"$(dirname",
    );
    let program = it.of("0.1.0").join("bazhen-daemon");
    fs::write(&program, script)?;
    let mut run = it.begin()?;
    // The new one would make them, which starts only once the old one has gone.
    it.is_told_to_stop(&mut run)?;
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::Begun)));
    for day in ["20270214", "20270215"] {
        fs::write(copy(day), "a new one")?;
    }
    it.scene.daemon.stop();
    waited(&mut run, "put-back", || {
        it.calls("0.1.0").contains(&"put-back".to_owned())
    })?;
    // Whoever starts Bazhen from here on starts the old one, also where this is cut short.
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::GoesBack)));
    let noted = last_update(&it.places).and_then(|last| last.copy);
    assert_eq!(noted, Some(copy("20270214").display().to_string()));
    fs::remove_file(it.of("0.1.0").join("hold-put-back"))?;
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "it broke\n0.2.0 didn't start, so 0.1.0 runs again. It has the database from before, and nothing \
         was lost. The one that 0.2.0 changed is /data/aside.db\n"
    );
    let given = fs::read_to_string(it.of("0.1.0").join("bazhen-daemon.copy"))?;
    assert_eq!(given.trim(), copy("20270214").display().to_string());
    assert_eq!(it.calls("0.1.0"), ["put-back", "start"]);
    Ok(())
}

#[test]
fn says_where_what_was_recorded_is_after_a_new_one_that_answered_and_then_ended() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.1.0", "put-back", r#"{"aside": "/data/aside.db"}"#)?;
    let mut run = it.begin()?;
    it.is_told_to_stop(&mut run)?;
    let data = it.scene.home.join("data");
    fs::create_dir_all(&data)?;
    fs::write(
        data.join("bazhen-before-upgrade-20270214T000000000Z.db"),
        "",
    )?;
    it.scene.daemon.stop();
    it.runs(&mut run, "0.2.0")?;
    // Its page is asked for only where it stays.
    thread::sleep(Duration::from_secs(1));
    it.scene.daemon.stop();
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "It answered, then ended.\n0.2.0 ended right after its start, so 0.1.0 runs again. It has the \
         database from before; what was recorded in those seconds is in /data/aside.db\n"
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::WentBack)));
    let status = it.run(&["status"])?.stdout;
    let line = "\nlast update: 0.2.0 ended right after its start, so 0.1.0 runs on\n";
    assert!(status.contains(line), "{status}");
    Ok(())
}

#[test]
fn waits_for_a_new_one_that_is_slow_and_holds_its_lock() -> Res<()> {
    let mut it = Updating::new()?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    waited(&mut run, "start", || {
        it.calls("0.2.0").contains(&"start".to_owned())
    })?;
    // Its start is over, and nothing answers, as while it changes a big database.
    let lock = hold_lock(&it.scene.socket)?;
    it.has("0.2.0", "up", "")?;
    thread::sleep(Duration::from_millis(500));
    assert!(run.still_running()?, "{:?}", run.ended()?);
    assert!(it.calls("0.1.0").is_empty(), "the old one isn't started");
    it.runs(&mut run, "0.2.0")?;
    let ran = run.ended()?;
    drop(lock);
    assert_eq!(
        ran,
        done(&format!(
            "{HERE}{MOMENT}{ITSELF}Bazhen 0.2.0 runs, at {PAGE}. {GO_BACK}"
        ))
    );
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Updated)));
    Ok(())
}

/// Each try opens the database, so nothing is put back while systemd has one left.
#[cfg(target_os = "linux")]
#[test]
fn goes_back_only_once_the_service_starts_a_new_one_that_crashes_no_more() -> Res<()> {
    let mut it = Updating::new()?;
    it.is_a_service()?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.is_started_by_systemd(&mut run, 1)?;
    it.answers_as("0.2.0")?;
    thread::sleep(Duration::from_secs(1));
    it.systemd(RESTARTING)?;
    it.scene.daemon.stop();
    thread::sleep(Duration::from_millis(1500));
    assert!(run.still_running()?, "{:?}", run.ended()?);
    let stands = it.stands();
    assert_eq!(stands.0.as_deref(), Some("0.2.0"), "systemd may start it");
    it.systemd(GAVE_UP)?;
    it.is_started_by_systemd(&mut run, 2)?;
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.1.0"));
    it.systemd(RUNNING)?;
    it.answers_as("0.1.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "It answered, then ended.\n0.2.0 ended right after its start, so 0.1.0 runs again. Nothing was \
         lost.\n"
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::WentBack)));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn takes_a_new_one_that_crashed_and_that_its_service_then_kept_up() -> Res<()> {
    let mut it = Updating::new()?;
    it.is_a_service()?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.is_started_by_systemd(&mut run, 1)?;
    it.answers_as("0.2.0")?;
    thread::sleep(Duration::from_secs(1));
    it.systemd(RESTARTING)?;
    it.scene.daemon.stop();
    thread::sleep(Duration::from_millis(500));
    it.answers_as("0.2.0")?;
    it.systemd(RUNNING)?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "{HERE}{MOMENT}{ITSELF}Bazhen 0.2.0 runs, at {PAGE}. {GO_BACK}"
        ))
    );
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Updated)));
    let calls = fs::read_to_string(it.scene.root.join("bin/calls"))?;
    let starts = calls.matches(" start bazhen.service").count();
    assert_eq!(starts, 1, "a second start would count its tries anew");
    Ok(())
}

#[test]
fn says_which_one_runs_where_something_else_started_another_meanwhile() -> Res<()> {
    let mut it = Updating::new()?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs_as(&mut run, "0.2.0", "0.3.0")?;
    assert_eq!(
        run.ended()?,
        Ran {
            stdout: format!("{HERE}{MOMENT}{ITSELF}"),
            ..failed(
                "Bazhen 0.3.0 runs, not 0.2.0, which is installed: something else started it. To restart \
                 into 0.2.0: bazhen restart\n"
            )
        }
    );
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Begun)));

    let mut it = Updating::new()?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs_as(&mut run, "0.1.0", "0.3.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "it broke\n0.2.0 didn't start. 0.1.0 is installed again, but Bazhen 0.3.0 runs: something else \
         started it. Nothing was lost. To restart into 0.1.0: bazhen restart\n"
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::GoesBack)));
    Ok(())
}

/// The new one doesn't start, and somebody's Bazhen has the locks as the old one is to look after its
/// database: the update at that point, and the lock.
fn held_on_the_way_back() -> Res<(Updating, Running, fs::File)> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    it.has("0.1.0", "hold-put-back", "")?;
    it.has("0.1.0", "fail-put-back", "another daemon holds it\n")?;
    it.has("0.1.0", "code-put-back", "75")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    waited(&mut run, "put-back", || {
        it.calls("0.1.0").contains(&"put-back".to_owned())
    })?;
    let lock = hold_lock(&it.scene.socket)?;
    fs::remove_file(it.of("0.1.0").join("hold-put-back"))?;
    // It is slow to answer.
    thread::sleep(Duration::from_millis(500));
    assert!(run.still_running()?, "{:?}", run.ended()?);
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.1.0"));
    Ok((it, run, lock))
}

#[test]
fn follows_the_one_that_runs_where_a_bazhen_was_started_on_the_way_back() -> Res<()> {
    let (mut it, mut run, _lock) = held_on_the_way_back()?;
    it.answers_as("0.1.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "it broke\n0.2.0 didn't start, so 0.1.0 runs again. Nothing was lost.\n"
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::WentBack)));
    assert_eq!(it.calls("0.1.0"), ["put-back"], "it runs already");

    let (mut it, mut run, _lock) = held_on_the_way_back()?;
    it.answers_as("0.2.0")?;
    let ran = run.ended()?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, "it broke\n"));
    assert!(
        ran.stdout
            .ends_with(&format!("Bazhen 0.2.0 runs, at {PAGE}. {GO_BACK}"))
    );
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Updated)));
    Ok(())
}

#[test]
fn tries_the_way_back_once_more_and_then_says_who_is_in_its_way() -> Res<()> {
    let (mut it, mut run, lock) = held_on_the_way_back()?;
    for name in ["fail-put-back", "code-put-back"] {
        fs::remove_file(it.of("0.1.0").join(name))?;
    }
    drop(lock);
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?.stderr,
        "it broke\n0.2.0 didn't start, so 0.1.0 runs again. Nothing was lost.\n"
    );
    assert_eq!(it.calls("0.1.0"), ["put-back", "put-back", "start"]);

    let (it, mut run, lock) = held_on_the_way_back()?;
    it.has("0.1.0", "hold-put-back", "")?;
    drop(lock);
    waited(&mut run, "second put-back", || it.calls("0.1.0").len() == 2)?;
    let _lock = hold_lock(&it.scene.socket)?;
    fs::remove_file(it.of("0.1.0").join("hold-put-back"))?;
    let lock = format!("{}.lock", it.scene.socket.display());
    assert_eq!(
        run.ended()?.stderr,
        format!(
            "it broke\n0.2.0 didn't start, and whether 0.1.0 can run again isn't known: A Bazhen holds \
             {lock} and doesn't answer. bazhen status says what runs.\n"
        )
    );
    assert_eq!(it.calls("0.1.0"), ["put-back", "put-back"]);
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::GoesBack)));
    Ok(())
}

const STAYS_DOWN: &str = "0.2.0 didn't start, and the way back to 0.1.0 failed. Nothing was lost. Bazhen isn't \
     running; agents and shells run on. Once that is put right: bazhen start\nTo go back then: bazhen \
     rollback\n";

#[test]
fn leaves_the_new_one_in_use_where_the_old_one_cant_have_its_database_back() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    it.has("0.1.0", "fail-put-back", "the disk is full\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    assert_eq!(
        run.ended()?.stderr,
        format!("it broke\nthe disk is full\n{STAYS_DOWN}")
    );
    // The next start is the new one's, whose database it is.
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Down)));
    assert_eq!(it.calls("0.1.0"), ["put-back"]);
    Ok(())
}

#[test]
fn stops_nothing_where_it_cant_write_down_that_it_begins() -> Res<()> {
    let it = Updating::new()?;
    it.has_no_room_for_notes()?;
    let ran = it.run(&["update", "--yes"])?;
    assert!(
        ran.stderr.contains("turned.json can't be written: ")
            && ran
                .stderr
                .ends_with("\nNothing was changed; 0.1.0 runs on.\n"),
        "{ran:?}"
    );
    assert_eq!(ran.code, 1);
    assert!(!ran.stdout.contains(ITSELF), "nothing goes on: {ran:?}");
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.1.0"));
    Ok(())
}

#[test]
fn leaves_the_new_one_in_use_also_without_room_to_write_that_down() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "hold-start", "")?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    it.has("0.1.0", "fail-put-back", "the disk is full\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    waited(&mut run, "start", || {
        it.calls("0.2.0").contains(&"start".to_owned())
    })?;
    it.has_no_room_for_notes()?;
    fs::remove_file(it.of("0.2.0").join("hold-start"))?;
    assert_eq!(
        run.ended()?.stderr,
        format!("it broke\nthe disk is full\n{STAYS_DOWN}")
    );
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.2.0"));
    Ok(())
}

#[test]
fn has_the_new_one_in_use_that_runs_after_all_also_without_room_to_write_that_down() -> Res<()> {
    let (mut it, mut run, _lock) = held_on_the_way_back()?;
    it.has_no_room_for_notes()?;
    it.answers_as("0.2.0")?;
    assert_eq!(run.ended()?.code, 0);
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.2.0"));
    assert!(it.of("0.2.0").join("bazhen-daemon").exists());
    Ok(())
}

#[test]
fn keeps_the_folder_of_the_one_that_runs_where_the_link_cant_be_turned_to_it() -> Res<()> {
    let (mut it, mut run, _lock) = held_on_the_way_back()?;
    let may = |mode| fs::set_permissions(&it.places.root, fs::Permissions::from_mode(mode));
    may(0o555)?;
    let answers = it.answers_as("0.2.0");
    let ended = run.ended();
    let may = |mode| fs::set_permissions(&it.places.root, fs::Permissions::from_mode(mode));
    may(0o755)?;
    answers?;
    assert_eq!(ended?.code, 0);
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.1.0"));
    assert!(it.of("0.2.0").join("bazhen-daemon").exists());
    Ok(())
}

#[test]
fn says_of_one_that_was_cut_short_before_it_was_tried_no_more_than_that() -> Res<()> {
    let it = Updating::new()?;
    it.scene
        .daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    let says = health(json!({ "appVersion": "0.1.0" }));
    it.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, says)?;
    let begun = Update {
        from: "0.1.0".to_owned(),
        to: "0.2.0".to_owned(),
        ended: Ended::Begun,
        copy: None,
        answered: false,
        asked: false,
        untouched: None,
    };
    Install::begin(&it.places)?.note(Some(&begun))?;
    let status = it.run(&["status"])?.stdout;
    assert!(
        status.contains("\nlast update: that to 0.2.0 isn't finished, or was cut short\n"),
        "{status}"
    );
    it.has("0.2.0", "fail-check", "line 3 is wrong\n")?;
    let update = it.run(&["update", "--yes"])?.stdout;
    assert!(
        update.contains("\nThe last time it was cut short.\n"),
        "{update}"
    );
    Ok(())
}

/// An update whose way back to 0.1.0 was cut short once the link was turned: nothing runs, and 0.1.0 can't
/// open the database.
fn cut_short_on_the_way_back(answered: bool) -> Res<(Updating, String)> {
    let mut it = Updating::new()?;
    it.scene.daemon.stop();
    let copy = it.scene.home.join("data/the-copy.db").display().to_string();
    let last = Update {
        from: "0.1.0".to_owned(),
        to: "0.2.0".to_owned(),
        ended: Ended::GoesBack,
        copy: Some(copy.clone()),
        answered,
        asked: false,
        untouched: None,
    };
    Install::begin(&it.places)?.note(Some(&last))?;
    let too_new = json!({ "version": "0.1.0", "database": "tooNew" });
    it.has("0.1.0", "fits", &fits(&too_new))?;
    Ok((it, copy))
}

#[test]
fn finishes_a_way_back_that_was_cut_short_and_asks_nobody_for_the_newest() -> Res<()> {
    let (mut it, copy) = cut_short_on_the_way_back(true)?;
    it.has("0.1.0", "put-back", r#"{"aside": "/data/aside.db"}"#)?;
    // As the stand-in is given it, which writes down only its verb.
    let script = STAND_IN.replace(
        "cd \"$(dirname",
        "[ \"$1\" = put-back ] && echo \"$2\" > \"$0.copy\"\ncd \"$(dirname",
    );
    fs::write(it.of("0.1.0").join("bazhen-daemon"), script)?;
    let mut run = it.begin()?;
    it.runs(&mut run, "0.1.0")?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "The way back from 0.2.0 to 0.1.0 was cut short.\nBazhen 0.1.0 runs again, at {PAGE}. It has \
             the database from before; what was recorded in those seconds is in /data/aside.db\n"
        ))
    );
    let given = fs::read_to_string(it.of("0.1.0").join("bazhen-daemon.copy"))?;
    assert_eq!(given.trim(), copy);
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::WentBack)));
    assert!(!it.was_asked(), "it needs no network");
    assert_eq!(it.calls("0.2.0"), Vec::<String>::new());
    Ok(())
}

#[test]
fn leads_to_the_new_one_again_where_the_way_back_cant_be_finished_either() -> Res<()> {
    let (it, _) = cut_short_on_the_way_back(false)?;
    it.has("0.1.0", "fail-put-back", "the disk is full\n")?;
    let ran = it.run(&["update", "--yes"])?;
    assert_eq!(ran.stderr, format!("the disk is full\n{STAYS_DOWN}"));
    assert_eq!(ran.code, 1);
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", Some(Ended::Down)));
    Ok(())
}

#[test]
fn finishes_nothing_where_the_old_one_can_start_or_the_link_was_never_turned() -> Res<()> {
    let (it, _) = cut_short_on_the_way_back(false)?;
    it.has("0.1.0", "fits", &fits(&json!({ "version": "0.1.0" })))?;
    let is_finished =
        |ran: Ran| ran.stdout.contains("cut short") || ran.stderr.contains("cut short");
    assert!(!is_finished(it.run(&["status"])?), "it can start");
    it.newest("0.1.0")?;
    let update = it.run(&["update", "--yes"])?;
    assert_eq!(update, done("Bazhen 0.1.0 is the newest.\n"));

    let (it, _) = cut_short_on_the_way_back(false)?;
    Install::begin(&it.places)?.turn("0.2.0")?;
    assert!(!is_finished(it.run(&["status"])?));
    assert!(!is_finished(it.run(&["update", "--yes"])?));
    assert_eq!(it.calls("0.1.0"), Vec::<String>::new());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn asks_before_it_finishes_a_way_back() -> Res<()> {
    let (it, _) = cut_short_on_the_way_back(false)?;
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of_at_terminal(&cli, &["update"], &it.env(&[]))?;
    run.printed("Finish it, and start 0.1.0? [Y/n] ")?;
    run.feed("n\n")?;
    let ran = run.ended()?;
    assert!(
        ran.stdout.contains("Nothing was changed."),
        "{}",
        ran.stdout
    );
    assert_eq!(it.calls("0.1.0"), ["fits"]);
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::GoesBack)));
    Ok(())
}

#[test]
fn says_how_to_finish_a_way_back_where_a_start_fails_or_nothing_runs() -> Res<()> {
    let (it, _) = cut_short_on_the_way_back(false)?;
    let finish = "The way back from 0.2.0 to 0.1.0 was cut short. To finish it: bazhen update\n";
    it.has("0.1.0", "fail-start", "a newer build changed it\n")?;
    assert_eq!(
        it.run(&["start"])?,
        failed(&format!("a newer build changed it\n{finish}"))
    );
    assert_eq!(
        it.run(&["status"])?,
        Ran {
            code: 3,
            ..failed(&format!("bazhen is not running. {finish}"))
        }
    );
    let doctor = it.run(&["doctor"])?.stdout;
    assert!(doctor.contains(&format!("\n{finish}")), "{doctor}");
    Ok(())
}

#[test]
fn tells_an_agent_that_only_the_person_can_finish_a_way_back() -> Res<()> {
    let (it, _) = cut_short_on_the_way_back(false)?;
    it.has("0.1.0", "fail-start", "a newer build changed it\n")?;
    let ask = "The way back from 0.2.0 to 0.1.0 was cut short. Only the person can finish it: ask them.\n";
    let cli = it.places.in_use("bazhen");
    for verb in ["start", "status", "doctor"] {
        let ran = it.run_of(&cli, &[verb], &[("BAZHEN_AGENT_ID", AGENT)])?;
        let said = ran.stdout + &ran.stderr;
        assert!(said.contains(ask), "{verb}: {said}");
        assert!(!said.contains("bazhen update"), "{verb}: {said}");
    }
    Ok(())
}

#[test]
fn a_start_from_a_version_that_isnt_in_use_says_which_one_is() -> Res<()> {
    let it = Updating::new()?;
    it.has("0.2.0", "up", "")?;
    let of_another = it.run_of(&it.of("0.2.0").join("bazhen"), &["start"], &[])?;
    assert_eq!(
        of_another,
        Ran {
            stderr: "This is Bazhen 0.2.0, but 0.1.0 is the one in use, and that is what starts.\n"
                .to_owned(),
            ..done("bazhen is running at a page\n")
        }
    );
    it.has("0.1.0", "up", "")?;
    assert_eq!(it.run(&["start"])?, done("bazhen is running at a page\n"));
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn asks_again_where_what_it_said_no_longer_holds_after_the_yes() -> Res<()> {
    let mut it = Updating::new()?;
    let cli = it.places.in_use("bazhen");
    let mut run = it
        .scene
        .start_of_at_terminal(&cli, &["update"], &it.env(&[]))?;
    run.printed("Restart now? [Y/n] ")?;
    // A terminal that it can't go on with was opened while the question waited.
    it.scene
        .daemon
        .answer::<daemon::DoctorResponse>(DOCTOR, terminals("2.0"))?;
    run.feed("y\n")?;
    run.printed("Restart all the same? [y/N] ")?;
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    it.scene
        .daemon
        .answer::<daemon::DoctorResponse>(DOCTOR, terminals("1.2"))?;
    run.feed("y\ny\n")?;
    waited(&mut run, "third look", || it.calls("0.2.0").len() == 6)?;
    run.feed("y\n")?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.2.0")?;
    let said = run.ended()?.stdout;
    assert_eq!(said.matches("Meanwhile something changed here.").count(), 2);
    assert_eq!(said.matches("Restart now? [Y/n]").count(), 3, "{said}");
    Ok(())
}

#[test]
fn stops_nothing_where_the_disk_has_no_room_to_change_the_database() -> Res<()> {
    let it = Updating::new()?;
    let changes = json!({ "version": "0.2.0", "database": "changes" });
    it.has("0.2.0", "fits", &fits(&changes))?;
    let data = it.scene.home.join("data");
    fs::create_dir_all(&data)?;
    // It only says that it is so big.
    fs::File::create(data.join("bazhen.db"))?.set_len(8 << 40)?;
    let ran = it.run(&["update", "--yes"])?;
    let needs = format!(
        "0.2.0 needs about 17592.1 GB free in {} to change its database, and there is ",
        data.display()
    );
    assert!(ran.stderr.starts_with(&needs), "{ran:?}");
    assert!(
        ran.stderr
            .ends_with(" Nothing was changed; 0.1.0 runs on.\n"),
        "{ran:?}"
    );
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn keeps_nothing_in_mind_of_an_update_whose_stop_was_refused() -> Res<()> {
    let it = Updating::new()?;
    it.scene
        .daemon
        .raw(STOP, 409, r#"{"error":"busy","message":"not now"}"#);
    let ran = it.run(&["update", "--yes"])?;
    assert_ne!(ran.code, 0);
    assert_eq!(it.scene.daemon.calls(STOP).len(), 1);
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", None));
    Ok(())
}

#[test]
fn moves_nothing_where_the_link_cant_be_turned_back() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "hold-start", "")?;
    it.has("0.2.0", "fail-start", "it broke\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    waited(&mut run, "start", || {
        it.calls("0.2.0").contains(&"start".to_owned())
    })?;
    let may = |mode| fs::set_permissions(&it.places.root, fs::Permissions::from_mode(mode));
    may(0o555)?;
    fs::remove_file(it.of("0.2.0").join("hold-start"))?;
    let said = run.ended()?.stderr;
    may(0o755)?;
    assert!(
        said.starts_with("it broke\n") && said.ends_with(STAYS_DOWN),
        "{said}"
    );
    assert_eq!(it.places.version_in_use().as_deref(), Some("0.2.0"));
    assert_eq!(it.calls("0.1.0"), Vec::<String>::new());
    Ok(())
}

#[test]
fn says_both_reasons_where_neither_starts() -> Res<()> {
    let mut it = Updating::new()?;
    it.has("0.2.0", "fail-start", "the new one's reason\n")?;
    it.has("0.1.0", "fail-start", "the old one's reason\n")?;
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    assert_eq!(
        run.ended()?.stderr,
        "the new one's reason\nthe old one's reason\n0.2.0 didn't start, and 0.1.0 didn't start either. \
         Nothing was lost.\nBazhen isn't running. Agents and shells run on. bazhen start tries again.\n"
    );
    assert_eq!(it.stands(), stand("0.1.0", "0.0.9", Some(Ended::Down)));
    Ok(())
}

#[test]
fn stops_nothing_where_the_new_one_couldnt_go_on_with_what_is_here() -> Res<()> {
    let it = Updating::new()?;
    let stays = |stdout: &str, stderr: &str| -> Res<()> {
        let ran = it.run(&["update", "--yes"])?;
        let stdout = format!("{HERE}{stdout}");
        assert_eq!(
            ran,
            Ran {
                stdout,
                ..failed(stderr)
            }
        );
        assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
        assert_eq!(it.stands(), stand("0.1.0", "0.0.9", None));
        Ok(())
    };
    let fitting = |over: Value| it.has("0.2.0", "fits", &fits(&over));
    it.has("0.2.0", "fail-check", "line 3 is wrong\n")?;
    stays(
        "",
        "line 3 is wrong\n0.2.0 can't start with that. Nothing was changed; 0.1.0 runs on.\n",
    )?;
    fs::remove_file(it.of("0.2.0").join("fail-check"))?;
    it.has("0.2.0", "fail-fits", "it can't be read\n")?;
    stays(
        "",
        "it can't be read\n0.2.0 can't tell whether it can go on with what is here. Nothing was changed; \
         0.1.0 runs on.\n",
    )?;
    fs::remove_file(it.of("0.2.0").join("fail-fits"))?;
    fitting(json!({ "version": "0.3.0" }))?;
    stays(
        "",
        "What came as 0.2.0 says that it is 0.3.0. Nothing was changed; 0.1.0 runs on.\n",
    )?;
    fitting(json!({ "database": "tooNew" }))?;
    stays(
        "",
        "0.2.0 can't open the database: a newer Bazhen changed it. Nothing was changed; 0.1.0 runs on.\n",
    )?;
    fitting(json!({ "database": "sideways" }))?;
    stays(
        "",
        "0.2.0 says of the database what 0.1.0 doesn't know: sideways. Nothing was changed; 0.1.0 runs \
         on.\n",
    )
}

#[test]
fn says_by_its_exit_code_that_the_new_one_would_lose_an_open_terminal() -> Res<()> {
    let it = Updating::new()?;
    it.has("0.2.0", "fits", &fits(&json!({ "holder": ["2.0"] })))?;
    assert_eq!(
        it.run(&["update", "--yes"])?,
        Ran {
            code: 6,
            stdout: format!(
                "{HERE}0.2.0 can't go on with these terminals, and what runs in them would be lost:\n  \
                 term_1\n"
            ),
            stderr: "--yes doesn't answer that. Not restarted; 0.1.0 runs on.\n".to_owned(),
        }
    );
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn says_that_nothing_is_newer_or_why_it_doesnt_know() -> Res<()> {
    let it = Updating::new()?;
    it.newest("0.1.0")?;
    assert_eq!(
        it.run(&["update", "--yes"])?,
        done("Bazhen 0.1.0 is the newest.\n")
    );
    // No beta for who has none.
    it.newest("0.2.0-beta.1")?;
    assert_eq!(
        it.run(&["update", "--yes"])?,
        done("Bazhen 0.1.0 is the newest.\n")
    );
    it.tool("curl", "#!/bin/sh\nprintf '\\n000 ' >&2\nexit 6\n")?;
    assert_eq!(
        it.run(&["update", "--yes"])?,
        failed(
            "The newest version isn't known: GitHub couldn't be reached (curl's error 6). Nothing was \
             changed.\n"
        )
    );
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn puts_it_in_place_and_starts_nothing_where_this_bazhen_doesnt_run() -> Res<()> {
    let mut it = Updating::new()?;
    it.started(Path::new("/opt/other/bazhen-daemon"));
    assert_eq!(
        it.run(&["update", "--yes"])?,
        done(&format!(
            "{HERE}0.2.0 is in place. The Bazhen that runs is another one, in /opt/other, and was left \
             alone.\n"
        ))
    );
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    assert_eq!(it.stands(), stand("0.2.0", "0.1.0", None));
    Install::begin(&it.places)?.turn("0.1.0")?;
    it.scene.daemon.stop();
    assert_eq!(
        it.run(&["update", "--yes"])?,
        done(&format!(
            "{HERE}Bazhen 0.2.0 is in place. It isn't running; bazhen start starts it.\n"
        ))
    );
    assert_eq!(it.calls("0.2.0"), ["check", "fits"]);
    Ok(())
}

#[test]
fn offers_the_restart_into_another_version_that_is_installed_and_asks_nobody_for_the_newest()
-> Res<()> {
    let mut it = Updating::new()?;
    Install::begin(&it.places)?.turn("0.2.0")?;
    let status = it
        .scene
        .daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})));
    status?;
    answers(&it.scene.daemon, "0.1.0");
    let mut run = it.begin()?;
    it.is_stopped(&mut run)?;
    it.runs(&mut run, "0.2.0")?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "Bazhen 0.2.0 is installed, and 0.1.0 still runs.\nbazhen restarted, 0.2.0 in place of 0.1.0, \
             at {PAGE}; agents and shells keep running\n"
        ))
    );
    assert!(!it.was_asked());
    Ok(())
}

#[test]
fn restarts_into_no_older_one_that_cant_open_the_database() -> Res<()> {
    let it = Updating::new()?;
    answers(&it.scene.daemon, "0.2.0");
    let too_new = json!({ "version": "0.1.0", "database": "tooNew" });
    it.has("0.1.0", "fits", &fits(&too_new))?;
    assert_eq!(
        it.run(&["update", "--yes"])?,
        failed(
            "Bazhen 0.1.0 is installed, but 0.2.0 changed the database, and 0.1.0 can't open it. Nothing was \
             changed; 0.2.0 runs on.\nTo go back all the same, and lose what was recorded since: bazhen docs \
             upgrades\n"
        )
    );
    assert!(!it.was_asked());
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn is_for_a_person_who_can_be_asked_and_for_an_install_that_is_known() -> Res<()> {
    let it = Updating::new()?;
    let cli = it.places.in_use("bazhen");
    let person = "Only the person can do that: ask them.\n";
    assert_eq!(
        it.run_of(&cli, &["update", "--yes"], &[("BAZHEN_AGENT_ID", AGENT)])?,
        failed(person)
    );
    // The second process's own word is no way round it.
    assert_eq!(
        it.run_of(
            &cli,
            &["update", "run", "0.2.0"],
            &[("BAZHEN_AGENT_ID", AGENT)]
        )?,
        failed(person)
    );
    assert_eq!(
        it.run(&["update"])?,
        failed(
            "This asks before it restarts Bazhen, and there is no terminal to ask in. Nothing was changed. \
             To go without asking: --yes\n"
        )
    );
    let elsewhere = it.scene.root.join("elsewhere");
    let cli = unpacked(&elsewhere)?;
    let said = |by: Option<&str>| -> Res<String> {
        let file = elsewhere.join("install.json");
        match by {
            Some(by) => fs::write(file, json!({ "by": by }).to_string())?,
            None => fs::remove_file(file)?,
        }
        let ran = it.run_of(&cli, &["update", "--yes"], &[])?;
        assert_eq!(ran.code, 1);
        Ok(ran.stderr)
    };
    assert_eq!(
        said(Some("archive"))?,
        "This Bazhen runs from the folder it was unpacked to. ./bazhen install puts it where bazhen update \
         looks after it.\n"
    );
    let unknown = "Who installed this Bazhen isn't known, so it can't be updated by itself. The newest is \
                   at https://github.com/inkless/bazhen/releases/latest\n";
    assert_eq!([said(None)?, said(Some("bazhen"))?], [unknown, unknown]);
    let built = unpacked(&it.scene.root.join("target/release"))?;
    let checkout = it.run_of(&built, &["update", "--yes"], &[])?;
    assert!(
        checkout
            .stderr
            .starts_with("This Bazhen is built from a checkout, in "),
        "{}",
        checkout.stderr
    );
    assert!(!it.was_asked());
    Ok(())
}

/// Where a Homebrew of the scene's has Bazhen, by the path that lasts; its `brew` upgrades to 0.2.0.
fn brewed(it: &Updating) -> Res<PathBuf> {
    let prefix = it.scene.root.canonicalize()?.join("brew");
    let cellar = prefix.join("Cellar/bazhen");
    for version in ["0.1.0", "0.2.0"] {
        let folder = cellar.join(version).join("libexec");
        unpacked(&folder)?;
        fs::write(folder.join("install.json"), r#"{"by": "homebrew"}"#)?;
        fs::write(folder.join("fits"), fits(&json!({ "version": version })))?;
        fs::write(folder.join("start"), "bazhen is running at a page\n")?;
    }
    fs::create_dir_all(prefix.join("opt"))?;
    symlink(cellar.join("0.1.0"), prefix.join("opt/bazhen"))?;
    it.tool(
        "brew",
        &format!(
            "#!/bin/sh\necho \"brew $*\"\ncd '{}' || exit 1\nln -sfn ../Cellar/bazhen/0.2.0 opt/bazhen\n\
             rm -r Cellar/bazhen/0.1.0\n",
            prefix.display()
        ),
    )?;
    let lasting = prefix.join("opt/bazhen/libexec");
    it.started(&lasting.join("bazhen-daemon"));
    Ok(lasting)
}

#[test]
fn has_homebrew_upgrade_what_it_installed_and_the_new_one_restart() -> Res<()> {
    let mut it = Updating::new()?;
    let lasting = brewed(&it)?;
    let mut run = it
        .scene
        .start_of(&lasting.join("bazhen"), &["update", "--yes"], &it.env(&[]))?;
    it.is_stopped(&mut run)?;
    waited(&mut run, "start", || {
        fs::read_to_string(lasting.join("calls")).is_ok_and(|calls| calls.contains("\nstart "))
    })?;
    it.scene.daemon_back(|d| {
        let says = health(json!({ "appVersion": "0.2.0", "page": PAGE }));
        d.answer::<daemon::HealthResponse>(HEALTH, says)?;
        Ok(())
    })?;
    fs::write(lasting.join("up"), "")?;
    assert_eq!(
        run.ended()?,
        done(&format!(
            "Bazhen 0.2.0 is here. You have 0.1.0, installed by Homebrew.\n  One press less.\nThis runs: \
             brew upgrade bazhen\nbrew upgrade bazhen\nbazhen restarted, 0.2.0 in place of 0.1.0, at {PAGE}; \
             agents and shells keep running\n"
        ))
    );
    Ok(())
}

#[test]
fn restarts_nothing_where_the_package_manager_brought_nothing_newer() -> Res<()> {
    let it = Updating::new()?;
    let folder = it.scene.root.canonicalize()?.join("node/bazhen");
    let cli = unpacked(&folder)?;
    fs::write(folder.join("install.json"), r#"{"by": "npm"}"#)?;
    fs::write(folder.join("fits"), fits(&json!({ "version": "0.1.0" })))?;
    it.started(&folder.join("bazhen-daemon"));
    let head = "Bazhen 0.2.0 is here. You have 0.1.0, installed by npm.\n  One press less.\nThis runs: npm \
                install -g bazhen@latest\n";
    let update = || it.run_of(&cli, &["update", "--yes"], &[]);
    it.tool("npm", "#!/bin/sh\nexit 0\n")?;
    assert_eq!(
        update()?,
        done(&format!(
            "{head}npm has no newer one yet, or put it in the folder of another Node. Nothing was \
             restarted.\n"
        ))
    );
    it.tool("npm", "#!/bin/sh\nexit 7\n")?;
    let with = |stderr: &str| Ran {
        stdout: head.to_owned(),
        ..failed(stderr)
    };
    assert_eq!(
        update()?,
        with("npm install -g bazhen@latest failed (exit 7). Bazhen 0.1.0 runs on.\n")
    );
    // What the stand-ins need alone on the PATH, so that this computer's npm isn't found.
    let bin = it.scene.root.join("bin");
    fs::remove_file(bin.join("npm"))?;
    for tool in ["/bin/cat", "/usr/bin/dirname"] {
        let name = Path::new(tool).file_name().ok_or("no name")?;
        symlink(tool, bin.join(name))?;
    }
    let path = bin.display().to_string();
    assert_eq!(
        it.run_of(&cli, &["update", "--yes"], &[("PATH", &path)])?,
        with(
            "npm isn't found here. Run this yourself, then bazhen restart: npm install -g bazhen@latest\n"
        )
    );
    assert_eq!(it.scene.daemon.calls(STOP).len(), 0);
    Ok(())
}

#[test]
fn status_and_doctor_say_that_another_version_is_installed_than_runs() -> Res<()> {
    let it = Updating::new()?;
    it.scene
        .daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    let says = health(json!({ "appVersion": "0.1.0" }));
    it.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, says)?;
    let at = doctor(json!({ "appVersion": "0.1.0" }));
    it.scene
        .daemon
        .answer::<daemon::DoctorResponse>(DOCTOR, at)?;
    let line = "\ninstalled: 0.2.0, which the next start brings: bazhen restart\n";
    let say = |verb: &str| -> Res<bool> { Ok(it.run(&[verb])?.stdout.contains(line)) };
    assert_eq!([say("status")?, say("doctor")?], [false; 2]);
    Install::begin(&it.places)?.turn("0.2.0")?;
    assert_eq!([say("status")?, say("doctor")?], [true; 2]);
    it.started(Path::new("/opt/other/bazhen-daemon"));
    assert_eq!([say("status")?, say("doctor")?], [false; 2]);
    Ok(())
}
