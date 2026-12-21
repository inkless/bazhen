//! What a run is asked to do, from its argv.

use std::time::Duration;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// A run's memory cap, in bytes, and its time cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cap {
    pub memory: u64,
    pub time: Duration,
}

/// Each test process's own cap; scripts/check-standards.ts holds a script's caps to its maxima.
pub const TEST_BINARY_CAP: Cap = Cap {
    memory: 4 * GIB,
    time: Duration::from_mins(15),
};

/// The standards check allows it only on the targets in `COUNTED_KILLS_TARGETS` in
/// standards/tests.toml.
pub const COUNTED_KILLS_FLAG: &str = bazhen_rails::COUNTED_KILLS_FLAG;
pub const OWN_SCOPE_FLAG: &str = bazhen_rails::OWN_SCOPE_FLAG;
/// Asks, alone, whether the caller is inside a capped run, and runs nothing.
pub const ENCLOSED_FLAG: &str = "--enclosed";

/// A run of a command, or a test binary its runner starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Run,
    TestBinary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub kind: Kind,
    pub cap: Cap,
    /// Whether a memory kill is an outcome the command counts, which doesn't fail the run.
    pub memory_kills_counted: bool,
    /// Whether a run gets a scope of its own even inside a capped scope.
    pub own_scope: bool,
    pub command: String,
    pub args: Vec<String>,
}

/// Why an argv was refused: what the run then prints.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Usage {
    #[error(
        "usage: capped [--own-scope] --memory <n>G --time <n>m [--memory-kills-counted] -- \
         <command> [args...], or capped --test-binary [--memory <n>M] -- <binary> [args...], or \
         capped --enclosed, or capped --emit-self"
    )]
    Shape,
    #[error("a memory cap is a whole number of M or G, not \"{0}\"")]
    Size(String),
    #[error("a time cap is a whole number of s, m or h, of a year at most, not \"{0}\"")]
    Duration(String),
}

/// A whole number followed by one unit letter, as `512M` or `20m` are.
fn number_and_unit(text: &str) -> Option<(u64, char)> {
    let unit = text.chars().last()?;
    let digits = text.strip_suffix(unit)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, unit))
}

/// `512M` or `8G`, in bytes.
///
/// # Errors
///
/// `Usage::Size` for anything else, or for a cap of nothing.
pub fn parse_size(text: &str) -> Result<u64, Usage> {
    let bytes = number_and_unit(text).and_then(|(n, unit)| match unit {
        'M' => n.checked_mul(MIB),
        'G' => n.checked_mul(GIB),
        _ => None,
    });
    bytes
        .filter(|&b| b > 0)
        .ok_or_else(|| Usage::Size(text.to_owned()))
}

/// The longest time cap: a year, far past any run's, and far inside what an `Instant` can add.
const MAX_TIME_S: u64 = 365 * 24 * 3600;

/// `90s`, `20m` or `2h`.
///
/// # Errors
///
/// `Usage::Duration` for anything else, or for a cap of nothing or past a year.
pub fn parse_duration(text: &str) -> Result<Duration, Usage> {
    let secs = number_and_unit(text).and_then(|(n, unit)| match unit {
        's' => Some(n),
        'm' => n.checked_mul(60),
        'h' => n.checked_mul(3600),
        _ => None,
    });
    secs.filter(|&s| s > 0 && s <= MAX_TIME_S)
        .map(Duration::from_secs)
        .ok_or_else(|| Usage::Duration(text.to_owned()))
}

