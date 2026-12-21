//! Whether systemd enforces a run's caps here, and so how the run is capped.

use std::fmt::Write as _;
use std::io::Read as _;
use std::time::Duration;

use bazhen_host_guard::scope::{
    ProbeReading, delegating_probe_script, delegation, parse_probe, systemd_version,
};
use bazhen_rails::SLICE;

use crate::args::Cap;
use crate::caps::{CAPPED_ENV, scope_argv};
use crate::helper::answer;
use crate::leaves::LEAVES;
use crate::report::Mode;

const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// The first systemd whose `systemd-run` can be told to pass a command's `${…}` through as it is
/// (`--expand-environment=no`, which [`scope_argv`] passes). From 259 it expands them in a scope's
/// command line by default, which would rewrite a run's shell script, and the probe's own.
pub(crate) const MIN_SYSTEMD: u32 = 254;
/// The shell a probe scope runs its script with: any POSIX sh, which finds the probe's `mkdir` and
/// `env` by its own default path, as a scope names no `PATH`.
const PROBE_SHELL: &str = "/bin/sh";

/// Why systemd can't cap a run here, or none when it can.
pub type Verdict = Result<(), String>;

/// Whether a probe's reading shows systemd enforcing the caps it was asked for.
///
/// # Errors
///
/// Why not, naming the first cap that reads back wrong, or the systemd that can't set it.
pub fn judge_probe(cap: Cap, slice: u64, version: Option<u32>, got: &ProbeReading) -> Verdict {
    let version = version.ok_or("systemd-run printed no version it can read")?;
    if version < MIN_SYSTEMD {
        return Err(format!("systemd {version} is older than {MIN_SYSTEMD}"));
    }
    let want = [
        ("memory.max", &got.memory, cap.memory),
        ("memory.swap.max", &got.swap, 0),
        ("the slice's memory.max", &got.slice, slice),
        ("the slice's memory.swap.max", &got.slice_swap, 0),
    ];
    for (name, value, expected) in want {
        let value = value.as_deref().map(str::trim);
        if value != Some(expected.to_string().as_str()) {
            let read = value.unwrap_or("nothing");
            return Err(format!(
                "a probe scope's {name} reads {read}, not {expected}"
            ));
        }
    }
    delegation(got).map_err(|why| {
        format!(
            "systemd {version} won't delegate a run's scope with its memory controller{why}, so a \
             test killed at its cap could take its runner too"
        )
    })
}

