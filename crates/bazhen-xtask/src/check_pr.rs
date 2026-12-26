//! `make check-pr`: the gates CI would run for this branch's pull request, less those that need a
//! sandbox. What the branch can affect is `affected`'s to say, the selection CI's jobs run by, so
//! this holds no rule of its own about a path. `make check` stays every gate.

use std::ffi::OsStr;
use std::io::Write;

use bazhen_rails::{LINK_VAR, ROOT_VAR};

use crate::affected::{self, Rust, Selection};
use crate::cli::Exit;
use crate::gate::{Env, Host};

/// What a pull request is compared with unless `--base` names another, as for a stacked branch.
pub(crate) const BASE: &str = "origin/main";

/// What isn't committed, untracked files too, whatever `status.showUntrackedFiles` says.
const STATUS: [&str; 4] = ["git", "status", "--porcelain", "--untracked-files=normal"];

/// The steps `scripts/check.sh` runs for `selection` against `base`, each a target and its ARGS:
/// falsify's check of the branch's recorded controls first, as it takes seconds; the TypeScript
/// half of `check` always, as CI runs it on every pull request, its Rust half with the job
/// `gates` stands for, and the Rust tests CI's test legs run, less those that signal processes.
fn steps(base: &str, selection: &Selection) -> Vec<String> {
    let mut steps = vec![
        format!("falsify-records --base {base}"),
        "check-ts".to_owned(),
    ];
    if selection.gates {
        steps.push("check-rust".to_owned());
    }
    match &selection.rust {
        Rust::All => steps.push("test-rust".to_owned()),
        Rust::Only(items) if items.is_empty() => {}
        Rust::Only(_) => steps.push(format!("test-rust --select {}", selection.rust.line())),
    }
    steps
}

/// What CI runs for `selection` and this doesn't: the jobs by the names its lines give them, the
/// steps of the Rust jobs `steps` leaves out, and the two checks no selection gates. They signal
/// processes they didn't start, draw in a pinned container, or need a tool or a toolchain not every
/// machine has. The workflows that start on a path of their own aren't here.
fn left_to_ci(selection: &Selection) -> String {
    let runs_rust = !matches!(&selection.rust, Rust::Only(items) if items.is_empty());
    let signalling = runs_rust.then_some("Rust tests that signal processes");
    let gates = selection
        .gates
        .then_some("check-mutants-holder, test-capped-namespace");
    let lines = selection.lines();
    let jobs = lines
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(job, runs)| !["rust", "gates"].contains(job) && !["false", "none"].contains(runs))
        .map(|(job, _)| job);
    let left: Vec<&str> = signalling
        .into_iter()
        .chain(gates)
        .chain(jobs)
        .chain(["lint-shell, falsify"])
        .collect();
    left.join(", ")
}

