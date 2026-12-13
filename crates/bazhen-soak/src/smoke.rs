//! `bazhen-soak smoke`: the soak for real, in minutes, as `make test-soak` runs it. A clean run of
//! the smoke profile must pass every criterion but the slopes, which only hours can show, and keep
//! the daemon's log from every life of it, each line stamped. A run with two faults injected, a
//! holder closed behind the daemon's back and a worker that reads its probes' replies late, must
//! fail on the criteria those faults break, and only those.

use std::path::Path;

use crate::driver::{self, profile::Fault, profile::profile};
use crate::event::Event;
use crate::judge::{Status, Verdict};

/// The clean run's hours measured: long enough for every criterion but the slopes.
const CLEAN_HOURS: f64 = 0.2;
const FAULTY_HOURS: f64 = 0.1;
/// The slopes, which a smoke run measures too little of to fit.
const UNMEASURED: [&str; 2] = ["holder-memory", "daemon-memory"];
const CRITERIA: usize = 14;
/// What the two faults break: the closed holder's death, its child and its terminal's state, and
/// the late replies.
const BROKEN: [&str; 4] = ["holder-deaths", "children", "terminal-states", "probes"];
/// What the closed holder may break besides: its terminal's last attach may come before it died,
/// or not at all, and its child and PTY go when the kernel lets them, which a settled count may
/// catch between.
const MAY_BREAK: [&str; 2] = ["output-loss", "counts"];
/// The line each life of the daemon begins with, once it serves.
const LISTENING: &str = "bazhen daemon listening on ";

fn with(verdict: &Verdict, status: Status) -> Vec<&str> {
    verdict
        .criteria
        .iter()
        .filter(|c| c.status == status)
        .map(|c| c.name.as_str())
        .collect()
}

/// What a clean run broke of what it promises: its verdict, its daemon's log, and how many times
/// it restarted the daemon.
pub(crate) fn clean_broke(verdict: &Verdict, daemon_log: &str, restarts: usize) -> Vec<String> {
    let mut broke = Vec::new();
    let unmeasured = with(verdict, Status::Unmeasured);
    if unmeasured != UNMEASURED {
        broke.push(format!("unmeasured {unmeasured:?}, not {UNMEASURED:?}"));
    }
    let failed = with(verdict, Status::Fail);
    if !failed.is_empty() {
        broke.push(format!("failed {failed:?}"));
    }
    if verdict.criteria.len() != CRITERIA {
        broke.push(format!(
            "{} criteria, not {CRITERIA}",
            verdict.criteria.len()
        ));
    }
    let unstamped = daemon_log
        .lines()
        .filter(|line| {
            let stamp = line.split_once(' ').map_or(*line, |(stamp, _)| stamp);
            stamp.parse::<jiff::Timestamp>().is_err()
        })
        .count();
    if unstamped > 0 {
        broke.push(format!("{unstamped} of the daemon's lines unstamped"));
    }
    let lives = daemon_log.lines().filter(|l| l.contains(LISTENING)).count();
    if lives != 1 + restarts {
        broke.push(format!(
            "the daemon's log has {lives} lives, for {restarts} restarts"
        ));
    }
    broke
}

/// What a run with both faults broke of what it promises: to fail on what they break, and only that.
pub(crate) fn faulty_broke(verdict: &Verdict) -> Vec<String> {
    let failed = with(verdict, Status::Fail);
    let mut broke = Vec::new();
    let missed: Vec<_> = BROKEN.iter().filter(|c| !failed.contains(c)).collect();
    if !missed.is_empty() {
        broke.push(format!("passed {missed:?}, which its faults break"));
    }
    let beside: Vec<_> = failed
        .iter()
        .filter(|c| !BROKEN.contains(c) && !MAY_BREAK.contains(c))
        .collect();
    if !beside.is_empty() {
        broke.push(format!("failed {beside:?}, which its faults don't break"));
    }
    broke
}

fn say(line: &str) {
    use std::io::Write as _;
    // Nothing is left to tell of a stdout that can't be written.
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// Runs the smoke profile into `out` with `faults`, then judges and saves it, printing the verdict:
/// the verdict, and how many times the driver restarted the daemon.
fn smoke_run(out: &Path, hours: f64, faults: Vec<Fault>) -> Result<(Verdict, usize), String> {
    let profile = profile("smoke", hours).ok_or("no smoke profile")?;
    say(&format!(
        "smoke: {hours} h measured, into {}",
        out.display()
    ));
    let dir = driver::run(profile, out, faults, None)?;
    let verdict = crate::judged(&dir, true)?;
    say(&crate::judge::report(&verdict));
    let restarts = crate::run::read(&dir)
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|e| matches!(e, Event::Daemon { up: true, .. }))
        .count();
    Ok((verdict, restarts))
}

