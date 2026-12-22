//! The holder's socket, through the built binary: where it binds, who it serves, and how it ends.

use std::io::{Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use bazhen_holder::start_time;
use bazhen_holder_proto::body::{
    ErrorBody, Generation, HelloReply, HelloRequest, Offset, SubscribeFrom, SubscribeRequest,
    VersionText, Versions,
};
use bazhen_holder_proto::{FrameDecoder, Reply, Request, RequestId, reply_decoder};
use rustix::process::{Pid, Signal};

use super::{DEADLINE, HOLDER_CPU_SECONDS, Home, Result, Start, Started, home, spawn, spec, sweep};

mod memory;
mod paste;
mod program;
mod respawn;
mod verbs;
mod views;

/// A `holder/1` client, as the daemon would be one.
struct Client {
    stream: UnixStream,
    decoder: FrameDecoder<Reply>,
    next_id: u32,
    /// The `Home` the socket is in, whose environment a respawned child gets.
    home: std::path::PathBuf,
}

impl Client {
    fn connect(path: &Path) -> Result<Self> {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(DEADLINE))?;
        Ok(Self {
            stream,
            decoder: reply_decoder(),
            next_id: 0,
            home: path.parent().unwrap_or(path).to_owned(),
        })
    }

    fn id(&mut self) -> RequestId {
        self.next_id += 1;
        RequestId(self.next_id)
    }

    fn send(&mut self, request: &Request) -> Result<()> {
        self.stream.write_all(&request.encode()?)?;
        Ok(())
    }

    /// The next frame, or `None` once the holder has hung up.
    fn next(&mut self) -> Result<Option<Reply>> {
        let mut chunk = vec![0u8; 1 << 16];
        loop {
            if let Some(reply) = self.decoder.next_frame()? {
                return Ok(Some(reply));
            }
            match self.stream.read(&mut chunk)? {
                0 => return Ok(None),
                n => self.decoder.push(chunk.get(..n).unwrap_or_default()),
            }
        }
    }

    fn reply(&mut self) -> Result<Reply> {
        self.next()?.ok_or_else(|| "the holder hung up".into())
    }

    fn hello_with(&mut self, protocol: Versions, writer: bool) -> Result<Reply> {
        let id = self.id();
        let body = HelloRequest {
            protocol,
            writer: Some(writer),
        };
        self.send(&Request::Hello { id, body })?;
        self.reply()
    }

    fn hello(&mut self, writer: bool) -> Result<HelloReply> {
        match self.hello_with(Versions::spoken(), writer)? {
            Reply::Hello { body, .. } => Ok(body),
            other => Err(format!("hello was answered {other:?}").into()),
        }
    }

    /// The error a request was answered with.
    fn refused(&mut self, request: &Request) -> Result<ErrorBody> {
        self.send(request)?;
        match self.reply()? {
            Reply::Error { id, body } if id == request.id() => Ok(body),
            other => Err(format!("{request:?} was answered {other:?}").into()),
        }
    }

    /// Whether the holder hangs up with nothing more to say.
    fn hangs_up(&mut self) -> Result<bool> {
        Ok(self.next()?.is_none())
    }
}

/// A holder serving `argv`, once it has said `ready`, and its socket's path.
fn serving(home: &Home, argv: &[&str]) -> Result<(Started, std::path::PathBuf)> {
    serving_with(home, argv, &Start::default())
}

/// The CPU a debug holder spends moving a flood, in milliseconds a megabyte, on a macOS runner,
/// where it costs the most: the dearest of the floods measured there (the 50 MB, 20 MiB and 8 MB
/// floods below cost 72, 76 and 61), rounded up. To measure it again, have a flood test print the
/// holder's `ps -o time= -p <pid>` at its end, with its cap lifted, on macOS CI.
const FLOOD_CPU_MS_PER_MB: u64 = 80;

/// How many times its measured cost a holder's cap allows. A macOS runner that took 2.3 times as
/// long as usual over its job charged a flood's holder 2.8 times its cost.
const CPU_MARGIN: u64 = 5;

/// A holder for a flood of `bytes`: see `measured_at`.
fn flooding(bytes: u64) -> Start<'static> {
    measured_at(
        bytes
            .saturating_mul(FLOOD_CPU_MS_PER_MB)
            .div_ceil(1_000_000),
    )
}

/// A holder for a test whose holder was measured to use `ms` CPU milliseconds at the most, capped
/// at `HOLDER_CPU_SECONDS + ⌈CPU_MARGIN × ms / 1000⌉`: the CPU any holder gets, and the margin
/// times the measured cost, in whole seconds as `ulimit -t` takes them. The cap is what ends a
/// holder that spins without moving its output, which `why` then names: `SIGXCPU` on macOS, and
/// `SIGKILL` on Linux, which sends that when the soft limit is the hard one, as `ulimit -t` sets
/// them.
fn measured_at(ms: u64) -> Start<'static> {
    let seconds = u32::try_from(ms.saturating_mul(CPU_MARGIN).div_ceil(1000)).unwrap_or(u32::MAX);
    Start {
        cpu_seconds: Some(HOLDER_CPU_SECONDS.saturating_add(seconds)),
        ..Start::default()
    }
}

/// How a holder that dropped a connection stands, and what it logged, for the test's failure.
/// A holder its CPU cap ended hangs up before it can be seen to have ended, so this waits for it.
fn why(holder: &mut Started, socket: &Path) -> String {
    let state = holder.end(DEADLINE);
    let log = std::fs::read_to_string(socket.with_extension("log")).unwrap_or_default();
    format!("the holder {state}; its log:\n{log}")
}

fn serving_with(
    home: &Home,
    argv: &[&str],
    how: &Start<'_>,
) -> Result<(Started, std::path::PathBuf)> {
    let mut holder = spawn(&spec(home, argv, |_| {}), how)?;
    let line = holder.first_line()?;
    if line != "ready\n" {
        return Err(format!("the holder said {line:?}").into());
    }
    Ok((holder, home.join("t1.sock")))
}

