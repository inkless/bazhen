//! The human's own script, run when something needs them and no dashboard is in sight: that of the
//! first plugin by name they confirmed that has `[alerts]`, else the program they confirmed under the
//! name [`PROGRAM`]. Who it is is asked at each alert. It is given two lines on its stdin: whose request it
//! is, and what kind. What it sends passes through others and shows on a locked phone, so no word of
//! an agent's is among them.
//!
//! Nothing is kept across a restart: a daemon that starts looks back [`LOOK_BACK`], so it may tell
//! of a request a second time rather than not at all.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bazhen_core::text::hidden;
use bazhen_daemon::layer::{ALERTS, ConfirmedPart, OUTPUT_MAX, Turn, WorkCore, says};
use bazhen_store::Unanswered;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// The name whose confirmed program is the alert where no plugin is.
const PROGRAM: &str = "notify";

/// How long a page in sight holds a request back. A dashboard left open on a desk is in sight all
/// night.
const HELD_FOR: Duration = Duration::from_mins(5);

/// The least time from one run's start to the next's.
const APART: Duration = Duration::from_mins(1);

/// How many failed runs a request is given before it is let go.
const RUNS_MAX: u8 = 3;

/// How far back a daemon that starts looks for what the one before it may not have told.
const LOOK_BACK: Duration = Duration::from_mins(10);

/// How long after its start a daemon runs nothing: a page open through a restart is out of sight
/// until it connects again.
const SETTLES: Duration = Duration::from_secs(10);

/// How often what waits is looked at again: no commit says that a page went out of sight.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// How long after a commit the store is read, so a run of commits is read once.
const GATHER: Duration = Duration::from_millis(250);

/// Whose script tells the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sender {
    /// The plugin of that name.
    Plugin(String),
    /// The program [`PROGRAM`], confirmed or not.
    Program,
}

impl Sender {
    /// Who sends where `confirmed` are the plugins in force with `[alerts]`, by name.
    fn of(confirmed: Vec<ConfirmedPart>) -> Self {
        let first = confirmed.into_iter().next();
        first.map_or(Self::Program, |first| Self::Plugin(first.plugin))
    }
}

impl std::fmt::Display for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plugin(name) => write!(f, "the plugin {name}"),
            Self::Program => write!(f, "the program {PROGRAM}"),
        }
    }
}

/// How one run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    Sent,
    /// No program is confirmed under the name, so the human wants no alerts.
    Off,
    /// The plugin was stopped before its run began, so nobody was told and another may be.
    Gone,
    /// How it failed, in words that hold nothing the script printed.
    Failed(String),
}

type Answering<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What tells the human, and whether they see it anyway.
pub(crate) trait Tell: Send + Sync {
    /// Whether a page is in sight at `now`.
    fn seen(&self, now: Instant) -> bool;

    /// Who tells the human now, or why that can't be said.
    fn who(&self) -> Answering<'_, Result<Sender, String>>;

    /// The turn of `who` to tell, once whatever else of it runs has ended.
    fn turn<'a>(&'a self, who: &'a Sender) -> Answering<'a, Turn>;

    /// Has `who` tell `words`, in its `turn`.
    fn tell<'a>(&'a self, who: &'a Sender, words: &'a str, turn: Turn) -> Answering<'a, Ran>;
}

/// What the human confirmed.
impl Tell for WorkCore {
    fn seen(&self, now: Instant) -> bool {
        self.seen(now)
    }

    fn who(&self) -> Answering<'_, Result<Sender, String>> {
        Box::pin(async {
            let confirmed = self.confirmed_plugins(ALERTS.name).await;
            confirmed.map(Sender::of).map_err(|err| err.to_string())
        })
    }

    fn turn<'a>(&'a self, who: &'a Sender) -> Answering<'a, Turn> {
        match who {
            Sender::Plugin(name) => Box::pin(self.plugin_turn(name, ALERTS.name)),
            Sender::Program => Box::pin(self.program_turn(PROGRAM)),
        }
    }

    fn tell<'a>(&'a self, who: &'a Sender, words: &'a str, turn: Turn) -> Answering<'a, Ran> {
        Box::pin(async move {
            let (ran, none) = match who {
                Sender::Plugin(name) => {
                    let ran = self.run_plugin_in_turn(name, ALERTS.name, words, OUTPUT_MAX, turn);
                    (ran.await, Ran::Gone)
                }
                Sender::Program => {
                    let ran = self.run_program_in_turn(PROGRAM, words, turn);
                    (ran.await, Ran::Off)
                }
            };
            ran.map_or(none, |printed| {
                printed.failure.map_or(Ran::Sent, Ran::Failed)
            })
        })
    }
}

