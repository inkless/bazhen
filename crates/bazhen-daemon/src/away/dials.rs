//! What this computer knows of those it connects to itself: whether each is being tried, how the
//! last try went, and what is told of it. Each goes by the name the human connected it as.

use std::collections::HashMap;
use std::sync::PoisonError;
use std::time::Duration;

use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::names::ComputerName;
use tokio::time::Instant;

use super::Lines;
use super::ssh::Went;
use super::tries::{Ask, How, STANDS_LONG, STARTS_WITHIN, WAKES_WITHIN, heeds, next};

/// A computer this one connects to.
#[derive(Debug)]
pub(super) struct Dial {
    name: ComputerName,
    /// The computer that answered there; none until one has.
    computer: Option<HostId>,
    /// Whether its entry in `config.toml` is as the human connected it: it isn't tried otherwise.
    is_on: bool,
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
        if !self.is_on {
            return AwayHeld::NotConnected;
        }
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

    /// Does `to` to the dial by `name`, if there is one, and says that something changed.
    fn dial<T>(&self, name: &ComputerName, to: impl FnOnce(&mut Dial) -> T) -> Option<T> {
        let done = self.dials(|dials| dials.iter_mut().find(|dial| dial.name.is(name)).map(to));
        self.changed();
        done
    }

    /// The computers the human connected, each as it is connected now and with whether its entry is
    /// as it was then. One that wasn't dialled is tried at once; any other is no more.
    pub(super) fn dials_these(&self, these: &[(ComputerName, Option<HostId>, bool)]) {
        self.dials(|dials| {
            dials.retain(|dial| these.iter().any(|(name, ..)| dial.name.is(name)));
            for (name, computer, is_on) in these {
                if let Some(dial) = dials.iter_mut().find(|dial| dial.name.is(name)) {
                    if *is_on && !dial.is_on {
                        dial.last = None;
                    }
                    dial.is_on = *is_on;
                    dial.computer.clone_from(computer);
                } else {
                    dials.push(Dial {
                        name: name.clone(),
                        computer: computer.clone(),
                        is_on: *is_on,
                        is_tried: false,
                        stood: None,
                        woke: None,
                        stopped: None,
                        last: None,
                        failed: 0,
                    });
                }
            }
        });
        self.changed();
    }

    /// The computer `name` leads to is `computer`. Told to nobody: whoever asks learned it.
    pub(super) fn leads_to(&self, name: &ComputerName, computer: Option<HostId>) {
        self.dials(|dials| {
            if let Some(dial) = dials.iter_mut().find(|dial| dial.name.is(name)) {
                dial.computer = computer;
            }
        });
    }

    /// When the computer `name` is tried next, `needed` or not: none, and it isn't, until asked.
    pub(super) fn due(&self, name: &ComputerName, needed: bool) -> Option<Instant> {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.name.is(name))?;
            match &dial.last {
                _ if !dial.is_on => None,
                Some(last) if !dial.is_due() => {
                    let needed = needed || dial.starts();
                    let after = next(last.how, needed, dial.failed, last.chance)?;
                    Some(last.ended + after)
                }
                _ => Some(Instant::now()),
            }
        })
    }

    /// Asks for a try of `name` at once; answers whether it is one that is tried at all.
    pub(super) fn ask(&self, name: &ComputerName, ask: Ask) -> bool {
        self.dial(name, |dial| {
            dial.asked(ask);
            dial.is_on
        })
        .unwrap_or(false)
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
        self.dials(|dials| {
            dials
                .iter_mut()
                .filter(|dial| dial.computer.as_ref() == Some(computer))
                .for_each(|dial| dial.asked(Ask::Message));
        });
        self.changed();
    }

    /// A line to it stands that it dialled, so nothing asked for a try any more.
    pub(super) fn needs_no_try(&self, name: &ComputerName) {
        self.dials(|dials| {
            if let Some(dial) = dials.iter_mut().find(|dial| dial.name.is(name)) {
                dial.is_tried = false;
            }
        });
    }

    /// A try of `name` begins.
    pub(super) fn tries(&self, name: &ComputerName) {
        self.dial(name, |dial| {
            dial.is_tried = true;
            dial.stood = None;
            if dial.woke.take().is_some() {
                dial.failed = 0;
            }
        });
    }

    /// The line dialled to `name` stands, and `computer` is at its end.
    pub(super) fn stood(&self, name: &ComputerName, computer: &HostId) {
        self.dial(name, |dial| {
            dial.stood = Some(Instant::now());
            dial.is_tried = false;
            dial.computer = Some(computer.clone());
        });
    }

    /// Whether the last try of `name` came to a line that stood.
    pub(super) fn has_stood(&self, name: &ComputerName) -> bool {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.name.is(name));
            dial.is_some_and(|dial| dial.stood.is_some())
        })
    }

    /// How the try of `name` went that ended now.
    pub(super) fn tried(&self, name: &ComputerName, (how, said): Went) {
        self.dial(name, |dial| {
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

    /// Why each computer this one connects to isn't connected, by its id where one answered.
    pub(super) fn held(&self) -> HashMap<HostId, AwayHeld> {
        self.dials(|dials| {
            let mut all = HashMap::new();
            for dial in dials.iter() {
                let Some(computer) = &dial.computer else {
                    continue;
                };
                let held = dial.held();
                // One connected by two names is being connected to while either is.
                all.entry(computer.clone())
                    .and_modify(|other| {
                        if held == AwayHeld::Connecting {
                            *other = held;
                        }
                    })
                    .or_insert(held);
            }
            all
        })
    }

    /// What the human is shown of the computer `name`; none for one this computer doesn't dial.
    pub(crate) fn shown(&self, name: &ComputerName) -> Option<Shown> {
        self.dials(|dials| {
            let dial = dials.iter().find(|dial| dial.name.is(name))?;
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
        let heeded = self.is_on
            && self.last.as_ref().is_none_or(|last| {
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
