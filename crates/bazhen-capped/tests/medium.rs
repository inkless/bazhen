//! capped's runs, with real allocators past small caps: the binary as cargo's test runner and as a
//! task's run, and the library's group runs. Each allocator stops itself at 1 GiB, so a cap that
//! fails to fire costs the run 1 GiB and a failed assertion, never the machine's memory.
//!
//! They run outside any capped run of their own (no `BZ_CAPPED` and no capped scope around them in
//! the sandbox), where systemd can't cap: a run is watched, and a test binary capped by its runner.
//! A scope's runs need a user systemd, which only CI's containment job has.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use bazhen_capped::{
    Around, CAPPED_ENV, Cap, KILLS_ENV, RUN_ENV, Status, Watch, capped_scope, cpu_limit,
    owned_argv, read_file, run_group,
};
use bazhen_rails::stops::REPEATED_STOP;
use rustix::process::{Pid, Signal};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const MIB: u64 = 1024 * 1024;
const CAP: Cap = Cap {
    memory: 128 * MIB,
    time: Duration::from_secs(30),
};
/// 16 MiB every 20 ms, up to 1 GiB: past the cap within a second, and slow enough that the
/// watchdog's sample sees it well before the 1 GiB it stops at.
const RUNAWAY: &str = "const a = []; setInterval(() => a.length < 64 ? a.push(Buffer.alloc(16 << 20, 1)) : process.exit(0), 20)";
/// A command that leaves one process running once it has gone.
const LEAVES_ONE: &str = "(exec sleep 30) &";
/// One whose child is still ending as it goes, well inside a run's settle.
const ENDS_SOON: &str = "(exec sleep 0.02) &";
const FAILS: &str = "capped: the run fails, though its command passed:";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("bz-capped-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A scratch folder left behind is only clutter in the sandbox's /tmp.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The capped binary, outside any run.
fn capped(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bazhen-capped"));
    command
        .args(args)
        .env_remove(CAPPED_ENV)
        .env_remove(RUN_ENV);
    command
}

/// The capped binary as cargo's runner starts it, with a 128 MiB cap.
fn as_runner(argv: &[&str], kills: Option<&Path>) -> Result<Output> {
    let mut command = capped(&["--test-binary", "--memory", "128M", "--"]);
    command.args(argv);
    if let Some(kills) = kills {
        command.env(KILLS_ENV, kills);
    }
    Ok(command.output()?)
}

/// The capped binary as a task's run, with a 1 GiB cap.
fn as_run(time: &str, script: &str) -> Result<(Option<i32>, String)> {
    let ran = capped(&["--memory", "1G", "--time", time, "--", "sh", "-c", script]).output()?;
    Ok((
        ran.status.code(),
        String::from_utf8_lossy(&ran.stderr).into_owned(),
    ))
}

fn signal_of(output: &Output) -> Option<i32> {
    signal_of_status(output.status)
}

fn signal_of_status(status: ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

fn pid_in(file: &Path) -> Option<Pid> {
    let text = std::fs::read_to_string(file).ok()?;
    Pid::from_raw(text.trim().parse().ok()?)
}

/// Whether `done` holds within `limit`, asked every 20 ms.
fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if done() {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn gone(pid: Pid) -> bool {
    bazhen_host_guard::is_alive(pid).is_ok_and(|alive| !alive)
}

/// Whether this test runs inside a capped scope, where a test binary runs through it.
fn in_scope() -> bool {
    capped_scope(&read_file).is_some()
}

/// The node on `PATH`, as a path.
fn node() -> Result<PathBuf> {
    let found = Command::new("/bin/sh")
        .args(["-c", "command -v node"])
        .output()?;
    let path = String::from_utf8(found.stdout)?;
    Ok(PathBuf::from(path.trim()))
}

fn cores() -> u64 {
    std::thread::available_parallelism().map_or(1, |n| u64::try_from(n.get()).unwrap_or(1))
}

// capped as cargo's test runner.

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_as_an_executable_its_exit_status_the_test_binarys() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ran = as_runner(&["sh", "-c", "echo ran; exit 3"], None).unwrap();
    assert_eq!(
        (ran.status.code(), ran.stdout.as_slice()),
        (Some(3), &b"ran\n"[..])
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn dies_by_the_signal_its_test_died_by_so_nextest_reports_the_signal() {
    bazhen_test_signal::require_sandbox().unwrap();
    let killed = as_runner(&["sh", "-c", "kill -KILL $$"], None).unwrap();
    // Node couldn't die of SIGPIPE, and ended with the shell's 141; this dies of it as its test did.
    let piped = as_runner(&["sh", "-c", "kill -PIPE $$"], None).unwrap();
    assert_eq!(
        (signal_of(&killed), signal_of(&piped)),
        (Some(libc::SIGKILL), Some(libc::SIGPIPE))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_test_it_killed_at_its_cap_in_the_file_falsify_reads() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("kills").unwrap();
    let kills = scratch.path("kills");
    as_runner(&["node", "-e", RUNAWAY], Some(&kills)).unwrap();
    // Inside a capped scope it runs its test through, and that scope's cap kills it.
    assert_eq!(kills.exists(), !in_scope());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_test_killed_by_the_cap_of_the_run_around_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("through").unwrap();
    let (kills, said) = (scratch.path("kills"), scratch.path("said"));
    let runner = env!("CARGO_BIN_EXE_bazhen-capped");
    // A watched run around the runner, its cap well above the runner's own: a watched run sums
    // its whole tree, the runner's too.
    let ran = capped(&["--memory", "768M", "--time", "30s", "--", "sh", "-c"])
        .arg(r#"exec 2>"$0" "$@""#)
        .arg(&said)
        .args([runner, "--test-binary", "--memory", "128M", "--"])
        .args(["node", "-e", RUNAWAY])
        .env(KILLS_ENV, &kills)
        .output()
        .unwrap();
    let said = std::fs::read_to_string(&said).unwrap_or_default();
    let named = said
        .lines()
        .any(|l| l.starts_with("capped: killed ") && l.ends_with(" 128 MiB memory cap"));
    // Inside a capped scope both run their commands through, and only the scope's cap holds.
    assert_eq!(kills.exists() && named, !in_scope(), "{ran:?}\n{said}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_no_test_that_a_sigkill_from_elsewhere_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("not-memory").unwrap();
    let kills = scratch.path("kills");
    as_runner(&["sh", "-c", "kill -KILL $$"], Some(&kills)).unwrap();
    assert!(!kills.exists());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_malformed_call_rather_than_running_something_uncapped() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ran = capped(&["sh", "-c", "true"]).output().unwrap();
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(
        ran.status.code() == Some(2) && stderr.contains("usage"),
        "{stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn dies_with_a_runner_that_is_killed_outright_where_setpriv_can_arrange_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("orphan").unwrap();
    let pid_file = scratch.path("pid");
    // Its output elsewhere, so a sleep left behind holds no pipe of the test's open.
    let script = format!(
        "echo $$ > '{}'; exec sleep 5 </dev/null >/dev/null 2>&1",
        pid_file.display()
    );
    let mut runner = capped(&[
        "--test-binary",
        "--memory",
        "128M",
        "--",
        "sh",
        "-c",
        &script,
    ])
    .spawn()
    .unwrap();
    assert!(within(Duration::from_secs(10), || pid_in(&pid_file).is_some()));
    let pid = pid_in(&pid_file).unwrap();
    let runner_pid = Pid::from_raw(i32::try_from(runner.id()).unwrap()).unwrap();
    bazhen_host_guard::signal_child(runner_pid, Signal::KILL).unwrap();
    runner.wait().unwrap();
    // Inside a capped scope the runner runs its test through, with no parent-death signal.
    let dies_with_runner = !in_scope()
        && Command::new("setpriv")
            .args(["--pdeathsig", "KILL", "--", "true"])
            .status()
            .is_ok_and(|s| s.success());
    assert_eq!(
        within(Duration::from_secs(2), || gone(pid)),
        dies_with_runner
    );
    // A sleep that outlived its runner is left to end on its own, so a run around the test,
    // counting what its tests left, finds nothing.
    assert!(within(Duration::from_secs(10), || gone(pid)));
}

// capped as a task's run.

/// How soon the kernel ends what a run's command starts, where capped itself started at `from`.
#[cfg(target_os = "linux")]
fn goes_at(from: &str) -> Result<String> {
    let script = format!(
        "echo {from} > /proc/self/oom_score_adj && exec \"$0\" --memory 1G --time 1m -- \
         sh -c 'cat /proc/self/oom_score_adj'"
    );
    let ran = Command::new("/bin/bash")
        .args(["-c", &script, env!("CARGO_BIN_EXE_bazhen-capped")])
        .env_remove(CAPPED_ENV)
        .env_remove(RUN_ENV)
        .output()?;
    if !ran.status.success() {
        return Err(String::from_utf8_lossy(&ran.stderr).into());
    }
    Ok(String::from_utf8(ran.stdout)?.trim().to_owned())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn has_the_kernel_end_what_its_command_starts_before_what_nobody_marked() {
    bazhen_test_signal::require_sandbox().unwrap();
    // 300 is what a browser gives the pages it can spare, the highest of what runs beside a build.
    let marked: i32 = goes_at("300").unwrap().parse().unwrap();
    assert!(marked > 300, "{marked}");
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_a_run_that_is_to_go_sooner_still_as_it_is() {
    bazhen_test_signal::require_sandbox().unwrap();
    assert_eq!(goes_at("900").unwrap(), "900");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_run_whose_command_passed_once_it_reached_its_time_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (code, stderr) = as_run("1s", r#"trap "exit 0" TERM; sleep 30 & wait"#).unwrap();
    let why = format!("{FAILS} it reached its time cap");
    assert!(code == Some(1) && stderr.contains(&why), "{stderr}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_run_whose_command_passed_but_left_a_process_running_and_names_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (code, stderr) = as_run("1m", LEAVES_ONE).unwrap();
    let why = format!("{FAILS} its command left processes running");
    let named = "capped: stopped 1 process(es) its command left running: sleep ×1";
    assert!(
        code == Some(1) && stderr.contains(&why) && stderr.contains(named),
        "{stderr}"
    );
}

/// The capped binary as a task's run, as `as_run`, with a `ps` first on its `PATH` that fails
/// whatever it is asked, as one a loaded machine runs too late would.
#[cfg(target_os = "macos")]
fn as_run_without_ps(name: &str, script: &str) -> Result<(Option<i32>, String)> {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new(name)?;
    let ps = scratch.path("ps");
    std::fs::write(&ps, "#!/bin/sh\nexit 1\n")?;
    std::fs::set_permissions(&ps, std::fs::Permissions::from_mode(0o755))?;
    let path = format!(
        "{}:{}",
        scratch.0.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let ran = capped(&["--memory", "1G", "--time", "1m", "--", "sh", "-c", script])
        .env("PATH", path)
        .output()?;
    Ok((
        ran.status.code(),
        String::from_utf8_lossy(&ran.stderr).into_owned(),
    ))
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_reads_its_memory_with_no_ps_to_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (code, stderr) = as_run_without_ps("no-ps-memory", "sleep 1").unwrap();
    assert!(
        code == Some(0) && !stderr.contains("watchdog couldn't read"),
        "{stderr}"
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_names_what_its_command_left_running_with_no_ps_to_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (code, stderr) = as_run_without_ps("no-ps-left", LEAVES_ONE).unwrap();
    let named = "capped: stopped 1 process(es) its command left running: sleep ×1";
    assert!(code == Some(1) && stderr.contains(named), "{stderr}");
}

/// Sets this process's file limit back to what it held, as it drops.
#[cfg(target_os = "linux")]
struct NofileRestored(rustix::process::Rlimit);

#[cfg(target_os = "linux")]
impl Drop for NofileRestored {
    fn drop(&mut self) {
        let _ = rustix::process::setrlimit(rustix::process::Resource::Nofile, self.0);
    }
}

// Linux only: only Linux lets a process set another's limits.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_why_a_watched_run_whose_command_passed_had_memory_its_watchdog_couldnt_read() {
    bazhen_test_signal::require_sandbox().unwrap();
    // The library's watchdog, which watches inside a capped scope too, where the binary would run
    // its command through. The command leaves this process, the watchdog's, no file it can open
    // for half a second, five of its samples, then gives its limit back. That is safe only because
    // nextest runs each test in a process of its own, and the guard gives the limit back however
    // the test ends.
    let _restores = NofileRestored(rustix::process::getrlimit(
        rustix::process::Resource::Nofile,
    ));
    let script = format!(
        r"python3 -c '
import resource, sys, time
run = int(sys.argv[1])
was = resource.prlimit(run, resource.RLIMIT_NOFILE)
resource.prlimit(run, resource.RLIMIT_NOFILE, (0, was[1]))
time.sleep(0.5)
resource.prlimit(run, resource.RLIMIT_NOFILE, was)
' {}",
        std::process::id()
    );
    let ended = watched("sh", &["-c", &script], CAP).unwrap();
    assert!(
        ended.status == Status::Code(0)
            && ended
                .unweighed
                .as_deref()
                .is_some_and(|why| why.contains("Too many open files")),
        "{:?} {:?}",
        ended.status,
        ended.unweighed
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn counts_a_process_left_running_whose_name_the_kernel_cut_mid_character() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("cut-name").unwrap();
    // 20 bytes of name, which the kernel cuts at 15: inside the fifth character. node, as a
    // multicall coreutils' sleep refuses to run under a name it doesn't know.
    let named = scratch.path("ab测试测试测试");
    std::os::unix::fs::symlink(node().unwrap(), &named).unwrap();
    let script = format!(
        "(exec '{}' -e 'setTimeout(() => {{}}, 30000)') &",
        named.display()
    );
    let (code, stderr) = as_run("1m", &script).unwrap();
    assert!(
        code == Some(1)
            && stderr.contains("capped: stopped 1 process(es) its command left running"),
        "{stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_its_command_in_a_session_of_its_own_with_no_signal_ignored() {
    bazhen_test_signal::require_sandbox().unwrap();
    // Its session and the signals it ignores: from /proc, or on macOS, which has none, from
    // python's getsid and whether a shell it starts dies by the SIGQUIT capped was started
    // ignoring. macOS's ps reads no ignored signals, and perl and python each ignore some of their
    // own as they start, so neither can say what it was started ignoring.
    let (report, none_ignored) = if cfg!(target_os = "macos") {
        (
            r"echo session $(python3 -c 'import os; print(os.getsid(0))') of $$ >&2
            sh -c 'kill -s QUIT $$'; echo quit $? >&2",
            "quit 131",
        )
    } else {
        (
            "echo session $(awk '{print $6}' /proc/$$/stat) of $$ >&2; grep SigIgn /proc/$$/status >&2",
            "SigIgn:\t0000000000000000",
        )
    };
    // capped itself started with SIGQUIT ignored, as a shell's background job is.
    let ran = Command::new("/bin/sh")
        .args(["-c", "trap '' QUIT; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_bazhen-capped"))
        .args(["--memory", "1G", "--time", "1m", "--", "sh", "-c", report])
        .env_remove(CAPPED_ENV)
        .env_remove(RUN_ENV)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let leads = stderr.lines().any(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        matches!(words[..], ["session", sid, "of", pid] if sid == pid)
    });
    assert!(
        ran.status.success() && leads && stderr.lines().any(|line| line == none_ignored),
        "{stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_run_whose_memory_kill_it_could_not_note_for_falsify() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("unwritable-kills").unwrap();
    let kills = scratch.path("no-such-folder").join("kills");
    let ran = as_runner(&["node", "-e", RUNAWAY], Some(&kills)).unwrap();
    let stderr = String::from_utf8_lossy(&ran.stderr);
    // Inside a capped scope it runs its test through, and that scope's cap kills it unnoted.
    if !in_scope() {
        assert!(
            ran.status.code() == Some(1) && stderr.contains("couldn't note the memory kill"),
            "{:?} {stderr}",
            ran.status
        );
    }
}

// A run through the capped run around it: the library's group with nothing watched.

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_through_still_keeps_its_own_time_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let cap = Cap {
        time: Duration::from_secs(1),
        ..CAP
    };
    let ended = run_group(
        "sleep",
        &words(&["30"]),
        cap,
        Watch::None,
        false,
        Around::new(&[], None),
    )
    .unwrap();
    assert_eq!(
        (ended.timed_out, ended.status),
        (true, Status::Signal(libc::SIGTERM))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_through_counts_what_its_command_left_in_its_group_and_a_test_binary_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let run = |script: &str, as_run: bool| {
        run_group(
            "sh",
            &words(&["-c", script]),
            CAP,
            Watch::None,
            as_run,
            Around::new(&[], None),
        )
        .unwrap()
    };
    let (left, clean, binary) = (
        run(LEAVES_ONE, true),
        run("sleep 0", true),
        run(LEAVES_ONE, false),
    );
    assert_eq!(
        (
            left.leftover,
            left.left,
            clean.leftover,
            clean.left.unwrap_or_default().len()
        ),
        (1, Some(words(&["sleep"])), 0, 0)
    );
    assert_eq!(binary.leftover, 0);
}

// A watched run: the library's group with its whole tree watched.

fn watched(command: &str, args: &[&str], cap: Cap) -> Result<bazhen_capped::Ended> {
    Ok(run_group(
        command,
        &words(args),
        cap,
        Watch::Tree,
        true,
        Around::new(&[], None),
    )?)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_is_killed_whole_once_its_tree_passes_the_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("went-on").unwrap();
    let mark = scratch.path("went-on");
    // sh would go on once it lost the runaway; the mark says whether it did.
    let script = format!(
        "exec 2>/dev/null; node -e '{RUNAWAY}'; touch '{}'",
        mark.display()
    );
    let ended = watched("sh", &["-c", &script], CAP).unwrap();
    assert_eq!(
        (
            ended.memory_kills,
            ended.status,
            ended.peak > CAP.memory,
            mark.exists()
        ),
        (1, Status::Signal(libc::SIGKILL), true, false)
    );
}

/// The first sample comes one interval in, as the TS watchdog's first tick did: a command gone
/// before then was never sampled, and its peak is 0.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_samples_first_one_interval_in() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ended = watched("true", &[], CAP).unwrap();
    assert_eq!((ended.status, ended.peak), (Status::Code(0), 0));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_is_stopped_at_its_time_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let cap = Cap {
        time: Duration::from_secs(1),
        ..CAP
    };
    let ended = watched("sleep", &["30"], cap).unwrap();
    assert_eq!(
        (ended.timed_out, ended.status, ended.memory_kills),
        (true, Status::Signal(libc::SIGTERM), 0)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_takes_what_its_command_left_even_one_that_ignores_sigterm() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("left").unwrap();
    let pid_file = scratch.path("pid");
    let script = format!(
        r#"(trap "" TERM; exec sleep 60) & echo $! > '{}'"#,
        pid_file.display()
    );
    watched("sh", &["-c", &script], CAP).unwrap();
    let pid = pid_in(&pid_file).unwrap();
    // Killed, it lingers only until whatever inherited it reaps it.
    assert!(within(Duration::from_secs(2), || gone(pid)));
}

/// capped started with `args`, its command a shell running `script`, which writes `ready` once
/// its traps are set. The shell ends itself a minute or so in, past every test's bound, so a test
/// that fails and kills capped leaves nothing running for long: nothing is signalled but capped,
/// the test's own child, never the shell capped started and may have reaped.
fn started(args: &[&str], script: &str, ready: &Path) -> Result<Child> {
    let script = format!(
        "{script}\n: > '{}'\ni=0; while [ $i -lt 1200 ]; do sleep 0.05; i=$((i + 1)); done",
        ready.display()
    );
    let mut command = capped(args);
    command
        .args(["--", "sh", "-c", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command.spawn()?;
    if !within(Duration::from_secs(10), || ready.exists()) {
        bazhen_test_signal::end_within(&mut child, Duration::ZERO)?;
        return Err("the run's shell never set its traps".into());
    }
    Ok(child)
}

const RUN: [&str; 4] = ["--memory", "1G", "--time", "2m"];

/// SIGTERMs to capped, `apart` between them.
fn terms(capped: &Child, count: u32, apart: Duration) -> Result<()> {
    for sent in 0..count {
        if sent > 0 {
            std::thread::sleep(apart);
        }
        bazhen_test_signal::signal(capped.id(), Signal::TERM)?;
    }
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_passes_on_each_stop_once_however_many_copies_of_it_arrive() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("copies").unwrap();
    let (ready, heard) = (scratch.path("ready"), scratch.path("heard"));
    let script = format!(r#"trap 'echo term >> "{}"' TERM"#, heard.display());
    let mut run = started(&RUN, &script, &ready).unwrap();
    let count = || std::fs::read_to_string(&heard).map_or(0, |text| text.lines().count());
    terms(&run, 3, Duration::from_millis(300)).unwrap();
    std::thread::sleep(REPEATED_STOP);
    terms(&run, 1, Duration::ZERO).unwrap();
    let both = within(Duration::from_secs(2), || count() >= 2);
    let status = bazhen_test_signal::end_within(&mut run, Duration::from_secs(10)).unwrap();
    assert_eq!((both, count(), status.is_some()), (true, 2, true));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_has_time_to_clean_up_after_a_stop_and_a_test_binary_does_not() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("cleans-up").unwrap();
    // Twice the test binary's grace, and far under a run's.
    let script = "trap 'sleep 10; exit 3' TERM";
    let stopped = |args: &[&str], name: &str| {
        let mut capped = started(args, script, &scratch.path(name)).unwrap();
        terms(&capped, 1, Duration::ZERO).unwrap();
        bazhen_test_signal::end_within(&mut capped, Duration::from_secs(20)).unwrap()
    };
    let run = stopped(&RUN, "run");
    let binary = stopped(&["--test-binary", "--memory", "128M"], "binary");
    assert_eq!(
        (
            run.and_then(|s| s.code()),
            binary.and_then(signal_of_status)
        ),
        (Some(3), Some(libc::SIGKILL))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_is_killed_soon_after_a_second_stop_well_inside_a_runs_grace() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("second-stop").unwrap();
    let mut capped = started(&RUN, "trap '' TERM", &scratch.path("ready")).unwrap();
    terms(&capped, 2, REPEATED_STOP + Duration::from_millis(600)).unwrap();
    let second = Instant::now();
    let status = bazhen_test_signal::end_within(&mut capped, Duration::from_secs(15)).unwrap();
    let took = second.elapsed();
    assert!(
        status.is_some() && took < Duration::from_secs(10),
        "{status:?} after {took:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_counts_what_its_command_left_but_not_what_was_ending() {
    bazhen_test_signal::require_sandbox().unwrap();
    let left = watched("sh", &["-c", LEAVES_ONE], CAP).unwrap();
    let clean = watched("sh", &["-c", "sleep 0"], CAP).unwrap();
    let ending = watched("sh", &["-c", ENDS_SOON], CAP).unwrap();
    assert_eq!(
        (left.leftover, left.left, clean.leftover, ending.leftover),
        (1, Some(words(&["sleep"])), 0, 0)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_watched_run_under_its_cap_is_left_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    // 16 MiB held past a few samples, on macOS too, so a watchdog that misjudged it would kill it.
    let hold = "const a = Buffer.alloc(16 << 20, 1); setTimeout(() => a.length, 1200)";
    let ended = watched("node", &["-e", hold], CAP).unwrap();
    assert_eq!(
        (ended.status, ended.memory_kills, ended.timed_out),
        (Status::Code(0), 0, false)
    );
}

// A test binary its runner caps: the library's group with its tree watched, under the limits.

fn owned(command: &str, args: &[&str]) -> Result<bazhen_capped::Ended> {
    let (bin, line) = owned_argv(
        command,
        &words(args),
        CAP,
        cfg!(target_os = "linux"),
        None,
        cores(),
    );
    Ok(run_group(
        &bin,
        &line,
        CAP,
        Watch::Tree,
        false,
        Around::new(&[], None),
    )?)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_owned_test_is_killed_at_its_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let ended = owned("node", &["-e", RUNAWAY]).unwrap();
    assert_eq!(
        (ended.memory_kills, ended.status),
        (1, Status::Signal(libc::SIGKILL))
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_owned_test_is_killed_with_a_runaway_it_started_which_the_kill_leaves_not_behind() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("runaway-child").unwrap();
    let pid_file = scratch.path("pid");
    // The runaway names itself before it allocates, so the kill can't come first.
    let named = format!(
        r#"require("node:fs").writeFileSync("{}", String(process.pid)); {RUNAWAY}"#,
        pid_file.display()
    );
    let ended = owned("sh", &["-c", &format!("node -e '{named}'; true")]).unwrap();
    let pid = pid_in(&pid_file).unwrap();
    assert_eq!(
        (
            ended.memory_kills,
            within(Duration::from_secs(2), || gone(pid))
        ),
        (1, true)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_owned_test_counts_nothing_it_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    assert_eq!(owned("sh", &["-c", LEAVES_ONE]).unwrap().leftover, 0);
}

#[test]
fn an_owned_test_runs_under_the_limits_that_hold_it_when_no_runner_watches_it() {
    let linux = cfg!(target_os = "linux");
    let script = if linux {
        "ulimit -d; ulimit -t"
    } else {
        "ulimit -t"
    };
    let (bin, line) = owned_argv("sh", &words(&["-c", script]), CAP, linux, None, cores());
    let read = Command::new(bin).args(line).output().unwrap();
    let cpu = cpu_limit(CAP, cores());
    let expected = if linux {
        format!("{}\n{cpu}", 2 * 1024 * 1024)
    } else {
        cpu.to_string()
    };
    assert_eq!(String::from_utf8_lossy(&read.stdout).trim(), expected);
}