/// Runs the gates for the change from HEAD's merge base with `base`. It refuses a worktree with
/// anything uncommitted: the selection reads commits and the gates read files, so a pass would
/// say nothing of what a push sends. A change it can't work out runs everything, as in CI.
pub(crate) fn run(base: &str, env: Env, host: &mut impl Host, err: &mut impl Write) -> Exit {
    match host.output(&STATUS, &env) {
        Ok(Some(dirty)) if dirty.is_empty() => {}
        Ok(Some(dirty)) => {
            let _ = write!(
                err,
                "check-pr: it checks what is committed, and these aren't. Commit them first:\n{dirty}"
            );
            return Exit::Failed;
        }
        Ok(None) | Err(_) => {
            let _ = writeln!(
                err,
                "check-pr: git status failed, so what is committed is unknown."
            );
            return Exit::Failed;
        }
    }
    let selection = affected::of_pull_request(base, &env, host)
        .unwrap_or_else(|why| Selection::full(format!("everything runs, as {why}")));
    let steps = steps(base, &selection);
    let _ = writeln!(err, "check-pr: against {base}, {}", selection.why);
    let _ = writeln!(err, "check-pr: runs {}", steps.join(", "));
    let left = left_to_ci(&selection);
    let _ = writeln!(err, "check-pr: leaves to CI {left}");
    let argv: Vec<&str> = ["sh", "scripts/check.sh"]
        .into_iter()
        .chain(steps.iter().map(String::as_str))
        .chain(["--"])
        .collect();
    // Each step builds and starts rails of its own, which the first two would name this run to, and
    // make reads ARGS from its environment, so each step would take this run's as its own.
    let mut env = env;
    for name in [ROOT_VAR, LINK_VAR, "ARGS"] {
        env.remove(OsStr::new(name));
    }
    match host.run(&argv, &env, false) {
        Ok(status) if status.success() => Exit::Done,
        Ok(_) => Exit::Failed,
        Err(error) => {
            let _ = writeln!(err, "sh: {error}");
            Exit::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::Path;

    use super::*;
    use crate::affected::Drawn;
    use crate::gate::{Status, exited};

    fn only(names: &[&str]) -> Rust {
        Rust::Only(names.iter().map(|n| (*n).to_owned()).collect())
    }

    /// A selection of the Rust tests `rust`, which runs no other job.
    fn selection(rust: Rust) -> Selection {
        Selection {
            rust,
            api: false,
            e2e: false,
            drawn: Drawn {
                gallery: false,
                desktop: false,
            },
            gates: false,
            fuzz: only(&[]),
            why: "a reason".to_owned(),
        }
    }

    #[test]
    fn runs_the_typescript_half_alone_for_a_change_no_rust_test_reads() {
        assert_eq!(
            steps("main", &selection(only(&[]))),
            ["falsify-records --base main", "check-ts"]
        );
    }

    #[test]
    fn hands_the_rust_tests_the_selection_ci_hands_its_legs_and_no_gate_for_a_web_change() {
        assert_eq!(
            steps("main", &selection(only(&["a::pins", "b::census"]))),
            [
                "falsify-records --base main",
                "check-ts",
                "test-rust --select a::pins,b::census"
            ]
        );
    }

    #[test]
    fn runs_the_rust_half_too_when_a_crate_changed() {
        let changed = Selection {
            gates: true,
            ..selection(only(&["a"]))
        };
        assert_eq!(
            steps("main", &changed),
            [
                "falsify-records --base main",
                "check-ts",
                "check-rust",
                "test-rust --select a"
            ]
        );
    }

    #[test]
    fn runs_every_rust_test_with_no_selection_when_everything_is_affected() {
        assert_eq!(
            steps("main", &Selection::full("x".to_owned())),
            [
                "falsify-records --base main",
                "check-ts",
                "check-rust",
                "test-rust"
            ]
        );
    }

    #[test]
    fn names_what_ci_alone_runs_and_no_job_it_skips() {
        assert_eq!(
            left_to_ci(&Selection::full("x".to_owned())),
            "Rust tests that signal processes, check-mutants-holder, test-capped-namespace, \
             api, e2e, gallery, desktop, fuzz, lint-shell, falsify"
        );
        assert_eq!(
            left_to_ci(&selection(only(&["a"]))),
            "Rust tests that signal processes, lint-shell, falsify"
        );
        assert_eq!(left_to_ci(&selection(only(&[]))), "lint-shell, falsify");
    }

    /// A host whose git prints `status`, on a branch whose change can't be told, and whose check
    /// ends with `code`.
    struct Fake {
        status: Option<&'static str>,
        code: i32,
        ran: Vec<(Vec<String>, Env)>,
    }

    impl Host for Fake {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, _: &Path) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn run(&mut self, argv: &[&str], env: &Env, _: bool) -> io::Result<Status> {
            let argv = argv.iter().map(|a| (*a).to_owned()).collect();
            self.ran.push((argv, env.clone()));
            Ok(exited(self.code))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> io::Result<Option<String>> {
            let status = argv == ["git", "status", "--porcelain", "--untracked-files=normal"];
            Ok(self.status.filter(|_| status).map(str::to_owned))
        }
        fn write(&mut self, _: &Path, _: &str) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    fn ran(status: Option<&'static str>, code: i32) -> (Exit, Fake, String) {
        let mut host = Fake {
            status,
            code,
            ran: Vec::new(),
        };
        let env = [
            (ROOT_VAR, "/r"),
            (LINK_VAR, "/r/l"),
            ("ARGS", "--base origin/x"),
            ("PATH", "/bin"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .into();
        let mut err = Vec::new();
        let exit = run(BASE, env, &mut host, &mut err);
        (exit, host, String::from_utf8(err).unwrap())
    }

    #[test]
    fn refuses_uncommitted_files_and_names_them_or_a_git_that_fails_before_any_step() {
        let (exit, host, err) = ran(Some("?? new.ts\n"), 0);
        assert_eq!((exit, host.ran.len()), (Exit::Failed, 0));
        assert!(err.contains("?? new.ts"), "{err}");
        let (exit, host, err) = ran(None, 0);
        assert_eq!((exit, host.ran.len()), (Exit::Failed, 0));
        assert!(err.contains("git status failed"), "{err}");
    }

    #[test]
    fn runs_everything_and_says_why_when_the_change_cant_be_told() {
        let (exit, host, err) = ran(Some(""), 0);
        assert_eq!(exit, Exit::Done);
        let (argv, env) = &host.ran[0];
        assert_eq!(
            argv.join("|"),
            "sh|scripts/check.sh|falsify-records --base origin/main|check-ts|check-rust|test-rust|--"
        );
        assert_eq!(*env, [("PATH".into(), "/bin".into())].into());
        assert!(
            err.contains("git merge-base origin/main HEAD failed"),
            "{err}"
        );
    }

    #[test]
    fn fails_when_a_step_is_red() {
        assert_eq!(ran(Some(""), 1).0, Exit::Failed);
    }
}
