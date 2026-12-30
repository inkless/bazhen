//! Bazhen as a service on a real systemd user manager: what `bazhen service install` writes has
//! systemd start it again after a crash, and no stop, crash or removal ends a shell's holder, which
//! systemd would do by its defaults. Only CI's containment job gives a user manager to run it on
//! (`make test-containment`), so every other run leaves it out. It writes the unit into the
//! account's own home, as systemd reads it from nowhere else, so it runs on a host thrown away after.

#![cfg(target_os = "linux")]

use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_test_signal::Signal;
use bazhen_testkit::{daemon, port};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Longer than any start, stop or restart takes.
const BOUND: Duration = Duration::from_secs(60);
/// Longer than systemd waits before it starts a crashed Bazhen again.
const RESTARTS_WITHIN: Duration = Duration::from_secs(4);
/// The variables a login gives, all that the commands get besides the home and the port.
const LOGIN_ENV: [&str; 7] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "XDG_RUNTIME_DIR",
];

fn wait_until<T>(what: &str, mut look: impl FnMut() -> Res<Option<T>>) -> Res<T> {
    let begun = Instant::now();
    loop {
        if let Some(found) = look()? {
            return Ok(found);
        }
        if begun.elapsed() > BOUND {
            return Err(format!("timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The processes that run a program `is` holds for, by pid.
fn running(is: impl Fn(&Path) -> bool) -> Res<Vec<u32>> {
    let mut pids: Vec<u32> = std::fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| runs(*pid, &is))
        .collect();
    pids.sort_unstable();
    Ok(pids)
}

fn sorted(pids: &[u32]) -> Vec<u32> {
    let mut pids = pids.to_vec();
    pids.sort_unstable();
    pids
}

fn runs(pid: u32, is: impl Fn(&Path) -> bool) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| is(&exe))
}

/// The unit whose cgroup `pid` is in, or whose part it is in.
fn unit_of(pid: u32) -> Res<String> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup"))?;
    let mut parts = cgroup.trim_end().rsplit('/');
    let is_unit = |part: &str| {
        let kind = Path::new(part).extension();
        kind.is_some_and(|kind| kind == "service" || kind == "scope")
    };
    let unit = parts.find(|part| is_unit(part));
    Ok(unit.unwrap_or_default().to_owned())
}

/// The memory cap of the scope the holder `pid` is in, in a part of its own there. "max", for none,
/// is an error.
fn cap_of(pid: u32) -> Res<u64> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup"))?;
    let part = cgroup.trim_end().rsplit(':').next().unwrap_or_default();
    let scope = Path::new("/sys/fs/cgroup").join(part.trim_start_matches('/'));
    let file = scope
        .parent()
        .ok_or("a cgroup without a parent")?
        .join("memory.max");
    let cap = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let cap = cap.trim();
    Ok(cap
        .parse()
        .map_err(|_| format!("{}: {cap}", file.display()))?)
}

/// Whether `pid` is in the service's own cgroup, all of which systemd ends by its default.
fn in_service(pid: u32) -> Res<bool> {
    Ok(unit_of(pid)? == "bazhen.service")
}

/// The user's manager keeping the memory controller from Bazhen's terminals, as one that was never
/// given it does, until this drops. Bazhen finds no cap enforced then, and starts a shell's holder
/// where the daemon runs instead of in a scope. Every terminal of this user loses its cap meanwhile,
/// so no other test that starts one runs beside this (`.config/nextest.toml`); capped's runs, in a
/// slice of their own, keep theirs.
///
/// A unit of its own holds the setting, and takes it back once its input ends: that is at the latest
/// when this process does, however it ends.
struct NoMemoryController(Child);

const HOLDS_IT: &str = r#"
folder=$XDG_RUNTIME_DIR/systemd/user/bazhen-terminals.slice.d
trap 'rm -f "$folder/test.conf"; rmdir "$folder"; systemctl --user daemon-reload' EXIT
mkdir -p "$folder" && printf '[Slice]\nDisableControllers=memory\n' > "$folder/test.conf" &&
    systemctl --user daemon-reload && echo held && read -r _
"#;

