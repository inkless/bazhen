//! The runtime against real holders, the `bazhen-holder` this workspace builds: each test starts
//! one, signals or closes its child, or kills it, so each runs only in the sandbox.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use bazhen_holder::ring::RING_BYTES;
use bazhen_holder_proto::body::{
    Count, ExitStatus, Generation, HistoryLines, Signal, Size, StartTime,
};
use bazhen_host_guard::holder::is_vouchable;
use bazhen_host_guard::scope::{Containment, TerminalCaps, in_terminal_scope};
use bazhen_protocol::ids::TerminalId;
use tokio::sync::broadcast;

use crate::client::{ClientOptions, EVENTS_QUEUED, HolderClient, connect};
use crate::fake_holder::fake_hello;
use crate::locator::{HolderLocator, HolderRef, os_pid};
use crate::runtime::{
    ForegroundProcess, HELLO, HolderRuntime, Needs, ProcessLaunch, REQUEST, RuntimeError,
    RuntimeOptions, TerminalSpec, Unanswering,
};
use crate::sockets::HolderRoot;
use crate::stream::{StreamEnd, StreamEvent, StreamEvents};
use crate::tags::TerminalTags;
use crate::test_support::{TempDir, block_on, me};
use crate::watch::RuntimeEvent;

/// How long a test's own connection waits for a holder's `hello`: a holder busy with its child's
/// output, on a loaded host, can take past the product's `HELLO` to answer one.
const CONNECT_FOR: Duration = Duration::from_secs(30);

/// The holder built into the target directory this test binary is somewhere under, as
/// `cargo nextest run --workspace` builds it: the real one, so its name and start are what
/// `vouch` reads on every OS, with no copy of another program renamed. Searched for above the
/// binary, since where cargo puts a test binary under the target directory varies.
fn holder_binary() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("bazhen-holder"))
        .find(|holder| holder.is_file())
        .unwrap_or_else(|| {
            panic!(
                "no bazhen-holder above {}: run the workspace's tests, which build it",
                exe.display()
            )
        })
}

/// Every holder a test made, ended when the test ends, whether or not it passed, so a failed
/// assertion leaves no holder, nor its `sleep`, running. Each left is closed through its own
/// protocol, if it answers at its socket as the holder made; one that doesn't and still runs is
/// killed through `bazhen_test_signal`, once its pid and start are vouched for with the process
/// pinned. Made before the test's `block_on`, so it drops outside it, on a runtime of its own.
#[derive(Debug, Default)]
struct Holders(Mutex<Vec<HolderRef>>);

impl Holders {
    /// `made`, kept to be ended should the test not close it.
    fn keep(&self, made: HolderRef) -> HolderRef {
        self.0.lock().unwrap().push(made.clone());
        made
    }

    /// The runtime's close of `terminal`, which once it has closed leaves nothing for the drop.
    async fn close(
        &self,
        runtime: &HolderRuntime,
        terminal: &HolderRef,
    ) -> Result<(), RuntimeError> {
        runtime.close(terminal).await?;
        self.0
            .lock()
            .unwrap()
            .retain(|kept| kept.terminal_id != terminal.terminal_id);
        Ok(())
    }
}

impl Drop for Holders {
    fn drop(&mut self) {
        let left = std::mem::take(
            &mut *self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let unended: Vec<String> = left.iter().filter_map(|t| end(t).err()).collect();
        // Already unwinding, a second panic would abort the run and hide the first.
        assert!(
            unended.is_empty() || std::thread::panicking(),
            "couldn't end the holders a test left: {unended:?}"
        );
    }
}

/// Ends the holder `terminal` names, if it still runs.
fn end(terminal: &HolderRef) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    if runtime.block_on(closed_by_protocol(terminal)) {
        return Ok(());
    }
    let Some(holder) = terminal.holder() else {
        return Ok(());
    };
    let pid = i64::from(holder.pid.as_raw_pid());
    match bazhen_test_signal::signal_if(pid, bazhen_test_signal::Signal::KILL, || {
        is_vouchable(holder)
    }) {
        Ok(_) | Err(bazhen_test_signal::Refused::Failed(_, rustix::io::Errno::SRCH)) => Ok(()),
        Err(refused) => Err(format!("holder {pid}: {refused}")),
    }
}

