//! The falsify rail, `scripts/xtask.sh falsify [--base <ref>] [--shard <k>/<n> [--ledger <dir>]]
//! | --by-base --base <ref> [--shard <k>/<n> [--ledger <dir>]] | --harness`: it judges a branch's new tests against its base, both
//! its TypeScript and its Rust, or, with `--by-base`, has the base's falsify judge a branch that
//! changes falsify (docs/standards/testing.md § Falsification). It reverts and mutates code that
//! may signal processes, so it judges only in a sandbox. `falsify gather <head|base> <dir>`, run
//! from the copy a shard left beside its ledger, checks a sharded run's ledgers
//! (`bazhen_falsify::ledger`); it only reads, so it runs anywhere. `falsify judges-rust --base
//! <ref>` prints `rust=true` or `rust=false`, as GitHub Actions reads a step's outputs: whether a
//! run would judge the branch's Rust. It only reads git, so it runs anywhere too. `falsify records
//! --base <ref>` checks the branch's recorded guards and controls before a push; it runs no test and
//! builds nothing, so it runs anywhere as well.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bazhen_falsify::by_base::{HARNESS, judge_by_base};
use bazhen_falsify::ledger::{self, Half, keep};
use bazhen_falsify::rust_half::{Unjudged, check_records, stopped_by};
use bazhen_falsify::vitest_half::{
    Judging, check_typescript, judge_args, judge_branch, judges_rust,
};
use bazhen_rails::{Env, remove_own_link, root_of, sandboxed};

/// What a run does with its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Lists falsify's own files, anywhere: they are read, not run.
    Harness,
    /// Checks one half's ledgers, anywhere: they are read, not run.
    Gather { half: Option<Half>, dir: PathBuf },
    /// Says whether a run would judge Rust, anywhere: `None` when the arguments name no base.
    JudgesRust { base: Option<String> },
    /// Checks the branch's recorded guards and controls, anywhere, as it runs no test and builds
    /// nothing: `None` when the arguments name no base.
    Records { base: Option<String> },
    /// Judges the branch.
    Judge,
    /// Judges the branch with the base's falsify, when it changes falsify: `judging` names a base.
    ByBase { judging: Judging },
    /// Refuses to judge outside a sandbox.
    Refuse,
}

fn entry(args: &[OsString], sandboxed: bool) -> Entry {
    if matches!(args, [only] if only == "--harness") {
        Entry::Harness
    } else if let [word, half, dir] = args
        && word == "gather"
    {
        Entry::Gather {
            half: Half::parse(&half.to_string_lossy()),
            dir: PathBuf::from(dir),
        }
    } else if let [word, rest @ ..] = args
        && word == "judges-rust"
    {
        Entry::JudgesRust {
            base: base_in(rest),
        }
    } else if let [word, rest @ ..] = args
        && word == "records"
    {
        Entry::Records {
            base: base_in(rest),
        }
    } else if !sandboxed {
        Entry::Refuse
    } else if let [flag, rest @ ..] = args
        && flag == "--by-base"
        && let Ok(judging) = judge_args(rest)
        && judging.base.is_some()
    {
        Entry::ByBase { judging }
    } else {
        Entry::Judge
    }
}

/// The ref `args` give as `--base <ref>`, if that is all they give.
fn base_in(args: &[OsString]) -> Option<String> {
    match args {
        [flag, base] if flag == "--base" && !base.to_string_lossy().starts_with('-') => {
            Some(base.to_string_lossy().into_owned())
        }
        _ => None,
    }
}

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Entry::Gather { half, dir } = entry(&args, false) {
        return gather(half, &dir);
    }
    let env: Env = std::env::vars_os().collect();
    let Some(root) = root_of(&env) else {
        say("falsify: run it as `scripts/xtask.sh falsify`, which names the repository.");
        return ExitCode::from(1);
    };
    // A link it can't remove is left for the script's sweep.
    let _ = remove_own_link(&env, &root);
    let env = bazhen_falsify::pinned::rail_env(env, &root);
    match entry(&args, sandboxed()) {
        Entry::Refuse => {
            say(
                "falsify: it reverts and mutates code that may signal processes, so it runs only \
                 in a sandbox: CI, or `make test-real ARGS=falsify`.",
            );
            ExitCode::from(1)
        }
        Entry::Gather { .. } => ExitCode::from(2),
        Entry::JudgesRust { base: None } => {
            say("usage: falsify judges-rust --base <ref>");
            ExitCode::from(2)
        }
        Entry::JudgesRust { base: Some(base) } => tell_judges_rust(&env, &base),
        Entry::Records { base: None } => {
            say("usage: falsify records --base <ref>");
            ExitCode::from(2)
        }
        Entry::Records { base: Some(base) } => tell_records(&root, &env, &base),
        Entry::Harness => {
            let mut out = std::io::stdout().lock();
            let listed = HARNESS
                .iter()
                .try_for_each(|file| writeln!(out, "{file}"))
                .and_then(|()| out.flush());
            ExitCode::from(u8::from(listed.is_err()))
        }
        Entry::ByBase { judging } => exit_of(judge_by_base(&root, &env, &judging)),
        Entry::Judge => match judge_args(&args) {
            Ok(judging) => exit_of(
                judge_branch(&root, &env, &judging)
                    .and_then(|judged| keep(&root, &env, &judging, &judged)),
            ),
            Err(usage) => {
                say(&usage);
                ExitCode::from(2)
            }
        },
    }
}

