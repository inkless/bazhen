//! What an agent is reminded of at two moments of its memory: once each time it fills up to
//! `memory.remind_at`, and after its harness shortened it. The words are a layer's, which the core
//! sends as they are and never reads. A moment a harness's server told of is answered on that
//! connection, as mail pushed there would wait for the turn's end, and the memory may be shortened
//! before that; one a hook told of is answered with mail.
//!
//! A share is of what an agent's context may hold before it is shortened: the size its launch has
//! its harness shorten it at, or its model's window where that is smaller. Where its launch names
//! none, it is the share the harness tells, which knows the size it shortens at by itself; and of
//! the window where it tells none.
//!
//! What was sent is kept in memory alone, so a daemon started again waits to see an agent below
//! the size before it reminds it: a reminder may be lost then, and is never sent twice for it.

use std::collections::HashMap;
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use bazhen_harness::{ChannelErrorKind, Observed, ServerId};
use bazhen_protocol::agents::ExternalRef;
use bazhen_protocol::ids::AgentId;
use bazhen_store::AgentLaunch;

use crate::agents_shared::AgentsShared;
use crate::channel::rpc::Rpc;
use crate::config::RemindAt;
use crate::in_force::Live;
use crate::promised::{MemoryMoment, Reminder, Reminds};

/// When agents are reminded, and of what.
#[derive(Debug)]
pub struct Reminders {
    /// Which say when an agent's memory is nearly full.
    live: Live,
    reminds: Reminds,
    gauges: StdMutex<HashMap<AgentId, Gauge>>,
    compaction_ids: StdMutex<HashMap<AgentId, (String, String)>>,
}

/// How full an agent's memory was last seen to be, on the session it was on.
#[derive(Debug)]
struct Gauge {
    session: String,
    measure: Measure,
    level: Level,
    /// The window already said to be too small to be reminded in.
    small: Option<u64>,
}

/// What an agent's memory is measured by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Measure {
    /// The setting, and not the size it comes to: a share's moves with the model's window, which
    /// starts nothing over.
    at: RemindAt,
    /// The size its launch has its harness shorten it at, which no restart changes. Read for a share
    /// alone, so none here says nothing of the launch under a number of tokens.
    shortened_at: Option<u64>,
}

impl Measure {
    /// The tokens at which an agent, its model's window `window`, is nearly full; none for a share
    /// where neither that nor the size it is shortened at is known.
    fn size(self, window: Option<u64>) -> Option<u64> {
        match self.at {
            RemindAt::Tokens(at) => Some(at),
            RemindAt::Percent(_) | RemindAt::Auto => {
                let whole = self.shortened_at.into_iter().chain(window).min()?;
                Some(self.at.tokens(whole))
            }
        }
    }
}

/// A reading of how full an agent's context is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Filled {
    pub(crate) tokens: u64,
    /// The tokens its model's window takes, when known.
    pub(crate) window: Option<u64>,
    /// The whole percent of the size its harness shortens it at, when the harness told it.
    pub(crate) share: Option<u8>,
}