/// A run's caps and command, from its argv: options, `--`, then the command.
///
/// # Errors
///
/// `Usage` for an argv of any other shape, or a cap that doesn't parse.
pub fn parse_args(argv: &[String]) -> Result<Invocation, Usage> {
    let at = argv.iter().position(|a| a == "--").ok_or(Usage::Shape)?;
    let (options, rest) = argv.split_at(at);
    let rest = rest.get(1..).unwrap_or_default();
    // `make capped ARGS='cargo test'` hands on its own `--` as well.
    let rest = match rest.split_first() {
        Some((first, after)) if first == "--" => after,
        _ => rest,
    };
    let (command, words) = rest.split_first().ok_or(Usage::Shape)?;
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let (kind, cap, memory_kills_counted, own_scope) = match options.as_slice() {
        ["--test-binary"] => (Kind::TestBinary, TEST_BINARY_CAP, false, false),
        ["--test-binary", "--memory", memory] => {
            let cap = Cap {
                memory: parse_size(memory)?,
                ..TEST_BINARY_CAP
            };
            (Kind::TestBinary, cap, false, false)
        }
        options => {
            let (own_scope, caps) = match options.split_first() {
                Some((&OWN_SCOPE_FLAG, caps)) => (true, caps),
                _ => (false, options),
            };
            let (counted, size, duration) = match caps {
                ["--memory", size, "--time", duration] => (false, size, duration),
                ["--memory", size, "--time", duration, COUNTED_KILLS_FLAG] => {
                    (true, size, duration)
                }
                _ => return Err(Usage::Shape),
            };
            let cap = Cap {
                memory: parse_size(size)?,
                time: parse_duration(duration)?,
            };
            (Kind::Run, cap, counted, own_scope)
        }
    };
    Ok(Invocation {
        kind,
        cap,
        memory_kills_counted,
        own_scope,
        command: command.clone(),
        args: words.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn parsed(words: &[&str]) -> Result<Invocation, Usage> {
        parse_args(&argv(words))
    }

    const CAP: Cap = Cap {
        memory: 8 * GIB,
        time: Duration::from_mins(20),
    };

    #[test]
    fn takes_a_commands_caps_and_its_whole_argv() {
        let got = parsed(&[
            "--memory", "8G", "--time", "20m", "--", "vitest", "run", "--x",
        ]);
        let want = Invocation {
            kind: Kind::Run,
            cap: CAP,
            memory_kills_counted: false,
            own_scope: false,
            command: "vitest".to_owned(),
            args: argv(&["run", "--x"]),
        };
        assert_eq!(got, Ok(want));
    }

    #[test]
    fn gives_a_test_binary_the_runners_cap_or_a_smaller_memory_cap_it_is_given() {
        let want = Invocation {
            kind: Kind::TestBinary,
            cap: TEST_BINARY_CAP,
            memory_kills_counted: false,
            own_scope: false,
            command: "/t/deps/a-1f".to_owned(),
            args: argv(&["--list"]),
        };
        assert_eq!(
            parsed(&["--test-binary", "--", "/t/deps/a-1f", "--list"]),
            Ok(want)
        );
        let small = parsed(&["--test-binary", "--memory", "128M", "--", "/t/a"]).map(|i| i.cap);
        assert_eq!(
            small,
            Ok(Cap {
                memory: 128 * MIB,
                time: TEST_BINARY_CAP.time
            })
        );
        assert_eq!(
            parsed(&["--test-binary", "--time", "1m", "--", "/t/a"]),
            Err(Usage::Shape)
        );
    }

    #[test]
    fn takes_a_runs_word_that_it_counts_its_memory_kills_after_its_caps_alone() {
        let counted = parsed(&[
            "--memory",
            "8G",
            "--time",
            "20m",
            COUNTED_KILLS_FLAG,
            "--",
            "x",
        ]);
        assert_eq!(
            counted.map(|i| (i.kind, i.memory_kills_counted)),
            Ok((Kind::Run, true))
        );
        let first = parsed(&[
            COUNTED_KILLS_FLAG,
            "--memory",
            "8G",
            "--time",
            "20m",
            "--",
            "x",
        ]);
        assert_eq!(first, Err(Usage::Shape));
        let binary = parsed(&["--test-binary", COUNTED_KILLS_FLAG, "--", "/t/a"]);
        assert_eq!(binary, Err(Usage::Shape));
    }

    #[test]
    fn takes_a_runs_word_that_it_wants_a_scope_of_its_own_before_its_caps_alone() {
        let own = parsed(&[OWN_SCOPE_FLAG, "--memory", "8G", "--time", "20m", "--", "x"]);
        assert_eq!(
            own.map(|i| (i.kind, i.cap, i.own_scope)),
            Ok((Kind::Run, CAP, true))
        );
        let both = [
            OWN_SCOPE_FLAG,
            "--memory",
            "8G",
            "--time",
            "20m",
            COUNTED_KILLS_FLAG,
            "--",
            "x",
        ];
        assert_eq!(
            parsed(&both).map(|i| (i.own_scope, i.memory_kills_counted)),
            Ok((true, true))
        );
        let after = parsed(&["--memory", "8G", "--time", "20m", OWN_SCOPE_FLAG, "--", "x"]);
        assert_eq!(after, Err(Usage::Shape));
        assert_eq!(
            parsed(&[OWN_SCOPE_FLAG, "--test-binary", "--", "/t/a"]),
            Err(Usage::Shape)
        );
        assert_eq!(
            parsed(&["--test-binary", OWN_SCOPE_FLAG, "--", "/t/a"]),
            Err(Usage::Shape)
        );
    }

    #[test]
    fn drops_the_separator_pnpm_hands_on_but_not_one_the_command_itself_is_given() {
        let run = parsed(&[
            "--memory", "8G", "--time", "2h", "--", "--", "cargo", "--", "x",
        ]);
        assert_eq!(
            run.map(|i| (i.command, i.args)),
            Ok(("cargo".to_owned(), argv(&["--", "x"])))
        );
    }

    #[test]
    fn refuses_a_run_without_both_caps_or_without_a_command() {
        assert_eq!(
            parsed(&["--memory", "8G", "--", "vitest"]),
            Err(Usage::Shape)
        );
        assert_eq!(
            parsed(&["--memory", "8G", "--time", "20m", "--"]),
            Err(Usage::Shape)
        );
        assert_eq!(parsed(&["vitest", "run"]), Err(Usage::Shape));
    }

    #[test]
    fn reads_sizes_and_durations_and_refuses_a_cap_of_nothing() {
        assert_eq!(parse_size("512M"), Ok(512 * MIB));
        assert_eq!(parse_duration("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(parse_duration("2h"), Ok(Duration::from_secs(7200)));
        for size in ["0G", "8GB", "G", "-1G", "+1G", "99999999999999999999G"] {
            assert_eq!(
                parse_size(size),
                Err(Usage::Size(size.to_owned())),
                "{size}"
            );
        }
        for time in ["20", "0s", "31536001s", "18446744073709551615s"] {
            assert_eq!(
                parse_duration(time),
                Err(Usage::Duration(time.to_owned())),
                "{time}"
            );
        }
        assert_eq!(parse_duration("8760h"), Ok(Duration::from_hours(365 * 24)));
    }
}
