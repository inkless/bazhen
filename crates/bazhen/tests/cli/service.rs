//! `bazhen service`, and `start` and `stop` where the service is installed: what each has systemd
//! do, what it writes, and what it says. `systemctl` and `loginctl` are stand-ins on the CLI's PATH
//! that write down each call and answer from files, so nothing here reaches this computer's systemd.
//! The real one runs in CI's containment job (`crates/bazhen-daemon-bin/tests/service.rs`).

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::{agents, daemon};
use serde_json::json;

use crate::support::fixtures::{AGENT, doctor, health};
use crate::support::{FakeDaemon, Ran, Res, Running, Scene, cli_beside, hold_lock};

const HEALTH: &str = "GET /v1/health";
const STOP: &str = "POST /v1/daemon/stop";
const PAGE: &str = "http://127.0.0.1:7900";
const INSTALLED: &str = "Bazhen now starts with this computer, as a service of your account.\n";
const RESTARTED: &str =
    "It was running, so it was restarted as that service. Your agents and shells run on.\n";
const NOT_LINGERING: &str =
    "One thing is missing: this computer starts your services only when you log in,
and ends them after you log out. \"Lingering\" changes that. It counts for your
whole account, not only for Bazhen.
";

/// What stands in for `systemctl` and `loginctl`: it writes its arguments to `calls`, fails with
/// what `fail-<verb>` holds, answers `show` from the file of that name, where `@FILE@` is the unit
/// systemd would read, and at a start puts `show-started` in its place.
pub(super) const STAND_IN: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
echo "$(basename "$0") $*" >> calls
verb=
for word in "$@"; do case $word in -*) ;; *) verb=$word; break ;; esac; done
[ -f "fail-$verb" ] && { cat "fail-$verb" >&2; exit 1; }
case $verb in
show)
    file=
    for at in runtime .config; do
        [ -e "$PWD/../$at/systemd/user/bazhen.service" ] && file=$PWD/../$at/systemd/user/bazhen.service
    done
    while read -r line; do
        [ "$line" = "FragmentPath=@FILE@" ] && line="FragmentPath=$file"
        echo "$line"
    done < show
    ;;
start) [ -f show-started ] && cp show-started show-now && mv show-now show; : > started ;;
show-user) cat linger ;;
esac
exit 0
"#;

const STOPPED: &str = "ActiveState=inactive\nSubState=dead\nResult=success\n";
pub(super) const RUNNING: &str = "ActiveState=active\nSubState=running\nResult=success\n";
pub(super) const RESTARTING: &str =
    "ActiveState=activating\nSubState=auto-restart\nResult=signal\n";
pub(super) const GAVE_UP: &str =
    "ActiveState=failed\nSubState=failed\nResult=signal\nNRestarts=4\n";
const REFUSED: &str = "ActiveState=failed\nSubState=failed\nResult=exit-code\nExecMainStatus=1\n";

/// A scene whose home is the person's own, with the stand-ins on its PATH and a CLI of its own that
/// has a `bazhen-daemon` beside it.
struct Service {
    scene: Scene,
    bin: PathBuf,
    cli: PathBuf,
}

/// The daemon's own program, which says how it was called.
const OWN_START: &str = "#!/bin/sh\necho \"by hand: $*\"\n";

impl Service {
    fn new() -> Res<Self> {
        let scene = Scene::new()?;
        let bin = scene.root.join("bin");
        fs::create_dir(&bin)?;
        for name in ["systemctl", "loginctl"] {
            let path = bin.join(name);
            fs::write(&path, STAND_IN)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
        let cli = cli_beside(&scene.root.join("tools/bazhen"), Some(OWN_START))?;
        let service = Self { scene, bin, cli };
        service.shows(STOPPED)?;
        service.has("linger", "yes\n")?;
        Ok(service)
    }

    /// The same with no daemon running.
    fn stopped() -> Res<Self> {
        let mut service = Self::new()?;
        service.scene.daemon.stop();
        Ok(service)
    }

    /// Has the stand-ins find `text` in their file `name`.
    fn has(&self, name: &str, text: &str) -> Res<()> {
        Ok(fs::write(self.bin.join(name), text)?)
    }

    fn unit(&self) -> PathBuf {
        self.scene.root.join(".config/systemd/user/bazhen.service")
    }

    /// The unit's copy for a Bazhen that runs on without it.
    fn copy(&self) -> PathBuf {
        self.scene.root.join("runtime/systemd/user/bazhen.service")
    }

    /// Has a systemd listen for this user, as far as a look at its folder tells.
    fn has_manager(&self) -> Res<()> {
        let folder = self.scene.root.join("runtime/systemd");
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join("private"), "")?)
    }

    /// What doctor says after its first line, that no Bazhen runs, with `more` in its environment.
    fn doctor_says(&self, more: &[(&str, &str)]) -> Res<String> {
        let ran = self.run_with(&["doctor"], more)?;
        let (first, rest) = ran.stdout.split_once('\n').ok_or("doctor said nothing")?;
        assert!(first.starts_with("daemon: not running"), "{first}");
        assert_eq!((ran.code, ran.stderr.as_str()), (1, ""));
        Ok(rest.to_owned())
    }

    /// The environment but for `names`, with `more`.
    fn env_but(&self, names: &[&str], more: &[(&str, &str)]) -> Vec<(String, String)> {
        let kept = self.env().into_iter();
        kept.filter(|(name, _)| !names.contains(&name.as_str()))
            .chain(more.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())))
            .collect()
    }

    /// Has the scene's daemon, which runs, take a stop.
    fn runs(&self) -> Res<()> {
        self.scene
            .daemon
            .answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?
            .answer::<daemon::StopResponse>(STOP, json!({}))?
            .takes(None)?;
        Ok(())
    }

    fn unit_text(&self) -> Res<String> {
        Ok(fs::read_to_string(self.unit())?)
    }

    fn unit_shown(state: &str) -> String {
        // The daemon that answers is this test's own.
        let pid = std::process::id();
        format!(
            "LoadState=loaded\nUnitFileState=enabled\nFragmentPath=@FILE@\nMainPID={pid}\nExecMainStartTimestamp=Tue 2020-12-29 14:02:11 CET\n{state}"
        )
    }

    /// Has the unit be in `state`.
    fn shows(&self, state: &str) -> Res<()> {
        self.has("show", &Self::unit_shown(state))
    }

    /// Has the unit be in `state` once it is started.
    fn starts_as(&self, state: &str) -> Res<()> {
        self.has("show-started", &Self::unit_shown(state))
    }

    fn env(&self) -> Vec<(String, String)> {
        let runtime = self.scene.root.join("runtime");
        vec![
            (
                "PATH".into(),
                format!("{}:/usr/bin:/bin", self.bin.display()),
            ),
            ("HOME".into(), self.scene.root.display().to_string()),
            ("BAZHEN_HOME".into(), self.scene.home.display().to_string()),
            ("XDG_RUNTIME_DIR".into(), runtime.display().to_string()),
        ]
    }

    fn run_with(&self, args: &[&str], more: &[(&str, &str)]) -> Res<Ran> {
        self.start_with(args, more)?.ended()
    }

    fn run(&self, args: &[&str]) -> Res<Ran> {
        self.run_with(args, &[])
    }

    fn start_with(&self, args: &[&str], more: &[(&str, &str)]) -> Res<Running> {
        let mut env = self.env();
        env.extend(more.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        self.scene.start_of(&self.cli, args, &env)
    }

    /// Installs the service, and forgets what the stand-ins were asked for it.
    fn install(&self) -> Res<()> {
        self.starts_as(RUNNING)?;
        let mut ran = self.start_with(&["service", "install"], &[])?;
        let daemon = self.once_started()?;
        let ran = ran.ended()?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{}", ran.stdout);
        drop(daemon);
        self.shows(STOPPED)?;
        fs::remove_file(self.bin.join("started"))?;
        fs::remove_file(self.bin.join("calls"))?;
        Ok(())
    }

    /// A daemon on the scene's socket as soon as systemd was asked to start the service.
    fn once_started(&self) -> Res<Answering> {
        self.until("started")?;
        Answering::on(&self.scene.socket)
    }

    /// Waits until the stand-ins made the file `name`.
    fn until(&self, name: &str) -> Res<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.bin.join(name).exists() {
            if Instant::now() > deadline {
                return Err(format!("no {name}; asked: {:?}", self.calls()).into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// Whether `run` goes on asking systemd how the service is, as one that waits for it does, and
    /// not one that ends.
    fn waits(&self, run: &mut Running) -> Res<bool> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let calls = fs::read_to_string(self.bin.join("calls")).unwrap_or_default();
            if calls.lines().filter(|call| call.contains(" show ")).count() >= 5 {
                return Ok(true);
            }
            if !run.still_running()? {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(10));
        }
        Ok(false)
    }

    /// What the stand-ins were asked, each call's words, but for what only looks.
    fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.bin.join("calls")).unwrap_or_default();
        calls
            .lines()
            .filter(|call| !call.contains(" show"))
            .map(|call| {
                let words = call.split(' ').filter(|word| !word.starts_with("--"));
                words.collect::<Vec<_>>().join(" ")
            })
            .collect()
    }
}

