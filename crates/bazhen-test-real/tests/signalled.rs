//! The binary, signalled while a suite runs: it stops the suite, cleans up and exits 130 on a
//! SIGINT, and a run killed outright leaves its context for the next run's sweep to remove. Its
//! docker is a script of the test's own that logs each call, so nothing reaches a real one.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bazhen_test_signal::Signal;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// How long the test waits for anything the binary or its docker does.
const PATIENCE: Duration = Duration::from_secs(60);

/// docker, as a script: it logs each call; it fails the slice probe, so on this disposable host
/// the run goes on outside the slice; and the suite whose name `FAKE_SUITE` holds runs until a
/// SIGINT, which it logs, or 30 s at most, or until the test leaves a `stop` file beside it. The
/// suite sleeps in `wait`, which a trapped signal ends at once: macOS's `/bin/sh` can lose one that
/// arrives while a foreground `sleep` runs, and the run's grace then kills the suite unlogged.
const DOCKER: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_DIR/log"
case "$1 $2" in
  "run --detach") exit 1 ;;
  "run --rm")
    case "$*" in
      *"-$FAKE_SUITE "*)
        trap 'echo stopped >> "$FAKE_DIR/log"; exit 130' INT
        echo started >> "$FAKE_DIR/log"
        i=0
        while [ "$i" -lt 600 ] && [ ! -e "$FAKE_DIR/stop" ]; do sleep 0.05 & wait $!; i=$((i + 1)); done
        exit 0 ;;
    esac ;;
esac
exit 0
"#;

/// The node image the fixture's `.nvmrc` pins, by an index digest the fake docker never checks.
const NODE_IMAGE: &str =
    "node:26.13.0-trixie@sha256:7cac8c49096be811e6fd4b965ace0998580f863837b09ad882cc236c461ac48a";

/// A repository with the files a run reads its pins from, committed, a docker of the test's own,
/// and a temp dir where runs make their contexts.
struct Fixture {
    dir: PathBuf,
}

static FIXTURES: AtomicUsize = AtomicUsize::new(0);

impl Fixture {
    fn new() -> Result<Self> {
        let n = FIXTURES.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("test-real-signalled-{}-{n}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        let tools = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../bazhen-xtask/rust-tools.json"),
        )?;
        let repo = dir.join("repo");
        for (path, text) in [
            (".nvmrc", "26.13.0\n"),
            ("tests/real/node-image", NODE_IMAGE),
            ("package.json", r#"{"packageManager":"pnpm@12.16.1"}"#),
            (
                "tests/e2e/package.json",
                r#"{"devDependencies":{"@playwright/test":"1.65.1"}}"#,
            ),
            ("crates/bazhen-xtask/rust-tools.json", tools.as_str()),
        ] {
            let path = repo.join(path);
            fs::create_dir_all(path.parent().ok_or("a pin with no parent")?)?;
            fs::write(path, text)?;
        }
        let fake = dir.join("fake");
        fs::create_dir_all(&fake)?;
        fs::write(fake.join("docker"), DOCKER)?;
        fs::set_permissions(fake.join("docker"), fs::Permissions::from_mode(0o755))?;
        fs::write(fake.join("log"), "")?;
        fs::create_dir_all(dir.join("tmp"))?;
        let fixture = Self { dir };
        fixture.git(&["init", "--quiet"])?;
        fixture.git(&["add", "."])?;
        fixture.git(&["commit", "--quiet", "--message", "pins"])?;
        Ok(fixture)
    }

    fn repo(&self) -> PathBuf {
        self.dir.join("repo")
    }

    fn fake(&self) -> PathBuf {
        self.dir.join("fake")
    }

