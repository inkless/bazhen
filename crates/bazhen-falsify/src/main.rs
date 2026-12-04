//! The falsify rail, `scripts/xtask.sh falsify [--base <ref> | --harness]`: it judges a branch's
//! new tests against its base (docs/standards/testing.md § Falsification). It reverts and mutates
//! code that may signal processes, so it judges only in a sandbox. It judges both halves itself;
//! with `BZ_FALSIFY_VITEST_HALF=node` it hands the run to `scripts/falsify.ts` in the tree it was
//! built from, as it did before, which hands the branch's Rust tests back to it (`--rust-half`).
//! `--port-cover [--base <ref>]` checks the branch's `Ported:` pairs instead (`port_cover`).

use std::ffi::OsString;
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use bazhen_falsify::port_cover;
use bazhen_falsify::rust_half::{Branch, judge, stopped_by};
use bazhen_falsify::vitest_half::{RAIL_VAR, base_arg, judge_branch};
use bazhen_rails::{Env, remove_own_link, root_of, sandboxed};

/// falsify's files beyond those `falsify.ts --harness` lists: a branch that changes one is judged
/// by the base's falsify too.
const OWN_FILES: [&str; 5] = [
    "crates/bazhen-falsify/",
    "crates/bazhen-host-guard/",
    "crates/bazhen-pid/",
    "crates/bazhen-rails/",
    "scripts/xtask.sh",
];

/// What a run does with its arguments.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Lists falsify's own files, anywhere: they are read, not run.
    Harness,
    /// Judges the branch.
    Judge,
    /// Judges only the Rust tests the commits `head` adds over `base`, for `scripts/falsify.ts`:
    /// the judgement as JSON.
    RustHalf { base: String, head: String },
    /// Checks the branch's `Ported:` pairs, given the arguments after the flag.
    PortCover(Vec<OsString>),
    /// Refuses to judge outside a sandbox.
    Refuse,
}

fn entry(args: &[OsString], sandboxed: bool) -> Entry {
    if matches!(args, [only] if only == "--harness") {
        Entry::Harness
    } else if !sandboxed {
        Entry::Refuse
    } else if let [flag, rest @ ..] = args
        && flag == "--port-cover"
    {
        Entry::PortCover(rest.to_vec())
    } else if let [flag, base_flag, base, head_flag, head] = args
        && flag == "--rust-half"
        && base_flag == "--base"
        && head_flag == "--head"
    {
        Entry::RustHalf {
            base: base.to_string_lossy().into_owned(),
            head: head.to_string_lossy().into_owned(),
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
    let falsify = root.join("scripts").join("falsify.ts");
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
            let listed = OWN_FILES
                .iter()
                .try_for_each(|file| writeln!(out, "{file}"))
                .and_then(|()| out.flush());
            if listed.is_err() {
                return ExitCode::from(1);
            }
            hand_off(&falsify, &args)
        }
        Entry::PortCover(rest) => {
            let Ok(base) = base_arg(&rest) else {
                say("usage: scripts/xtask.sh falsify --port-cover [--base <ref>]");
                return ExitCode::from(2);
            };
            let checked = port_cover::check_branch(&root, &env, base.as_deref());
            // However it surfaced, a run a signal stopped exits as that signal would have ended it.
            if let Some(signal) = stopped_by() {
                return ExitCode::from(u8::try_from(128 + signal).unwrap_or(1));
            }
            match checked {
                Ok(code) => ExitCode::from(code),
                Err(why) => {
                    say(&why.to_string());
                    ExitCode::from(1)
                }
            }
        }
        Entry::Judge => match half_of(&env) {
            Ok(Half::Node) => hand_off(&falsify, &args),
            Ok(Half::Rail) => judge_here(&root, &env, &args),
            Err(refusal) => {
                say(&refusal);
                ExitCode::from(2)
            }
        },
        Entry::RustHalf { base, head } => {
            // The repository judged is the one it is run in, which may not be falsify's own.
            let top = Command::new("git")
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim_end()));
            let Some(top) = top else {
                say("falsify: --rust-half runs in the repository it judges, which isn't here.");
                return ExitCode::from(1);
            };
            let branch = Branch {
                top,
                rail_root: root,
                base,
                head,
                env,
                // scripts/falsify.ts, which asks for this half, reads no `Ported:`.
                ports: Vec::new(),
            };
            let judged = judge(&branch);
            // However it surfaced, a run a signal stopped exits as that signal would have ended it.
            if let Some(signal) = stopped_by() {
                return ExitCode::from(u8::try_from(128 + signal).unwrap_or(1));
            }
            match judged {
                Ok(judgement) => {
                    let mut out = std::io::stdout().lock();
                    if writeln!(out, "{}", judgement.to_json())
                        .and_then(|()| out.flush())
                        .is_err()
                    {
                        return ExitCode::from(1);
                    }
                    ExitCode::SUCCESS
                }
                Err(why) => {
                    say(&why.to_string());
                    ExitCode::from(1)
                }
            }
        }
    }
}