/// A daemon that answers its health with the page's address, until it drops.
struct Answering(FakeDaemon);

impl Answering {
    fn on(socket: &Path) -> Res<Self> {
        let daemon = FakeDaemon::listen(socket)?;
        daemon.answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?;
        Ok(Self(daemon))
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.0.stop();
    }
}

fn done(stdout: &str) -> Ran {
    Ran {
        code: 0,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

fn failed(stderr: &str) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr: stderr.into(),
    }
}

#[test]
fn install_writes_the_unit_switches_it_on_and_starts_a_bazhen_that_didnt_run() -> Res<()> {
    let s = Service::stopped()?;
    s.starts_as(RUNNING)?;
    let mut run = s.start_with(&["service", "install"], &[("BAZHEN_PORT", "7950")])?;
    let _daemon = s.once_started()?;
    assert_eq!(
        run.ended()?,
        done(&format!("{INSTALLED}It runs now, at {PAGE}\n"))
    );
    assert_eq!(
        s.calls(),
        [
            "systemctl daemon-reload",
            "systemctl enable bazhen.service",
            "systemctl reset-failed bazhen.service",
            "systemctl start bazhen.service",
        ]
    );
    let unit = s.unit_text()?;
    let lines: Vec<&str> = unit.lines().collect();
    let home = s.scene.home.display();
    for line in [
        format!("ExecStart=\"{}\" service run", s.cli.display()),
        format!("Environment=\"BAZHEN_HOME={home}\""),
        "Environment=\"BAZHEN_PORT=7950\"".to_owned(),
        "Type=exec".to_owned(),
        "Restart=on-abnormal".to_owned(),
        "KillMode=process".to_owned(),
        "OOMPolicy=continue".to_owned(),
        "SuccessExitStatus=75".to_owned(),
        "WantedBy=default.target".to_owned(),
    ] {
        assert!(lines.contains(&line.as_str()), "no {line:?} in\n{unit}");
    }
    assert!(!unit.contains("RuntimeDirectory"), "{unit}");
    Ok(())
}

#[test]
fn install_restarts_a_bazhen_that_runs_as_the_service_once_its_settings_are_found_right() -> Res<()>
{
    let mut s = Service::new()?;
    s.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?
        .answer::<daemon::StopResponse>(STOP, json!({}))?
        .takes(None)?;
    s.starts_as(RUNNING)?;
    let mut run = s.start_with(&["service", "install"], &[])?;
    s.scene
        .daemon
        .until("a stop", |d| !d.calls(STOP).is_empty())?;
    assert!(!s.bin.join("started").exists(), "started before the stop");
    s.scene.daemon.stop();
    let _daemon = s.once_started()?;
    assert_eq!(run.ended()?, done(&format!("{INSTALLED}{RESTARTED}")));
    Ok(())
}

#[test]
fn install_changes_nothing_where_the_running_bazhen_couldnt_start_again() -> Res<()> {
    let s = Service::new()?;
    s.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?
        .takes(None)?;
    let script = "#!/bin/sh\necho \"config.toml: line 3: unknown setting\"\nexit 1\n";
    fs::write(s.cli.with_file_name("bazhen-daemon"), script)?;
    assert_eq!(
        s.run(&["service", "install"])?,
        failed(
            "config.toml: line 3: unknown setting\nBazhen couldn't start with that. Nothing was \
             changed.\n"
        )
    );
    assert_eq!((s.unit().exists(), s.calls()), (false, vec![]));
    Ok(())
}

#[test]
fn asks_a_person_at_a_terminal_about_lingering_and_turns_it_on_only_after_a_yes() -> Res<()> {
    for (typed, turned_on, said) in [
        (
            "\n",
            true,
            "Done. To turn it off: loginctl disable-linger\n",
        ),
        (
            "y\n",
            true,
            "Done. To turn it off: loginctl disable-linger\n",
        ),
        (
            "n\n",
            false,
            "Left off. To turn it on later: loginctl enable-linger\n",
        ),
        (
            "what\n",
            false,
            "Left off. To turn it on later: loginctl enable-linger\n",
        ),
    ] {
        let s = Service::stopped()?;
        s.has("linger", "no\n")?;
        s.starts_as(RUNNING)?;
        let mut run = s
            .scene
            .start_of_at_terminal(&s.cli, &["service", "install"], &s.env())?;
        let _daemon = s.once_started()?;
        run.printed("Turn lingering on? [Y/n] ")?;
        let asked = s.calls();
        assert!(!asked.iter().any(|c| c.contains("linger")), "{asked:?}");
        run.feed(typed)?;
        let ran = run.ended()?;
        let shown = ran.stdout.replace("\r\n", "\n");
        assert!(shown.contains(NOT_LINGERING), "{shown}");
        assert!(shown.ends_with(said), "{typed:?}: {shown}");
        // The person's own, named, as after `su` the system would take another's.
        let uid = s.bin.metadata()?.uid();
        let enabled = s.calls().contains(&format!("loginctl enable-linger {uid}"));
        assert_eq!((ran.code, enabled), (0, turned_on), "{typed:?}");
    }
    Ok(())
}

