use std::ffi::OsString;
use std::io::Write;

use clap::error::ErrorKind;
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};

use crate::affected;
use crate::check_pr;
use crate::fuzz;
use crate::gate::{self, Env, Host, Places, Slice};
use crate::schema;

/// How a command ended: a contract the scripts that call xtask branch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    Done,
    Failed,
    Usage,
}

impl Exit {
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Failed => 1,
            Self::Usage => 2,
        }
    }
}

fn command() -> Command {
    Command::new("xtask")
        .bin_name("cargo xtask")
        .about("The repository's own commands.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .subcommand_required(true)
        .subcommand(
            Command::new("gate")
                .about(
                    "Run one of the Rust gates: fmt, lint, deny, test, test-all, test-namespace, \
                     test-containment, test-make-dev, test-opencode, test-fleet, test-computers, test-page or test-holder",
                )
                .disable_help_flag(true)
                .arg(
                    Arg::new("gate")
                        .required(true)
                        .value_parser(value_parser!(OsString)),
                )
                .arg(
                    Arg::new("partition")
                        .long("partition")
                        .value_parser(value_parser!(OsString)),
                )
                .arg(
                    Arg::new("select")
                        .long("select")
                        .value_parser(value_parser!(OsString)),
                )
                .arg(
                    Arg::new("tests")
                        .action(ArgAction::Append)
                        .value_parser(value_parser!(OsString)),
                ),
        )
        .subcommand(
            Command::new("affected")
                .about(
                    "Print which of CI's test jobs a change can affect, as $GITHUB_OUTPUT lines: \
                     on a pull_request, its change from its merge base with --base to HEAD",
                )
                .disable_help_flag(true)
                .arg(Arg::new("event").long("event").required(true))
                .arg(Arg::new("base").long("base")),
        )
        .subcommand(
            Command::new("check-pr")
                .about(
                    "Run the gates CI would run for the pull request of this branch, by its change \
                     from its merge base with --base to HEAD, less those that need a sandbox",
                )
                .disable_help_flag(true)
                .arg(Arg::new("base").long("base").default_value(check_pr::BASE)),
        )
        .subcommand(
            Command::new("job-passed")
                .about(
                    "Pass when a CI job passed, or was skipped by a select that succeeded and \
                     said it needn't run: --job and --select are the jobs' results, --runs \
                     select's output for the job",
                )
                .disable_help_flag(true)
                .arg(Arg::new("job").long("job").required(true))
                .arg(Arg::new("select").long("select").required(true))
                .arg(Arg::new("runs").long("runs").required(true)),
        )
        .subcommand(
            Command::new("fuzz-build")
                .about(
                    "Build the fuzz targets of the crates --crates names, comma-separated, or of \
                     every crate with all, on the toolchain .github/fuzz.env pins, each crate's \
                     fuzz lockfile checked first",
                )
                .disable_help_flag(true)
                .arg(Arg::new("crates").long("crates").required(true)),
        )
        .subcommand(
            Command::new("schema")
                .about(
                    "Write the protocol's JSON Schema and corpus into target/protocol-shadow, \
                     its zod into packages/protocol/src/gen, and the holder's and preset files' \
                     fixtures into packages/protocol/fixtures; with --check, write none: hold \
                     the committed files to them, and schemars to the protocol crates' tests",
                )
                .disable_help_flag(true)
                .arg(Arg::new("check").long("check").action(ArgAction::SetTrue)),
        )
}

/// What a command reaches outside itself: the environment it was started in, where the
/// repository and the cargo home are, and the host that runs tools.
pub(crate) struct World<'a, H: Host> {
    pub(crate) env: Env,
    pub(crate) places: Places,
    pub(crate) host: &'a mut H,
}

fn fuzz_build<H: Host>(matches: &ArgMatches, world: World<'_, H>, err: &mut impl Write) -> Exit {
    let given = matches
        .get_one::<String>("crates")
        .map_or("", String::as_str);
    match fuzz::crates(given) {
        Ok(crates) => fuzz::run(&crates, world.env, &world.places, world.host, err),
        Err(why) => {
            let _ = writeln!(err, "{why}");
            Exit::Usage
        }
    }
}

