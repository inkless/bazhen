//! Each terminal contained in a systemd scope of its own, on a real user manager: its holder and
//! its child in a scope under the terminal's caps, and a kill past a cap that ends only the process
//! past it. Only CI's containment job gives a user manager to run them on (`make
//! test-containment`), so every other run leaves them out; and each fails rather than passes where
//! terminals can't be contained, so a runner that stops giving one turns the job red.
//!
//! Every allocator stops itself at `ALLOC_STOP`, so a cap that fails to fire costs the run that
//! much and a failed assertion, never the runner's memory.

use std::cell::RefCell;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use bazhen_holder_proto::body::{
    Cols, ExitStatus, HelloReply, MAX_COLS, MAX_ROWS, Rows, Size, SpawnSpec, Versions,
};
use bazhen_host_guard::holder::{
    HolderProcess, Recorded, START_SKEW_S, StartHolderOptions, StartedHolder, holder_socket,
    is_vouchable, start_holder,
};
use bazhen_host_guard::scope::{
    Containment, HOLDER_ROOM, Scoped, TERMINAL_CGROUPS, TerminalCaps, cgroup_of, in_terminal_scope,
    is_terminal_scope, probe_containment, terminal_scope,
};
use bazhen_runtime_holder::{
    ClientOptions, ConnectError, HELLO, HolderDisconnected, HolderEnd, REQUEST, RequestError,
    connect,
};
use bazhen_test_signal::{Refused, Signal};
use rustix::process::Pid;
use serde_json::json;

type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;

const MIB: u64 = 1 << 20;
/// How long any one thing a case waits for may take before the case fails naming it.
const WAIT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(50);
/// What an allocator holds once it stops: 24 chunks of 16 MiB.
const ALLOC_STOP: u64 = 384 * MIB;
/// Holds 16 MiB more every 20 ms, each byte written so its pages are resident, up to `ALLOC_STOP`;
/// then makes the file it is given, and idles, alive.
const ALLOCATOR: &str = r"import sys, time
held = []
for _ in range(24):
    held.append(b'\x01' * (16 << 20))
    time.sleep(0.02)
open(sys.argv[1], 'w').close()
time.sleep(600)
";

/// Writes a tmpfs file, which no kill frees and swap at 0 can't reclaim, a MiB at a time until
/// a write fails, then sleeps: the cgroup it runs in stays at its `memory.max`.
const FILLER: &str = r#"fill=$1
while head -c 1048576 /dev/zero >> "$fill"; do :; done
exec sleep 600
"#;

/// The largest screen a holder takes, which it must find memory for to draw.
fn largest_screen() -> Result<Size> {
    Ok(Size {
        cols: Cols::try_from(MAX_COLS)?,
        rows: Rows::try_from(MAX_ROWS)?,
    })
}

/// The caps the suite probes with: small, since every terminal it starts is small; no swap.
fn suite_caps() -> TerminalCaps {
    TerminalCaps {
        terminal: "256M".to_owned(),
        total: "1G".to_owned(),
        swap: "0".to_owned(),
    }
}

/// `scoped`, but with each terminal's child capped at `bytes`.
fn capped_at(scoped: &Scoped, bytes: u64) -> Scoped {
    let mut capped = scoped.clone();
    capped.caps.terminal = bytes.to_string();
    capped.enforced.terminal = Some(bytes);
    capped
}

fn sleeping() -> Vec<String> {
    vec!["sleep".to_owned(), "600".to_owned()]
}

/// An allocator that makes `held` once it holds all it takes.
fn allocating(held: &Path) -> Result<Vec<String>> {
    let held = held.to_str().ok_or("the allocator's file isn't UTF-8")?;
    Ok(vec![
        "python3".to_owned(),
        "-c".to_owned(),
        ALLOCATOR.to_owned(),
        held.to_owned(),
    ])
}

/// A shell that runs `FILLER`, filling `fill`.
fn filling(fill: &Path) -> Result<Vec<String>> {
    let fill = fill.to_str().ok_or("the filler's file isn't UTF-8")?;
    Ok(vec![
        "sh".to_owned(),
        "-c".to_owned(),
        FILLER.to_owned(),
        "filler".to_owned(),
        fill.to_owned(),
    ])
}