/// Whether the holder `terminal` names answered at its socket and closed.
async fn closed_by_protocol(terminal: &HolderRef) -> bool {
    let options = ClientOptions {
        connect: HELLO,
        ..ClientOptions::default()
    };
    let Ok((client, events)) = connect(&terminal.locator.socket, &options).await else {
        return false;
    };
    drop(events);
    if !terminal.locator.is_holder_of(client.hello()) {
        return false;
    }
    let closed = tokio::time::timeout(REQUEST, client.close())
        .await
        .is_ok_and(|closed| closed.is_ok());
    let ended = tokio::time::timeout(REQUEST, client.ended()).await.is_ok();
    client.end();
    closed && ended
}

fn runtime(dir: &TempDir, caps: Option<TerminalCaps>) -> HolderRuntime {
    let root = HolderRoot::of(&dir.path().join("run"), me());
    root.make_private(me()).unwrap();
    let mut options = RuntimeOptions::new(root);
    options.binary = Some(holder_binary());
    options.caps = caps;
    HolderRuntime::new(options)
}

fn id(n: u8) -> TerminalId {
    TerminalId::mint(1, [n; 16])
}

fn shell() -> TerminalTags {
    TerminalTags::Shell {
        linked_agent_id: None,
    }
}

/// `sleep` in place of the shell that starts it, so it leads the terminal's foreground.
fn sleeping(generation: u64, cwd: &str) -> ProcessLaunch {
    ProcessLaunch {
        argv: ["/bin/sh", "-c", "exec sleep 600"]
            .map(str::to_owned)
            .to_vec(),
        cwd: cwd.to_owned(),
        env: BTreeMap::new(),
        generation: Generation::new(generation).unwrap(),
        theme: None,
        palette: None,
    }
}

fn spec(terminal_id: &TerminalId, cwd: &str) -> TerminalSpec {
    TerminalSpec {
        terminal_id: terminal_id.clone(),
        tags: shell(),
        size: fake_hello().size,
        history_lines: HistoryLines::new(500).unwrap(),
        process: sleeping(0, cwd),
    }
}

/// The first event told that `wanted` takes, past the titles and anything else.
async fn until(
    told: &mut broadcast::Receiver<RuntimeEvent>,
    wanted: impl Fn(&RuntimeEvent) -> bool,
) -> RuntimeEvent {
    loop {
        let event = told.recv().await.unwrap();
        if wanted(&event) {
            return event;
        }
    }
}

