//! The holder's mutant sweep, `scripts/xtask.sh holder-mutants --group <g> [--shard k/n]
//! [--only <regex>]`, or `--check`, which only lists the mutants and checks the classified
//! equivalents (`bazhen_falsify::holder_mutants`). A mutant of the holder can signal any pid the
//! mutated code computes, so a sweep runs only in a sandbox, and refuses before it lists anything
//! anywhere else.

use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;

use bazhen_falsify::holder_mutants::{Args, EQUIVALENTS, Tree, check, parse_args, sweep};
use bazhen_falsify::rust_half::{Unjudged, stopped_by};
use bazhen_rails::{Env, remove_own_link, root_of, sandboxed};

/// What a run does with its arguments.
#[derive(Debug)]
enum Entry {
    Run(Args),
    /// Refuses to sweep outside a sandbox.
    Refuse,
    Usage(String),
}

fn entry(args: &[OsString], sandboxed: bool) -> Entry {
    match parse_args(args) {
        Ok(Args::Check) => Entry::Run(Args::Check),
        Ok(_) if !sandboxed => Entry::Refuse,
        Ok(sweep) => Entry::Run(sweep),
        Err(usage) => Entry::Usage(usage),
    }
}

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let Some(root) = root_of(&env) else {
        say(
            "holder-mutants: run it as `scripts/xtask.sh holder-mutants`, which names the repository.",
        );
        return ExitCode::from(1);
    };
    // A link it can't remove is left for the script's sweep.
    let _ = remove_own_link(&env, &root);
    let env = bazhen_falsify::pinned::rail_env(env, &root);
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let tree = Tree {
        root: &root,
        rail_root: &root,
        env: &env,
        equivalents: &EQUIVALENTS,
    };
    let done = match entry(&args, sandboxed()) {
        Entry::Refuse => {
            say(
                "holder-mutants: refusing to run here. A mutant of the holder can signal any pid \
                 it computes, so a sweep runs only in the test container (make test-real \
                 ARGS=mutants) or on a CI runner marked disposable.",
            );
            return ExitCode::from(1);
        }
        Entry::Usage(usage) => {
            say(&format!("holder-mutants: {usage}"));
            return ExitCode::from(2);
        }
        Entry::Run(Args::Check) => check(tree),
        Entry::Run(Args::Sweep { group, shard, only }) => {
            let mut out = std::io::stdout().lock();
            sweep(tree, group, shard, only.as_ref(), &mut |line| {
                // A line stdout won't take is lost; the sweep's verdicts go on.
                let _ = writeln!(out, "{line}").and_then(|()| out.flush());
            })
        }
    };
    exit_of(done)
}

/// The exit of a run that came to `done`. However it surfaced, a run a signal stopped exits as that
/// signal would have ended it.
fn exit_of(done: Result<(), Unjudged>) -> ExitCode {
    if let Some(signal) = stopped_by() {
        return ExitCode::from(u8::try_from(128 + signal).unwrap_or(1));
    }
    match done {
        Ok(()) => ExitCode::SUCCESS,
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
    fn checks_anywhere_and_sweeps_only_in_a_sandbox() {
        let args = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        let runs = [
            (args(&["--check"]), false),
            (args(&["--check"]), true),
            (args(&["--group", "signal"]), false),
            (args(&["--group", "signal"]), true),
            (args(&["--group", "nope"]), false),
        ];
        let entries = runs.map(|(args, sandboxed)| match entry(&args, sandboxed) {
            Entry::Run(Args::Check) => "check",
            Entry::Run(Args::Sweep { .. }) => "sweep",
            Entry::Refuse => "refuse",
            Entry::Usage(_) => "usage",
        });
        assert_eq!(entries, ["check", "check", "refuse", "sweep", "usage"]);
    }
}
