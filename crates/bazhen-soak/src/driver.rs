//! `bazhen-soak run`: a real daemon on holders under design §12.4's load and churn, for hours, then
//! the judge's verdict on what it recorded. The long-life profile is the gate's without the
//! daemon's restarts, so the one daemon's memory and echo are read over its whole life; a run
//! whose daemon dies ends there.
//!
//! The load is shells running `bazhen-soak worker` (agent-stream replays, floods, idle shells and
//! one that echoes). The churn kills the daemon outright and restarts it, attaches views and
//! detaches them, and closes an idle shell and opens another. A replay stays viewed throughout,
//! and keystrokes typed through the echo shell's view are timed until their echo. Every so often
//! the driver samples the daemon, every holder over its own protocol (so also while the daemon is
//! down), the terminals' states and the PTYs; every few minutes it holds the churn and takes a
//! settled sample, whose counts must be back at their baselines.
//!
//! Everything goes to the run's directory as it happens, as JSON lines, so a run cut short keeps
//! its evidence: `events.jsonl` (the driver's), `workers/<name>.jsonl` (each worker's),
//! `echo.jsonl`, `driver.log`, `daemon.log` (each line stamped as it arrived), then the verdict.
//! Faults are recorded, never returned: the run goes to its end and the judge reports them all.
//!
//! The contract the judge relies on: names are never reused; `open` is recorded once the daemon has
//! made the terminal; `close` before the close is asked for; and an attach's `t` is when its
//! snapshot had arrived, so whatever a worker wrote a second before is in that snapshot or in the
//! stream the attach then reads for seconds more.

mod daemon;
mod echo;
pub(crate) mod profile;
mod view;

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bazhen_client::Method;
use bazhen_holder_engine::Size;
use bazhen_holder_proto::body::{Count, Stats};
use bazhen_protocol::agents::{
    Agent, AgentCommand, AgentCommandResponse, AgentState, HarnessId, LaunchAgentRequest,
    LaunchAgentResponse, RespawnAgentRequest, Signal, SignalAgentRequest, StateSnapshot,
};
use bazhen_protocol::shells::{CloseShellRequest, OpenShellRequest, ShellCommandResponse};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_runtime_holder::{ClientOptions, HolderClient};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use tokio::sync::watch;
use tokio::task::JoinSet;

use self::daemon::Daemon;
use self::echo::{Echo, EchoOptions};
use self::profile::{Fault, MODES, Profile};
use self::view::View;
use crate::event::{DaemonSample, Event, HolderSample, Phase, Sample, TerminalSample, number};
use crate::sample::least::{LeastUse, least_fds};
use crate::sample::maps;
use crate::sample::read::{self, Host, host_names, rss_of};
use crate::sample::{HostNames, kinds_of};
use crate::screen::{SIZE, attach_markers, screen_of, split_at_cursor};
use crate::worker::Mode;

const SEC: Duration = Duration::from_secs(1);

/// How many times a settled sample reads each process's fds, keeping the least: a connection
/// passing through, the daemon polling a holder say, isn't a leak, and a leak is there every time.
const SETTLED_READS: usize = 5;
/// Past the daemon's keep-alive, so no connection of the driver's is counted as the daemon's.
const KEEP_ALIVE: Duration = Duration::from_secs(6);
/// How many times a seam step tries each terminal for output that pauses.
const SEAM_ATTEMPTS: usize = 5;
/// How long a closed shell's worker has to go before it counts as outliving its holder.
const ORPHAN_AFTER: Duration = Duration::from_secs(5);
/// How many of the last round's attaches run at once.
const FINAL_ATTACHES_AT_ONCE: usize = 6;
/// How long a holder gets to answer: one that doesn't is missing from the sample, not its end.
const HOLDER_WITHIN: Duration = Duration::from_secs(5);
/// A step that takes longer is logged.
const SLOW_STEP: Duration = Duration::from_secs(30);
/// How long settling waits for every terminal to run.
const SETTLE_WITHIN: Duration = Duration::from_secs(20);
/// How long the agent may take to come up, or to have a session it can resume.
const AGENT_UP: Duration = Duration::from_secs(60);
/// How long the agent may take to exit once signalled.
const AGENT_EXIT: Duration = Duration::from_secs(30);
/// How often the agent's state is asked after.
const AGENT_POLL: Duration = Duration::from_millis(250);
/// What the agent is told, once: on the fake model, it answers with a line of text.
const PROMPT: &str = "hello";

/// Now, in ms since the epoch, as a record's time.
pub(crate) fn now_ms() -> f64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    number(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// When a window that opened at `from` ends, recorded at `now`: never short of what was asked,
/// unless the daemon died, which ends it there.
pub(crate) fn window_end(from: f64, measure: Duration, now: f64, died: bool) -> f64 {
    if died {
        now
    } else {
        now.max(from + ms(measure))
    }
}

/// What a churn step came to, when it didn't fail: done, or nothing it could do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Skipped,
}

/// A churn step, as its records name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Restart,
    Rotate,
    Seam,
    Idle,
    Agent,
    Settled,
    Fault,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Rotate => "rotate",
            Self::Seam => "seam",
            Self::Idle => "idle",
            Self::Agent => "agent",
            Self::Settled => "settled",
            Self::Fault => "fault",
        }
    }

    /// Whether it holds the views lane (rotating attaches, seams), and the terminals lane
    /// (shells): a step in both waits for both to empty.
    fn lanes(self) -> (bool, bool) {
        match self {
            Self::Rotate | Self::Seam => (true, false),
            Self::Idle | Self::Agent => (false, true),
            Self::Restart | Self::Settled | Self::Fault => (true, true),
        }
    }
}

/// What a terminal runs: a worker in a mode, or the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    Worker(Mode),
    Agent,
}

impl Load {
    fn name(self) -> &'static str {
        match self {
            Self::Worker(mode) => mode.name(),
            Self::Agent => "agent",
        }
    }
}

#[derive(Debug, Clone)]
struct Terminal {
    name: String,
    load: Load,
    id: String,
    /// The worker's pid, once its record says so; the agent has no record.
    pid: Option<u32>,
    /// When the worker started, in ms since the epoch, once its record says so.
    started: Option<f64>,
    /// Set once the driver begins closing it: from then on its holder may go at any moment.
    closing: bool,
    /// The holder's child, the shell, by the holder's latest word: it must go with its holder.
    child_pid: Option<u32>,
    /// The holder itself, by its latest word: it must go once its terminal is closed.
    holder_pid: Option<u32>,
}

/// Which of a closed terminal's processes are still alive, by `alive`: its worker, its shell and
/// its holder, any of which, outliving the close, may hold its PTY open.
fn outliving(terminal: &Terminal, alive: impl Fn(u32) -> bool) -> Vec<u32> {
    let mut pids = Vec::new();
    for pid in [terminal.pid, terminal.child_pid, terminal.holder_pid]
        .into_iter()
        .flatten()
    {
        if !pids.contains(&pid) && alive(pid) {
            pids.push(pid);
        }
    }
    pids
}

fn is_alive(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    // One the floor won't probe isn't one of the soak's.
    bazhen_host_guard::is_alive(pid).unwrap_or(false)
}

/// What a step that failed on `terminal` comes to: nothing, when the driver itself was closing that
/// terminal under it, as the views lane's steps run beside the one closing idle shells. Any other
/// failure is the step's own.
fn closed_under<T>(closing: bool, error: String) -> Result<Option<T>, String> {
    if closing { Ok(None) } else { Err(error) }
}

fn running(agent: &Agent) -> bool {
    agent.state == AgentState::Running
}

fn exited(agent: &Agent) -> bool {
    agent.state == AgentState::Exited
}

/// The terminals `/v1/state` shows, by id, with their states.
fn shown(state: &StateSnapshot) -> Vec<(String, String)> {
    let shells = state
        .shells
        .iter()
        .map(|s| (s.id.to_string(), s.state.as_str().to_owned()));
    let agents = state.agents.iter().filter_map(|a| {
        let id = a.terminal_id.as_ref()?;
        Some((id.to_string(), a.state.as_str().to_owned()))
    });
    shells.chain(agents).collect()
}

