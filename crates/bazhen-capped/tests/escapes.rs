//! What a run's command started that escaped its group, on Linux, where a run is a child subreaper:
//! named with its pid, failing the run, and never signalled. A run in a sandbox counts it only when
//! `BZ_CAPPED_TEST_HOST_MODE` asks it to act as a run on the host does, which every test here but
//! one does.
//!
//! Each escapee ends by itself a few seconds in, its stdio away from the run's pipes, and each test
//! waits for it to go: nothing here signals it.

#![cfg(target_os = "linux")]

use std::error::Error;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bazhen_capped::{
    Around, CAPPED_ENV, Cap, RUN_ENV, Status, Subreaper, TEST_HOST_MODE_ENV, Watch, run_group,
};
use rustix::process::Pid;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const FAILS: &str = "capped: the run fails, though its command passed:";
const ESCAPED: &str = "processes its command started escaped its run";
/// How long each escapee runs: past the run's end and its settle of half a second.
const LIVES: &str = "3";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("bz-escapes-{name}-{}", std::process::id()));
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

/// A run of `script` by the capped binary, outside any run, acting as on the host unless `host`
/// is false, with `env` set besides.
fn run(script: &str, host: bool, env: &[(&str, String)]) -> Result<(Option<i32>, String)> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bazhen-capped"));
    command
        .args(["--memory", "1G", "--time", "1m", "--", "sh", "-c", script])
        .env_remove(CAPPED_ENV)
        .env_remove(RUN_ENV)
        .env_remove(TEST_HOST_MODE_ENV)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null());
    if host {
        command.env(TEST_HOST_MODE_ENV, "1");
    }
    let ran = command.output()?;
    Ok((
        ran.status.code(),
        String::from_utf8_lossy(&ran.stderr).into_owned(),
    ))
}

/// The line that names what escaped a run, if one does.
fn escape_line(stderr: &str) -> Option<&str> {
    stderr
        .lines()
        .find(|l| l.contains("its command started escaped its run and still run"))
}

/// The pids a run's escape line names for `name`, as `<name> (pid <n>)`.
fn pids_named(stderr: &str, name: &str) -> Vec<Pid> {
    let Some(line) = escape_line(stderr) else {
        return Vec::new();
    };
    line.split(&format!("{name} (pid "))
        .skip(1)
        .filter_map(|rest| rest.split(')').next()?.parse().ok())
        .filter_map(Pid::from_raw)
        .collect()
}

fn gone(pid: Pid) -> bool {
    bazhen_host_guard::is_alive(pid).is_ok_and(|alive| !alive)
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

/// Whether each of `pids` was still alive as the run ended, and ends by itself after.
fn left_running_until_it_ends(pids: &[Pid]) -> bool {
    pids.iter().all(|&pid| !gone(pid))
        && pids
            .iter()
            .all(|&pid| within(Duration::from_secs(10), || gone(pid)))
}

/// The live processes whose command line names something under `dir`.
fn running_from(dir: &str) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let stat = std::fs::read(format!("/proc/{pid}/stat")).unwrap_or_default();
            let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
            !bazhen_pid::stat::has_exited(&stat) && String::from_utf8_lossy(&cmdline).contains(dir)
        })
        .collect()
}