    fn tmp(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    /// Every variable the binary and git get: none of the user's config, the fake docker first
    /// on PATH, and contexts made in the fixture's temp dir.
    fn env(&self) -> Result<Vec<(OsString, OsString)>> {
        let path = std::env::var_os("PATH").ok_or("no PATH")?;
        let mut paths = vec![self.fake()];
        paths.extend(std::env::split_paths(&path));
        let mut env: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), std::env::join_paths(paths)?),
            ("TMPDIR".into(), self.tmp().into()),
            ("FAKE_DIR".into(), self.fake().into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_AUTHOR_NAME".into(), "test".into()),
            ("GIT_AUTHOR_EMAIL".into(), "test@example.com".into()),
            ("GIT_COMMITTER_NAME".into(), "test".into()),
            ("GIT_COMMITTER_EMAIL".into(), "test@example.com".into()),
            ("BZ_TEST_CPUS".into(), "1".into()),
            ("BZ_TEST_MEMORY".into(), "1".into()),
        ];
        env.extend(std::env::var_os("HOME").map(|home| ("HOME".into(), home)));
        Ok(env)
    }

    fn git(&self, args: &[&str]) -> Result<()> {
        let status = Command::new("git")
            .args(args)
            .current_dir(self.repo())
            .env_clear()
            .envs(self.env()?)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("git {args:?} failed").into())
        }
    }

    /// The binary, started on the suite `api` with `FAKE_SUITE` set to `hangs`.
    fn start(&self, hangs: &str) -> Result<Child> {
        Ok(Command::new(env!("CARGO_BIN_EXE_bazhen-test-real"))
            .args(["api", "--base", "HEAD"])
            .current_dir(self.repo())
            .env_clear()
            .envs(self.env()?)
            .env("FAKE_SUITE", hangs)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?)
    }

    fn log(&self) -> Result<String> {
        Ok(fs::read_to_string(self.fake().join("log"))?)
    }

    /// Waits until the hanging suite has started.
    fn wait_for_suite(&self) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < PATIENCE {
            if self.log()?.lines().any(|line| line == "started") {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(format!("the suite never started: {}", self.log()?).into())
    }

    /// The names of the run dirs left in the fixture's temp dir.
    fn run_dirs(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(self.tmp())? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name.starts_with("bz-real-") {
                names.push(name);
            }
        }
        Ok(names)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Ends a suite the test left running; a dir left behind is temp's to clear.
        let _ = fs::write(self.fake().join("stop"), "");
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// How `child` ended, within [`PATIENCE`].
fn ended(child: &mut Child) -> Result<ExitStatus> {
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("the binary never ended".into())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn on_sigint_mid_suite_stops_it_removes_what_it_made_and_exits_130() {
    bazhen_test_signal::require_sandbox().unwrap();
    let fixture = Fixture::new().unwrap();
    let mut run = fixture.start("api").unwrap();
    fixture.wait_for_suite().unwrap();
    let dirs = fixture.run_dirs().unwrap();
    bazhen_test_signal::signal(run.id(), Signal::INT).unwrap();
    let status = ended(&mut run).unwrap();
    let log = fixture.log().unwrap();
    let name = format!("bz-real-{}-", run.id());
    assert_eq!(status.code(), Some(130), "{log}");
    assert!(log.lines().any(|line| line == "stopped"), "{log}");
    assert!(
        log.lines()
            .any(|line| line.starts_with("rm --force") && line.contains(&name)),
        "{log}"
    );
    assert!(
        log.lines()
            .any(|line| line.starts_with("image rm bazhen-test-real:bz-real-")),
        "{log}"
    );
    assert!(dirs.iter().any(|dir| dir.starts_with(&name)), "{dirs:?}");
    assert_eq!(fixture.run_dirs().unwrap(), Vec::<String>::new());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_next_run_removes_the_context_a_killed_run_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    let fixture = Fixture::new().unwrap();
    let mut killed = fixture.start("api").unwrap();
    fixture.wait_for_suite().unwrap();
    bazhen_test_signal::signal(killed.id(), Signal::KILL).unwrap();
    let status = ended(&mut killed).unwrap();
    fs::write(fixture.fake().join("stop"), "").unwrap();
    let left = fixture.run_dirs().unwrap();
    let name = format!("bz-real-{}-", killed.id());

    let mut next = fixture.start("none").unwrap();
    let next_status = ended(&mut next).unwrap();

    assert_eq!(status.signal(), Some(9));
    assert!(left.iter().any(|dir| dir.starts_with(&name)), "{left:?}");
    assert_eq!(next_status.code(), Some(0), "{}", fixture.log().unwrap());
    assert_eq!(fixture.run_dirs().unwrap(), Vec::<String>::new());
}