#[test]
fn says_how_to_turn_lingering_on_by_sudo_where_the_system_refuses_it() -> Res<()> {
    let s = Service::stopped()?;
    s.has("linger", "no\n")?;
    s.has("fail-enable-linger", "Access denied\n")?;
    s.starts_as(RUNNING)?;
    let mut run = s
        .scene
        .start_of_at_terminal(&s.cli, &["service", "install"], &s.env())?;
    let _daemon = s.once_started()?;
    run.printed("Turn lingering on? [Y/n] ")?;
    run.feed("y\n")?;
    let shown = run.ended()?.stdout.replace("\r\n", "\n");
    assert!(
        shown.ends_with(
            "It couldn't be turned on: Access denied\nTo turn it on: sudo loginctl enable-linger \
             \"$USER\"\n"
        ),
        "{shown}"
    );
    Ok(())
}

#[test]
fn tells_an_agent_to_ask_the_person_about_lingering_and_whoever_has_no_terminal_the_command()
-> Res<()> {
    let ask = "Only the person can turn lingering on: ask them to run `loginctl enable-linger`.\n";
    let command = "To turn it on: loginctl enable-linger\n";
    for (more, said) in [
        (&[("BAZHEN_AGENT_ID", AGENT)][..], ask),
        (&[("CODEX_THREAD_ID", "t")], ask),
        (&[], command),
    ] {
        let s = Service::stopped()?;
        s.has("linger", "no\n")?;
        s.starts_as(RUNNING)?;
        let mut run = s.start_with(&["service", "install"], more)?;
        let _daemon = s.once_started()?;
        let ran = run.ended()?;
        assert_eq!(
            ran,
            done(&format!(
                "{INSTALLED}It runs now, at {PAGE}\n{NOT_LINGERING}{said}"
            ))
        );
        let asked = s.calls();
        assert!(!asked.iter().any(|c| c.contains("linger")), "{asked:?}");
    }
    Ok(())
}

/// An agent whose environment says nothing of it is known by the Bazhen that runs it.
#[test]
fn takes_for_an_agent_whoever_the_running_bazhen_does_though_they_have_a_terminal() -> Res<()> {
    let mut s = Service::new()?;
    s.has("linger", "no\n")?;
    s.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?
        .answer::<daemon::StopResponse>(STOP, json!({}))?
        .answer::<agents::CallerResponse>("GET /v1/caller", json!({ "agentId": AGENT }))?;
    s.starts_as(RUNNING)?;
    let mut run = s
        .scene
        .start_of_at_terminal(&s.cli, &["service", "install"], &s.env())?;
    s.scene
        .daemon
        .until("a stop", |d| !d.calls(STOP).is_empty())?;
    s.scene.daemon.stop();
    let _daemon = s.once_started()?;
    let shown = run.ended()?.stdout.replace("\r\n", "\n");
    assert!(
        shown.ends_with(
            "Only the person can turn lingering on: ask them to run `loginctl enable-linger`.\n"
        ),
        "{shown}"
    );
    assert!(!shown.contains("[Y/n]"), "{shown}");
    Ok(())
}

#[test]
fn changes_nothing_without_systemctl_or_a_user_manager_and_says_so() -> Res<()> {
    let said = "This needs systemd running services for your account, and it isn't here. Nothing \
                was changed.\n";
    let s = Service::stopped()?;
    s.has("fail-show", "Failed to connect to bus: No medium found\n")?;
    let gone = Service::stopped()?;
    let empty = gone.scene.root.join("empty");
    fs::create_dir(&empty)?;
    let empty = empty.display().to_string();
    for verb in ["install", "remove"] {
        assert_eq!(s.run(&["service", verb])?, failed(said));
        assert_eq!(
            gone.run_with(&["service", verb], &[("PATH", &empty)])?,
            failed(said)
        );
    }
    assert_eq!((s.unit().exists(), s.calls()), (false, vec![]));
    assert!(!gone.unit().exists());
    Ok(())
}

#[test]
fn leaves_alone_a_unit_bazhen_didnt_write_a_link_too() -> Res<()> {
    let s = Service::stopped()?;
    let folder = s.unit().parent().ok_or("no folder")?.to_owned();
    fs::create_dir_all(&folder)?;
    let said = "~/.config/systemd/user/bazhen.service is there and Bazhen didn't write it. Move it \
                away, then run this again. Nothing was changed.\n";
    let theirs = "[Service]\nExecStart=/usr/bin/true\n";
    fs::write(s.unit(), theirs)?;
    for verb in ["install", "remove"] {
        assert_eq!(s.run(&["service", verb])?, failed(said));
    }
    assert_eq!((s.unit_text()?.as_str(), s.calls()), (theirs, vec![]));
    fs::remove_file(s.unit())?;
    symlink("/dev/null", s.unit())?;
    assert_eq!(s.run(&["service", "install"])?, failed(said));
    assert!(s.unit().symlink_metadata()?.is_symlink());
    Ok(())
}

#[test]
fn install_is_refused_inside_a_bazhen_that_has_another_home() -> Res<()> {
    let s = Service::stopped()?;
    let other = s.scene.dir.join("run/bazhen.sock").display().to_string();
    let ran = s.run_with(&["service", "install"], &[("BAZHEN_SOCKET", &other)])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(ran.stderr.contains("another home"), "{}", ran.stderr);
    assert_eq!((s.unit().exists(), s.calls()), (false, vec![]));
    Ok(())
}