impl NoMemoryController {
    fn new() -> Res<Self> {
        let holder = Command::new("systemd-run")
            .args(["--user", "--quiet", "--collect", "--pipe", "sh", "-c"])
            .arg(HOLDS_IT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut kept = Self(holder);
        let mut said = String::new();
        let says = kept.0.stdout.take().ok_or("no output of its holder")?;
        BufReader::new(says).read_line(&mut said)?;
        (said == "held\n")
            .then_some(kept)
            .ok_or_else(|| "the memory controller wasn't taken".into())
    }
}

impl Drop for NoMemoryController {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// Has the user's manager read its units' files again.
fn reload() -> Res<()> {
    let ran = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status()?;
    let failed = || format!("systemctl --user daemon-reload: {ran}").into();
    ran.success().then_some(()).ok_or_else(failed)
}

/// An install of the test's own, laid out as `make build` does, with a home and a port of its own.
/// Its service, its Bazhen and its shells are gone when it drops.
struct Install {
    home: PathBuf,
    port: u16,
    unit: PathBuf,
}

impl Install {
    fn new() -> Res<Self> {
        let unit = PathBuf::from(std::env::var("HOME")?)
            .join(".config/systemd/user")
            .join("bazhen.service");
        if unit.exists() {
            return Err(format!("{} is there already", unit.display()).into());
        }
        let home = Path::new("/tmp").join(format!("bz-service-{}", std::process::id()));
        std::fs::create_dir(&home)?;
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700))?;
        let [port] = port::free()?;
        let install = Self { home, port, unit };
        let built = Path::new(env!("CARGO_BIN_EXE_bazhen-daemon"));
        for (name, to) in [
            ("bazhen", install.program("bazhen")),
            ("bazhen-daemon", install.program("bazhen-daemon")),
            ("bazhen-hook", install.program("bazhen-hook")),
            (
                "bazhen-holder",
                install.home.join("target/release-holder/bazhen-holder"),
            ),
        ] {
            let from = built.with_file_name(name);
            std::fs::create_dir_all(to.parent().ok_or("a program is in no folder")?)?;
            std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
        Ok(install)
    }

    fn program(&self, name: &str) -> PathBuf {
        self.home.join("target/release").join(name)
    }

    /// The daemons of the install that run.
    fn daemons(&self) -> Res<Vec<u32>> {
        let program = self.program("bazhen-daemon");
        running(|exe| exe == program)
    }

    /// The holders its daemon started, from the copy it keeps of its holder build.
    fn holders(&self) -> Res<Vec<u32>> {
        let name = "bazhen-holder";
        running(|exe| {
            exe.starts_with(&self.home)
                && exe
                    .file_name()
                    .is_some_and(|file| file.to_string_lossy().starts_with(name))
        })
    }

    /// What `bazhen` with `args` prints, once it succeeded.
    fn bazhen(&self, args: &[&str]) -> Res<String> {
        let given = LOGIN_ENV
            .iter()
            .filter_map(|name| Some((*name, std::env::var_os(name)?)));
        let ran = Command::new(self.program("bazhen"))
            .args(args)
            .env_clear()
            .envs(given)
            .env("BAZHEN_HOME", &self.home)
            .env("BAZHEN_PORT", self.port.to_string())
            .output()?;
        let said = [ran.stdout, ran.stderr]
            .map(|said| String::from_utf8_lossy(&said).into_owned())
            .concat();
        if ran.status.success() {
            Ok(said)
        } else {
            Err(format!("bazhen {}: {}: {said}", args.join(" "), ran.status).into())
        }
    }

    /// The daemon that runs, once it answers and is not `before`.
    fn daemon_after(&self, before: Option<u32>) -> Res<u32> {
        wait_until("a daemon of the install to answer", || {
            let running = self.daemons()?;
            let found = running.first().copied().filter(|pid| Some(*pid) != before);
            Ok(found.filter(|_| daemon::answers(&self.home)))
        })
    }

    /// Opens a shell, and answers its holder, the one that runs now and isn't one of `before`.
    fn open_shell(&self, before: &[u32]) -> Res<u32> {
        let dir = self.home.display().to_string();
        self.bazhen(&["shells", "open", "--dir", &dir])?;
        wait_until("the shell's holder", || {
            let holders = self.holders()?;
            Ok(holders.into_iter().find(|pid| !before.contains(pid)))
        })
    }

