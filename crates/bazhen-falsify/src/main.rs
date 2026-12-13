//! The falsify rail, `scripts/xtask.sh falsify [--base <ref>] [--shard <k>/<n>] | --by-base
//! --base <ref> | --harness`: it judges a branch's new tests against its base, both its TypeScript and its Rust,
//! or, with `--by-base`, has the base's falsify judge a branch that changes falsify
//! (docs/standards/testing.md § Falsification). It reverts and mutates code that may signal
//! processes, so it judges only in a sandbox.

use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;

use bazhen_falsify::by_base::{HARNESS, judge_by_base};
use bazhen_falsify::rust_half::{Unjudged, stopped_by};
use bazhen_falsify::vitest_half::{judge_args, judge_branch};
use bazhen_rails::{Env, remove_own_link, root_of, sandboxed};

/// What a run does with its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Lists falsify's own files, anywhere: they are read, not run.
    Harness,
    /// Judges the branch.
    Judge,
    /// Judges the branch with the base's falsify, when it changes falsify.
    ByBase { base: String },
    /// Refuses to judge outside a sandbox.
    Refuse,
}

fn entry(args: &[OsString], sandboxed: bool) -> Entry {
    if matches!(args, [only] if only == "--harness") {
        Entry::Harness
    } else if !sandboxed {
        Entry::Refuse
    } else if let [flag, base_flag, base] = args
        && flag == "--by-base"
        && base_flag == "--base"
        && !base.to_string_lossy().starts_with('-')
    {
        Entry::ByBase {
            base: base.to_string_lossy().into_owned(),
        }
    } else {
        Entry::Judge
    }
}

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let Some(root) = root_of(&env) else {
        say("falsify: run it as `scripts/xtask.sh falsify`, which names the repository.");
        return ExitCode::from(1);
    };
    // A link it can't remove is left for the script's sweep.
    let _ = remove_own_link(&env, &root);
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match entry(&args, sandboxed()) {
        Entry::Refuse => {
            say(
                "falsify: it reverts and mutates code that may signal processes, so it runs only \
                 in a sandbox: CI, or `make test-real ARGS=falsify`.",
            );
            ExitCode::from(1)
        }
        Entry::Harness => {
            let mut out = std::io::stdout().lock();
            let listed = HARNESS
                .iter()
                .try_for_each(|file| writeln!(out, "{file}"))
                .and_then(|()| out.flush());
            ExitCode::from(u8::from(listed.is_err()))
        }
        Entry::ByBase { base } => exit_of(judge_by_base(&root, &env, &base)),
        Entry::Judge => match judge_args(&args) {
            Ok(judging) => exit_of(judge_branch(&root, &env, &judging)),
            Err(usage) => {
                say(&usage);
                ExitCode::from(2)
            }
        },
    }
}

/// The exit of a judging run that came to `judged`. However it surfaced, a run a signal stopped
/// exits as that signal would have ended it.
fn exit_of(judged: Result<u8, Unjudged>) -> ExitCode {
    if let Some(signal) = stopped_by() {
        return ExitCode::from(u8::try_from(128 + signal).unwrap_or(1));
    }
    match judged {
        Ok(code) => ExitCode::from(code),
        Err(why) => {
            say(&why.to_string());
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_its_files_anywhere_and_judges_only_in_a_sandbox() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let runs = [
            (args(&["--harness"]), false),
            (args(&["--harness"]), true),
            (args(&[]), false),
            (args(&["--base", "main"]), false),
            (args(&["--harness", "--base", "main"]), false),
            (args(&[]), true),
            (args(&["--base", "main"]), true),
            (args(&["--by-base", "--base", "main"]), true),
            (args(&["--by-base", "--base", "main"]), false),
            (args(&["--by-base", "--base", "--x"]), true),
            (args(&["--by-base"]), true),
        ];
        assert_eq!(
            runs.map(|(args, sandboxed)| entry(&args, sandboxed)),
            [
                Entry::Harness,
                Entry::Harness,
                Entry::Refuse,
                Entry::Refuse,
                Entry::Refuse,
                Entry::Judge,
                Entry::Judge,
                Entry::ByBase {
                    base: "main".to_owned(),
                },
                Entry::Refuse,
                Entry::Judge,
                Entry::Judge,
            ]
        );
    }
}
