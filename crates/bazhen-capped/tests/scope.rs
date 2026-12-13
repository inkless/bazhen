//! capped's scope mode, on a real user manager: what only systemd shows, a memory kill that ends
//! the biggest process alone, and runs that pass or fail on it. Only CI's containment job gives a
//! user manager to run them on (`make test-containment`), inside its own capped scope, so every
//! other run leaves them out; and each fails rather than passes outside such a scope, so a runner
//! that stops giving one turns the job red.
//!
//! Each allocator stops itself at 1 GiB, so a cap that fails to fire costs the run that much and a
//! failed assertion, never the runner's memory.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use bazhen_capped::{CAPPED_ENV, COUNTED_KILLS_FLAG, OWN_SCOPE_FLAG, capped_scope, read_file};

type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;

/// Holds 16 MiB more every 20 ms, each byte written, and exits at 1 GiB: past a 128 MiB cap within
/// a second.
const RUNAWAY: &str = "import time
held = []
while len(held) < 64:
    held.append(b'\\x01' * (16 << 20))
    time.sleep(0.02)";
const FAILS: &str = "capped: the run fails, though its command passed:";
const KILLED: &str = "its memory cap killed a process in it";
const LEFT_SLEEP: &str = "capped: stopped 1 process(es) its command left running: sleep ×1";
/// What a run that builds capped through its rail is capped at. That build peaks near 128 MiB, so
/// a run capped there can lose it to a memory kill before its command starts anything.
const BUILDS: &str = "1G";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The rail, as a make target runs it.
fn rail() -> Vec<String> {
    let script = root().join("scripts/xtask.sh");
    vec![script.to_string_lossy().into_owned(), "capped".to_owned()]
}

/// The allocator, as a shell word.
fn runaway() -> String {
    format!("python3 -c \"{RUNAWAY}\"")
}

/// Fails outside a capped scope, and builds what the rail's runs build on once, so a run below
/// takes seconds, not minutes.
fn ready() -> Result<()> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    let ready = READY.get_or_init(|| {
        if capped_scope(&read_file).is_none() {
            let named = std::env::var(CAPPED_ENV).unwrap_or_default();
            return Err(format!(
                "this runner runs no capped scope: {CAPPED_ENV}={named}"
            ));
        }
        let built = run(&rail(), &["--memory", BUILDS, "--time", "5m", "--", "true"])
            .map_err(|e| e.to_string())?;
        if built.status.success() {
            Ok(())
        } else {
            Err(format!("capped wouldn't build or run: {}", stderr(&built)))
        }
    });
    ready.clone().map_err(Into::into)
}

fn run(command: &[String], extra: &[&str]) -> Result<Output> {
    let (program, words) = command.split_first().ok_or("no command")?;
    Ok(Command::new(program).args(words).args(extra).output()?)
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A run with a scope of its own, a sibling of the one this test runs in.
fn own_scope(script: &str) -> Result<Output> {
    ready()?;
    let args = [
        OWN_SCOPE_FLAG,
        "--memory",
        "128M",
        "--time",
        "1m",
        "--",
        "sh",
        "-c",
        script,
    ];
    run(&rail(), &args)
}

/// A run started outside this one's scope, so that it caps a scope of its own as a make target's
/// does, where the kernel kills only the biggest process and the command can pass regardless.
fn as_task(memory: &str, flags: &[&str], script: &str) -> Result<Output> {
    ready()?;
    let mut argv: Vec<String> = [
        "systemd-run",
        "--user",
        "--scope",
        "--quiet",
        "--collect",
        "--",
    ]
    .map(str::to_owned)
    .to_vec();
    argv.extend(rail());
    let mut words = vec!["--memory", memory, "--time", "1m"];
    words.extend(flags);
    words.extend(["--", "sh", "-c", script]);
    run(&argv, &words)
}

/// How often a task's run, whose command starts an inner run with `flags` that starts a process in
/// a session of its own, as a holder does, says a sleep was left running, and whether the task's
/// run passed. The inner run waits until the sleep leads its session, so its own count can't find
/// it still in its group, and passes regardless.
fn session_outcome(flags: &str) -> Result<(usize, bool, String)> {
    let rail = rail().join(" ");
    let inner = format!(
        "{rail} {flags} --memory 128M --time 1m -- sh -c 'setsid sleep 30 & \
         until [ \"$(ps -o sid= -p $!)\" -eq $! ]; do sleep 0.05; done'; exit 0"
    );
    let task = as_task(BUILDS, &[], &inner)?;
    let said = stderr(&task);
    Ok((
        said.matches(LEFT_SLEEP).count(),
        task.status.success(),
        said,
    ))
}

/// The last part of the cgroup path a `/proc/self/cgroup` line names.
fn unit_of(cgroup_line: &str) -> &str {
    cgroup_line.rsplit('/').next().unwrap_or_default()
}

fn is_capped_unit(unit: &str) -> bool {
    unit.strip_prefix("bazhen-capped-")
        .is_some_and(|rest| rest.strip_suffix(".scope").is_some_and(|id| !id.is_empty()))
}

#[test]
fn loses_only_its_biggest_process_to_the_memory_cap_and_fails_on_it() -> Result<()> {
    let mark = std::env::temp_dir().join(format!("bz-capped-scope-{}-went-on", std::process::id()));
    let _ = std::fs::remove_file(&mark);
    // sh says it lost the runaway; the test reads that from the mark.
    let script = format!(
        "exec 2>/dev/null; {}; touch '{}'",
        runaway(),
        mark.display()
    );
    let out = own_scope(&script)?;
    let said = stderr(&out);
    let went_on = mark.exists();
    let _ = std::fs::remove_file(&mark);
    assert_eq!((out.status.code(), went_on), (Some(1), true), "{said}");
    assert!(said.contains(&format!("{FAILS} {KILLED}")), "{said}");
    Ok(())
}

#[test]
fn fails_a_run_whose_command_passed_after_a_memory_kill_in_its_own_scope() -> Result<()> {
    let out = as_task("128M", &[], &format!("{}; exit 0", runaway()))?;
    let said = stderr(&out);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.contains(&format!("{FAILS} {KILLED}")), "{said}");
    Ok(())
}