/// A file on `/dev/shm`, whose pages are charged to the cgroup that writes them and stay charged
/// until it is removed, which dropping it does.
#[derive(Debug)]
struct ShmFile(PathBuf);

impl ShmFile {
    fn new(name: &str) -> Self {
        Self(PathBuf::from(format!(
            "/dev/shm/bz-contain-{}-{name}",
            std::process::id()
        )))
    }
}

impl Drop for ShmFile {
    fn drop(&mut self) {
        // Left behind, it holds its pages until the runner is thrown away.
        let _ = fs::remove_file(&self.0);
    }
}

/// Whether `pid` is a process that hasn't exited: neither gone nor a zombie, which a vouch still
/// reads as the holder.
fn alive(pid: Pid) -> bool {
    fs::read_to_string(format!("/proc/{}/stat", raw(pid))).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .and_then(|(_, rest)| rest.chars().next())
            .is_some_and(|state| !matches!(state, 'Z' | 'X'))
    })
}

fn raw(pid: Pid) -> u64 {
    u64::from(pid.as_raw_nonzero().get().unsigned_abs())
}

/// Waits for `done`, polling, and fails naming `what` once `WAIT` has passed without it.
fn until(what: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = Instant::now() + WAIT;
    while !done()? {
        if Instant::now() > deadline {
            return Err(format!("{what} never happened within {WAIT:?}").into());
        }
        thread::sleep(POLL);
    }
    Ok(())
}

/// The cgroup `pid` runs in, as `/proc/<pid>/cgroup` names it.
fn cgroup_of_pid(pid: u64) -> Result<String> {
    let text = fs::read(format!("/proc/{pid}/cgroup"))?;
    cgroup_of(&text)
        .map(str::to_owned)
        .ok_or_else(|| format!("pid {pid} is in no unified cgroup").into())
}

/// The scope a holder in `cgroup` runs in, and its child's cgroup beside the holder's.
fn scope_of(cgroup: &str) -> Result<(String, String)> {
    let [holder, terminal] = TERMINAL_CGROUPS;
    let scope = cgroup
        .strip_suffix(holder)
        .and_then(|rest| rest.strip_suffix('/'))
        .ok_or_else(|| format!("{cgroup} is no holder's own cgroup"))?;
    Ok((scope.to_owned(), format!("{scope}/{terminal}")))
}

/// A file of `cgroup`'s, as the kernel shows it.
fn cgroup_file(cgroup: &str, file: &str) -> Result<String> {
    let text = fs::read_to_string(format!("/sys/fs/cgroup{cgroup}/{file}"))?;
    Ok(text.trim().to_owned())
}

/// The kills past its cap `cgroup` has counted.
fn oom_kills(cgroup: &str) -> Result<u64> {
    let events = cgroup_file(cgroup, "memory.events")?;
    let count = events
        .lines()
        .find_map(|line| line.strip_prefix("oom_kill "))
        .ok_or_else(|| format!("{cgroup}'s memory.events counts no oom_kill: {events:?}"))?;
    Ok(count.parse()?)
}

/// Twelve hex digits no earlier scope's unit had.
fn random() -> Result<String> {
    let mut bytes = [0; 6];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().fold(String::new(), |mut hex, b| {
        // Writing to a String can't fail.
        let _ = write!(hex, "{b:02x}");
        hex
    }))
}

/// The holder built into the target directory this test binary is somewhere under, as the
/// workspace's tests build it.
fn holder_binary() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("bazhen-holder"))
        .find(|holder| holder.is_file())
        .ok_or_else(|| {
            format!(
                "no bazhen-holder above {}: run the workspace's tests, which build it",
                exe.display()
            )
            .into()
        })
}

/// Whether the holder hung up on `error`'s connection: before taking it, or before answering its
/// hello. A hello it refused or answered with a broken frame is no hangup.
fn hung_up(error: &ConnectError) -> bool {
    match error {
        ConnectError::Connect { source, .. } => source.kind() == io::ErrorKind::ConnectionReset,
        ConnectError::Hello { source, .. } => match &**source {
            RequestError::Disconnected(HolderDisconnected { end }) => match end {
                HolderEnd::Eof => true,
                HolderEnd::Io { kind, .. } => matches!(
                    kind,
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                ),
                HolderEnd::Malformed(_)
                | HolderEnd::OverCap { .. }
                | HolderEnd::Abandoned { .. }
                | HolderEnd::Refused(_) => false,
            },
            RequestError::Refused(_)
            | RequestError::Unsendable(_)
            | RequestError::Unanswered { .. } => false,
        },
        ConnectError::Timeout { .. } => false,
    }
}