impl Filled {
    /// The reading `fact` is; none for a fact about something else.
    pub(crate) fn told(fact: &Observed) -> Option<Self> {
        match *fact {
            Observed::Filled {
                tokens,
                window,
                share,
            } => Some(Self {
                tokens,
                window,
                share,
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Not seen below the size since the daemon started, the session did, `memory.remind_at` was
    /// set, or its memory was shortened: a reading above it may be from before that.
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
        Self::new(Live::default(), Reminds::nothing())
    }
}

impl Reminders {
    pub fn new(live: Live, reminds: Reminds) -> Self {
        Self {
            live,
            reminds,
            gauges: StdMutex::default(),
            compaction_ids: StdMutex::default(),
        }
    }

    fn gauges(&self) -> MutexGuard<'_, HashMap<AgentId, Gauge>> {
        self.gauges.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in that the context of `agent`, measured by `measure`, is `filled` on `session`, and
    /// says what that calls for.
    fn reading(&self, agent: &AgentId, session: &str, measure: Measure, filled: Filled) -> Due {
        let Filled {
            tokens,
            window,
            share,
        } = filled;
        // The share a harness tells is of the size it does shorten at, which its launch names or
        // only it knows.
        let told = match measure {
            Measure {
                at: RemindAt::Percent(percent),
                shortened_at: None,
            } => share.map(|share| share >= percent),
            Measure {
                at: RemindAt::Auto,
                shortened_at: None,
            } => share.map(|share| {
                share > 0
                    && tokens
                        >= measure
                            .at
                            .tokens(tokens.saturating_mul(100) / u64::from(share))
            }),
            _ => None,
        };
        let at = measure.size(window);
        let Some(full) = told.or_else(|| at.map(|at| tokens >= at)) else {
            return Due::Nothing;
        };
        let mut gauges = self.gauges();
        let fresh = || Gauge {
            session: session.to_owned(),
            measure,
            level: Level::Unseen,
            small: None,
        };
        let gauge = gauges.entry(agent.clone()).or_insert_with(fresh);
        if gauge.measure != measure {
            *gauge = fresh();
        }
        if gauge.session != session {
            session.clone_into(&mut gauge.session);
            gauge.level = Level::Unseen;
        }
        if full {
            if gauge.level != Level::Below {
                return Due::Nothing;
            }
            gauge.level = Level::Reminded;
            return Due::NearlyFull;
        }
        if gauge.level == Level::Unseen {
            gauge.level = Level::Below;
        }
        match window.zip(at).filter(|(window, at)| window < at) {
            Some((window, at)) if gauge.small != Some(window) => {
                gauge.small = Some(window);
                Due::TooSmall { window, at }
            }
            _ => Due::Nothing,
        }
    }

    /// A first snapshot, including after a restart, only establishes what was already there.
    pub(crate) fn new_summary(&self, agent: &AgentId, session: &str, id: &str) -> bool {
        let mut compaction_ids = self
            .compaction_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let previous = compaction_ids
            .entry(agent.clone())
            .or_insert_with(|| (session.to_owned(), id.to_owned()));
        if previous.0 != session {
            *previous = (session.to_owned(), id.to_owned());
            return false;
        }
        if id <= previous.1.as_str() {
            return false;
        }
        id.clone_into(&mut previous.1);
        true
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
        self.compaction_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(agent);
    }
}

/// Takes in that `agent`'s context is `filled` on `session`, and says what that calls for: nothing while its launch can't be read, which the next reading tries again.
pub(crate) async fn reading(
    shared: &AgentsShared,
    agent: &AgentId,
    session: &str,
    filled: Filled,
) -> Due {
    let reminders = &shared.reminders;
    let at = reminders.live.now().remind_at;
    let known = reminders
        .gauges()
        .get(agent)
        .map(|gauge| gauge.measure)
        .filter(|measure| measure.at == at);
    let shortened_at = match (known, at) {
        (Some(known), _) => known.shortened_at,
        (None, RemindAt::Tokens(_)) => None,
        (None, RemindAt::Percent(_) | RemindAt::Auto) => match launch(shared, agent).await {
            Ok(Some(launch)) if !bazhen_harness::takes_compact_window(launch.harness) => None,
            Ok(Some(launch)) => launch.compact_window_tokens.map(u64::from),
            Ok(None) => return Due::Nothing,
            Err(why) => {
                tracing::warn!("bazhen: can't say how full agent {agent}'s memory is: {why}");
                return Due::Nothing;
            }
        },
    };
    reminders.reading(agent, session, Measure { at, shortened_at }, filled)
}

/// `agent`'s launch, as the store has it.
async fn launch(
    shared: &AgentsShared,
    agent: &AgentId,
) -> Result<Option<AgentLaunch>, &'static str> {
    let id = agent.as_str().to_owned();
    shared
        .store
        .run(move |store| store.reads().agent_launch(&id))
        .await
        .map_err(|_| "the store ran no read")?
        .map_err(|_| "its launch couldn't be read")
}

async fn told_words(shared: &AgentsShared, agent: &AgentId) -> Result<bool, &'static str> {
    let id = agent.as_str().to_owned();
    shared
        .store
        .run(move |store| store.reads().told_words(&id))
        .await
        .map_err(|_| "the store ran no read")?
        .map_err(|_| "its launch couldn't be read")
}

/// Where a reminder goes.
pub(crate) enum Over<'a> {
    /// The agent's mail.
    Mail,
    /// The session, on the connection its harness's server told the moment on.
    Server {
        server: &'a ServerId,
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
pub(crate) async fn answer(shared: &AgentsShared, agent: &AgentId, due: Due, over: Over<'_>) {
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
pub(crate) async fn remind(
    shared: &AgentsShared,
    agent: &AgentId,
    moment: MemoryMoment,
    over: Over<'_>,
) {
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
                server,
                session,
                on,
            } => placed(shared, server, session, on, &reminder.text).await?,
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
    shared: &AgentsShared,
    agent: &AgentId,
    moment: MemoryMoment,
    over: &Over<'_>,
) -> Result<Option<Reminder>, String> {
    let launch = launch(shared, agent).await?;
    if !launch.is_some_and(|launch| over.reaches(launch.external_ref.as_ref())) {
        return Ok(None);
    }
    // The words speak of Bazhen's own, so a Minimal agent, told none of those, is reminded of nothing.
    if !told_words(shared, agent).await? {
        return Ok(None);
    }
    let reminds = shared.reminders.reminds.clone();
    tokio::task::spawn_blocking(move || reminds.now(moment))
        .await
        .map_err(|err| crate::joined::said(&err))
}

/// Queues `text` as mail of Bazhen's to `agent`, and hands it over.
async fn mailed(shared: &AgentsShared, agent: &AgentId, text: String) -> Result<(), String> {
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
    shared: &AgentsShared,
    server: &ServerId,
    session: &str,
    on: &Rpc,
    text: &str,
) -> Result<(), &'static str> {
    let agents = shared.agents.as_ref().ok_or("this daemon runs no agents")?;
    let harness = agents
        .harnesses()
        .at(server)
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
    /// Both ways to say [`AT`], in [`WINDOW`].
    const BOTH: [RemindAt; 2] = [RemindAt::Tokens(AT), RemindAt::Percent(26)];

    fn agent() -> AgentId {
        AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap()
    }

    fn reminders(at: RemindAt) -> Reminders {
        Reminders::new(crate::agents_testing::reminding(at), Reminds::nothing())
    }

    /// A reading of `tokens` that tells no share.
    fn of(tokens: u64, window: Option<u64>) -> Filled {
        Filled {
            tokens,
            window,
            share: None,
        }
    }

    /// What an agent whose launch names no size is measured by now.
    fn measure(r: &Reminders) -> Measure {
        Measure {
            at: r.live.now().remind_at,
            shortened_at: None,
        }
    }

    /// Whether each of `tokens`, read in turn on `session`, calls for the reminder.
    fn nearly_full<const N: usize>(r: &Reminders, session: &str, tokens: [u64; N]) -> [bool; N] {
        tokens.map(|t| r.reading(&agent(), session, measure(r), of(t, WINDOW)) == Due::NearlyFull)
    }

    #[test]
    fn reminds_once_as_the_memory_reaches_the_size_and_again_only_after_it_was_shortened() {
        for at in BOTH {
            let r = reminders(at);
            let first = nearly_full(&r, "s", [1_000, AT - 1, AT, AT + 1, 1_000, AT]);
            r.shortened(&agent());
            // A reading from before the shortening may come after it.
            let again = nearly_full(&r, "s", [AT, 1_000, AT, AT]);
            assert_eq!(
                (first, again),
                (
                    [false, false, true, false, false, false],
                    [false, false, true, false]
                ),
                "{at:?}"
            );
        }
    }

    #[test]
    fn a_new_summary_rearms_nearly_full_once_and_a_replayed_one_does_not() {
        let r = reminders(RemindAt::Auto);
        let summary = |session, id| {
            let new = r.new_summary(&agent(), session, id);
            if new {
                r.shortened(&agent());
            }
            new
        };
        let fill = || nearly_full(&r, "s", [1000, 799_999, 800_000]);
        assert!(!summary("s", "msg_01"));
        assert_eq!(fill(), [false, false, true]);
        assert!(summary("s", "msg_02"));
        assert!(!summary("s", "msg_02"));
        assert_eq!(fill(), [false, false, true]);
        assert!(!summary("s", "msg_02"));
        assert_eq!(fill(), [false; 3]);
        assert!(!summary("other", "msg_03"));
    }

    #[test]
    fn reminds_again_on_a_new_session_once_that_one_fills_up() {
        let r = reminders(RemindAt::Tokens(AT));
        let old = nearly_full(&r, "old", [0, AT]);
        let new = nearly_full(&r, "new", [AT, 0, AT]);
        assert_eq!((old, new), ([false, true], [false, false, true]));
    }

    #[test]
    fn reminds_no_agent_first_seen_past_the_size() {
        let first = BOTH.map(|at| nearly_full(&reminders(at), "s", [AT, AT + 1]));
        assert_eq!(first, [[false, false]; 2]);
    }

    #[test]
    fn takes_a_share_of_the_size_an_agent_is_shortened_at_or_of_a_smaller_window_or_neither() {
        let at = RemindAt::Percent(70);
        let sizes = [
            (Some(200_000), None),
            (Some(200_000), Some(1_000_000)),
            (Some(400_000), Some(200_000)),
            (None, Some(1_000_000)),
            (None, None),
        ];
        assert_eq!(
            sizes.map(|(shortened_at, window)| Measure { at, shortened_at }.size(window)),
            [
                Some(140_000),
                Some(140_000),
                Some(140_000),
                Some(700_000),
                None
            ]
        );
    }

    #[test]
    fn says_once_per_window_that_it_ends_before_the_size() {
        let r = reminders(RemindAt::Tokens(AT));
        let read = |window| r.reading(&agent(), "s", measure(&r), of(10, window));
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
    fn goes_by_a_size_set_since_as_a_daemon_started_with_it_would() {
        let r = reminders(RemindAt::Tokens(AT));
        let set = |at| r.live.replace(crate::agents_testing::in_force(at));
        let small = || r.reading(&agent(), "s", measure(&r), of(0, Some(1_000)));
        let before = nearly_full(&r, "s", [0, AT]);
        set(RemindAt::Tokens(AT + 100));
        let raised = nearly_full(&r, "s", [AT, AT + 99, AT + 100, AT + 101]);
        let said = [small(), small()];
        set(RemindAt::Tokens(AT));
        let lowered = (nearly_full(&r, "s", [AT + 50, 0, AT]), small());
        set(RemindAt::Percent(50));
        let shared = nearly_full(&r, "s", [AT, 499_999, 500_000]);
        let too_small = |at| Due::TooSmall { window: 1_000, at };
        assert_eq!(
            (before, raised, lowered, shared),
            (
                [false, true],
                [false, false, true, false],
                ([false, false, true], too_small(AT)),
                [false, false, true]
            )
        );
        assert_eq!(said, [too_small(AT + 100), Due::Nothing]);
    }

    #[test]
    fn reminds_once_in_a_filling_at_a_share_of_a_window_that_grows() {
        let r = reminders(RemindAt::Percent(70));
        let read = |tokens, window| {
            r.reading(&agent(), "s", measure(&r), of(tokens, Some(window))) == Due::NearlyFull
        };
        assert_eq!(
            [
                read(0, 200_000),
                read(140_000, 200_000),
                read(140_001, 1_000_000),
                read(700_000, 1_000_000),
            ],
            [false, true, false, false]
        );
    }

    /// Whether each reading of 1,000 tokens in [`WINDOW`], told as `shares` of the size it is
    /// shortened at, calls for the reminder of an agent measured by `measure`.
    fn nearly_full_by_share<const N: usize>(
        r: &Reminders,
        measure: Measure,
        shares: [u8; N],
    ) -> [bool; N] {
        shares.map(|share| {
            let filled = Filled {
                share: Some(share),
                ..of(1_000, WINDOW)
            };
            r.reading(&agent(), "s", measure, filled) == Due::NearlyFull
        })
    }

    #[test]
    fn reminds_once_by_the_share_told_until_the_memory_was_shortened_however_it_moves_about() {
        let r = reminders(RemindAt::Percent(70));
        let first = nearly_full_by_share(&r, measure(&r), [69, 70, 69, 70, 71, 3, 100]);
        r.shortened(&agent());
        let again = nearly_full_by_share(&r, measure(&r), [90, 10, 70, 70]);
        assert_eq!(
            (first, again),
            (
                [false, true, false, false, false, false, false],
                [false, false, true, false]
            )
        );
    }

    #[test]
    fn reminds_by_default_from_a_share_told_with_no_size_known() {
        let read = |tokens: u64, share: u8| {
            let r = reminders(RemindAt::Auto);
            let below = r.reading(&agent(), "s", measure(&r), of(0, WINDOW));
            assert_eq!(below, Due::Nothing);
            let filled = Filled {
                share: Some(share),
                ..of(tokens, WINDOW)
            };
            r.reading(&agent(), "s", measure(&r), filled) == Due::NearlyFull
        };
        assert_eq!(
            [
                read(316_000, 79),
                read(320_000, 80),
                read(138_000, 69),
                read(140_000, 70),
                read(0, 0),
                read(400_000, 0),
            ],
            [false, true, false, true, false, false]
        );
    }

    #[test]
    fn goes_by_no_share_told_where_the_launch_or_the_setting_names_the_size() {
        let by_tokens = reminders(RemindAt::Tokens(AT));
        let by_launch = reminders(RemindAt::Percent(70));
        let launched = Measure {
            shortened_at: Some(200_000),
            ..measure(&by_launch)
        };
        assert_eq!(
            [
                nearly_full_by_share(&by_tokens, measure(&by_tokens), [1, 99]),
                nearly_full_by_share(&by_launch, launched, [1, 99]),
            ],
            [[false, false]; 2]
        );
        let full = of(140_000, WINDOW);
        assert_eq!(
            by_launch.reading(&agent(), "s", launched, full),
            Due::NearlyFull
        );
    }

    #[test]
    fn starts_over_with_an_agent_it_forgot() {
        let r = reminders(RemindAt::Tokens(AT));
        let before = nearly_full(&r, "s", [0]);
        r.forget(&agent());
        assert_eq!((before, nearly_full(&r, "s", [AT])), ([false], [false]));
    }
}
