//! Transient systemd user scopes: the argv that starts a command in one, whether this machine's
//! user manager enforces a memory cap on one, and which scope a process runs in.
//!
//! `systemd-run --scope` asks the manager over D-Bus to make a scope of its own pid, then execs the
//! command, which keeps that pid. Nothing here signals but `run_bounded`'s kill of a step that
//! outlives its time: systemd moves the process, and only the kernel kills, inside the scope, past
//! its cap.

use std::ffi::OsString;
use std::path::PathBuf;

use bazhen_cgroup::{Leaves, cgroup_of};
use rustix::process::Pid;

#[cfg(feature = "holders")]
mod probe;

#[cfg(feature = "holders")]
pub use probe::probe_containment;
#[cfg(test)]
use probe::{Host, PROBE_SHELL, ProbeDeps, Step, probe_with, which};

/// The first systemd whose scopes take `OOMPolicy`; older ones refuse the property.
pub const MIN_SYSTEMD: u32 = 253;
/// The first systemd whose `systemd-run` takes `--expand-environment=no`. From 259 a scope's
/// command line has its `${…}` expanded unless it is given, and older ones refuse the option.
pub const EXPAND_ENVIRONMENT_SYSTEMD: u32 = 254;
/// Where every terminal's scope goes: a dash in a slice's name nests it under `bazhen.slice`.
pub const TERMINALS_SLICE: &str = "bazhen-terminals.slice";
/// The least a memory cap may be: below it a terminal's own shell and holder can't start.
pub const MIN_MEMORY_MAX: u64 = 64 * 1024 * 1024;
const TERMINAL_UNIT_PREFIX: &str = "bazhen-terminal-";
/// What a terminal's scope holds above its child's cap: the holder's own memory, in a cgroup of its
/// own beside its child's, as the holder makes them. Its engine drawing the largest screen,
/// 1000 by 1000, peaked at 143 MB resized from 80 by 24 when empty, 188 MB with 32 MiB of
/// history, and 291 MB after more resizes at about that size. It is a ceiling, not a reservation:
/// a holder takes only what it uses, and the terminals' slice still bounds them all together.
pub const HOLDER_ROOM: u64 = 512 * 1024 * 1024;
/// The largest size a cap may name, as the TypeScript daemon read the same config.
const SIZE_MAX: u64 = (1 << 53) - 1;