/// Waits for `terminal`'s holder to be gone: it is this process's child, which the kernel shows
/// as it was until the runtime's reaper has reaped it.
async fn reaped(runtime: &HolderRuntime, terminal: &HolderRef) {
    for _ in 0..100 {
        if runtime.gone(terminal).await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("terminal {} never went", terminal.terminal_id);
}

/// Kills `terminal`'s holder once it is pinned and checked to be still that holder, by its name
/// and start time: the runtime's reaper, not this test, reaps it, so its pid may be reused.
fn kill_holder(terminal: &HolderRef) {
    let holder = terminal.holder().unwrap();
    let sent = bazhen_test_signal::signal_if(
        holder.pid.as_raw_pid(),
        bazhen_test_signal::Signal::KILL,
        || is_vouchable(holder),
    );
    assert_eq!(sent, Ok(true));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn creates_a_terminal_its_inventory_finds_and_closes_it_by_protocol() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        assert!(is_vouchable(made.holder().unwrap()));
        let encoded = made.locator.encode().unwrap();
        assert_eq!(HolderLocator::decode(&encoded).unwrap(), made.locator);
        let found = runtime.inventory().await.unwrap();
        let listed: Vec<_> = found
            .iter()
            .map(|e| (&e.terminal, &e.tags, &e.exit))
            .collect();
        assert_eq!(listed, [(&made, &shell(), &None)]);
        holders.close(&runtime, &made).await.unwrap();
        reaped(&runtime, &made).await;
        assert!(!made.locator.socket.exists());
        assert_eq!(runtime.inventory().await.unwrap(), []);
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_an_exit_and_a_respawn_as_the_holder_pushes_them() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let mut told = runtime.events();
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        runtime.signal(&made, Signal::Sigterm).await.unwrap();
        let exit = until(&mut told, |e| matches!(e, RuntimeEvent::Exited { .. })).await;
        let terminated = ExitStatus::Signalled {
            signal: "SIGTERM".to_owned(),
        };
        assert_eq!(
            exit,
            RuntimeEvent::Exited {
                terminal_id: id(1),
                generation: Generation::new(0).unwrap(),
                status: terminated,
            }
        );
        let again = runtime.signal(&made, Signal::Sigterm).await;
        assert!(
            matches!(
                again,
                Err(RuntimeError::ProcessState {
                    needs: Needs::Running,
                    ..
                })
            ),
            "{again:?}"
        );
        let next = runtime.respawn(&made, &sleeping(1, "/")).await.unwrap();
        assert_eq!(next.locator.generation, Some(Generation::new(1).unwrap()));
        assert_ne!(next.locator.child_pid, made.locator.child_pid);
        let respawned = until(&mut told, |e| matches!(e, RuntimeEvent::Respawned { .. })).await;
        assert_eq!(
            respawned,
            RuntimeEvent::Respawned {
                terminal: next.clone()
            }
        );
        holders.close(&runtime, &next).await.unwrap();
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_stopped_holder_only_at_the_start_recorded_for_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        let holder = made.holder().unwrap();
        let stopped = bazhen_test_signal::signal_if(
            holder.pid.as_raw_pid(),
            bazhen_test_signal::Signal::STOP,
            || is_vouchable(holder),
        );
        assert_eq!(stopped, Ok(true));
        let mut restarted = made.clone();
        restarted.locator.holder_start =
            StartTime::new(made.locator.holder_start.get() + 1000).unwrap();
        let elsewhere = runtime
            .end_unanswering(&made.terminal_id, Some(&restarted))
            .await
            .unwrap();
        assert!(matches!(elsewhere, Unanswering::Left(_)), "{elsewhere:?}");
        assert!(is_vouchable(holder));
        let ended = runtime
            .end_unanswering(&made.terminal_id, Some(&made))
            .await
            .unwrap();
        assert_eq!(ended, Unanswering::Ended(holder));
        reaped(&runtime, &made).await;
        runtime.shutdown().await;
    });
}

