//! What an agent is reminded of at two moments of its memory: once each time it fills up to
//! `memory.remind_at`, and after its harness shortened it. The words are a layer's, which the core
//! sends as they are and never reads. A moment a harness's server told of is answered on that
//! connection, as mail pushed there would wait for the turn's end, and the memory may be shortened
//! before that; one a hook told of is answered with mail.
//!
//! What was sent is kept in memory alone, so a daemon started again waits to see an agent below
//! the size before it reminds it: a reminder may be lost then, and is never sent twice for it.

use std::collections::HashMap;
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use bazhen_harness::{ChannelErrorKind, HarnessId};
use bazhen_protocol::agents::ExternalRef;
use bazhen_protocol::ids::AgentId;

use crate::channel::rpc::Rpc;
use crate::layer::{MemoryMoment, Reminder, Reminds};
use crate::routes::Shared;

/// When agents are reminded, and of what.
#[derive(Debug)]
pub(crate) struct Reminders {
    /// How many tokens an agent's context holds when it is nearly full; none, and it never is.
    at: Option<u64>,
    reminds: Reminds,
    gauges: StdMutex<HashMap<AgentId, Gauge>>,
}

/// How full an agent's memory was last seen to be, on the session it was on.
#[derive(Debug)]
struct Gauge {
    session: String,
    level: Level,
    /// The window already said to be too small to be reminded in.
    small: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Not seen below the size since the daemon started, the session did, or its memory was
    /// shortened: a reading above it may be from before that.
    Unseen,
    Below,
    /// Seen to pass the size, for which it was reminded.
    Reminded,
}

/// What a reading of an agent's memory calls for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Due {
    Nothing,
    /// It just passed the size.
    NearlyFull,
    /// Its model's window ends before the size, so it is never reminded: said once.
    TooSmall {
        window: u64,
        at: u64,
    },
}

impl Default for Reminders {
    fn default() -> Self {
        Self::new(None, Reminds::nothing())
    }
}

impl Reminders {
    pub(crate) fn new(at: Option<u64>, reminds: Reminds) -> Self {
        Self {
            at,
            reminds,
            gauges: StdMutex::default(),
        }
    }

    fn gauges(&self) -> MutexGuard<'_, HashMap<AgentId, Gauge>> {
        self.gauges.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in that `agent`'s context holds `tokens` of its model's `window` on `session`, and
    /// says what that calls for.
    pub(crate) fn reading(
        &self,
        agent: &AgentId,
        session: &str,
        tokens: u64,
        window: Option<u64>,
    ) -> Due {
        let Some(at) = self.at else {
            return Due::Nothing;
        };
        let mut gauges = self.gauges();
        let gauge = gauges.entry(agent.clone()).or_insert_with(|| Gauge {
            session: session.to_owned(),
            level: Level::Unseen,
            small: None,
        });
        if gauge.session != session {
            session.clone_into(&mut gauge.session);
            gauge.level = Level::Unseen;
        }
        if tokens >= at {
            if gauge.level != Level::Below {
                return Due::Nothing;
            }
            gauge.level = Level::Reminded;
            return Due::NearlyFull;
        }
        if gauge.level == Level::Unseen {
            gauge.level = Level::Below;
        }
        match window.filter(|window| *window < at) {
            Some(window) if gauge.small != Some(window) => {
                gauge.small = Some(window);
                Due::TooSmall { window, at }
            }
            _ => Due::Nothing,
        }
    }

    /// Takes in that `agent`'s memory was shortened, so that it may fill up again.
    pub(crate) fn shortened(&self, agent: &AgentId) {
        if let Some(gauge) = self.gauges().get_mut(agent) {
            gauge.level = Level::Unseen;
        }
    }

    /// Forgets `agent`, which has closed.
    pub(crate) fn forget(&self, agent: &AgentId) {
        self.gauges().remove(agent);
    }
}

/// Where a reminder goes.
pub(crate) enum Over<'a> {
    /// The agent's mail.
    Mail,
    /// The session, on the connection its harness's server told the moment on.
    Server {
        harness: HarnessId,
        session: &'a str,
        on: &'a Rpc,
    },
}

impl Over<'_> {
    /// Whether it reaches an agent whose session is `bound`: a server's session may no longer be
    /// the agent's.
    fn reaches(&self, bound: Option<&ExternalRef>) -> bool {
        match self {
            Self::Mail => true,
            Self::Server { session, .. } => bound.is_some_and(|bound| bound.id == *session),
        }
    }
}

/// Does what is `due`, by a reading of `agent`'s memory.
pub(crate) async fn answer(shared: &Shared, agent: &AgentId, due: Due, over: Over<'_>) {
    match due {
        Due::Nothing => {}
        Due::NearlyFull => remind(shared, agent, MemoryMoment::NearlyFull, over).await,
        Due::TooSmall { window, at } => {
            // Only of an agent that would have been reminded.
            if let Ok(Some(reminder)) =
                reminder(shared, agent, MemoryMoment::NearlyFull, &over).await
            {
                tracing::info!(
                    "bazhen: agent {agent} is never sent {}: its model's window of {window} tokens \
                     ends before memory.remind_at, {at}",
                    reminder.name
                );
            }
        }
    }
}