#[test]
fn takes_the_unit_away_again_where_systemd_reads_another() -> Res<()> {
    let s = Service::stopped()?;
    let elsewhere = Service::unit_shown(STOPPED).replace("@FILE@", "/elsewhere/bazhen.service");
    s.has("show", &elsewhere)?;
    let ran = s.run(&["service", "install"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    let said = format!(
        "Systemd reads /elsewhere/bazhen.service in place of {}. Nothing was changed.\n",
        s.unit().display()
    );
    assert_eq!(ran.stderr, said);
    assert!(!s.unit().exists());
    Ok(())
}

/// The path of an install of our own leads through its link, which an update moves.
#[test]
fn install_names_the_link_that_stays_and_not_the_versions_own_folder() -> Res<()> {
    let s = Service::stopped()?;
    let root = s.scene.root.join("any-name");
    let cli = cli_beside(&root.join("0.1.0"), Some(OWN_START))?;
    symlink("0.1.0", root.join("current"))?;
    s.starts_as(RUNNING)?;
    let mut run = s.scene.start_of(&cli, &["service", "install"], &s.env())?;
    let _daemon = s.once_started()?;
    assert_eq!(run.ended()?.code, 0);
    let named = format!("ExecStart=\"{}\"", root.join("current/bazhen").display());
    assert!(s.unit_text()?.contains(&named), "{}", s.unit_text()?);
    Ok(())
}

#[test]
fn remove_leaves_a_copy_for_a_bazhen_that_runs_so_its_next_stop_ends_it_alone() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let unit = s.unit_text()?;
    s.shows(RUNNING)?;
    assert_eq!(
        s.run(&["service", "remove"])?,
        done(
            "Bazhen no longer starts with this computer.\nIt runs on until you stop it. Lingering \
             stays on; to turn it off: loginctl disable-linger\n"
        )
    );
    let copy = s.copy();
    assert_eq!(
        (fs::read_to_string(&copy)?, s.unit().exists(), s.calls()),
        (
            unit,
            false,
            vec![
                "systemctl disable bazhen.service".to_owned(),
                "systemctl daemon-reload".to_owned()
            ]
        )
    );
    // The next install needs no copy.
    s.install()?;
    assert!(!copy.exists());
    Ok(())
}

#[test]
fn remove_of_a_stopped_service_leaves_no_copy_and_of_none_says_there_is_none() -> Res<()> {
    let s = Service::stopped()?;
    assert_eq!(
        s.run(&["service", "remove"])?,
        done("There is no service to remove.\n")
    );
    s.install()?;
    s.has("linger", "no\n")?;
    assert_eq!(
        s.run(&["service", "remove"])?,
        done("Bazhen no longer starts with this computer.\n")
    );
    let copy = s.copy();
    assert_eq!((copy.exists(), s.unit().exists()), (false, false));
    Ok(())
}

/// Its file gone, systemd would have the next stop end all the service ever started.
#[test]
fn remove_leaves_a_copy_too_for_a_bazhen_that_runs_and_whose_file_is_gone() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.shows(RUNNING)?;
    fs::remove_file(s.unit())?;
    let ran = s.run(&["service", "remove"])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert!(
        ran.stdout.contains("It runs on until you stop it."),
        "{}",
        ran.stdout
    );
    let copy = fs::read_to_string(s.copy())?;
    assert!(copy.lines().any(|l| l == "KillMode=process"), "{copy}");
    let asked = s.calls();
    assert_eq!(
        asked.last().map(String::as_str),
        Some("systemctl daemon-reload")
    );
    Ok(())
}

#[test]
fn says_to_stop_bazhen_before_a_file_that_isnt_ours_is_moved_from_under_it() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.shows(RUNNING)?;
    let theirs = s.unit_text()?.replace("ExecStart=\"", "ExecStart=");
    fs::write(s.unit(), &theirs)?;
    for verb in ["install", "remove"] {
        assert_eq!(
            s.run(&["service", verb])?,
            failed(
                "~/.config/systemd/user/bazhen.service is there and Bazhen didn't write it. It runs \
                 now: run `bazhen stop` first, then move the file away, then run this again. \
                 Nothing was changed.\n"
            )
        );
    }
    assert_eq!((s.unit_text()?, s.calls()), (theirs, vec![]));
    Ok(())
}

#[test]
fn remove_puts_the_unit_back_where_systemd_doesnt_read_the_copy_of_one_that_runs() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let unit = s.unit_text()?;
    s.has("show", &Service::unit_shown(RUNNING).replace("@FILE@", ""))?;
    let ran = s.run(&["service", "remove"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(
        ran.stderr.ends_with("The service is as it was.\n"),
        "{}",
        ran.stderr
    );
    assert_eq!(s.unit_text()?, unit);
    let asked = s.calls();
    assert_eq!(
        asked.last().map(String::as_str),
        Some("systemctl enable bazhen.service")
    );
    Ok(())
}

/// The person's service, from a Bazhen of an agent's own: by its home, and from within it.
#[test]
fn leaves_another_homes_service_alone_and_says_whose_it_is_and_how_to_remove_it() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let own = s.scene.root.join("own").display().to_string();
    let within = format!("{own}/run/bazhen.sock");
    let home = s.scene.home.display().to_string();
    let data = home.replacen(&s.scene.root.display().to_string(), "~", 1);
    let usual = s.unit_text()?;
    let usual = usual.lines().filter(|l| !l.contains("BAZHEN_HOME"));
    let usual = usual.collect::<Vec<_>>().join("\n");
    let said = |data: &str, command: &str| {
        failed(&format!(
            "The service here starts another Bazhen, which keeps its data in {data}. To take that \
             one away: {command}. Nothing was changed.\n"
        ))
    };
    let run = |verb: &str, env: &[(String, String)]| {
        s.scene.start_of(&s.cli, &["service", verb], env)?.ended()
    };
    let homed = s.env_but(&["BAZHEN_HOME"], &[("BAZHEN_HOME", &own)]);
    for verb in ["install", "remove"] {
        let command = format!("BAZHEN_HOME={home} bazhen service remove");
        assert_eq!(run(verb, &homed)?, said(&format!("{data}/data"), &command));
    }
    let inside = s.env_but(&["BAZHEN_HOME"], &[("BAZHEN_SOCKET", &within)]);
    let command = format!("BAZHEN_HOME={home} BAZHEN_SOCKET= bazhen service remove");
    assert_eq!(
        run("remove", &inside)?,
        said(&format!("{data}/data"), &command)
    );
    fs::write(s.unit(), usual)?;
    assert_eq!(
        run("remove", &homed)?,
        said(
            "~/.local/share/bazhen",
            "env -u BAZHEN_HOME bazhen service remove"
        )
    );
    assert_eq!(s.calls(), Vec::<String>::new());
    // Said as it is, it removes it.
    assert_eq!(run("remove", &s.env_but(&["BAZHEN_HOME"], &[]))?.code, 0);
    assert!(!s.unit().exists());
    Ok(())
}