#[test]
fn fails_a_run_through_whose_command_passed_after_it_lost_a_child_to_the_enclosing_cap()
-> Result<()> {
    let child = std::env::temp_dir().join(format!("bz-capped-through-{}.sh", std::process::id()));
    std::fs::write(&child, format!("{}\nexit 0\n", runaway()))?;
    let inner = format!(
        "'{}' --memory 128M --time 1m -- sh '{}'; echo \"inner exited $?\"; exit 0",
        env!("CARGO_BIN_EXE_bazhen-capped"),
        child.display()
    );
    let out = as_task("128M", &[], &inner);
    let _ = std::fs::remove_file(&child);
    let out = out?;
    let said = stderr(&out);
    assert_eq!(stdout(&out).trim(), "inner exited 1", "{said}");
    assert!(
        said.contains(
            "capped: killed 1 process(es) in the enclosing run while it ran, at its 128 MiB \
             memory cap"
        ),
        "{said}"
    );
    Ok(())
}

// Said once either way: by the task's run, which then fails, or by the inner run that stopped it,
// so the task's run finds nothing left.
#[test]
fn leaves_what_a_run_without_a_scope_of_its_own_started_to_the_tasks() -> Result<()> {
    let (said, passed, all) = session_outcome("")?;
    assert_eq!((said, passed), (1, false), "the task's run said:\n{all}");
    Ok(())
}

#[test]
fn ends_what_a_run_with_a_scope_of_its_own_started() -> Result<()> {
    let (said, passed, all) = session_outcome(OWN_SCOPE_FLAG)?;
    assert_eq!((said, passed), (1, true), "the task's run said:\n{all}");
    Ok(())
}

#[test]
fn passes_a_run_that_counts_its_memory_kills_after_one_in_its_own_scope() -> Result<()> {
    let out = as_task(
        "128M",
        &[COUNTED_KILLS_FLAG],
        &format!("{}; exit 0", runaway()),
    )?;
    let said = stderr(&out);
    assert!(out.status.success(), "{said}");
    assert!(
        said.contains("capped: killed 1 process(es) at the 128 MiB memory cap"),
        "{said}"
    );
    Ok(())
}

// systemd-run expands a scope command's ${…} by default from systemd 259, and a probe it rewrote
// would leave the run a watchdog in this test's scope.
#[test]
fn runs_its_command_as_given_in_a_scope_of_its_own_with_nothing_expanded() -> Result<()> {
    let own = std::env::var(CAPPED_ENV).unwrap_or_default();
    let own = own.strip_prefix("systemd:").unwrap_or(&own).to_owned();
    let out = own_scope("x=kept; echo \"got ${x}\"; cat /proc/self/cgroup")?;
    let printed = stdout(&out);
    let mut lines = printed.lines();
    let (said, cgroup) = (lines.next(), lines.next().unwrap_or_default());
    assert_eq!(
        (out.status.code(), said),
        (Some(0), Some("got kept")),
        "{}",
        stderr(&out)
    );
    assert!(is_capped_unit(unit_of(cgroup)), "{cgroup}");
    assert!(
        !cgroup.contains(&format!("/{own}")),
        "{cgroup} is this test's own scope"
    );
    Ok(())
}

/// The capped scopes the user manager still lists.
fn scopes_left() -> Result<Vec<String>> {
    let args = [
        "--user",
        "list-units",
        "--all",
        "--no-legend",
        "--plain",
        "bazhen-capped-*",
    ];
    let listed = Command::new("systemctl").args(args).output()?;
    Ok(stdout(&listed)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect())
}