/// The tail of what the driver logged, for whoever reads the output: the run's directory goes with
/// its container.
fn evidence(out: &Path) {
    const TAIL: usize = 200;
    let log = std::fs::read_to_string(out.join("driver.log")).unwrap_or_default();
    let lines: Vec<&str> = log.lines().collect();
    say(&format!(
        "--- {}/driver.log, its last {TAIL} lines",
        out.display()
    ));
    for line in lines.iter().skip(lines.len().saturating_sub(TAIL)) {
        say(line);
    }
}

/// The clean run, then the faulty one, into `runs`: what each broke, or nothing if both held.
pub(crate) fn smoke(runs: &Path) -> Result<Vec<String>, String> {
    let mut broke = Vec::new();
    let clean = runs.join("clean");
    let (verdict, restarts) = smoke_run(&clean, CLEAN_HOURS, Vec::new())?;
    let log = std::fs::read_to_string(clean.join("daemon.log"))
        .map_err(|e| format!("reading {}/daemon.log: {e}", clean.display()))?;
    let clean_broke = clean_broke(&verdict, &log, restarts);
    if !clean_broke.is_empty() {
        evidence(&clean);
    }
    broke.extend(
        clean_broke
            .into_iter()
            .map(|b| format!("the clean run: {b}")),
    );
    let faulty = runs.join("faulty");
    let both = vec![Fault::CloseHolder, Fault::SlowProbe];
    let (verdict, _) = smoke_run(&faulty, FAULTY_HOURS, both)?;
    let faulty_broke = faulty_broke(&verdict);
    if !faulty_broke.is_empty() {
        evidence(&faulty);
    }
    broke.extend(
        faulty_broke
            .into_iter()
            .map(|b| format!("the faulty run: {b}")),
    );
    Ok(broke)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::Criterion;

    /// A verdict of 14 criteria, `failed` failing, the slopes unmeasured and the rest passing.
    fn verdict(failed: &[&str]) -> Verdict {
        let names = [
            "duration",
            "holder-deaths",
            "children",
            "terminal-states",
            "output-loss",
            "seams",
            "probes",
            "holder-memory",
            "engine-budget",
            "counts",
            "daemon-memory",
            "echo",
            "churn",
            "engine",
        ];
        let criteria = names
            .iter()
            .map(|name| Criterion {
                name: (*name).to_owned(),
                status: if failed.contains(name) {
                    Status::Fail
                } else if UNMEASURED.contains(name) {
                    Status::Unmeasured
                } else {
                    Status::Pass
                },
                detail: String::new(),
            })
            .collect();
        Verdict {
            pass: failed.is_empty(),
            criteria,
        }
    }

    const LIFE: &str = "2026-12-05T17:24:10.123456789Z bazhen daemon listening on http://x\n";
    const LINE: &str = "2026-12-05T17:24:11Z a line\n";

    #[test]
    fn a_clean_run_holds_with_every_criterion_but_the_slopes_passed_and_each_life_logged() {
        assert_eq!(
            clean_broke(&verdict(&[]), &[LIFE, LINE, LIFE].concat(), 1),
            Vec::<String>::new()
        );
        assert_eq!(
            clean_broke(&verdict(&["echo"]), LIFE, 0),
            ["failed [\"echo\"]"]
        );
        let mut measured = verdict(&[]);
        for c in &mut measured.criteria {
            c.status = Status::Pass;
        }
        assert_eq!(
            clean_broke(&measured, LIFE, 0),
            ["unmeasured [], not [\"holder-memory\", \"daemon-memory\"]"]
        );
        let mut short = verdict(&[]);
        short.criteria.pop();
        assert!(
            clean_broke(&short, LIFE, 0)
                .iter()
                .any(|b| b == "13 criteria, not 14")
        );
        assert_eq!(
            clean_broke(&verdict(&[]), &[LIFE, "a line\n"].concat(), 0),
            ["1 of the daemon's lines unstamped"]
        );
        assert_eq!(
            clean_broke(&verdict(&[]), LIFE, 1),
            ["the daemon's log has 1 lives, for 1 restarts"]
        );
    }

    #[test]
    fn a_faulty_run_holds_failing_on_what_its_faults_break_and_only_that() {
        assert_eq!(faulty_broke(&verdict(&BROKEN)), Vec::<String>::new());
        assert_eq!(
            faulty_broke(&verdict(&[&BROKEN[..], &MAY_BREAK[..]].concat())),
            Vec::<String>::new()
        );
        assert_eq!(
            faulty_broke(&verdict(&["holder-deaths", "children", "terminal-states"])),
            ["passed [\"probes\"], which its faults break"]
        );
        assert_eq!(
            faulty_broke(&verdict(&[&BROKEN[..], &["echo"]].concat())),
            ["failed [\"echo\"], which its faults don't break"]
        );
        assert_eq!(
            faulty_broke(&verdict(&[])),
            [format!(
                "passed {:?}, which its faults break",
                BROKEN.iter().collect::<Vec<_>>()
            )]
        );
    }
}