/// Six random bytes as hex, for a unit name no other run has.
#[must_use]
pub fn random() -> String {
    let mut bytes = [0u8; 6];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if read.is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        for (byte, from) in bytes.iter_mut().zip(nanos.to_le_bytes()) {
            *byte = from;
        }
    }
    bytes.iter().fold(String::with_capacity(12), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

/// A capped run's unit: `bazhen-capped-<pid>-<random>.scope`.
#[must_use]
pub fn unit_name() -> String {
    format!("bazhen-capped-{}-{}.scope", std::process::id(), random())
}

/// Whether systemd enforces `cap` here: it sets the shared slice's cap, then starts a scope like a
/// real one, reads the caps from inside it, and splits it in two as a real one is split. A user
/// manager without the memory controller takes `MemoryMax` and enforces nothing, and only reading
/// it back tells the two apart.
///
/// A step that fails says which it was and what its helper said.
///
/// # Errors
///
/// The chokepoint's, when it refuses to stop a helper that hung.
pub fn probe_systemd(cap: Cap, slice: u64) -> Result<Verdict, bazhen_host_guard::Error> {
    probe_with(cap, slice, answer)
}

/// A helper's stdout, or why it gave none, as `answer` gives them.
type Answer = Result<Result<String, String>, bazhen_host_guard::Error>;

/// `probe_systemd`, with each helper run by `ask`.
fn probe_with(
    cap: Cap,
    slice: u64,
    ask: impl Fn(&str, &[String], Duration) -> Answer,
) -> Result<Verdict, bazhen_host_guard::Error> {
    let version = match ask("systemd-run", &["--version".to_owned()], STEP_TIMEOUT)? {
        Ok(out) => systemd_version(out.as_bytes()),
        Err(why) => return Ok(Err(format!("systemd-run can't say its version: {why}"))),
    };
    let empty = ProbeReading::default();
    match version {
        Some(v) if v >= MIN_SYSTEMD => {}
        _ => return Ok(judge_probe(cap, slice, version, &empty)),
    }
    let set = [
        "--user",
        "set-property",
        "--runtime",
        SLICE,
        &format!("MemoryMax={slice}"),
        "MemorySwapMax=0",
    ]
    .map(str::to_owned);
    if let Err(why) = ask("systemctl", &set, STEP_TIMEOUT)? {
        return Ok(Err(format!("systemctl couldn't set {SLICE}'s cap: {why}")));
    }
    let probe = Cap {
        memory: cap.memory,
        time: STEP_TIMEOUT,
    };
    let script = ["-c".to_owned(), delegating_probe_script(LEAVES)];
    let argv = scope_argv(&unit_name(), probe, PROBE_SHELL, &script);
    let read = match ask("systemd-run", &argv, STEP_TIMEOUT)? {
        Ok(read) => read,
        Err(why) => return Ok(Err(format!("a probe scope wouldn't start: {why}"))),
    };
    let Some(reading) = parse_probe(read.as_bytes()) else {
        return Ok(Err(format!(
            "a probe scope printed no reading: {:?}",
            read.lines().next().unwrap_or_default()
        )));
    };
    Ok(judge_probe(cap, slice, version, &reading))
}

/// Why the caller isn't inside a capped run, or `None` when it is: inside a capped scope, whose cap
/// holds it, or below the watchdog a watched run names in `BZ_CAPPED`, where systemd can't cap. A
/// watchdog where systemd can cap doesn't count: a run here would have had a scope, so a watchdog
/// named here is a variable set by hand, or one a run elsewhere left.
///
/// # Errors
///
/// `probe`'s.
pub fn enclosed<E>(
    in_scope: impl FnOnce() -> bool,
    watchdog: impl FnOnce() -> Option<u32>,
    probe: impl FnOnce() -> Result<Verdict, E>,
) -> Result<Option<String>, E> {
    if in_scope() {
        return Ok(None);
    }
    if watchdog().is_none() {
        return Ok(Some("it isn't inside a capped run".to_owned()));
    }
    Ok(probe()?.is_ok().then(|| {
        format!(
            "{CAPPED_ENV} names a watchdog, but systemd can cap a run here, so it doesn't count"
        )
    }))
}

/// What is being capped: a test binary its runner starts, a run, or a run that needs a scope of its
/// own even inside a capped scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    TestBinary,
    Run,
    OwnScope,
}