/// A request the human hasn't been told of.
#[derive(Debug)]
struct Waits {
    request: Unanswered,
    since: Instant,
    failed: u8,
}

/// What waits to be told, by the event that opened it, and when the next run may start.
#[derive(Debug)]
struct Waiting {
    /// The newest event read, once one read was: what opened up to it waits already, or was told.
    newest: Option<u64>,
    waits: BTreeMap<u64, Waits>,
    next: Instant,
}

impl Waiting {
    fn new(now: Instant) -> Self {
        Self {
            newest: None,
            waits: BTreeMap::new(),
            next: now + SETTLES,
        }
    }

    /// Takes in what is `open` as of the event `latest`: what closed waits no more, and what opened
    /// since the last look does. The first look takes what opened after `since_ms`.
    fn look(&mut self, open: Vec<Unanswered>, latest: u64, since_ms: i64, now: Instant) {
        self.waits
            .retain(|event, _| open.iter().any(|request| request.event == *event));
        let newest = self.newest;
        self.newest = Some(
            open.iter()
                .fold(latest, |seen, request| seen.max(request.event)),
        );
        for request in open {
            let is_new = match newest {
                Some(newest) => request.event > newest,
                None => request.opened_ms.is_none_or(|at| at >= since_ms),
            };
            if is_new {
                self.waits.insert(
                    request.event,
                    Waits {
                        request,
                        since: now,
                        failed: 0,
                    },
                );
            }
        }
    }

    /// What a run at `now` tells of, by event: nothing before the next may start; all that waits
    /// while no page is in sight; and what has waited [`HELD_FOR`] though one is `seen`.
    fn due(&self, seen: bool, now: Instant) -> Vec<u64> {
        if now < self.next {
            return Vec::new();
        }
        self.waits
            .iter()
            .filter(|(_, waits)| !seen || now.duration_since(waits.since) >= HELD_FOR)
            .map(|(event, _)| *event)
            .collect()
    }

    /// What the script is given for `told`.
    fn words(&self, told: &[u64]) -> String {
        let one = match told {
            [event] => self.waits.get(event),
            _ => None,
        };
        match one {
            Some(Waits { request, .. }) => lines(
                &request.project.as_deref().map_or_else(String::new, shown),
                says(Some(&request.kind)),
            ),
            None => lines("", &format!("{} requests need you", told.len())),
        }
    }

    /// `told` waits no more: the human was told, or wants no alerts.
    fn told(&mut self, told: &[u64]) {
        self.waits.retain(|event, _| !told.contains(event));
    }

    /// The run that told of `told` failed: they wait for the next, but for those that had
    /// [`RUNS_MAX`]; whether any had.
    fn failed(&mut self, told: &[u64]) -> bool {
        let before = self.waits.len();
        self.waits.retain(|event, waits| {
            waits.failed += u8::from(told.contains(event));
            waits.failed < RUNS_MAX
        });
        self.waits.len() < before
    }
}

/// The two lines the script is given: `who`, or `Bazhen` for nobody, and `what`.
fn lines(who: &str, what: &str) -> String {
    let who = if who.is_empty() { "Bazhen" } else { who };
    format!("{who}\n{what}\n")
}

/// `project` without what would break its line or not show.
fn shown(project: &str) -> String {
    project.chars().filter(|&c| !hidden(c)).collect()
}

/// What is open, and the newest event.
async fn read(core: &WorkCore) -> Result<(Vec<Unanswered>, u64), String> {
    let read = core.read(|gated| {
        let reads = gated.reads();
        // The event first: what opens between the two is in the list, never passed over.
        let latest = reads.latest_event_id()?;
        Ok((reads.unanswered()?, latest))
    });
    let read = read.await.map_err(|err| err.to_string())?;
    read.map_err(|err| err.to_string())
}

