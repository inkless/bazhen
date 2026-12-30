//! One of the Rust gates `make check` relies on (docs/standards/rust.md). Each gate's command
//! is fixed here, and runs in an environment no caller's flags reach: a flag can switch every lint
//! off (`--cap-lints allow`), whether it comes from the environment, a cargo config in any parent
//! directory, or an argument, and a cargo alias can stand in for a whole gate.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use bazhen_rails::cargo_config::{self, Read};
pub(crate) use bazhen_rails::gate_env::gate_env;

use crate::affected::READERS;
use crate::cli::Exit;
use crate::tools;

/// A gate, as `cargo xtask gate` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gate {
    Fmt,
    Lint,
    Deny,
    Test,
    /// The tests ignored as signalling processes they didn't start too, which only a sandbox runs.
    TestAll,
    /// The tests that run capped in PID namespaces of their own, which only CI's Linux runner
    /// makes: nextest's `namespace` profile, which selects them, where every other run leaves them
    /// out.
    TestNamespace,
    /// The tests that start holders in scopes of a systemd user manager, which only CI's
    /// containment job gives: `test-all` built for their binaries alone, in nextest's
    /// `containment` profile, which selects them, where every other run leaves them out.
    TestContainment,
    /// `make dev`'s tests, which run the release daemon that their make target builds first:
    /// `test-all` built for their binary alone, in nextest's `make-dev` profile, which selects
    /// them, where every other run leaves them out.
    TestMakeDev,
    /// The tests that start the real opencode, which their make target installs first: `test-all`
    /// built for their binary alone, in nextest's `opencode` profile, which selects them, where
    /// every other run leaves them out.
    TestOpencode,
    /// The fleet of agents, on the release builds its make target makes first: `test-all` built for
    /// the daemon's api tests alone, in nextest's `fleet` profile, which selects it, where every
    /// other run leaves it out.
    TestFleet,
    /// The tests on two computers, on the release builds its make target makes first and the other
    /// computer tests/computers/other.sh made: `test-all` built for the daemon's api tests alone, in
    /// nextest's `computers` profile, which selects them, where every other run leaves them out.
    TestComputers,
    /// The tests of the daemon that carries its page, on the release builds and in the folder of
    /// root's that tests/page/owned-by-root.sh makes first: `test-all` built for the daemon's api
    /// tests alone, in nextest's `page` profile, which selects them, where every other run leaves
    /// them out.
    TestPage,
    /// The holder's tests and the chaos tests of its stand-in daemon, ignored ones included: what
    /// `test-all` runs of the two crates, built for them alone, which only a sandbox runs.
    TestHolder,
    /// Which code `test` runs, as `test` runs it under cargo-llvm-cov, then its reports in
    /// `target/coverage/rust`. On demand: neither `check` nor CI runs it.
    Coverage,
}

pub(crate) const NAMES: [&str; 14] = [
    "fmt",
    "lint",
    "deny",
    "test",
    "test-all",
    "test-namespace",
    "test-containment",
    "test-make-dev",
    "test-opencode",
    "test-fleet",
    "test-computers",
    "test-page",
    "test-holder",
    "coverage",
];

// Each subcommand's own binary, called directly: cargo would resolve `cargo clippy` through any
// alias first, and an alias can name a command that passes. Every gate that compiles overrides
// any rustc wrapper or compiler a cargo config names.
const FMT: &[&str] = &["cargo-fmt", "--all", "--check"];
// What every clippy pass ends with, so none runs without the lockfile, the compiler overrides or
// `-D warnings`.
const CLIPPY_TAIL: &[&str] = &[
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
    "--",
    "-D",
    "warnings",
];
// The workspace with every feature, which `lint` runs first.
const WORKSPACE_SCOPE: &[&str] = &["--workspace", "--all-targets", "--all-features"];

/// A clippy pass over what `scope` selects.
fn clippy<'a>(scope: &[&'a str]) -> Vec<&'a str> {
    ["cargo-clippy", "clippy", "--quiet"]
        .into_iter()
        .chain(scope.iter().copied())
        .chain(CLIPPY_TAIL.iter().copied())
        .collect()
}

// Each crate of the workspace on its own, which `lint` checks after the workspace pass. With `-p`,
// cargo resolves features over that crate alone, so one it takes from a neighbour in the workspace
// pass is missing and its build fails. Two passes, because `--all-targets` also unifies the
// crate's dev-dependencies' features into its library and binaries: the first lints every target,
// the second only the lib and bins (cargo's default targets, so a crate with no library is no
// error), as they ship.
fn alone_with_tests(member: &str) -> Vec<&str> {
    clippy(&["-p", member, "--all-targets"])
}

fn alone_as_shipped(member: &str) -> Vec<&str> {
    clippy(&["-p", member])
}

// The workspace's crates, as cargo lists them: `--no-deps` leaves out every dependency, so each
// package it prints is a member.
pub(crate) const MEMBERS: &[&str] = &[
    "cargo",
    "metadata",
    "--no-deps",
    "--format-version",
    "1",
    "--locked",
];
const DENY: &[&str] = &["cargo-deny", "deny", "--locked", "check"];
const FUZZ_LOCKED: &[&str] = &["cargo", "metadata", "--locked", "--format-version", "1"];
/// How cargo says `FUZZ_LOCKED` failed for a lockfile it would have to change, and not for a
/// network, a manifest or a missing lockfile, each of which it says otherwise.
pub(crate) const STALE_LOCK: &str = "cannot update the lock file";
const TEST: &[&str] = &[
    "cargo-nextest",
    "nextest",
    "run",
    "--workspace",
    "--all-features",
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
    "--status-level",
    "fail",
    // Names each test that outran nextest's slow timeout, with its time, at the end of the run: CI
    // splits the run into slices of even counts, and a few slow tests are what make one take longer.
    "--final-status-level",
    "slow",
];
const TEST_ALL: &[&str] = &[
    "cargo-nextest",
    "nextest",
    "run",
    "--workspace",
    "--all-features",
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
    "--run-ignored",
    "all",
    "--status-level",
    "fail",
    // Names each test that outran nextest's slow timeout, with its time, at the end of the run: CI
    // splits the run into slices of even counts, and a few slow tests are what make one take longer.
    "--final-status-level",
    "slow",
];

/// `test`, as cargo-llvm-cov runs it: every test process writes a profile of the code it ran, and
/// the reports, which `REPORTS` writes, read them. The flags after `--no-report` are `test`'s own.
const COVERAGE: &[&str] = &[
    "cargo-llvm-cov",
    "llvm-cov",
    "nextest",
    "--no-report",
    "--workspace",
    "--all-features",
    "--locked",
    "--config",
    "build.rustc-wrapper=\"\"",
    "--config",
    "build.rustc-workspace-wrapper=\"\"",
    "--config",
    "build.rustc=\"rustc\"",
    "--status-level",
    "fail",
    "--final-status-level",
    "slow",
];
/// What a coverage gate writes once its tests have run, from the profiles they wrote: a page per
/// file, lcov, each file's totals as JSON, and the totals per file on the terminal. The page comes
/// first, as it makes the folder the others are written to.
const REPORTS: [&[&str]; 4] = [
    &[
        "cargo-llvm-cov",
        "llvm-cov",
        "report",
        "--html",
        "--output-dir",
        "target/coverage/rust",
    ],
    &[
        "cargo-llvm-cov",
        "llvm-cov",
        "report",
        "--lcov",
        "--output-path",
        "target/coverage/rust/lcov.info",
    ],
    &[
        "cargo-llvm-cov",
        "llvm-cov",
        "report",
        "--json",
        "--summary-only",
        "--output-path",
        "target/coverage/rust/summary.json",
    ],
    &["cargo-llvm-cov", "llvm-cov", "report", "--summary-only"],
];

/// What `test-namespace` adds to `test`: the profile `.config/nextest.toml` gives the namespace tests.
const NAMESPACE_PROFILE: [&str; 2] = ["--profile", "namespace"];
/// What `test-containment` adds to `test-all`: the profile `.config/nextest.toml` gives the
/// containment tests, which are ignored as signalling processes, as every test that starts a
/// holder is.
const CONTAINMENT_PROFILE: [&str; 2] = ["--profile", "containment"];
/// What `test-containment` builds in place of `test-all`'s whole workspace: the three binaries its
/// profile runs. bazhen-holder is selected too, for its `sandbox-tripwire`, as in `MAKE_DEV_SCOPE`.
const CONTAINMENT_SCOPE: [&str; 14] = [
    "-p",
    "bazhen-host-guard",
    "-p",
    "bazhen-capped",
    "-p",
    "bazhen-daemon-bin",
    "-p",
    "bazhen-holder",
    "--test",
    "containment",
    "--test",
    "scope",
    "--test",
    "service",
];
/// The programs the containment tests start, which they find in the target directory: the holder,
/// whose `sandbox-tripwire` is on with `--all-features`, and what the service's test installs beside
/// the daemon. `CONTAINMENT_SCOPE` builds none of these packages' own tests, which would build them.
const CONTAINMENT_PROGRAMS: [&str; 14] = [
    "cargo",
    "build",
    "-p",
    "bazhen-holder",
    "-p",
    "bazhen",
    "-p",
    "bazhen-hook",
    "--bin",
    "bazhen-holder",
    "--bin",
    "bazhen",
    "--bin",
    "bazhen-hook",
];
/// What `test-make-dev` adds to `test-all`: the profile `.config/nextest.toml` gives `make dev`'s
/// tests, which are ignored as signalling processes, as every test that starts a daemon is.
const MAKE_DEV_PROFILE: [&str; 2] = ["--profile", "make-dev"];
/// What `test-make-dev` builds in place of `test-all`'s whole workspace: the one binary its profile
/// runs, so it builds no crate's unit tests only to skip them: bazhen-daemon's alone took the
/// build near `make test-make-dev`'s memory cap. bazhen-holder is selected too, though it has no
/// `make_dev` target, so `--all-features` turns on its `sandbox-tripwire`, which only the
/// workspace's build of the holder's own tests would otherwise give a test build.
const MAKE_DEV_SCOPE: [&str; 6] = [
    "-p",
    "bazhen-daemon-bin",
    "-p",
    "bazhen-holder",
    "--test",
    "make_dev",
];
/// What `test-opencode` adds to `test-all`: the profile `.config/nextest.toml` gives the tests of
/// the real opencode, which are ignored as signalling processes: they end what they started. Those
/// on a real daemon start the workspace's other binaries too, so it builds all that `test-all` does,
/// which CI's api job has built by then.
const OPENCODE_PROFILE: [&str; 2] = ["--profile", "opencode"];
/// What `test-fleet` adds to `test-all`: the profile `.config/nextest.toml` gives the fleet, which is
/// ignored as signalling processes, as every test that starts a daemon is.
const FLEET_PROFILE: [&str; 2] = ["--profile", "fleet"];
/// What `test-fleet` builds in place of `test-all`'s whole workspace: the binary the fleet is in,
/// which starts the release builds. bazhen-holder is selected for the reason `MAKE_DEV_SCOPE` has.
const FLEET_SCOPE: [&str; 6] = [
    "-p",
    "bazhen-daemon-bin",
    "-p",
    "bazhen-holder",
    "--test",
    "api",
];
/// What `test-computers` adds to `test-all`: the profile `.config/nextest.toml` gives its tests,
/// which are ignored as signalling processes, as every test that starts a daemon is. It builds
/// what `test-fleet` does: they are in the same binary, and start release builds too.
const COMPUTERS_PROFILE: [&str; 2] = ["--profile", "computers"];
/// What `test-page` adds to `test-all`: the profile `.config/nextest.toml` gives its tests, which are
/// ignored as signalling processes, as every test that starts a daemon is. It builds what
/// `test-fleet` does: they are in the same binary, and start release builds too.
const PAGE_PROFILE: [&str; 2] = ["--profile", "page"];
/// What `test-holder` builds and runs in place of `test-all`'s whole workspace: the holder's crate,
/// whose `tests/binary` runs the holder through its binary, and the stand-in daemon's, whose
/// `tests/chaos.rs` deals holders a daemon's faults.
const HOLDER_SCOPE: [&str; 4] = ["-p", "bazhen-holder", "-p", "bazhen-stand-in-daemon"];