/// How to run under `cap`, and, when systemd can't cap here, why. Inside a capped scope a command
/// runs through, so the scope's cap holds it too: a scope of its own would be a sibling, outside
/// that cap. An own-scope run takes one all the same, because a group inside the scope can't reach
/// what its command starts in a session of its own, and only stopping a scope of its own ends
/// that. Anywhere else a command gets a scope of its own, or a watch where systemd can't cap.
///
/// # Errors
///
/// `probe`'s.
pub fn choose_mode<E>(
    kind: RunKind,
    in_scope: impl FnOnce() -> bool,
    probe: impl FnOnce() -> Result<Verdict, E>,
) -> Result<(Mode, Option<String>), E> {
    if kind != RunKind::OwnScope && in_scope() {
        return Ok((Mode::Through, None));
    }
    Ok(match probe()? {
        Ok(()) => (Mode::Scope, None),
        Err(why) if kind == RunKind::TestBinary => (Mode::Owned, Some(why)),
        Err(why) => (Mode::Watched, Some(why)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const CAP: Cap = Cap {
        memory: 8 * GIB,
        time: Duration::from_mins(20),
    };
    const SLICE_MEMORY: u64 = 37 * GIB;

    fn good() -> ProbeReading {
        ProbeReading {
            memory: Some(format!("{}\n", CAP.memory)),
            swap: Some("0\n".to_owned()),
            slice: Some(format!("{SLICE_MEMORY}\n")),
            slice_swap: Some("0\n".to_owned()),
            delegated: Some("yes".to_owned()),
        }
    }

    fn judged(got: &ProbeReading) -> Verdict {
        judge_probe(CAP, SLICE_MEMORY, Some(MIN_SYSTEMD), got)
    }

    #[test]
    fn takes_a_scope_that_reads_back_every_cap_it_was_given() {
        assert_eq!(judged(&good()), Ok(()));
    }

    #[test]
    fn refuses_a_memory_controller_that_took_memory_max_and_enforces_nothing() {
        let why = judged(&ProbeReading {
            memory: Some("max\n".to_owned()),
            ..good()
        });
        assert!(
            why.as_ref()
                .is_err_and(|w| w.contains("memory.max reads max")),
            "{why:?}"
        );
    }

    #[test]
    fn refuses_a_scope_that_can_still_swap_or_a_slice_without_its_cap() {
        let max = Some("max".to_owned());
        assert!(
            judged(&ProbeReading {
                swap: max.clone(),
                ..good()
            })
            .is_err()
        );
        assert!(
            judged(&ProbeReading {
                slice: max.clone(),
                ..good()
            })
            .is_err()
        );
        assert!(
            judged(&ProbeReading {
                slice_swap: max,
                ..good()
            })
            .is_err()
        );
        assert!(
            judged(&ProbeReading {
                slice_swap: None,
                ..good()
            })
            .is_err()
        );
    }

    #[test]
    fn refuses_a_manager_that_wont_let_a_run_split_its_scope_saying_why() {
        for delegated in [None, Some("no".to_owned())] {
            let refused = judged(&ProbeReading {
                delegated,
                ..good()
            })
            .unwrap_err();
            assert!(
                refused.contains(&format!("systemd {MIN_SYSTEMD} won't delegate")),
                "{refused}"
            );
        }
        // What falsify keeps of a line of capped's: its first 300 characters.
        for why in [
            "+memory, 10000 tries: echo: write error: Device or resource busy",
            "mkdir runner: mkdir: cannot create directory '<scope>/runner': Permission denied",
        ] {
            let named = judged(&ProbeReading {
                delegated: Some(format!("no: {why}")),
                ..good()
            })
            .unwrap_err();
            let uncovered =
                crate::cover::cover(true, Mode::Watched, Some(&named), || None, || None)
                    .unwrap_err();
            let line = format!("capped: {uncovered}.");
            let kept: String = line.chars().take(300).collect();
            assert!(
                kept.contains(&format!(
                    "won't delegate a run's scope with its memory controller: its probe refused \
                     at {why}, so"
                )),
                "{kept}"
            );
        }
    }

    #[test]
    fn takes_a_scope_whose_probe_split_it_only_after_retrying() {
        assert_eq!(
            judged(&ProbeReading {
                delegated: Some("yes after 63 tries".to_owned()),
                ..good()
            }),
            Ok(())
        );
    }

    #[test]
    fn refuses_a_systemd_that_cant_run_a_command_as_given_or_none() {
        let old = judge_probe(CAP, SLICE_MEMORY, Some(MIN_SYSTEMD - 1), &good());
        assert!(
            old.as_ref()
                .is_err_and(|w| w.contains(&format!("older than {MIN_SYSTEMD}"))),
            "{old:?}"
        );
        let unread = judge_probe(CAP, SLICE_MEMORY, None, &good());
        assert_eq!(
            unread,
            Err("systemd-run printed no version it can read".to_owned())
        );
    }

    const SAID: &str = "Failed to start transient scope unit: Connection reset by peer";

    /// What a probe says when the step `failing` names fails, its helper saying `SAID` on stderr
    /// as it does, and every other step answers as a manager that caps does, its probe scope
    /// printing `printed`.
    fn probed(failing: Option<&str>, printed: &str) -> Verdict {
        let ask = |command: &str, args: &[String], limit| {
            let step = match (command, args.first().map(String::as_str)) {
                ("systemd-run", Some("--version")) => "version",
                ("systemctl", _) => "set",
                _ => "scope",
            };
            if failing == Some(step) {
                let fails = format!("echo '{SAID}' >&2; exit 1");
                return answer("/bin/sh", &["-c".to_owned(), fails], limit);
            }
            Ok(Ok(match step {
                "version" => format!("systemd {MIN_SYSTEMD} (+PAM)\n"),
                "set" => String::new(),
                _ => printed.to_owned(),
            }))
        };
        probe_with(CAP, SLICE_MEMORY, ask).unwrap()
    }

    #[test]
    fn names_the_probe_step_that_failed_and_what_its_helper_said() {
        let caps = format!(
            "memory={}\nswap=0\nslice={SLICE_MEMORY}\nsliceSwap=0\ndelegated=yes\n",
            CAP.memory
        );
        let failed = format!("/bin/sh failed: exit status: 1: {SAID}");
        assert_eq!(
            [
                probed(None, &caps),
                probed(Some("version"), &caps),
                probed(Some("set"), &caps),
                probed(Some("scope"), &caps),
                probed(None, "Running as unit: x.scope\n"),
            ],
            [
                Ok(()),
                Err(format!("systemd-run can't say its version: {failed}")),
                Err(format!("systemctl couldn't set {SLICE}'s cap: {failed}")),
                Err(format!("a probe scope wouldn't start: {failed}")),
                Err("a probe scope printed no reading: \"Running as unit: x.scope\"".to_owned()),
            ]
        );
    }

    type Chosen = Result<(Mode, Option<String>), &'static str>;

    fn chosen(kind: RunKind, in_scope: bool, verdict: Option<Verdict>) -> Chosen {
        choose_mode(kind, || in_scope, || verdict.ok_or("probed"))
    }

    #[test]
    fn runs_inside_a_capped_scope_through_it_without_probing() {
        assert_eq!(
            chosen(RunKind::TestBinary, true, None),
            Ok((Mode::Through, None))
        );
        assert_eq!(chosen(RunKind::Run, true, None), Ok((Mode::Through, None)));
    }

    #[test]
    fn gives_a_scope_where_systemd_caps_and_a_watch_where_it_cant_saying_why() {
        let no = || Some(Err("systemd-run is missing".to_owned()));
        let why = Some("systemd-run is missing".to_owned());
        assert_eq!(
            chosen(RunKind::TestBinary, false, Some(Ok(()))),
            Ok((Mode::Scope, None))
        );
        assert_eq!(
            chosen(RunKind::TestBinary, false, no()),
            Ok((Mode::Owned, why.clone()))
        );
        assert_eq!(
            chosen(RunKind::Run, false, no()),
            Ok((Mode::Watched, why.clone()))
        );
        assert_eq!(
            chosen(RunKind::OwnScope, true, Some(Ok(()))),
            Ok((Mode::Scope, None))
        );
        assert_eq!(
            chosen(RunKind::OwnScope, true, no()),
            Ok((Mode::Watched, why.clone()))
        );
        // Outside a scope, as any run.
        assert_eq!(
            chosen(RunKind::OwnScope, false, no()),
            Ok((Mode::Watched, why))
        );
    }

    fn told(in_scope: bool, watchdog: Option<u32>, probe: Verdict) -> Option<String> {
        let probed = || Ok::<_, ()>(probe);
        enclosed(|| in_scope, || watchdog, probed).unwrap_or_default()
    }

    #[test]
    fn counts_a_capped_scope_or_a_watchdog_where_systemd_cant_cap_as_enclosed() {
        let cant = || Err("systemd-run is missing".to_owned());
        assert_eq!(told(true, None, Ok(())), None);
        assert_eq!(told(false, Some(42), cant()), None);
        assert_eq!(
            told(false, None, cant()).as_deref(),
            Some("it isn't inside a capped run")
        );
        assert_eq!(
            told(false, Some(42), Ok(())).as_deref(),
            Some("BZ_CAPPED names a watchdog, but systemd can cap a run here, so it doesn't count")
        );
    }

    #[test]
    fn neither_probes_nor_looks_for_a_watchdog_inside_a_scope() {
        let probe = || Err::<Verdict, _>("probed");
        assert_eq!(enclosed(|| true, || Some(42), probe), Ok(None));
        assert_eq!(
            enclosed(|| false, || None, probe),
            Ok(Some("it isn't inside a capped run".to_owned()))
        );
        assert_eq!(enclosed(|| false, || Some(42), probe), Err("probed"));
    }
}