/// Alerts the human beside the daemon, until `stop`. It relies on the daemon starting its layers only
/// once it closed what the one before it left open with nobody to answer: that isn't alerted.
pub(crate) fn start(core: WorkCore, stop: CancellationToken, tracker: &TaskTracker) {
    let tell = Arc::new(core.clone());
    tracker.spawn(follow(core, tell, stop));
}

/// Has `tell` tell the human of each request that opens and stays open while no page is in sight,
/// or for [`HELD_FOR`] though one is, until `stop`. Runs start at least [`APART`], one at a time;
/// what comes meanwhile goes with the next. A run that failed is made up for by the next, and a
/// request given up on opens a notice.
pub(crate) async fn follow(core: WorkCore, tell: Arc<dyn Tell>, stop: CancellationToken) {
    let watched = following(&core, &*tell);
    stop.run_until_cancelled(watched).await;
}

async fn following(core: &WorkCore, tell: &dyn Tell) {
    let mut committed = core.committed();
    let since_ms = jiff::Timestamp::now().as_millisecond()
        - i64::try_from(LOOK_BACK.as_millis()).unwrap_or(i64::MAX);
    let mut waiting = Waiting::new(Instant::now());
    let (mut warned, mut unsure) = (false, false);
    let mut turn: Option<(Sender, Turn)> = None;
    loop {
        let mut held = turn.take();
        committed.mark_unchanged();
        let read = read(core).await;
        let unread = read.is_err();
        match read {
            Ok((open, latest)) => {
                waiting.look(open, latest, since_ms, Instant::now());
                let now = Instant::now();
                let due = waiting.due(tell.seen(now), now);
                if !due.is_empty() {
                    match (tell.who().await, held.take()) {
                        (Ok(who), Some((of, turn))) if who == of => {
                            if run(&mut waiting, &due, core, tell, (who, turn)).await {
                                continue;
                            }
                        }
                        (Ok(who), others) => {
                            drop(others);
                            // Getting it may take as long as a Try: what is due, and who sends it, is
                            // looked at again.
                            let got = tell.turn(&who).await;
                            turn = Some((who, got));
                            continue;
                        }
                        (Err(err), _) if !std::mem::replace(&mut unsure, true) => {
                            tracing::warn!("bazhen: who alerts the human can't be read: {err}");
                        }
                        (Err(_), _) => {}
                    }
                }
            }
            Err(err) if !std::mem::replace(&mut warned, true) => {
                tracing::warn!("bazhen: what needs the human can't be read to alert them: {err}");
            }
            Err(_) => {}
        }
        // What it was got for may be answered by now, and a Try may want it.
        drop(held);
        tokio::select! {
            changed = committed.changed() => if changed.is_err() {
                return;
            },
            () = tokio::time::sleep(LOOK_EVERY), if unread || !waiting.waits.is_empty() => {}
        }
        tokio::time::sleep(GATHER).await;
    }
}

/// Has `who` tell of `due` in its `turn`, and takes in how that ended; whether it was still there to.
async fn run(
    waiting: &mut Waiting,
    due: &[u64],
    core: &WorkCore,
    tell: &dyn Tell,
    (who, turn): (Sender, Turn),
) -> bool {
    let started = Instant::now();
    let how = match tell.tell(&who, &waiting.words(due), turn).await {
        Ran::Gone => return false,
        Ran::Off => {
            waiting.told(due);
            return true;
        }
        Ran::Sent => {
            waiting.next = started + APART;
            waiting.told(due);
            return true;
        }
        Ran::Failed(how) => how,
    };
    waiting.next = started + APART;
    tracing::warn!("bazhen: {who} failed to alert the human: {how}");
    if waiting.failed(due) {
        let opened = match who {
            Sender::Plugin(name) => core.plugin_failed(name, how).await,
            Sender::Program => core.program_failed(PROGRAM, how).await,
        };
        if let Err(err) = opened {
            tracing::warn!("bazhen: the notice that alerts fail couldn't be opened: {err}");
        }
    }
    true
}

#[cfg(test)]
mod tests;