#[test]
fn install_changes_nothing_where_systemd_couldnt_start_the_program_or_the_unit() -> Res<()> {
    let s = Service::new()?;
    s.runs()?;
    let cli = cli_beside(&s.scene.root.join("o'brien/bazhen"), Some(OWN_START))?;
    let ran = s
        .scene
        .start_of(&cli, &["service", "install"], &s.env())?
        .ended()?;
    assert_eq!(
        ran,
        failed(&format!(
            "systemd starts no program whose path has a quote or a backslash in it, as {} has. \
             Nothing was changed.\n",
            cli.display()
        ))
    );
    assert_eq!((s.unit().exists(), s.calls()), (false, vec![]));

    fs::create_dir_all(s.copy().parent().ok_or("no folder")?)?;
    fs::write(s.copy(), "a running one's\n")?;
    let bad = Service::unit_shown(STOPPED).replace("LoadState=loaded", "LoadState=bad-setting");
    s.has("show", &bad)?;
    assert_eq!(
        s.run(&["service", "install"])?,
        failed(
            "Systemd can't start Bazhen by the file made for it. What is wrong with it: journalctl \
             --user -n 20. Nothing was changed.\n"
        )
    );
    assert_eq!((s.unit().exists(), s.copy().exists()), (false, true));
    assert_eq!(
        s.calls(),
        ["systemctl daemon-reload", "systemctl daemon-reload"]
    );
    assert!(
        s.scene.daemon.calls(STOP).is_empty(),
        "stopped the one that runs"
    );
    Ok(())
}

#[test]
fn install_says_how_to_bring_back_the_bazhen_it_stopped_where_the_service_doesnt_start() -> Res<()>
{
    let mut s = Service::new()?;
    s.runs()?;
    s.starts_as(REFUSED)?;
    let mut run = s.start_with(&["service", "install"], &[])?;
    s.scene
        .daemon
        .until("a stop", |d| !d.calls(STOP).is_empty())?;
    s.scene.daemon.stop();
    let ran = run.ended()?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, INSTALLED));
    assert!(
        ran.stderr.ends_with(
            "\nBazhen was stopped for this and isn't back. Your agents and shells run on. To bring \
             it back without the service: `bazhen service remove`, then `bazhen start`.\n"
        ),
        "{}",
        ran.stderr
    );
    Ok(())
}

#[test]
fn install_checks_the_settings_where_no_bazhen_runs_too() -> Res<()> {
    let s = Service::stopped()?;
    let script = "#!/bin/sh\necho \"$1: BAZHEN_PORT=$BAZHEN_PORT\"\nexit 1\n";
    fs::write(s.cli.with_file_name("bazhen-daemon"), script)?;
    assert_eq!(
        s.run(&["service", "install", "--port", "nonsense"])?,
        failed(
            "check: BAZHEN_PORT=nonsense\nBazhen couldn't start with that. Nothing was changed.\n"
        )
    );
    assert_eq!((s.unit().exists(), s.calls()), (false, vec![]));
    Ok(())
}

#[test]
fn a_second_install_keeps_what_it_isnt_given_and_names_what_it_changes() -> Res<()> {
    let s = Service::stopped()?;
    let install = |more: &[(&str, &str)]| -> Res<String> {
        s.shows(STOPPED)?;
        let _ = fs::remove_file(s.bin.join("started"));
        s.starts_as(RUNNING)?;
        let mut run = s.start_with(&["service", "install"], more)?;
        let _daemon = s.once_started()?;
        Ok(run.ended()?.stdout)
    };
    let origins = "https://a.example";
    let runs = format!("It runs now, at {PAGE}\n");
    install(&[
        ("BAZHEN_PORT", "7955"),
        ("BAZHEN_EXTERNAL_ORIGINS", origins),
    ])?;
    let first = s.unit_text()?;
    assert_eq!(install(&[])?, format!("{INSTALLED}{runs}"));
    assert_eq!(s.unit_text()?, first);
    let changes = [
        ("BAZHEN_PORT", "7956"),
        ("BAZHEN_EXTERNAL_ORIGINS", ""),
        ("BAZHEN_NOTEBOOK", "/n"),
    ];
    assert_eq!(
        install(&changes)?,
        format!(
            "{INSTALLED}Its BAZHEN_NOTEBOOK is /n now, and had no value.\nIts BAZHEN_PORT is 7956 \
             now, and was 7955.\nIts BAZHEN_EXTERNAL_ORIGINS has no value now, and was \
             {origins}.\n{runs}"
        )
    );
    let unit = s.unit_text()?;
    assert!(
        unit.contains("BAZHEN_PORT=7956\"") && !unit.contains("ORIGINS"),
        "{unit}"
    );
    Ok(())
}

#[test]
fn install_says_where_another_start_brought_bazhen_up_first() -> Res<()> {
    let s = Service::stopped()?;
    let others = Service::unit_shown(RUNNING)
        .replace(&format!("MainPID={}", std::process::id()), "MainPID=0");
    s.has("show-started", &others)?;
    let mut run = s.start_with(&["service", "install"], &[])?;
    let _daemon = s.once_started()?;
    let ran = run.ended()?;
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (
            1,
            INSTALLED,
            "Bazhen runs, but not as the service: another start came first. The service takes over \
             at the next `bazhen stop` and `bazhen start`.\n"
        )
    );
    Ok(())
}

/// As after `su`: the service's Bazhen is in the runtime folder, and this looks for one elsewhere.
#[test]
fn without_a_runtime_folder_no_other_bazhen_is_taken_for_the_services() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let unit = s.unit_text()?;
    let usual = unit.lines().filter(|l| !l.contains("BAZHEN_HOME"));
    let usual = usual.collect::<Vec<_>>().join("\n");
    fs::write(s.unit(), &usual)?;
    let env = s.env_but(&["BAZHEN_HOME", "XDG_RUNTIME_DIR"], &[]);
    let run = |args: &[&str]| s.scene.start_of(&s.cli, args, &env)?.ended();
    let ran = run(&["service", "install"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    let uid = s.bin.metadata()?.uid();
    assert!(
        ran.stderr
            .contains(&format!("export XDG_RUNTIME_DIR=/run/user/{uid}. Nothing")),
        "{}",
        ran.stderr
    );
    assert_eq!(run(&["start"])?, done("by hand: start\n"));
    assert_eq!((s.unit_text()?, s.calls()), (usual, vec![]));
    let status = run(&["service", "status"])?.stdout;
    assert!(!status.contains("another home's"), "{status}");
    Ok(())
}

#[test]
fn status_says_whether_it_is_on_whether_it_runs_and_what_it_starts() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let starts = "starts: ~/tools/bazhen/bazhen\n";
    let on = "service: on. Bazhen starts with this computer, before you log in\n";
    let cases = [
        (
            RUNNING,
            "runs: yes, as the service, since 2020-12-29 14:02\n",
        ),
        (STOPPED, "runs: no\n"),
        (
            RESTARTING,
            "runs: no. It crashed, and is about to start again\n",
        ),
        (
            GAVE_UP,
            "runs: no. It crashed four times in a minute, so it stays down. To try again: bazhen start\n",
        ),
        (
            REFUSED,
            "runs: no. It refused to start; `bazhen start` says why\n",
        ),
    ];
    for (state, runs) in cases {
        s.shows(state)?;
        assert_eq!(
            s.run(&["service", "status"])?,
            done(&format!("{on}{runs}{starts}"))
        );
    }
    s.shows(STOPPED)?;
    s.has("linger", "no\n")?;
    let ran = s.run(&["service", "status"])?;
    assert_eq!(
        ran.stdout.lines().next(),
        Some("service: on, but only once you log in. To start it before: `loginctl enable-linger`")
    );
    fs::remove_file(s.cli.with_file_name("bazhen-daemon"))?;
    let moved = s.scene.root.join("elsewhere");
    fs::rename(s.scene.root.join("tools"), &moved)?;
    let ran = s
        .scene
        .start_of(
            &moved.join("bazhen/bazhen"),
            &["service", "status"],
            &s.env(),
        )?
        .ended()?;
    assert_eq!(
        ran.stdout.lines().last(),
        Some("The service starts a Bazhen that isn't there any more. Run bazhen service install.")
    );
    Ok(())
}