/// Connects once `path` takes connections, before `DEADLINE`.
fn connect_by(path: &Path, deadline: Instant) -> Result<Client> {
    loop {
        match Client::connect(path) {
            Ok(client) => return Ok(client),
            Err(e) if Instant::now() >= deadline => return Err(e),
            // Something else binds it: there is nothing to wait on but the file.
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

fn pid(raw: u64) -> Result<Pid> {
    Pid::from_raw(i32::try_from(raw)?).ok_or_else(|| "not a pid".into())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_ready_once_its_socket_takes_connections_that_only_its_user_may_make() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("bound").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    UnixStream::connect(&socket).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_directory_others_may_enter_with_exit_6_writing_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("open-dir").unwrap();
    std::fs::set_permissions(&*home, std::fs::Permissions::from_mode(0o750)).unwrap();
    let how = Start {
        stderr: true,
        ..Start::default()
    };
    let mut holder = spawn(&spec(&home, &["sleep", "30"], |_| {}), &how).unwrap();
    let (code, stderr) = holder.exit().unwrap();
    assert_eq!(code, Some(6), "{stderr}");
    assert!(stderr.contains("private"), "{stderr}");
    assert_eq!(std::fs::read_dir(&*home).unwrap().count(), 0);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_second_holder_for_a_terminal_exits_7_and_the_first_keeps_its_socket() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("twice").unwrap();
    let (_first, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let how = Start {
        stderr: true,
        ..Start::default()
    };
    let mut second = spawn(&spec(&home, &["sleep", "30"], |_| {}), &how).unwrap();
    let (code, stderr) = second.exit().unwrap();
    assert_eq!(code, Some(7), "{stderr}");
    UnixStream::connect(&socket).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_socket_path_that_is_relative_or_too_long_with_exit_2() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("path").unwrap();
    let long = format!("/tmp/{}.sock", "a".repeat(100));
    for socket in ["t1.sock".to_owned(), long] {
        let bytes = spec(&home, &["sleep", "30"], |s| {
            s["socket"] = socket.clone().into();
        });
        let mut holder = spawn(&bytes, &Start::default()).unwrap();
        assert_eq!(holder.exit().unwrap().0, Some(2), "{socket}");
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn replaces_a_dead_holders_socket() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("stale").unwrap();
    drop(UnixListener::bind(home.join("t1.sock")).unwrap());
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    UnixStream::connect(&socket).unwrap();
}

/// The holder binds under a umask of its own; the child must get the spawner's back.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn the_child_gets_the_spawners_umask() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("umask").unwrap();
    let report = home.join("umask");
    let script = format!("umask > {}; exec sleep 30", report.display());
    let how = Start {
        prelude: "umask 027 &&",
        ..Start::default()
    };
    let mut holder = spawn(&spec(&home, &["sh", "-c", &script], |_| {}), &how).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    super::wait_for_file(&report, |t| t.ends_with('\n')).unwrap();
    assert_eq!(std::fs::read_to_string(&report).unwrap().trim(), "0027");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_program_that_cant_start_leaves_no_socket_behind() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("no-program").unwrap();
    let mut holder = spawn(
        &spec(&home, &["/nonexistent/program"], |_| {}),
        &Start::default(),
    )
    .unwrap();
    assert_eq!(holder.exit().unwrap().0, Some(1));
    assert!(!home.join("t1.sock").exists());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_ready_only_once_its_socket_answers_with_who_it_is() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("hello").unwrap();
    // exec keeps a process's start, so the holder's predates its child's by a second at least,
    // and a mix-up of the two shows.
    let how = Start {
        prelude: "sleep 1 &&",
        ..Start::default()
    };
    let mut holder = spawn(&spec(&home, &["sleep", "30"], |_| {}), &how).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    let socket = home.join("t1.sock");
    let hello = Client::connect(&socket).unwrap().hello(true).unwrap();
    assert_eq!(hello.terminal_id.as_str(), "t1");
    assert_eq!(hello.holder_pid.get(), u64::from(holder.pid));
    let holder_start = start_time::of(holder.pid().unwrap()).unwrap();
    assert_eq!(hello.holder_start, holder_start);
    let child = pid(hello.child_pid.get()).unwrap();
    assert_eq!(rustix::process::getsid(Some(child)).unwrap(), child);
    assert_eq!(hello.child_start, start_time::of(child).unwrap());
    assert!(hello.child_start > hello.holder_start);
    assert_eq!(hello.exit, None);
    assert_eq!(hello.offset.get(), 0);
    assert_eq!((hello.size.cols.get(), hello.size.rows.get()), (80, 24));
    assert_eq!(hello.sized, Some(false));
    assert!(hello.writer);
    assert_eq!(hello.version.as_str(), "1.8");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_the_writer_slot_to_one_connection_at_a_time() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("writer").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut first = Client::connect(&socket).unwrap();
    assert!(first.hello(true).unwrap().writer);
    assert!(
        !Client::connect(&socket)
            .unwrap()
            .hello(true)
            .unwrap()
            .writer
    );
    assert!(
        !Client::connect(&socket)
            .unwrap()
            .hello(false)
            .unwrap()
            .writer
    );
    drop(first);
    let deadline = Instant::now() + DEADLINE;
    while !Client::connect(&socket)
        .unwrap()
        .hello(true)
        .unwrap()
        .writer
    {
        assert!(Instant::now() < deadline, "the slot was never freed");
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_nothing_before_hello_and_no_second_hello() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("order").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut early = Client::connect(&socket).unwrap();
    let close = Request::Close { id: RequestId(7) };
    assert_eq!(early.refused(&close).unwrap().code, "invalid");
    assert!(early.hangs_up().unwrap());
    let mut twice = Client::connect(&socket).unwrap();
    twice.hello(false).unwrap();
    let again = twice.hello_with(Versions::spoken(), false).unwrap();
    assert!(matches!(again, Reply::Error { body, .. } if body.code == "invalid"));
    assert!(twice.hangs_up().unwrap());
    Client::connect(&socket).unwrap().hello(false).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_client_it_shares_no_major_with_the_versions_it_speaks() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("major").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    let theirs = Versions::new(vec![VersionText::new("99.0").unwrap()]).unwrap();
    match client.hello_with(theirs, false).unwrap() {
        Reply::Error { body, .. } => {
            assert_eq!(body.code, "no-shared-version");
            assert_eq!(body.protocol, Some(Versions::spoken()));
        }
        other => panic!("answered {other:?}"),
    }
    assert!(client.hangs_up().unwrap());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_a_request_it_does_not_know() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("unknown").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    // A request type in the requests' range that this build doesn't know: length 5, type 0x2a,
    // request id 6.
    let frame = [&5u32.to_be_bytes()[..], &[0x2a], &6u32.to_be_bytes()].concat();
    client.stream.write_all(&frame).unwrap();
    match client.reply().unwrap() {
        Reply::Error { body, .. } => {
            assert_eq!(
                (body.request.as_str(), body.code.as_str()),
                ("0x2a", "unknown-request")
            );
        }
        other => panic!("answered {other:?}"),
    }
    client.hello_with(Versions::spoken(), false).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_malformed_frame_ends_only_its_own_connection() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("malformed").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut good = Client::connect(&socket).unwrap();
    good.hello(false).unwrap();
    let mut bad = Client::connect(&socket).unwrap();
    bad.hello(false).unwrap();
    bad.stream.write_all(&u32::MAX.to_be_bytes()).unwrap();
    assert!(bad.hangs_up().unwrap());
    let mut gone = Client::connect(&socket).unwrap();
    gone.send(&Request::Close { id: RequestId(1) }).unwrap();
    drop(gone);
    let answer = good.refused(&refused_request(9).unwrap()).unwrap();
    assert_eq!(answer.code, "stale-generation");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn close_answers_ok_ends_the_child_removes_the_socket_and_exits_0() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("close").unwrap();
    let (mut holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    let hello = client.hello(false).unwrap();
    let child = pid(hello.child_pid.get()).unwrap();
    client.send(&Request::Close { id: RequestId(3) }).unwrap();
    assert!(matches!(
        client.reply().unwrap(),
        Reply::Ok {
            id: RequestId(3),
            ..
        }
    ));
    assert!(matches!(client.reply().unwrap(), Reply::Exited(_)));
    assert!(client.hangs_up().unwrap());
    let (code, _) = holder.exit().unwrap();
    assert_eq!(code, Some(0));
    assert!(!socket.exists(), "the socket is still there");
    assert!(matches!(
        start_time::of(child),
        Err(start_time::StartTimeError::Absent(_))
    ));
    assert!(home.join("t1.lock").exists());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_closing_holder_binds_no_socket_again_though_told_to() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("closing-rebind").unwrap();
    // A child that ignores the hang-up keeps the close going until its kill, a grace later.
    let (mut holder, socket) = serving(&home, &["sh", "-c", IGNORES_THE_HANGUP]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    client.send(&Request::Close { id: RequestId(3) }).unwrap();
    assert!(matches!(
        client.reply().unwrap(),
        Reply::Ok {
            id: RequestId(3),
            ..
        }
    ));
    bazhen_test_signal::signal(holder.pid, Signal::USR1).unwrap();
    holder.exit().unwrap();
    // Nothing removes a socket bound after the close began, so one would outlive the holder.
    assert!(
        !socket.exists(),
        "the socket was bound again while the holder closed"
    );
}

/// A child that ignores `SIGHUP`, says `armed`, then reads its terminal, which ends once the
/// terminal is gone: so a holder killed before its close kills the child still ends it.
const IGNORES_THE_HANGUP: &str = "trap '' HUP; echo armed; read _";

/// A child that leaves a job behind in a group of its own, which ignores `SIGHUP` and writes its
/// pid to the file named by `$0`, then exits. The job runs until that file is gone, or for 30 s,
/// so a test ends what it left by letting its `Home` go rather than by signalling a pid that may
/// be another process's by then.
const LEAVES_A_STRAGGLER: &str = r#"set -m; (trap '' HUP; exec sh -c 'echo $$ > "$1"; i=0
    while [ -e "$1" ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done' sh "$0") & exit 0"#;

/// The straggler's pid, once it has written it.
fn straggler(path: &Path) -> Result<Pid> {
    let text = super::wait_for_file(path, |text| text.ends_with('\n'))?;
    pid(text.trim().parse()?)
}

/// Whether `pid` has died: gone, or a zombie its new parent hasn't reaped yet.
fn gone(pid: Pid) -> bool {
    let raw = u32::try_from(pid.as_raw_nonzero().get()).unwrap_or_default();
    rustix::process::test_kill_process(pid).is_err()
        || super::ps("state=", raw).is_some_and(|state| state.starts_with('Z'))
}

/// Waits, for at most `DEADLINE`, until `pid` has died.
fn wait_gone(pid: Pid) -> Result<()> {
    let deadline = Instant::now() + DEADLINE;
    while !gone(pid) {
        if Instant::now() >= deadline {
            return Err(format!("{} still runs", pid.as_raw_nonzero()).into());
        }
        // Not ours to wait on: init reaps it once it dies. This checks every 20 ms.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// A `hello` once the child's exit is published.
pub(super) fn exited_hello(socket: &Path) -> Result<HelloReply> {
    exited_in(socket, None)
}

/// How long a wait for an exit reads nothing before it gives up: far past any child the tests run,
/// even a flood on a loaded runner, so only a holder that has stopped reaches it.
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// A `hello` once the exit of `generation`'s child, or of any, is published. It waits for the
/// `exited` the holder sends every connection past `hello`, rather than asking again: a
/// connection asking in a loop takes the holder's turns from the child's output. A new connection
/// may be answered before a respawn sent on another reaches the holder; the `respawned` and the
/// new generation's `exited` then follow.
pub(super) fn exited_in(socket: &Path, generation: Option<u64>) -> Result<HelloReply> {
    let wanted = |g: u64| generation.is_none_or(|wanted| wanted == g);
    let mut watcher = Client::connect(socket)?;
    watcher.stream.set_read_timeout(Some(EXIT_WAIT))?;
    let hello = watcher.hello(false)?;
    if hello.exit.is_some() && wanted(hello.generation.get()) {
        return Ok(hello);
    }
    loop {
        match watcher.next() {
            Ok(Some(Reply::Exited(exited))) if wanted(exited.generation.get()) => break,
            Ok(Some(_)) => {}
            Ok(None) => return Err("the child never exited: the holder hung up".into()),
            Err(e) => return Err(format!("the child never exited: {e}").into()),
        }
    }
    Client::connect(socket)?.hello(false)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_close_ends_what_the_child_left_running_before_the_holder_exits() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("straggler").unwrap();
    let file = home.join("straggler");
    let argv = ["sh", "-c", LEAVES_A_STRAGGLER, file.to_str().unwrap()];
    let (mut holder, socket) = serving(&home, &argv).unwrap();
    let left = straggler(&file).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    exited_hello(&socket).unwrap();
    assert!(!gone(left));
    client.send(&Request::Close { id: RequestId(1) }).unwrap();
    let (code, _) = holder.exit().unwrap();
    let ended = gone(left);
    assert_eq!(code, Some(0));
    assert!(
        ended,
        "the holder exited with its child's job still running"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn binds_its_socket_again_on_sigusr1_and_unprompted() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("rebind").unwrap();
    let (holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    std::fs::remove_file(&socket).unwrap();
    bazhen_test_signal::signal(holder.pid, Signal::USR1).unwrap();
    let signalled = Instant::now();
    connect_by(&socket, signalled + DEADLINE)
        .unwrap()
        .hello(false)
        .unwrap();
    assert!(signalled.elapsed() < bazhen_holder::socket::RECHECK_EVERY);
    std::fs::remove_file(&socket).unwrap();
    let removed = Instant::now();
    let unprompted = removed + bazhen_holder::socket::RECHECK_EVERY + DEADLINE;
    connect_by(&socket, unprompted)
        .unwrap()
        .hello(false)
        .unwrap();
}

/// How long a holder woken by `SIGUSR1` is left before it is looked at: well past the 2
/// CPU-seconds a test's holder gets, so one that spins on a wake-up it never drained dies of
/// `SIGXCPU` first. The time is what this measures, so it is waited out.
const IDLE_FOR: std::time::Duration = std::time::Duration::from_secs(5);

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_holder_woken_by_sigusr1_goes_idle_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("woken").unwrap();
    let (mut holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    bazhen_test_signal::signal(holder.pid, Signal::USR1).unwrap();
    std::thread::sleep(IDLE_FOR);
    assert_eq!(holder.state(), "still runs");
    Client::connect(&socket).unwrap().hello(false).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_storm_of_sigusr1_during_a_flood_loses_no_output() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("storm").unwrap();
    let flood: u64 = 20 << 20;
    let count = format!("-c{flood}");
    let (mut holder, socket) =
        serving_with(&home, &["head", &count, "/dev/zero"], &flooding(flood)).unwrap();
    for _ in 0..500 {
        bazhen_test_signal::signal(holder.pid, Signal::USR1).unwrap();
    }
    let hello = match exited_hello(&socket) {
        Ok(hello) => hello,
        Err(error) => panic!("{error}; {}", why(&mut holder, &socket)),
    };
    assert_eq!(hello.offset.get(), flood);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn makes_room_for_a_new_connection_when_every_one_is_in_use() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("full").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut silent: Vec<Client> = (0..bazhen_holder::server::MAX_CONNECTIONS)
        .map(|_| Client::connect(&socket).unwrap())
        .collect();
    past_grace();
    Client::connect(&socket).unwrap().hello(false).unwrap();
    assert!(
        silent.remove(0).hangs_up().unwrap(),
        "the oldest wasn't replaced"
    );
}

/// A request the holder always refuses, `stale-generation`, and that changes nothing: a subscribe
/// from a generation the holder hasn't reached.
fn refused_request(id: u32) -> Result<Request> {
    let from = SubscribeFrom {
        generation: Generation::new(1 << 20)?,
        offset: Offset::new(0)?,
    };
    Ok(Request::Subscribe {
        id: RequestId(id),
        body: SubscribeRequest { from: Some(from) },
    })
}

/// `count` requests the holder refuses, in one write.
fn refused_requests(count: u32) -> Vec<u8> {
    (1..=count)
        .flat_map(|id| {
            refused_request(id)
                .and_then(|request| Ok(request.encode()?))
                .unwrap_or_default()
        })
        .collect()
}

/// Waits out the grace that keeps a new connection from being replaced: connections opened
/// before this may then be. Nothing to wait on but the time.
fn past_grace() {
    std::thread::sleep(bazhen_holder::server::NEW_GRACE * 2);
}

/// Enough requests that their answers fill the holder's raised send buffer and the queue's mark
/// five times over, so the holder stops reading them and their peer is stuck, on any OS.
fn flood_of_requests() -> Result<u32> {
    let answers = 5 * (bazhen_holder::socket::SEND_BUFFER + bazhen_holder::conn::QUEUE_MARK);
    // Each answer is about 100 bytes; counting 90 errs towards more of them.
    Ok(u32::try_from(answers / 90)?)
}

/// Requests being written to the holder from a thread, a thousand at a time, which a holder that
/// stops reading leaves blocked: how many thousand it has written, and how it ended, once it has.
struct Writing {
    thread: std::thread::JoinHandle<()>,
    written: Arc<AtomicU32>,
    ended: Arc<OnceLock<String>>,
}

/// Writes `count` requests to the holder behind `client`.
fn write_behind(client: &Client, count: u32) -> Result<Writing> {
    let mut stream = client.stream.try_clone()?;
    let written = Arc::new(AtomicU32::new(0));
    let ended = Arc::new(OnceLock::new());
    let (counted, ending) = (Arc::clone(&written), Arc::clone(&ended));
    let thread = std::thread::spawn(move || {
        let wrote = (0..count.div_ceil(1000)).try_for_each(|_| {
            stream.write_all(&refused_requests(1000))?;
            counted.fetch_add(1, Ordering::Relaxed);
            Ok::<(), std::io::Error>(())
        });
        let how = match wrote {
            Ok(()) => "the holder read every request: its peer wasn't stuck".to_owned(),
            Err(error) => format!("a write failed, the holder having dropped its peer: {error}"),
        };
        let _ = ending.set(how);
    });
    Ok(Writing {
        thread,
        written,
        ended,
    })
}

impl Writing {
    /// When the writer last moved, and how many thousand it had written, once it has stood still
    /// for half of `STUCK_TO_EVICT`: about when the holder began to count its peer as stuck. The
    /// holder starts that clock at the first write that finds the peer's buffer full
    /// (`Connection::stuck_since`), and stops reading the peer's requests once their queued
    /// answers reach `QUEUE_MARK`, which can come first. So the writer can stop for good before
    /// the clock starts, by as long as the holder takes to write the queue it has into that
    /// buffer: tens of milliseconds, within the half of `STUCK_TO_EVICT` a test waits past it.
    /// Errs if the writer ended, or still moves at `DEADLINE`. Nothing tells when the writer will
    /// move again but the time.
    fn stopped(&self) -> Result<(Instant, u32)> {
        let still_for = bazhen_holder::server::STUCK_TO_EVICT / 2;
        let give_up = Instant::now() + DEADLINE;
        let mut last = (Instant::now(), self.written());
        loop {
            self.writes()?;
            let now = Instant::now();
            let written = self.written();
            if written != last.1 {
                last = (now, written);
            } else if now.duration_since(last.0) >= still_for {
                return Ok(last);
            }
            if now >= give_up {
                return Err(format!("the writer still moved after {DEADLINE:?}").into());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Waits until the holder has counted its peer as stuck for `stuck`, from when the writer
    /// `stopped`, and the writer hasn't moved since. A writer that moves again wasn't stopped,
    /// as when the holder was off the CPU for half of `STUCK_TO_EVICT`, and the wait starts over.
    fn stuck_for(&self, stuck: std::time::Duration) -> Result<()> {
        let give_up = Instant::now() + DEADLINE;
        loop {
            let (since, written) = self.stopped()?;
            std::thread::sleep((since + stuck).saturating_duration_since(Instant::now()));
            self.writes()?;
            if self.written() == written {
                return Ok(());
            }
            if Instant::now() >= give_up {
                return Err(format!("the writer still moved after {DEADLINE:?}").into());
            }
        }
    }

    fn written(&self) -> u32 {
        self.written.load(Ordering::Relaxed)
    }

    /// Errs, saying how, if the writer has ended.
    fn writes(&self) -> Result<()> {
        match self.ended.get() {
            Some(how) => Err(format!("the writer ended: {how}").into()),
            None => Ok(()),
        }
    }

    fn join(self) -> std::thread::Result<()> {
        self.thread.join()
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_request_whose_body_fails_is_answered_invalid_and_its_connection_hung_up() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("bad-body").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    // A subscribe, type 0x40, id 4, whose body isn't JSON.
    let frame = [&6u32.to_be_bytes()[..], &[0x40], &4u32.to_be_bytes(), b"{"].concat();
    client.stream.write_all(&frame).unwrap();
    match client.reply().unwrap() {
        Reply::Error { id, body } => {
            assert_eq!((id, body.code.as_str()), (RequestId(4), "invalid"));
        }
        other => panic!("answered {other:?}"),
    }
    assert!(client.hangs_up().unwrap());
    Client::connect(&socket).unwrap().hello(false).unwrap();
}

/// Out of fds, an accept fails; the holder pauses accepting for a second and then serves on,
/// idle, rather than spinning: under `ulimit -t 2` a spinning holder dies within the window.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_failed_accept_pauses_accepting_and_leaves_the_holder_idle() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("emfile").unwrap();
    let how = Start {
        prelude: "ulimit -n 20 &&",
        ..Start::default()
    };
    let mut holder = spawn(&spec(&home, &["sleep", "30"], |_| {}), &how).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    let socket = home.join("t1.sock");
    let crowd: Vec<UnixStream> = (0..15)
        .map(|_| UnixStream::connect(&socket).unwrap())
        .collect();
    // Kept open meanwhile, so the holder stays out of descriptors with connections waiting: one
    // that retried at once instead of pausing would spin.
    let window = Instant::now() + std::time::Duration::from_secs(4);
    while Instant::now() < window {
        // The holder is only being watched here; there is nothing to wait on.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    drop(crowd);
    assert!(
        start_time::of(holder.pid().unwrap()).is_ok(),
        "the holder died, of SIGXCPU if it spun"
    );
    Client::connect(&socket).unwrap().hello(false).unwrap();
}

/// A writer that pipelines requests, reads nothing and goes is dropped by a failed write, not
/// by its read; its slot must still be freed.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn frees_the_writer_slot_of_a_connection_dropped_by_a_failed_write() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("writer-gone").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut writer = Client::connect(&socket).unwrap();
    assert!(writer.hello(true).unwrap().writer);
    // Kept open as the writer goes: a reader that may still send must not keep the slot.
    let mut reader = Client::connect(&socket).unwrap();
    assert!(!reader.hello(false).unwrap().writer);
    writer.stream.write_all(&refused_requests(4000)).unwrap();
    drop(writer);
    let deadline = Instant::now() + DEADLINE;
    while !Client::connect(&socket)
        .unwrap()
        .hello(true)
        .unwrap()
        .writer
    {
        assert!(Instant::now() < deadline, "the slot was never freed");
    }
}

/// Requests read past the mark wait for their peer to read, and are then all answered, in order.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_every_pipelined_request_in_order_past_the_mark() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("waited").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    let count = 4000;
    client.stream.write_all(&refused_requests(count)).unwrap();
    for id in 1..=count {
        match client.reply().unwrap() {
            Reply::Error { id: got, .. } => assert_eq!(got, RequestId(id)),
            other => panic!("answered {other:?}"),
        }
    }
}

/// A closed holder keeps the terminal's lock until it exits, so no second holder starts a child
/// for the terminal while the first one's may still run.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_closing_holder_keeps_the_terminal_until_its_child_has_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("closing").unwrap();
    let argv = ["sh", "-c", IGNORES_THE_HANGUP];
    let (mut holder, socket) = serving(&home, &argv).unwrap();
    // The child's output says its trap is set; a close before that would end it at once.
    let deadline = Instant::now() + DEADLINE;
    let mut client = loop {
        let mut client = Client::connect(&socket).unwrap();
        if client.hello(false).unwrap().offset.get() > 0 {
            break client;
        }
        assert!(Instant::now() < deadline, "the child never armed its trap");
    };
    client.send(&Request::Close { id: RequestId(1) }).unwrap();
    assert!(matches!(client.reply().unwrap(), Reply::Ok { .. }));
    let mut second = spawn(&spec(&home, &["sleep", "30"], |_| {}), &Start::default()).unwrap();
    assert_eq!(second.exit().unwrap().0, Some(7));
    assert_eq!(holder.exit().unwrap().0, Some(0));
}

/// With every connection open and reading, a new one still gets in: it replaces the oldest that
/// doesn't hold the writer slot, so no one can lock the daemon out.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_full_holder_of_healthy_connections_still_takes_a_new_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("healthy").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut open: Vec<Client> = (0..bazhen_holder::server::MAX_CONNECTIONS)
        .map(|n| {
            let mut client = Client::connect(&socket).unwrap();
            client.hello(n == 0).unwrap();
            client
        })
        .collect();
    past_grace();
    Client::connect(&socket).unwrap().hello(false).unwrap();
    let mut writer = open.remove(0);
    assert!(
        open.remove(0).hangs_up().unwrap(),
        "the oldest non-writer stayed"
    );
    let answer = writer.refused(&refused_request(9).unwrap()).unwrap();
    assert_eq!(answer.code, "stale-generation");
}

/// A spawner that left `SIGCHLD` and `SIGUSR1` blocked mustn't leave the holder deaf to either.
/// The child leaves the terminal held open as it exits, so only `SIGCHLD` can tell the holder.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hears_its_signals_though_the_spawner_blocked_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("blocked").unwrap();
    let how = Start {
        blocked_signals: true,
        ..Start::default()
    };
    // It exits once the holder is idle in its loop, not before `Holder::new` can reap it, and
    // leaves behind a process that survives its hang-up and keeps the terminal open (on Linux;
    // macOS revokes the terminal as its leader exits, which wakes the holder anyway), for 3 s at
    // most, and only while `held` exists.
    let held = home.join("held");
    let argv = [
        "sh",
        "-c",
        r#"(trap '' HUP; : > "$0"; i=0
            while [ -e "$0" ] && [ $i -lt 30 ]; do sleep 0.1; i=$((i+1)); done) &
        sleep 0.3; exit 0"#,
        held.to_str().unwrap(),
    ];
    let mut holder = spawn(&spec(&home, &argv, |_| {}), &how).unwrap();
    assert_eq!(holder.first_line().unwrap(), "ready\n");
    let socket = home.join("t1.sock");
    // Nothing connects meanwhile: a turn of the loop would reap the child whatever the signals.
    std::thread::sleep(std::time::Duration::from_secs(1));
    let hello = Client::connect(&socket).unwrap().hello(false).unwrap();
    assert!(
        hello.exit.is_some(),
        "the exit waited for something to wake the holder"
    );
    std::fs::remove_file(&socket).unwrap();
    bazhen_test_signal::signal(holder.pid, Signal::USR1).unwrap();
    let signalled = Instant::now();
    connect_by(&socket, signalled + DEADLINE).unwrap();
    let quick = bazhen_holder::socket::RECHECK_EVERY / 2;
    assert!(
        signalled.elapsed() < quick,
        "the rebind waited for its timer"
    );
}

/// A peer that has left its buffer full for over a second is the one a newcomer replaces, ahead
/// of the oldest connection.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_newcomer_replaces_the_peer_that_stopped_reading_first() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("stuck").unwrap();
    let (mut holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut open: Vec<Client> = (0..bazhen_holder::server::MAX_CONNECTIONS)
        .map(|n| {
            let mut client = Client::connect(&socket).unwrap();
            client.hello(n == 0).unwrap();
            client
        })
        .collect();
    let mut stuck = open.remove(5);
    let writing = write_behind(&stuck, flood_of_requests().unwrap()).unwrap();
    // Being stuck is what the holder measures; there is nothing to wait on but the time.
    writing
        .stuck_for(bazhen_holder::server::STUCK_TO_EVICT * 3 / 2)
        .unwrap();
    Client::connect(&socket).unwrap().hello(false).unwrap();
    let mut oldest = open.remove(1);
    let answer = match oldest.refused(&refused_request(9).unwrap()) {
        Ok(answer) => answer,
        Err(error) => panic!(
            "the oldest connection was dropped: {error}; {}",
            why(&mut holder, &socket)
        ),
    };
    assert_eq!(answer.code, "stale-generation");
    // Dropped, it ends in a reset or an end of stream, with its writer let go; kept, its reads
    // would only time out.
    loop {
        match stuck.next() {
            Ok(Some(reply)) => assert!(matches!(reply, Reply::Error { .. }), "sent {reply:?}"),
            Ok(None) => break,
            Err(error) => match error.downcast::<std::io::Error>() {
                Ok(io) if io.kind() == std::io::ErrorKind::ConnectionReset => break,
                Ok(io) => panic!("the stuck connection wasn't dropped: {io}"),
                Err(other) => panic!("the stuck connection sent something else: {other}"),
            },
        }
    }
    writing.join().unwrap();
}

/// A connection that never reads what it is owed holds up a close for a second at most.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_close_waits_for_a_reader_that_never_reads_for_a_second_at_most() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("flush").unwrap();
    let (mut holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut stuck = Client::connect(&socket).unwrap();
    stuck.hello(false).unwrap();
    let writing = write_behind(&stuck, flood_of_requests().unwrap()).unwrap();
    writing.stopped().unwrap();
    let mut closer = Client::connect(&socket).unwrap();
    closer.hello(false).unwrap();
    closer.send(&Request::Close { id: RequestId(1) }).unwrap();
    let asked = Instant::now();
    assert_eq!(holder.exit().unwrap().0, Some(0));
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(3),
        "the close waited {:?}",
        asked.elapsed()
    );
    drop(stuck);
    writing.join().unwrap();
}

impl Client {
    fn subscribe(&mut self, from: Option<(u64, u64)>) -> Result<Reply> {
        let id = self.id();
        let from = match from {
            Some((generation, offset)) => Some(bazhen_holder_proto::body::SubscribeFrom {
                generation: bazhen_holder_proto::body::Generation::new(generation)?,
                offset: bazhen_holder_proto::body::Offset::new(offset)?,
            }),
            None => None,
        };
        let body = bazhen_holder_proto::body::SubscribeRequest { from };
        self.send(&Request::Subscribe { id, body })?;
        self.reply()
    }

    /// The output and gaps sent until `exited`, which must come, keeping the output only if
    /// `keep`: a flood's is counted, and checked to be all zeros, instead.
    fn stream_to_exit_keeping(&mut self, keep: bool) -> Result<Stream> {
        self.stream_on_to_exit(
            Stream {
                zeros: true,
                ..Stream::default()
            },
            keep,
        )
    }

    /// As `stream_to_exit_keeping`, keeping the output, on from the output in `seen`, already
    /// read from offset 0.
    fn stream_to_exit_after(&mut self, seen: Vec<u8>) -> Result<Stream> {
        let end = seen.len() as u64;
        let stream = Stream {
            bytes: seen,
            end,
            zeros: true,
            ..Stream::default()
        };
        self.stream_on_to_exit(stream, true)
    }

    fn stream_on_to_exit(&mut self, mut stream: Stream, keep: bool) -> Result<Stream> {
        loop {
            match self.reply()? {
                Reply::Data { offset, bytes } => {
                    if offset.get() != stream.end {
                        return Err(
                            format!("data at {}, after {}", offset.get(), stream.end).into()
                        );
                    }
                    stream.end += bytes.len() as u64;
                    stream.received += bytes.len() as u64;
                    stream.zeros &= bytes.iter().all(|&b| b == 0);
                    if keep {
                        stream.bytes.extend_from_slice(&bytes);
                    }
                }
                Reply::Gap(gap) => {
                    if gap.from.get() != stream.end {
                        return Err(
                            format!("a gap from {}, after {}", gap.from.get(), stream.end).into(),
                        );
                    }
                    stream.gaps.push((gap.from.get(), gap.to.get()));
                    stream.end = gap.to.get();
                }
                Reply::Exited(_) => return Ok(stream),
                other => return Err(format!("sent {other:?}").into()),
            }
        }
    }
}

/// What a subscriber was sent: its output, the gaps in it, and the offset it reached.
#[derive(Debug, Default)]
struct Stream {
    bytes: Vec<u8>,
    received: u64,
    zeros: bool,
    gaps: Vec<(u64, u64)>,
    end: u64,
}

fn is_ok(reply: &Reply) -> bool {
    matches!(reply, Reply::Ok { body, .. } if body.request == "subscribe")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn streams_every_byte_of_the_childs_output_in_order_then_its_exit() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("seq").unwrap();
    // With `-onlcr` the terminal passes each newline on as it is: a BSD one whose output queue
    // fills between the carriage return it adds and the newline writes the carriage return again.
    // It waits to be told, once its terminal no longer echoes, so it can't exit, and its
    // `exited` go out, before the subscription.
    let script = "stty -onlcr -echo && echo R && read _ && seq 1 20000";
    let (_holder, socket) = serving(&home, &["sh", "-c", script]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    let seen = client.writer_after("R\n").unwrap();
    client.input(b"\n").unwrap();
    let stream = client.stream_to_exit_after(seen).unwrap();
    let expected: Vec<String> = (1..=20000).map(|n| n.to_string()).collect();
    let expected = "R\n".to_owned() + &expected.join("\n") + "\n";
    assert_eq!(stream.gaps, []);
    assert_eq!(String::from_utf8(stream.bytes).unwrap(), expected);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_subscription_from_output_the_ring_dropped_gets_a_gap_then_the_rest() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("dropped").unwrap();
    let flood: u64 = 3_000_000;
    let count = format!("-c{flood}");
    let (mut holder, socket) = serving(&home, &["head", &count, "/dev/zero"]).unwrap();
    if let Err(error) = exited_hello(&socket) {
        panic!("{error}; {}", why(&mut holder, &socket));
    }
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    assert!(is_ok(&client.subscribe(Some((0, 0))).unwrap()));
    let held = bazhen_holder::ring::RING_BYTES as u64;
    match client.reply().unwrap() {
        Reply::Gap(gap) => assert_eq!((gap.from.get(), gap.to.get()), (0, flood - held)),
        other => panic!("sent {other:?}"),
    }
    let mut received = 0;
    while received < held {
        let Reply::Data { bytes, .. } = client.reply().unwrap() else {
            panic!("not output");
        };
        received += bytes.len() as u64;
    }
    assert_eq!(received, held);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_subscription_from_another_generation_or_past_its_output() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("refused").unwrap();
    let (_holder, socket) = serving(&home, &["sleep", "30"]).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    let end = client.hello(false).unwrap().offset.get();
    for (from, code) in [((1, 0), "stale-generation"), ((0, end + 1), "out-of-range")] {
        match client.subscribe(Some(from)).unwrap() {
            Reply::Error { body, .. } => assert_eq!(body.code, code),
            other => panic!("answered {other:?}"),
        }
    }
    assert!(is_ok(&client.subscribe(Some((0, end))).unwrap()));
}

/// A subscriber to a flood is sent all of it, in order, with any output the ring dropped before it
/// was read standing as a gap: nothing is lost unaccounted for, whatever the rates. This runs on
/// macOS too, where a socket's buffer starts at 8 KiB.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_subscriber_to_a_flood_is_sent_all_of_it_in_order_or_told_of_a_gap() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("keepup").unwrap();
    let flood: u64 = 50_000_000;
    let script = format!("sleep 1; head -c {flood} /dev/zero");
    let (mut holder, socket) =
        serving_with(&home, &["sh", "-c", &script], &flooding(flood)).unwrap();
    let mut client = Client::connect(&socket).unwrap();
    client.hello(false).unwrap();
    assert!(is_ok(&client.subscribe(Some((0, 0))).unwrap()));
    let stream = match client.stream_to_exit_keeping(false) {
        Ok(stream) => stream,
        Err(error) => panic!("{error}; {}", why(&mut holder, &socket)),
    };
    assert_eq!(stream.end, flood);
    let dropped: u64 = stream.gaps.iter().map(|(from, to)| to - from).sum();
    assert_eq!(stream.received + dropped, flood);
    // After the last gap, everything the ring held must have come.
    let held = bazhen_holder::ring::RING_BYTES as u64;
    assert!(
        stream.received >= flood.min(held),
        "{} received",
        stream.received
    );
    assert!(stream.zeros);
}

/// The CPU milliseconds the hello flood's holder uses: the most measured, in the sandbox (50 on
/// both CI runners). Its flood outlasts the test, so what it costs follows the test's length, not
/// the flood's size.
const HELLO_FLOOD_CPU_MS: u64 = 80;

/// The most a holder reads of its child's output in one turn, as its `MAX_READ_PER_TURN` says.
const MAX_READ_PER_TURN: u64 = 256 << 10;

/// A flooding holder answers a `hello` within about two chunks of its output, however long its
/// engine takes over them: of hellos asked back to back, the closest pair is less than one turn's
/// byte budget apart. The client's own delays only widen a gap, so the closest pair measures the
/// holder. Output must advance before and after the measured hellos, or a holder whose flood had
/// stopped would pass; between two of them it needn't, as a child can leave the pty empty for a
/// moment. So a holder that stops reading the flood while hellos come, and reads on once they stop,
/// passes here: the turn that answers a hello reading the output too is pinned by
/// `server::tests::a_turn_that_answers_a_hello_reads_the_flood_too`.
///
/// It tells the fix from the base only with a debug engine, which the test binary runs: slow
/// enough that every turn of the base reads its whole byte budget, while a turn bounded by time
/// reads about a chunk. A release engine outruns the pty, so its turns stop short of the budget
/// either way. Answering a newcomer in the turn that accepts it is pinned on its own by
/// `server::tests::a_writer_that_reconnects_after_the_turn_s_poll_finds_its_slot_free`.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_flooding_holder_answers_a_hello_within_a_turn_of_its_output() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("hello-flood").unwrap();
    // Through cat, which copies in blocks: BSD head writes to a terminal a line at a time, a
    // trickle the holder keeps up with, so two hellos could find the same offset.
    let script = "yes | head -c 268435456 | cat";
    let (mut holder, socket) = serving_with(
        &home,
        &["sh", "-c", script],
        &measured_at(HELLO_FLOOD_CPU_MS),
    )
    .unwrap();
    let offset = || -> Result<u64> { Ok(Client::connect(&socket)?.hello(false)?.offset.get()) };
    let advances_past = |previous| -> Result<bool> {
        let deadline = Instant::now() + DEADLINE;
        loop {
            let next = offset()?;
            if next > previous || Instant::now() >= deadline {
                return Ok(next > previous);
            }
        }
    };
    let begun =
        advances_past(0).unwrap_or_else(|error| panic!("{error}; {}", why(&mut holder, &socket)));
    let offsets = (0..5)
        .map(|_| offset())
        .collect::<Result<Vec<_>>>()
        .unwrap_or_else(|error| panic!("{error}; {}", why(&mut holder, &socket)));
    let gaps: Vec<u64> = offsets
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]))
        .collect();
    let closest = gaps.iter().min().copied().unwrap_or(u64::MAX);
    let after = advances_past(*offsets.last().unwrap())
        .unwrap_or_else(|error| panic!("{error}; {}", why(&mut holder, &socket)));
    assert_eq!(
        (begun, after, closest < MAX_READ_PER_TURN),
        (true, true, true),
        "the flood begun, still advancing after the hellos, and the closest pair under a \
         turn's budget: {gaps:?}"
    );
}

/// The holder never stops reading the child for a subscriber that has stopped reading: another
/// connection sees the flood end, and the stalled one, once it reads again, gets a gap.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_subscriber_that_stops_reading_holds_up_neither_the_child_nor_anyone_else() {
    bazhen_test_signal::require_sandbox().unwrap();
    sweep().unwrap();
    let home = home("stalled").unwrap();
    let flood: u64 = 8_000_000;
    let script = format!("sleep 0.5; head -c {flood} /dev/zero");
    let (mut holder, socket) =
        serving_with(&home, &["sh", "-c", &script], &flooding(flood)).unwrap();
    let mut stalled = Client::connect(&socket).unwrap();
    stalled.hello(false).unwrap();
    assert!(is_ok(&stalled.subscribe(Some((0, 0))).unwrap()));
    let hello = match exited_hello(&socket) {
        Ok(hello) => hello,
        Err(error) => panic!(
            "the child was held up: {error}; {}",
            why(&mut holder, &socket)
        ),
    };
    assert_eq!(hello.offset.get(), flood);
    let stream = match stalled.stream_to_exit_keeping(false) {
        Ok(stream) => stream,
        Err(error) => panic!("{error}; {}", why(&mut holder, &socket)),
    };
    assert!(
        !stream.gaps.is_empty(),
        "no gap for a subscriber the ring lapped"
    );
    assert_eq!(stream.end, flood);
}
