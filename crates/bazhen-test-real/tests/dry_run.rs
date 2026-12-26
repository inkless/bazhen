//! The binary's `--dry-run`, from outside: the docker commands it prints, and the command lines and
//! settings it refuses before anything is built. Each expected command is what the TypeScript
//! script this crate replaced printed for the same case. A dry run starts nothing, so it runs
//! anywhere.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// How a run ended: its exit code, and what it printed on stdout and on stderr.
type Ended = (Option<i32>, String, String);

/// Files, or variables, a case sets, by name.
type Set = &'static [(&'static str, &'static str)];
/// A case: its arguments, the pinned files it replaces, and the variables it sets.
type Case = (&'static [&'static str], Set, Set);

/// The repository this crate is in.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The repository's pins of the cargo tools the image installs.
fn rust_tools() -> Result<String> {
    Ok(fs::read_to_string(
        repository().join("crates/bazhen-xtask/rust-tools.json"),
    )?)
}

/// The node image the fixture pins, by a digest of the right shape.
const NODE_IMAGE: &str =
    "node:26.13.0-trixie@sha256:7cac8c49096be811e6fd4b965ace0998580f863837b09ad882cc236c461ac48a";

/// A repository of its own for one case, with the files a run reads its pins from.
struct Fixture {
    dir: PathBuf,
}

static FIXTURES: AtomicUsize = AtomicUsize::new(0);