#[test]
fn status_without_a_service_says_how_to_have_one_and_whether_bazhen_runs() -> Res<()> {
    let s = Service::new()?;
    s.scene
        .daemon
        .answer::<daemon::HealthResponse>(HEALTH, health(json!({ "page": PAGE })))?;
    assert_eq!(
        s.run(&["service", "status"])?,
        done(
            "service: none. After a restart of this computer, run `bazhen start`, or once `bazhen \
             service install`\nruns: yes, but not as the service\n"
        )
    );
    Ok(())
}

#[test]
fn doctor_says_how_the_service_stands_while_no_bazhen_runs_too() -> Res<()> {
    let s = Service::stopped()?;
    s.has_manager()?;
    let none = "service: none. After a restart of this computer, run `bazhen start`, or once \
                `bazhen service install`\n";
    assert_eq!(s.doctor_says(&[])?, none);
    s.install()?;
    let on = "service: on. Bazhen starts with this computer\n";
    assert_eq!(s.doctor_says(&[])?, on);
    for (state, runs) in [
        (
            GAVE_UP,
            "  runs: no. It crashed four times in a minute, so it stays down. To try again: bazhen \
             start\n",
        ),
        (
            REFUSED,
            "  runs: no. It refused to start; `bazhen start` says why\n",
        ),
    ] {
        s.shows(state)?;
        assert_eq!(s.doctor_says(&[])?, format!("{on}{runs}"));
    }
    s.shows(STOPPED)?;
    s.has("linger", "no\n")?;
    assert_eq!(
        s.doctor_says(&[])?,
        "service: on, but only once you log in. To start it before: `loginctl enable-linger`\n"
    );
    assert_eq!(
        s.doctor_says(&[("BAZHEN_AGENT_ID", AGENT)])?,
        "service: on, but only once the person logs in. Only they can change that: ask them to run \
         `loginctl enable-linger`\n"
    );
    Ok(())
}

#[test]
fn doctor_says_it_of_a_bazhen_that_runs_and_of_a_service_that_isnt_its_own() -> Res<()> {
    let s = Service::stopped()?;
    s.has_manager()?;
    s.install()?;
    let gone = s
        .unit_text()?
        .replace("tools/bazhen/bazhen", "elsewhere/bazhen");
    fs::write(s.unit(), gone)?;
    let daemon = Answering::on(&s.scene.socket)?;
    daemon
        .0
        .answer::<daemon::DoctorResponse>("GET /v1/daemon/doctor", doctor(json!({})))?;
    let said = s.run(&["doctor"])?.stdout;
    assert!(
        said.ends_with(
            "\nservice: on. Bazhen starts with this computer\n  The service starts a Bazhen that \
             isn't there any more. Run bazhen service install.\n"
        ),
        "{said}"
    );
    drop(daemon);
    let other = s.scene.root.join("other").display().to_string();
    let ran = s.run(&["doctor", "--home", &other])?;
    assert!(
        ran.stdout.contains(
            "\nservice: none for this Bazhen. The one here starts another, which keeps its data in "
        ),
        "{}",
        ran.stdout
    );
    fs::write(s.unit(), "[Service]\nExecStart=/usr/bin/true\n")?;
    assert_eq!(
        s.doctor_says(&[])?,
        "service: none of Bazhen's. ~/.config/systemd/user/bazhen.service is there and Bazhen \
         didn't write it.\n"
    );
    Ok(())
}

#[test]
fn doctor_says_nothing_of_a_service_where_no_systemd_runs_any_for_this_user() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    assert_eq!(s.doctor_says(&[])?, "");
    s.has_manager()?;
    let env = s.env_but(&["XDG_RUNTIME_DIR"], &[]);
    let ran = s.scene.start_of(&s.cli, &["doctor"], &env)?.ended()?;
    assert!(!ran.stdout.contains("service:"), "{}", ran.stdout);
    assert!(!s.bin.join("calls").exists());
    Ok(())
}

#[test]
fn start_goes_through_the_service_and_waits_until_bazhen_answers() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.starts_as(RUNNING)?;
    let mut run = s.start_with(&["start"], &[])?;
    s.until("started")?;
    assert!(s.waits(&mut run)?, "ended before Bazhen answered");
    let _daemon = Answering::on(&s.scene.socket)?;
    assert_eq!(
        run.ended()?,
        done(&format!("bazhen is running at {PAGE}\n"))
    );
    assert_eq!(
        s.calls(),
        [
            "systemctl reset-failed bazhen.service",
            "systemctl start bazhen.service"
        ]
    );
    Ok(())
}

#[test]
fn start_fails_with_the_logs_end_as_soon_as_bazhen_refused_or_systemd_gave_up() -> Res<()> {
    for (state, why) in [
        (REFUSED, "bazhen's daemon refused to start; "),
        (
            GAVE_UP,
            "bazhen crashed four times in a minute, so it stays down; ",
        ),
    ] {
        let s = Service::stopped()?;
        s.install()?;
        s.starts_as(state)?;
        let log = s.scene.home.join("state/daemon.log");
        fs::create_dir_all(log.parent().ok_or("no folder")?)?;
        fs::write(&log, "config.toml: line 3: unknown setting\n")?;
        let begun = Instant::now();
        assert_eq!(
            s.run(&["start"])?,
            failed(&format!(
                "{why}{} ends:\nconfig.toml: line 3: unknown setting\n",
                log.display()
            ))
        );
        assert!(begun.elapsed() < Duration::from_secs(10), "waited it out");
    }
    Ok(())
}

/// What the daemon's log says of this start, as a start by hand says it, and nothing of an older one.
#[test]
fn start_repeats_what_this_start_logged_of_the_port_and_the_login_shell() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.starts_as(RUNNING)?;
    let log = s.scene.home.join("state/daemon.log");
    fs::create_dir_all(log.parent().ok_or("no folder")?)?;
    let old = "bazhen: chose a port: an older start's\n";
    fs::write(&log, old)?;
    let mut run = s.start_with(&["start"], &[])?;
    s.until("started")?;
    let new = "bazhen: the login shell gave no environment: it didn't answer within 10 s\nother\n";
    fs::write(&log, format!("{old}{new}"))?;
    let _daemon = Answering::on(&s.scene.socket)?;
    let ran = run.ended()?;
    assert_eq!(
        (ran.stdout.as_str(), ran.stderr.lines().next()),
        (
            format!("bazhen is running at {PAGE}\n").as_str(),
            Some("warning: your login shell gave no environment: it didn't answer within 10 s")
        )
    );
    assert!(!ran.stderr.contains("older"), "{}", ran.stderr);
    Ok(())
}