/// What a probe scope reads of its own caps and its slice's, one `name=value` line each, from
/// inside, because a user manager without the memory controller takes `MemoryMax` and enforces
/// nothing. A file it can't read writes no line, and a cgroup at the root has no slice. `$1` and
/// `$2`, the cgroup mount and the file naming the cgroup, are for its tests. It ends in `:`, so it
/// exits 0 and a script may go on from it.
pub const PROBE_SCRIPT: &str = r#"
mount=${1:-/sys/fs/cgroup}
cg=
while IFS= read -r line; do
  case $line in 0::/*) cg=${line#0::} ;; esac
done 2>/dev/null < "${2:-/proc/self/cgroup}"
[ -n "$cg" ] || exit 0
cg=${cg%/}
at() { [ -r "$1" ] && { IFS= read -r v && printf '%s=%s\n' "$2" "$v"; } < "$1"; } 2>/dev/null
at "$mount$cg/memory.max" memory
at "$mount$cg/memory.swap.max" swap
case $cg in /*)
  at "$mount${cg%/*}/memory.max" slice
  at "$mount${cg%/*}/memory.swap.max" sliceSwap ;;
esac
:
"#;

/// What a probe scope runs whose real scope splits in two, as a terminal's holder and a capped run
/// split theirs: `PROBE_SCRIPT`, then `leaves`, made the same way, and `delegated=yes` once they
/// are. A manager that won't delegate the memory controller refuses a step, and the probe prints
/// `delegated=no: <step>: <what was said>`, the scope's cgroup written `<scope>` so the words
/// after it survive a reader that clips the line.
///
/// The write of `+memory` is tried up to [`MEMORY_TRIES`] times, and a probe that needed more
/// than one says `delegated=yes after <n> tries`. The kernel refuses that write while the scope's
/// cgroup holds a task, and each `mkdir` is a child the shell starts in that cgroup, in the
/// command substitution that keeps what it said: `wait` returns before an exited child has left
/// its cgroup, so for a moment the cgroup still holds it, though `cgroup.procs` no longer lists
/// it. The fork can't be avoided: sh has no builtin `mkdir`, and the shell needs the cgroup it
/// makes to move into before the write. A real scope never races, as capped and the holder start
/// nothing before the same write.
///
/// The move and the writes run in the probe's own shell, as the move must move the shell. Only
/// once one has failed for good is it repeated through `env echo`, a child, to read why: sh's own
/// `echo` says `I/O error` for any failed write, and coreutils' names the kernel's error.
#[must_use]
pub fn delegating_probe_script(leaves: Leaves) -> String {
    let Leaves { own, child } = leaves;
    format!(
        r#"{PROBE_SCRIPT}case $cg in /?*)
  d=$mount$cg
  nl='
'
  no() {{
    said=${{2%%"$nl"*}}
    case $said in *"$d"*) said=${{said%%"$d"*}}'<scope>'${{said#*"$d"}} ;; esac
    printf 'delegated=no: %s: %s\n' "$1" "${{said:-(passed on repeat)}}"
  }}
  if ! said=$(mkdir "$d/{own}" 2>&1); then no 'mkdir {own}' "$said"
  elif ! {{ echo 0 > "$d/{own}/cgroup.procs"; }} 2>/dev/null; then
    no 'move into {own}' "$({{ env echo 0 > "$d/{own}/cgroup.procs"; }} 2>&1)"
  else
    tries=0 memory=
    while [ -z "$memory" ] && [ "$tries" -lt {MEMORY_TRIES} ]; do
      tries=$((tries + 1))
      {{ echo +memory > "$d/cgroup.subtree_control"; }} 2>/dev/null && memory=on
    done
    if [ -z "$memory" ]; then
      no "+memory, $tries tries" "$({{ env echo +memory > "$d/cgroup.subtree_control"; }} 2>&1)"
    elif ! said=$(mkdir "$d/{child}" 2>&1); then no 'mkdir {child}' "$said"
    elif ! {{ echo max > "$d/{child}/memory.max"; }} 2>/dev/null; then
      no 'uncap {child}' "$({{ env echo max > "$d/{child}/memory.max"; }} 2>&1)"
    elif [ "$tries" -gt 1 ]; then echo "delegated=yes after $tries tries"
    else echo delegated=yes
    fi
  fi ;;
esac
:
"#
    )
}

/// How many times a delegating probe writes `+memory` before it takes the kernel's refusal as the
/// manager's: the most a probe on CI's runner needed was 88.
pub const MEMORY_TRIES: u32 = 10_000;

/// Whether a probe's scope split, from its `delegated` line.
///
/// # Errors
///
/// When it didn't: what a refusal adds to say why, `: its probe refused at <step>: <what the
/// shell said>`, or nothing for a probe that named no step.
pub fn delegation(reading: &ProbeReading) -> Result<(), String> {
    match reading.delegated.as_deref() {
        Some("yes") => Ok(()),
        Some(yes) if yes.starts_with("yes after ") => Ok(()),
        Some(no) => Err(no
            .strip_prefix("no: ")
            .map_or_else(String::new, |why| format!(": its probe refused at {why}"))),
        None => Err(String::new()),
    }
}

/// The memory caps terminals get, as systemd's `MemoryMax=` and `MemorySwapMax=` take them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalCaps {
    /// Each terminal's scope's memory.
    pub terminal: String,
    /// All terminals' memory together: `TERMINALS_SLICE`.
    pub total: String,
    /// Each terminal's scope's swap.
    pub swap: String,
}

/// Each cap as the kernel enforces it: bytes, or `None` for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enforced {
    pub terminal: Option<u64>,
    pub total: Option<u64>,
    pub swap: Option<u64>,
}

/// New terminals start contained, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scoped {
    pub systemd: u32,
    /// Whether each scope takes `OOMPolicy=continue`; before 253 the kernel's kill is all.
    pub oom_policy: bool,
    pub caps: TerminalCaps,
    pub enforced: Enforced,
    /// The `systemd-run` every scope starts through, by absolute path.
    pub systemd_run: PathBuf,
    /// Where the user manager's bus is, which `systemd-run` needs and a holder's env lacks.
    pub runtime_dir: OsString,
}

/// Whether new terminals start contained, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Containment {
    Scoped(Scoped),
    Uncontained { why: String },
}

/// Caps no scope may be given, refused before anything runs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "refusing caps terminal {:?}, total {:?}, swap {:?}: {why}",
    caps.terminal,
    caps.total,
    caps.swap
)]
pub struct CapsRefused {
    pub caps: TerminalCaps,
    pub why: &'static str,
}

/// What starts a command in a scope: argv to put before it, the env it needs, and the caps the
/// command's child runs under, in bytes or `None` for none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeLaunch {
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub child_memory: Option<u64>,
    pub child_swap: Option<u64>,
}

/// What a probe read from inside a scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbeReading {
    pub memory: Option<String>,
    pub swap: Option<String>,
    pub slice: Option<String>,
    pub slice_swap: Option<String>,
    pub delegated: Option<String>,
}

/// The `systemd-run` arguments that start the command after them, as given, in a scope of
/// `systemd`'s user manager.
#[must_use]
pub fn scope_args(unit: &str, slice: &str, properties: &[String], systemd: u32) -> Vec<String> {
    let mut args = vec![
        "--user".to_owned(),
        "--scope".to_owned(),
        "--quiet".to_owned(),
    ];
    if systemd >= EXPAND_ENVIRONMENT_SYSTEMD {
        args.push("--expand-environment=no".to_owned());
    }
    args.extend([format!("--unit={unit}"), format!("--slice={slice}")]);
    for property in properties {
        args.extend(["-p".to_owned(), property.clone()]);
    }
    args.push("--".to_owned());
    args
}

/// The systemd a `systemd-run --version` names.
#[must_use]
pub fn systemd_version(stdout: &[u8]) -> Option<u32> {
    let rest = stdout.strip_prefix(b"systemd ")?;
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    std::str::from_utf8(rest.get(..digits)?).ok()?.parse().ok()
}

/// A probe's stdout as a reading, or `None` for anything but its lines. A name it doesn't know is
/// passed over.
#[must_use]
pub fn parse_probe(stdout: &[u8]) -> Option<ProbeReading> {
    let text = std::str::from_utf8(stdout).ok()?;
    let mut reading = ProbeReading::default();
    for line in text.lines() {
        let (name, value) = line.split_once('=')?;
        let field = match name {
            "memory" => &mut reading.memory,
            "swap" => &mut reading.swap,
            "slice" => &mut reading.slice,
            "sliceSwap" => &mut reading.slice_swap,
            "delegated" => &mut reading.delegated,
            _ => continue,
        };
        *field = Some(value.to_owned());
    }
    Some(reading)
}

/// The machine's memory a `/proc/meminfo` names, in bytes.
#[must_use]
pub fn mem_total(meminfo: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(meminfo).ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kib = line.trim().strip_suffix(" kB")?.trim_end();
    if kib.is_empty() || !kib.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    kib.parse::<u64>().ok()?.checked_mul(1024)
}

/// A size in bytes, as `<n>[K|M|G|T]` gives it.
fn size_bytes(text: &str) -> Option<u64> {
    let (digits, unit) = [
        ('K', 1 << 10),
        ('M', 1 << 20),
        ('G', 1 << 30),
        ('T', 1 << 40),
    ]
    .into_iter()
    .find_map(|(suffix, unit)| Some((text.strip_suffix(suffix)?, unit)))
    .unwrap_or((text, 1));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let bytes = digits.parse::<u64>().ok()?.checked_mul(unit)?;
    (bytes <= SIZE_MAX).then_some(bytes)
}

/// A whole percentage from 1 to 100, as `<n>%` gives it.
fn percentage(text: &str) -> Option<u64> {
    let digits = text.strip_suffix('%')?;
    if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|p| (1..=100).contains(p))
}

/// Why `value` can't cap a terminal's memory, or all terminals', or `None` when it can: bytes
/// with an optional K, M, G or T of at least 64M, a whole percentage of RAM from 1 to 100, or
/// `infinity`.
#[must_use]
pub fn memory_max_refusal(value: &str) -> Option<&'static str> {
    if value == "infinity" || percentage(value).is_some() {
        return None;
    }
    match size_bytes(value) {
        None => Some(
            "must be bytes with an optional K, M, G or T, a whole percentage from 1% to 100%, \
             or infinity",
        ),
        Some(bytes) if bytes < MIN_MEMORY_MAX => {
            Some("must be at least 64M, or a terminal can't start")
        }
        Some(_) => None,
    }
}

/// Why `value` can't cap a terminal's swap, or `None` when it can: bytes, 0 included, or
/// `infinity`.
#[must_use]
pub fn swap_max_refusal(value: &str) -> Option<&'static str> {
    (value != "infinity" && size_bytes(value).is_none())
        .then_some("must be bytes with an optional K, M, G or T, 0 for none, or infinity")
}

/// A unit name no earlier unit had, so a journal line or a scope still collected never matches.
fn unique_unit(prefix: &str, random: &str) -> String {
    format!("{prefix}-{random}.scope")
}

/// The properties of a terminal's scope, or a probe's, capped at `memory`. The holder takes the
/// scope over, as its two cgroups need, and caps its child's below `memory`.
fn terminal_properties(memory: &str, caps: &TerminalCaps, oom_policy: bool) -> Vec<String> {
    let mut properties = vec![
        format!("MemoryMax={memory}"),
        // Uncapped, a runaway at its memory cap would go on into swap and stall every terminal
        // before the kernel killed it.
        format!("MemorySwapMax={}", caps.swap),
        "Delegate=yes".to_owned(),
    ];
    if oom_policy {
        // Past its child's cap the kernel kills in the child's cgroup, and the default policy
        // would then stop the holder too.
        properties.push("OOMPolicy=continue".to_owned());
    }
    // A scope whose processes were killed fails, and would stay listed until reset.
    properties.push("CollectMode=inactive-or-failed".to_owned());
    properties
}

/// The launch that starts `terminal_id`'s holder in a scope of its own, under `scoped`, named with
/// `random`, which no earlier launch had.
#[must_use]
pub fn terminal_scope(scoped: &Scoped, terminal_id: &str, random: &str) -> ScopeLaunch {
    let unit = unique_unit(&format!("{TERMINAL_UNIT_PREFIX}{terminal_id}"), random);
    let memory = scoped.enforced.terminal.map_or_else(
        || "infinity".to_owned(),
        |cap| (cap + HOLDER_ROOM).to_string(),
    );
    let properties = terminal_properties(&memory, &scoped.caps, scoped.oom_policy);
    let mut argv = vec![scoped.systemd_run.clone().into_os_string()];
    argv.extend(
        scope_args(&unit, TERMINALS_SLICE, &properties, scoped.systemd)
            .into_iter()
            .map(OsString::from),
    );
    ScopeLaunch {
        argv,
        env: vec![("XDG_RUNTIME_DIR".into(), scoped.runtime_dir.clone())],
        child_memory: scoped.enforced.terminal,
        child_swap: scoped.enforced.swap,
    }
}

/// Whether a cgroup path is a terminal's scope in the terminals' slice, or one of the two cgroups
/// its holder makes in it, as `/proc/<pid>/cgroup` names it.
#[must_use]
pub fn is_terminal_scope(cgroup: &str) -> bool {
    let scope = Leaves::TERMINAL.scope_of(cgroup);
    let mut parts = scope.rsplit('/');
    let (Some(unit), Some(slice), Some(parent)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let named = unit
        .strip_prefix(TERMINAL_UNIT_PREFIX)
        .and_then(|rest| rest.strip_suffix(".scope"))
        .is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
    named && slice == TERMINALS_SLICE && parent == "bazhen.slice"
}

/// Whether `pid` runs in a terminal's scope: `None` where that can't be read, as for a process
/// that has gone or an OS without cgroups.
#[must_use]
pub fn in_terminal_scope(pid: Pid) -> Option<bool> {
    in_terminal_scope_by(pid, |path| std::fs::read(path).ok())
}

fn in_terminal_scope_by(pid: Pid, read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<bool> {
    let text = read(&format!("/proc/{}/cgroup", pid.as_raw_pid()))?;
    cgroup_of(&text).map(is_terminal_scope)
}

/// Whether a process whose `/proc/<pid>/cgroup` reads `text` runs under the systemd manager of the
/// user `uid`, so that it ends when that manager does, as it can once the user has logged out.
#[must_use]
pub fn under_user_manager(text: &[u8], uid: u32) -> bool {
    let manager = format!("user@{uid}.service");
    cgroup_of(text).is_some_and(|path| path.split('/').any(|part| part == manager))
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::future::Future;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use rustix::process::Pid;

    use super::{
        CapsRefused, Containment, Enforced, HOLDER_ROOM, Leaves, MEMORY_TRIES, PROBE_SCRIPT,
        ProbeDeps, ProbeReading, Scoped, Step, TERMINALS_SLICE, TerminalCaps,
        delegating_probe_script, delegation, in_terminal_scope_by, is_terminal_scope, mem_total,
        memory_max_refusal, parse_probe, probe_with, scope_args, swap_max_refusal, systemd_version,
        terminal_scope, under_user_manager,
    };

    const GIB: u64 = 1 << 30;
    /// The fake machine's memory, which a percentage cap is taken of.
    const MACHINE: u64 = 64 * GIB;
    const RUN: &str = "/usr/bin/systemd-run";
    const CTL: &str = "/usr/bin/systemctl";
    const XDG: &str = "/run/user/1000";

    fn caps() -> TerminalCaps {
        TerminalCaps {
            terminal: "50%".into(),
            total: "80%".into(),
            swap: "0".into(),
        }
    }

    fn reads(lines: &str) -> Step {
        ok(lines)
    }

    fn ok(stdout: &str) -> Step {
        Step {
            code: Some(0),
            stdout: stdout.as_bytes().to_vec(),
            stderr: String::new(),
        }
    }

    fn failed(stderr: &str) -> Step {
        Step {
            code: Some(1),
            stdout: Vec::new(),
            stderr: stderr.into(),
        }
    }

    /// What a probe scope reads under `caps()` on the fake machine.
    fn good_reading() -> String {
        format!(
            "memory={}\nslice={}\nswap=0\ndelegated=yes\n",
            32 * GIB,
            MACHINE * 8 / 10
        )
    }

    fn scoped(oom_policy: bool) -> Scoped {
        Scoped {
            systemd: if oom_policy { 255 } else { 252 },
            oom_policy,
            caps: caps(),
            enforced: Enforced {
                terminal: Some(32 * GIB),
                total: Some(51 * GIB),
                swap: Some(0),
            },
            systemd_run: RUN.into(),
            runtime_dir: XDG.into(),
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Call {
        file: PathBuf,
        args: Vec<String>,
        env: Vec<(String, OsString)>,
    }

    /// A user manager that answers as its fields say, and records what it was asked.
    struct Fake {
        os: &'static str,
        env: Vec<(&'static str, &'static str)>,
        on_path: Vec<&'static str>,
        total_memory: Option<u64>,
        version: String,
        set: Step,
        probe: Step,
        calls: Mutex<Vec<Call>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                os: "linux",
                env: vec![
                    ("XDG_RUNTIME_DIR", XDG),
                    ("PATH", "/usr/bin"),
                    ("HOME", "/home/u"),
                ],
                on_path: vec!["systemd-run", "systemctl"],
                total_memory: Some(MACHINE),
                version: "systemd 255 (255.4)\n+PAM".into(),
                set: ok(""),
                probe: reads(&good_reading()),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }

        fn probe_args(&self) -> Vec<String> {
            self.calls()
                .into_iter()
                .find(|c| {
                    c.args
                        .iter()
                        .any(|a| *a == delegating_probe_script(Leaves::TERMINAL))
                })
                .expect("no probe scope was started")
                .args
        }
    }

    impl ProbeDeps for Fake {
        fn os(&self) -> &str {
            self.os
        }

        fn var(&self, name: &str) -> Option<OsString> {
            self.env
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.into())
        }

        fn which(&self, command: &str) -> Option<PathBuf> {
            self.on_path
                .contains(&command)
                .then(|| Path::new("/usr/bin").join(command))
        }

        fn total_memory(&self) -> Option<u64> {
            self.total_memory
        }

        fn random(&self) -> String {
            "0123456789ab".into()
        }

        fn run(
            &self,
            file: &Path,
            args: &[String],
            env: &[(&str, &OsStr)],
        ) -> impl Future<Output = Step> + Send {
            self.calls.lock().unwrap().push(Call {
                file: file.into(),
                args: args.to_vec(),
                env: env
                    .iter()
                    .map(|(n, v)| ((*n).into(), (*v).into()))
                    .collect(),
            });
            let step = if args.first().is_some_and(|a| a == "--version") {
                ok(&self.version)
            } else if file == Path::new(CTL) {
                self.set.clone()
            } else {
                self.probe.clone()
            };
            std::future::ready(step)
        }
    }

    fn probe(caps: &TerminalCaps, fake: &Fake) -> Result<Containment, CapsRefused> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(probe_with(caps, fake))
    }

    fn values_after(args: &[impl AsRef<OsStr>], flag: &str) -> Vec<String> {
        args.windows(2)
            .filter(|w| w[0].as_ref() == flag)
            .map(|w| w[1].as_ref().to_string_lossy().into_owned())
            .collect()
    }

    fn why(got: Result<Containment, CapsRefused>) -> String {
        match got {
            Ok(Containment::Uncontained { why }) => why,
            other => panic!("{other:?}"),
        }
    }

    /// Whether `args` tell systemd-run to pass the command after their `--` on as it is.
    fn expands_nothing(args: &[impl AsRef<OsStr>]) -> bool {
        let at = |want: &str| args.iter().position(|a| a.as_ref() == want);
        matches!(
            (at("--expand-environment=no"), at("--")),
            (Some(flag), Some(dashes)) if flag < dashes
        )
    }

    /// Whether `args` name `--expand-environment` at all, which systemd before 254 refuses.
    fn names_expansion(args: &[impl AsRef<OsStr>]) -> bool {
        args.iter().any(|a| {
            a.as_ref()
                .to_string_lossy()
                .starts_with("--expand-environment")
        })
    }

    #[test]
    fn puts_each_property_behind_its_own_p_and_ends_at_the_commands_dashes() {
        assert_eq!(
            scope_args("u.scope", "s.slice", &["A=1".into(), "B=2".into()], 254),
            [
                "--user",
                "--scope",
                "--quiet",
                "--expand-environment=no",
                "--unit=u.scope",
                "--slice=s.slice",
                "-p",
                "A=1",
                "-p",
                "B=2",
                "--"
            ]
        );
    }

    #[test]
    fn contains_them_when_the_kernel_shows_every_cap_asked_from_inside_a_probe_scope() {
        assert_eq!(
            probe(&caps(), &Fake::new()),
            Ok(Containment::Scoped(Scoped {
                systemd: 255,
                oom_policy: true,
                caps: caps(),
                enforced: Enforced {
                    terminal: Some(32 * GIB),
                    total: Some(MACHINE * 8 / 10),
                    swap: Some(0),
                },
                systemd_run: RUN.into(),
                runtime_dir: XDG.into(),
            }))
        );
    }

    #[test]
    fn sets_the_terminals_slice_to_the_total_cap_before_the_probe() {
        let fake = Fake::new();
        probe(&caps(), &fake).unwrap();
        let calls = fake.calls();
        let set = calls.iter().position(|c| c.file == Path::new(CTL)).unwrap();
        assert_eq!(
            calls[set].args,
            [
                "--user",
                "set-property",
                "--runtime",
                TERMINALS_SLICE,
                "MemoryMax=80%"
            ]
        );
        let probed = calls
            .iter()
            .position(|c| {
                c.args
                    .iter()
                    .any(|a| *a == delegating_probe_script(Leaves::TERMINAL))
            })
            .unwrap();
        assert!(set < probed);
    }

    #[test]
    fn probes_with_a_terminals_own_properties_in_the_terminals_slice_through_a_shell() {
        let fake = Fake::new();
        probe(&caps(), &fake).unwrap();
        let args = fake.probe_args();
        assert_eq!(
            values_after(&args, "-p"),
            [
                "MemoryMax=50%",
                "MemorySwapMax=0",
                "Delegate=yes",
                "OOMPolicy=continue",
                "CollectMode=inactive-or-failed"
            ]
        );
        assert!(args.contains(&format!("--slice={TERMINALS_SLICE}")));
        let pid = rustix::process::getpid().as_raw_pid();
        assert!(args.contains(&format!("--unit=bazhen-probe-{pid}-0123456789ab.scope")));
        assert_eq!(
            args[args.len() - 4..],
            [
                "--",
                "/bin/sh",
                "-c",
                &delegating_probe_script(Leaves::TERMINAL)
            ]
        );
    }

    #[test]
    fn reaches_systemd_with_the_buss_directory_alone_as_a_holders_launch_will() {
        let fake = Fake::new();
        probe(&caps(), &fake).unwrap();
        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        for call in calls {
            assert_eq!(call.env, [("XDG_RUNTIME_DIR".into(), XDG.into())]);
        }
    }

    #[test]
    fn contains_terminals_where_the_probe_split_its_scope_only_after_retrying() {
        let fake = Fake {
            probe: reads(&good_reading().replacen(
                "delegated=yes",
                "delegated=yes after 7 tries",
                1,
            )),
            ..Fake::new()
        };
        assert!(matches!(probe(&caps(), &fake), Ok(Containment::Scoped(_))));
    }

    #[test]
    fn leaves_oom_policy_out_before_systemd_253_which_would_refuse_it() {
        let fake = Fake {
            version: "systemd 252 (252.1)".into(),
            ..Fake::new()
        };
        let Ok(Containment::Scoped(got)) = probe(&caps(), &fake) else {
            panic!("not scoped")
        };
        assert_eq!((got.systemd, got.oom_policy), (252, false));
        assert!(!fake.probe_args().iter().any(|a| a.starts_with("OOMPolicy")));
    }

    #[test]
    fn has_systemd_pass_a_commands_dollar_signs_on_from_254_which_first_takes_the_flag() {
        for (systemd, as_given) in [(253, false), (254, true), (259, true)] {
            let args = scope_args("u.scope", "s.slice", &[], systemd);
            assert_eq!(
                expands_nothing(&args),
                as_given,
                "systemd {systemd}: {args:?}"
            );
            assert_eq!(
                names_expansion(&args),
                as_given,
                "systemd {systemd}: {args:?}"
            );
        }
    }

    #[test]
    fn runs_the_probes_script_as_written_where_systemd_would_expand_it() {
        for (systemd, as_given) in [(253, false), (254, true), (259, true)] {
            let fake = Fake {
                version: format!("systemd {systemd} ({systemd}.1)"),
                ..Fake::new()
            };
            probe(&caps(), &fake).unwrap();
            let args = fake.probe_args();
            assert_eq!(
                expands_nothing(&args),
                as_given,
                "systemd {systemd}: {args:?}"
            );
            assert_eq!(
                names_expansion(&args),
                as_given,
                "systemd {systemd}: {args:?}"
            );
        }
    }

    #[test]
    fn takes_infinity_as_no_cap_which_the_kernel_shows_as_max() {
        let fake = Fake {
            probe: reads("memory=max\nslice=max\nswap=max\ndelegated=yes\n"),
            ..Fake::new()
        };
        let none = TerminalCaps {
            terminal: "infinity".into(),
            total: "infinity".into(),
            swap: "infinity".into(),
        };
        let Ok(Containment::Scoped(got)) = probe(&none, &fake) else {
            panic!("not scoped")
        };
        assert_eq!(
            got.enforced,
            Enforced {
                terminal: None,
                total: None,
                swap: None
            }
        );
    }

    #[test]
    fn takes_a_size_the_kernel_rounds_down_to_its_page() {
        let shown = 300_000_000 - 3_456;
        let fake = Fake {
            probe: reads(&format!(
                "memory={shown}\nslice={}\nswap=0\ndelegated=yes\n",
                MACHINE * 8 / 10
            )),
            ..Fake::new()
        };
        let asked = TerminalCaps {
            terminal: "300000000".into(),
            ..caps()
        };
        let Ok(Containment::Scoped(got)) = probe(&asked, &fake) else {
            panic!("not scoped")
        };
        assert_eq!(got.enforced.terminal, Some(shown));
    }

    #[test]
    fn leaves_them_uncontained_where_no_user_manager_can_be_asked_and_says_why() {
        let cases: [(&str, Fake, &str); 8] = [
            (
                "macOS",
                Fake {
                    os: "macos",
                    ..Fake::new()
                },
                "macos has no cgroups",
            ),
            (
                "no XDG_RUNTIME_DIR",
                Fake {
                    env: vec![("PATH", "/usr/bin")],
                    ..Fake::new()
                },
                "XDG_RUNTIME_DIR isn't set",
            ),
            (
                "a relative XDG_RUNTIME_DIR",
                Fake {
                    env: vec![("XDG_RUNTIME_DIR", "run/user/1000")],
                    ..Fake::new()
                },
                "XDG_RUNTIME_DIR isn't set",
            ),
            (
                "no systemd-run",
                Fake {
                    on_path: vec!["systemctl"],
                    ..Fake::new()
                },
                "systemd-run or systemctl isn't on PATH",
            ),
            (
                "no machine memory",
                Fake {
                    total_memory: None,
                    ..Fake::new()
                },
                "names no MemTotal",
            ),
            (
                "no version",
                Fake {
                    version: String::new(),
                    ..Fake::new()
                },
                "systemd-run --version failed",
            ),
            (
                "an unset slice",
                Fake {
                    set: failed("Failed to connect to bus: No medium found"),
                    ..Fake::new()
                },
                "couldn't set bazhen-terminals.slice's cap: Failed to connect to bus",
            ),
            (
                "a probe that won't start",
                Fake {
                    probe: failed("Unit already exists"),
                    ..Fake::new()
                },
                "a probe scope wouldn't start: Unit already exists",
            ),
        ];
        for (name, fake, expected) in cases {
            let got = why(probe(&caps(), &fake));
            assert!(got.contains(expected), "{name}: {got}");
        }
    }

    #[test]
    fn leaves_them_uncontained_where_the_kernel_shows_another_cap_and_says_why() {
        let good = good_reading();
        let cases: [(&str, Fake, &str); 6] = [
            (
                "no cap the manager took",
                Fake {
                    probe: reads(&good.replacen(&format!("memory={}", 32 * GIB), "memory=max", 1)),
                    ..Fake::new()
                },
                "was asked for 50%, but the kernel shows a scope's memory.max as max",
            ),
            (
                "another cap",
                Fake {
                    probe: reads(&good.replacen(
                        &format!("slice={}", MACHINE * 8 / 10),
                        &format!("slice={}", 8 * GIB),
                        1,
                    )),
                    ..Fake::new()
                },
                "was asked for 80%, but the kernel shows bazhen-terminals.slice's memory.max as 8589934592",
            ),
            (
                "uncapped swap",
                Fake {
                    probe: reads(&good.replacen("swap=0", "swap=max", 1)),
                    ..Fake::new()
                },
                "was asked for 0, but the kernel shows a scope's memory.swap.max as max",
            ),
            (
                "no memory controller",
                Fake {
                    probe: reads(""),
                    ..Fake::new()
                },
                "the kernel shows a scope's memory.max as nothing",
            ),
            (
                "no delegation",
                Fake {
                    probe: reads(&good.replacen("delegated=yes\n", "", 1)),
                    ..Fake::new()
                },
                "won't delegate a terminal's scope with its memory controller",
            ),
            (
                "a refused step",
                Fake {
                    probe: reads(&good.replacen(
                        "delegated=yes",
                        "delegated=no: +memory, 10000 tries: sh: 9: echo: I/O error",
                        1,
                    )),
                    ..Fake::new()
                },
                "keep its child's cap off itself: its probe refused at +memory, 10000 tries: \
                 sh: 9: echo: I/O error",
            ),
        ];
        for (name, fake, expected) in cases {
            let got = why(probe(&caps(), &fake));
            assert!(got.contains(expected), "{name}: {got}");
        }
    }

    #[test]
    fn leaves_them_uncontained_when_the_kernel_shows_bytes_above_or_a_page_below_the_cap() {
        for shown in [512 << 20, (256 << 20) - (64 << 10)] {
            let fake = Fake {
                probe: reads(&format!(
                    "memory={shown}\nslice={}\nswap=0\ndelegated=yes\n",
                    MACHINE * 8 / 10
                )),
                ..Fake::new()
            };
            let asked = TerminalCaps {
                terminal: "256M".into(),
                ..caps()
            };
            assert!(
                why(probe(&asked, &fake)).contains("asked for 256M"),
                "{shown}"
            );
        }
    }

    #[test]
    fn refuses_a_cap_systemd_wouldnt_take_before_running_anything() {
        let fake = Fake::new();
        let asked = TerminalCaps {
            terminal: "0".into(),
            ..caps()
        };
        assert_eq!(
            probe(&asked, &fake),
            Err(CapsRefused {
                caps: asked.clone(),
                why: "must be at least 64M, or a terminal can't start",
            })
        );
        assert_eq!(fake.calls(), []);
    }

    #[test]
    fn takes_the_memory_caps_a_terminal_may_be_given() {
        for size in [
            "64M", "8G", "1T", "67108864", "1%", "50%", "100%", "infinity",
        ] {
            assert_eq!(memory_max_refusal(size), None, "{size}");
        }
    }

    #[test]
    fn refuses_any_other_memory_cap_saying_why() {
        for (size, why) in [
            ("0", "at least 64M"),
            ("1K", "at least 64M"),
            ("63M", "at least 64M"),
            ("0%", "a whole percentage"),
            ("101%", "a whole percentage"),
            ("12.345%", "a whole percentage"),
            ("12.5%", "a whole percentage"),
            ("8GB", "a whole percentage"),
            ("8g", "a whole percentage"),
            ("-1", "a whole percentage"),
            ("", "a whole percentage"),
            ("max", "a whole percentage"),
            ("9007199254740992", "a whole percentage"),
            ("+64M", "a whole percentage"),
        ] {
            assert!(
                memory_max_refusal(size).is_some_and(|r| r.contains(why)),
                "{size:?}"
            );
        }
    }

    #[test]
    fn takes_bytes_or_infinity_for_swap_and_refuses_anything_else() {
        for size in ["0", "512M", "4G", "infinity"] {
            assert_eq!(swap_max_refusal(size), None, "{size}");
        }
        for size in ["10%", "4GB", "-1", "", "none"] {
            assert!(
                swap_max_refusal(size).is_some_and(|r| r.contains("0 for none")),
                "{size:?}"
            );
        }
    }

    #[test]
    fn names_a_scope_of_the_terminals_own_unique_to_this_launch_in_the_terminals_slice() {
        let launch = terminal_scope(&scoped(true), "term_abc", "0123456789ab");
        assert_eq!(launch.argv[0], RUN);
        assert!(
            launch
                .argv
                .contains(&"--unit=bazhen-terminal-term_abc-0123456789ab.scope".into())
        );
        assert!(
            launch
                .argv
                .contains(&format!("--slice={TERMINALS_SLICE}").into())
        );
        assert_eq!(launch.argv.last().unwrap(), "--");
    }

    #[test]
    fn caps_a_terminals_scope_above_its_child_by_the_holders_room_and_hands_it_to_the_holder() {
        assert_eq!(
            values_after(&terminal_scope(&scoped(true), "t", "0").argv, "-p"),
            [
                format!("MemoryMax={}", 32 * GIB + HOLDER_ROOM).as_str(),
                "MemorySwapMax=0",
                "Delegate=yes",
                "OOMPolicy=continue",
                "CollectMode=inactive-or-failed"
            ]
        );
        assert_eq!(
            values_after(&terminal_scope(&scoped(false), "t", "0").argv, "-p"),
            [
                format!("MemoryMax={}", 32 * GIB + HOLDER_ROOM).as_str(),
                "MemorySwapMax=0",
                "Delegate=yes",
                "CollectMode=inactive-or-failed"
            ]
        );
    }

    #[test]
    fn starts_a_terminals_command_as_given_where_systemd_would_expand_it() {
        for (systemd, as_given) in [(253, false), (254, true), (259, true)] {
            let scoped = Scoped {
                systemd,
                ..scoped(true)
            };
            let argv = terminal_scope(&scoped, "t", "0").argv;
            assert_eq!(
                expands_nothing(&argv),
                as_given,
                "systemd {systemd}: {argv:?}"
            );
            assert_eq!(
                names_expansion(&argv),
                as_given,
                "systemd {systemd}: {argv:?}"
            );
        }
    }

    #[test]
    fn launches_a_terminals_scope_with_the_buss_directory_alone() {
        assert_eq!(
            terminal_scope(&scoped(true), "t", "0").env,
            [("XDG_RUNTIME_DIR".into(), XDG.into())]
        );
    }

    #[test]
    fn leaves_an_uncapped_terminals_scope_uncapped() {
        let mut uncapped = scoped(true);
        uncapped.enforced.terminal = None;
        let argv = terminal_scope(&uncapped, "t", "0").argv;
        assert_eq!(values_after(&argv, "-p")[0], "MemoryMax=infinity");
    }

    #[test]
    fn caps_a_terminals_child_as_the_kernel_enforces_its_caps() {
        let mut uncapped = scoped(true);
        uncapped.enforced.terminal = None;
        let caps = |scoped: &Scoped| {
            let launch = terminal_scope(scoped, "t", "0");
            (launch.child_memory, launch.child_swap)
        };
        assert_eq!(
            [caps(&scoped(true)), caps(&uncapped)],
            [(Some(32 * GIB), Some(0)), (None, Some(0))]
        );
    }

    #[test]
    fn knows_a_terminals_scope_by_its_unit_slice_and_parent() {
        let base = "/user.slice/user-1000.slice/user@1000.service";
        for (cgroup, contained) in [
            (
                format!("{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope"),
                true,
            ),
            (
                format!("{base}/bazhen.slice/bazhen-tests.slice/bazhen-terminal-term_a-0f.scope"),
                false,
            ),
            (
                format!("{base}/app.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope"),
                false,
            ),
            (
                format!("{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-capped-1-0f.scope"),
                false,
            ),
            (
                format!("{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-.scope"),
                false,
            ),
            (
                format!("{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-a.b.scope"),
                false,
            ),
            (
                format!("{base}/app.slice/app-cosmic-term-20805.scope"),
                false,
            ),
            (format!("{TERMINALS_SLICE}/bazhen-terminal-a.scope"), false),
            (
                format!(
                    "{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope/holder"
                ),
                true,
            ),
            (
                format!(
                    "{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope/terminal"
                ),
                true,
            ),
            (
                format!(
                    "{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope/other"
                ),
                false,
            ),
            (
                format!(
                    "{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope/holder/terminal"
                ),
                false,
            ),
            (
                format!(
                    "{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scopeholder"
                ),
                false,
            ),
        ] {
            assert_eq!(is_terminal_scope(&cgroup), contained, "{cgroup}");
        }
    }

    #[test]
    fn reads_a_processs_cgroup_from_proc_and_says_nothing_of_one_it_cant_read() {
        let base = "/user.slice/user-1000.slice/user@1000.service";
        let cgroup =
            format!("0::{base}/bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope\n");
        let read = |path: &str| (path == "/proc/42/cgroup").then(|| cgroup.clone().into_bytes());
        let pid = |raw| Pid::from_raw(raw).unwrap();
        assert_eq!(in_terminal_scope_by(pid(42), read), Some(true));
        assert_eq!(in_terminal_scope_by(pid(43), read), None);
    }

    #[test]
    fn tells_what_runs_under_the_users_own_manager_from_a_login_session_and_look_alikes() {
        let user = "/user.slice/user-1000.slice";
        let terminal =
            format!("bazhen.slice/{TERMINALS_SLICE}/bazhen-terminal-term_a-0f.scope/terminal");
        for (cgroup, under) in [
            (
                format!("0::{user}/user@1000.service/app.slice/app-gnome-bazhen-4242.scope\n"),
                true,
            ),
            (format!("0::{user}/user@1000.service/{terminal}\n"), true),
            (
                format!("1:name=systemd:/x\n0::{user}/user@1000.service/init.scope\n"),
                true,
            ),
            (format!("0::{user}/session-c98.scope\n"), false),
            (
                "0::/user.slice/user-1001.slice/user@1001.service/app.slice/a.scope\n".to_owned(),
                false,
            ),
            (
                format!("0::{user}/session-3.scope/not-user@1000.service\n"),
                false,
            ),
            (
                format!("0::{user}/session-3.scope/user@1000.service.d\n"),
                false,
            ),
            ("0::/system.slice/bazhen.service\n".to_owned(), false),
            ("0::/\n".to_owned(), false),
            (
                format!("1:name=systemd:{user}/user@1000.service/init.scope\n"),
                false,
            ),
            (String::new(), false),
        ] {
            assert_eq!(
                under_user_manager(cgroup.as_bytes(), 1000),
                under,
                "{cgroup:?}"
            );
        }
    }

    #[test]
    fn keeps_the_probe_fields_it_knows_and_passes_over_others() {
        assert_eq!(
            parse_probe(b"memory=1\nother=x\nslice=max\nsliceSwap=0\ndelegated=yes\n"),
            Some(ProbeReading {
                memory: Some("1".into()),
                swap: None,
                slice: Some("max".into()),
                slice_swap: Some("0".into()),
                delegated: Some("yes".into()),
            })
        );
        assert_eq!(parse_probe(b""), Some(ProbeReading::default()));
        for stdout in [&b"not a reading"[..], b"memory=1\njunk\n", b"\xff=1"] {
            assert_eq!(parse_probe(stdout), None, "{stdout:?}");
        }
    }

    /// A directory of the test's own, removed when the test ends, whether or not it passed.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("bz-host-guard-{name}-{}-{n}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // A directory left in the temp dir costs nothing a test would see.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs `script` by `/bin/sh` with no environment, as a scope would run it, against a cgroup
    /// mount of the test's own where every cap differs: a scope's, its slice's, at the root and a
    /// level below it, with caps missing, and with no cgroup named. Gives what it printed for each.
    fn probed(script: &str) -> Vec<(&'static str, String)> {
        let dir = TempDir::new("probe");
        for (file, text) in [
            ("mnt/memory.max", "1\n"),
            ("mnt/a.slice/memory.max", "2\n"),
            ("mnt/a.slice/memory.swap.max", "8\n"),
            ("mnt/a.slice/s.scope/memory.max", "3\n"),
            ("mnt/a.slice/s.scope/memory.swap.max", "4\n"),
            ("mnt/r.scope/memory.max", "5\n"),
            ("mnt/memory.swap.max", "6\n"),
            ("mnt/b.slice/t.scope/memory.max", "7\n"),
            ("no_slice_cap", "0::/b.slice/t.scope\n"),
            ("nested", "1:name=x:/elsewhere\n0::/a.slice/s.scope\n"),
            ("below_root", "0::/r.scope\n"),
            ("root", "0::/\n"),
            ("none", "1:name=x:/elsewhere\n"),
        ] {
            dir.write(file, text);
        }
        let mount = dir.0.join("mnt");
        [
            "nested",
            "below_root",
            "root",
            "no_slice_cap",
            "none",
            "missing",
        ]
        .into_iter()
        .map(|proc_file| {
            let out = std::process::Command::new(super::PROBE_SHELL)
                .arg("-c")
                .arg(script)
                .arg("probe")
                .arg(&mount)
                .arg(dir.0.join(proc_file))
                .env_clear()
                .output()
                .unwrap();
            assert_eq!(
                (out.status.code(), out.stderr.as_slice()),
                (Some(0), &b""[..]),
                "{proc_file}"
            );
            (proc_file, String::from_utf8(out.stdout).unwrap())
        })
        .collect()
    }

    #[test]
    fn reads_the_caps_of_the_cgroup_it_was_started_in_with_builtins_alone() {
        let read = [
            ("nested", "memory=3\nswap=4\nslice=2\nsliceSwap=8\n"),
            ("below_root", "memory=5\nslice=1\nsliceSwap=6\n"),
            ("root", "memory=1\nswap=6\n"),
            ("no_slice_cap", "memory=7\n"),
            ("none", ""),
            ("missing", ""),
        ];
        let read = read.map(|(file, text)| (file, text.to_owned()));
        assert_eq!(probed(PROBE_SCRIPT), read);
    }

    #[test]
    fn a_delegating_probe_makes_the_two_cgroups_it_is_given_in_its_own_and_says_so() {
        let delegated = |text: &str| format!("{text}delegated=yes\n");
        let capped = Leaves {
            own: "runner",
            child: "tests",
        };
        for leaves in [Leaves::TERMINAL, capped] {
            let script = delegating_probe_script(leaves);
            assert!(
                script.contains(&format!("/{}/cgroup.procs", leaves.own))
                    && script.contains(&format!("/{}/memory.max", leaves.child)),
                "{script}"
            );
            assert_eq!(
                probed(&script),
                [
                    (
                        "nested",
                        delegated("memory=3\nswap=4\nslice=2\nsliceSwap=8\n")
                    ),
                    ("below_root", delegated("memory=5\nslice=1\nsliceSwap=6\n")),
                    ("root", "memory=1\nswap=6\n".to_owned()),
                    ("no_slice_cap", delegated("memory=7\n")),
                    ("none", String::new()),
                    ("missing", String::new()),
                ],
                "{leaves:?}"
            );
        }
    }

    /// What a delegating probe prints in a scope where `blocked` stands where a step writes: a
    /// directory made in the scope before it runs, or with `full` a link to `/dev/full`, every
    /// write to which the kernel refuses with `ENOSPC`. A `blocked` in a leaf the probe makes,
    /// `<leaf>/<file>`, is linked by a stand-in `mkdir` as it makes the leaf.
    fn refused_by(blocked: &str, full: bool) -> String {
        let dir = TempDir::new("refused");
        dir.write("mnt/a.slice/s.scope/memory.max", "3\n");
        dir.write("cgroup", "0::/a.slice/s.scope\n");
        let mut probe = std::process::Command::new(super::PROBE_SHELL);
        probe.env_clear();
        if let Some((leaf, file)) = blocked.split_once('/') {
            dir.write(
                "bin/mkdir",
                &format!(
                    "#!/bin/sh\n/bin/mkdir \"$1\" && case $1 in */{leaf}) /bin/ln -s /dev/full \"$1/{file}\" ;; \
                     esac\n"
                ),
            );
            let stand_in = dir.0.join("bin/mkdir");
            std::fs::set_permissions(
                &stand_in,
                std::os::unix::fs::PermissionsExt::from_mode(0o755),
            )
            .unwrap();
            probe.env(
                "PATH",
                format!("{}:/usr/bin:/bin", dir.0.join("bin").display()),
            );
        } else {
            let at = dir.0.join("mnt/a.slice/s.scope").join(blocked);
            if full {
                std::os::unix::fs::symlink("/dev/full", at).unwrap();
            } else {
                std::fs::create_dir(at).unwrap();
            }
        }
        let out = probe
            .arg("-c")
            .arg(delegating_probe_script(Leaves {
                own: "runner",
                child: "tests",
            }))
            .arg("probe")
            .arg(dir.0.join("mnt"))
            .arg(dir.0.join("cgroup"))
            .output()
            .unwrap();
        assert_eq!(
            (out.status.code(), out.stderr.as_slice()),
            (Some(0), &b""[..]),
            "{blocked}"
        );
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn a_delegating_probe_names_the_step_that_refused_and_what_the_shell_said() {
        let refused = |blocked, full| {
            refused_by(blocked, full)
                .lines()
                .find_map(|line| line.strip_prefix("delegated=no: ").map(str::to_owned))
                .unwrap_or_else(|| panic!("{blocked}: no refusal"))
        };
        let own = refused("runner", false);
        assert!(
            own.starts_with("mkdir runner: ")
                && own.contains("<scope>/runner")
                && own.ends_with("File exists"),
            "{own}"
        );
        let memory = refused("cgroup.subtree_control", false);
        assert!(
            memory.starts_with(&format!("+memory, {MEMORY_TRIES} tries: "))
                && memory.ends_with("Is a directory"),
            "{memory}"
        );
        let child = refused("tests", false);
        assert!(
            child.starts_with("mkdir tests: ") && child.ends_with("File exists"),
            "{child}"
        );
    }

    /// `/dev/full` is Linux's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_delegating_probe_names_the_kernels_error_for_each_write_it_refused() {
        for (blocked, step) in [
            ("runner/cgroup.procs", "move into runner".to_owned()),
            (
                "cgroup.subtree_control",
                format!("+memory, {MEMORY_TRIES} tries"),
            ),
            ("tests/memory.max", "uncap tests".to_owned()),
        ] {
            let out = refused_by(blocked, true);
            let said = out
                .lines()
                .find_map(|line| line.strip_prefix("delegated=no: "))
                .unwrap_or_else(|| panic!("{blocked}: no refusal in {out}"));
            assert!(
                said.starts_with(&format!("{step}: ")) && said.ends_with("No space left on device"),
                "{blocked}: {said}"
            );
        }
    }

    #[test]
    fn a_probe_delegates_on_a_yes_however_many_tries_and_names_the_step_of_a_no() {
        let said = |delegated: Option<&str>| {
            delegation(&ProbeReading {
                delegated: delegated.map(str::to_owned),
                ..ProbeReading::default()
            })
        };
        assert_eq!(said(Some("yes")), Ok(()));
        assert_eq!(said(Some("yes after 63 tries")), Ok(()));
        assert_eq!(
            said(Some("no: +memory, 10000 tries: probe: 9: echo: I/O error")),
            Err(
                ": its probe refused at +memory, 10000 tries: probe: 9: echo: I/O error".to_owned()
            )
        );
        assert_eq!(said(Some("no")), Err(String::new()));
        assert_eq!(said(Some("yesterday")), Err(String::new()));
        assert_eq!(said(None), Err(String::new()));
    }

    /// Only an executable file in an absolute directory, as the scope's `systemd-run` is kept.
    #[test]
    fn finds_a_command_as_an_executable_file_in_an_absolute_directory_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new("which");
        for (file, mode) in [
            ("plain/cmd", 0o644),
            ("good/cmd", 0o755),
            ("later/cmd", 0o755),
        ] {
            dir.write(file, "");
            std::fs::set_permissions(dir.0.join(file), std::fs::Permissions::from_mode(mode))
                .unwrap();
        }
        std::fs::create_dir_all(dir.0.join("folder/cmd")).unwrap();
        let path =
            |dirs: &[&str]| std::env::join_paths(dirs.iter().map(|d| dir.0.join(d))).unwrap();
        let all = path(&["plain", "folder", "good", "later"]);
        assert_eq!(
            super::which("cmd", Some(&all)),
            Some(dir.0.join("good/cmd"))
        );
        assert_eq!(super::which("cmd", Some(&path(&["plain", "folder"]))), None);
        // The same directory, named from here: it resolves, but a scope's directory may differ.
        let up = std::env::current_dir().unwrap().components().count() - 1;
        let relative =
            "../".repeat(up) + dir.0.join("good").to_str().unwrap().trim_start_matches('/');
        assert!(Path::new(&relative).join("cmd").is_file(), "{relative}");
        assert_eq!(super::which("cmd", Some(OsStr::new(&relative))), None);
        assert_eq!(super::which("cmd", None), None);
    }

    /// What a step says, where the command said nothing of it, and with nothing of this process's
    /// environment but what it was given.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn runs_a_step_with_the_environment_it_was_given_alone() {
        bazhen_test_signal::require_sandbox().unwrap();
        let host = super::Host;
        let run = |program: &str, args: &[&str]| {
            let args = args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(host.run(
                    Path::new(program),
                    &args,
                    &[("XDG_RUNTIME_DIR", OsStr::new("/run/x"))],
                ))
        };
        assert_eq!(run("/usr/bin/env", &[]), ok("XDG_RUNTIME_DIR=/run/x\n"));
        let failed = run("/bin/sh", &["-c", "exit 4"]);
        assert_eq!(
            (failed.code, failed.stderr.as_str()),
            (Some(4), "exit status: 4")
        );
    }

    #[test]
    fn reads_the_systemd_version_and_the_machines_memory() {
        assert_eq!(systemd_version(b"systemd 255 (255.4)\n+PAM"), Some(255));
        for stdout in [
            &b""[..],
            b"systemd x",
            b"systemd 99999999999",
            b"libsystemd 255",
        ] {
            assert_eq!(systemd_version(stdout), None, "{stdout:?}");
        }
        assert_eq!(
            mem_total(b"MemFree: 1 kB\nMemTotal:       16318412 kB\n"),
            Some(16_318_412 * 1024)
        );
        for meminfo in [
            &b""[..],
            b"MemTotal: kB",
            b"MemTotal: 12 MB",
            b"MemTotal: -1 kB",
        ] {
            assert_eq!(mem_total(meminfo), None, "{meminfo:?}");
        }
    }
}
