//! Two computers: this one, and another reached by ssh, whose Bazhen `bazhen remote app` gives this
//! one's desktop app its passes from. `tests/computers/other.sh` makes the other as a user of the
//! same host, on release builds, through `make test-real ARGS=computers`. The tests share it, so
//! they run one at a time.

use std::process::{Child, Command, Stdio};
use std::time::Duration;

use bazhen_protocol::ids::HostId;
use bazhen_test_signal::Signal;
use bazhen_testkit::port;

use crate::support::{BOUND, Ran, RemoteApp, Res, fresh_id, ran, request, wait_until};
use crate::support::{Reply, Via, name_computer};

mod messages;

/// Past a start of the other computer's daemon.
const START: Duration = Duration::from_secs(60);

/// The daemon's start with a clock the test moves: what `~/clock` says is added to the time.
const ON_A_CLOCK: &str = "echo +0 > ~/clock; \
    LD_PRELOAD='/usr/$LIB/faketime/libfaketime.so.1' FAKETIME_NO_CACHE=1 \
    FAKETIME_TIMESTAMP_FILE=$HOME/clock bazhen start";

/// `ssh` to `host` of the configuration the script made, with `options` before it.
fn ssh(options: &[&str], host: &str, line: &str) -> Res<Command> {
    let config = std::env::var("BZ_OTHER_SSH_CONFIG")
        .map_err(|_| "no other computer: run make test-real ARGS=computers")?;
    let mut command = Command::new("ssh");
    command.args(["-F", &config]).args(options).arg(host);
    if !line.is_empty() {
        command.arg(line);
    }
    Ok(command)
}

/// Runs `line` in the other computer's shell to its end.
fn there(line: &str) -> Res<Ran> {
    ran(&mut ssh(&[], "other", line)?, START, line)
}

/// As `there`, for a `line` that must pass: what it printed, past what `.bashrc` did.
fn done(line: &str) -> Res<String> {
    let ran = there(line)?;
    if ran.code != Some(0) {
        return Err(format!("{line}: {ran:?}").into());
    }
    let printed = ran.stdout.split_once('\n').map_or("", |(_, rest)| rest);
    Ok(printed.to_owned())
}

/// The other computer, named Mac, its Bazhen started afresh by `start` and stopped as the test ends.
struct Other;

impl Other {
    fn start(start: &str) -> Res<Self> {
        done("bazhen stop")?;
        done(start)?;
        let other = Self;
        let mut run = app(&fresh_id()?)?;
        let greeting = run.greeting()?;
        // Its store keeps the name from the first test on.
        if greeting.name.is_none() {
            run.ask()?;
            let forward = Forward::to(greeting.port)?;
            name_computer(&forward.via, &run.pass()?, "Mac")?;
        }
        run.hang_up()?;
        Ok(other)
    }
}

/// The command there, run over ssh for the app `id`.
fn app(id: &str) -> Res<RemoteApp> {
    RemoteApp::start(ssh(&[], "other", "bazhen remote app")?, id)
}

impl Drop for Other {
    fn drop(&mut self) {
        let _ = there("bazhen stop");
    }
}

/// `ssh -L` from a port of this computer's to the other's `port`.
struct Forward {
    ssh: Child,
    via: Via,
}

impl Forward {
    fn to(port: u16) -> Res<Self> {
        let [here] = port::free()?;
        let forward = format!("127.0.0.1:{here}:127.0.0.1:{port}");
        let options = ["-N", "-o", "ExitOnForwardFailure=yes", "-L", &forward];
        let ssh = ssh(&options, "other", "")?.stdin(Stdio::null()).spawn()?;
        let forward = Self {
            ssh,
            via: Via::Tcp(here),
        };
        wait_until("the forward to listen", || {
            Ok(forward.via.connect().is_ok())
        })?;
        Ok(forward)
    }

    fn get(&self, pass: Option<&str>) -> Res<Reply> {
        let headers: Vec<_> = pass
            .map(|pass| ("authorization", pass))
            .into_iter()
            .collect();
        request(&self.via, "GET", "/v1/state", &headers, b"")
    }