/// Without the file nothing asks systemd, and `start` runs the daemon's own program.
#[test]
fn start_and_stop_ask_nothing_of_systemd_where_no_service_is_installed() -> Res<()> {
    let s = Service::stopped()?;
    assert_eq!(s.run(&["start"])?, done("by hand: start\n"));
    assert_eq!(s.run(&["stop"])?, done("bazhen is not running\n"));
    assert!(!s.bin.join("calls").exists());
    Ok(())
}

#[test]
fn start_and_stop_of_another_home_have_nothing_to_do_with_the_service() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.shows(RESTARTING)?;
    let other = s.scene.root.join("other").display().to_string();
    for (args, said) in [
        (["start", "--home", &other], "by hand: start\n"),
        (["stop", "--home", &other], "bazhen is not running\n"),
    ] {
        assert_eq!(s.run(&args)?, done(said));
    }
    assert!(!s.bin.join("calls").exists());
    Ok(())
}

#[test]
fn start_of_another_copy_starts_that_one_and_names_the_services() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let other = cli_beside(&s.scene.root.join("other"), Some(OWN_START))?;
    let start = |args: &[&str]| s.scene.start_of(&other, args, &s.env())?.ended();
    assert_eq!(
        start(&["start"])?,
        done("by hand: start\nThe service starts another Bazhen: ~/tools/bazhen/bazhen\n")
    );
    // The app reads what is printed.
    assert_eq!(
        start(&["start", "--login-env"])?,
        done("by hand: start --login-env\n")
    );
    assert_eq!(s.calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn start_with_another_port_than_the_services_starts_without_it_and_says_so() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    assert_eq!(
        s.run(&["start", "--port", "7999"])?,
        done("by hand: start\nThis start went without the service, which has another port.\n")
    );
    assert_eq!(s.calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn start_names_each_setting_it_was_given_that_the_service_has_otherwise() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let unit = s.unit_text()?;
    let carried = "Environment=\"BAZHEN_CLAUDE_PERMISSION_MODE=plan\"\nRestart=";
    fs::write(s.unit(), unit.replace("Restart=", carried))?;
    let given = [
        ("BAZHEN_PORT", "7999"),
        ("BAZHEN_EXTERNAL_ORIGINS", "https://a.example"),
        ("BAZHEN_CLAUDE_PERMISSION_MODE", "default"),
        ("BAZHEN_NOTEBOOK", ""),
        // Where a home of its own is named, it leads nowhere else.
        ("XDG_CONFIG_HOME", "/elsewhere"),
    ];
    assert_eq!(
        s.run_with(&["start"], &given)?,
        done(
            "by hand: start\nThis start went without the service, which has another port and \
             no BAZHEN_EXTERNAL_ORIGINS and another BAZHEN_CLAUDE_PERMISSION_MODE.\n"
        )
    );
    assert_eq!(s.calls(), Vec::<String>::new());
    Ok(())
}

/// The daemon's own reason may be the setting it was given, so it isn't left to stand alone.
#[test]
fn start_says_what_the_service_has_otherwise_after_one_by_hand_that_failed_too() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let own = "#!/bin/sh\necho 'port 7999 is taken' >&2\nexit 1\n";
    fs::write(s.cli.with_file_name("bazhen-daemon"), own)?;
    assert_eq!(
        s.run(&["start", "--port", "7999"])?,
        failed(
            "port 7999 is taken\nThis start went without the service, which has another port.\n"
        )
    );
    Ok(())
}

/// One switched off by hand and then stopped is no unit systemd has loaded, until it is started.
#[test]
fn start_goes_on_where_systemd_has_no_count_of_crashes_to_forget() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.has(
        "fail-reset-failed",
        "Failed to reset failed state of unit bazhen.service: Unit bazhen.service not loaded.\n",
    )?;
    s.starts_as(RUNNING)?;
    let mut run = s.start_with(&["start"], &[])?;
    s.until("started")?;
    let _daemon = Answering::on(&s.scene.socket)?;
    assert_eq!(
        run.ended()?,
        done(&format!("bazhen is running at {PAGE}\n"))
    );
    Ok(())
}

#[test]
fn start_starts_by_hand_where_the_user_manager_cant_be_reached() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.has("fail-show", "Failed to connect to bus: No medium found\n")?;
    assert_eq!(
        s.run(&["start"])?,
        done(
            "by hand: start\nThis start went without the service, as systemd can't be \
             reached from here.\n"
        )
    );
    Ok(())
}

/// The first line's number says which form a unit has.
#[test]
fn start_writes_an_older_unit_anew_with_its_program_and_settings_and_leaves_a_newer_one() -> Res<()>
{
    let s = Service::stopped()?;
    s.install()?;
    let ours = s.unit_text()?;
    let numbered = |n: &str| ours.replacen("form 1", &format!("form {n}"), 1);
    assert_ne!(numbered("0"), ours);
    let older = numbered("0").replace("KillMode=process\n", "");
    for (before, after, said) in [
        (
            older,
            ours.clone(),
            "The service's file was brought up to date.\n",
        ),
        (numbered("99"), numbered("99"), ""),
    ] {
        fs::write(s.unit(), before)?;
        let _ = fs::remove_file(s.bin.join("started"));
        s.shows(STOPPED)?;
        s.starts_as(RUNNING)?;
        let mut run = s.start_with(&["start"], &[])?;
        let _daemon = s.once_started()?;
        assert_eq!(
            run.ended()?,
            done(&format!("{said}bazhen is running at {PAGE}\n"))
        );
        assert_eq!(s.unit_text()?, after);
    }
    Ok(())
}