/// A stopped holder's queue fills as looks queue their connections, and then a connection to it
/// fails; it is still named, by `sock_diag`, and ended only at the start recorded for it.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_stopped_holder_whose_queue_is_full() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        let holder = made.holder().unwrap();
        let stopped = bazhen_test_signal::signal_if(
            holder.pid.as_raw_pid(),
            bazhen_test_signal::Signal::STOP,
            || is_vouchable(holder),
        );
        assert_eq!(stopped, Ok(true));
        let queued = crate::test_support::queue_filled(&made.locator.socket).await;
        let refused = tokio::net::UnixStream::connect(&made.locator.socket).await;
        assert_eq!(
            refused.map(drop).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::WouldBlock)
        );
        let mut restarted = made.clone();
        restarted.locator.holder_start =
            StartTime::new(made.locator.holder_start.get() + 1000).unwrap();
        let elsewhere = runtime
            .end_unanswering(&made.terminal_id, Some(&restarted))
            .await
            .unwrap();
        assert!(matches!(elsewhere, Unanswering::Left(_)), "{elsewhere:?}");
        assert!(is_vouchable(holder));
        let ended = runtime
            .end_unanswering(&made.terminal_id, Some(&made))
            .await
            .unwrap();
        assert_eq!(ended, Unanswering::Ended(holder));
        drop(queued);
        reaped(&runtime, &made).await;
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_a_holder_killed_lost_and_counts_its_terminal_closed_removing_its_socket() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let mut told = runtime.events();
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        kill_holder(&made);
        let lost = until(&mut told, |e| matches!(e, RuntimeEvent::Lost { .. })).await;
        assert_eq!(
            lost,
            RuntimeEvent::Lost {
                terminal: made.clone()
            }
        );
        // Killed, it left its socket behind.
        assert!(made.locator.socket.exists());
        reaped(&runtime, &made).await;
        holders.close(&runtime, &made).await.unwrap();
        assert!(!made.locator.socket.exists());
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_what_holds_a_terminals_foreground_with_its_directory() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let cwd = dir.path().to_str().unwrap().to_owned();
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(spec(&id(1), &cwd)).await.unwrap());
        let want = ForegroundProcess {
            pid: os_pid(made.locator.child_pid).unwrap(),
            command: "sleep".to_owned(),
            own: true,
            cwd: cfg!(target_os = "linux").then(|| dir.path().to_path_buf()),
        };
        // The holder's `sh -c "exec sleep 600"` is the shell until it has exec'd, which may be a
        // moment after the create answers.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut read = runtime.foreground(&made).await.unwrap();
        while read.command != want.command && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
            read = runtime.foreground(&made).await.unwrap();
        }
        assert_eq!(read, want);
        let all = runtime
            .foregrounds(&HashSet::from([id(1), id(2)]))
            .await
            .unwrap();
        assert_eq!(all, [(made.clone(), want)]);
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_each_holder_for_doctor_with_its_pid_memory_and_scope() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let caps = TerminalCaps {
        terminal: "512M".to_owned(),
        total: "2G".to_owned(),
        swap: "0".to_owned(),
    };
    let runtime = runtime(&dir, Some(caps.clone()));
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(spec(&id(1), "/")).await.unwrap());
        let verdict = runtime.containment().cloned();
        let scoped = matches!(verdict, Some(Ok(Containment::Scoped(_))));
        let builds = runtime.builds().await.unwrap();
        let [build] = builds.as_slice() else {
            panic!("listed {builds:?}");
        };
        let pid = os_pid(made.locator.holder_pid).unwrap();
        assert_eq!(
            (
                &build.terminal_id,
                build.holder_pid,
                &build.socket,
                build.build.as_deref()
            ),
            (
                &id(1),
                Some(made.locator.holder_pid),
                &made.locator.socket,
                None
            )
        );
        assert!(build.stats.is_some());
        assert_eq!(build.contained, in_terminal_scope(pid));
        if cfg!(target_os = "linux") {
            assert_eq!(
                build.contained,
                Some(scoped),
                "the runtime's own verdict was {verdict:?}"
            );
        }
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}

/// A terminal running `program` through `sh -c`, as `spec` makes one.
fn running(terminal_id: &TerminalId, program: &str) -> TerminalSpec {
    let mut made = spec(terminal_id, "/");
    made.process.argv = ["/bin/sh", "-c", program].map(str::to_owned).to_vec();
    made
}

/// The bytes of every `Data` event `events` holds now, failing on any failure told.
fn delivered(events: &mut StreamEvents) -> Vec<u8> {
    let mut bytes = Vec::new();
    while let Some(event) = events.try_recv() {
        match event {
            StreamEvent::Data { bytes: more, .. } => bytes.extend(more),
            StreamEvent::Failed(failure) => panic!("told {failure:?}"),
            _ => {}
        }
    }
    bytes
}