#[test]
fn leaves_no_scope_behind_whether_its_command_passed_failed_or_was_killed() -> Result<()> {
    // Each names the scope it ran in first. The failed one leaves a sleep in a session of its own,
    // which only stopping the scope ends, its output elsewhere: one holding this test's pipe would
    // keep the run from returning until it ended, and its scope with it.
    let commands = [
        "exit 0".to_owned(),
        "setsid sleep 30 </dev/null >/dev/null 2>&1 & exit 1".to_owned(),
        runaway(),
    ];
    let mut units = Vec::new();
    let mut passed = Vec::new();
    for command in commands {
        let out = own_scope(&format!("cat /proc/self/cgroup; {command}"))?;
        let printed = stdout(&out);
        units.push(unit_of(printed.lines().next().unwrap_or_default()).to_owned());
        passed.push(out.status.success());
    }
    assert!(units.iter().all(|unit| is_capped_unit(unit)), "{units:?}");
    assert_eq!(passed, [true, false, false]);
    let left: Vec<String> = scopes_left()?
        .into_iter()
        .filter(|unit| units.contains(unit))
        .collect();
    assert_eq!(left, Vec::<String>::new());
    Ok(())
}

/// Diagnostic only: a runner that starts the runaway as its child, putting the child in the cgroup
/// whose `cgroup.procs` is argv[3] when given, and churns fresh pages while it runs.
const RUNNER: &str = r#"import mmap, os, subprocess, sys, time
RUNAWAY = sys.argv[1]
procs = sys.argv[2] if len(sys.argv) > 2 else ''
chunk = b'\x01' * (1 << 18)
def churn():
    m = mmap.mmap(-1, 1 << 18)
    m.write(chunk)
    m.close()
def join():
    if procs:
        with open(procs, 'w') as f:
            f.write('0')
p = subprocess.Popen([sys.executable, '-c', RUNAWAY], preexec_fn=join)
while p.poll() is None:
    churn()
end = time.monotonic() + 1
while time.monotonic() < end:
    churn()
path = open('/proc/self/cgroup').read().strip().split('::', 1)[1]
scope = path.rsplit('/', 1)[0] if procs else path
ev = lambda d: open('/sys/fs/cgroup' + d + '/memory.events').read().split()
print(f'runner survived rc={p.returncode} scope={ev(scope)}', flush=True)
"#;

/// Makes `runner` and `work` in the delegated scope, the shell moved into `runner`, then runs the
/// runner with `work` capped at $1.
const LEAVES: &str = r#"cg=$(sed -n 's/^0:://p' /proc/self/cgroup); d=/sys/fs/cgroup$cg
mkdir "$d/runner" && echo 0 > "$d/runner/cgroup.procs" && echo +memory > "$d/cgroup.subtree_control" &&
mkdir "$d/work" && echo "$1" > "$d/work/memory.max" && echo 0 > "$d/work/memory.swap.max" || { echo no-leaves; exit 3; }
exec python3 "$2" "$3" "$d/work/cgroup.procs""#;

#[test]
fn diag_second_kill_in_a_capped_scope() -> Result<()> {
    let script = std::env::temp_dir().join(format!("bz-diag-runner-{}.py", std::process::id()));
    std::fs::write(&script, RUNNER)?;
    let script = script.display().to_string();
    let runaway = RUNAWAY.to_owned();
    // (name, scope MemoryMax, work memory.max or none for no leaves)
    let shapes = [
        ("shared-128M", "128M", None),
        ("scope-192M-work-128M", "192M", Some("134217728")),
        ("scope-128M-work-64M", "128M", Some("67108864")),
    ];
    let mut tally = Vec::new();
    for (name, scope, work) in shapes {
        let (mut lived, mut lost, mut other) = (0, 0, 0);
        for i in 0..30 {
            let mut argv: Vec<String> = [
                "systemd-run", "--user", "--scope", "--quiet", "--collect",
                "--slice=bazhen-tests.slice", "-p", "MemorySwapMax=0", "-p", "OOMPolicy=continue",
            ]
            .map(str::to_owned)
            .to_vec();
            argv.push("-p".to_owned());
            argv.push(format!("MemoryMax={scope}"));
            match work {
                None => argv.extend(["python3".to_owned(), script.clone(), runaway.clone()]),
                Some(max) => {
                    argv.extend(["-p".to_owned(), "Delegate=yes".to_owned()]);
                    argv.extend(["sh", "-c", LEAVES, "leaves", max].map(str::to_owned));
                    argv.extend([script.clone(), runaway.clone()]);
                }
            }
            let out = run(&argv, &[])?;
            let printed = stdout(&out);
            if printed.contains("runner survived") {
                lived += 1;
            } else if out.status.code() == Some(3) || printed.contains("no-leaves") {
                other += 1;
            } else {
                lost += 1;
            }
            eprintln!("{name} #{i}: {:?} {} {}", out.status, printed.trim(), stderr(&out).trim());
        }
        tally.push(format!("{name}: lived {lived}, lost {lost}, no leaves {other}"));
    }
    panic!("diagnostic tally: {tally:#?}");
}