/// `word` as `sh` reads it back: quoted, unless it needs none.
fn quoted(word: &str) -> String {
    let plain = word
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-=,".contains(&b));
    if plain && !word.is_empty() {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A view kept open across the churn, and when its snapshot had arrived.
#[derive(Debug)]
struct Kept {
    name: String,
    view: View,
    at: f64,
}

/// One soak run, from its first terminal to its verdict.
#[derive(Debug)]
struct Soak {
    profile: Profile,
    out: PathBuf,
    faults: Vec<Fault>,
    /// Where a large block's first bytes are copied, if anywhere.
    heads: Option<PathBuf>,
    /// The large blocks recorded in the daemon's life, by its pid and where each lies, each once.
    blocks_seen: Mutex<HashSet<(u32, u64, u64)>>,
    daemon: Arc<Daemon>,
    events: Mutex<File>,
    log: Mutex<File>,
    terminals: Mutex<Vec<Terminal>>,
    counts: Mutex<HashMap<&'static str, u32>>,
    idle: Mutex<VecDeque<String>>,
    daemon_up: AtomicBool,
    stopping: AtomicBool,
    /// Set as the run stops its daemon, whose exit from then on is no death.
    stopping_daemon: AtomicBool,
    /// Whether a settled sample is being taken, which the regular samples keep out of.
    settling: AtomicBool,
    /// The churn's two lanes: views (rotating attaches, seams), and terminals (shells).
    views_lane: tokio::sync::Mutex<()>,
    terminals_lane: tokio::sync::Mutex<()>,
    /// Held while the driver has the holders' connections to itself.
    holders: tokio::sync::Mutex<()>,
    rotation: AtomicUsize,
    /// Each seam group's turn: which of its terminals the next seam step tries.
    seam_turns: Mutex<[usize; 3]>,
    log_offsets: Mutex<HashMap<PathBuf, u64>>,
    viewed: tokio::sync::Mutex<Vec<Kept>>,
    echo: tokio::sync::Mutex<Option<Echo>>,
    /// True once a daemon nothing restarts has died.
    died: watch::Sender<bool>,
    names: HostNames,
    /// The model the agent takes its turns on, kept for the run.
    model: FakeAnthropic,
    /// The agent's id, once it is launched.
    agent: Mutex<Option<String>>,
    /// Bumped for each command the agent is sent, each under a key of its own.
    agent_commands: AtomicUsize,
}

/// The kinds of output a seam step tries a terminal of, one each: replays pause between turns,
/// floods between bursts, idle and echo shells between markers.
const SEAM_GROUPS: [&[Mode]; 3] = [&[Mode::Replay], &[Mode::Flood], &[Mode::Idle, Mode::Echo]];

impl Soak {
    fn new(
        profile: Profile,
        out: PathBuf,
        faults: Vec<Fault>,
        heads: Option<PathBuf>,
    ) -> Result<Self, String> {
        let made = |e: std::io::Error| format!("making {}: {e}", out.display());
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(made)?;
        }
        // A directory of its own: records appended to an earlier run's would be judged with them.
        fs::create_dir(&out).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                format!(
                    "{} already exists: a run writes into a new directory",
                    out.display()
                )
            } else {
                made(e)
            }
        })?;
        fs::create_dir(out.join("workers")).map_err(made)?;
        let append = |name: &str| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(out.join(name))
                .map_err(|e| format!("opening {name}: {e}"))
        };
        let model = FakeAnthropic::start().map_err(|e| e.to_string())?;
        let daemon = Daemon::lay_out(&out.join("daemon.log"), model.url())?;
        let names = host_names(&daemon.home);
        Ok(Self {
            events: Mutex::new(append("events.jsonl")?),
            log: Mutex::new(append("driver.log")?),
            profile,
            out,
            faults,
            heads,
            blocks_seen: Mutex::new(HashSet::new()),
            daemon: Arc::new(daemon),
            terminals: Mutex::new(Vec::new()),
            counts: Mutex::new(HashMap::new()),
            idle: Mutex::new(VecDeque::new()),
            daemon_up: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            stopping_daemon: AtomicBool::new(false),
            settling: AtomicBool::new(false),
            views_lane: tokio::sync::Mutex::new(()),
            terminals_lane: tokio::sync::Mutex::new(()),
            holders: tokio::sync::Mutex::new(()),
            rotation: AtomicUsize::new(0),
            seam_turns: Mutex::new([0; 3]),
            log_offsets: Mutex::new(HashMap::new()),
            viewed: tokio::sync::Mutex::new(Vec::new()),
            echo: tokio::sync::Mutex::new(None),
            died: watch::Sender::new(false),
            names,
            model,
            agent: Mutex::new(None),
            agent_commands: AtomicUsize::new(0),
        })
    }

    fn record(&self, event: &Event) {
        let line = serde_json::to_string(event).unwrap_or_default();
        let mut file = lock(&self.events);
        if writeln!(file, "{line}").is_err() {
            drop(file);
            self.log("writing a record failed");
        }
    }

    fn log(&self, line: &str) {
        // The log can't end a run.
        let _ = writeln!(lock(&self.log), "{} {line}", jiff::Timestamp::now());
    }

    fn stepped(&self, step: &str, failed: Option<String>) {
        self.record(&Event::Step {
            t: now_ms(),
            step: step.to_owned(),
            ok: failed.is_none(),
            why: failed,
        });
    }

    /// `call` on the daemon, off the runtime: a request over its socket blocks.
    async fn on_daemon<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Daemon) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let daemon = Arc::clone(&self.daemon);
        tokio::task::spawn_blocking(move || call(&daemon))
            .await
            .map_err(|e| format!("a call to the daemon failed: {e}"))?
    }

    async fn state(&self) -> Result<StateSnapshot, String> {
        self.on_daemon(Daemon::state).await
    }

    fn next_name(&self, load: Load) -> String {
        let load = load.name();
        let mut counts = lock(&self.counts);
        let n = counts.entry(load).or_insert(0);
        *n += 1;
        format!("{}{n}", load.chars().next().unwrap_or('w'))
    }

    fn terminal(&self, name: &str) -> Option<Terminal> {
        lock(&self.terminals)
            .iter()
            .find(|t| t.name == name)
            .cloned()
    }

    fn by_id(&self, id: &str) -> Option<Terminal> {
        lock(&self.terminals).iter().find(|t| t.id == id).cloned()
    }

    fn update(&self, name: &str, change: impl FnOnce(&mut Terminal)) {
        if let Some(t) = lock(&self.terminals).iter_mut().find(|t| t.name == name) {
            change(t);
        }
    }

    fn up(&self) -> bool {
        self.daemon_up.load(Ordering::SeqCst)
    }

    async fn run(self: Arc<Self>) {
        let written = serde_json::json!({
            "name": self.profile.name,
            "hours": self.profile.hours,
            "faults": self.faults.iter().map(|f| f.name()).collect::<Vec<_>>(),
        });
        if let Err(e) = fs::write(self.out.join("profile.json"), format!("{written}\n")) {
            self.log(&format!("writing profile.json: {e}"));
        }
        let mut tasks = JoinSet::new();
        let ran = async {
            Arc::clone(&self).begin(&mut tasks).await?;
            Arc::clone(&self).soak(&mut tasks).await;
            Ok::<_, String>(())
        };
        if let Err(e) = ran.await {
            self.log(&format!("the run stopped early: {e}"));
        }
        self.end(tasks).await;
    }

    /// The daemon on holders, and the load.
    async fn begin(self: Arc<Self>, tasks: &mut JoinSet<()>) -> Result<(), String> {
        self.on_daemon(Daemon::start).await?;
        self.daemon_up.store(true, Ordering::SeqCst);
        if self.profile.restart.is_none() {
            tasks.spawn(Arc::clone(&self).end_on_death());
        }
        for mode in MODES {
            for _ in 0..Profile::load(mode) {
                self.open_worker(mode).await?;
            }
        }
        self.open_agent().await?;
        self.view().await?;
        self.start_echo().await
    }

    /// Records the death of a daemon nothing restarts, and ends the run: what came after would
    /// judge a daemon that is gone.
    async fn end_on_death(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if self.stopping_daemon.load(Ordering::SeqCst) {
                return;
            }
            if let Some(why) = self.daemon.exited() {
                self.daemon_up.store(false, Ordering::SeqCst);
                self.record(&Event::Daemon {
                    t: now_ms(),
                    up: false,
                    why: Some(format!("it {why}")),
                });
                self.log(&format!("the daemon died: it {why}; ending the run"));
                self.died.send_replace(true);
                return;
            }
        }
    }

    /// The keystroke timer, on a thread of its own, driving the echo shell's view.
    async fn start_echo(&self) -> Result<(), String> {
        let Some(e1) = self.terminal("e1") else {
            return Ok(());
        };
        let w = self.profile.worker;
        let flood_starts = lock(&self.terminals)
            .iter()
            .filter(|t| t.load == Load::Worker(Mode::Flood))
            .map(|t| t.started.unwrap_or(0.0))
            .collect();
        let echo = Echo::start(EchoOptions {
            socket: bazhen_testkit::socket_of(&self.daemon.home),
            terminal: e1.id,
            out: self.out.join("echo.jsonl"),
            every: self.profile.echo_every,
            flood_on: w.flood_on,
            flood_off: w.flood_off,
            flood_starts,
        })
        .await?;
        *self.echo.lock().await = Some(echo);
        Ok(())
    }

    /// The argv a worker named `name` runs as, typed into its shell.
    fn worker_line(&self, mode: Mode, name: &str) -> Result<String, String> {
        let exe = std::env::current_exe().map_err(|e| format!("finding this binary: {e}"))?;
        let w = self.profile.worker;
        let millis = |d: Duration| d.as_millis().to_string();
        let jsonl = self.out.join("workers").join(format!("{name}.jsonl"));
        let mut argv = vec![
            exe.display().to_string(),
            "worker".to_owned(),
            mode.name().to_owned(),
            name.to_owned(),
            jsonl.display().to_string(),
            "--probe-every".to_owned(),
            millis(w.probe_every),
            "--lines-per-second".to_owned(),
            w.lines_per_second.to_string(),
            "--flood-on".to_owned(),
            millis(w.flood_on),
            "--flood-off".to_owned(),
            millis(w.flood_off),
            "--marker-every".to_owned(),
            millis(w.marker_every),
        ];
        if self.faults.contains(&Fault::SlowProbe) && name == "r3" {
            argv.extend(["--slow-probe".to_owned(), "150".to_owned()]);
        }
        let line: Vec<String> = argv.iter().map(|w| quoted(w)).collect();
        Ok(format!("{}\r", line.join(" ")))
    }

    /// A shell running a worker in `mode`, under a name never used before.
    async fn open_worker(&self, mode: Mode) -> Result<String, String> {
        let name = self.next_name(Load::Worker(mode));
        let request = OpenShellRequest {
            idempotency_key: format!("soak-{name}"),
            linked_agent_id: None,
            cwd: Some(self.daemon.work()),
            theme: None,
            cols: None,
            rows: None,
        };
        let opened: ShellCommandResponse = self
            .on_daemon(move |d| d.call(Method::Post, "/v1/shells", Some(&request)))
            .await?;
        let id = opened.terminal_id.to_string();
        let state = self.state().await?;
        let command = state
            .shells
            .iter()
            .find(|s| s.id.to_string() == id)
            .and_then(|s| s.attach_command.clone())
            .unwrap_or_default();
        if !command.starts_with("bazhen terminals attach") {
            return Err(format!("{name} is not on the holder runtime: {command}"));
        }
        lock(&self.terminals).push(Terminal {
            name: name.clone(),
            load: Load::Worker(mode),
            id: id.clone(),
            pid: None,
            started: None,
            closing: false,
            child_pid: None,
            holder_pid: None,
        });
        self.record(&Event::Open {
            t: now_ms(),
            name: name.clone(),
            load: mode.name().to_owned(),
        });
        let line = self.worker_line(mode, &name)?;
        let socket = bazhen_testkit::socket_of(&self.daemon.home);
        let mut view = View::open(&socket, &id, AttachmentMode::Interactive, SIZE).await?;
        view.drive().await?;
        view.type_bytes(line.as_bytes())?;
        let started = self.started(&name).await;
        view.close().await;
        let (pid, t) = started?;
        self.update(&name, |t_| {
            t_.pid = Some(pid);
            t_.started = Some(t);
        });
        if mode == Mode::Idle {
            lock(&self.idle).push_back(name.clone());
        }
        Ok(name)
    }

    /// The agent, on the fake model, given one turn, so that a respawn has a session to resume: a
    /// TUI asked to resume a session with none exits as soon as it starts.
    async fn open_agent(&self) -> Result<(), String> {
        let request = LaunchAgentRequest {
            idempotency_key: "soak-agent".to_owned(),
            harness: HarnessId::ClaudeCode,
            cwd: self.daemon.work(),
            project: None,
            theme: None,
            cols: None,
            rows: None,
            name: None,
            compact_window_tokens: None,
            model: None,
            permission_mode: None,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,
        };
        let launched: LaunchAgentResponse = self
            .on_daemon(move |d| d.call(Method::Post, "/v1/agents", Some(&request)))
            .await?;
        let id = launched.agent_id.to_string();
        *lock(&self.agent) = Some(id.clone());
        let running = self
            .agent_until(&id, "the agent running", AGENT_UP, running)
            .await?;
        let terminal = running
            .terminal_id
            .ok_or("the running agent has no terminal")?
            .to_string();
        let name = self.next_name(Load::Agent);
        lock(&self.terminals).push(Terminal {
            name: name.clone(),
            load: Load::Agent,
            id: terminal.clone(),
            pid: None,
            started: None,
            closing: false,
            child_pid: None,
            holder_pid: None,
        });
        self.record(&Event::Open {
            t: now_ms(),
            name,
            load: Load::Agent.name().to_owned(),
        });
        self.prompt(&terminal, PROMPT).await?;
        self.agent_until(&id, "the agent's session to resume", AGENT_UP, |a| {
            a.resumable
        })
        .await
        .map(drop)
    }

    /// Submits `text` in the agent's TUI through a view, as a person would. Until the TUI draws
    /// the text it may hold it as a paste and take an Enter for a newline in it, so Enter waits for
    /// one more copy of `text` on the cursor's row, where the TUI takes input: a copy on another
    /// row, a startup tip say, never counts. `text` must fit on one row.
    async fn prompt(&self, terminal: &str, text: &str) -> Result<(), String> {
        let socket = bazhen_testkit::socket_of(&self.daemon.home);
        let mut view = View::open(&socket, terminal, AttachmentMode::Interactive, SIZE).await?;
        let at_cursor = |bytes: &[u8]| split_at_cursor(bytes, SIZE).1.matches(text).count();
        let typed = async {
            view.drive().await?;
            view.snapshotted().await?;
            let before = at_cursor(&view.received());
            view.type_bytes(text.as_bytes())?;
            view.shows("the typed prompt on the cursor's row", |bytes| {
                at_cursor(bytes) > before
            })
            .await?;
            view.type_bytes(b"\r")
        }
        .await;
        view.close().await;
        typed
    }

    /// The agent `id` once `ready` holds of it, as `/v1/state` shows it, within `within`.
    async fn agent_until(
        &self,
        id: &str,
        what: &str,
        within: Duration,
        ready: impl Fn(&Agent) -> bool,
    ) -> Result<Agent, String> {
        let asked = Instant::now();
        loop {
            let state = self.state().await?;
            let agent = state.agents.into_iter().find(|a| a.id.to_string() == id);
            if let Some(agent) = agent.filter(|a| ready(a)) {
                return Ok(agent);
            }
            if asked.elapsed() > within {
                return Err(format!("{what} took over {within:?}"));
            }
            tokio::time::sleep(AGENT_POLL).await;
        }
    }

    /// Sends the agent `id` a command, `verb`, under a key of its own.
    async fn command_agent<B: serde::Serialize + Send + 'static>(
        &self,
        id: &str,
        verb: &str,
        request: impl FnOnce(String) -> B,
    ) -> Result<(), String> {
        let n = self.agent_commands.fetch_add(1, Ordering::SeqCst);
        let body = request(format!("soak-agent-{verb}-{n}"));
        let path = format!("/v1/agents/{id}/{verb}");
        self.on_daemon(move |d| {
            d.call::<AgentCommandResponse>(Method::Post, &path, Some(&body))
                .map(drop)
        })
        .await
    }

    /// Signals the agent `id` at `generation` with `signal`.
    async fn signal_agent(&self, id: &str, generation: u64, signal: Signal) -> Result<(), String> {
        self.command_agent(id, "signal", |key| SignalAgentRequest {
            idempotency_key: key,
            generation,
            signal,
        })
        .await
    }

    /// Makes the agent exit, then respawns it, as a person restarting it would.
    async fn cycle_agent(&self) -> Result<Outcome, String> {
        let Some(id) = lock(&self.agent).clone() else {
            return Ok(Outcome::Skipped);
        };
        let up = self
            .agent_until(&id, "the agent running", AGENT_EXIT, running)
            .await?;
        let generation = up.generation.ok_or("the running agent has no generation")?;
        self.signal_agent(&id, generation, Signal::Sigterm).await?;
        let ended = self
            .agent_until(&id, "the agent's exit", AGENT_EXIT, exited)
            .await;
        let exited = if let Ok(exited) = ended {
            exited
        } else {
            self.log("the agent didn't exit on SIGTERM; sending SIGKILL");
            self.signal_agent(&id, generation, Signal::Sigkill).await?;
            self.agent_until(&id, "the agent's exit", AGENT_EXIT, exited)
                .await?
        };
        if !exited.resumable || !exited.commands.contains(&AgentCommand::Respawn) {
            return Err(format!(
                "the agent exited unable to respawn: resumable {}, commands {:?}",
                exited.resumable, exited.commands
            ));
        }
        let generation = exited.generation.unwrap_or(generation);
        self.command_agent(&id, "respawn", |key| RespawnAgentRequest {
            idempotency_key: key,
            generation,
            theme: None,
            launcher_digest: None,
        })
        .await?;
        let again = self
            .agent_until(&id, "the agent running again", AGENT_UP, running)
            .await?;
        if let Some(moved) = again.terminal_id.map(|t| t.to_string()) {
            let mut terminals = lock(&self.terminals);
            if let Some(a1) = terminals.iter_mut().find(|t| t.load == Load::Agent)
                && a1.id != moved
            {
                let line = format!("the agent's terminal moved from {} to {moved}", a1.id);
                a1.id = moved;
                drop(terminals);
                self.log(&line);
            }
        }
        Ok(Outcome::Done)
    }

    /// Waits for a worker's start record: its pid and when it started.
    async fn started(&self, name: &str) -> Result<(u32, f64), String> {
        let file = self.out.join("workers").join(format!("{name}.jsonl"));
        let asked = Instant::now();
        loop {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let start = text
                .lines()
                .filter_map(|line| serde_json::from_str::<Started>(line).ok())
                .find(|line| line.kind == "start");
            if let Some(start) = start {
                return Ok((start.pid, start.t));
            }
            if asked.elapsed() > 30 * SEC {
                return Err(format!("timed out waiting for {name}'s start"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The view kept open, a replay's; the echo timer keeps the echo shell's.
    async fn view(&self) -> Result<(), String> {
        let Some(r1) = self.terminal("r1") else {
            return Ok(());
        };
        let socket = bazhen_testkit::socket_of(&self.daemon.home);
        let mut view = View::open(&socket, &r1.id, AttachmentMode::Observe, SIZE).await?;
        view.snapshotted().await?;
        *self.viewed.lock().await = vec![Kept {
            name: r1.name.clone(),
            view,
            at: now_ms(),
        }];
        // A second view's snapshot is the first use of r1's control connection, which then stays
        // while the kept view does. Made now, it comes before any settled count of this daemon's.
        self.attach(&r1.name).await.map(drop)
    }

    /// Records what each kept view saw, and closes it.
    async fn unview(&self) {
        let viewed = std::mem::take(&mut *self.viewed.lock().await);
        for Kept { name, view, at } in viewed {
            let until = now_ms();
            let (snapshot, stream) = view.taken();
            view.close().await;
            self.record_attach(name, snapshot, stream, at, until).await;
        }
    }

    /// Takes an attach's markers apart, off the runtime, a flood's being megabytes, and records it.
    async fn record_attach(
        &self,
        name: String,
        snapshot: Vec<u8>,
        stream: Vec<u8>,
        t: f64,
        until: f64,
    ) {
        let seen = tokio::task::spawn_blocking(move || {
            let (snapshot, stream) = attach_markers(&name, &snapshot, &stream, SIZE);
            Event::Attach {
                t,
                until,
                name,
                snapshot,
                stream,
            }
        })
        .await;
        match seen {
            Ok(event) => self.record(&event),
            Err(e) => self.log(&format!("taking an attach apart: {e}")),
        }
    }

    /// Attaches a view to `name`'s terminal for a few seconds, as a browser would; whether it did,
    /// which it doesn't to a terminal gone, nor while the daemon is down.
    async fn attach(&self, name: &str) -> Result<bool, String> {
        let Some(terminal) = self.terminal(name) else {
            return Ok(false);
        };
        if !self.up() {
            return Ok(false);
        }
        let socket = bazhen_testkit::socket_of(&self.daemon.home);
        let mut view = View::open(&socket, &terminal.id, AttachmentMode::Observe, SIZE).await?;
        let watched = async {
            view.snapshotted().await?;
            let t = now_ms();
            tokio::time::sleep(self.profile.attach_hold).await;
            Ok::<_, String>(t)
        }
        .await;
        let until = now_ms();
        let (snapshot, stream) = view.taken();
        view.close().await;
        self.record_attach(name.to_owned(), snapshot, stream, watched?, until)
            .await;
        Ok(true)
    }

    /// The churn and the samples, each on its own timer, until the window ends.
    async fn soak(self: Arc<Self>, tasks: &mut JoinSet<()>) {
        let p = self.profile.clone();
        let started = Instant::now();
        if let Some(restart) = p.restart {
            self.every(tasks, restart.every, Step::Restart);
        }
        self.every(tasks, p.rotate_every, Step::Rotate);
        self.every(tasks, p.seam_every, Step::Seam);
        self.every(tasks, p.idle_churn_every, Step::Idle);
        self.every(tasks, p.agent_cycle_every, Step::Agent);
        self.every(tasks, p.settle_every, Step::Settled);
        let sampling = Arc::clone(&self);
        tasks.spawn(async move {
            let mut tick = interval(p.sample_every);
            loop {
                tick.tick().await;
                if sampling.stopping.load(Ordering::SeqCst) {
                    return;
                }
                if !sampling.settling.load(Ordering::SeqCst) {
                    sampling.take_sample(false).await;
                }
            }
        });
        if self.faults.contains(&Fault::CloseHolder) {
            let faulting = Arc::clone(&self);
            tasks.spawn(async move {
                tokio::time::sleep(p.warmup / 2).await;
                faulting.run_step(Step::Fault).await;
            });
        }
        let mut died = self.died.subscribe();
        if died_before(&mut died, started + p.warmup).await {
            return;
        }
        let from = now_ms();
        self.record(&Event::Window {
            t: from,
            phase: Phase::Measure,
        });
        let died = died_before(&mut died, Instant::now() + p.measure).await;
        self.record(&Event::Window {
            t: window_end(from, p.measure, now_ms(), died),
            phase: Phase::End,
        });
    }

    /// Runs `step` every `period`, from a period on.
    fn every(self: &Arc<Self>, tasks: &mut JoinSet<()>, period: Duration, step: Step) {
        let soak = Arc::clone(self);
        tasks.spawn(async move {
            let mut tick = interval(period);
            loop {
                tick.tick().await;
                if soak.stopping.load(Ordering::SeqCst) {
                    return;
                }
                soak.run_step(step).await;
            }
        });
    }

    /// Runs one churn step in its lane, recorded. Steps in a lane run one by one; one in both
    /// waits for both lanes to empty, and holds both.
    async fn run_step(&self, step: Step) {
        let (views, terminals) = step.lanes();
        let _views = if views {
            Some(self.views_lane.lock().await)
        } else {
            None
        };
        let _terminals = if terminals {
            Some(self.terminals_lane.lock().await)
        } else {
            None
        };
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        let began = Instant::now();
        let kind = step.name();
        let outcome = match step {
            Step::Restart => self.restart().await,
            Step::Rotate => self.rotate().await,
            Step::Seam => self.seam().await,
            Step::Idle => self.churn_idle().await,
            Step::Agent => self.cycle_agent().await,
            Step::Settled => self.settled().await,
            Step::Fault => self.close_holder().await,
        };
        match outcome {
            // A step with nothing to do, an empty pool or a daemon down, did nothing to record.
            Ok(Outcome::Skipped) => {}
            Ok(Outcome::Done) => self.stepped(kind, None),
            Err(why) => {
                self.log(&format!("{kind} failed: {why}"));
                self.stepped(kind, Some(why));
            }
        }
        let took = began.elapsed();
        if took > SLOW_STEP {
            self.log(&format!("{kind} took {} s", took.as_secs()));
        }
    }

    /// Closes r2's holder behind the daemon's back.
    async fn close_holder(&self) -> Result<Outcome, String> {
        let Some(target) = self.terminal("r2") else {
            return Ok(Outcome::Skipped);
        };
        self.log("fault: closing r2's holder behind the daemon's back");
        let socket = self.daemon.holder_socket(&target.id);
        tokio::task::spawn_blocking(move || bazhen_testkit::holders::close_holder(&socket))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        Ok(Outcome::Done)
    }

    /// Holds the churn, waits for every terminal to run, and takes a settled sample.
    async fn settled(&self) -> Result<Outcome, String> {
        // From the wait on: what the driver does meanwhile would be counted as the processes'.
        self.settling.store(true, Ordering::SeqCst);
        let taken = async {
            if !self.settle().await {
                return Err(format!("not every terminal ran in {SETTLE_WITHIN:?}"));
            }
            self.take_sample(true).await;
            let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
            let load = load.split(' ').next().unwrap_or("?");
            self.log(&format!("settled; load average {load}"));
            Ok(Outcome::Done)
        }
        .await;
        self.settling.store(false, Ordering::SeqCst);
        taken
    }

    /// Waits, with the churn held, until the daemon shows every terminal of the soak's whose
    /// holder still answers as running, as it does once a restart has found their holders again;
    /// then for closed connections to go.
    async fn settle(&self) -> bool {
        let asked = Instant::now();
        loop {
            let states = match self.state().await {
                Ok(state) => {
                    let shown = shown(&state);
                    // A terminal whose holder is gone stays lost, which is the judge's to see.
                    let ours: Vec<_> = shown
                        .iter()
                        .filter(|(id, _)| {
                            self.by_id(id).is_some() && self.daemon.holder_socket(id).exists()
                        })
                        .collect();
                    if !ours.is_empty() && ours.iter().all(|(_, st)| st == "running") {
                        tokio::time::sleep(KEEP_ALIVE).await;
                        return true;
                    }
                    let states: Vec<_> = shown.iter().map(|(_, st)| st.as_str()).collect();
                    states.join(" ")
                }
                Err(e) => format!("unread: {e}"),
            };
            if asked.elapsed() > SETTLE_WITHIN {
                self.log(&format!(
                    "no settled sample: timed out waiting for every terminal running ({states})"
                ));
                return false;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn restart(&self) -> Result<Outcome, String> {
        let Some(restart) = self.profile.restart else {
            return Ok(Outcome::Skipped);
        };
        self.steer_echo(false).await;
        self.unview().await;
        self.daemon_up.store(false, Ordering::SeqCst);
        self.record(&Event::Daemon {
            t: now_ms(),
            up: false,
            why: None,
        });
        self.on_daemon(Daemon::crash).await?;
        tokio::time::sleep(restart.down).await;
        self.on_daemon(Daemon::start).await?;
        self.record(&Event::Daemon {
            t: now_ms(),
            up: true,
            why: None,
        });
        self.daemon_up.store(true, Ordering::SeqCst);
        self.view().await?;
        self.steer_echo(true).await;
        Ok(Outcome::Done)
    }

    /// Pauses or resumes the echo timer. One that doesn't answer is out of step with the driver
    /// for good, so it is stopped, and its failure recorded for the judge, rather than left to
    /// stop every restart after it.
    async fn steer_echo(&self, resume: bool) {
        let mut echo = self.echo.lock().await;
        let Some(timer) = echo.as_ref() else {
            return;
        };
        let steered = if resume {
            timer.resume().await
        } else {
            timer.pause().await
        };
        if let Err(why) = steered {
            self.stepped("echo", Some(why));
            if let Some(timer) = echo.take() {
                tokio::task::block_in_place(|| timer.stop());
            }
        }
    }

    /// The workers whose holders still answer, in a fixed order: never the agent, whose output no
    /// marker counts.
    fn workers(&self) -> Vec<Terminal> {
        lock(&self.terminals)
            .iter()
            .filter(|t| {
                matches!(t.load, Load::Worker(_))
                    && !t.closing
                    && self.daemon.holder_socket(&t.id).exists()
            })
            .cloned()
            .collect()
    }

    async fn rotate(&self) -> Result<Outcome, String> {
        let workers = self.workers();
        let turn = self.rotation.fetch_add(1, Ordering::SeqCst);
        let Some(next) = workers.get(turn % workers.len().max(1)) else {
            return Ok(Outcome::Skipped);
        };
        match self.attach(&next.name).await {
            Ok(true) => Ok(Outcome::Done),
            Ok(false) => Ok(Outcome::Skipped),
            Err(e) => {
                let closing = self.terminal(&next.name).is_none_or(|t| t.closing);
                closed_under::<()>(closing, e).map(|_| Outcome::Skipped)
            }
        }
    }

    /// Closes the oldest idle shell, checked last, and opens another, checked first.
    async fn churn_idle(&self) -> Result<Outcome, String> {
        let name = lock(&self.idle).pop_front();
        let Some(terminal) = name.as_deref().and_then(|n| self.terminal(n)) else {
            return Ok(Outcome::Skipped);
        };
        let name = terminal.name.clone();
        let churned = async {
            self.attach(&name).await?;
            self.update(&name, |t| t.closing = true);
            self.record(&Event::Close {
                t: now_ms(),
                name: name.clone(),
            });
            let closed_at = Instant::now();
            let closing = async {
                let request = CloseShellRequest {
                    idempotency_key: format!("soak-close-{name}"),
                    generation: 0,
                    confirm_busy: Some(true),
                    confirmed_program: None,
                    force: None,
                };
                let path = format!("/v1/shells/{}/close", terminal.id);
                self.on_daemon(move |d| {
                    d.call::<serde_json::Value>(Method::Post, &path, Some(&request))
                })
                .await
                .map_err(|e| format!("closing {name}: {e}"))?;
                let opened = self.open_worker(Mode::Idle).await?;
                tokio::time::sleep(2 * SEC).await;
                self.attach(&opened).await.map(drop)
            }
            .await;
            Ok::<_, String>((closed_at, closing))
        }
        .await;
        let (closed_at, closing) = match churned {
            Ok(done) => done,
            Err(e) => {
                // Its close was never asked for: it still runs, and goes back to the pool's head.
                lock(&self.idle).push_front(name);
                return Err(e);
            }
        };
        // The closed terminal's processes have had seconds to go; one still here outlived the
        // close, and may hold its PTY open.
        tokio::time::sleep(ORPHAN_AFTER.saturating_sub(closed_at.elapsed())).await;
        let latest = self.terminal(&name).unwrap_or(terminal);
        for pid in outliving(&latest, is_alive) {
            self.record(&Event::Orphan {
                t: now_ms(),
                name: name.clone(),
                pid: number(u64::from(pid)),
            });
        }
        lock(&self.terminals).retain(|t| t.name != name);
        closing.map(|()| Outcome::Done)
    }

    /// A viewer's screen against the holder's own at the same offset: the holder's snapshot, a view
    /// opened through the daemon, and the holder's snapshot again, kept only when no output came
    /// between. Output pauses often, between a replay's turns, between a flood's bursts and
    /// between an idle shell's markers, but not always, so a step tries a few terminals, a few
    /// times each.
    async fn seam(&self) -> Result<Outcome, String> {
        let workers = self.workers();
        if workers.is_empty() || !self.up() {
            return Ok(Outcome::Skipped);
        }
        for (group, modes) in SEAM_GROUPS.iter().enumerate() {
            let kind: Vec<_> = workers
                .iter()
                .filter(|w| matches!(w.load, Load::Worker(mode) if modes.contains(&mode)))
                .collect();
            let turn = {
                let mut turns = lock(&self.seam_turns);
                let turn = turns.get(group).copied().unwrap_or(0);
                if let Some(next) = turns.get_mut(group) {
                    *next += 1;
                }
                turn
            };
            let Some(target) = kind.get(turn % kind.len().max(1)) else {
                continue;
            };
            if !self.up() {
                continue;
            }
            let seamed = match self.seam_on(target).await {
                Ok(seamed) => Some(seamed),
                Err(e) => {
                    let closing = self.terminal(&target.name).is_none_or(|t| t.closing);
                    closed_under(closing, e)?
                }
            };
            match seamed {
                None => {}
                Some(true) => return Ok(Outcome::Done),
                Some(false) => self.record(&Event::Unpaused {
                    t: now_ms(),
                    name: target.name.clone(),
                }),
            }
        }
        Ok(Outcome::Done)
    }

    /// One terminal's seam, if its output pauses in time: whether one was recorded.
    async fn seam_on(&self, target: &Terminal) -> Result<bool, String> {
        let _holders = self.holders.lock().await;
        let (client, _events) = connected(&self.daemon.holder_socket(&target.id)).await?;
        let seamed = async {
            let hello = client.hello();
            let size = Size {
                cols: u16::try_from(hello.size.cols.get()).map_err(|e| e.to_string())?,
                rows: u16::try_from(hello.size.rows.get()).map_err(|e| e.to_string())?,
            };
            let socket = bazhen_testkit::socket_of(&self.daemon.home);
            for _ in 0..SEAM_ATTEMPTS {
                let first = holder_snapshot(&client).await?;
                let mut view =
                    View::open(&socket, &target.id, AttachmentMode::Observe, size).await?;
                let compared = async {
                    view.snapshotted().await?;
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    // Taken before the holder is asked again: output after that ask moves the
                    // holder's offset, but output between it and a later read would reach the view
                    // alone, unseen by the offsets.
                    let viewed = view.received();
                    let second = holder_snapshot(&client).await?;
                    Ok::<_, String>(
                        (first.offset == second.offset && first.generation == second.generation)
                            .then_some(viewed),
                    )
                }
                .await;
                view.close().await;
                let Some(viewed) = compared? else {
                    continue;
                };
                let equal = tokio::task::spawn_blocking(move || {
                    screen_of(&viewed, size) == screen_of(&first.bytes, size)
                })
                .await
                .map_err(|e| e.to_string())?;
                self.record(&Event::Seam {
                    t: now_ms(),
                    name: target.name.clone(),
                    equal,
                });
                return Ok(true);
            }
            Ok(false)
        }
        .await;
        client.end();
        seamed
    }

    /// Every holder over its own protocol, then the daemon, its terminals, and the PTYs.
    async fn take_sample(&self, settled: bool) {
        let daemon_pid = if self.up() { self.daemon.pid() } else { None };
        let read = self.read_holders(settled, daemon_pid).await;
        let mut terminals = Vec::new();
        let mut daemon = None;
        if let Some((pid, least)) = &read.daemon {
            match self.state().await {
                Ok(state) => {
                    terminals = shown(&state)
                        .into_iter()
                        .filter_map(|(id, state)| {
                            let terminal = self.by_id(&id)?;
                            Some(TerminalSample {
                                name: terminal.name,
                                load: terminal.load.name().to_owned(),
                                state,
                            })
                        })
                        .collect();
                    if let Some(rss) = rss_of(*pid).await {
                        let fd_reads = read.daemon_fd_reads.clone();
                        daemon = Some(self.daemon_sample(*pid, rss, least, fd_reads));
                        // It reads /proc and may write files: off the runtime's workers.
                        tokio::task::block_in_place(|| self.record_blocks(*pid));
                    }
                }
                Err(e) => self.log(&format!("the daemon didn't answer a sample: {e}")),
            }
        }
        self.record(&Event::Sample(Box::new(Sample {
            t: now_ms(),
            listed: read.listed,
            settled: settled && daemon.is_some(),
            terminals: if daemon.is_some() {
                terminals
            } else {
                Vec::new()
            },
            daemon,
            holders: read.holders,
            ptys: count(read.ptys),
        })));
        self.panics();
    }

    /// Records each large block the daemon holds that no sample has seen, copying its head if the
    /// run was asked to. A block that can't be read costs its head, never the sample.
    fn record_blocks(&self, pid: u32) {
        if !read::linux() {
            return;
        }
        let Ok(smaps) = fs::read_to_string(format!("/proc/{pid}/smaps")) else {
            return;
        };
        let (blocks, filled) = unseen(
            &mut lock(&self.blocks_seen),
            pid,
            maps::large_blocks(&smaps),
        );
        if filled {
            self.log(&format!(
                "recorded the {BLOCKS_PER_LIFE} large blocks a daemon life may; its later ones go \
                 unrecorded"
            ));
        }
        for block in blocks {
            let (head, why) = match &self.heads {
                Some(dir) => match copy_head(dir, pid, block.start) {
                    Ok(path) => (Some(path), None),
                    Err(why) => (None, Some(why)),
                },
                None => (None, Some("not asked".to_owned())),
            };
            self.record(&Event::Mapping {
                t: now_ms(),
                pid: f64::from(pid),
                start: format!("{:x}", block.start),
                bytes: number(block.bytes()),
                rss: number(block.rss),
                age_ms: ms(self.daemon.age()),
                head,
                why,
            });
        }
    }

    /// Each holder's stats over its own protocol, keeping its pids for the orphan check: one gone
    /// between the listing and the connection is missing.
    async fn holder_stats(&self) -> Vec<(Terminal, u32, Stats)> {
        let mut answered = Vec::new();
        for socket in bazhen_testkit::holders::holder_sockets(&self.daemon.home) {
            let id = socket
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            let Some(terminal) = self.by_id(&id) else {
                continue;
            };
            let Ok((client, _events)) = connected(&socket).await else {
                continue;
            };
            let stats = client.stats().within("stats", HOLDER_WITHIN).await;
            let hello = client.hello();
            let holder_pid = u32::try_from(hello.holder_pid.get()).unwrap_or(0);
            let child_pid = u32::try_from(hello.child_pid.get()).ok();
            client.end();
            client.closed().await;
            let Ok(stats) = stats else {
                continue;
            };
            self.update(&terminal.name, |t| {
                t.holder_pid = Some(holder_pid);
                t.child_pid = child_pid;
            });
            answered.push((terminal, holder_pid, stats));
        }
        answered
    }

    /// The holders, and the fds of each and of the daemon, with the holders' connections held.
    async fn read_holders(&self, settled: bool, daemon_pid: Option<u32>) -> Read {
        let _holders = self.holders.lock().await;
        // Before the listing: the judge takes a terminal opened before `listed` as one this
        // sample could see, holder and daemon state both.
        let listed = now_ms();
        let answered = self.holder_stats().await;
        // Its hang-ups taken, so no fd counted is this sample's own.
        tokio::time::sleep(if settled { SEC } else { SEC / 2 }).await;
        let mut pids: Vec<u32> = answered.iter().map(|(_, pid, _)| *pid).collect();
        pids.extend(daemon_pid);
        let parents: Vec<u32> = daemon_pid.filter(|_| settled).into_iter().collect();
        let reads = if settled { SETTLED_READS } else { 1 };
        let fds = least_fds(&pids, reads, &parents, &mut Host::new()).await;
        let fd_reads = |pid: u32| {
            fds.get(&pid)
                .filter(|_| settled)
                .map(|least| least.reads.iter().map(|&n| count(n)).collect())
        };
        let mut holders = Vec::new();
        for (terminal, pid, stats) in &answered {
            let rss = match stats.rss {
                Some(rss) => Some(rss.get()),
                None => rss_of(*pid).await,
            };
            holders.push(HolderSample {
                name: terminal.name.clone(),
                pid: number(u64::from(*pid)),
                load: terminal.load.name().to_owned(),
                rss: rss.map(number),
                fds: fds.get(pid).map(|least| count(least.fds)),
                fd_reads: fd_reads(*pid),
                engine_bytes: number(stats.engine_bytes.get()),
                engine_resets: number(stats.engine_resets.map_or(0, Count::get)),
            });
        }
        Read {
            listed,
            daemon: daemon_pid.and_then(|pid| Some((pid, fds.get(&pid)?.clone()))),
            daemon_fd_reads: daemon_pid.and_then(fd_reads),
            // The soak's own: the machine's count, a kernel-wide one, counts every container's.
            ptys: fds.values().map(|least| least.ptys).sum(),
            holders,
        }
    }

    /// A daemon's sample from its least read: its pidfds, children and fds by kind where that read
    /// has them.
    fn daemon_sample(
        &self,
        pid: u32,
        rss: u64,
        least: &LeastUse,
        fd_reads: Option<Vec<f64>>,
    ) -> DaemonSample {
        let kinds = least
            .targets
            .as_ref()
            .zip(least.sockets.as_ref())
            .map(|(targets, sockets)| {
                let kinds = kinds_of(targets, sockets, &self.names);
                let kinds = kinds.into_iter().map(|(k, n)| (k, number(n))).collect();
                (kinds, sockets.peers.as_ref().err().cloned())
            });
        let (fd_kinds, peers_unknown) = kinds.map_or((None, None), |(k, p)| (Some(k), p));
        DaemonSample {
            pid: number(u64::from(pid)),
            rss: number(rss),
            fds: count(least.fds),
            fd_reads,
            pidfds: least.pidfds.map(count),
            children: least
                .pidfds
                .and(least.children.as_ref())
                .map(|c| c.iter().map(|&pid| number(u64::from(pid))).collect()),
            fd_kinds,
            peers_unknown,
            age_ms: ms(self.daemon.age()),
        }
    }

    /// Panic lines new in each holder's log since the last look.
    fn panics(&self) {
        let terminals = lock(&self.terminals).clone();
        for terminal in terminals {
            let file = self.daemon.holders().join(format!("{}.log", terminal.id));
            let Ok(mut log) = File::open(&file) else {
                continue;
            };
            let size = log.metadata().map_or(0, |m| m.len());
            let from = {
                let mut offsets = lock(&self.log_offsets);
                let was = offsets.insert(file.clone(), size).unwrap_or(0);
                // A log rotated since is read from its start.
                if was > size { 0 } else { was }
            };
            if size == from || log.seek(SeekFrom::Start(from)).is_err() {
                continue;
            }
            let mut bytes = Vec::new();
            if log.take(size - from).read_to_end(&mut bytes).is_err() {
                continue;
            }
            for line in String::from_utf8_lossy(&bytes).lines() {
                if line.contains("panicked") {
                    self.record(&Event::Panic {
                        t: now_ms(),
                        name: terminal.name.clone(),
                        line: line.chars().take(500).collect(),
                    });
                }
            }
        }
    }

    /// Copies the holders' logs into the run's directory: stopping the daemon deletes its home.
    fn keep_holder_logs(&self) {
        let holders = self.daemon.holders();
        let Ok(entries) = fs::read_dir(&holders) else {
            return;
        };
        let kept = self.out.join("holder-logs");
        if let Err(e) = fs::create_dir_all(&kept) {
            self.log(&format!("keeping the holders' logs: {e}"));
            return;
        }
        for entry in entries.flatten() {
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if !(text.ends_with(".log") || text.ends_with(".log.1")) {
                continue;
            }
            // One that can't be copied, gone or unreadable, costs its lines, never the teardown.
            if let Err(e) = fs::copy(entry.path(), kept.join(&name)) {
                self.log(&format!("keeping {text}: {e}"));
            }
        }
    }

    /// Stops the churn and closes every terminal, each close recorded first.
    async fn end(self: &Arc<Self>, mut tasks: JoinSet<()>) {
        self.stopping.store(true, Ordering::SeqCst);
        {
            // The step running finishes; none starts after it.
            let _views = self.views_lane.lock().await;
            let _terminals = self.terminals_lane.lock().await;
            let _holders = self.holders.lock().await;
            tasks.abort_all();
        }
        while tasks.join_next().await.is_some() {}
        if let Some(echo) = self.echo.lock().await.take() {
            tokio::task::block_in_place(|| echo.stop());
        }
        if self.up() {
            // The kept views first: closed after the final attaches, they would have read for
            // longer than the attaches they are checked beside.
            self.unview().await;
            // Each worker checked once more, so loss after its last rotating attach is seen too.
            let workers = self.workers();
            for batch in workers.chunks(FINAL_ATTACHES_AT_ONCE) {
                let mut attaches = JoinSet::new();
                for worker in batch {
                    let soak = Arc::clone(self);
                    let name = worker.name.clone();
                    attaches.spawn(async move { soak.attach(&name).await });
                }
                while let Some(attached) = attaches.join_next().await {
                    if let Ok(Err(e)) = attached {
                        self.log(&format!("final attach: {e}"));
                    }
                }
            }
        }
        let names: Vec<String> = lock(&self.terminals)
            .iter()
            .map(|t| t.name.clone())
            .collect();
        for name in names {
            self.record(&Event::Close { t: now_ms(), name });
        }
        self.keep_holder_logs();
        self.log(&format!(
            "the agent's model was asked {} times",
            self.model.requests().len()
        ));
        self.stopping_daemon.store(true, Ordering::SeqCst);
        if let Err(e) = self.on_daemon(Daemon::stop).await {
            self.log(&format!("stopping the daemon: {e}"));
        }
    }
}

/// What one sample read of the holders and the daemon's fds.
#[derive(Debug)]
struct Read {
    listed: f64,
    daemon: Option<(u32, LeastUse)>,
    daemon_fd_reads: Option<Vec<f64>>,
    ptys: usize,
    holders: Vec<HolderSample>,
}

fn count(n: usize) -> f64 {
    number(u64::try_from(n).unwrap_or(u64::MAX))
}

/// A timer that ticks every `period`, from a period on, skipping ticks a slow step missed.
fn interval(period: Duration) -> tokio::time::Interval {
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick
}

/// Whether the daemon died before `until`, waiting for one or the other.
async fn died_before(died: &mut watch::Receiver<bool>, until: Instant) -> bool {
    let wait = until.saturating_duration_since(Instant::now());
    tokio::time::timeout(wait, died.wait_for(|d| *d))
        .await
        .is_ok_and(|seen| seen.is_ok())
}

/// A worker's start record, read for its pid.
#[derive(Debug, serde::Deserialize)]
struct Started {
    kind: String,
    t: f64,
    pid: u32,
}

async fn connected(
    socket: &Path,
) -> Result<(HolderClient, bazhen_runtime_holder::HolderEvents), String> {
    let options = ClientOptions {
        connect: HOLDER_WITHIN,
        ..ClientOptions::default()
    };
    bazhen_runtime_holder::connect(socket, &options)
        .await
        .map_err(|e| format!("connecting to {}: {e}", socket.display()))
}

async fn holder_snapshot(
    client: &HolderClient,
) -> Result<bazhen_runtime_holder::HolderSnapshot, String> {
    client
        .snapshot()
        .within("snapshot", HOLDER_WITHIN)
        .await
        .map_err(|e| e.to_string())
}

/// Runs a soak of `profile` into `out`, for the judge: the run's directory, made absolute.
///
/// # Errors
///
/// When the run's directory can't be made, or the daemon can't be laid out.
pub(crate) fn run(
    profile: Profile,
    out: &Path,
    faults: Vec<Fault>,
    heads: Option<&Path>,
) -> Result<PathBuf, String> {
    let out = std::path::absolute(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let soak = Arc::new(Soak::new(
        profile,
        out.clone(),
        faults,
        heads.map(Path::to_path_buf),
    )?);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("starting the runtime: {e}"))?;
    runtime.block_on(soak.run());
    Ok(out)
}

/// The most large blocks recorded in one daemon life, so a daemon that keeps making new ones
/// can't grow the run's records, or its heads, without bound.
const BLOCKS_PER_LIFE: usize = 64;

/// The blocks of the daemon `pid` that `seen` holds no record of, adding them to it up to
/// [`BLOCKS_PER_LIFE`], and whether this call filled it. `seen` forgets earlier lives.
fn unseen(
    seen: &mut HashSet<(u32, u64, u64)>,
    pid: u32,
    blocks: Vec<maps::Block>,
) -> (Vec<maps::Block>, bool) {
    seen.retain(|(life, ..)| *life == pid);
    let room = seen.len() < BLOCKS_PER_LIFE;
    let fresh = blocks
        .into_iter()
        .filter(|block| seen.len() < BLOCKS_PER_LIFE && seen.insert((pid, block.start, block.end)))
        .collect();
    (fresh, room && seen.len() == BLOCKS_PER_LIFE)
}

/// `path` as the kernel would find it: absolute, through every symlink of the part that exists,
/// with `.` and `..` taken out of the part that doesn't.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let absolute = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    let real = loop {
        match existing.canonicalize() {
            Ok(real) => break real,
            Err(e) => {
                let (Some(parent), Some(last)) =
                    (existing.parent(), existing.components().next_back())
                else {
                    return Err(format!("{}: {e}", path.display()));
                };
                rest.push(last);
                existing = parent;
            }
        }
    };
    let mut resolved = real;
    for part in rest.into_iter().rev() {
        match part {
            std::path::Component::ParentDir => {
                resolved.pop();
            }
            std::path::Component::Normal(name) => resolved.push(name),
            _ => {}
        }
    }
    Ok(resolved)
}

/// The directory to copy heads into, made absolute, unless it is the run's directory or inside it:
/// that directory is collected and uploaded whole, and a head can hold what the daemon handled.
pub(crate) fn outside_the_run(out: &Path, heads: &Path) -> Result<PathBuf, String> {
    if resolved(heads)?.starts_with(resolved(out)?) {
        return Err(format!(
            "--mapping-heads {} is inside the run's directory {}, which is collected and \
             uploaded whole: name one outside it",
            heads.display(),
            out.display()
        ));
    }
    std::path::absolute(heads).map_err(|e| format!("{}: {e}", heads.display()))
}

/// Copies the head of process `pid`'s block at `start` into `dir`: the file it wrote.
fn copy_head(dir: &Path, pid: u32, start: u64) -> Result<String, String> {
    let head = maps::read_head(pid, start)?;
    fs::create_dir_all(dir).map_err(|e| format!("making {}: {e}", dir.display()))?;
    let path = dir.join(format!("{pid}-{start:x}.bin"));
    fs::write(&path, head).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_each_block_of_a_life_once_up_to_its_bound_and_forgets_earlier_lives() {
        let block = |n: u64| maps::Block {
            start: n << 24,
            end: (n + 1) << 24,
            rss: 0,
        };
        let mut seen = HashSet::new();
        let (first, filled) = unseen(&mut seen, 10, vec![block(1), block(2)]);
        assert_eq!((first, filled), (vec![block(1), block(2)], false));
        let (again, _) = unseen(&mut seen, 10, vec![block(1), block(3)]);
        assert_eq!(again, [block(3)]);
        let (next_life, _) = unseen(&mut seen, 11, vec![block(1)]);
        assert_eq!(next_life, [block(1)]);
        assert_eq!(seen.len(), 1, "an earlier life's blocks kept: {seen:?}");
        let many: Vec<maps::Block> = (2..100).map(block).collect();
        let (taken, filled) = unseen(&mut seen, 11, many.clone());
        assert_eq!(taken.len(), BLOCKS_PER_LIFE - 1);
        assert!(filled, "the bound reached unlogged");
        let (later, filled) = unseen(&mut seen, 11, many);
        assert_eq!((later.len(), filled), (0, false));
    }

    #[test]
    fn refuses_heads_in_the_run_s_directory_however_it_is_named() {
        let root = std::env::temp_dir().join(format!("bz-soak-heads-{}", std::process::id()));
        let real = root.join("real");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, root.join("link")).unwrap();
        let out = root.join("link").join("run");
        let inside = [
            out.clone(),
            out.join("heads"),
            real.join("run").join("heads"),
            root.join("other")
                .join("..")
                .join("real")
                .join("run")
                .join("h"),
            out.join(".").join("h"),
        ];
        let refusals: Vec<Result<PathBuf, String>> = inside
            .iter()
            .map(|heads| outside_the_run(&out, heads))
            .collect();
        let beside = root.join("other").join("..").join("link").join("run-heads");
        let allowed = outside_the_run(&out, &beside);
        fs::remove_dir_all(&root).unwrap();
        for (heads, refused) in inside.iter().zip(refusals) {
            assert!(
                refused
                    .as_ref()
                    .is_err_and(|why| why.contains("is inside the run's directory")),
                "{}: {refused:?}",
                heads.display()
            );
        }
        assert_eq!(allowed, Ok(beside));
    }

    #[test]
    fn ends_a_window_no_sooner_than_asked_unless_the_daemon_died() {
        let hour = Duration::from_secs(3600);
        assert_eq!(window_end(1000.0, hour, 2000.0, false), 3_601_000.0);
        assert_eq!(window_end(1000.0, hour, 4_000_000.0, false), 4_000_000.0);
        assert_eq!(window_end(1000.0, hour, 2000.0, true), 2000.0);
    }

    #[test]
    fn quotes_a_word_only_where_sh_would_read_it_otherwise() {
        assert_eq!(quoted("/a/b.jsonl"), "/a/b.jsonl");
        assert_eq!(quoted("--flood-on"), "--flood-on");
        assert_eq!(quoted("a b"), "'a b'");
        assert_eq!(quoted("it's"), r"'it'\''s'");
        assert_eq!(quoted(""), "''");
    }

    #[test]
    fn counts_as_outliving_a_close_each_of_its_processes_still_alive_once() {
        let terminal = Terminal {
            name: "i1".to_owned(),
            load: Load::Worker(Mode::Idle),
            id: "t".to_owned(),
            pid: Some(10),
            started: None,
            closing: true,
            child_pid: Some(11),
            holder_pid: Some(12),
        };
        assert_eq!(outliving(&terminal, |pid| pid != 11), [10, 12]);
        let same = Terminal {
            child_pid: Some(10),
            ..terminal
        };
        assert_eq!(outliving(&same, |_| true), [10, 12]);
    }
}