/// Runs the command `args` name. A closed stdout or stderr is no reason to fail, so what can't be
/// written is dropped.
pub(crate) fn run<H: Host>(
    args: impl IntoIterator<Item = OsString>,
    world: World<'_, H>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Exit {
    let line = std::iter::once(OsString::from("cargo xtask")).chain(args);
    let matches = match command().try_get_matches_from(line) {
        Ok(matches) => matches,
        Err(help) if help.kind() == ErrorKind::DisplayHelp => {
            let _ = write!(out, "{}", help.render());
            return Exit::Done;
        }
        Err(error) => {
            let _ = write!(err, "{}", error.render());
            return Exit::Usage;
        }
    };
    let matches = match matches.subcommand() {
        Some(("gate", matches)) => matches,
        Some(("affected", matches)) => {
            let given = |flag: &str| matches.get_one::<String>(flag).map(String::as_str);
            return affected::run(
                given("event").unwrap_or_default(),
                given("base"),
                &world.env,
                world.host,
                out,
                err,
            );
        }
        Some(("check-pr", matches)) => {
            let base = matches
                .get_one::<String>("base")
                .map_or(check_pr::BASE, String::as_str);
            return check_pr::run(base, world.env, world.host, err);
        }
        Some(("job-passed", matches)) => {
            let given = |flag: &str| matches.get_one::<String>(flag).map_or("", String::as_str);
            return affected::run_job_passed(given("job"), given("select"), given("runs"), err);
        }
        Some(("fuzz-build", matches)) => return fuzz_build(matches, world, err),
        Some(("schema", matches)) => {
            let check = matches.get_flag("check");
            return schema::run(
                check,
                schema::KNOWN_MISMATCHES,
                Some(schema::FROZEN_HOLDER_FIXTURES),
                world.env,
                &world.places,
                world.host,
                err,
            );
        }
        _ => return Exit::Usage,
    };
    let name = matches
        .get_one::<OsString>("gate")
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let tests: Vec<OsString> = matches
        .get_many::<OsString>("tests")
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    let given = |flag: &str| matches.get_one::<OsString>(flag).map(OsString::as_os_str);
    match gate::parse(name, &tests).and_then(|(gate, tests)| {
        let partition = gate::partition(gate, given("partition"))?;
        let select = gate::selected(gate, given("select"))?;
        Ok((gate, tests, Slice { partition, select }))
    }) {
        Ok((gate, tests, slice)) => {
            // The daemon's router test reads the corpus the schema's run writes.
            if gate.takes_tests() {
                let known = schema::KNOWN_MISMATCHES;
                let written = schema::run(
                    false,
                    known,
                    None,
                    world.env.clone(),
                    &world.places,
                    world.host,
                    err,
                );
                if written != Exit::Done {
                    return written;
                }
            }
            gate::run(
                gate,
                &tests,
                &slice,
                world.env,
                &world.places,
                world.host,
                err,
            )
        }
        Err(usage) => {
            let _ = writeln!(err, "{usage}");
            Exit::Usage
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::gate::{Status, exited};

    /// A host any gate would fail on: these tests never reach one.
    struct Unreached;

    impl Host for Unreached {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, _: &Path) -> Result<Option<String>, String> {
            Err("unreached".to_owned())
        }
        fn run(&mut self, _: &[&str], _: &Env, _: bool) -> std::io::Result<Status> {
            Ok(exited(1))
        }
        fn output(&mut self, _: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            Ok(None)
        }
        fn write(&mut self, _: &Path, _: &str) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }

    fn call(args: &[&str]) -> (Exit, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let world = World {
            env: Env::new(),
            places: Places {
                root: "/a/repo".into(),
                cargo_home: "/home/u/.cargo".into(),
            },
            host: &mut Unreached,
        };
        let exit = run(args.iter().map(OsString::from), world, &mut out, &mut err);
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (exit, text(out), text(err))
    }

    /// The env block and the script of the step `step` of the job that reports as `job` in ci.yml.
    fn ci_step(job: &str, step: &str) -> (Vec<String>, String) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let lines: Vec<&str> = ci.lines().collect();
        let indent = |line: &str| line.len() - line.trim_start().len();
        // A job with no name of its own reports as its key.
        let named = [format!("    name: {job}"), format!("  {job}:")];
        let at = lines
            .iter()
            .position(|l| named.iter().any(|n| n == l))
            .unwrap();
        let named = format!("- name: {step}");
        let step = (at..lines.len())
            .find(|&i| lines[i].trim() == named)
            .unwrap();
        let run = (step..lines.len())
            .find(|&i| lines[i].trim() == "run: |")
            .unwrap();
        let env = lines[step + 1..run]
            .iter()
            .map(|l| l.trim().to_owned())
            .collect();
        let script = lines[run + 1..]
            .iter()
            .take_while(|l| l.trim().is_empty() || indent(l) > indent(lines[run]))
            .map(|l| l.trim_start())
            .collect::<Vec<_>>()
            .join("\n");
        (env, script)
    }

    // The rust (linux) check's gates verdict is xtask's: its step must hand it the jobs' results,
    // and fail when it fails, though a line follows.
    #[test]
    fn judges_the_gates_in_the_rust_check_with_xtask_as_ci_calls_it() {
        let (env, script) = ci_step("rust (linux)", "Every leg passed");
        for given in [
            "GATES: ${{ needs.rust-linux-gates.result }}",
            "SELECT: ${{ needs.select.result }}",
            "GATED: ${{ needs.select.outputs.gates }}",
            "FUZZ: ${{ needs.rust-linux-fuzz.result }}",
            "FUZZED: ${{ needs.select.outputs.fuzz != 'none' }}",
            "EVENT: ${{ github.event_name }}",
        ] {
            assert!(env.iter().any(|l| l == given), "{given}: {env:?}");
        }
        let (args, after) = script
            .lines()
            .find_map(|l| l.strip_prefix("make -s job-passed ARGS=\""))
            .and_then(|rest| rest.split_once('"'))
            .unwrap();
        assert_eq!(after, " || exit 1");
        for (gates, select, gated, expected) in [
            ("success", "success", "true", true),
            ("skipped", "success", "false", true),
            ("success", "skipped", "", true),
            ("skipped", "success", "true", false),
            ("skipped", "failure", "false", false),
            ("skipped", "skipped", "", false),
        ] {
            let line = args
                .replace("$GATES", gates)
                .replace("$SELECT", select)
                .replace("$GATED", gated);
            let called: Vec<&str> = std::iter::once("job-passed")
                .chain(line.split(' '))
                .collect();
            let (exit, _, err) = call(&called);
            assert_ne!(exit, Exit::Usage, "{called:?}: {err}");
            assert_eq!(exit == Exit::Done, expected, "{called:?}: {err}");
        }
        // The step under the shell CI runs it with, its make answering as the verdict would.
        // Off a pull request the fuzz build must have been skipped, as `select` was.
        let passes = |make: u8, tests: &str, event: &str, fuzz: &str| {
            std::process::Command::new("bash")
                .args(["--noprofile", "--norc", "-eo", "pipefail", "-c"])
                .arg(format!("make() {{ return {make}; }}\n{script}"))
                .env("TESTS", tests)
                .env("SELECTED", "success:bazhen-leaf")
                .env("EVENT", event)
                .env("FUZZ", fuzz)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        assert_eq!(
            [
                passes(0, "success", "pull_request", "success"),
                passes(1, "success", "pull_request", "success"),
                passes(0, "failure", "pull_request", "success"),
                passes(0, "success", "push", "skipped"),
                passes(0, "success", "push", "success"),
            ],
            [true, false, false, true, false]
        );
    }

    /// That `step` of the required check `job` leaves its verdict to xtask: it hands over the result
    /// of the job `judged` and `select`'s `output`, and its make line is the step's last, or a
    /// failed verdict wouldn't fail it.
    fn judges_with_xtask(job: &str, step: &str, judged: &str, output: &str) {
        let (env, script) = ci_step(job, step);
        for given in [
            &format!("RESULT: ${{{{ needs.{judged}.result }}}}"),
            "SELECT: ${{ needs.select.result }}",
            &format!("RUNS: ${{{{ needs.select.outputs.{output} }}}}"),
        ] {
            assert!(env.iter().any(|l| l == given), "{given}: {env:?}");
        }
        let args = script
            .lines()
            .last()
            .and_then(|l| l.strip_prefix("make -s job-passed ARGS=\""))
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap();
        for (job, select, runs, expected) in [
            ("success", "success", "true", true),
            ("skipped", "success", "false", true),
            ("success", "skipped", "", true),
            ("skipped", "success", "true", false),
            ("skipped", "failure", "false", false),
            ("skipped", "skipped", "", false),
        ] {
            let line = args
                .replace("$RESULT", job)
                .replace("$SELECT", select)
                .replace("$RUNS", runs);
            let called: Vec<&str> = std::iter::once("job-passed")
                .chain(line.split(' '))
                .collect();
            let (exit, _, err) = call(&called);
            assert_ne!(exit, Exit::Usage, "{called:?}: {err}");
            assert_eq!(exit == Exit::Done, expected, "{called:?}: {err}");
        }
    }

    #[test]
    fn judges_the_api_check_with_xtask_as_ci_calls_it() {
        judges_with_xtask(
            "api (ubuntu-24.04)",
            "The suites passed",
            "api-suites",
            "api",
        );
    }

    #[test]
    fn judges_the_gallery_check_with_xtask_as_ci_calls_it() {
        judges_with_xtask("gallery", "The gallery passed", "gallery-run", "gallery");
    }

    /// A host with no cargo config, on which every command succeeds and prints nothing.
    #[derive(Default)]
    struct Recording {
        calls: Vec<String>,
    }

    impl Host for Recording {
        fn sandboxed(&self) -> bool {
            true
        }
        fn read(&self, _: &Path) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn run(&mut self, argv: &[&str], _: &Env, _: bool) -> std::io::Result<Status> {
            self.calls.push(argv.join(" "));
            Ok(exited(0))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            self.calls.push(argv.join(" "));
            Ok(None)
        }
        fn write(&mut self, _: &Path, _: &str) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> std::io::Result<()> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn writes_the_schema_before_a_test_gate_and_stops_where_that_fails() {
        const EMIT: &str = "cargo run --quiet --locked -p bazhen-protocol --example emit_schema";
        for gate in gate::NAMES {
            let mut host = Recording::default();
            let world = World {
                env: Env::new(),
                places: Places {
                    root: "/a/repo".into(),
                    cargo_home: "/home/u/.cargo".into(),
                },
                host: &mut host,
            };
            let exit = run(
                ["gate", gate].map(OsString::from),
                world,
                &mut Vec::new(),
                &mut Vec::new(),
            );
            if gate.starts_with("test") || gate.starts_with("coverage") {
                assert_eq!(
                    (exit, host.calls),
                    (Exit::Failed, vec![EMIT.to_owned()]),
                    "{gate}"
                );
            } else {
                assert!(!host.calls.contains(&EMIT.to_owned()), "{gate}");
            }
        }
    }

    #[test]
    fn help_lists_the_commands_on_stdout_and_succeeds() {
        let (exit, out, err) = call(&["help"]);
        assert_eq!((exit, err.as_str()), (Exit::Done, ""));
        assert!(out.contains("Usage: cargo xtask <COMMAND>"), "{out}");
        for line in [
            "\n  gate        Run one of the Rust gates",
            "\n  affected    Print which of CI's test jobs a change can affect",
            "\n  job-passed  Pass when a CI job passed, or was skipped by a select",
            "\n  schema      Write the protocol's JSON Schema",
        ] {
            assert!(out.contains(line), "{out}");
        }
    }

    #[test]
    fn refuses_no_command_an_unknown_one_and_the_flags_clap_adds_by_default() {
        for args in [
            &[][..],
            &["nope"],
            &["--help"],
            &["-h"],
            &["--version"],
            &["-V"],
            &["gate", "-h"],
            &["schema", "-h"],
            &["schema", "--fix"],
        ] {
            let (exit, out, err) = call(args);
            assert_eq!((exit, out.as_str()), (Exit::Usage, ""), "{args:?}");
            assert!(err.contains("Usage: cargo xtask"), "{args:?}: {err}");
        }
    }

    #[test]
    fn refuses_a_gate_option_before_any_tool_runs() {
        for args in [
            &["gate"][..],
            &["gate", "lint", "--allow-dirty"],
            &["gate", "test", "--", "-x"],
            &["gate", "build"],
        ] {
            let (exit, out, err) = call(args);
            assert_eq!((exit, out.as_str()), (Exit::Usage, ""), "{args:?}");
            assert!(err.contains("sage"), "{args:?}: {err}");
        }
    }

    /// A host on which the schema's example prints a schema of nothing and judges its empty
    /// corpus, every file is written, and every tool succeeds: a test gate gets as far as nextest.
    #[derive(Default)]
    struct Passing {
        calls: Vec<String>,
    }

    impl Host for Passing {
        fn sandboxed(&self) -> bool {
            true
        }
        fn read(&self, _: &Path) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn run(&mut self, argv: &[&str], _: &Env, _: bool) -> std::io::Result<Status> {
            self.calls.push(argv.join(" "));
            Ok(exited(0))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> std::io::Result<Option<String>> {
            self.calls.push(argv.join(" "));
            Ok(if argv.contains(&"verdicts") {
                Some("[]".to_owned())
            } else if !argv
                .iter()
                .any(|arg| ["emit_schema", "emit_work_schema"].contains(arg))
            {
                Some(String::new())
            } else {
                Some(
                    r#"{"$defs":{},"x-bazhen-events":{},"x-bazhen-messages":[],"x-bazhen-semantics":{"revision":1}}"#
                        .to_owned(),
                )
            })
        }
        fn write(&mut self, _: &Path, _: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn remove(&mut self, _: &Path) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hands_a_test_gates_partition_to_nextest_and_refuses_one_for_any_other_gate() {
        for (args, want) in [
            (
                &["gate", "test", "--partition", "1/2"][..],
                " --partition slice:1/2",
            ),
            (
                &["gate", "test-all", "--partition=2/2", "a_test"],
                " --partition slice:2/2 --no-fail-fast a_test",
            ),
        ] {
            let mut host = Passing::default();
            let world = World {
                env: Env::new(),
                places: Places {
                    root: "/a/repo".into(),
                    cargo_home: "/home/u/.cargo".into(),
                },
                host: &mut host,
            };
            let mut err = Vec::new();
            let exit = run(
                args.iter().map(OsString::from),
                world,
                &mut Vec::new(),
                &mut err,
            );
            let err = String::from_utf8(err).unwrap();
            assert_eq!(exit, Exit::Done, "{args:?}: {err}");
            let nextest = host.calls.last().unwrap();
            assert!(
                nextest.starts_with("cargo-nextest nextest run ") && nextest.ends_with(want),
                "{args:?}: {nextest}"
            );
        }
        for (args, why) in [
            (
                &["gate", "lint", "--partition", "1/2"][..],
                "Only test, test-all, test-namespace, test-containment, test-make-dev, test-opencode, test-fleet, test-computers, test-page, test-holder and \
                 coverage take --partition",
            ),
            (
                &["gate", "test", "--partition", "3/2"],
                "--partition takes <k>/<n>, two numbers with 1 <= k <= n, not \"3/2\"",
            ),
            (
                &["gate", "test", "--partition"],
                "a value is required for '--partition",
            ),
        ] {
            let (exit, out, err) = call(args);
            assert_eq!((exit, out.as_str()), (Exit::Usage, ""), "{args:?}");
            assert!(err.contains(why), "{args:?}: {err}");
        }
    }

    #[test]
    fn each_end_has_its_own_exit_code() {
        assert_eq!(
            [Exit::Done, Exit::Failed, Exit::Usage].map(Exit::code),
            [0, 1, 2]
        );
    }
}
