//! What this computer knows of those it connects to itself: whether each is being tried, how the
//! last try went, and what is told of it. Each goes by its own id.

use std::collections::HashMap;
use std::sync::PoisonError;
use std::time::Duration;

use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail::AwayHeld;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Lines;
use super::ssh::Went;
use super::tries::{Ask, How, STANDS_LONG, STARTS_WITHIN, WAKES_WITHIN, heeds, next};

/// A computer this one connects to.
#[derive(Debug)]
pub(super) struct Dial {
    computer: HostId,
    /// Whether a try is under way, or due at once.
    is_tried: bool,
    /// Since when the line that try came to stood, if it did.
    stood: Option<Instant>,
    /// When this computer woke, where no try began since: a line that stood then may be dead.
    woke: Option<Instant>,
    /// When that Bazhen ended a line itself, where only that none runs there was found since.
    stopped: Option<Instant>,
    /// How the last try went; none before the first has ended.
    last: Option<Last>,
    /// How many in a row came to nothing.
    failed: u32,
}

#[derive(Debug, Clone)]
struct Last {
    how: How,
    /// ssh's own words, for the human alone.
    said: Option<String>,
    ended: Instant,
    /// When a try first went so, with none that went otherwise since.
    since: String,
    chance: f64,
}

/// What the human is shown of a computer this one connects to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) held: AwayHeld,
    /// ssh's own words, of the last try.
    pub(crate) said: Option<String>,
    /// Since when it is so; none before a first try ended.
    pub(crate) since: Option<String>,
}

impl Dial {
    fn new(computer: HostId) -> Self {
        Self {
            computer,
            is_tried: false,
            stood: None,
            woke: None,
            stopped: None,
            last: None,
            failed: 0,
        }
    }

    /// Whether a try is under way, or due at once.
    fn is_due(&self) -> bool {
        let woke = self.woke.is_some_and(|at| at.elapsed() < WAKES_WITHIN);
        let last = self.last.as_ref();
        self.is_tried
            || woke && last.is_none_or(|last| heeds(last.how, Ask::Woke, last.ended.elapsed()))
    }

    /// Whether that Bazhen may be starting again.
    fn starts(&self) -> bool {
        self.stopped.is_some_and(|at| at.elapsed() < STARTS_WITHIN)
    }

    /// Why no line stands.
    fn held(&self) -> AwayHeld {
        match &self.last {
            _ if self.is_due() => AwayHeld::Connecting,
            None => AwayHeld::Connecting,
            Some(last) => match last.how {
                How::Held(held) => held,
                // It ended the line, as its Bazhen stopped.
                How::Ended => AwayHeld::NotRunning,
                How::ConnectedAlready => AwayHeld::Unreachable,
            },
        }
    }
}

fn chance() -> f64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    // Seeded anew for each, which is chance enough for this.
    let drawn = std::hash::RandomState::new().build_hasher().finish();
    f64::from(u32::try_from(drawn >> 32).unwrap_or(0)) / f64::from(u32::MAX)
}

impl Lines {
    fn dials<T>(&self, of: impl FnOnce(&mut Vec<Dial>) -> T) -> T {
        let mut dials = self.0.dials.lock().unwrap_or_else(PoisonError::into_inner);
        of(&mut dials)
    }

    /// Does `to` to the dial of `computer`, if there is one, and says that something changed.
    fn dial<T>(&self, computer: &HostId, to: impl FnOnce(&mut Dial) -> T) -> Option<T> {
        let done = self.dials(|dials| {
            dials
                .iter_mut()
                .find(|dial| dial.computer == *computer)
                .map(to)
        });
        self.changed();
        done
    }

    /// The computers the human connected. One that wasn't dialled is tried at once; any other is no
    /// more.
    pub(super) fn dials_these(&self, these: &[HostId]) {
        self.dials(|dials| {
            dials.retain(|dial| these.contains(&dial.computer));
            for computer in these {
                if !dials.iter().any(|dial| dial.computer == *computer) {
                    dials.push(Dial::new(computer.clone()));
                }
            }
        });
        self.changed();
    }

    /// `computer` is reached otherwise from now on: what is known of its tries says nothing of that.
    pub(super) fn dials_anew(&self, computer: &HostId) {
        self.dial(computer, |dial| *dial = Dial::new(computer.clone()));
    }