fn client_options() -> ClientOptions {
    ClientOptions {
        connect: WAIT,
        ..ClientOptions::default()
    }
}

/// Whether `hello` is what `holder` would say: its pid, and its start within the skew two
/// readings may have.
fn said_by(hello: &HelloReply, holder: HolderProcess) -> bool {
    hello.holder_pid.get() == raw(holder.pid)
        && hello.holder_start.get().abs_diff(holder.start) <= START_SKEW_S
}

/// Whether the holder at `socket` answered as `holder` and closed.
async fn closed_by_protocol(socket: &Path, holder: HolderProcess) -> bool {
    let options = ClientOptions {
        connect: HELLO,
        ..ClientOptions::default()
    };
    let Ok((client, events)) = connect(socket, &options).await else {
        return false;
    };
    drop(events);
    if !said_by(client.hello(), holder) {
        client.end();
        return false;
    }
    let closed = tokio::time::timeout(REQUEST, client.close())
        .await
        .is_ok_and(|closed| closed.is_ok());
    let ended = tokio::time::timeout(REQUEST, client.ended()).await.is_ok();
    client.end();
    closed && ended
}

/// Takes the writer slot of the holder at `socket` and asks it to resize to `size`.
async fn resize(socket: &Path, size: Size) -> Result<()> {
    let options = ClientOptions {
        writer: true,
        ..client_options()
    };
    let (client, events) = connect(socket, &options).await?;
    drop(events);
    let resized = if client.hello().writer {
        client.resize(size).await.map_err(Into::into)
    } else {
        Err("the holder gave no writer slot".into())
    };
    client.end();
    resized
}

/// What the holder at `socket` says, once.
async fn say_hello(socket: &Path) -> Result<HelloReply, ConnectError> {
    let (client, events) = connect(socket, &client_options()).await?;
    drop(events);
    let hello = client.hello().clone();
    client.end();
    Ok(hello)
}