/// The app is told what a start by hand tells it: `AppStart`, of a Bazhen that this start started.
#[test]
fn start_with_login_env_goes_through_the_service_and_tells_the_app_as_a_start_by_hand() -> Res<()> {
    let s = Service::stopped()?;
    let told = |already: bool, more: serde_json::Value| -> String {
        let mut told = json!({
            "socket": s.scene.root.join("runtime/bazhen/bazhen.sock"),
            "page": PAGE, "already": already, "shell": "/bin/sh",
        });
        if let (Some(told), Some(more)) = (told.as_object_mut(), more.as_object()) {
            told.extend(more.clone());
        }
        told.to_string()
    };
    let script = format!("#!/bin/sh\necho '{}'\n", told(true, json!({})));
    fs::write(s.cli.with_file_name("bazhen-daemon"), script)?;
    // As the app's: no home of its own.
    let env: Vec<(String, String)> = s
        .env()
        .into_iter()
        .filter(|(name, _)| name != "BAZHEN_HOME")
        .collect();
    let socket = s.scene.root.join("runtime/bazhen/bazhen.sock");
    fs::create_dir_all(socket.parent().ok_or("no folder")?)?;
    s.starts_as(RUNNING)?;
    let mut run = s.scene.start_of(&s.cli, &["service", "install"], &env)?;
    s.until("started")?;
    let daemon = Answering::on(&socket)?;
    assert_eq!(run.ended()?.code, 0);
    drop(daemon);
    s.shows(STOPPED)?;
    fs::remove_file(s.bin.join("started"))?;

    let mut run = s.scene.start_of(&s.cli, &["start", "--login-env"], &env)?;
    s.until("started")?;
    let _daemon = Answering::on(&socket)?;
    let ran = run.ended()?;
    let folder = s.scene.root.join(".local/share/bazhen");
    let read = |text: &str| serde_json::from_str::<serde_json::Value>(text);
    assert_eq!(
        (ran.code, ran.stderr.as_str(), read(&ran.stdout)?),
        (0, "", read(&told(false, json!({ "dataFolder": folder })))?)
    );
    Ok(())
}

/// In the second before systemd starts a crashed Bazhen again nothing answers, yet it comes back.
#[test]
fn stop_waits_for_a_bazhen_about_to_start_again_and_stops_that_one() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    s.shows(RESTARTING)?;
    let mut run = s.start_with(&["stop"], &[])?;
    assert!(s.waits(&mut run)?, "ended while Bazhen was to start again");
    let daemon = Answering::on(&s.scene.socket)?;
    daemon.0.answer::<daemon::StopResponse>(STOP, json!({}))?;
    s.shows(RUNNING)?;
    daemon.0.until("a stop", |d| !d.calls(STOP).is_empty())?;
    s.shows(STOPPED)?;
    drop(daemon);
    assert_eq!(run.ended()?, done("bazhen stopped; agents keep running\n"));
    Ok(())
}

/// One that starts again after a crash has the lock before it takes the crashed one's socket away.
#[test]
fn stop_waits_while_the_service_starts_beside_the_socket_a_crash_left() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let _ = fs::remove_file(&s.scene.socket);
    drop(std::os::unix::net::UnixListener::bind(&s.scene.socket)?);
    let lock = hold_lock(&s.scene.socket)?;
    s.shows(RUNNING)?;
    let mut run = s.start_with(&["stop"], &[])?;
    assert!(s.waits(&mut run)?, "ended while Bazhen was starting");
    fs::remove_file(&s.scene.socket)?;
    let daemon = Answering::on(&s.scene.socket)?;
    daemon.0.answer::<daemon::StopResponse>(STOP, json!({}))?;
    daemon.0.until("a stop", |d| !d.calls(STOP).is_empty())?;
    s.shows(STOPPED)?;
    drop(daemon);
    drop(lock);
    assert_eq!(run.ended()?, done("bazhen stopped; agents keep running\n"));
    Ok(())
}

#[test]
fn stop_says_what_it_waited_for_where_the_service_never_brings_bazhen_up() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    let _ = fs::remove_file(&s.scene.socket);
    drop(std::os::unix::net::UnixListener::bind(&s.scene.socket)?);
    let _lock = hold_lock(&s.scene.socket)?;
    s.shows(RUNNING)?;
    let ran = s.start_with(&["stop"], &[])?.ended()?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    let mut lines = ran.stderr.lines();
    assert_eq!(
        lines.next(),
        Some("Waited 20 s for the bazhen that the service is starting.")
    );
    let why = lines.next().unwrap_or_default();
    assert!(why.contains("may be stuck or busy"), "{why}");
    Ok(())
}

#[test]
fn stop_of_a_service_that_gave_up_says_it_isnt_running() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    for state in [GAVE_UP, REFUSED, STOPPED] {
        s.shows(state)?;
        assert_eq!(s.run(&["stop"])?, done("bazhen is not running\n"));
    }
    assert_eq!(s.calls(), Vec::<String>::new());
    Ok(())
}

/// What the unit runs: the daemon in its place, its output in the log, told that it was handed over.
#[test]
fn the_units_own_verb_becomes_the_daemon_with_its_log_and_none_of_an_agents_variables() -> Res<()> {
    let s = Service::stopped()?;
    let script = "#!/bin/sh\necho \"$*\"\n/usr/bin/env\necho wrong >&2\nexit 7\n";
    fs::write(s.cli.with_file_name("bazhen-daemon"), script)?;
    let more = [
        ("BAZHEN_AGENT_ID", AGENT),
        ("BAZHEN_AGENT_AUTH_FILE", "/a"),
        ("BAZHEN_SOCKET", "/b/run/bazhen.sock"),
    ];
    let ran = s.run_with(&["service", "run"], &more)?;
    assert_eq!(
        ran,
        Ran {
            code: 7,
            ..done("")
        }
    );
    let log = fs::read_to_string(s.scene.home.join("state/daemon.log"))?;
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(
        (lines.first(), lines.last()),
        (Some(&"--session"), Some(&"wrong"))
    );
    assert!(
        lines.iter().any(|l| l.starts_with("BAZHEN_CAPTURE={")),
        "{log}"
    );
    assert!(
        !log.contains("AGENT") && !log.contains("BAZHEN_SOCKET"),
        "{log}"
    );
    Ok(())
}

#[test]
fn service_needs_a_verb_and_takes_no_other_and_its_help_leaves_the_units_own_out() -> Res<()> {
    let s = Service::stopped()?;
    for args in [
        &["service"][..],
        &["service", "restart"],
        &["service", "install", "now"],
    ] {
        let ran = s.run(args)?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{args:?}");
        assert!(
            ran.stderr
                .contains("usage: bazhen service <install | remove | status>"),
            "{}",
            ran.stderr
        );
    }
    let help = s.run(&["service", "--help"])?;
    assert_eq!(help.code, 0);
    assert!(!help.stdout.contains("service run"), "{}", help.stdout);
    Ok(())
}

/// A start while Bazhen runs, by hand or as the service, says so as ever.
#[test]
fn start_beside_a_bazhen_that_answers_or_is_stopping_asks_the_daemons_own_program() -> Res<()> {
    let s = Service::stopped()?;
    s.install()?;
    {
        let _daemon = Answering::on(&s.scene.socket)?;
        assert_eq!(s.run(&["start"])?, done("by hand: start\n"));
    }
    assert_eq!(s.calls(), Vec::<String>::new());
    let _ = fs::remove_file(&s.scene.socket);
    let _stopping = hold_lock(&s.scene.socket)?;
    s.starts_as(REFUSED)?;
    assert_eq!(s.run(&["start"])?.code, 1);
    assert_eq!(s.calls().len(), 2);
    Ok(())
}