/// Sends `agent` its reminder at `moment`, if it has one, and logs that it did or couldn't, by the
/// reminder's name and never its text.
pub(crate) async fn remind(shared: &Shared, agent: &AgentId, moment: MemoryMoment, over: Over<'_>) {
    let what = match moment {
        MemoryMoment::NearlyFull => "is nearly full",
        MemoryMoment::Shortened => "was shortened",
    };
    let sent = async {
        let Some(reminder) = reminder(shared, agent, moment, &over).await? else {
            return Ok(None);
        };
        match over {
            Over::Mail => mailed(shared, agent, reminder.text).await?,
            Over::Server {
                harness,
                session,
                on,
            } => placed(shared, harness, session, on, &reminder.text).await?,
        }
        Ok::<_, String>(Some(reminder.name))
    };
    match sent.await {
        Ok(None) => {}
        Ok(Some(name)) => {
            tracing::info!("bazhen: agent {agent}'s memory {what}: sent it {name}");
        }
        Err(why) => {
            tracing::warn!("bazhen: agent {agent}'s memory {what}, and it wasn't reminded: {why}");
        }
    }
}

/// `agent`'s reminder in force at `moment`, none for an agent with none or one `over` doesn't reach.
async fn reminder(
    shared: &Shared,
    agent: &AgentId,
    moment: MemoryMoment,
    over: &Over<'_>,
) -> Result<Option<Reminder>, String> {
    let id = agent.as_str().to_owned();
    let launch = shared
        .store
        .run(move |store| store.reads().agent_launch(&id))
        .await
        .map_err(|_| "the store ran no read")?
        .map_err(|_| "its launch couldn't be read")?;
    let Some(launch) = launch.filter(|launch| over.reaches(launch.external_ref.as_ref())) else {
        return Ok(None);
    };
    let reminds = shared.reminders.reminds.clone();
    tokio::task::spawn_blocking(move || reminds.now(&launch.labels, moment))
        .await
        .map_err(|err| crate::joined::said(&err))
}

/// Queues `text` as mail of Bazhen's to `agent`, and hands it over.
async fn mailed(shared: &Shared, agent: &AgentId, text: String) -> Result<(), String> {
    let agents = shared.agents.clone().ok_or("this daemon runs no agents")?;
    let id = agent.clone();
    let fresh = shared
        .store
        .run(move |store| {
            let mut fresh = Vec::new();
            store.write(|w| {
                let mail = crate::mail::bazhen(&text);
                crate::mail::queue(w, agents.harnesses(), &id, mail, &mut fresh)
            })?;
            Ok::<_, crate::mail::Sending>(fresh)
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    for queued in fresh {
        crate::mail::deliver(shared, queued).await;
    }
    Ok(())
}

/// Puts `text` on `session`. Why it couldn't be is in fixed words: an error's own may quote it.
async fn placed(
    shared: &Shared,
    harness: HarnessId,
    session: &str,
    on: &Rpc,
    text: &str,
) -> Result<(), &'static str> {
    let agents = shared.agents.as_ref().ok_or("this daemon runs no agents")?;
    let harness = agents
        .harnesses()
        .get(harness)
        .ok_or("this daemon doesn't run its harness")?;
    harness
        .remind(text, session, on)
        .await
        .map_err(|err| match err.kind {
            ChannelErrorKind::Refused => "the server refused it",
            ChannelErrorKind::Failed => "the request failed",
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 260_000;
    const WINDOW: Option<u64> = Some(1_000_000);

    fn agent() -> AgentId {
        AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap()
    }

    fn reminders(at: Option<u64>) -> Reminders {
        Reminders::new(at, Reminds::nothing())
    }

    /// Whether each of `tokens`, read in turn on `session`, calls for the reminder.
    fn nearly_full<const N: usize>(r: &Reminders, session: &str, tokens: [u64; N]) -> [bool; N] {
        tokens.map(|t| r.reading(&agent(), session, t, WINDOW) == Due::NearlyFull)
    }

    #[test]
    fn reminds_once_as_the_memory_reaches_the_size_and_again_only_after_it_was_shortened() {
        let r = reminders(Some(AT));
        let first = nearly_full(&r, "s", [1_000, AT - 1, AT, AT + 1, 1_000, AT]);
        r.shortened(&agent());
        // A reading from before the shortening may come after it.
        let again = nearly_full(&r, "s", [AT, 1_000, AT, AT]);
        assert_eq!(
            (first, again),
            (
                [false, false, true, false, false, false],
                [false, false, true, false]
            )
        );
    }

    #[test]
    fn reminds_again_on_a_new_session_once_that_one_fills_up() {
        let r = reminders(Some(AT));
        let old = nearly_full(&r, "old", [0, AT]);
        let new = nearly_full(&r, "new", [AT, 0, AT]);
        assert_eq!((old, new), ([false, true], [false, false, true]));
    }

    #[test]
    fn reminds_no_agent_first_seen_past_the_size_or_with_no_size_set() {
        assert_eq!(
            (
                nearly_full(&reminders(Some(AT)), "s", [AT, AT + 1]),
                nearly_full(&reminders(None), "s", [0, AT]),
            ),
            ([false, false], [false, false])
        );
    }

    #[test]
    fn says_once_per_window_that_it_ends_before_the_size() {
        let r = reminders(Some(AT));
        let read = |window| r.reading(&agent(), "s", 10, window);
        let small = |window| Due::TooSmall { window, at: AT };
        assert_eq!(
            [
                read(None),
                read(Some(AT)),
                read(Some(200_000)),
                read(Some(200_000)),
                read(Some(100_000)),
            ],
            [
                Due::Nothing,
                Due::Nothing,
                small(200_000),
                Due::Nothing,
                small(100_000),
            ]
        );
    }

    #[test]
    fn starts_over_with_an_agent_it_forgot() {
        let r = reminders(Some(AT));
        let before = nearly_full(&r, "s", [0]);
        r.forget(&agent());
        assert_eq!((before, nearly_full(&r, "s", [AT])), ([false], [false]));
    }
}
