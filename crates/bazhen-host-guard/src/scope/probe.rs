//! The containment probe: whether this machine's user manager enforces a terminal's caps on a
//! scope, asked through `systemctl` and `systemd-run` under tokio.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::future::Future;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_cgroup::Leaves;
use tokio::process::Command;

use super::{
    CapsRefused, Containment, Enforced, MIN_SYSTEMD, ProbeReading, SIZE_MAX, Scoped,
    TERMINALS_SLICE, TerminalCaps, delegating_probe_script, delegation, mem_total,
    memory_max_refusal, parse_probe, percentage, scope_args, size_bytes, swap_max_refusal,
    systemd_version, terminal_properties, unique_unit,
};
use crate::group::{Ended, Ran, run_kept};

/// A probe scope's unit, named apart from a terminal's, so it is never taken for one.
const PROBE_UNIT_PREFIX: &str = "bazhen-probe-";
const STEP_TIMEOUT: Duration = Duration::from_secs(10);
const STDERR_MAX: usize = 2_000;
/// How far a cap the kernel shows may lie below the bytes asked: it rounds down to a page.
const PAGE_SLACK: u64 = 64 * 1024;
/// The shell a probe scope runs, by a path every POSIX system has. A scope's environment names no
/// `PATH`, so the shell finds the commands a delegating probe runs, `mkdir` and, once a write has
/// failed, `env`, by its own default path.
pub(super) const PROBE_SHELL: &str = "/bin/sh";

/// How a step of the probe ran: its exit code (`None` for a signal or a failure to start), its
/// stdout, and what it said went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

/// The OS calls `probe_containment` makes, replaced in its tests.
pub(crate) trait ProbeDeps {
    fn os(&self) -> &str;
    fn var(&self, name: &str) -> Option<OsString>;
    fn which(&self, command: &str) -> Option<PathBuf>;
    /// The machine's memory, which a percentage cap is taken of.
    fn total_memory(&self) -> Option<u64>;
    /// Twelve hex digits no earlier unit had.
    fn random(&self) -> String;
    fn run(
        &self,
        file: &Path,
        args: &[String],
        env: &[(&str, &OsStr)],
    ) -> impl Future<Output = Step> + Send;
}

/// A cap as the kernel shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// `max`: no cap.
    Max,
    Bytes(u64),
}

/// A cap as the kernel shows it, or `None` for no reading.
fn kernel_bytes(text: Option<&str>) -> Option<Shown> {
    let value = text?.trim();
    if value == "max" {
        return Some(Shown::Max);
    }
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value
        .parse()
        .ok()
        .filter(|b| *b <= SIZE_MAX)
        .map(Shown::Bytes)
}

/// Whether the kernel's reading is the cap asked: `max` for `infinity`; the bytes asked, rounded
/// down to a page; or a percentage of the machine's memory, within a percent of it, as systemd
/// takes its memory from what the kernel says it has.
fn enforces(asked: &str, got: Option<Shown>, total_memory: u64) -> bool {
    if asked == "infinity" {
        return got == Some(Shown::Max);
    }
    let Some(Shown::Bytes(got)) = got else {
        return false;
    };
    if let Some(percent) = percentage(asked) {
        let shown = u128::from(got) * 100;
        let wanted = u128::from(total_memory) * u128::from(percent);
        return shown.abs_diff(wanted) <= u128::from(total_memory);
    }
    size_bytes(asked).is_some_and(|bytes| got <= bytes && bytes - got < PAGE_SLACK)
}

fn shown(text: Option<&str>) -> &str {
    text.map_or("nothing", str::trim)
}

fn said(step: &Step) -> String {
    let stderr = step.stderr.trim();
    if stderr.is_empty() {
        return step
            .code
            .map_or_else(|| "no exit code".to_owned(), |c| format!("exit {c}"));
    }
    stderr.chars().take(STDERR_MAX).collect()
}

fn uncontained(why: impl Into<String>) -> Containment {
    Containment::Uncontained { why: why.into() }
}

/// Whether this machine can contain each terminal in a scope with `caps`: it sets the terminals'
/// slice to `caps.total`, then starts a scope as a terminal's would be and reads both caps back
/// from inside it.
///
/// # Errors
///
/// A cap systemd wouldn't take, before anything runs.
pub async fn probe_containment(caps: &TerminalCaps) -> Result<Containment, CapsRefused> {
    probe_with(caps, &Host).await
}

pub(crate) async fn probe_with(
    caps: &TerminalCaps,
    deps: &impl ProbeDeps,
) -> Result<Containment, CapsRefused> {
    let refusal = memory_max_refusal(&caps.terminal)
        .or_else(|| memory_max_refusal(&caps.total))
        .or_else(|| swap_max_refusal(&caps.swap));
    if let Some(why) = refusal {
        return Err(CapsRefused {
            caps: caps.clone(),
            why,
        });
    }
    Ok(probe_caps(caps, deps).await)
}

