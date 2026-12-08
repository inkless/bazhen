//! What a run says when it ends, and how it ends.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use bazhen_rails::LEFT_RUNNING;

use crate::args::{Cap, Invocation, Kind};
use crate::escape::{Escapee, Stopping};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// How a capped run ran: in a scope of its own, watched in a group of its own, a test binary
/// watched by its runner, or inside the capped scope around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Scope,
    Watched,
    Owned,
    Through,
}

/// How a command ended: its exit code, or the signal that ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Code(i32),
    Signal(i32),
}

/// How a capped run ended, and what its memory did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub status: Status,
    pub peak: u64,
    pub memory_kills: u32,
    pub timed_out: bool,
    /// The processes still in the run's own scope or group once its command had gone and they had
    /// had a moment to end, which the run then stopped. A test binary's is 0: its runner doesn't
    /// count them.
    pub leftover: usize,
    /// The names of `leftover`'s processes, where it was counted.
    pub left: Option<Vec<String>>,
    /// Why a memory kill may have gone uncounted, when one may have.
    pub uncounted: Option<String>,
    /// What the command started that outlived it outside its scope or group and still runs,
    /// where that was counted: on Linux, on the host or as its sandbox's namespace owner, for a run.
    pub escaped: Option<Vec<Escapee>>,
    /// What a run owning its sandbox's PID namespace did about what escaped it.
    pub stopping: Option<Stopping>,
    /// Why what leaves the run can't be seen here, when it can't: the run then fails.
    pub unseen: Option<String>,
    /// Why its watchdog couldn't read all the run's memory, when it couldn't: its cap may then have
    /// fired late, and the run, a test binary's too, fails.
    pub unweighed: Option<String>,
    /// The names of the processes in the run that ran as another user, each once, whose memory its
    /// watchdog left out: macOS reads only this user's. One that lived long enough to hold memory
    /// the cap should have seen is in `unweighed` as well; the rest leave the run passing.
    pub foreign: Vec<String>,
}

impl Ended {
    /// This end, unseen for `why` as well: the reason it already has, if any, is the one kept.
    #[must_use]
    pub fn unseen_for(self, why: Option<String>) -> Self {
        Self {
            unseen: self.unseen.or(why),
            ..self
        }
    }
}

/// `n / unit`, rounded half up, in tenths: as JavaScript's `toFixed(1)` rounds a positive number.
fn tenths(n: u64, unit: u64) -> u128 {
    (u128::from(n) * 20 + u128::from(unit)) / (u128::from(unit) * 2)
}

/// `n / unit`, rounded half up, as JavaScript's `Math.round` rounds a positive number.
fn rounded(n: u128, unit: u128) -> u128 {
    (n * 2 + unit) / (unit * 2)
}

#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= GIB {
        let t = tenths(bytes, GIB);
        format!("{}.{} GiB", t / 10, t % 10)
    } else {
        format!("{} MiB", rounded(u128::from(bytes), u128::from(MIB)))
    }
}

#[must_use]
pub fn format_duration(time: Duration) -> String {
    let ms = time.as_millis();
    if ms >= 60_000 {
        format!("{} min", rounded(ms, 60_000))
    } else {
        format!("{} s", rounded(ms, 1000))
    }
}