/// How long a held snapshot is watched not answering, before its stream's events are taken.
const HELD_FOR: Duration = Duration::from_millis(500);

/// Asks `probe` again every 20 ms until `done` holds of its answer or `bound` has passed, as
/// `expect.poll` does, and gives back the last answer for the caller to assert on.
async fn polled<T, F: Future<Output = T>>(
    bound: Duration,
    mut probe: impl FnMut() -> F,
    done: impl Fn(&T) -> bool,
) -> T {
    let deadline = Instant::now() + bound;
    loop {
        let seen = probe().await;
        if done(&seen) || Instant::now() >= deadline {
            return seen;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The holder's offset, as a connection of the test's own reads it.
async fn offset_of(client: &HolderClient) -> u64 {
    client.snapshot().await.unwrap().offset.get()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn holds_a_streams_snapshot_until_it_has_delivered_the_output_before_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(running(&id(1), "exec cat")).await.unwrap());
        let mut attached = runtime.attach(&made).await.unwrap();
        // Untaken, these fill the stream's events and those queued behind them, so the stream
        // reads no further: the echo the holder sends next waits behind them all.
        for at in 0..2 * EVENTS_QUEUED {
            let cols = if at % 2 == 0 { 81 } else { 82 };
            let size = Size {
                cols: cols.try_into().unwrap(),
                rows: 24.try_into().unwrap(),
            };
            attached.stream.resize(size).await.unwrap();
        }
        attached.stream.write(b"hello\n");
        // Read on a connection of its own, the holder's offset says it has the echo.
        let options = ClientOptions {
            connect: CONNECT_FOR,
            ..ClientOptions::default()
        };
        let (client, _events) = connect(&made.locator.socket, &options).await.unwrap();
        let from = attached.offset.get();
        let client = &client;
        let echoed = polled(
            Duration::from_secs(10),
            || offset_of(client),
            |&at| at > from,
        )
        .await;
        assert_ne!(echoed, from);
        client.end();
        let (held, snapshot, mut taken) = {
            let mut waiting = std::pin::pin!(attached.stream.snapshot());
            let mut taken = Vec::new();
            let (held, snapshot) = match tokio::time::timeout(HELD_FOR, &mut waiting).await {
                Ok(snapshot) => (false, snapshot.unwrap()),
                // Taken a batch at a time between looks at the snapshot, so the stream can queue
                // more.
                Err(_) => loop {
                    if let Ok(snapshot) =
                        tokio::time::timeout(Duration::from_millis(5), &mut waiting).await
                    {
                        break (true, snapshot.unwrap());
                    }
                    while let Some(event) = attached.events.try_recv() {
                        taken.push(event);
                    }
                },
            };
            (held, snapshot, taken)
        };
        // What was queued as the snapshot came back, taken before the stream can queue more.
        while let Some(event) = attached.events.try_recv() {
            taken.push(event);
        }
        let mut output = Vec::new();
        let mut next = from;
        for event in taken {
            match event {
                StreamEvent::Data { at, bytes } => {
                    assert_eq!(at.offset.get(), next);
                    next += u64::try_from(bytes.len()).unwrap();
                    output.extend(bytes);
                }
                StreamEvent::Failed(failure) => panic!("told {failure:?}"),
                _ => {}
            }
        }
        let behind = usize::try_from(snapshot.offset.get() - from).unwrap();
        assert_eq!(
            (held, behind > 0, output.get(..behind).map(<[u8]>::len)),
            (true, true, Some(behind))
        );
        drop(attached);
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn confirms_a_resize_by_the_size_the_readers_holder_reports() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(running(&id(1), "exec cat")).await.unwrap());
        let mut attached = runtime.attach(&made).await.unwrap();
        let asked = Size {
            cols: 100.try_into().unwrap(),
            rows: 30.try_into().unwrap(),
        };
        attached.stream.resize(asked).await.unwrap();
        assert_eq!(attached.stream.size(), (asked, 1));
        let mut resized = Vec::new();
        while let Some(event) = attached.events.try_recv() {
            if let StreamEvent::Resized(size) = event {
                resized.push(size);
            }
        }
        assert_eq!(resized, [asked]);
        drop(attached);
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}

/// What the ring test's program floods once told to: three rings, past the two the test asks its
/// holder to read after the attach, and no more, since a debug holder's engine spends seconds of
/// CPU on every few MiB.
///
/// One run of `y`, with no newlines: macOS's tty writes a newline's `\r` and `\n` to its output
/// queue one at a time, and when the queue fills between them it writes the whole newline again,
/// `\r\r\n`, so a flood of lines comes out a few KiB longer than it was written. A run of plain
/// bytes is copied whole on every kernel, so the holder reads exactly `FLOOD` of them.
const FLOOD: usize = 3 * RING_BYTES;

/// What the ring test's program prints once its flood has ended, on a line of its own: text the
/// flood doesn't hold, and nothing typed or echoed, so the screen shows it only once the holder
/// has read the flood.
const FLOODED: &str = "flood-over";

/// What the ring test types to its program to start the flood: the line its `read` waits for.
const TYPED: &str = "\n";

/// A newline as the holder reads it: the terminal's ONLCR writes each `\n` as `\r\n`.
const ONLCR: &str = "\r\n";

/// All the ring test's program writes past the attach, as the holder reads it: the newline typed
/// to it, echoed; the flood; the newline that ends it; and `FLOODED`'s line.
const FLOOD_OUTPUT: usize = ONLCR.len() + FLOOD + ONLCR.len() + FLOODED.len() + ONLCR.len();

/// What the ring test's holder may read past `FLOOD_OUTPUT` without `FLOODED` showing before the
/// test takes the program as writing what it shouldn't: room for the `\r` a macOS tty may write
/// again for each of the few newlines around the flood.
const OVERRUN: usize = 4 << 10;

/// How long the ring test's holder may read nothing, or leave a look unanswered, before the test
/// takes it as stuck.
const FLOOD_STALL: Duration = Duration::from_secs(10);

/// How long the ring test waits for the flood however it goes: the runtime that bounds the test
/// by `STUCK` is blocked meanwhile, so this is the bound, kept under `STUCK` less `CONNECT_FOR`.
const FLOOD_WALL: Duration = Duration::from_secs(25);

/// How the ring test's wait for its flood ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FloodEnd {
    /// The screen showed `FLOODED`.
    Shown,
    /// The holder's offset stood still, or a look went unanswered, for `FLOOD_STALL`.
    Stalled,
    /// The holder read past `FLOOD_OUTPUT` and `OVERRUN` with `FLOODED` not shown.
    Overran,
    /// `FLOOD_WALL` passed with the holder still reading, or with a look still unanswered.
    Walled,
}