    /// Crashes the daemon `pid`, once it is seen to be the install's own.
    fn crash(&self, pid: u32) -> Res<()> {
        let program = self.program("bazhen-daemon");
        let sent =
            bazhen_test_signal::signal_if(pid, Signal::KILL, || runs(pid, |exe| exe == program))?;
        sent.then_some(())
            .ok_or_else(|| format!("{pid} isn't the install's daemon").into())
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        if self.unit.exists() {
            let _ = self.bazhen(&["service", "remove"]);
        }
        if daemon::teardown(&[&self.home]).is_ok() {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_service_comes_back_after_a_crash_and_no_stop_crash_or_removal_ends_a_shell() {
    bazhen_test_signal::require_sandbox().unwrap();
    let install = Install::new().unwrap();
    let no_controller = NoMemoryController::new().unwrap();

    install.bazhen(&["start"]).unwrap();
    let by_hand = install.daemon_after(None).unwrap();
    let mut shells = vec![install.open_shell(&[]).unwrap()];
    install.bazhen(&["service", "install"]).unwrap();
    let service = install.daemon_after(Some(by_hand)).unwrap();
    assert!(in_service(service).unwrap());
    assert_eq!(install.holders().unwrap(), sorted(&shells));

    // A shell systemd would end by its default, and after a new start, which looks for the
    // controller again, one in a scope of its own.
    let within = install.open_shell(&shells).unwrap();
    assert_eq!(unit_of(within).unwrap(), "bazhen.service");
    shells.push(within);
    drop(no_controller);
    install.bazhen(&["stop"]).unwrap();
    thread::sleep(RESTARTS_WITHIN);
    assert_eq!(
        (install.daemons().unwrap(), install.holders().unwrap()),
        (vec![], sorted(&shells))
    );
    install.bazhen(&["start"]).unwrap();
    let service = install.daemon_after(None).unwrap();
    assert!(in_service(service).unwrap());
    let scoped = install.open_shell(&shells).unwrap();
    let scope = unit_of(scoped).unwrap();
    assert!(scope.starts_with("bazhen-terminal-"), "it is in {scope:?}");
    assert!(cap_of(scoped).unwrap() > 0);
    shells.push(scoped);

    let said = install.bazhen(&["restart"]).unwrap();
    assert!(said.starts_with("bazhen restarted, at http://"), "{said}");
    let service = install.daemon_after(Some(service)).unwrap();
    assert!(in_service(service).unwrap());
    assert_eq!(install.holders().unwrap(), sorted(&shells));

    install.crash(service).unwrap();
    let again = install.daemon_after(Some(service)).unwrap();
    assert!(in_service(again).unwrap());
    assert_eq!(install.holders().unwrap(), sorted(&shells));

    install.bazhen(&["service", "remove"]).unwrap();
    assert!(!install.unit.exists());
    install.bazhen(&["stop"]).unwrap();
    thread::sleep(RESTARTS_WITHIN);
    assert_eq!(
        (install.daemons().unwrap(), install.holders().unwrap()),
        (vec![], sorted(&shells))
    );

    // Once its file is deleted by hand, systemd would end the shell in the service's cgroup at the
    // next stop, so that one is refused until the removal gave the service a file again.
    install.bazhen(&["service", "install"]).unwrap();
    let service = install.daemon_after(None).unwrap();
    std::fs::remove_file(&install.unit).unwrap();
    reload().unwrap();
    for verb in ["stop", "restart"] {
        let refused = install.bazhen(&[verb]).map_err(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_err_and(|said| said.contains("Run `bazhen service remove` first")),
            "{refused:?}"
        );
    }
    assert_eq!(
        (install.daemons().unwrap(), install.holders().unwrap()),
        (vec![service], sorted(&shells))
    );
    install.bazhen(&["service", "remove"]).unwrap();
    install.bazhen(&["stop"]).unwrap();
    thread::sleep(RESTARTS_WITHIN);
    assert_eq!(
        (install.daemons().unwrap(), install.holders().unwrap()),
        (vec![], sorted(&shells))
    );
}