async fn probe_caps(caps: &TerminalCaps, deps: &impl ProbeDeps) -> Containment {
    if deps.os() != "linux" {
        return uncontained(format!("{} has no cgroups", deps.os()));
    }
    let Some(runtime_dir) = deps
        .var("XDG_RUNTIME_DIR")
        .filter(|dir| Path::new(dir).is_absolute())
    else {
        return uncontained("XDG_RUNTIME_DIR isn't set, so no systemd user manager can be reached");
    };
    let (Some(systemd_run), Some(systemctl)) = (deps.which("systemd-run"), deps.which("systemctl"))
    else {
        return uncontained("systemd-run or systemctl isn't on PATH");
    };
    let Some(total_memory) = deps.total_memory() else {
        return uncontained("/proc/meminfo names no MemTotal, so no percentage cap can be checked");
    };
    let env = [("XDG_RUNTIME_DIR", runtime_dir.as_os_str())];
    let version = deps
        .run(&systemd_run, &["--version".to_owned()], &env)
        .await;
    let Some(systemd) = systemd_version(&version.stdout) else {
        return uncontained(format!("systemd-run --version failed: {}", said(&version)));
    };
    let set_args = ["--user", "set-property", "--runtime", TERMINALS_SLICE]
        .map(str::to_owned)
        .into_iter()
        .chain([format!("MemoryMax={}", caps.total)])
        .collect::<Vec<_>>();
    let set = deps.run(&systemctl, &set_args, &env).await;
    if set.code != Some(0) {
        return uncontained(format!(
            "systemctl couldn't set {TERMINALS_SLICE}'s cap: {}",
            said(&set)
        ));
    }
    let oom_policy = systemd >= MIN_SYSTEMD;
    let pid = rustix::process::getpid().as_raw_pid();
    let unit = unique_unit(&format!("{PROBE_UNIT_PREFIX}{pid}"), &deps.random());
    let mut probe_args = scope_args(
        &unit,
        TERMINALS_SLICE,
        &terminal_properties(&caps.terminal, caps, oom_policy),
        systemd,
    );
    probe_args.extend([
        PROBE_SHELL.to_owned(),
        "-c".to_owned(),
        delegating_probe_script(Leaves::TERMINAL),
    ]);
    let probe = deps.run(&systemd_run, &probe_args, &env).await;
    let reading = (probe.code == Some(0))
        .then(|| parse_probe(&probe.stdout))
        .flatten();
    let Some(reading) = reading else {
        return uncontained(format!("a probe scope wouldn't start: {}", said(&probe)));
    };
    let enforced = match enforced(caps, &reading, systemd, total_memory) {
        Ok(enforced) => enforced,
        Err(why) => return uncontained(why),
    };
    if let Err(why) = delegation(&reading) {
        return uncontained(format!(
            "systemd {systemd} won't delegate a terminal's scope with its memory controller to \
             this user, so a holder can't keep its child's cap off itself{why}"
        ));
    }
    Containment::Scoped(Scoped {
        systemd,
        oom_policy,
        caps: caps.clone(),
        enforced,
        systemd_run,
        runtime_dir,
    })
}

/// Each cap as the kernel enforces it, from a probe's `reading`, or why the kernel doesn't
/// enforce one as asked.
fn enforced(
    caps: &TerminalCaps,
    reading: &ProbeReading,
    systemd: u32,
    total_memory: u64,
) -> Result<Enforced, String> {
    let mut enforced = Enforced {
        terminal: None,
        total: None,
        swap: None,
    };
    let slice_cap = format!("{TERMINALS_SLICE}'s memory.max");
    let read = [
        (
            &caps.terminal,
            "a scope's memory.max",
            &reading.memory,
            &mut enforced.terminal,
        ),
        (
            &caps.total,
            slice_cap.as_str(),
            &reading.slice,
            &mut enforced.total,
        ),
        (
            &caps.swap,
            "a scope's memory.swap.max",
            &reading.swap,
            &mut enforced.swap,
        ),
    ];
    for (asked, what, text, into) in read {
        let shown_as = kernel_bytes(text.as_deref());
        if !enforces(asked, shown_as, total_memory) {
            return Err(format!(
                "systemd {systemd} was asked for {asked}, but the kernel shows {what} as {}, so \
                 it doesn't enforce that cap here",
                shown(text.as_deref())
            ));
        }
        *into = match shown_as {
            Some(Shown::Bytes(bytes)) => Some(bytes),
            _ => None,
        };
    }
    Ok(enforced)
}

/// The first executable named `command` on `path`.
pub(super) fn which(command: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(command))
        .find(|file| {
            file.metadata().is_ok_and(|m| m.is_file())
                && rustix::fs::access(file, rustix::fs::Access::EXEC_OK).is_ok()
        })
}

/// A step as the probe reads it: what went wrong, where the command said nothing of it.
fn step_of(ran: Ran) -> Step {
    let code = match &ran.ended {
        Ended::Exited(status) => status.code(),
        _ => None,
    };
    let mut stderr = String::from_utf8_lossy(&ran.stderr).into_owned();
    if stderr.trim().is_empty() {
        stderr = match &ran.ended {
            Ended::Exited(status) if status.success() => String::new(),
            Ended::Exited(status) => status.to_string(),
            Ended::TimedOut => format!("it outlived {}s", STEP_TIMEOUT.as_secs()),
            Ended::Unstarted(e) => format!("it couldn't start: {e}"),
            Ended::Unwaited(e) => format!("it couldn't be waited for: {e}"),
        };
    }
    Step {
        code,
        stdout: ran.stdout,
        stderr,
    }
}

/// This machine.
pub(super) struct Host;

impl ProbeDeps for Host {
    fn os(&self) -> &str {
        std::env::consts::OS
    }

    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn which(&self, command: &str) -> Option<PathBuf> {
        which(command, std::env::var_os("PATH").as_deref())
    }

    fn total_memory(&self) -> Option<u64> {
        mem_total(&std::fs::read("/proc/meminfo").ok()?)
    }

    fn random(&self) -> String {
        let mut bytes = [0; 6];
        let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
        if read.is_err() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
        }
        bytes.iter().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
    }

    async fn run(&self, file: &Path, args: &[String], env: &[(&str, &OsStr)]) -> Step {
        let mut command = Command::new(file);
        command.args(args).env_clear().envs(env.iter().copied());
        match run_kept(command, STEP_TIMEOUT).await {
            Ok(ran) => step_of(ran),
            Err(e) => Step {
                code: None,
                stdout: Vec::new(),
                stderr: e.to_string(),
            },
        }
    }
}