    fn status(&self, pass: Option<&str>) -> Res<u16> {
        Ok(self.get(pass)?.status)
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = bazhen_test_signal::signal(self.ssh.id(), Signal::TERM);
        let _ = bazhen_test_signal::end_within(&mut self.ssh, BOUND);
    }
}

/// The first pass of those `run` is given from now on that gets in by `forward`. A daemon that slept
/// past the time of the next pass sends it as it wakes, beside the one asked for, so an older one
/// may still be unread: the newest counts.
fn gets_in(run: &mut RemoteApp, forward: &Forward) -> Res<String> {
    loop {
        let pass = run.pass()?;
        if forward.status(Some(&pass))? == 200 {
            return Ok(pass);
        }
    }
}

/// How many `bazhen remote app` run there.
fn running() -> Res<usize> {
    let lines = done("ps -u other -o args=")?;
    Ok(lines
        .lines()
        .filter(|line| line.trim_end().ends_with("bazhen remote app") && !line.contains("bash"))
        .count())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_app_gets_in_over_ssh_by_its_passes_alone_until_it_is_removed_there_and_they_stand_nowhere() {
    bazhen_test_signal::require_sandbox().unwrap();
    let _other = Other::start("bazhen start").unwrap();
    let id = fresh_id().unwrap();
    let mut run = app(&id).unwrap();
    let greeting = run.greeting().unwrap();
    assert!(HostId::parse(greeting.daemon_id.as_str()).is_some());
    assert_eq!(
        (greeting.port, greeting.name.as_deref()),
        (7911, Some("Mac"))
    );
    run.ask().unwrap();
    let pass = run.pass().unwrap();
    let forward = Forward::to(greeting.port).unwrap();
    assert_eq!(
        [None, Some("Bearer no"), Some(&*pass)].map(|pass| forward.status(pass).unwrap()),
        [401, 401, 200]
    );
    // Its home, and what each of its processes was started with, read there and searched here, so
    // the search itself puts no pass there.
    let holds = |secret: &str| {
        done("find ~ -type f -exec cat {} +; cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2> /dev/null; bazhen doctor; bazhen devices")
            .unwrap()
            .contains(secret)
    };
    let bare = run.passes.first().unwrap().clone();
    assert_eq!([&*bare, &*id, "PC"].map(holds), [false, false, true]);
    let devices = done("bazhen devices").unwrap();
    // The last one paired: the tests before left theirs.
    let device = devices
        .split_whitespace()
        .rfind(|word| word.starts_with("dev_"));
    done(&format!("bazhen devices revoke {}", device.unwrap())).unwrap();
    assert_eq!(run.refusal().unwrap().code, "revoked");
    let (code, said) = run.ended().unwrap();
    assert_eq!((code, said.contains(&bare)), (Some(1), false));
    assert_eq!(forward.status(Some(&pass)).unwrap(), 401);
    let mut again = app(&id).unwrap();
    again.greeting().unwrap();
    again.ask().unwrap();
    assert_eq!(again.refusal().unwrap().code, "revoked");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_key_held_to_one_command_gets_no_greeting_and_no_pass() {
    bazhen_test_signal::require_sandbox().unwrap();
    let _other = Other::start("bazhen start").unwrap();
    let held = ssh(&[], "other-held", "bazhen remote app").unwrap();
    let mut run = RemoteApp::start(held, &fresh_id().unwrap()).unwrap();
    assert_eq!(run.refusal().unwrap().code, "held_key");
    assert_eq!(run.ended().unwrap().0, Some(1));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_command_there_ends_as_ssh_is_killed_here() {
    bazhen_test_signal::require_sandbox().unwrap();
    let _other = Other::start("bazhen start").unwrap();
    let mut run = app(&fresh_id().unwrap()).unwrap();
    run.greeting().unwrap();
    run.ask().unwrap();
    run.pass().unwrap();
    assert_eq!(running().unwrap(), 1);
    bazhen_test_signal::signal(run.pid(), Signal::KILL).unwrap();
    assert_eq!(run.ended().unwrap().0, None);
    wait_until("the command there to end", || Ok(running()? == 0)).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_app_gets_in_again_at_once_after_the_other_computer_slept_past_its_pass() {
    bazhen_test_signal::require_sandbox().unwrap();
    let _other = Other::start(ON_A_CLOCK).unwrap();
    let mut run = app(&fresh_id().unwrap()).unwrap();
    let port = run.greeting().unwrap().port;
    let forward = Forward::to(port).unwrap();
    run.ask().unwrap();
    let first = run.pass().unwrap();
    assert_eq!(forward.status(Some(&first)).unwrap(), 200);

    // This computer is awake first: it asks while the other still sleeps.
    there::sleeps("+11m").unwrap();
    run.ask().unwrap();
    let asked = std::thread::scope(|scope| {
        let asked = scope.spawn(|| forward.status(Some(&first)));
        there::wakes().unwrap();
        asked.join().unwrap().unwrap()
    });
    assert_eq!(asked, 401);
    let second = gets_in(&mut run, &forward).unwrap();

    // The other is awake first: this one asks afterwards.
    there::sleeps("+22m").unwrap();
    there::wakes().unwrap();
    assert_eq!(forward.status(Some(&second)).unwrap(), 401);
    run.ask().unwrap();
    gets_in(&mut run, &forward).unwrap();
}

/// The other computer's sleep. Its processes are another user's, so this test binary stops and
/// continues them from there, run by that user.
mod there {
    use std::path::Path;

    use super::{Res, Signal, done};

    /// Says, to this binary run there, what it is to do.
    const ROLE: &str = "BZ_OTHER_ROLE";

    /// Stops the other computer's Bazhen, and moves its clock by `clock` from the true time.
    pub(super) fn sleeps(clock: &str) -> Res<()> {
        acts("stop")?;
        done(&format!("echo {clock} > ~/clock")).map(drop)
    }

    pub(super) fn wakes() -> Res<()> {
        acts("continue")
    }

    fn acts(role: &str) -> Res<()> {
        let programs = std::env::var("BZ_OTHER_PROGRAMS")?;
        let binary = Path::new(&programs).join("there");
        if !binary.exists() {
            std::fs::copy(std::env::current_exe()?, &binary)?;
        }
        let said = done(&format!(
            "{ROLE}={role} {} --exact --ignored computers::there::stops_or_continues_bazhen",
            binary.display()
        ))?;
        if said.contains("1 passed") {
            Ok(())
        } else {
            Err(format!("nothing was told to {role}: {said}").into())
        }
    }

    /// The pids of this user's processes that run a program of `dir`, but this one.
    fn running_from(dir: &Path) -> Res<Vec<u32>> {
        let mut pids = Vec::new();
        for entry in std::fs::read_dir("/proc")?.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
                continue;
            };
            // Another user's program can't be read.
            let program = std::fs::read_link(entry.path().join("exe"));
            if pid != std::process::id() && program.is_ok_and(|program| program.starts_with(dir)) {
                pids.push(pid);
            }
        }
        Ok(pids)
    }

    /// Not a test of its own: what `acts` runs there.
    #[test]
    #[ignore = "signals processes; runs in make test-real ARGS=rust"]
    fn stops_or_continues_bazhen() {
        bazhen_test_signal::require_sandbox().unwrap();
        let signal = match std::env::var(ROLE).unwrap().as_str() {
            "stop" => Signal::STOP,
            "continue" => Signal::CONT,
            other => panic!("no role {other}"),
        };
        let programs = std::env::current_exe().unwrap();
        let pids = running_from(&programs.parent().unwrap().join("release")).unwrap();
        // The daemon and the command.
        assert_eq!(pids.len(), 2, "{pids:?}");
        for pid in pids {
            bazhen_test_signal::signal(pid, signal).unwrap();
        }
    }
}