/// The ring test's wait for its flood, as it ended.
#[derive(Debug)]
struct FloodWait {
    end: FloodEnd,
    /// The holder's last offset seen.
    reached: u64,
    /// How long that offset had stood still.
    still_for: Duration,
    took: Duration,
}

/// Watches the holder through `client`, a look every 20 ms, until its screen shows `FLOODED`: the
/// flood is finite, so a holder still reading it is waited for however loaded the host, up to
/// `FLOOD_WALL`. `from` is the offset the program's output starts at.
async fn flood_shown(client: &HolderClient, from: u64) -> FloodWait {
    let began = Instant::now();
    let past_end = from + u64::try_from(FLOOD_OUTPUT + OVERRUN).unwrap();
    let (mut reached, mut moved) = (from, began);
    loop {
        let look = async {
            let shown = client.screen(Count::new(0).unwrap()).await.unwrap();
            (shown.text().contains(FLOODED), offset_of(client).await)
        };
        let left = FLOOD_WALL.saturating_sub(began.elapsed());
        let looked = tokio::time::timeout(FLOOD_STALL.min(left), look).await;
        let now = Instant::now();
        let end = match looked {
            Err(_) if now - began >= FLOOD_WALL => Some(FloodEnd::Walled),
            Err(_) => Some(FloodEnd::Stalled),
            Ok((true, at)) => {
                reached = at;
                Some(FloodEnd::Shown)
            }
            Ok((false, at)) => {
                if at != reached {
                    (reached, moved) = (at, now);
                }
                if reached > past_end {
                    Some(FloodEnd::Overran)
                } else if now - moved >= FLOOD_STALL {
                    Some(FloodEnd::Stalled)
                } else if now - began >= FLOOD_WALL {
                    Some(FloodEnd::Walled)
                } else {
                    None
                }
            }
        };
        if let Some(end) = end {
            return FloodWait {
                end,
                reached,
                still_for: now - moved,
                took: now - began,
            };
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_a_stream_its_holders_ring_has_run_past_as_behind() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        // It floods only once told to, and then stops: a holder flooding can take past the
        // product's bound to answer the attach or the close on a loaded host.
        let made = holders.keep(
            runtime
                .create(running(
                    &id(1),
                    &format!(
                        "read line; yes | tr -d '\\n' | head -c {FLOOD}; echo; echo {FLOODED}; \
                         exec cat"
                    ),
                ))
                .await
                .unwrap(),
        );
        let mut attached = runtime.attach(&made).await.unwrap();
        // This thread blocked from before the flood, the stream reads nothing past the attach
        // while a connection of the test's own tells the program to flood and waits until the
        // holder's screen shows what the program prints after it, so the holder has read it all.
        let from = attached.offset.get();
        let socket = made.locator.socket.clone();
        let wait = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let options = ClientOptions {
                        connect: CONNECT_FOR,
                        writer: true,
                        ..ClientOptions::default()
                    };
                    let (client, _events) = connect(&socket, &options).await.unwrap();
                    assert!(client.hello().writer, "the writer slot was taken");
                    client.input(TYPED.as_bytes()).unwrap();
                    let wait = flood_shown(&client, from).await;
                    client.end();
                    wait
                })
        })
        .join()
        .unwrap();
        let ring = u64::try_from(RING_BYTES).unwrap();
        assert_eq!(
            (wait.end, wait.reached - from > 2 * ring),
            (FloodEnd::Shown, true),
            "the holder read {} of the program's {FLOOD_OUTPUT} bytes past the attach: {:?} after \
             {:?}, its offset still for {:?}",
            wait.reached - from,
            wait.end,
            wait.took,
            wait.still_for,
        );
        let closed = loop {
            match attached.events.recv().await.unwrap() {
                StreamEvent::Closed(why) => break why,
                StreamEvent::Failed(failure) => panic!("told {failure:?}"),
                _ => {}
            }
        };
        assert_eq!(closed, StreamEnd::Behind);
        assert!(attached.events.recv().await.is_none());
        assert!(attached.stream.is_closed());
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn hands_the_writer_slot_to_the_next_stream_once_the_last_has_closed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = TempDir::new();
    let runtime = runtime(&dir, None);
    let holders = Holders::default();
    block_on(async {
        let made = holders.keep(runtime.create(running(&id(1), "exec cat")).await.unwrap());
        let first = runtime.attach(&made).await.unwrap();
        first.stream.write(b"first\n");
        first.stream.snapshot().await.unwrap();
        drop(first);
        let mut second = runtime.attach(&made).await.unwrap();
        second.stream.write(b"second\n");
        let mut output = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !String::from_utf8_lossy(&output).contains("second") {
            assert!(Instant::now() < deadline, "never echoed: {output:?}");
            second.stream.snapshot().await.unwrap();
            output.extend(delivered(&mut second.events));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(second);
        holders.close(&runtime, &made).await.unwrap();
        runtime.shutdown().await;
    });
}