impl Fixture {
    /// `files` replace the pinned ones of the same path.
    fn new(files: &[(&str, &str)]) -> Result<Self> {
        let n = FIXTURES.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("test-real-dry-run-{}-{n}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        let tools = rust_tools()?;
        let pinned = [
            (".nvmrc", "26.13.0\n"),
            ("tests/real/node-image", NODE_IMAGE),
            ("package.json", r#"{"packageManager":"pnpm@12.16.1"}"#),
            (
                "tests/e2e/package.json",
                r#"{"devDependencies":{"@playwright/test":"1.65.1"}}"#,
            ),
            ("crates/bazhen-xtask/rust-tools.json", tools.as_str()),
        ];
        for (path, text) in pinned {
            let text = files
                .iter()
                .find(|(file, _)| *file == path)
                .map_or(text, |(_, text)| text);
            let path = dir.join(path);
            fs::create_dir_all(path.parent().ok_or("a pin with no parent")?)?;
            fs::write(path, text)?;
        }
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&dir)
            .env_clear()
            .envs(base_env())
            .status()?;
        if !init.success() {
            return Err("git init failed".into());
        }
        Ok(Self { dir })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A dir left behind is temp's to clear.
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// What every run gets of this process's environment: no user's git config, no budget set.
fn base_env() -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = ["PATH", "HOME"]
        .into_iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (name.into(), value)))
        .collect();
    env.push(("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()));
    env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    env
}

const BUDGETS: [(&str, &str); 2] = [("BZ_TEST_CPUS", "3"), ("BZ_TEST_MEMORY", "5")];

/// How the binary ended for `case`, in a fixture of its own, with the budgets set unless the case
/// sets variables of its own.
fn ran((args, files, vars): &Case) -> Result<Ended> {
    let fixture = Fixture::new(files)?;
    let vars: &[(&str, &str)] = if vars.is_empty() { &BUDGETS } else { vars };
    let out = Command::new(env!("CARGO_BIN_EXE_bazhen-test-real"))
        .args(*args)
        .current_dir(&fixture.dir)
        .env_clear()
        .envs(base_env())
        .envs(vars.iter().copied())
        .output()?;
    Ok((
        out.status.code(),
        String::from_utf8(out.stdout)?,
        String::from_utf8(out.stderr)?,
    ))
}

/// This machine's name, as the run labels what it makes with it.
fn host() -> String {
    rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned()
}

/// The pid namespace the run sees pids in, as its tags name it, or `-` where it can't be named.
fn pid_space() -> String {
    bazhen_test_real::host::pid_space().unwrap_or_else(|_| "-".to_owned())
}

/// A pinned version of `tool` in the repository's rust-tools.json.
fn pinned(tool: &str) -> Result<String> {
    let tools: serde_json::Value = serde_json::from_str(&rust_tools()?)?;
    let version = tools.get(tool).and_then(serde_json::Value::as_str);
    Ok(version.ok_or("an unpinned tool")?.to_owned())
}

/// The lines a dry run prints for `suites`, each a suite's name and its command in the container.
fn printed(suites: &[(&str, &str)]) -> Result<String> {
    let labels = format!(
        "--label org.bazhen.test-real=1 --label org.bazhen.test-real.owner-pid=0 \
         --label org.bazhen.test-real.host={}/{}",
        host(),
        pid_space()
    );
    let mut lines = vec![format!(
        "docker build --tag bazhen-test-real:bz-real-0-dry-run {labels} \
         --build-arg NODE_IMAGE={NODE_IMAGE} --build-arg PNPM_VERSION=12.16.1 \
         --build-arg PLAYWRIGHT_VERSION=1.65.1 --build-arg NEXTEST_VERSION={} \
         --build-arg CARGO_MUTANTS_VERSION={} --build-arg BASE_REF=refs/remotes/origin/main \
         --build-arg BZ_TEST_REAL_RUN={}/{}/bz-real-0-dry-run \
         -f '<context>/tests/real/Dockerfile' '<context>'",
        pinned("cargo-nextest")?,
        pinned("cargo-mutants")?,
        host(),
        pid_space(),
    )];
    for (suite, command) in suites {
        lines.push(format!(
            "docker run --rm --init --env TINI_KILL_PROCESS_GROUP=1 \
             --env BZ_CAPPED_OWNS_PID_NAMESPACE=1 --name bz-real-0-dry-run-{suite} {labels} \
             --network none --shm-size 1g --cpus 3 --cgroup-parent bazhen-tests.slice \
             --memory 5368709120 --memory-swap 5368709120 bazhen-test-real:bz-real-0-dry-run \
             {command}"
        ));
    }
    Ok(lines.into_iter().map(|line| line + "\n").collect())
}

const FALSIFY: (&str, &str) = (
    "falsify",
    r"sh -c 'make test-falsify ARGS='\''--base refs/remotes/origin/main'\'' && make test-falsify-base ARGS='\''--base refs/remotes/origin/main'\'''",
);

#[test]
fn prints_the_docker_commands_a_run_would_start() {
    let cases: [(Case, &[(&str, &str)]); 7] = [
        (
            (&["--dry-run"], &[], &[]),
            &[
                ("api", "make test-api"),
                ("e2e", "make test-e2e"),
                ("rust", "make test-rust-all"),
            ],
        ),
        (
            (&["falsify", "api", "falsify", "--dry-run"], &[], &[]),
            &[FALSIFY, ("api", "make test-api")],
        ),
        (
            (&["--dry-run", "soak"], &[], &[]),
            &[("soak", "make test-soak")],
        ),
        (
            (&["falsify", "--base", "gz/below", "--dry-run"], &[], &[]),
            &[FALSIFY],
        ),
        (
            (
                &[
                    "mutants",
                    "--group",
                    "signal",
                    "--shard",
                    "1/3",
                    "--dry-run",
                ],
                &[],
                &[],
            ),
            &[(
                "mutants",
                "make test-mutants-holder 'ARGS=--group signal --shard 1/3'",
            )],
        ),
        (
            (
                &[
                    "mutants",
                    "--group",
                    "rest",
                    "--only",
                    r"^a\.rs:(?:10|12):",
                    "--dry-run",
                ],
                &[],
                &[],
            ),
            &[(
                "mutants",
                r"make test-mutants-holder 'ARGS=--group rest --only '\''^a\.rs:(?:10|12):'\'''",
            )],
        ),
        (
            (
                &[
                    "e2e",
                    "gallery",
                    "--dry-run",
                    "--",
                    "tasks.spec.ts",
                    "-g",
                    "a b",
                ],
                &[],
                &[],
            ),
            &[
                ("e2e", r"make test-e2e 'ARGS=tasks.spec.ts -g '\''a b'\'''"),
                (
                    "gallery",
                    r"make test-gallery-in-renderer 'ARGS=tasks.spec.ts -g '\''a b'\'''",
                ),
            ],
        ),
    ];
    for (case, suites) in cases {
        let (code, out, err) = ran(&case).unwrap();
        assert_eq!(
            (code, out),
            (Some(0), printed(suites).unwrap()),
            "{:?}: {err}",
            case.0
        );
    }
}

const USAGE: &str = "test-real: usage: make test-real ARGS=";
const MUTANTS_ONLY: &str = "test-real: --group, --shard and --only go with the mutants suite";
const NO_REGEX: &str = "test-real: --only takes a regex, without lookaround or backreferences: ";
const UNPINNED: &str =
    "test-real: package.json's packageManager or tests/e2e's @playwright/test is not pinned\n";

#[test]
fn refuses_bad_command_lines_and_settings_before_anything_is_built_and_says_why() {
    const NO_MANAGER: Set = &[("package.json", "{}")];
    const NO_PLAYWRIGHT: Set = &[("tests/e2e/package.json", r#"{"devDependencies":{}}"#)];
    let cases: [(Case, &str); 19] = [
        (
            (&["api", "lint", "--dry-run"], &[], &[]),
            "test-real: unknown suite lint; usage: ",
        ),
        ((&["falsify", "--base", "--dry-run"], &[], &[]), USAGE),
        (
            (&["falsify", "--base", "--group", "--dry-run"], &[], &[]),
            USAGE,
        ),
        (
            (&["api", "--group", "signal", "--dry-run"], &[], &[]),
            MUTANTS_ONLY,
        ),
        ((&["mutants", "--dry-run"], &[], &[]), MUTANTS_ONLY),
        (
            (&["api", "--shard", "1/2", "--dry-run"], &[], &[]),
            MUTANTS_ONLY,
        ),
        (
            (&["api", "--only", "x", "--dry-run"], &[], &[]),
            MUTANTS_ONLY,
        ),
        (
            (&["mutants", "--group", "everything", "--dry-run"], &[], &[]),
            "test-real: no mutant group everything; it is one of signal, lifecycle, rest\n",
        ),
        (
            (&["mutants", "--group", "macos", "--dry-run"], &[], &[]),
            "test-real: no mutant group macos; it is one of signal, lifecycle, rest\n",
        ),
        (
            (
                &["mutants", "--group", "rest", "--only", "", "--dry-run"],
                &[],
                &[],
            ),
            "test-real: --only takes a regex, without lookaround or backreferences: it is empty\n",
        ),
        (
            (
                &["mutants", "--group", "rest", "--only", "(", "--dry-run"],
                &[],
                &[],
            ),
            NO_REGEX,
        ),
        (
            (
                &["mutants", "--group", "rest", "--only", "[", "--dry-run"],
                &[],
                &[],
            ),
            NO_REGEX,
        ),
        (
            (&["api", "--dry-run"], &[], &[("BZ_TEST_CPUS", "0.05")]),
            "test-real: BZ_TEST_CPUS must be a number of CPUs, at least 0.1, got \"0.05\"\n",
        ),
        (
            (&["api", "--dry-run"], &[], &[("BZ_TEST_CPUS", "abc")]),
            "test-real: BZ_TEST_CPUS must be a number of CPUs, at least 0.1, got \"abc\"\n",
        ),
        (
            (&["api", "--dry-run"], &[], &[("BZ_TEST_MEMORY", "0.5")]),
            "test-real: BZ_TEST_MEMORY must be a number of GiB, at least 1, got \"0.5\"\n",
        ),
        (
            (&["api", "--dry-run", "--", "x"], &[], &[]),
            "test-real: -- goes with the e2e, gallery and desktop suites, so name one of them; ",
        ),
        (
            (&["e2e", "--dry-run", "--"], &[], &[]),
            "test-real: -- takes Playwright's arguments, at least one and none holding a line break\n",
        ),
        ((&["api", "--dry-run"], NO_MANAGER, &[]), UNPINNED),
        ((&["api", "--dry-run"], NO_PLAYWRIGHT, &[]), UNPINNED),
    ];
    for (case, why) in &cases {
        let (code, out, err) = ran(case).unwrap();
        assert_eq!(
            (code, out.as_str()),
            (Some(1), ""),
            "{:?} {:?}",
            case.0,
            case.2
        );
        // A whole reason is matched whole; a usage or a regex's error, by how it begins.
        if why.ends_with('\n') {
            assert_eq!(&err, why, "{:?} {:?}", case.0, case.2);
        } else {
            assert!(err.starts_with(why), "{:?} {:?}: {err}", case.0, case.2);
        }
    }
}

#[test]
fn prints_the_pins_alone_where_a_run_would_refuse_its_budgets() {
    let case: Case = (&["--pins"], &[], &[("BZ_TEST_CPUS", "0.05")]);
    let (code, out, err) = ran(&case).unwrap();
    assert_eq!(
        (code, out),
        (
            Some(0),
            format!(
                "NODE_IMAGE={NODE_IMAGE}\nPNPM_VERSION=12.16.1\nPLAYWRIGHT_VERSION=1.65.1\n\
                 NEXTEST_VERSION={}\nCARGO_MUTANTS_VERSION={}\n",
                pinned("cargo-nextest").unwrap(),
                pinned("cargo-mutants").unwrap(),
            )
        ),
        "{err}"
    );
}