/// python3's path. A daemon stands in through a link to it: the kernel names the process for the
/// link, and python, unlike node, keeps that name and the arguments it was given.
fn python() -> Result<PathBuf> {
    let found = Command::new("/bin/sh")
        .args(["-c", "command -v python3"])
        .output()?;
    let path = String::from_utf8(found.stdout)?;
    Ok(PathBuf::from(path.trim()))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_setsid_process_its_command_left_with_its_pid_and_leaves_it_running() {
    bazhen_test_signal::require_sandbox().unwrap();
    let script = format!("setsid sleep {LIVES} </dev/null >/dev/null 2>&1 &");
    let (code, stderr) = run(&script, true, &[]).unwrap();
    let sleeps = pids_named(&stderr, "sleep");
    assert!(
        code == Some(1)
            && stderr.contains(&format!("{FAILS} {ESCAPED}"))
            && escape_line(&stderr).is_some_and(|l| l.contains("capped: 1 process(es)"))
            && sleeps.len() == 1,
        "{stderr}"
    );
    assert!(left_running_until_it_ends(&sleeps), "{stderr}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_double_forked_process_whose_parent_had_gone_before_the_command_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let script = format!(
        "setsid sh -c 'sleep {LIVES} & exit 0' </dev/null >/dev/null 2>&1; \
         sleep 0.2"
    );
    let (code, stderr) = run(&script, true, &[]).unwrap();
    let sleeps = pids_named(&stderr, "sleep");
    assert!(
        code == Some(1) && sleeps.len() == 1 && pids_named(&stderr, "sh").is_empty(),
        "{stderr}"
    );
    assert!(left_running_until_it_ends(&sleeps), "{stderr}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_process_whose_escaped_parent_exits_as_the_run_settles() {
    bazhen_test_signal::require_sandbox().unwrap();
    // The parent outlives the command by 0.2 s, inside the settle: by the count, its child is the
    // run's own.
    let script = format!("setsid sh -c 'sleep {LIVES} & sleep 0.2' </dev/null >/dev/null 2>&1 &");
    let (code, stderr) = run(&script, true, &[]).unwrap();
    let sleeps = pids_named(&stderr, "sleep");
    assert!(
        code == Some(1)
            && sleeps.len() == 1
            && escape_line(&stderr).is_some_and(|l| l.contains("capped: 1 process(es)")),
        "{stderr}"
    );
    assert!(left_running_until_it_ends(&sleeps), "{stderr}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_escapee_of_a_nested_run_is_named_by_it_and_again_by_the_run_around_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let inner = format!(
        "'{}' --memory 1G --time 1m -- sh -c 'setsid sleep {LIVES} </dev/null >/dev/null 2>&1 &'",
        env!("CARGO_BIN_EXE_bazhen-capped")
    );
    // The inner run fails; the outer command passes all the same.
    let (code, stderr) = run(&format!("{inner}; exit 0"), true, &[]).unwrap();
    let lines: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("escaped its run and still run"))
        .collect();
    let named: Vec<Vec<Pid>> = lines.iter().map(|l| pids_named(l, "sleep")).collect();
    assert!(
        code == Some(1)
            && named.len() == 2
            && named.first().is_some_and(|p| p.len() == 1)
            && named.first() == named.get(1),
        "{stderr}"
    );
    assert!(
        left_running_until_it_ends(named.first().map_or(&[], Vec::as_slice)),
        "{stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn signals_neither_an_escapee_nor_a_process_outside_its_run() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("bystander").unwrap();
    let log = scratch.path("signals");
    // Logs each signal it can catch, and runs about 3 s in steps short enough for a trap to run.
    let logger = format!(
        "for s in HUP INT QUIT TERM USR1 USR2 PIPE ALRM CONT; do trap \"echo $s >> '{}'\" $s; done; \
         i=0; while [ $i -lt 30 ]; do sleep 0.1; i=$((i+1)); done",
        log.display()
    );
    let mut bystander = Command::new("setsid")
        .args(["sh", "-c", &logger])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let quoted = logger.replace('\'', r"'\''");
    let script = format!("setsid sh -c '{quoted}' </dev/null >/dev/null 2>&1 &");
    let (code, stderr) = run(&script, true, &[]).unwrap();
    let escapees = pids_named(&stderr, "sh");
    assert!(code == Some(1) && escapees.len() == 1, "{stderr}");
    assert!(left_running_until_it_ends(&escapees), "{stderr}");
    assert!(bystander.wait().unwrap().success());
    assert_eq!(
        std::fs::read_to_string(&log).unwrap_or_default(),
        "",
        "{stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn fails_a_run_that_cant_list_its_own_children_and_says_why() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("unread").unwrap();
    // A helper outside the command's group leaves the run no file it can open once the run has
    // reaped the command: before that, the stop of the command's group would be refused, as it
    // can't read the run's ancestors. The helper is the escapee the count's first read finds, so
    // the count reads again after the settle, with the limit set, and can't list the run's own
    // children. The command's own exit is 0.
    let script = format!(
        r#"setsid python3 -c '
import os, resource, sys, time
run, command, ready = int(sys.argv[1]), sys.argv[2], sys.argv[3]
assert open(f"/proc/{{run}}/comm").read().strip() == "bazhen-capped"
open(ready, "w").close()
deadline = time.monotonic() + 10
while os.path.exists(f"/proc/{{command}}") and time.monotonic() < deadline:
    time.sleep(0.001)
hard = resource.prlimit(run, resource.RLIMIT_NOFILE)[1]
resource.prlimit(run, resource.RLIMIT_NOFILE, (0, hard))
' "$PPID" "$$" {ready} </dev/null >/dev/null 2>&1 &
tries=0
while [ ! -e {ready} ] && [ $tries -lt 500 ]; do sleep 0.01; tries=$((tries + 1)); done
[ -e {ready} ] || exit 3"#,
        ready = scratch.path("ready").display()
    );
    let (code, stderr) = run(&script, true, &[]).unwrap();
    assert!(
        code == Some(1)
            && stderr.contains(
                "capped: can't see the processes that leave its run here: it can't list its own \
                 children: it can't list its threads: Too many open files"
            )
            && stderr.contains(&format!(
                "{FAILS} it can't see the processes that leave its run here"
            )),
        "exit {code:?}, 3 if the helper never got ready: {stderr}"
    );
}

/// A perl that writes its pid to the file it is given, then ends its first thread while another
/// sleeps out `LIVES`: `/proc` shows it `Z` until that one ends.
const FIRST_THREAD_EXITS: &str = r#"use threads; require "syscall.ph";
threads->create(sub { sleep $ARGV[1] });
open my $f, ">", $ARGV[0] or die "open: $!"; print $f "$$\n"; close $f;
syscall(SYS_exit(), 0); die "exit: $!";"#;

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_an_escapee_whose_first_thread_has_exited_while_another_runs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("first-thread").unwrap();
    let file = scratch.path("pid");
    // The command ends only once the escapee reads `Z` with more than one thread, so the count
    // sees it so from its first read.
    let script = format!(
        r#"setsid perl -e "$1" {file} {LIVES} </dev/null >/dev/null 2>&1 &
tries=0
until [ -s {file} ] && set -- $(sed 's/.*) //' /proc/$(cat {file})/stat) && [ "$1" = Z ] && [ "${{18}}" -gt 1 ]; do
  [ $tries -lt 500 ] || exit 3
  sleep 0.01; tries=$((tries + 1))
done"#,
        file = file.display()
    );
    let (code, stderr) = run(
        &format!("set -- '{FIRST_THREAD_EXITS}'; {script}"),
        true,
        &[],
    )
    .unwrap();
    let perls = pids_named(&stderr, "perl");
    let started = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        code == Some(1)
            && perls.len() == 1
            && started.trim() == perls[0].as_raw_nonzero().to_string()
            && stderr.contains(&format!("{FAILS} {ESCAPED}"))
            && escape_line(&stderr).is_some_and(|l| l.contains("capped: 1 process(es)")),
        "exit {code:?}, 3 if the escapee never read Z with a thread running: {stderr}"
    );
    assert!(left_running_until_it_ends(&perls), "{stderr}");
}

/// The same process left in the run's group is no escapee: it is left running, and the group's
/// SIGKILL ends it long before its other thread would.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stops_a_member_of_its_group_whose_first_thread_has_exited_while_another_runs() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("member-first-thread").unwrap();
    let file = scratch.path("pid");
    let script = format!(
        r#"perl -e "$1" {file} 30 </dev/null >/dev/null 2>&1 &
tries=0
until [ -s {file} ] && set -- $(sed 's/.*) //' /proc/$(cat {file})/stat) && [ "$1" = Z ] && [ "${{18}}" -gt 1 ]; do
  [ $tries -lt 500 ] || exit 3
  sleep 0.01; tries=$((tries + 1))
done"#,
        file = file.display()
    );
    let (code, stderr) = run(
        &format!("set -- '{FIRST_THREAD_EXITS}'; {script}"),
        true,
        &[],
    )
    .unwrap();
    let started = std::fs::read_to_string(&file).unwrap_or_default();
    let perl = started.trim().parse().ok().and_then(Pid::from_raw);
    assert!(
        code == Some(1)
            && stderr.contains("capped: stopped 1 process(es) its command left running: perl")
            && escape_line(&stderr).is_none(),
        "exit {code:?}, 3 if the member never read Z with a thread running: {stderr}"
    );
    assert!(
        perl.is_some_and(|pid| within(Duration::from_secs(5), || gone(pid))),
        "{started:?} {stderr}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_sandbox_run_not_asked_to_act_as_the_host_counts_no_escapee_yet() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("sandboxed").unwrap();
    let pid_file = scratch.path("pid");
    let script = format!(
        "setsid sh -c 'echo $$ > {}; exec sleep {LIVES}' </dev/null >/dev/null 2>&1 & \
         while [ ! -s {} ]; do sleep 0.02; done",
        pid_file.display(),
        pid_file.display()
    );
    let (code, stderr) = run(&script, false, &[]).unwrap();
    let pid = std::fs::read_to_string(&pid_file)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .and_then(Pid::from_raw)
        .unwrap();
    assert!(
        code == Some(0) && escape_line(&stderr).is_none(),
        "{stderr}"
    );
    assert!(left_running_until_it_ends(&[pid]), "{stderr}");
}

/// This process's children that have exited and that no one has reaped.
fn zombie_children() -> Vec<u32> {
    let own = std::process::id();
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{own}/task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .flat_map(|task| {
            std::fs::read_to_string(task.path().join("children"))
                .unwrap_or_default()
                .split(' ')
                .filter_map(|c| c.parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
        .filter(|pid| {
            let stat = std::fs::read(format!("/proc/{pid}/stat")).unwrap_or_default();
            bazhen_pid::stat::has_exited(&stat)
        })
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reaps_what_it_adopted_as_it_exits_but_keeps_the_command_for_its_groups_stop() {
    bazhen_test_signal::require_sandbox().unwrap();
    // This test's process is the subreaper: nextest runs each test in a process of its own.
    let reaper = Subreaper::start().unwrap();
    let cap = Cap {
        memory: 1 << 30,
        time: Duration::from_secs(30),
    };
    // Five orphans that end while the command runs on, then the command ends with its own code.
    let script = "for i in 1 2 3 4 5; do setsid sh -c 'sleep 0.1 &' </dev/null >/dev/null 2>&1; \
                  done; sleep 0.5; exit 3";
    let argv = ["-c", script].map(str::to_owned);
    let ended = run_group(
        "sh",
        &argv,
        cap,
        Watch::None,
        true,
        Around::new(&[], Some(&reaper)),
    )
    .unwrap();
    assert_eq!(
        (ended.status, ended.escaped, zombie_children()),
        (Status::Code(3), Some(Vec::new()), Vec::new())
    );
}

/// A python script that runs as a daemon named for the link it runs through: it holds a listening
/// socket at `listen` if one is given, starts `child` (a link to python) if one is given, writes its
/// pid to `pid_file` if one is given, then marks itself ready and ends a few seconds in.
fn daemon_script(
    listen: Option<&str>,
    child: Option<&str>,
    pid_file: Option<&str>,
    ready: &str,
) -> String {
    let listen = listen.map_or_else(String::new, |p| {
        format!("s = socket.socket(socket.AF_UNIX); s.bind({p:?}); s.listen(); ")
    });
    let child = child.map_or_else(String::new, |c| {
        format!(
            "subprocess.Popen([{c:?}, '-c', 'import time; time.sleep({LIVES})'], \
             stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); "
        )
    });
    let pid_file = pid_file.map_or_else(String::new, |f| {
        format!("pathlib.Path({f:?}).write_text(str(os.getpid())); ")
    });
    format!(
        "import os, pathlib, socket, subprocess, time; {listen}{child}{pid_file}\
         pathlib.Path({ready:?}).write_text(''); time.sleep({LIVES}.5)"
    )
}

/// A daemon to start: the link it runs through, the socket it listens on, the child it starts, the
/// file it writes its pid to, and its arguments.
type Daemon<'a> = (
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    &'a [&'a str],
);

/// A command that starts a daemon through each link in `dir`, waits until each is ready, and
/// exits: first those the user shares, then one of each name that no rule identifies.
fn daemons_script(dir: &dyn Fn(&str) -> String) -> String {
    let pause = dir("run/libpod/tmp/pause.pid");
    let (scdaemon, home, elsewhere) = (dir("scdaemon"), dir("home"), dir("elsewhere"));
    let sockets = [
        dir("S.gpg-agent"),
        dir("S.keyboxd"),
        dir("S.dirmngr"),
        dir("S.other"),
    ];
    let [agent, keyboxd, dirmngr, other] = sockets.each_ref().map(|s| Some(s.as_str()));
    let daemons: [Daemon<'_>; 8] = [
        ("catatonit", None, None, Some(&pause), &[]),
        (
            "gpg-agent",
            None,
            Some(&scdaemon),
            None,
            &["--homedir", &home],
        ),
        ("gpg-agent", agent, None, None, &[]),
        ("keyboxd", keyboxd, None, None, &[]),
        ("dirmngr", dirmngr, None, None, &[]),
        ("catatonit", None, None, None, &[]),
        ("gpg-agent", None, None, None, &["--homedir", &elsewhere]),
        ("keyboxd", other, None, None, &[]),
    ];
    let quote = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    let mut script = String::new();
    for (n, (link, listen, child, pid_file, args)) in daemons.iter().enumerate() {
        let code = daemon_script(*listen, *child, *pid_file, &dir(&format!("ready-{n}")));
        let args: Vec<String> = args.iter().map(|a| quote(a)).collect();
        let _ = writeln!(
            script,
            "setsid {} -c {} {} </dev/null >/dev/null 2>&1 &",
            quote(&dir(link)),
            quote(&code),
            args.join(" ")
        );
    }
    let _ = writeln!(
        script,
        "i=0; while [ $(ls {} | grep -c '^ready-') -lt {} ] && [ $i -lt 500 ]; do \
         sleep 0.02; i=$((i+1)); done",
        quote(&dir("")),
        daemons.len()
    );
    script
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn leaves_out_each_shared_daemon_it_identifies_and_counts_each_it_does_not_by_name() {
    bazhen_test_signal::require_sandbox().unwrap();
    let scratch = Scratch::new("shared").unwrap();
    let dir = |name: &str| scratch.path(name).display().to_string();
    let python = python().unwrap();
    std::fs::create_dir_all(scratch.path("bin")).unwrap();
    std::fs::create_dir_all(scratch.path("run/libpod/tmp")).unwrap();
    for name in ["catatonit", "gpg-agent", "scdaemon", "keyboxd", "dirmngr"] {
        std::os::unix::fs::symlink(&python, scratch.path(name)).unwrap();
    }
    // This run's own gpg directories, as gpgconf names them: a stand-in on PATH.
    let gpgconf = scratch.path("bin/gpgconf");
    std::fs::write(
        &gpgconf,
        format!(
            "#!/bin/sh\nprintf '%s\\n' 'homedir:{home}' 'agent-socket:{agent}' \
             'keyboxd-socket:{keyboxd}' 'dirmngr-socket:{dirmngr}'\n",
            home = dir("home"),
            agent = dir("S.gpg-agent"),
            keyboxd = dir("S.keyboxd"),
            dirmngr = dir("S.dirmngr"),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&gpgconf, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = daemons_script(&dir);
    let path = format!(
        "{}:{}",
        dir("bin"),
        std::env::var("PATH").unwrap_or_default()
    );
    let env = [("PATH", path), ("XDG_RUNTIME_DIR", dir("run"))];
    let (code, stderr) = run(&script, true, &env).unwrap();
    let named = |name: &str| pids_named(&stderr, name);
    assert!(
        code == Some(1)
            && escape_line(&stderr).is_some_and(|l| l.contains("capped: 3 process(es)"))
            && [named("catatonit"), named("gpg-agent"), named("keyboxd")]
                .iter()
                .all(|p| p.len() == 1)
            && named("dirmngr").is_empty()
            && named("scdaemon").is_empty(),
        "{stderr}"
    );
    // Every daemon ends by itself, shared or not, as does the scdaemon.
    let all_gone = within(Duration::from_secs(10), || {
        running_from(&dir("")).is_empty()
    });
    assert!(all_gone, "{stderr}");
}