/// The variable cargo reads its job count from.
const BUILD_JOBS: &str = "CARGO_BUILD_JOBS";

/// The most jobs a test gate builds with when its caller names none. Every test gate runs under the
/// Makefile's 6G cap, but cargo's default is a job per core, and bazhen-daemon's unit-test rustc
/// runs an LLVM codegen unit per job it holds. It reaches its codegen late in the build, when it
/// gets most of them, so the build's peak follows the job count. Measured in test-real's container,
/// with full debuginfo and that crate at two thirds of its size in the numbers below:
///
/// | jobs | build's peak | that rustc  |
/// |------|--------------|-------------|
/// | 16   | 8.0 GiB      | 6.8 GiB     |
/// | 8    | 3.9-5.4 GiB  | 3.3-3.7 GiB |
/// | 6    | 4.3-4.6 GiB  |             |
/// | 4    | 3.6 GiB      | 2.6 GiB     |
///
/// 4 jobs peaked at most a GiB lower than 8 and built slower, 115 s against 59-104; 6, measured
/// beside 8, peaked no lower. An incremental build splits each crate into 256 codegen units, not
/// 16: without it, 16 jobs peaked at 5.0 GiB, but 8 no lower than with it.
///
/// With line tables alone (docs/standards/rust.md § Build profiles), 8 jobs on a developer's
/// machine, 2026-12-28, on two to four runs of each:
///
/// | build                    | peak        | with its tests on `testing::Runtime` |
/// |--------------------------|-------------|--------------------------------------|
/// | clean                    | 5.0-5.1 GiB | 3.9-4.4 GiB                          |
/// | again, ten commits later | 5.4-5.8 GiB | 4.9-5.1 GiB                          |
///
/// That rustc is nearly all of each peak: nothing else compiles by then. The gate's tests stayed
/// under 3.1 GiB, so its peak is its build's. Building again costs up to a GiB more than a clean
/// build, which leaves about a GiB of the cap, not the half of it that a cap of twice the peak would
/// (docs/standards/testing.md). A clean build's peak above 5 GiB is a crate grown, to look into, not
/// a job to drop.
const MAX_BUILD_JOBS: usize = 8;

/// `test-all`, built for what `scope` selects in place of the whole workspace, then `tail`.
fn test_all_in(scope: &'static [&'static str], tail: &'static [&'static str]) -> Vec<&'static str> {
    TEST_ALL
        .iter()
        .flat_map(|arg| match *arg {
            "--workspace" => scope,
            _ => std::slice::from_ref(arg),
        })
        .chain(tail)
        .copied()
        .collect()
}

const INSTALL_TOOLCHAIN: &str = "The Rust gates need cargo, rustfmt and clippy: install rustup, \
                                 which installs the toolchain rust-toolchain.toml pins.";

impl Gate {
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "fmt" => Some(Self::Fmt),
            "lint" => Some(Self::Lint),
            "deny" => Some(Self::Deny),
            "test" => Some(Self::Test),
            "test-all" => Some(Self::TestAll),
            "test-namespace" => Some(Self::TestNamespace),
            "test-containment" => Some(Self::TestContainment),
            "test-make-dev" => Some(Self::TestMakeDev),
            "test-opencode" => Some(Self::TestOpencode),
            "test-fleet" => Some(Self::TestFleet),
            "test-computers" => Some(Self::TestComputers),
            "test-page" => Some(Self::TestPage),
            "test-holder" => Some(Self::TestHolder),
            "coverage" => Some(Self::Coverage),
            _ => None,
        }
    }

    /// The commands the gate runs, in order.
    pub(crate) fn commands(self) -> Vec<Vec<&'static str>> {
        match self {
            Self::Fmt => vec![FMT.to_vec()],
            Self::Lint => vec![clippy(WORKSPACE_SCOPE)],
            Self::Deny => vec![DENY.to_vec()],
            Self::Test => vec![TEST.to_vec()],
            Self::TestAll => vec![TEST_ALL.to_vec()],
            Self::TestNamespace => vec![[TEST, &NAMESPACE_PROFILE[..]].concat()],
            Self::TestContainment => vec![test_all_in(&CONTAINMENT_SCOPE, &CONTAINMENT_PROFILE)],
            Self::TestMakeDev => vec![test_all_in(&MAKE_DEV_SCOPE, &MAKE_DEV_PROFILE)],
            Self::TestOpencode => vec![[TEST_ALL, &OPENCODE_PROFILE[..]].concat()],
            Self::TestFleet => vec![test_all_in(&FLEET_SCOPE, &FLEET_PROFILE)],
            Self::TestComputers => vec![test_all_in(&FLEET_SCOPE, &COMPUTERS_PROFILE)],
            Self::TestPage => vec![test_all_in(&FLEET_SCOPE, &PAGE_PROFILE)],
            Self::TestHolder => vec![test_all_in(&HOLDER_SCOPE, &[])],
            Self::Coverage => vec![COVERAGE.to_vec()],
        }
    }

    /// The commands the gate runs before its own, which take none of its arguments.
    fn prerequisites(self) -> Vec<Vec<&'static str>> {
        match self {
            Self::TestContainment => vec![
                CONTAINMENT_PROGRAMS
                    .into_iter()
                    .chain(bazhen_rails::TEST_BUILD)
                    .collect(),
            ],
            _ => vec![],
        }
    }

    /// The commands the gate runs once its own have passed, which take none of its arguments.
    fn reports(self) -> &'static [&'static [&'static str]] {
        match self {
            Self::Coverage => &REPORTS,
            _ => &[],
        }
    }

    /// The command that says the gate's tool is installed.
    fn probe(self) -> &'static [&'static str] {
        match self {
            Self::Fmt => &["cargo-fmt", "--version"],
            Self::Lint => &["cargo-clippy", "--version"],
            Self::Deny => &["cargo-deny", "--version"],
            Self::Test
            | Self::TestAll
            | Self::TestNamespace
            | Self::TestContainment
            | Self::TestMakeDev
            | Self::TestOpencode
            | Self::TestFleet
            | Self::TestComputers
            | Self::TestPage
            | Self::TestHolder => &["cargo-nextest", "nextest", "--version"],
            Self::Coverage => &["cargo-llvm-cov", "llvm-cov", "--version"],
        }
    }

    /// What to install when the probe fails.
    fn hint(self) -> String {
        match self {
            Self::Fmt | Self::Lint => INSTALL_TOOLCHAIN.to_owned(),
            Self::Deny
            | Self::Test
            | Self::TestAll
            | Self::TestNamespace
            | Self::TestContainment
            | Self::TestMakeDev
            | Self::TestOpencode
            | Self::TestFleet
            | Self::TestComputers
            | Self::TestPage
            | Self::TestHolder => format!(
                "The Rust gates need cargo-nextest and cargo-deny. Install them once: {}",
                tools::install_command(&["cargo-nextest", "cargo-deny"])
            ),
            Self::Coverage => format!(
                "Coverage needs cargo-nextest, cargo-llvm-cov and the toolchain's llvm-tools. \
                 Install them once: {}, and rustup component add llvm-tools",
                tools::install_command(&["cargo-nextest", "cargo-llvm-cov"])
            ),
        }
    }

    pub(crate) fn takes_tests(self) -> bool {
        matches!(
            self,
            Self::Test
                | Self::TestAll
                | Self::TestNamespace
                | Self::TestContainment
                | Self::TestMakeDev
                | Self::TestOpencode
                | Self::TestFleet
                | Self::TestComputers
                | Self::TestPage
                | Self::TestHolder
                | Self::Coverage
        )
    }

    /// Whether the gate runs only in a sandbox: CI's runner or the test container, where a run is
    /// a batch that nobody watches to stop at its first failure.
    fn sandbox_only(self) -> bool {
        matches!(
            self,
            Self::TestAll
                | Self::TestNamespace
                | Self::TestContainment
                | Self::TestMakeDev
                | Self::TestOpencode
                | Self::TestFleet
                | Self::TestComputers
                | Self::TestPage
                | Self::TestHolder
        )
    }
}

