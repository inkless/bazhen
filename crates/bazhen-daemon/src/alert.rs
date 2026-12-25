//! The human's own script, run when something needs them and no dashboard is in sight: the program
//! they confirmed under the name [`PROGRAM`]. It is given three lines on its stdin: whose request
//! it is, what kind, and a link that opens it. What it sends passes through others and shows on a
//! locked phone, so no word of an agent's is among them.
//!
//! Nothing is kept across a restart: a daemon that starts looks back [`LOOK_BACK`], so it may tell
//! of a request a second time rather than not at all.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::programs::{APPROVER, TryProgramResponse};
use bazhen_store::Unanswered;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::notify::{open_reader, says};
use crate::presence::Presence;
use crate::programs::{ProgramError, Programs, Turn, hidden};
use crate::writer::Writer;

/// The name whose confirmed program is the alert.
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

/// How one run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ran {
    Sent,
    /// No program is confirmed under the name, so the human wants no alerts.
    Off,
    /// How it failed, in words that hold nothing the script printed.
    Failed(String),
}

type Answering<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What tells the human.
pub(crate) trait Tell: Send + Sync {
    /// The turn to tell, once whatever else runs has ended.
    fn turn(&self) -> Answering<'_, Turn>;

    /// Tells `words`, for who holds the `turn`.
    fn tell<'a>(&'a self, words: &'a str, turn: Turn) -> Answering<'a, Ran>;
}

/// The confirmed program.
pub(crate) struct Script {
    pub(crate) programs: Arc<Programs>,
    pub(crate) store: Writer,
}

impl Tell for Script {
    fn turn(&self) -> Answering<'_, Turn> {
        Box::pin(self.programs.next_turn(PROGRAM))
    }

    fn tell<'a>(&'a self, words: &'a str, turn: Turn) -> Answering<'a, Ran> {
        Box::pin(async move {
            let ran = self
                .programs
                .run_in_turn(&self.store, PROGRAM, words, turn)
                .await;
            match ran {
                Ok(ended) => failure(&ended).map_or(Ran::Sent, Ran::Failed),
                Err(ProgramError::NotConfirmed(_)) => Ran::Off,
                Err(err) => Ran::Failed(err.to_string()),
            }
        })
    }
}