/// Who judges a run.
#[derive(Debug, PartialEq, Eq)]
enum Half {
    /// The rail, in this process: the default.
    Rail,
    /// `scripts/falsify.ts`, which the run is handed to.
    Node,
}

/// Who `BZ_FALSIFY_VITEST_HALF` says judges a run: the rail when it is unset, empty or `rail`,
/// node when it is `node`; any other value is refused rather than read as either.
fn half_of(env: &Env) -> Result<Half, String> {
    match env.get(&OsString::from(RAIL_VAR)).map(|v| v.to_str()) {
        None | Some(Some("" | "rail")) => Ok(Half::Rail),
        Some(Some("node")) => Ok(Half::Node),
        Some(value) => Err(format!(
            "falsify: {RAIL_VAR} is {}, and it may only be node, to hand the run to \
             scripts/falsify.ts, or rail, or empty, or unset, for the rail itself.",
            value.map_or_else(|| "not UTF-8".to_owned(), |v| format!("{v:?}"))
        )),
    }
}

/// Judges the branch in this process, the vitest half too, rather than hand it to node.
fn judge_here(root: &Path, env: &Env, args: &[OsString]) -> ExitCode {
    let base = match base_arg(args) {
        Ok(base) => base,
        Err(usage) => {
            say(&usage);
            return ExitCode::from(2);
        }
    };
    let judged = judge_branch(root, env, base.as_deref());
    // However it surfaced, a run a signal stopped exits as that signal would have ended it.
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

/// Runs `node <falsify> <args>` in this process's place, so its exit is the run's.
fn hand_off(falsify: &Path, args: &[OsString]) -> ExitCode {
    let error = Command::new("node").arg(falsify).args(args).exec();
    say(&format!(
        "falsify: couldn't run node {}: {error}",
        falsify.display()
    ));
    ExitCode::from(1)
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
            (args(&["--rust-half", "--base", "a", "--head", "b"]), true),
            (args(&["--rust-half", "--base", "a", "--head", "b"]), false),
            (args(&["--rust-half", "--base", "a"]), true),
            (args(&["--port-cover", "--base", "main"]), true),
            (args(&["--port-cover"]), false),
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
                Entry::RustHalf {
                    base: "a".to_owned(),
                    head: "b".to_owned(),
                },
                Entry::Refuse,
                Entry::Judge,
                Entry::PortCover(args(&["--base", "main"])),
                Entry::Refuse,
            ]
        );
    }

    #[test]
    fn judges_itself_unless_told_to_hand_the_run_to_node_and_refuses_any_other_value() {
        let env = |value: Option<&str>| -> Env {
            value
                .map(|v| (OsString::from(RAIL_VAR), OsString::from(v)))
                .into_iter()
                .collect()
        };
        let refused = |value: &str| {
            Err(format!(
                "falsify: BZ_FALSIFY_VITEST_HALF is {value:?}, and it may only be node, to hand \
                 the run to scripts/falsify.ts, or rail, or empty, or unset, for the rail itself."
            ))
        };
        assert_eq!(
            [
                None,
                Some(""),
                Some("rail"),
                Some("node"),
                Some("NODE"),
                Some(" node"),
                Some("1")
            ]
            .map(|v| half_of(&env(v))),
            [
                Ok(Half::Rail),
                Ok(Half::Rail),
                Ok(Half::Rail),
                Ok(Half::Node),
                refused("NODE"),
                refused(" node"),
                refused("1"),
            ]
        );
    }
}