fn usage() -> String {
    format!(
        "usage: cargo xtask gate <{}>, or test [--partition <k>/<n>] <name>... test-all, \
         test-namespace, test-containment, test-make-dev, test-opencode, test-fleet, test-computers, test-page, test-holder and coverage take them too, \
         and test and test-all take --select <crate>[::<test binary>],... A gate takes no other \
         arguments: its command is fixed in crates/bazhen-xtask/src/gate.rs.",
        NAMES.join("|")
    )
}

/// The gate `args` name, and for `test` and `test-all` the names of the tests to run. Anything else
/// is refused, so no flag reaches the tool: a test name is a plain path, never an option.
pub(crate) fn parse(name: &str, tests: &[OsString]) -> Result<(Gate, Vec<String>), String> {
    let gate = Gate::named(name).ok_or_else(usage)?;
    if !tests.is_empty() && !gate.takes_tests() {
        return Err(usage());
    }
    let names: Option<Vec<String>> = tests
        .iter()
        .map(|t| {
            t.to_str()
                .filter(|t| bazhen_rails::is_test_name(t))
                .map(str::to_owned)
        })
        .collect();
    names.map(|names| (gate, names)).ok_or_else(usage)
}

/// The `index`th of `count` slices of a test gate's run: nextest lists every test of the run, across
/// all its binaries, and runs every `count`th, from its `index`th. CI spreads one run over runners
/// side by side with it, a slice each, which between them run every test once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Partition {
    index: u32,
    count: u32,
}

impl Partition {
    /// What nextest's `--partition` takes for this slice. Not `count:`, which deals each binary's
    /// tests out afresh from slice 1, so the same slices take every binary's first tests and one
    /// slice runs minutes longer than the others.
    fn arg(self) -> String {
        format!("slice:{}/{}", self.index, self.count)
    }
}

