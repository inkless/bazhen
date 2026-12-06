//! The keystroke timer, on a thread and a runtime of its own, so nothing the driver does (taking a
//! flood's attach apart, say) stands between a keystroke's echo and its timing.
//!
//! It drives a view of the echo shell and types an `x` every so often, timing each until output
//! holding one comes back, or recording none after two seconds, into `echo.jsonl`. The driver
//! pauses it around each daemon restart: a pause waits for the keystroke in flight and closes the
//! view; a resume opens one on the restarted daemon.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use bazhen_protocol::stream::AttachmentMode;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};

use super::now_ms;
use super::view::View;
use crate::screen::SIZE;
use crate::worker::flooding;

/// How long a keystroke may go without its echo before it counts as never echoed.
const ECHO_WITHIN: Duration = Duration::from_secs(2);
/// How long the timer may take to answer the driver.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// What the timer is told to time, and how.
#[derive(Debug, Clone)]
pub(crate) struct EchoOptions {
    pub(crate) socket: PathBuf,
    pub(crate) terminal: String,
    pub(crate) out: PathBuf,
    pub(crate) every: Duration,
    pub(crate) flood_on: Duration,
    pub(crate) flood_off: Duration,
    /// When each flood worker started, by its own record, in ms since the epoch.
    pub(crate) flood_starts: Vec<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Timed {
    kind: &'static str,
    t: f64,
    ms: Option<f64>,
    flooding: bool,
    /// How long its view had been open, as after a restart.
    view_ms: f64,
}

#[derive(Debug)]
enum Command {
    Pause(oneshot::Sender<()>),
    Resume(oneshot::Sender<Result<(), String>>),
}

/// The running timer; it stops as this drops.
#[derive(Debug)]
pub(crate) struct Echo {
    commands: mpsc::UnboundedSender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Echo {
    /// Starts the timer on a view of its own, once that view drives the echo shell.
    pub(crate) async fn start(options: EchoOptions) -> Result<Self, String> {
        let (commands, taking) = mpsc::unbounded_channel();
        let (ready, readied) = oneshot::channel();
        let thread = thread::Builder::new()
            .name("soak-echo".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(run(options, taking, ready)),
                    Err(e) => drop(ready.send(Err(format!("the echo timer's runtime: {e}")))),
                }
            })
            .map_err(|e| format!("starting the echo timer: {e}"))?;
        let echo = Self {
            commands,
            thread: Some(thread),
        };
        answered(readied).await??;
        Ok(echo)
    }

    /// Stops the typing, waits for the keystroke in flight and closes the view.
    pub(crate) async fn pause(&self) -> Result<(), String> {
        let (done, said) = oneshot::channel();
        self.tell(Command::Pause(done))?;
        answered(said).await
    }

    /// Opens a view on the daemon, restarted, and types through it again.
    pub(crate) async fn resume(&self) -> Result<(), String> {
        let (done, said) = oneshot::channel();
        self.tell(Command::Resume(done))?;
        answered(said).await?
    }

    fn tell(&self, command: Command) -> Result<(), String> {
        self.commands
            .send(command)
            .map_err(|_| "the echo timer has stopped".to_owned())
    }

    /// Stops the timer, its view closed.
    pub(crate) fn stop(mut self) {
        self.join();
    }

    fn join(&mut self) {
        let (closed, _) = mpsc::unbounded_channel();
        // Its commands closed, the timer's loop ends.
        self.commands = closed;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        self.join();
    }
}

async fn answered<T>(said: oneshot::Receiver<T>) -> Result<T, String> {
    match tokio::time::timeout(ANSWER_WITHIN, said).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(_)) => Err("the echo timer stopped without answering".to_owned()),
        Err(_) => Err(format!("the echo timer didn't answer in {ANSWER_WITHIN:?}")),
    }
}

async fn open(options: &EchoOptions) -> Result<(View, SystemTime), String> {
    let mut view = View::open(
        &options.socket,
        &options.terminal,
        AttachmentMode::Interactive,
        SIZE,
    )
    .await?;
    view.drive().await?;
    view.snapshotted().await?;
    Ok((view, SystemTime::now()))
}

/// Types one keystroke through `view`: its echo's time, or none if none came in time.
async fn time(view: &mut View) -> Option<Duration> {
    let before = view.echoes();
    let typed = Instant::now();
    view.type_bytes(b"x").ok()?;
    view.echoed(before, ECHO_WITHIN)
        .await
        .then(|| typed.elapsed())
}

fn record(options: &EchoOptions, timed: &Timed) {
    let line = serde_json::to_string(timed).unwrap_or_default();
    // A line that can't be written is a keystroke missing from the record, not the run's end.
    let _ = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&options.out)
        .and_then(|mut file| writeln!(file, "{line}"));
}

async fn run(
    options: EchoOptions,
    mut commands: mpsc::UnboundedReceiver<Command>,
    ready: oneshot::Sender<Result<(), String>>,
) {
    let mut viewing = match open(&options).await {
        Ok(opened) => Some(opened),
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    let mut next = Instant::now() + options.every;
    loop {
        let wait = next.saturating_duration_since(Instant::now());
        match tokio::time::timeout(wait, commands.recv()).await {
            Ok(None) => break,
            Ok(Some(Command::Pause(done))) => {
                if let Some((view, _)) = viewing.take() {
                    view.close().await;
                }
                let _ = done.send(());
            }
            Ok(Some(Command::Resume(done))) => {
                let opened = open(&options).await;
                let answer = opened.map(|o| viewing = Some(o));
                let _ = done.send(answer);
                next = Instant::now() + options.every;
            }
            Err(_) => {
                next += options.every;
                // A keystroke that took past its turn has the next one skip, not crowd in after.
                next = next.max(Instant::now());
                let Some((view, opened)) = viewing.as_mut() else {
                    continue;
                };
                let ms = time(view).await.map(|d| (d.as_secs_f64() * 1000.0).round());
                let now = now_ms();
                let flooded = options.flood_starts.iter().any(|start| {
                    let elapsed = Duration::from_secs_f64((now - start).max(0.0) / 1000.0);
                    flooding(elapsed, options.flood_on, options.flood_off)
                });
                let view_ms = opened.elapsed().unwrap_or_default().as_secs_f64() * 1000.0;
                record(
                    &options,
                    &Timed {
                        kind: "echo",
                        t: now,
                        ms,
                        flooding: flooded,
                        view_ms: view_ms.round(),
                    },
                );
            }
        }
    }
    if let Some((view, _)) = viewing {
        view.close().await;
    }
}