/// Says what is wrong with the branch's recorded guards and controls: 1 when falsify is sure to refuse
/// one, 0 with only warnings.
fn tell_records(root: &Path, env: &Env, base: &str) -> ExitCode {
    let records = match std::env::current_dir()
        .map_err(Unjudged::from)
        .and_then(|here| {
            let (mut records, taken) = check_typescript(root, env, base)?;
            let rust = check_records(&here, env, base, &taken)?;
            records.refused.extend(rust.refused);
            records.warned.extend(rust.warned);
            Ok(records)
        }) {
        Ok(records) => records,
        Err(why) => {
            say(&why.to_string());
            return ExitCode::from(1);
        }
    };
    for warned in &records.warned {
        say(&format!("warning: {warned}\n"));
    }
    for refused in &records.refused {
        say(&format!("{refused}\n"));
    }
    if records.refused.is_empty() {
        return ExitCode::SUCCESS;
    }
    say(&format!(
        "falsify: {} of the branch's records would fail CI's falsify. Reword the commits that \
         hold them.",
        records.refused.len()
    ));
    ExitCode::from(1)
}

/// Prints whether a run would judge the Rust of the branch checked out here against `base`.
fn tell_judges_rust(env: &Env, base: &str) -> ExitCode {
    let judged = std::env::current_dir()
        .map_err(Unjudged::from)
        .and_then(|here| judges_rust(&here, env, base));
    match judged {
        Ok(Some(rust)) => {
            let mut out = std::io::stdout().lock();
            match writeln!(out, "rust={rust}").and_then(|()| out.flush()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(why) => {
                    say(&format!("falsify: couldn't print rust={rust}: {why}"));
                    ExitCode::from(1)
                }
            }
        }
        Ok(None) => {
            say(&format!(
                "falsify: no merge base between HEAD and {base}; in a shallow clone, fetch the \
                 full history first."
            ));
            ExitCode::from(2)
        }
        Err(why) => {
            say(&why.to_string());
            ExitCode::from(1)
        }
    }
}

/// Checks `half`'s ledgers, a folder each in `dir`, as `ledger::gather` does.
fn gather(half: Option<Half>, dir: &Path) -> ExitCode {
    let Some(half) = half else {
        say("usage: falsify gather <head|base> <dir>");
        return ExitCode::from(2);
    };
    let gathered = match ledger::read_all(dir) {
        Ok(ledgers) => ledger::gather(half, &ledgers),
        Err(why) => {
            say(&why);
            return ExitCode::from(1);
        }
    };
    for line in &gathered.said {
        say(line);
    }
    ExitCode::from(gathered.code)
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
    use bazhen_falsify::shard::Shard;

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
            (
                args(&[
                    "--by-base",
                    "--base",
                    "main",
                    "--shard",
                    "2/3",
                    "--ledger",
                    "d",
                ]),
                true,
            ),
            (
                args(&["--by-base", "--shard", "2/3", "--ledger", "d"]),
                true,
            ),
            (
                args(&["--by-base", "--base", "main", "--ledger", "d"]),
                true,
            ),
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
                    judging: Judging {
                        base: Some("main".to_owned()),
                        ..Judging::default()
                    },
                },
                Entry::Refuse,
                Entry::Judge,
                Entry::Judge,
                Entry::ByBase {
                    judging: Judging {
                        base: Some("main".to_owned()),
                        shard: Shard::parse("2/3"),
                        ledger: Some(PathBuf::from("d")),
                    },
                },
                Entry::Judge,
                Entry::Judge,
            ]
        );
    }

    #[test]
    fn checks_records_anywhere_given_a_base() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let records = |base: Option<&str>| Entry::Records {
            base: base.map(str::to_owned),
        };
        assert_eq!(
            [
                entry(&args(&["records", "--base", "origin/main"]), false),
                entry(&args(&["records", "--base", "main"]), true),
                entry(&args(&["records"]), false),
                entry(&args(&["records", "--base", "-x"]), false),
                entry(&args(&["--base", "main", "records"]), false),
            ],
            [
                records(Some("origin/main")),
                records(Some("main")),
                records(None),
                records(None),
                Entry::Refuse,
            ]
        );
    }

    #[test]
    fn says_whether_it_judges_rust_anywhere_given_a_base() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let judges = |base: Option<&str>| Entry::JudgesRust {
            base: base.map(str::to_owned),
        };
        assert_eq!(
            [
                entry(&args(&["judges-rust", "--base", "origin/main"]), false),
                entry(&args(&["judges-rust", "--base", "main"]), true),
                entry(&args(&["judges-rust"]), false),
                entry(&args(&["judges-rust", "--base"]), true),
                entry(&args(&["judges-rust", "--base", "-x"]), false),
                entry(&args(&["judges-rust", "--base", "main", "x"]), false),
                entry(&args(&["--base", "main", "judges-rust"]), false),
            ],
            [
                judges(Some("origin/main")),
                judges(Some("main")),
                judges(None),
                judges(None),
                judges(None),
                judges(None),
                Entry::Refuse,
            ]
        );
    }

    #[test]
    fn gathers_anywhere_a_half_named_head_or_base() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let gather = |half, dir: &str| Entry::Gather {
            half,
            dir: PathBuf::from(dir),
        };
        assert_eq!(
            [
                entry(&args(&["gather", "head", "d"]), false),
                entry(&args(&["gather", "base", "e"]), true),
                entry(&args(&["gather", "both", "d"]), false),
                entry(&args(&["gather", "head"]), true),
                entry(&args(&["gather", "head"]), false),
            ],
            [
                gather(Some(Half::Head), "d"),
                gather(Some(Half::Base), "e"),
                gather(None, "d"),
                Entry::Judge,
                Entry::Refuse,
            ]
        );
    }
}