    /// When `computer` is tried next, `needed` or not; none where this one doesn't connect to it.
    pub(super) fn due(&self, computer: &HostId, needed: bool) -> Option<Instant> {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.computer == *computer)?;
            match &dial.last {
                Some(last) if !dial.is_due() => {
                    let needed = needed || dial.starts();
                    let after = next(last.how, needed, dial.failed, last.chance);
                    Some(last.ended + after)
                }
                _ => Some(Instant::now()),
            }
        })
    }

    /// Asks for a try of `computer` at once; answers whether this one connects to it at all.
    pub(super) fn ask(&self, computer: &HostId, ask: Ask) -> bool {
        self.dial(computer, |dial| dial.asked(ask)).is_some()
    }

    /// This computer woke: every other one is tried, or once its line ends where one stands.
    pub(super) fn woke(&self) {
        let now = Some(Instant::now());
        self.dials(|dials| dials.iter_mut().for_each(|dial| dial.woke = now));
        self.changed();
    }

    /// An agent wrote to one of `computer`'s, which is tried at once where that may help. It counts
    /// as being tried from here on, so no sender is told in between that it can't be reached.
    pub(super) fn written_to(&self, computer: &HostId) {
        if self.connected().has(computer) {
            return;
        }
        self.ask(computer, Ask::Message);
    }

    /// A line to it stands that it dialled, so nothing asked for a try any more.
    pub(super) fn needs_no_try(&self, computer: &HostId) {
        self.dials(|dials| {
            if let Some(dial) = dials.iter_mut().find(|dial| dial.computer == *computer) {
                dial.is_tried = false;
            }
        });
    }

    /// A try of `computer` begins, of those that go on until `over`; answers whether they do. Asked
    /// under the lock that [`Self::dials_anew`] takes, so what an ssh of before came to is never
    /// written of the one in its place.
    pub(super) fn tries(&self, computer: &HostId, over: &CancellationToken) -> bool {
        let goes_on = self.dial(computer, |dial| {
            if over.is_cancelled() {
                return false;
            }
            dial.is_tried = true;
            dial.stood = None;
            if dial.woke.take().is_some() {
                dial.failed = 0;
            }
            true
        });
        goes_on.unwrap_or(false)
    }

    /// The line dialled to `computer` stands.
    pub(super) fn stood(&self, computer: &HostId) {
        self.dial(computer, |dial| {
            dial.stood = Some(Instant::now());
            dial.is_tried = false;
        });
    }

    /// Whether the last try of `computer` came to a line that stood.
    pub(super) fn has_stood(&self, computer: &HostId) -> bool {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.computer == *computer);
            dial.is_some_and(|dial| dial.stood.is_some())
        })
    }

    /// How the try of `computer` went that ended now, of those that go on until `over`.
    pub(super) fn tried(&self, computer: &HostId, (how, said): Went, over: &CancellationToken) {
        self.dial(computer, |dial| {
            if over.is_cancelled() {
                return;
            }
            let stood_long = dial.stood.is_some_and(|at| at.elapsed() >= STANDS_LONG);
            dial.failed = if stood_long { 1 } else { dial.failed + 1 };
            dial.stopped = match how {
                How::Ended => Some(Instant::now()),
                How::Held(AwayHeld::NotRunning) => dial.stopped,
                _ => None,
            };
            let since = match dial.last.take() {
                Some(last) if last.how == how && dial.stood.is_none() => last.since,
                _ => super::written(jiff::Timestamp::now()),
            };
            dial.is_tried = false;
            dial.last = Some(Last {
                how,
                said,
                ended: Instant::now(),
                since,
                chance: chance(),
            });
        });
    }

    /// Why each computer this one connects to isn't connected.
    pub(super) fn held(&self) -> HashMap<HostId, AwayHeld> {
        self.dials(|dials| {
            let held = dials
                .iter()
                .map(|dial| (dial.computer.clone(), dial.held()));
            held.collect()
        })
    }

    /// What the human is shown of `computer`; none for one this computer doesn't dial.
    pub(crate) fn shown(&self, computer: &HostId) -> Option<Shown> {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.computer == *computer)?;
            let last = dial.last.as_ref();
            Some(Shown {
                held: dial.held(),
                said: last.and_then(|last| last.said.clone()),
                since: last.map(|last| last.since.clone()),
            })
        })
    }
}

impl Dial {
    fn asked(&mut self, ask: Ask) {
        let heeded = self.last.as_ref().is_none_or(|last| {
            let ago: Duration = Instant::now().saturating_duration_since(last.ended);
            heeds(last.how, ask, ago)
        });
        // A line that stands is no try, and what is asked of one under way it answers.
        if heeded && !self.is_tried {
            self.is_tried = true;
            self.failed = 0;
        }
    }
}