/// A directory of the case's own under `/tmp`, short enough for a socket in it to bind, mode
/// 0700, as a holders' root must be, removed when the case ends.
#[derive(Debug)]
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self> {
        static NEXT: AtomicU8 = AtomicU8::new(0);
        let dir = PathBuf::from(format!(
            "/tmp/bz-contain-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Left behind, it is only a directory in /tmp.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A holder a case started: what the start returned, what it was recorded under as it ran, its
/// socket, and when the start returned.
#[derive(Debug, Clone)]
struct Started {
    holder: HolderProcess,
    recorded: Option<HolderProcess>,
    socket: PathBuf,
    at: Instant,
}

/// A holder still to be ended, with the handle that reaps it.
#[derive(Debug)]
struct Kept {
    handle: StartedHolder,
    socket: PathBuf,
}

/// A case's holders, started as the daemon starts one, under the containment this runner's user
/// manager gives the suite's caps. Every holder still running when the case ends, passed or not,
/// is closed through its protocol, or killed once vouched for, and reaped.
#[derive(Debug)]
struct Case {
    /// Runs on threads of its own, so each holder that exits meanwhile is reaped.
    tokio: tokio::runtime::Runtime,
    scoped: Scoped,
    binary: PathBuf,
    kept: RefCell<Vec<Kept>>,
    dir: TempDir,
}

impl Case {
    /// A case on this runner, or why terminals can't be contained here.
    fn new() -> Result<Self> {
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let scoped = match tokio.block_on(probe_containment(&suite_caps()))? {
            Containment::Scoped(scoped) => scoped,
            Containment::Uncontained { why } => {
                return Err(format!("this runner can't contain terminals: {why}").into());
            }
        };
        Ok(Self {
            tokio,
            scoped,
            binary: holder_binary()?,
            kept: RefCell::default(),
            dir: TempDir::new()?,
        })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.0.join(name)
    }

    /// The holder binary, linked from a path whose directory systemd would read as a variable
    /// were it to expand the command line.
    fn linked_binary(&self) -> Result<PathBuf> {
        let dir = self.file("holder-${x}");
        fs::create_dir(&dir)?;
        let linked = dir.join("bazhen-holder");
        symlink(&self.binary, &linked)?;
        Ok(linked)
    }

    /// A holder for `terminal_id` running `argv`, from `binary`, in a scope of its own under
    /// `scoped`, or where this test runs for none, once it says `ready`.
    fn start(
        &self,
        terminal_id: &str,
        argv: &[String],
        binary: &Path,
        scoped: Option<&Scoped>,
    ) -> Result<Started> {
        let root = self.dir.0.clone();
        let socket = holder_socket(&root, terminal_id);
        let path = std::env::var("PATH")?;
        let spec: SpawnSpec = serde_json::from_value(json!({
            "argv": argv,
            "cwd": root,
            "env": { "PATH": path },
            "generation": 0,
            "protocol": serde_json::to_value(Versions::spoken())?,
            "terminalId": terminal_id,
            "socket": socket,
            "tags": {},
            "size": { "cols": 80, "rows": 24 },
        }))?;
        let mut options = StartHolderOptions::new(binary.to_owned(), root, spec);
        options.scope = match scoped {
            Some(scoped) => Some(terminal_scope(scoped, terminal_id, &random()?)),
            None => None,
        };
        let recorded = Arc::new(OnceLock::new());
        let on_started = {
            let recorded = Arc::clone(&recorded);
            move |holder: HolderProcess| {
                let _ = recorded.set(holder);
                std::future::ready::<Recorded>(Ok(()))
            }
        };
        let handle = self.tokio.block_on(start_holder(options, on_started))?;
        let started = Started {
            holder: handle.holder,
            recorded: recorded.get().copied(),
            socket: socket.clone(),
            at: Instant::now(),
        };
        self.kept.borrow_mut().push(Kept { handle, socket });
        Ok(started)
    }

    /// A holder of the built binary for `terminal_id` running `argv`, contained as the suite's
    /// probe says.
    fn contained(&self, terminal_id: &str, argv: &[String]) -> Result<Started> {
        self.start(terminal_id, argv, &self.binary, Some(&self.scoped))
    }

    /// What the holder says at its socket. A holder that hangs up is asked again within `WAIT`,
    /// each time said on stderr, while the kernel still shows it as the process started; a
    /// hangup from one that is gone, or any other failure, fails the hello.
    fn hello(&self, started: &Started) -> Result<HelloReply> {
        let asked = Instant::now();
        loop {
            let error = match self.tokio.block_on(say_hello(&started.socket)) {
                Ok(hello) => return Ok(hello),
                Err(error) if hung_up(&error) => error,
                Err(error) => return Err(error.into()),
            };
            let holder = started.holder;
            if !is_vouchable(holder) {
                return Err(format!("{holder:?} hung up and is gone: {error:?}").into());
            }
            if asked.elapsed() > WAIT {
                return Err(
                    format!("{holder:?} hung up on every hello for {WAIT:?}: {error:?}").into(),
                );
            }
            writeln!(
                io::stderr(),
                "{holder:?} hung up on a hello {:?} after its start, and still runs: {error:?}",
                started.at.elapsed()
            )?;
            thread::sleep(POLL);
        }
    }

    /// A property of the user manager's unit for `cgroup`'s scope.
    fn unit_property(&self, cgroup: &str, property: &str) -> Result<String> {
        let unit = cgroup.rsplit('/').next().unwrap_or_default();
        let out = Command::new("systemctl")
            .args(["--user", "show", "--value", "-p", property, unit])
            .env("XDG_RUNTIME_DIR", &self.scoped.runtime_dir)
            .output()?;
        if !out.status.success() {
            return Err(format!(
                "systemctl show {unit} exited {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            )
            .into());
        }
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    }

    /// The `OOMPolicy` each scope should carry: `continue` where systemd takes it, else its
    /// default.
    fn oom_policy(&self) -> &'static str {
        if self.scoped.oom_policy {
            "continue"
        } else {
            "stop"
        }
    }

    /// Ends `kept`'s holder, if it still runs, and reaps it.
    fn end(&self, mut kept: Kept) -> Result<(), String> {
        let holder = kept.handle.holder;
        let pid = holder.pid.as_raw_pid();
        if !self
            .tokio
            .block_on(closed_by_protocol(&kept.socket, holder))
        {
            match bazhen_test_signal::signal_if(pid, Signal::KILL, || is_vouchable(holder)) {
                Ok(_) | Err(Refused::Failed(_, rustix::io::Errno::SRCH)) => {}
                Err(refused) => return Err(format!("holder {pid}: {refused}")),
            }
        }
        // In an async block: a timeout made outside the runtime has no timer to run on.
        match self
            .tokio
            .block_on(async { tokio::time::timeout(WAIT, kept.handle.exited()).await })
        {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(format!("holder {pid} couldn't be reaped: {e}")),
            Err(_) => Err(format!("holder {pid} still ran {WAIT:?} after its end")),
        }
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let left = std::mem::take(self.kept.get_mut());
        let unended: Vec<String> = left
            .into_iter()
            .filter_map(|kept| self.end(kept).err())
            .collect();
        // Already unwinding, a second panic would abort the run and hide the first.
        assert!(
            unended.is_empty() || thread::panicking(),
            "couldn't end the holders a case left: {unended:?}"
        );
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_each_terminals_holder_and_child_in_a_scope_of_its_own_under_the_terminals_caps() {
    bazhen_test_signal::require_sandbox().unwrap();
    let case = Case::new().unwrap();
    let linked = case.linked_binary().unwrap();
    let built = case.contained("own-a", &sleeping()).unwrap();
    let from_link = case
        .start("own-b", &sleeping(), &linked, Some(&case.scoped))
        .unwrap();
    let unscoped = case
        .start("unscoped", &sleeping(), &case.binary, None)
        .unwrap();

    let scopes = [&built, &from_link].map(|started| {
        let cgroup = cgroup_of_pid(raw(started.holder.pid)).unwrap();
        assert!(
            is_terminal_scope(&cgroup),
            "{cgroup} is in no terminal's scope"
        );
        let (scope, terminal) = scope_of(&cgroup).unwrap();
        let child = case.hello(started).unwrap().child_pid.get();
        assert_eq!(
            cgroup_of_pid(child).unwrap(),
            terminal,
            "its child's cgroup"
        );
        assert_eq!(
            [
                cgroup_file(&terminal, "memory.max").unwrap(),
                cgroup_file(&terminal, "memory.swap.max").unwrap(),
                cgroup_file(&scope, "memory.max").unwrap(),
                cgroup_file(&scope, "memory.swap.max").unwrap(),
                case.unit_property(&scope, "OOMPolicy").unwrap(),
            ],
            [
                (256 * MIB).to_string(),
                "0".to_owned(),
                (256 * MIB + HOLDER_ROOM).to_string(),
                "0".to_owned(),
                case.oom_policy().to_owned()
            ],
            "{terminal}'s memory.max and memory.swap.max, then {scope}'s, and its OOMPolicy"
        );
        scope
    });
    let [built_scope, linked_scope] = scopes;
    assert_ne!(built_scope, linked_scope, "two terminals share a scope");

    assert_eq!(in_terminal_scope(unscoped.holder.pid), Some(false));
    assert_eq!(
        cgroup_of_pid(raw(unscoped.holder.pid)).unwrap(),
        cgroup_of_pid(u64::from(std::process::id())).unwrap(),
        "a holder started without a scope stays where it was started"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_pid_and_start_a_scoped_holder_was_recorded_under_through_its_launchers_exec() {
    bazhen_test_signal::require_sandbox().unwrap();
    let case = Case::new().unwrap();
    let linked = case.linked_binary().unwrap();
    for (terminal_id, binary) in [("built", case.binary.clone()), ("linked", linked)] {
        let started = case
            .start(terminal_id, &sleeping(), &binary, Some(&case.scoped))
            .unwrap();
        assert_eq!(started.recorded, Some(started.holder), "{terminal_id}");
        assert!(
            is_vouchable(started.holder),
            "{terminal_id}: the kernel doesn't show {:?} as the holder recorded",
            started.holder
        );
        let hello = case.hello(&started).unwrap();
        assert!(
            said_by(&hello, started.holder),
            "{terminal_id}: its hello says pid {} started at {}, not {:?}",
            hello.holder_pid.get(),
            hello.holder_start.get(),
            started.holder
        );
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn kills_only_the_process_past_a_terminals_memory_cap_its_holder_and_other_terminals_run_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let case = Case::new().unwrap();
    let sibling = case.contained("sibling", &sleeping()).unwrap();
    let under_held = case.file("under-cap.held");
    let under = case
        .start(
            "under-cap",
            &allocating(&under_held).unwrap(),
            &case.binary,
            Some(&capped_at(&case.scoped, 768 * MIB)),
        )
        .unwrap();
    let over = case
        .start(
            "over-cap",
            &allocating(&case.file("over-cap.held")).unwrap(),
            &case.binary,
            Some(&capped_at(&case.scoped, 128 * MIB)),
        )
        .unwrap();
    let [sibling_cgroup, under_cgroup, over_cgroup] = [&sibling, &under, &over].map(|started| {
        let cgroup = cgroup_of_pid(raw(started.holder.pid)).unwrap();
        scope_of(&cgroup).unwrap().1
    });

    let mut exit = None;
    until("the over-cap child's exit", || {
        exit = case.hello(&over)?.exit;
        Ok(exit.is_some())
    })
    .unwrap();
    assert_eq!(
        exit,
        Some(ExitStatus::Signalled {
            signal: "SIGKILL".to_owned()
        })
    );
    assert!(oom_kills(&over_cgroup).unwrap() >= 1, "{over_cgroup}");
    assert!(
        said_by(&case.hello(&over).unwrap(), over.holder),
        "the over-cap terminal's holder is gone"
    );

    // The control: the same allocator, under a cap above the `ALLOC_STOP` it holds, is never
    // killed, which its file shows once it holds all of it.
    until(
        "the under-cap allocator holding all it takes, or ending",
        || Ok(under_held.exists() || case.hello(&under)?.exit.is_some()),
    )
    .unwrap();
    assert_eq!(case.hello(&under).unwrap().exit, None);
    let held: u64 = cgroup_file(&under_cgroup, "memory.current")
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        held >= ALLOC_STOP,
        "the under-cap control holds only {held}"
    );
    assert_eq!(case.hello(&sibling).unwrap().exit, None);
    assert_eq!(
        [
            oom_kills(&under_cgroup).unwrap(),
            oom_kills(&sibling_cgroup).unwrap()
        ],
        [0, 0],
        "kills under the under-cap and sibling terminals' caps"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_terminals_holder_when_memory_its_child_left_holds_the_cap() {
    bazhen_test_signal::require_sandbox().unwrap();
    let fill = ShmFile::new("held.fill");
    let case = Case::new().unwrap();
    let held = case
        .start(
            "held",
            &filling(&fill.0).unwrap(),
            &case.binary,
            Some(&capped_at(&case.scoped, 128 * MIB)),
        )
        .unwrap();
    let pid = held.holder.pid;
    let cgroup = cgroup_of_pid(raw(pid)).unwrap();
    let cgroup = scope_of(&cgroup).map_or(cgroup, |(scope, _)| scope);
    // A write to a full cgroup fails, and the file stops growing.
    let mut sizes = Vec::new();
    until("the filler's file to stop growing", || {
        sizes.push(fs::metadata(&fill.0).map_or(0, |meta| meta.len()));
        let still = sizes.len() > 4
            && sizes[sizes.len() - 5..]
                .iter()
                .all(|&len| len == sizes[sizes.len() - 1]);
        Ok(!alive(pid) || still && sizes.last() >= Some(&(64 * MIB)))
    })
    .unwrap();
    let big = largest_screen().unwrap();
    let resized = case.tokio.block_on(resize(&held.socket, big));
    until("the holder's screen at its largest, or its end", || {
        Ok(!alive(pid) || case.hello(&held).is_ok_and(|hello| hello.size == big))
    })
    .unwrap();
    assert!(
        alive(pid),
        "the holder ended drawing its largest screen while its child's memory, which no kill \
         frees, held its terminal's cap ({resized:?}); {cgroup} counts {:?} kill(s) past its cap",
        oom_kills(&cgroup)
    );
    let answered = case.hello(&held);
    assert!(
        answered
            .as_ref()
            .is_ok_and(|hello| said_by(hello, held.holder) && hello.size == big),
        "the holder doesn't answer as itself at its largest screen: {answered:?}"
    );
}