/// How the run that `ended` failed, if it did, in words that hold nothing the script printed.
pub(crate) fn failure(ended: &TryProgramResponse) -> Option<String> {
    match (ended.exit_code, &ended.problem) {
        (Some(0), None) => None,
        (_, Some(problem)) => Some(problem.clone()),
        (Some(code), None) => Some(format!("it exited with {code}")),
        (None, None) => Some("how it ended isn't known".to_owned()),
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

    /// What the script is given for `told`, its link under `origin` if there is one.
    fn words(&self, told: &[u64], origin: Option<&str>) -> String {
        let one = match told {
            [event] => self.waits.get(event),
            _ => None,
        };
        match one {
            Some(Waits { request, .. }) => lines(
                &request.project.as_deref().map_or_else(String::new, shown),
                says(Some(&request.kind)),
                origin,
                &format!("#{}", request.id.as_str()),
            ),
            None => lines("", &format!("{} requests need you", told.len()), origin, ""),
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

/// The three lines the script is given: `who`, or `Bazhen` for nobody; `what`; and the link to
/// `fragment` of what needs the human under `origin`, empty without one.
fn lines(who: &str, what: &str, origin: Option<&str>, fragment: &str) -> String {
    let who = if who.is_empty() { "Bazhen" } else { who };
    let link = origin.map_or_else(String::new, |origin| {
        format!("{origin}/needs-you{fragment}")
    });
    format!("{who}\n{what}\n{link}\n")
}

/// What a Try of the program `name` is given: an alert that says it is a test, a request for the
/// approver, or nothing for any other program.
pub(crate) fn sample(name: &str, origin: Option<&str>) -> String {
    if name == PROGRAM {
        lines("", "This is a test alert", origin, "")
    } else if name == APPROVER {
        crate::approver::sample()
    } else {
        String::new()
    }
}

/// `project` without what would break its line or not show.
fn shown(project: &str) -> String {
    project.chars().filter(|&c| !hidden(c)).collect()
}

/// What is open, and the newest event, read on `reader`, which is handed back.
async fn read(
    reader: bazhen_store::Reader,
) -> Result<(bazhen_store::Reader, Vec<Unanswered>, u64), String> {
    tokio::task::spawn_blocking(move || {
        let reads = reader.reads();
        // The event first: what opens between the two is in the list, never passed over.
        let latest = reads.latest_event_id().map_err(|err| err.to_string())?;
        let open = reads.unanswered().map_err(|err| err.to_string())?;
        Ok((reader, open, latest))
    })
    .await
    .map_err(|err| crate::joined::said(&err))
    .and_then(|read| read)
}

/// Has `tell` tell the human of each request that opens and stays open while no page is in sight,
/// or for [`HELD_FOR`] though one is, until `stop`. Runs start at least [`APART`], one at a time;
/// what comes meanwhile goes with the next. A run that failed is made up for by the next, and a
/// request given up on opens a notice.
pub(crate) async fn follow(
    store: Writer,
    presence: Arc<Presence>,
    tell: Arc<dyn Tell>,
    origin: Option<String>,
    stop: CancellationToken,
) {
    let watched = following(&store, &presence, &*tell, origin.as_deref());
    stop.run_until_cancelled(watched).await;
}

async fn following(store: &Writer, presence: &Presence, tell: &dyn Tell, origin: Option<&str>) {
    let mut committed = store.committed();
    let since_ms = jiff::Timestamp::now().as_millisecond()
        - i64::try_from(LOOK_BACK.as_millis()).unwrap_or(i64::MAX);
    let mut waiting = Waiting::new(Instant::now());
    let mut reader = None;
    let mut warned = false;
    let mut turn = None;
    loop {
        let held = turn.take();
        committed.mark_unchanged();
        let open = match reader.take() {
            Some(open) => Ok(open),
            None => open_reader(store).await,
        };
        let read = match open {
            Ok(open) => read(open).await,
            Err(err) => Err(err),
        };
        let unread = read.is_err();
        match read {
            Ok((kept, open, latest)) => {
                reader = Some(kept);
                waiting.look(open, latest, since_ms, Instant::now());
                let now = Instant::now();
                let due = waiting.due(presence.seen(now), now);
                if !due.is_empty() {
                    match held {
                        Some(held) => run(&mut waiting, &due, store, tell, held, origin).await,
                        // Getting it may take as long as a Try: what is due is looked at again.
                        None => turn = Some(tell.turn().await),
                    }
                    continue;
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

/// Tells of `due` in this `turn`, and takes in how that ended.
async fn run(
    waiting: &mut Waiting,
    due: &[u64],
    store: &Writer,
    tell: &dyn Tell,
    turn: Turn,
    origin: Option<&str>,
) {
    let started = Instant::now();
    let how = match tell.tell(&waiting.words(due, origin), turn).await {
        Ran::Off => return waiting.told(due),
        Ran::Sent => {
            waiting.next = started + APART;
            return waiting.told(due);
        }
        Ran::Failed(how) => how,
    };
    waiting.next = started + APART;
    tracing::warn!("bazhen: the program {PROGRAM} failed to alert the human: {how}");
    if !waiting.failed(due) {
        return;
    }
    let opened = store
        .run(move |store| store.program_failed(PROGRAM, &how))
        .await
        .map_err(|err| err.to_string())
        .and_then(|opened| opened.map_err(|err| err.to_string()));
    if let Err(err) = opened {
        tracing::warn!("bazhen: the notice that alerts fail couldn't be opened: {err}");
    }
}

#[cfg(test)]
mod tests;