/// The partition `given` names for `gate`, as `<k>/<n>` in decimal digits with 1 <= k <= n, `None`
/// when none is given. Refused for a gate that runs no tests, and in any other form, so what
/// reaches nextest is only ever the argument `Partition::arg` writes.
pub(crate) fn partition(gate: Gate, given: Option<&OsStr>) -> Result<Option<Partition>, String> {
    let Some(given) = given else {
        return Ok(None);
    };
    let number = |text: &str| {
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    if !gate.takes_tests() {
        return Err(format!(
            "Only test, test-all, test-namespace, test-containment, test-make-dev, test-opencode, test-fleet, test-computers, test-page, test-holder and \
             coverage take --partition: no other gate runs tests. {}",
            usage()
        ));
    }
    let malformed = || {
        format!(
            "--partition takes <k>/<n>, two numbers with 1 <= k <= n, not \"{}\". {}",
            given.display(),
            usage()
        )
    };
    let (index, count) = given
        .to_str()
        .and_then(|text| text.split_once('/'))
        .and_then(|(k, n)| number(k).zip(number(n)))
        .ok_or_else(malformed)?;
    if index == 0 || index > count {
        return Err(malformed());
    }
    Ok(Some(Partition { index, count }))
}

/// The crates and test binaries a run is narrowed to, as `xtask affected` names them for a pull
/// request: `<crate>` for every test of a crate, `<crate>::<binary>` for one of its test binaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selected(Vec<String>);

impl Selected {
    /// What to build in place of the whole workspace, when every name is one of [`READERS`]'
    /// binaries: those alone. Each reads the repository's files and starts no other crate's
    /// binary, so it finds nothing missing. Any other test may start one, which only the
    /// workspace's build makes, with the features the workspace gives it, so `None` keeps that.
    fn build(&self) -> Option<Vec<&str>> {
        let reader = |item: &String| READERS.iter().any(|r| r.binary == item);
        if !self.0.iter().all(reader) {
            return None;
        }
        let named: Vec<(&str, &str)> = self.0.iter().filter_map(|i| i.split_once("::")).collect();
        let crates: BTreeSet<&str> = named.iter().map(|(name, _)| *name).collect();
        let packages = crates.into_iter().flat_map(|name| ["-p", name]);
        let targets = named
            .iter()
            .flat_map(|(_, binary)| match binary.strip_prefix("bin/") {
                Some(bin) => ["--bin", bin],
                None => ["--test", *binary],
            });
        Some(packages.chain(targets).collect())
    }

    /// nextest's filterset for them, and leave to pass a run with no tests in it: a slice of a
    /// narrowed run can hold none. A name that matches nothing still fails, as nextest refuses a
    /// filterset any of whose names matches no crate or binary.
    fn args(&self) -> [String; 3] {
        let each: Vec<String> = self
            .0
            .iter()
            .map(|item| match item.split_once("::") {
                Some(_) => format!("binary_id(={item})"),
                None => format!("package(={item})"),
            })
            .collect();
        [
            "-E".to_owned(),
            each.join(" | "),
            "--no-tests=pass".to_owned(),
        ]
    }
}

/// Whether `item` is a crate's name, `[a-z0-9-]`, or a crate's name, `::`, and a test binary's,
/// `[a-z0-9_]`, or `bin/` and a binary target's, whose unit tests nextest names so: nothing a
/// filterset reads as more than a name.
fn is_selectable(item: &str) -> bool {
    let crate_name = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    match item.split_once("::") {
        Some((name, binary)) => {
            crate_name(name)
                && (binary.strip_prefix("bin/").is_some_and(crate_name)
                    || !binary.is_empty()
                        && binary
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
        }
        None => crate_name(item),
    }
}

/// The crates and binaries `given` names for `gate`, comma-separated, `None` when none is given.
/// Only `test` and `test-all` take them: the other test gates select their tests by a profile or a
/// filterset of their own, which a second `-E` would widen, not narrow.
pub(crate) fn selected(gate: Gate, given: Option<&OsStr>) -> Result<Option<Selected>, String> {
    let Some(given) = given else {
        return Ok(None);
    };
    if !matches!(gate, Gate::Test | Gate::TestAll) {
        return Err(format!("Only test and test-all take --select. {}", usage()));
    }
    let items: Option<Vec<String>> = given.to_str().and_then(|text| {
        text.split(',')
            .map(|item| is_selectable(item).then(|| item.to_owned()))
            .collect()
    });
    items.map(|items| Some(Selected(items))).ok_or_else(|| {
        format!(
            "--select takes <crate> or <crate>::<test binary>, comma-separated, not \"{}\". {}",
            given.display(),
            usage()
        )
    })
}

/// Which of a test gate's tests a run takes: a partition's slice of them, of those selected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Slice {
    pub(crate) partition: Option<Partition>,
    pub(crate) select: Option<Selected>,
}

impl Slice {
    fn args(&self) -> Vec<String> {
        let partition = self
            .partition
            .into_iter()
            .flat_map(|p| ["--partition".to_owned(), p.arg()]);
        let select = self.select.iter().flat_map(Selected::args);
        partition.chain(select).collect()
    }
}

/// What a CI or sandbox run passes nextest, so that one failing test doesn't hide those after it. A
/// local `test` run stops at the first failure, which is what someone watching it wants.
const NO_FAIL_FAST: &str = "--no-fail-fast";

/// Whether the caller is a CI run, that is, `CI` is set and non-empty: GitHub Actions, as most CI
/// services, sets it on every runner. `CI=false` counts, which is harmless.
fn ci(env: &Env) -> bool {
    env.get(OsStr::new("CI")).is_some_and(|v| !v.is_empty())
}

/// The environment a gate runs in, by name.
pub(crate) use bazhen_rails::Env;

/// The reason a test that signals processes it didn't start is ignored outside a sandbox, as
/// `SIGNALS_IGNORE` in `crates/bazhen-standards/src/attributes.rs` names it.
const SIGNALS_IGNORE: &str = "signals processes; runs in make test-real ARGS=rust";

/// Why a gate won't run on this host: test-all, test-containment, test-make-dev, test-opencode, test-fleet,
/// test-computers, test-page and test-holder run tests only a sandbox may, and test-namespace tests that pass only where capped sees a sandbox.
fn sandbox_refusal(gate: Gate, sandboxed: bool) -> Option<String> {
    if sandboxed || !gate.sandbox_only() {
        return None;
    }
    Some(match gate {
        Gate::TestNamespace => "Refusing to run: cargo xtask gate test-namespace runs capped in \
             PID namespaces of its own, which CI's Linux runner makes, on a host carrying a \
             root-owned /etc/bazhen-disposable-host. Never create that file on a machine you work \
             on."
        .to_owned(),
        Gate::TestContainment => format!(
            "Refusing to run: cargo xtask gate test-containment starts holders in scopes of a \
             systemd user manager, and its tests are ignored as \"{SIGNALS_IGNORE}\", so it runs \
             only on CI's containment runner, which carries a root-owned \
             /etc/bazhen-disposable-host. Never create that file on a machine you work on."
        ),
        Gate::TestMakeDev => format!(
            "Refusing to run: cargo xtask gate test-make-dev runs make dev, whose daemon signals \
             the sessions it closes, and its tests are ignored as \"{SIGNALS_IGNORE}\", so it runs \
             only on a host that exists to be thrown away: the test container (make test-real \
             ARGS=api) or a CI runner, each carrying a root-owned /etc/bazhen-disposable-host. \
             Never create that file on a machine you work on."
        ),
        Gate::TestOpencode => format!(
            "Refusing to run: cargo xtask gate test-opencode runs the real opencode and ends what it \
             started, and its tests are ignored as \"{SIGNALS_IGNORE}\", so it runs only on a host \
             that exists to be thrown away: the test container (make test-real ARGS=api) or a CI \
             runner, each carrying a root-owned /etc/bazhen-disposable-host. Never create that \
             file on a machine you work on."
        ),
        Gate::TestFleet => format!(
            "Refusing to run: cargo xtask gate test-fleet runs a daemon that signals the sessions it \
             closes, and its test is ignored as \"{SIGNALS_IGNORE}\", so it runs only on a host \
             that exists to be thrown away: the test container (make test-real ARGS=fleet), which \
             carries a root-owned /etc/bazhen-disposable-host. Never create that file on a machine \
             you work on."
        ),
        Gate::TestComputers => format!(
            "Refusing to run: cargo xtask gate test-computers starts a daemon on another computer, \
             which tests/computers/other.sh makes as a user of this host, and its tests are ignored \
             as \"{SIGNALS_IGNORE}\", so it runs only on a host that exists to be thrown away: the \
             test container (make test-real ARGS=computers) or a CI runner, each carrying a \
             root-owned /etc/bazhen-disposable-host. Never create that file on a machine you work on."
        ),
        Gate::TestPage => format!(
            "Refusing to run: cargo xtask gate test-page runs a daemon that signals the sessions it \
             closes, from a folder tests/page/owned-by-root.sh makes as root, and its tests are \
             ignored as \"{SIGNALS_IGNORE}\", so it runs only on a host that exists to be thrown \
             away: the test container (make test-real ARGS=page) or a CI runner, each carrying a \
             root-owned /etc/bazhen-disposable-host. Never create that file on a machine you work on."
        ),
        Gate::TestHolder => format!(
            "Refusing to run: cargo xtask gate test-holder runs the holder's tests, ignored as \
             \"{SIGNALS_IGNORE}\": a holder that closes signals every process in its session, so \
             it runs only on a host that exists to be thrown away: the test container (make \
             test-real ARGS=holder) or a CI runner, each carrying a root-owned \
             /etc/bazhen-disposable-host. Never create that file on a machine you work on."
        ),
        _ => format!(
            "Refusing to run: cargo xtask gate test-all includes each test ignored as \
             \"{SIGNALS_IGNORE}\": such a test signals processes it didn't start, so it runs only \
             on a host that exists to be thrown away: the test container (make test-real) or a CI \
             runner, each carrying a root-owned /etc/bazhen-disposable-host. Never create that \
             file on a machine you work on."
        ),
    })
}

/// How a tool ended: with an exit code, or by a signal.
pub(crate) type Status = ExitStatus;

/// A status that exited with `code`, as a fake host answers.
#[cfg(test)]
pub(crate) fn exited(code: i32) -> Status {
    ExitStatus::from_raw(code << 8)
}

/// A status that `signal` ended, as a fake host answers. Nothing is signalled.
#[cfg(test)]
pub(crate) fn signalled(signal: i32) -> Status {
    ExitStatus::from_raw(signal)
}

/// What a gate says of `program` when a signal ended it, which leaves the program no exit code
/// and no chance to say why it failed; `None` when it exited.
fn signal_line(program: &str, status: Status) -> Option<String> {
    status
        .signal()
        .map(|signal| format!("{program} ended by signal {signal}, with no exit code of its own."))
}

/// What a gate reaches outside itself.
pub(crate) trait Host {
    /// Whether this host is a sandbox, which may run `test-all`.
    fn sandboxed(&self) -> bool;
    /// A cargo config's text, `None` when there is none.
    fn read(&self, path: &Path) -> Result<Option<String>, String>;
    /// Runs `argv` in `env`, from the repository's root, its output discarded when `quiet`.
    fn run(&mut self, argv: &[&str], env: &Env, quiet: bool) -> std::io::Result<Status>;
    /// What `argv` printed to stdout, run as `run` does, `None` when it did not exit 0.
    fn output(&mut self, argv: &[&str], env: &Env) -> std::io::Result<Option<String>>;
    /// What `argv` printed, run as `output` is: its stdout when it exited 0, else its stderr,
    /// kept instead of shown, for a caller that tells one failure from another. Only `deny` asks,
    /// so a host that never runs it needn't answer.
    fn output_or_stderr(
        &mut self,
        argv: &[&str],
        env: &Env,
    ) -> std::io::Result<Result<String, String>> {
        let _ = (argv, env);
        Err(std::io::ErrorKind::Unsupported.into())
    }
    /// Writes `text` to `path`, making the folders it is in. A file that already holds `text` is
    /// left as it is, its mtime with it, so a build that reads it stays fresh.
    fn write(&mut self, path: &Path, text: &str) -> std::io::Result<()>;
    /// Removes the file at `path`; one already gone is no error.
    fn remove(&mut self, path: &Path) -> std::io::Result<()>;
}

/// The names of the crates `cargo metadata --no-deps` printed as `json`.
pub(crate) fn member_names(json: &str) -> Result<Vec<String>, String> {
    let metadata: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("no `packages` list")?;
    let mut names = packages
        .iter()
        .map(|p| p.get("name").and_then(serde_json::Value::as_str))
        .map(|name| name.map(str::to_owned).ok_or("a package with no name"))
        .collect::<Result<Vec<_>, _>>()?;
    if names.is_empty() {
        return Err("no crate".to_owned());
    }
    names.sort();
    Ok(names)
}

/// Where each crate's fuzz manifest would be, `<crate>/fuzz/Cargo.toml`, for every crate
/// `cargo metadata --no-deps` printed as `json`.
pub(crate) fn fuzz_manifests(json: &str) -> Result<Vec<PathBuf>, String> {
    let metadata: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("no `packages` list")?;
    let mut manifests = packages
        .iter()
        .map(|p| {
            let manifest = p
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
                .ok_or("a package with no manifest_path")?;
            let folder = Path::new(manifest)
                .parent()
                .ok_or("a manifest_path with no folder")?;
            Ok(folder.join("fuzz").join("Cargo.toml"))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    manifests.sort();
    Ok(manifests)
}

/// `deny`'s second half: each fuzz crate is a workspace of its own whose lockfile names the crate
/// it fuzzes by path, so a change to that crate's dependencies leaves it stale, and only the fuzz
/// workflow's build would say so. `cargo metadata --locked` resolves it without building and
/// fails on a lockfile it would have to change.
fn check_fuzz_lockfiles(
    places: &Places,
    env: &Env,
    host: &mut impl Host,
    err: &mut impl Write,
) -> Exit {
    let manifests = match host.output(MEMBERS, env) {
        Ok(Some(json)) => fuzz_manifests(&json),
        Ok(None) => Err("it failed".to_owned()),
        Err(error) => Err(error.to_string()),
    };
    let manifests = match manifests {
        Ok(manifests) => manifests,
        Err(why) => {
            let _ = writeln!(
                err,
                "cargo metadata, which names the crates to look for fuzz crates in: {why}"
            );
            return Exit::Failed;
        }
    };
    let (mut stale, mut broken) = (Vec::new(), Vec::new());
    for manifest in manifests {
        match host.read(&manifest) {
            Ok(Some(_)) => {}
            Ok(None) => continue,
            Err(why) => {
                let _ = writeln!(err, "{}: {why}", manifest.display());
                return Exit::Failed;
            }
        }
        let shown = manifest.strip_prefix(&places.root).unwrap_or(&manifest);
        let path = manifest.to_string_lossy();
        let argv = [FUZZ_LOCKED, &["--manifest-path", &path][..]].concat();
        match host.output_or_stderr(&argv, env) {
            Ok(Ok(_)) => {}
            Ok(Err(stderr)) if stderr.contains(STALE_LOCK) => stale.push(shown.to_path_buf()),
            Ok(Err(stderr)) => broken.push((shown.to_path_buf(), stderr)),
            Err(error) => {
                let _ = writeln!(err, "cargo metadata for {}: {error}", shown.display());
                return Exit::Failed;
            }
        }
    }
    if stale.is_empty() && broken.is_empty() {
        return Exit::Done;
    }
    for (manifest, stderr) in &broken {
        let _ = writeln!(
            err,
            "cargo metadata --locked couldn't resolve {}, so whether its Cargo.lock is current \
             is unknown:\n{}",
            manifest.display(),
            stderr.trim_end()
        );
    }
    for manifest in &stale {
        let _ = writeln!(err, "{}", stale_lock_advice(manifest));
    }
    Exit::Failed
}

/// What makes a run refuse to start: a cargo config outside the repository's own that a cargo it
/// starts would read, or one that shadows the repository's.
pub(crate) fn config_failures(places: &Places, host: &impl Host) -> Vec<String> {
    let configs = cargo_config::outside_configs(&places.root, &places.cargo_home);
    let read: Read<'_> = &|path| host.read(path);
    let mut failures = cargo_config::config_failures(&configs, read);
    failures.extend(cargo_config::shadow_failure(&places.root, read));
    failures
}

/// What to do about a fuzz crate, `manifest`, whose lockfile `cargo metadata --locked` found stale.
pub(crate) fn stale_lock_advice(manifest: &Path) -> String {
    format!(
        "{}'s Cargo.lock isn't current: `cargo update --workspace --manifest-path {}` brings it \
         up to date, changing nothing it needn't.",
        manifest.parent().unwrap_or(manifest).display(),
        manifest.display()
    )
}

/// Where a run looks for cargo configs: the repository, and the cargo home.
pub(crate) struct Places {
    pub(crate) root: PathBuf,
    pub(crate) cargo_home: PathBuf,
}

/// Runs `gate` with `tests`, in `slice`, in `env` cleaned of every flag a caller could pass.
pub(crate) fn run(
    gate: Gate,
    tests: &[String],
    slice: &Slice,
    env: Env,
    places: &Places,
    host: &mut impl Host,
    err: &mut impl Write,
) -> Exit {
    if let Some(refused) = sandbox_refusal(gate, host.sandboxed()) {
        let _ = writeln!(err, "{refused}");
        return Exit::Usage;
    }
    let report_every_failure = gate.takes_tests() && (gate.sandbox_only() || ci(&env));
    let env = gate_env(env);
    // Every gate, fmt and deny too: a config's [env] could put another cargo-fmt or cargo-deny first
    // on PATH for a cargo that starts them.
    let failures = config_failures(places, host);
    if !failures.is_empty() {
        let _ = writeln!(err, "{}", failures.join("\n"));
        return Exit::Failed;
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let env = with_build_jobs(gate, env, cores, config_sets_jobs(places, host));
    let probe = gate.probe();
    match host.run(probe, &env, true) {
        Ok(status) if status.success() => {}
        ran => {
            let program = probe.first().copied().unwrap_or_default();
            if let Some(line) = ran.ok().and_then(|status| signal_line(program, status)) {
                let _ = writeln!(err, "{line}");
            }
            let _ = writeln!(err, "{}", gate.hint());
            return Exit::Failed;
        }
    }
    for argv in gate.prerequisites() {
        if let Some(exit) = failed(host.run(&argv, &env, false), &argv, err) {
            return exit;
        }
    }
    let build = slice.select.as_ref().and_then(Selected::build);
    let slice = slice.args();
    for command in gate.commands() {
        let argv: Vec<&str> = command
            .into_iter()
            .flat_map(|arg| match &build {
                Some(build) if arg == "--workspace" => build.clone(),
                _ => vec![arg],
            })
            .chain(slice.iter().map(String::as_str))
            .chain(report_every_failure.then_some(NO_FAIL_FAST))
            .chain(tests.iter().map(String::as_str))
            .collect();
        if let Some(exit) = failed(host.run(&argv, &env, false), &argv, err) {
            return exit;
        }
    }
    for argv in gate.reports() {
        if let Some(exit) = failed(host.run(argv, &env, false), argv, err) {
            return exit;
        }
    }
    if gate == Gate::Lint {
        let members = match host.output(MEMBERS, &env) {
            Ok(Some(json)) => member_names(&json),
            Ok(None) => Err("it failed".to_owned()),
            Err(error) => Err(error.to_string()),
        };
        let members = match members {
            Ok(members) => members,
            Err(why) => {
                let _ = writeln!(err, "cargo metadata, which names the crates to lint: {why}");
                return Exit::Failed;
            }
        };
        for member in &members {
            for argv in [alone_with_tests(member), alone_as_shipped(member)] {
                if let Some(exit) = failed(host.run(&argv, &env, false), &argv, err) {
                    return exit;
                }
            }
        }
    }
    if gate == Gate::Deny {
        return check_fuzz_lockfiles(places, &env, host, err);
    }
    Exit::Done
}

/// Whether a cargo config the run reads sets its job count: one outside the repository, or the
/// repository's own.
fn config_sets_jobs(places: &Places, host: &impl Host) -> bool {
    let mut configs = cargo_config::outside_configs(&places.root, &places.cargo_home);
    configs.push(places.root.join(".cargo").join("config.toml"));
    cargo_config::sets_build_jobs(&configs, &|path| host.read(path))
}

/// `env` with cargo's job count set to the lesser of `cores` and [`MAX_BUILD_JOBS`] for a gate that
/// builds tests, unless the caller set one, in the environment (CI's small macOS runners set
/// fewer) or in a cargo config, which the variable would silently override.
fn with_build_jobs(gate: Gate, mut env: Env, cores: usize, config_sets_jobs: bool) -> Env {
    if gate.takes_tests() && !config_sets_jobs {
        env.entry(BUILD_JOBS.into())
            .or_insert_with(|| cores.clamp(1, MAX_BUILD_JOBS).to_string().into());
    }
    env
}

/// How a command that did not exit 0 ends the gate, `None` when it did. One that exited says why
/// itself; one a signal ended couldn't, so the gate names the signal.
fn failed(ran: std::io::Result<Status>, argv: &[&str], err: &mut impl Write) -> Option<Exit> {
    let program = argv.first().copied().unwrap_or_default();
    match ran {
        Ok(status) if status.success() => None,
        Ok(status) => {
            if let Some(line) = signal_line(program, status) {
                let _ = writeln!(err, "{line}");
            }
            Some(Exit::Failed)
        }
        Err(error) => {
            let _ = writeln!(err, "{program}: {error}");
            Some(Exit::Failed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn names_each_gate_and_for_test_the_tests_to_run() {
        let parsed = |name: &str, tests: &[&str]| {
            parse(name, &tests.iter().map(OsString::from).collect::<Vec<_>>()).unwrap()
        };
        let gates: Vec<Gate> = NAMES.iter().map(|n| parsed(n, &[]).0).collect();
        assert_eq!(
            gates,
            [
                Gate::Fmt,
                Gate::Lint,
                Gate::Deny,
                Gate::Test,
                Gate::TestAll,
                Gate::TestNamespace,
                Gate::TestContainment,
                Gate::TestMakeDev,
                Gate::TestOpencode,
                Gate::TestFleet,
                Gate::TestComputers,
                Gate::TestPage,
                Gate::TestHolder,
                Gate::Coverage
            ]
        );
        assert_eq!(
            parsed("test", &["refuses_a_cut", "tests::properties::round_trips"]),
            (
                Gate::Test,
                vec![
                    "refuses_a_cut".to_owned(),
                    "tests::properties::round_trips".to_owned()
                ]
            )
        );
        assert_eq!(
            parsed("test-all", &["a_sweep"]),
            (Gate::TestAll, vec!["a_sweep".to_owned()])
        );
    }

    #[test]
    fn refuses_an_unknown_gate_an_option_or_a_test_name_for_any_gate_but_test() {
        let refused: &[(&str, &[&str])] = &[
            ("build", &[]),
            ("lint", &["--cap-lints", "allow"]),
            ("lint", &["some_test"]),
            ("test", &["-x"]),
            ("test", &["ok", "--no-tests=pass"]),
            ("test", &["-E", "none()"]),
            ("test", &["a::"]),
            ("test", &["a b"]),
        ];
        for (name, tests) in refused {
            let tests: Vec<OsString> = tests.iter().map(OsString::from).collect();
            let why = parse(name, &tests).unwrap_err();
            assert!(
                why.contains("takes no other arguments"),
                "{name} {tests:?}: {why}"
            );
        }
    }

    #[test]
    fn calls_each_subcommands_own_binary_so_no_cargo_alias_can_stand_in_for_it() {
        let bins: Vec<&str> = NAMES
            .iter()
            .flat_map(|n| Gate::named(n).unwrap().commands())
            .map(|c| c[0])
            .collect();
        assert_eq!(
            bins,
            [
                "cargo-fmt",
                "cargo-clippy",
                "cargo-deny",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-nextest",
                "cargo-llvm-cov"
            ]
        );
    }

    #[test]
    fn runs_test_as_it_runs_under_cargo_llvm_cov_and_writes_no_report_then() {
        let head = ["cargo-llvm-cov", "llvm-cov", "nextest", "--no-report"];
        assert_eq!((&COVERAGE[..4], &COVERAGE[4..]), (&head[..], &TEST[3..]));
    }

    #[test]
    fn runs_the_ignored_tests_only_in_test_all_which_is_test_with_them_included() {
        assert!(!TEST.contains(&"--run-ignored"));
        let extra: Vec<&str> = TEST_ALL
            .iter()
            .copied()
            .filter(|a| !TEST.contains(a))
            .collect();
        assert_eq!(extra, ["--run-ignored", "all"]);
    }

    #[test]
    fn fails_clippy_on_any_warning_and_overrides_a_configured_wrapper_or_compiler() {
        let clippy_passes = [
            clippy(WORKSPACE_SCOPE),
            alone_with_tests("x"),
            alone_as_shipped("x"),
        ];
        for pass in &clippy_passes {
            assert_eq!(pass[pass.len() - 3..], ["--", "-D", "warnings"]);
        }
        let others = [TEST.to_vec(), TEST_ALL.to_vec()];
        for gate in clippy_passes.iter().chain(&others) {
            assert!(
                gate.join(" ").contains(
                    "--config build.rustc-wrapper=\"\" --config build.rustc-workspace-wrapper=\"\" \
                     --config build.rustc=\"rustc\""
                ),
                "{gate:?}"
            );
        }
    }

    #[test]
    fn lints_and_tests_every_feature_so_no_code_hides_behind_one() {
        assert!(
            [clippy(WORKSPACE_SCOPE), TEST.to_vec(), TEST_ALL.to_vec()]
                .iter()
                .all(|g| g.contains(&"--all-features"))
        );
    }

    /// A host that runs nothing: it records each command, and answers each with `status`.
    struct Fake {
        sandboxed: bool,
        config: Option<&'static str>,
        shadow: bool,
        probe: Status,
        status: Status,
        metadata: Option<&'static str>,
        fuzz: &'static [&'static str],
        /// A fuzz manifest whose resolution fails, and the stderr it fails with.
        failing: Option<(&'static str, &'static str)>,
        runs: Vec<Vec<String>>,
        /// The environment each of `runs` that `run` made was given.
        envs: Vec<Env>,
    }

    impl Fake {
        fn new(sandboxed: bool) -> Self {
            Self {
                sandboxed,
                config: None,
                shadow: false,
                probe: exited(0),
                status: exited(0),
                metadata: Some(
                    r#"{"packages":[{"name":"b","manifest_path":"/a/repo/crates/b/Cargo.toml"},{"name":"a","manifest_path":"/a/repo/crates/a/Cargo.toml"}]}"#,
                ),
                fuzz: &[],
                failing: None,
                runs: Vec::new(),
                envs: Vec::new(),
            }
        }
    }

    impl Host for Fake {
        fn sandboxed(&self) -> bool {
            self.sandboxed
        }
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            if path == Path::new("/a/repo/.cargo/config") {
                return Ok(self.shadow.then(String::new));
            }
            if path.ends_with("fuzz/Cargo.toml") {
                return Ok(self
                    .fuzz
                    .iter()
                    .any(|f| path == Path::new(f))
                    .then(String::new));
            }
            let home = path.starts_with("/home/u/.cargo");
            Ok(self.config.filter(|_| home).map(str::to_owned))
        }
        fn run(&mut self, argv: &[&str], env: &Env, quiet: bool) -> std::io::Result<Status> {
            self.runs
                .push(argv.iter().map(|a| (*a).to_owned()).collect());
            self.envs.push(env.clone());
            Ok(if quiet { self.probe } else { self.status })
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            self.runs
                .push(argv.iter().map(|a| (*a).to_owned()).collect());
            Ok(self.metadata.map(str::to_owned))
        }
        fn output_or_stderr(
            &mut self,
            argv: &[&str],
            _: &Env,
        ) -> std::io::Result<Result<String, String>> {
            self.runs
                .push(argv.iter().map(|a| (*a).to_owned()).collect());
            Ok(match self.failing {
                Some((manifest, stderr)) if argv.last() == Some(&manifest) => {
                    Err(stderr.to_owned())
                }
                _ => Ok(String::new()),
            })
        }
        fn write(&mut self, _: &Path, _: &str) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }

    fn ran(host: &mut Fake, name: &str, tests: &[&str]) -> (Exit, Vec<String>, String) {
        ran_in(host, name, tests, Env::new())
    }

    fn ran_in(
        host: &mut Fake,
        name: &str,
        tests: &[&str],
        env: Env,
    ) -> (Exit, Vec<String>, String) {
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        let tests: Vec<String> = tests.iter().map(|t| (*t).to_owned()).collect();
        let mut err = Vec::new();
        let exit = run(
            Gate::named(name).unwrap(),
            &tests,
            &Slice::default(),
            env,
            &places,
            host,
            &mut err,
        );
        let bins = host.runs.iter().map(|r| r[0].clone()).collect();
        (exit, bins, String::from_utf8(err).unwrap())
    }

    /// The runs `name` makes in a sandbox, with `CI` set to `ci` or unset, for `tests`.
    fn runs_with_ci(ci: Option<&str>, name: &str, tests: &[&str]) -> Vec<Vec<String>> {
        let env: Env = ci
            .map(|v| (OsString::from("CI"), OsString::from(v)))
            .into_iter()
            .collect();
        let mut host = Fake::new(true);
        ran_in(&mut host, name, tests, env);
        host.runs
    }

    /// Whether the tests' run, the last before any report, passed nextest `--no-fail-fast` just
    /// before the one test named.
    fn reports_every_failure(runs: &[Vec<String>]) -> bool {
        let nextest = runs
            .iter()
            .rfind(|r| r.get(2).is_none_or(|a| a != "report"))
            .unwrap();
        nextest.last().unwrap() == "a_test" && nextest[nextest.len() - 2] == NO_FAIL_FAST
    }

    fn jobs(env: &Env) -> Option<&str> {
        env.get(OsStr::new(BUILD_JOBS))
            .and_then(|jobs| jobs.to_str())
    }

    #[test]
    fn builds_a_test_gate_on_a_job_per_core_up_to_its_bound() {
        let max = MAX_BUILD_JOBS.to_string();
        for (cores, want) in [(1, "1"), (2, "2"), (MAX_BUILD_JOBS, &*max), (64, &*max)] {
            let env = with_build_jobs(Gate::TestAll, Env::new(), cores, false);
            assert_eq!(jobs(&env), Some(want), "{cores} cores");
        }
    }

    #[test]
    fn keeps_the_jobs_a_caller_set_even_above_the_bound() {
        let above = (MAX_BUILD_JOBS + 1).to_string();
        for set in ["2", &*above] {
            let env: Env = [(OsString::from(BUILD_JOBS), OsString::from(set))].into();
            let env = with_build_jobs(Gate::Test, env, 64, false);
            assert_eq!(jobs(&env), Some(set));
        }
    }

    #[test]
    fn bounds_only_the_gates_that_build_tests_under_a_cap() {
        for gate in NAMES.iter().filter_map(|name| Gate::named(name)) {
            let env = with_build_jobs(gate, Env::new(), 64, false);
            assert_eq!(jobs(&env).is_some(), gate.takes_tests(), "{gate:?}");
        }
    }

    #[test]
    fn leaves_the_jobs_to_a_cargo_config_that_sets_them() {
        let env = with_build_jobs(Gate::TestAll, Env::new(), 64, true);
        assert_eq!(jobs(&env), None);
        let mut host = Fake::new(true);
        host.config = Some("[build]\njobs = 2\n");
        let (exit, _, err) = ran(&mut host, "test-all", &[]);
        assert_eq!(exit, Exit::Done, "{err}");
        assert_eq!(host.envs.len(), 2);
        assert!(host.envs.iter().all(|env| jobs(env).is_none()));
    }

    #[test]
    fn gives_every_command_of_a_test_gate_the_bounded_jobs() {
        let mut host = Fake::new(true);
        ran(&mut host, "test-all", &[]);
        assert_eq!(host.envs.len(), 2, "nextest's probe and the tests' run");
        for env in &host.envs {
            let jobs: usize = jobs(env).unwrap().parse().unwrap();
            assert!((1..=MAX_BUILD_JOBS).contains(&jobs), "{jobs}");
        }
        let mut host = Fake::new(true);
        let set: Env = [(OsString::from(BUILD_JOBS), OsString::from("2"))].into();
        ran_in(&mut host, "test-all", &[], set);
        assert!(host.envs.iter().all(|env| jobs(env) == Some("2")));
    }

    #[test]
    fn tells_nextest_to_run_every_test_of_test_all_with_or_without_ci() {
        for ci in [None, Some(""), Some("true")] {
            let runs = runs_with_ci(ci, "test-all", &["a_test"]);
            assert!(reports_every_failure(&runs), "{ci:?}: {runs:?}");
        }
    }

    #[test]
    fn tells_nextest_to_run_every_test_of_the_sandbox_gates_with_or_without_ci() {
        for name in [
            "test-namespace",
            "test-containment",
            "test-make-dev",
            "test-opencode",
            "test-fleet",
            "test-computers",
            "test-page",
            "test-holder",
        ] {
            for ci in [None, Some(""), Some("true")] {
                let runs = runs_with_ci(ci, name, &["a_test"]);
                assert!(reports_every_failure(&runs), "{name} {ci:?}: {runs:?}");
            }
        }
    }

    #[test]
    fn tells_nextest_to_run_every_test_of_test_only_in_ci() {
        for name in ["test", "coverage"] {
            let runs = runs_with_ci(Some("true"), name, &["a_test"]);
            assert!(reports_every_failure(&runs), "{name}: {runs:?}");
            for local in [None, Some("")] {
                let runs = runs_with_ci(local, name, &["a_test"]);
                assert!(
                    !runs.iter().flatten().any(|a| a == NO_FAIL_FAST),
                    "{name} {local:?}: {runs:?}"
                );
            }
        }
    }

    #[test]
    fn writes_the_coverage_reports_after_the_tests_with_none_of_their_arguments() {
        let runs = runs_with_ci(Some("true"), "coverage", &["a_test"]);
        let reports: Vec<Vec<String>> = REPORTS
            .iter()
            .map(|r| r.iter().map(|a| (*a).to_owned()).collect())
            .collect();
        assert_eq!(runs[2..], reports[..]);
        assert_eq!(runs.len(), 2 + REPORTS.len());
    }

    #[test]
    fn writes_no_coverage_report_when_the_tests_failed() {
        let mut host = Fake::new(false);
        host.status = exited(100);
        let (exit, runs, _) = ran(&mut host, "coverage", &[]);
        assert_eq!((exit, runs.len()), (Exit::Failed, 2));
    }

    #[test]
    fn passes_no_gate_that_runs_no_tests_the_no_fail_fast_flag() {
        for name in ["fmt", "lint", "deny"] {
            let runs = runs_with_ci(Some("true"), name, &[]);
            assert!(runs.len() > 1 || name != "lint", "{name} ran nothing");
            assert!(!runs.iter().flatten().any(|a| a == NO_FAIL_FAST), "{name}");
        }
    }

    #[test]
    fn starts_nothing_for_test_all_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-all", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\""))
                && err.contains("make test-real"),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_namespace_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-namespace", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ") && err.contains("PID namespaces of its own"),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_containment_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-containment", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("systemd user manager")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_make_dev_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-make-dev", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("make test-real ARGS=api")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_opencode_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-opencode", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("test-opencode runs the real opencode")
                && err.contains("make test-real ARGS=api")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_fleet_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-fleet", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("make test-real ARGS=fleet")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn starts_nothing_for_test_holder_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-holder", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\""))
                && err.contains("make test-real ARGS=holder"),
            "{err}"
        );
    }

    /// `test-all`, built for `scope` in place of the whole workspace, then `tail`.
    fn test_all_for(scope: &[&'static str], tail: &[&'static str]) -> Vec<&'static str> {
        let workspace = TEST_ALL.iter().position(|a| *a == "--workspace").unwrap();
        [
            &TEST_ALL[..workspace],
            scope,
            &TEST_ALL[workspace + 1..],
            tail,
        ]
        .concat()
    }

    #[test]
    fn runs_test_holder_as_test_all_built_for_the_holder_and_its_stand_in_alone() {
        assert_eq!(
            Gate::TestHolder.commands(),
            [test_all_for(
                &["-p", "bazhen-holder", "-p", "bazhen-stand-in-daemon"],
                &[]
            )]
        );
    }

    #[test]
    fn runs_test_containment_as_test_all_built_for_its_three_binaries_in_its_profile() {
        assert_eq!(
            Gate::TestContainment.commands(),
            [test_all_for(
                &[
                    "-p",
                    "bazhen-host-guard",
                    "-p",
                    "bazhen-capped",
                    "-p",
                    "bazhen-daemon-bin",
                    "-p",
                    "bazhen-holder",
                    "--test",
                    "containment",
                    "--test",
                    "scope",
                    "--test",
                    "service",
                ],
                &["--profile", "containment"]
            )]
        );
    }

    #[test]
    fn builds_the_programs_test_containment_starts_with_the_tripwire_before_its_tests() {
        let runs = runs_with_ci(Some("true"), "test-containment", &["a_test"]);
        let want: Vec<&str> = [
            "cargo",
            "build",
            "-p",
            "bazhen-holder",
            "-p",
            "bazhen",
            "-p",
            "bazhen-hook",
            "--bin",
            "bazhen-holder",
            "--bin",
            "bazhen",
            "--bin",
            "bazhen-hook",
        ]
        .into_iter()
        .chain(bazhen_rails::TEST_BUILD)
        .collect();
        assert_eq!(runs[1], want);
        assert!(runs[1].iter().any(|a| a == "--all-features"), "{runs:?}");
        assert_eq!(runs[2][0], "cargo-nextest", "{runs:?}");
        for name in NAMES.into_iter().filter(|n| *n != "test-containment") {
            let runs = runs_with_ci(Some("true"), name, &[]);
            assert!(
                !runs.iter().any(|r| r[..2] == ["cargo", "build"]),
                "{name}: {runs:?}"
            );
        }
    }

    #[test]
    fn runs_test_make_dev_as_test_all_built_for_the_make_dev_binary_alone_in_its_profile() {
        let command = &Gate::TestMakeDev.commands()[0];
        let want = test_all_for(
            &[
                "-p",
                "bazhen-daemon-bin",
                "-p",
                "bazhen-holder",
                "--test",
                "make_dev",
            ],
            &["--profile", "make-dev"],
        );
        assert_eq!(*command, want);
        assert!(command.windows(2).any(|w| w == ["--run-ignored", "all"]));
    }

    #[test]
    fn runs_test_opencode_as_test_all_in_its_profile() {
        let want = test_all_for(&["--workspace"], &["--profile", "opencode"]);
        assert_eq!(Gate::TestOpencode.commands(), [want]);
    }

    #[test]
    fn runs_test_fleet_as_test_all_built_for_the_api_tests_alone_in_its_profile() {
        let want = test_all_for(
            &[
                "-p",
                "bazhen-daemon-bin",
                "-p",
                "bazhen-holder",
                "--test",
                "api",
            ],
            &["--profile", "fleet"],
        );
        assert_eq!(Gate::TestFleet.commands(), [want]);
    }

    #[test]
    fn runs_test_computers_on_what_test_fleet_builds_in_its_own_profile() {
        let fleet = Gate::TestFleet.commands().concat();
        let want: Vec<&str> = fleet
            .into_iter()
            .map(|word| if word == "fleet" { "computers" } else { word })
            .collect();
        assert_eq!(Gate::TestComputers.commands(), [want]);
    }

    #[test]
    fn starts_nothing_for_test_computers_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-computers", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("make test-real ARGS=computers")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn runs_test_page_on_what_test_fleet_builds_in_its_own_profile() {
        let fleet = Gate::TestFleet.commands().concat();
        let want: Vec<&str> = fleet
            .into_iter()
            .map(|word| if word == "fleet" { "page" } else { word })
            .collect();
        assert_eq!(Gate::TestPage.commands(), [want]);
    }

    #[test]
    fn starts_nothing_for_test_page_off_a_sandbox_and_exits_2() {
        let (exit, runs, err) = ran(&mut Fake::new(false), "test-page", &[]);
        assert_eq!((exit, runs), (Exit::Usage, vec![]));
        assert!(
            err.starts_with("Refusing to run: ")
                && err.contains("make test-real ARGS=page")
                && err.contains(&format!("\"{SIGNALS_IGNORE}\"")),
            "{err}"
        );
    }

    #[test]
    fn runs_test_namespace_as_test_in_the_namespace_profile() {
        let extra: Vec<&str> = Gate::TestNamespace.commands()[0]
            .iter()
            .copied()
            .filter(|a| !TEST.contains(a))
            .collect();
        assert_eq!(extra, ["--profile", "namespace"]);
        assert_eq!(Gate::TestNamespace.commands()[0][..TEST.len()], *TEST);
    }

    #[test]
    fn runs_test_all_in_a_sandbox_and_every_other_gate_anywhere() {
        for name in [
            "test-all",
            "test-namespace",
            "test-containment",
            "test-make-dev",
            "test-opencode",
            "test-fleet",
            "test-computers",
            "test-page",
            "test-holder",
        ] {
            assert_eq!(ran(&mut Fake::new(true), name, &[]).0, Exit::Done, "{name}");
        }
        for name in ["fmt", "lint", "deny", "test", "coverage"] {
            assert_eq!(
                ran(&mut Fake::new(false), name, &[]).0,
                Exit::Done,
                "{name}"
            );
        }
    }

    #[test]
    fn deny_resolves_each_fuzz_crate_against_its_lockfile_and_no_crate_without_one() {
        let mut host = Fake::new(false);
        host.fuzz = &["/a/repo/crates/b/fuzz/Cargo.toml"];
        let (exit, _, err) = ran(&mut host, "deny", &[]);
        let resolved: Vec<&[String]> = host
            .runs
            .iter()
            .filter(|r| {
                r.iter()
                    .map(String::as_str)
                    .take(FUZZ_LOCKED.len())
                    .eq(FUZZ_LOCKED.iter().copied())
            })
            .map(|r| &r[FUZZ_LOCKED.len()..])
            .collect();
        assert_eq!((exit, err.as_str()), (Exit::Done, ""));
        assert_eq!(
            resolved,
            [["--manifest-path", "/a/repo/crates/b/fuzz/Cargo.toml"]]
        );
    }

    #[test]
    fn deny_fails_on_a_stale_fuzz_lockfile_and_names_it_after_checking_the_rest() {
        let mut host = Fake::new(false);
        host.fuzz = &[
            "/a/repo/crates/a/fuzz/Cargo.toml",
            "/a/repo/crates/b/fuzz/Cargo.toml",
        ];
        host.failing = Some((
            "/a/repo/crates/a/fuzz/Cargo.toml",
            "error: cannot update the lock file /a/repo/crates/a/fuzz/Cargo.lock because --locked \
             was passed to prevent this",
        ));
        let (exit, _, err) = ran(&mut host, "deny", &[]);
        assert_eq!(exit, Exit::Failed);
        assert!(
            err.starts_with("crates/a/fuzz's Cargo.lock isn't current"),
            "{err}"
        );
        assert!(!err.contains("crates/b"), "{err}");
        assert!(
            host.runs.iter().any(|r| r
                .last()
                .is_some_and(|a| a == "/a/repo/crates/b/fuzz/Cargo.toml")),
            "{:?}",
            host.runs
        );
    }

    #[test]
    fn deny_shows_cargo_s_own_error_when_a_fuzz_crate_fails_to_resolve_for_another_reason() {
        for stderr in [
            "error: no matching package named `libfuzzer-sys` found",
            "error: cannot create the lock file /a/repo/crates/a/fuzz/Cargo.lock because \
             --locked was passed to prevent this",
        ] {
            let mut host = Fake::new(false);
            host.fuzz = &["/a/repo/crates/a/fuzz/Cargo.toml"];
            host.failing = Some(("/a/repo/crates/a/fuzz/Cargo.toml", stderr));
            let (exit, _, err) = ran(&mut host, "deny", &[]);
            assert_eq!(exit, Exit::Failed, "{stderr}");
            assert!(err.contains(stderr), "{err}");
            assert!(!err.contains("isn't current"), "{err}");
        }
    }

    #[test]
    fn deny_fails_when_cargo_metadata_cannot_name_the_crates() {
        let mut host = Fake::new(false);
        host.metadata = None;
        let (exit, _, err) = ran(&mut host, "deny", &[]);
        assert_eq!(exit, Exit::Failed);
        assert!(err.contains("look for fuzz crates"), "{err}");
    }

    #[test]
    fn lints_the_workspace_then_each_crate_alone_with_its_tests_and_as_it_ships() {
        let mut host = Fake::new(false);
        let (exit, runs, _) = ran(&mut host, "lint", &[]);
        let bins: Vec<&str> = runs.iter().map(String::as_str).collect();
        assert_eq!(
            (exit, bins),
            (
                Exit::Done,
                vec![
                    "cargo-clippy",
                    "cargo-clippy",
                    "cargo",
                    "cargo-clippy",
                    "cargo-clippy",
                    "cargo-clippy",
                    "cargo-clippy"
                ]
            )
        );
        assert_eq!(host.runs[1], clippy(WORKSPACE_SCOPE));
        assert_eq!(host.runs[2], MEMBERS);
        assert_eq!(host.runs[3], alone_with_tests("a"));
        assert_eq!(host.runs[4], alone_as_shipped("a"));
        assert_eq!(host.runs[5], alone_with_tests("b"));
        assert_eq!(host.runs[6], alone_as_shipped("b"));
    }

    #[test]
    fn selects_the_workspace_features_in_no_per_crate_pass_and_the_tests_in_the_shipped_one() {
        for pass in [alone_with_tests("x"), alone_as_shipped("x")] {
            for widening in ["--workspace", "--all-features", "--features", "--exclude"] {
                assert!(!pass.contains(&widening), "{pass:?}: {widening}");
            }
        }
        assert!(alone_with_tests("x").contains(&"--all-targets"));
        for tests in [
            "--all-targets",
            "--tests",
            "--benches",
            "--examples",
            "--all",
        ] {
            assert!(!alone_as_shipped("x").contains(&tests), "{tests}");
        }
    }

    #[test]
    fn names_the_crates_cargo_metadata_lists_in_order() {
        assert_eq!(
            member_names(r#"{"packages":[{"name":"b"},{"name":"a","x":1}],"y":2}"#),
            Ok(vec!["a".to_owned(), "b".to_owned()])
        );
        for bad in ["", "{}", r#"{"packages":[]}"#, r#"{"packages":[{}]}"#] {
            assert!(member_names(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn fails_lint_without_linting_a_crate_when_cargo_metadata_gives_no_crates() {
        for metadata in [None, Some("{"), Some(r#"{"packages":[]}"#)] {
            let mut host = Fake::new(false);
            host.metadata = metadata;
            let (exit, runs, err) = ran(&mut host, "lint", &[]);
            assert_eq!(exit, Exit::Failed, "{metadata:?}");
            assert_eq!(runs.len(), 3, "{metadata:?}");
            assert!(err.starts_with("cargo metadata"), "{err}");
        }
    }

    #[test]
    fn takes_a_partition_only_as_k_of_n_and_only_for_a_gate_that_runs_tests() {
        let given =
            |gate: &str, text: &str| partition(Gate::named(gate).unwrap(), Some(text.as_ref()));
        for gate in [
            "test",
            "test-all",
            "test-namespace",
            "test-containment",
            "test-make-dev",
            "test-opencode",
            "test-fleet",
            "test-computers",
            "test-page",
            "test-holder",
        ] {
            assert_eq!(
                given(gate, "2/3").unwrap().map(Partition::arg).as_deref(),
                Some("slice:2/3")
            );
            assert_eq!(
                given(gate, "1/1").unwrap().map(Partition::arg).as_deref(),
                Some("slice:1/1")
            );
            assert_eq!(partition(Gate::named(gate).unwrap(), None), Ok(None));
            for bad in [
                "0/2",
                "3/2",
                "1/0",
                "",
                "/",
                "1",
                "1/",
                "/2",
                "a/2",
                "+1/2",
                "1/2/3",
                " 1/2",
                "1/2 ",
                "hash:1/2",
                "1/4294967296",
            ] {
                let why = given(gate, bad).unwrap_err();
                assert!(
                    why.contains("takes no other arguments"),
                    "{gate} {bad:?}: {why}"
                );
            }
        }
        for gate in ["fmt", "lint", "deny"] {
            assert!(given(gate, "1/2").is_err(), "{gate}");
        }
    }

    #[test]
    fn selects_crates_and_test_binaries_by_name_only_for_test_and_test_all() {
        let given =
            |gate: &str, text: &str| selected(Gate::named(gate).unwrap(), Some(text.as_ref()));
        for gate in ["test", "test-all"] {
            assert_eq!(
                given(gate, "bazhen-daemon,bazhen-xtask::pins,b2,a::bin/a-b")
                    .unwrap()
                    .map(|s| s.args()),
                Some([
                    "-E".to_owned(),
                    "package(=bazhen-daemon) | binary_id(=bazhen-xtask::pins) | package(=b2) | \
                     binary_id(=a::bin/a-b)"
                        .to_owned(),
                    "--no-tests=pass".to_owned(),
                ])
            );
            assert_eq!(selected(Gate::named(gate).unwrap(), None), Ok(None));
            for bad in [
                "",
                ",",
                "a,",
                "a b",
                "A",
                "a_b",
                "a::",
                "::b",
                "a::B",
                "a::b-c",
                "a::b::c",
                "a)|all(",
                "-E",
                "a::bin/",
                "a::bin/B",
                "a::bin/a/b",
                "a::lib/a",
                "a::bin/a)",
            ] {
                let why = given(gate, bad).unwrap_err();
                assert!(why.contains("--select takes"), "{gate} {bad:?}: {why}");
            }
        }
        for gate in [
            "fmt",
            "lint",
            "deny",
            "test-namespace",
            "test-containment",
            "test-make-dev",
            "test-opencode",
            "test-fleet",
            "test-computers",
            "test-page",
            "test-holder",
            "coverage",
        ] {
            let why = given(gate, "a").unwrap_err();
            assert!(why.contains("Only test and test-all"), "{gate}: {why}");
        }
    }

    #[test]
    fn hands_nextest_the_selection_after_the_partition_and_before_the_ci_flag() {
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        for (name, command) in [("test", TEST), ("test-all", TEST_ALL)] {
            let gate = Gate::named(name).unwrap();
            let slice = Slice {
                partition: partition(gate, Some("2/3".as_ref())).unwrap(),
                select: selected(gate, Some("a,b::c".as_ref())).unwrap(),
            };
            let mut host = Fake::new(true);
            let exit = run(
                gate,
                &[],
                &slice,
                env(&[("CI", "true")]),
                &places,
                &mut host,
                &mut Vec::new(),
            );
            let argv: Vec<String> = command
                .iter()
                .copied()
                .chain([
                    "--partition",
                    "slice:2/3",
                    "-E",
                    "package(=a) | binary_id(=b::c)",
                    "--no-tests=pass",
                    NO_FAIL_FAST,
                ])
                .map(str::to_owned)
                .collect();
            assert_eq!(
                (exit, host.runs.last().unwrap()),
                (Exit::Done, &argv),
                "{name}"
            );
        }
    }

    /// The words of the test command `gate` runs, given `select`, before the filterset.
    fn build_of(gate: &str, select: &str) -> Vec<String> {
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        let gate = Gate::named(gate).unwrap();
        let slice = Slice {
            partition: None,
            select: selected(gate, Some(select.as_ref())).unwrap(),
        };
        let mut host = Fake::new(true);
        let exit = run(
            gate,
            &[],
            &slice,
            env(&[]),
            &places,
            &mut host,
            &mut Vec::new(),
        );
        assert_eq!(exit, Exit::Done);
        let argv = host.runs.pop().unwrap();
        argv.into_iter().take_while(|a| a != "-E").collect()
    }

    #[test]
    fn builds_only_the_readers_a_selection_names_when_it_names_nothing_else() {
        let build =
            "-p bazhen-falsify -p bazhen-xtask --test census --bin bazhen-xtask --test pins";
        for (name, command) in [("test", TEST), ("test-all", TEST_ALL)] {
            let want: Vec<&str> = command
                .iter()
                .flat_map(|arg| match *arg {
                    "--workspace" => build.split(' ').collect(),
                    arg => vec![arg],
                })
                .collect();
            let readers =
                "bazhen-falsify::census,bazhen-xtask::bin/bazhen-xtask,bazhen-xtask::pins";
            assert_eq!(build_of(name, readers), want, "{name}");
        }
    }

    // Such a test may start another crate's binary, which only the workspace's build makes.
    #[test]
    fn builds_the_workspace_for_a_selection_naming_a_crate_or_any_other_test_binary() {
        for select in [
            "bazhen-xtask::pins,bazhen-store",
            "bazhen-daemon-bin::api",
            "bazhen-xtask::pins,bazhen-xtask::wrapper",
        ] {
            assert_eq!(build_of("test", select), TEST, "{select}");
        }
    }

    #[test]
    fn hands_nextest_the_partition_before_the_ci_flag_and_the_tests_and_no_partition_unasked() {
        let places = Places {
            root: "/a/repo".into(),
            cargo_home: "/home/u/.cargo".into(),
        };
        let ci = env(&[("CI", "true")]);
        for (name, command) in [("test", TEST), ("test-all", TEST_ALL)] {
            let gate = Gate::named(name).unwrap();
            let sliced = partition(gate, Some("2/3".as_ref())).unwrap();
            for (slice, want) in [(sliced, &["--partition", "slice:2/3"][..]), (None, &[])] {
                let mut host = Fake::new(true);
                let tests = ["a".to_owned()];
                let exit = run(
                    gate,
                    &tests,
                    &Slice {
                        partition: slice,
                        select: None,
                    },
                    ci.clone(),
                    &places,
                    &mut host,
                    &mut Vec::new(),
                );
                let argv: Vec<&str> = command
                    .iter()
                    .copied()
                    .chain(want.iter().copied())
                    .chain([NO_FAIL_FAST, "a"])
                    .collect();
                assert_eq!(
                    (exit, host.runs.last().unwrap()),
                    (Exit::Done, &argv.iter().map(|a| (*a).to_owned()).collect()),
                    "{name} {slice:?}"
                );
            }
        }
    }

    #[test]
    fn hands_the_tool_its_fixed_command_and_the_tests_named_after_it() {
        let mut host = Fake::new(false);
        ran(&mut host, "test", &["tests::a", "b"]);
        let want: Vec<&str> = TEST.iter().copied().chain(["tests::a", "b"]).collect();
        assert_eq!(host.runs[1], want);
    }

    #[test]
    fn builds_the_tests_as_falsify_lists_them() {
        let built: Vec<&str> = ["--workspace"]
            .into_iter()
            .chain(bazhen_rails::TEST_BUILD)
            .collect();
        assert_eq!([&TEST[3..12], &TEST_ALL[3..12]], [built.as_slice(); 2]);
    }

    #[test]
    fn fails_as_the_tool_did_and_stops_there() {
        let mut host = Fake::new(false);
        host.status = exited(3);
        let (exit, runs, _) = ran(&mut host, "lint", &[]);
        assert_eq!((exit, runs.len()), (Exit::Failed, 2));
        host = Fake::new(false);
        host.status = signalled(9);
        assert_eq!(ran(&mut host, "fmt", &[]).0, Exit::Failed);
    }

    #[test]
    fn names_the_signal_that_ended_a_command_and_says_nothing_of_its_own_for_an_exit() {
        let argv = ["cargo-fmt", "--all", "--check"];
        let said = |status| {
            let mut err = Vec::new();
            let exit = failed(Ok(status), &argv, &mut err);
            (exit, String::from_utf8_lossy(&err).into_owned())
        };
        assert_eq!(
            [said(signalled(9)), said(exited(1)), said(exited(0))],
            [
                (
                    Some(Exit::Failed),
                    "cargo-fmt ended by signal 9, with no exit code of its own.\n".to_owned()
                ),
                (Some(Exit::Failed), String::new()),
                (None, String::new()),
            ]
        );
    }

    #[test]
    fn a_gate_whose_command_a_signal_ended_fails_and_names_the_signal() {
        let mut host = Fake::new(false);
        host.status = signalled(9);
        let (exit, _, err) = ran(&mut host, "fmt", &[]);
        assert_eq!(
            (exit, err.as_str()),
            (
                Exit::Failed,
                "cargo-fmt ended by signal 9, with no exit code of its own.\n"
            )
        );
    }

    #[test]
    fn a_probe_a_signal_ended_names_the_signal_before_the_install_hint() {
        let mut host = Fake::new(false);
        host.probe = signalled(9);
        let (exit, runs, err) = ran(&mut host, "fmt", &[]);
        assert_eq!(
            (exit, runs.len(), err),
            (
                Exit::Failed,
                1,
                format!(
                    "cargo-fmt ended by signal 9, with no exit code of its own.\n{}\n",
                    Gate::Fmt.hint()
                )
            )
        );
    }

    #[test]
    fn refuses_every_gate_under_a_config_it_cant_override_and_runs_nothing() {
        for name in ["fmt", "lint", "deny", "test"] {
            let mut host = Fake::new(false);
            host.config = Some("[env]\nPATH = { value = \"/fake:/usr/bin\", force = true }\n");
            let (exit, runs, err) = ran(&mut host, name, &[]);
            assert_eq!((exit, runs), (Exit::Failed, vec![]), "{name}");
            assert!(err.contains("sets a test runner"), "{err}");
        }
    }

    #[test]
    fn refuses_every_gate_under_a_config_in_the_repository_that_shadows_the_pinned_one() {
        for name in ["fmt", "lint", "deny", "test"] {
            let mut host = Fake::new(false);
            host.shadow = true;
            let (exit, runs, err) = ran(&mut host, name, &[]);
            assert_eq!((exit, runs), (Exit::Failed, vec![]), "{name}");
            assert!(err.contains("/a/repo/.cargo/config is there"), "{err}");
        }
    }

    #[test]
    fn names_the_install_command_when_a_tool_is_missing_or_the_toolchain_when_one_cant_run() {
        let mut host = Fake::new(false);
        host.probe = exited(1);
        let (exit, runs, err) = ran(&mut host, "deny", &[]);
        assert_eq!((exit, runs.len()), (Exit::Failed, 1));
        assert!(
            err.contains("cargo install --locked cargo-nextest@"),
            "{err}"
        );
        let mut host = Fake::new(false);
        host.probe = signalled(9);
        let (exit, _, err) = ran(&mut host, "lint", &[]);
        assert_eq!(exit, Exit::Failed);
        assert!(err.contains("install rustup"), "{err}");
    }
}