/// Unicode's format characters (category Cf), as of Unicode 16.
const FORMAT: &[(u32, u32)] = &[
    (0xAD, 0xAD),
    (0x600, 0x605),
    (0x61C, 0x61C),
    (0x6DD, 0x6DD),
    (0x70F, 0x70F),
    (0x890, 0x891),
    (0x8E2, 0x8E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
];

/// A process's name with its control and format characters escaped, so it can't forge a line of
/// output or reorder one (a bidi override).
pub(crate) fn printable(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let code = u32::from(c);
        if c.is_control() || FORMAT.iter().any(|&(lo, hi)| (lo..=hi).contains(&code)) {
            if code < 0x100 {
                let _ = write!(out, "\\x{code:02x}");
            } else {
                let _ = write!(out, "\\u{{{code:x}}}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `tmux ×3, bazhen-holder ×1`: each name once, the most frequent first.
#[must_use]
pub fn name_counts(names: &[String]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let mut counted: Vec<(&str, usize)> = counts.into_iter().collect();
    // TypeScript's localeCompare broke ties; the case-folded name, then the name, stands in for it.
    counted.sort_by_key(|&(name, n)| (Reverse(n), name.to_lowercase(), name));
    let shown: Vec<String> = counted
        .iter()
        .map(|(name, n)| format!("{} ×{n}", printable(name)))
        .collect();
    shown.join(", ")
}

const fn killed(mode: Mode) -> &'static str {
    match mode {
        Mode::Scope => "killed N process(es) at the",
        Mode::Watched => "stopped the run at the",
        Mode::Owned => "killed the test process at the",
        Mode::Through => "killed N process(es) in the enclosing run while it ran, at its",
    }
}

/// What a run's end says about its caps; a test binary says nothing unless a cap fired, a kill went
/// uncounted, or its watchdog couldn't read all its memory. A run
/// through has the enclosing run's memory cap, which `cap.memory` then is, and its own time cap.
#[must_use]
pub fn report(ended: &Ended, cap: Cap, mode: Mode, test_binary: bool) -> Vec<String> {
    let mut lines = Vec::new();
    let memory = format_bytes(cap.memory);
    if !test_binary {
        lines.push(if mode == Mode::Through {
            format!("capped: under the enclosing run's {memory} memory cap")
        } else {
            format!("capped: peak {} of {memory}", format_bytes(ended.peak))
        });
    }
    if ended.memory_kills > 0 {
        let what = killed(mode).replace('N', &ended.memory_kills.to_string());
        lines.push(format!("capped: {what} {memory} memory cap"));
    } else if ended.timed_out {
        lines.push(format!(
            "capped: stopped at the {} time cap",
            format_duration(cap.time)
        ));
    } else if ended.status == Status::Signal(libc::SIGXCPU) {
        lines.push(
            "capped: stopped at its CPU-time limit, set for a test whose runner had died"
                .to_owned(),
        );
    }
    if !test_binary && ended.leftover > 0 {
        let names = match &ended.left {
            Some(left) if !left.is_empty() => format!(": {}", name_counts(left)),
            _ => String::new(),
        };
        let n = ended.leftover;
        lines.push(format!("capped: stopped {n}{LEFT_RUNNING}{names}"));
    }
    if let Some(why) = &ended.uncounted {
        lines.push(format!("capped: {why}"));
    }
    if let Some(stopping) = &ended.stopping {
        for (escapees, what) in [
            (&stopping.killed, "and it killed them"),
            (&stopping.ended, "and ended before it killed them"),
        ] {
            if !escapees.is_empty() {
                lines.push(format!(
                    "capped: {} process(es) its command started escaped its run, {what}: {}",
                    escapees.len(),
                    named(escapees)
                ));
            }
        }
        for why in &stopping.failed {
            lines.push(format!(
                "capped: it couldn't stop what escaped its run: {}",
                printable(why)
            ));
        }
    }
    if let Some(escaped) = ended.escaped.as_ref().filter(|e| !e.is_empty()) {
        lines.push(format!(
            "capped: {} process(es) its command started escaped its run and still run, not stopped: {}",
            escaped.len(),
            named(escaped)
        ));
    }
    if let Some(why) = &ended.unseen {
        lines.push(format!(
            "capped: can't see the processes that leave its run here: {why}"
        ));
    }
    if let Some(why) = &ended.unweighed {
        lines.push(format!(
            "capped: its watchdog couldn't read all the run's memory, so its cap may have fired late: {why}"
        ));
    }
    if !ended.foreign.is_empty() {
        lines.push(format!(
            "capped: its watchdog left out the memory of {} process(es) that ran as another user, \
             which it can't read: {}",
            ended.foreign.len(),
            name_counts(&ended.foreign)
        ));
    }
    lines
}

/// Each of `escapees` by its printable name and its pid.
pub(crate) fn named(escapees: &[Escapee]) -> String {
    escapees
        .iter()
        .map(|e| format!("{} (pid {})", printable(&e.name), e.pid))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How a run ends: as its command did, unless the command succeeded and the run failed all the
/// same, which the reason then says. A test binary ends as it did, a cap that fires on one kills
/// it, unless it passed while its memory went partly unread.
#[must_use]
pub fn exit_status(ended: &Ended, invocation: &Invocation) -> (Status, Option<&'static str>) {
    let status = ended.status;
    if status != Status::Code(0) {
        return (status, None);
    }
    let why = if invocation.kind == Kind::TestBinary {
        None
    } else if ended.memory_kills > 0 && !invocation.memory_kills_counted {
        Some("its memory cap killed a process in it")
    } else if ended.timed_out {
        Some("it reached its time cap")
    } else if ended.leftover > 0 {
        Some("its command left processes running")
    } else if ended
        .stopping
        .as_ref()
        .is_some_and(|s| !s.failed.is_empty())
    {
        Some("it couldn't stop what escaped its run")
    } else if ended.escaped.as_ref().is_some_and(|e| !e.is_empty())
        || ended
            .stopping
            .as_ref()
            .is_some_and(|s| !s.killed.is_empty() || !s.ended.is_empty())
    {
        Some("processes its command started escaped its run")
    } else if ended.unseen.is_some() {
        Some("it can't see the processes that leave its run here")
    } else {
        None
    }
    .or_else(|| {
        ended
            .unweighed
            .is_some()
            .then_some("its watchdog couldn't read all its memory")
    });
    (
        if why.is_some() {
            Status::Code(1)
        } else {
            status
        },
        why,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_args;

    const CAP: Cap = Cap {
        memory: 8 * GIB,
        time: Duration::from_mins(20),
    };

    fn ended() -> Ended {
        Ended {
            status: Status::Code(0),
            peak: 3 * GIB,
            memory_kills: 0,
            timed_out: false,
            leftover: 0,
            left: None,
            uncounted: None,
            escaped: None,
            stopping: None,
            unseen: None,
            unweighed: None,
            foreign: Vec::new(),
        }
    }

    #[test]
    fn keeps_why_its_count_couldnt_see_when_it_started_as_a_subreaper() {
        let uncounted = Ended {
            unseen: Some("it can't list its own children: denied".to_owned()),
            ..ended()
        };
        assert_eq!(
            [
                uncounted.unseen_for(None).unseen,
                ended()
                    .unseen_for(Some("process 7 traces it".to_owned()))
                    .unseen,
                ended().unseen_for(None).unseen,
            ],
            [
                Some("it can't list its own children: denied".to_owned()),
                Some("process 7 traces it".to_owned()),
                None,
            ]
        );
    }

    fn names(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn gives_a_commands_peak_against_its_cap() {
        assert_eq!(
            report(&ended(), CAP, Mode::Scope, false),
            names(&["capped: peak 3.0 GiB of 8.0 GiB"])
        );
    }

    #[test]
    fn names_each_modes_memory_kill() {
        let kills = |n, mode, binary| {
            report(
                &Ended {
                    memory_kills: n,
                    ..ended()
                },
                CAP,
                mode,
                binary,
            )
        };
        assert!(
            kills(2, Mode::Scope, false)
                .contains(&"capped: killed 2 process(es) at the 8.0 GiB memory cap".to_owned())
        );
        assert!(
            kills(1, Mode::Watched, false)
                .contains(&"capped: stopped the run at the 8.0 GiB memory cap".to_owned())
        );
        assert_eq!(
            kills(1, Mode::Owned, true),
            names(&["capped: killed the test process at the 8.0 GiB memory cap"])
        );
        assert_eq!(
            kills(2, Mode::Through, true),
            names(&[
                "capped: killed 2 process(es) in the enclosing run while it ran, at its 8.0 GiB \
                 memory cap"
            ])
        );
    }

    #[test]
    fn names_the_time_cap_only_when_no_memory_kill_explains_the_end() {
        let timed = Ended {
            timed_out: true,
            ..ended()
        };
        assert!(
            report(&timed, CAP, Mode::Scope, false)
                .contains(&"capped: stopped at the 20 min time cap".to_owned())
        );
        let both = Ended {
            memory_kills: 1,
            ..timed
        };
        assert_eq!(
            report(&both, CAP, Mode::Scope, false),
            names(&[
                "capped: peak 3.0 GiB of 8.0 GiB",
                "capped: killed 1 process(es) at the 8.0 GiB memory cap"
            ])
        );
    }

    #[test]
    fn keeps_a_test_binary_quiet_unless_a_cap_fired_or_a_kill_went_uncounted() {
        let killed = Ended {
            status: Status::Signal(libc::SIGKILL),
            ..ended()
        };
        assert_eq!(
            report(&ended(), CAP, Mode::Scope, true),
            Vec::<String>::new()
        );
        assert_eq!(
            report(&killed, CAP, Mode::Scope, true),
            Vec::<String>::new()
        );
        let why = "journalctl couldn't be read";
        let uncounted = Ended {
            uncounted: Some(why.to_owned()),
            ..killed
        };
        assert_eq!(
            report(&uncounted, CAP, Mode::Scope, true),
            vec![format!("capped: {why}")]
        );
        let cpu = Ended {
            status: Status::Signal(libc::SIGXCPU),
            ..ended()
        };
        assert_eq!(
            report(&cpu, CAP, Mode::Owned, true),
            names(&["capped: stopped at its CPU-time limit, set for a test whose runner had died"])
        );
    }

    #[test]
    fn names_the_enclosing_runs_cap_for_a_run_through() {
        assert_eq!(
            report(&ended(), CAP, Mode::Through, false),
            names(&["capped: under the enclosing run's 8.0 GiB memory cap"])
        );
    }

    #[test]
    fn says_what_a_runs_command_left_running_the_most_of_one_name_first() {
        let two = Ended {
            leftover: 2,
            ..ended()
        };
        assert_eq!(
            report(&two, CAP, Mode::Scope, false),
            names(&[
                "capped: peak 3.0 GiB of 8.0 GiB",
                "capped: stopped 2 process(es) its command left running"
            ])
        );
        assert_eq!(report(&two, CAP, Mode::Through, true), Vec::<String>::new());
        let left = Ended {
            leftover: 4,
            left: Some(names(&["sleep", "tmux", "bazhen-holder", "tmux"])),
            ..ended()
        };
        assert_eq!(
            report(&left, CAP, Mode::Watched, false)
                .get(1)
                .map(String::as_str),
            Some(
                "capped: stopped 4 process(es) its command left running: tmux ×2, bazhen-holder ×1, sleep ×1"
            )
        );
    }

    #[test]
    fn escapes_a_names_control_and_format_characters_so_it_cant_forge_a_line() {
        let left = names(&[
            "x\ncapped: a forged line",
            "tab\there",
            "rtl\u{202E}exe.txt",
        ]);
        let forged = Ended {
            leftover: 3,
            left: Some(left),
            ..ended()
        };
        assert!(report(&forged, CAP, Mode::Scope, false).contains(
            &"capped: stopped 3 process(es) its command left running: rtl\\u{202e}exe.txt ×1, tab\\x09here ×1, x\\x0acapped: a forged line ×1"
                .to_owned()
        ));
    }

    fn escapees(named: &[(u32, &str)]) -> Vec<Escapee> {
        named
            .iter()
            .map(|&(pid, name)| Escapee {
                pid,
                name: name.to_owned(),
            })
            .collect()
    }

    #[test]
    fn names_each_process_that_escaped_with_its_pid_and_says_it_was_left_running() {
        let escaped = Ended {
            escaped: Some(escapees(&[(300, "tmux"), (412, "x\ncapped: forged")])),
            ..ended()
        };
        assert_eq!(
            report(&escaped, CAP, Mode::Watched, false)
                .get(1)
                .map(String::as_str),
            Some(
                "capped: 2 process(es) its command started escaped its run and still run, not stopped: tmux (pid 300), x\\x0acapped: forged (pid 412)"
            )
        );
        let none = Ended {
            escaped: Some(escapees(&[])),
            ..ended()
        };
        assert_eq!(report(&none, CAP, Mode::Scope, false).len(), 1);
    }

    #[test]
    fn says_why_it_cant_see_what_leaves_a_run() {
        let unseen = Ended {
            unseen: Some("process 7 traces it".to_owned()),
            ..ended()
        };
        assert_eq!(
            report(&unseen, CAP, Mode::Watched, false)
                .get(1)
                .map(String::as_str),
            Some("capped: can't see the processes that leave its run here: process 7 traces it")
        );
    }

    #[test]
    fn says_why_its_watchdog_couldnt_read_all_a_runs_memory_for_a_test_binary_too() {
        let unweighed = Ended {
            unweighed: Some("it can't read /proc/7/status: denied".to_owned()),
            ..ended()
        };
        let line = "capped: its watchdog couldn't read all the run's memory, so its cap may have \
                    fired late: it can't read /proc/7/status: denied";
        assert_eq!(
            [
                report(&unweighed, CAP, Mode::Watched, false)
                    .get(1)
                    .cloned(),
                report(&unweighed, CAP, Mode::Owned, true).first().cloned(),
                report(&ended(), CAP, Mode::Owned, true).first().cloned(),
            ],
            [Some(line.to_owned()), Some(line.to_owned()), None]
        );
    }

    #[test]
    fn names_another_users_processes_its_watchdog_left_out_but_passes_the_run() {
        let foreign = Ended {
            foreign: ["ps", "sudo", "ps"].map(str::to_owned).to_vec(),
            ..ended()
        };
        let run = parse_args(&names(&["--memory", "8G", "--time", "20m", "--", "vitest"])).unwrap();
        assert_eq!(
            (
                report(&foreign, CAP, Mode::Watched, false),
                exit_status(&foreign, &run),
            ),
            (
                vec![
                    "capped: peak 3.0 GiB of 8.0 GiB".to_owned(),
                    "capped: its watchdog left out the memory of 3 process(es) that ran as another \
                     user, which it can't read: ps ×2, sudo ×1"
                        .to_owned(),
                ],
                (Status::Code(0), None),
            )
        );
    }

    #[test]
    fn fails_a_passed_run_or_test_binary_whose_memory_its_watchdog_couldnt_all_read() {
        let run = parse_args(&names(&["--memory", "8G", "--time", "20m", "--", "vitest"])).unwrap();
        let binary = parse_args(&names(&["--test-binary", "--", "/t/a"])).unwrap();
        let unweighed = Ended {
            unweighed: Some("why".to_owned()),
            ..ended()
        };
        let failed = Ended {
            status: Status::Code(3),
            ..unweighed.clone()
        };
        let why = Some("its watchdog couldn't read all its memory");
        assert_eq!(
            [
                exit_status(&unweighed, &run),
                exit_status(&unweighed, &binary),
                exit_status(&failed, &run),
                exit_status(&failed, &binary),
                exit_status(&ended(), &binary),
            ],
            [
                (Status::Code(1), why),
                (Status::Code(1), why),
                (Status::Code(3), None),
                (Status::Code(3), None),
                (Status::Code(0), None),
            ]
        );
    }

    #[test]
    fn names_what_a_namespace_owner_killed_apart_from_what_still_runs() {
        let both = Ended {
            stopping: Some(Stopping {
                killed: escapees(&[(30, "sleep"), (31, "x\ncapped: forged")]),
                ended: escapees(&[(32, "own")]),
                failed: vec!["refusing to signal process 33: why\ncapped: forged".to_owned()],
            }),
            escaped: Some(escapees(&[(40, "stuck")])),
            ..ended()
        };
        assert_eq!(
            report(&both, CAP, Mode::Owned, false).get(1..),
            Some(
                &[
                    "capped: 2 process(es) its command started escaped its run, and it killed them: sleep (pid 30), x\\x0acapped: forged (pid 31)".to_owned(),
                    "capped: 1 process(es) its command started escaped its run, and ended before it killed them: own (pid 32)".to_owned(),
                    "capped: it couldn't stop what escaped its run: refusing to signal process 33: why\\x0acapped: forged".to_owned(),
                    "capped: 1 process(es) its command started escaped its run and still run, not stopped: stuck (pid 40)".to_owned(),
                ][..]
            )
        );
    }

    #[test]
    fn fails_a_passed_run_that_something_escaped_or_that_cant_see_escapes() {
        let run = parse_args(&names(&["--memory", "8G", "--time", "20m", "--", "vitest"])).unwrap();
        let escaped = Ended {
            escaped: Some(escapees(&[(300, "tmux")])),
            ..ended()
        };
        let unseen = Ended {
            unseen: Some("why".to_owned()),
            ..ended()
        };
        let killed = Ended {
            stopping: Some(Stopping {
                killed: escapees(&[(30, "sleep")]),
                ..Stopping::default()
            }),
            escaped: Some(escapees(&[])),
            ..ended()
        };
        let ended_alone = Ended {
            stopping: Some(Stopping {
                ended: escapees(&[(31, "own")]),
                ..Stopping::default()
            }),
            escaped: Some(escapees(&[])),
            ..ended()
        };
        let failed = Ended {
            stopping: Some(Stopping {
                failed: vec!["why".to_owned()],
                ..Stopping::default()
            }),
            escaped: Some(escapees(&[])),
            ..ended()
        };
        let none = Ended {
            escaped: Some(escapees(&[])),
            stopping: Some(Stopping::default()),
            ..ended()
        };
        assert_eq!(
            [
                exit_status(&escaped, &run),
                exit_status(&killed, &run),
                exit_status(&ended_alone, &run),
                exit_status(&failed, &run),
                exit_status(&unseen, &run),
                exit_status(&none, &run)
            ],
            [
                (
                    Status::Code(1),
                    Some("processes its command started escaped its run")
                ),
                (
                    Status::Code(1),
                    Some("processes its command started escaped its run")
                ),
                (
                    Status::Code(1),
                    Some("processes its command started escaped its run")
                ),
                (
                    Status::Code(1),
                    Some("it couldn't stop what escaped its run")
                ),
                (
                    Status::Code(1),
                    Some("it can't see the processes that leave its run here")
                ),
                (Status::Code(0), None)
            ]
        );
    }

    #[test]
    fn rounds_sizes_and_durations_half_up() {
        assert_eq!(format_duration(Duration::from_secs(2)), "2 s");
        assert_eq!(format_duration(Duration::from_mins(120)), "120 min");
        assert_eq!(format_duration(Duration::from_secs(90)), "2 min");
        assert_eq!(format_bytes(GIB + GIB / 4), "1.3 GiB");
        assert_eq!(format_bytes(MIB + MIB / 2), "2 MiB");
    }

    #[test]
    fn keeps_a_failed_commands_status_and_a_test_binarys_whatever_its_caps_did() {
        let run = parse_args(&names(&["--memory", "8G", "--time", "20m", "--", "vitest"])).unwrap();
        let binary = parse_args(&names(&["--test-binary", "--", "/t/a"])).unwrap();
        let fired = Ended {
            memory_kills: 1,
            timed_out: true,
            leftover: 1,
            ..ended()
        };
        let killed = Status::Signal(libc::SIGKILL);
        assert_eq!(
            exit_status(
                &Ended {
                    status: Status::Code(3),
                    ..fired.clone()
                },
                &run
            ),
            (Status::Code(3), None)
        );
        assert_eq!(
            exit_status(
                &Ended {
                    status: killed,
                    ..fired.clone()
                },
                &run
            ),
            (killed, None)
        );
        assert_eq!(exit_status(&fired, &binary), (Status::Code(0), None));
    }

    #[test]
    fn fails_a_passed_run_on_an_uncounted_memory_kill_its_time_cap_or_a_leftover() {
        let run = parse_args(&names(&["--memory", "8G", "--time", "20m", "--", "vitest"])).unwrap();
        let counting = Invocation {
            memory_kills_counted: true,
            ..run.clone()
        };
        let killed = Ended {
            memory_kills: 1,
            ..ended()
        };
        let fail = |why| (Status::Code(1), Some(why));
        assert_eq!(
            exit_status(&killed, &run),
            fail("its memory cap killed a process in it")
        );
        assert_eq!(exit_status(&killed, &counting), (Status::Code(0), None));
        assert_eq!(
            exit_status(
                &Ended {
                    timed_out: true,
                    ..killed.clone()
                },
                &counting
            ),
            fail("it reached its time cap")
        );
        assert_eq!(
            exit_status(
                &Ended {
                    leftover: 1,
                    ..killed
                },
                &counting
            ),
            fail("its command left processes running")
        );
        assert_eq!(exit_status(&ended(), &run), (Status::Code(0), None));
    }
}
