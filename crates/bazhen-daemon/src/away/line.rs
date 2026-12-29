//! One end of a line to another computer's Bazhen, over anything that carries lines both ways.
//!
//! Each side greets first, the one that dialled as the other has: what it greets may be no Bazhen
//! until then. Then it asks after what the other has already, and sends what it isn't
//! known to have, oldest first, a few at a time. It looks at the store again after each commit, so
//! what is written while the line stands comes after what waited, and what moved is said.
//!
//! One agent's messages to another arrive in the order they were written, but for one case: the
//! other end's store lost some it had, as when an older copy is put back. Those wait here again once
//! it says so, and what waited already goes before them.

use std::collections::HashSet;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bazhen_protocol::away::{
    AwayAgent, AwayFrom, AwayMessage, AwayMoved, AwayStands, AwayTook, HeldMessage,
    MAIL_AGENTS_MAX, MAIL_ASK_MAX, MAIL_LINE_MAX_BYTES, MAIL_LINE_VERSION, MailGreeting, MailLine,
    Unread,
};
use bazhen_protocol::ids::{HostId, MessageId};
use bazhen_protocol::mail::MessageSender;
use bazhen_protocol::mail_events::{AwayRefused, AwayState};
use bazhen_protocol::names::{AgentName, ComputerName};
use bazhen_protocol::remote::RemoteRefusal;
use bazhen_protocol::views::{COMPUTER_TEXT_MAX_BYTES, TurnedAway, TurnedAwayRow};
use bazhen_store::{AppendError, NewMail, OtherComputer, Taken, Unnamed, Writer as StoreWriter};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior};

use super::{Over, Place, SILENT_FOR, told};
use crate::agents::Agents;
use crate::layer::{MailWording, PeerMail, PeerPlace};
use crate::mail::{Queued, Sending, queue_written};
use crate::routes::Shared;

/// The most messages said and not yet answered. More would only wait on the way, where a cut
/// has them all said again.
const WINDOW: usize = 32;
/// [`Side::unsent_max`]: twice what `WINDOW` of the longest lines have.
pub(super) const UNSENT_MAX: usize = 2 * WINDOW * MAIL_LINE_MAX_BYTES;
/// How much of a code the other end refused with is logged.
const CODE_LOGGED_MAX: usize = 40;
/// How long the last lines may take to go out once a line ends.
const LAST_WORDS: Duration = Duration::from_secs(5);
/// How often the end that dialled says it is there.
const HERE_EVERY: Duration = Duration::from_secs(15);
/// How long the other side has to greet.
const GREETS_WITHIN: Duration = SILENT_FOR;

/// Which end of a line this is.
#[derive(Debug)]
pub(crate) struct Side {
    /// What the human connected the computer it dialled as; none at the end that was dialled.
    pub(crate) link: Option<ComputerName>,
    /// How often it says it is there, so the other end can tell. The end that was dialled answers
    /// each, so this one can tell too.
    pub(crate) here_every: Option<Duration>,
    /// How long it goes on with nothing said.
    pub(crate) silent_for: Option<Duration>,
    /// The most bytes queued for the other end and not yet written: one with more doesn't read.
    pub(crate) unsent_max: usize,
}

impl Side {
    /// The end that dialled the computer the human connected as `link`.
    pub(crate) fn dialling(link: ComputerName) -> Self {
        Self {
            link: Some(link),
            here_every: Some(HERE_EVERY),
            silent_for: Some(SILENT_FOR),
            unsent_max: UNSENT_MAX,
        }
    }

    pub(crate) fn dialled() -> Self {
        Self {
            link: None,
            here_every: None,
            silent_for: Some(SILENT_FOR),
            unsent_max: UNSENT_MAX,
        }
    }
}

/// How a line ended.
#[derive(Debug)]
pub(crate) enum Ended {
    /// The other end went, or can't be heard or written to.
    Gone,
    /// Nothing was said for too long.
    Silent,
    /// It reads too little of what it is said.
    Behind,
    /// It writes its lines in this version, which this build doesn't read.
    OtherVersion(u32),
    /// This daemon stops.
    Stopping,
    /// It is to begin again, as what is said when one does has changed here.
    Anew,
    /// The other end won't go on.
    TheyRefused(RemoteRefusal),
    /// This end won't, and said so.
    Refused(RemoteRefusal),
    /// This end couldn't read or write its store. What was being said wasn't answered, so it is
    /// said again on the next line.
    Failed(String),
}

impl std::fmt::Display for Ended {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gone => f.write_str("the other end is gone"),
            Self::Silent => f.write_str("it said nothing for too long"),
            Self::Behind => f.write_str("it reads too little of what it is said"),
            Self::OtherVersion(theirs) => write!(
                f,
                "its lines are of version {theirs}, and this Bazhen's of {MAIL_LINE_VERSION}"
            ),
            Self::Stopping => f.write_str("this daemon stops"),
            Self::Anew => f.write_str("it is to begin again"),
            // Their words stay out of the log, quoted or not: a code says enough.
            Self::TheyRefused(why) => {
                let code: String = why.code.chars().take(CODE_LOGGED_MAX).collect();
                write!(f, "the other end refused it: {code:?}")
            }
            // Why a line can't be read may quote them too.
            Self::Refused(why) => write!(f, "refused: {}", why.code),
            Self::Failed(why) => write!(f, "the store failed: {why}"),
        }
    }
}

/// Why this end says no more, or takes no message, by its code. A code the reader's build doesn't
/// know still says that it was refused.
fn refusal(code: &str, message: &str) -> RemoteRefusal {
    RemoteRefusal {
        code: code.to_owned(),
        message: message.to_owned(),
    }
}

fn failed(err: impl std::fmt::Display) -> Ended {
    Ended::Failed(err.to_string())
}

/// Talks to the other end, which is sent what goes in `sink` and says `lines`, until the line ends.
pub(crate) async fn serve<E>(
    shared: &Shared,
    side: &Side,
    sink: impl Sink<String>,
    lines: impl Stream<Item = Result<String, E>>,
) -> Ended {
    let (queue, queued) = mpsc::unbounded_channel();
    let says = Says {
        queue,
        unsent: Arc::default(),
    };
    let mut writing = pin!(write(sink, queued, Arc::clone(&says.unsent)));
    let lines = pin!(lines);
    // Written beside the reading, never in turn with it: two ends that each write until the other
    // reads would wait for each other for good. One that doesn't read is let go.
    let ended = tokio::select! {
        biased;
        () = shared.stop.token().cancelled() => Ended::Stopping,
        ended = talk(shared, side, &says, lines) => ended,
        () = writing.as_mut() => Ended::Gone,
    };
    let why = match &ended {
        Ended::Refused(why) => Some(why.clone()),
        Ended::OtherVersion(_) => Some(refusal(
            "other_version",
            "the two Bazhens are of versions whose messages differ: update the older one",
        )),
        _ => None,
    };
    if why.is_some() {
        let last = MailLine {
            refused: why,
            ..MailLine::new()
        };
        say(&says, &last);
        drop(says);
        let _ = tokio::time::timeout(LAST_WORDS, writing).await;
    }
    if matches!(ended, Ended::Failed(_)) {
        tracing::error!("bazhen: a line to another computer ended: {ended}");
    } else {
        tracing::info!("bazhen: a line to another computer ended: {ended}");
    }
    ended
}

/// The lines queued for the other end.
struct Says {
    queue: mpsc::UnboundedSender<String>,
    /// The bytes of those not yet written.
    unsent: Arc<AtomicUsize>,
}

/// Sends each line queued, until there are no more or the other end is gone.
async fn write(
    sink: impl Sink<String>,
    mut queued: mpsc::UnboundedReceiver<String>,
    unsent: Arc<AtomicUsize>,
) {
    let mut sink = pin!(sink);
    while let Some(line) = queued.recv().await {
        let bytes = line.len();
        if sink.send(line).await.is_err() {
            return;
        }
        unsent.fetch_sub(bytes, Ordering::Relaxed);
    }
}

fn say(says: &Says, line: &MailLine) {
    match serde_json::to_string(line) {
        Ok(line) => {
            says.unsent.fetch_add(line.len(), Ordering::Relaxed);
            // Fails only once the writer has ended, which ends the line.
            drop(says.queue.send(line));
        }
        Err(err) => tracing::error!("bazhen: a line to another computer can't be written: {err}"),
    }
}

/// The next line, or how the other end's words ended.
async fn hear<E>(
    lines: &mut Pin<&mut impl Stream<Item = Result<String, E>>>,
) -> Result<MailLine, Ended> {
    let Some(Ok(text)) = lines.next().await else {
        return Err(Ended::Gone);
    };
    let line = MailLine::read(text.as_bytes()).map_err(|unread| match unread {
        Unread::Version(theirs) => Ended::OtherVersion(theirs),
        Unread::Broken(rule) => Ended::Refused(refusal(
            "bad_line",
            &format!("a line can't be read: {rule}"),
        )),
    })?;
    match line.refused {
        Some(why) => Err(Ended::TheyRefused(why)),
        None => Ok(line),
    }
}

async fn talk<E>(
    shared: &Shared,
    side: &Side,
    says: &Says,
    mut lines: Pin<&mut impl Stream<Item = Result<String, E>>>,
) -> Ended {
    let mut talk = match Talk::greeted(shared, side, says, &mut lines).await {
        Ok(talk) => talk,
        Err(ended) => return ended,
    };
    let mut committed = shared.store.committed();
    let mut here = side.here_every.map(|every| {
        let mut here = tokio::time::interval_at(Instant::now() + every, every);
        here.set_missed_tick_behavior(MissedTickBehavior::Delay);
        here
    });
    let mut heard = Instant::now();
    if let Err(ended) = talk.begin().await {
        return ended;
    }
    loop {
        if says.unsent.load(Ordering::Relaxed) > side.unsent_max {
            return Ended::Behind;
        }
        tokio::select! {
            // A line that is there to read is read before its silence is looked at.
            biased;
            why = talk.place.over.told() => return match why {
                Over::Replaced => {
                    Ended::Refused(refusal("connected_already", "another line took its place"))
                }
                Over::Disconnected => {
                    Ended::Refused(refusal("disconnected", "the human disconnected this computer"))
                }
                Over::Anew => Ended::Anew,
            },
            () = tick(here.as_mut()) => talk.say(|line| line.here = Some(true)),
            line = hear(&mut lines) => {
                heard = Instant::now();
                let answered = match line {
                    Ok(line) => talk.answer(line).await,
                    Err(ended) => Err(ended),
                };
                if let Err(ended) = answered {
                    return ended;
                }
                // Looked at here too, so an end that never stops talking can't keep this one from it.
                if committed.has_changed().unwrap_or(false) {
                    committed.mark_unchanged();
                    if let Err(ended) = talk.look().await {
                        return ended;
                    }
                }
            }
            changed = committed.changed() => {
                if changed.is_err() {
                    return Ended::Stopping;
                }
                if let Err(ended) = talk.look().await {
                    return ended;
                }
            }
            () = silent(side.silent_for, heard) => return Ended::Silent,
        }
    }
}

async fn tick(here: Option<&mut tokio::time::Interval>) {
    match here {
        Some(here) => drop(here.tick().await),
        None => std::future::pending().await,
    }
}

async fn silent(most: Option<Duration>, heard: Instant) {
    match most {
        Some(most) => tokio::time::sleep_until(heard + most).await,
        None => std::future::pending().await,
    }
}

/// A line whose other end has greeted.
struct Talk<'a> {
    shared: &'a Shared,
    agents: Arc<Agents>,
    says: &'a Says,
    place: Place,
    /// Whether the other end dialled it.
    dialled: bool,
    /// Whether a message whose id is none was logged.
    nameless_logged: bool,
    computer: HostId,
    /// The messages said and not yet answered.
    said: HashSet<MessageId>,
    /// The newest event when the store was last looked at.
    seen: u64,
    /// The agents that were open here then; none before the first look.
    open: Option<Vec<AwayAgent>>,
}

/// What a look at the store found.
struct Look {
    newest: u64,
    moved: Vec<(MessageId, AwayStands)>,
    open: Vec<AwayAgent>,
    waiting: Vec<HeldMessage>,
}

/// Why a computer the human didn't connect can't be let in.
fn unnamed(why: Unnamed) -> RemoteRefusal {
    match why {
        Unnamed::Taken => refusal(
            "name_taken",
            "that name is taken here, by this computer or another: give one of the two its own, \
             [computer] name in its config.toml",
        ),
        Unnamed::Nameless => refusal(
            "no_name",
            "it has no name to tell it by: give it one, [computer] name in its config.toml",
        ),
    }
}

/// Keeps for the human that `computer`, which dialled this one, wasn't let in, and `why`.
fn turn_away(shared: &Shared, computer: &OtherComputer, why: Unnamed) {
    let shown = |text: &str| crate::views::row_text(text, COMPUTER_TEXT_MAX_BYTES);
    shared.lines.turn_away(TurnedAwayRow {
        id: computer.id.clone(),
        name: computer.name.as_deref().map(shown),
        host: shown(&computer.host),
        why: match why {
            Unnamed::Taken => TurnedAway::NameTaken,
            Unnamed::Nameless => TurnedAway::NoName,
        },
        at: super::written(jiff::Timestamp::now()),
    });
}

/// Why a computer that greeted isn't recorded.
enum Unrecorded {
    /// It dialled this one, and can't be told by a name.
    Unnamed(Unnamed),
    Refused(RemoteRefusal),
}

/// The computer whose place the one recorded took, if any did.
type Recorded = Result<Option<HostId>, Unrecorded>;

/// Records the computer that greeted, as the one the human connected as `link` where this end
/// dialled it. One that is refused isn't recorded, but where another was connected, or this one is
/// known by another way: then the link keeps which one it was, for the human to accept. Where it is
/// recorded, answers the one that link led to before, if it was another, with the messages given up
/// that waited for that one. This computer goes by `here`.
fn record(
    w: &StoreWriter<'_>,
    here: Option<ComputerName>,
    computer: &OtherComputer,
    link: Option<&ComputerName>,
) -> Result<(Recorded, Vec<MessageId>), AppendError> {
    let refused = |code, why| {
        let why = Unrecorded::Refused(refusal(code, why));
        Ok((Err(why), Vec::new()))
    };
    let computers = w.reads().computers_named(here)?;
    let Some(name) = link else {
        if let Err(why) = computers.called(computer) {
            return Ok((Err(Unrecorded::Unnamed(why)), Vec::new()));
        }
        w.computer_greeted(computer)?;
        return Ok((Ok(None), Vec::new()));
    };
    let Some(link) = computers.links.iter().find(|link| link.name.is(name)) else {
        let why = "the human connected no computer by that name";
        return refused("not_connected", why);
    };
    if link
        .computer
        .as_ref()
        .is_some_and(|before| *before != computer.id)
    {
        w.link_answered_by_another(name, computer)?;
        let why = "another Bazhen answers there than the one that was connected";
        return refused("another_computer", why);
    }
    if computers.is_known_elsewhere(link, &computer.id) {
        w.link_answered_by_another(name, computer)?;
        let why = "that Bazhen is known here by another way, and the human must accept it first";
        return refused("another_computer", why);
    }
    let left = computers.left_by(link, &computer.id).cloned();
    w.computer_greeted(computer)?;
    let gave_up = w.link_answered(name, &computer.id)?;
    Ok((Ok(left), gave_up))
}

impl<'a> Talk<'a> {
    /// Greets, and settles with the other end's greeting who it is and that this line stands.
    async fn greeted<E>(
        shared: &'a Shared,
        side: &Side,
        says: &'a Says,
        lines: &mut Pin<&mut impl Stream<Item = Result<String, E>>>,
    ) -> Result<Self, Ended> {
        let agents = shared
            .agents
            .clone()
            .ok_or_else(|| failed("this daemon runs no agents"))?;
        let (me, seen) = reading(shared, |reads| {
            Ok((reads.host_id()?, reads.latest_event_id()?))
        })
        .await?;
        let greeting = MailLine {
            greeting: Some(MailGreeting {
                daemon_id: me.clone(),
                name: shared.live.now().computer_name.clone(),
                host: shared.host.to_string(),
                version: shared.health.app_version.clone(),
            }),
            ..MailLine::new()
        };
        let dialled = side.link.is_none();
        if dialled {
            say(says, &greeting);
        }
        let first = tokio::time::timeout(GREETS_WITHIN, hear(lines))
            .await
            .map_err(|_| Ended::Silent)??;
        let Some(theirs) = first.greeting else {
            let why = refusal("no_greeting", "the first line is no greeting");
            return Err(Ended::Refused(why));
        };
        if !dialled {
            say(says, &greeting);
        }
        if theirs.daemon_id == me {
            let why = refusal("itself", "that is this same Bazhen");
            return Err(Ended::Refused(why));
        }
        let computer = theirs.daemon_id.clone();
        let link = side.link.clone();
        let greeted = OtherComputer {
            id: theirs.daemon_id,
            name: theirs.name,
            host: theirs.host,
        };
        let of = greeted.clone();
        let here = super::called(shared);
        let recorded = told::giving_up(shared, AwayRefused::Replaced, move |w| {
            record(w, here, &of, link.as_ref())
        });
        let left = recorded.await.map_err(failed)?.map_err(|why| match why {
            Unrecorded::Unnamed(why) => {
                turn_away(shared, &greeted, why);
                Ended::Refused(unnamed(why))
            }
            Unrecorded::Refused(why) => Ended::Refused(why),
        })?;
        if let Some(left) = left {
            shared.lines.end(&left, Over::Disconnected);
        }
        let place = shared
            .lines
            .stand(&me, &computer, side.link.is_some())
            .ok_or_else(|| {
                let why = "a line between the two stands already";
                Ended::Refused(refusal("connected_already", why))
            })?;
        if let Some(link) = &side.link {
            shared.lines.stood(link, &computer);
        }
        Ok(Self {
            shared,
            agents,
            says,
            place,
            dialled,
            nameless_logged: false,
            computer,
            said: HashSet::new(),
            seen,
            open: None,
        })
    }

    fn say(&self, what: impl FnOnce(&mut MailLine)) {
        let mut line = MailLine::new();
        what(&mut line);
        say(self.says, &line);
    }

    /// Asks after every message the other end has that may still move, as one that was read can go
    /// back to its queue; then says who is open here, and sends those it isn't known to have.
    async fn begin(&mut self) -> Result<(), Ended> {
        let computer = self.computer.clone();
        let moving = reading(self.shared, move |reads| reads.away_moving(&computer)).await?;
        for ask in moving.chunks(MAIL_ASK_MAX) {
            self.say(|line| line.ask = Some(ask.to_vec()));
        }
        self.look().await
    }

    /// Looks at the store: says as many of the oldest messages waiting as there is room for, then
    /// which of the other end's moved and who is open here, where either changed. In that order, and
    /// who is open only once no message is left to say: an agent that wrote its answer and closed
    /// since isn't told as gone before its answer.
    async fn look(&mut self) -> Result<(), Ended> {
        let (computer, since, room) = (
            self.computer.clone(),
            self.seen,
            WINDOW.saturating_sub(self.said.len()),
        );
        let look = reading(self.shared, move |reads| {
            Ok(Look {
                // Read first: what moves during the rest is found again the next time. The messages
                // are read last, so they hold what an agent wrote before it was found closed.
                newest: reads.latest_event_id()?,
                moved: reads
                    .away_moved_since(&computer, since)?
                    .into_iter()
                    .map(|(id, state)| (id, state.into()))
                    .collect(),
                open: reads.open_agents(MAIL_AGENTS_MAX)?,
                waiting: match room {
                    0 => Vec::new(),
                    // Those said wait too until they are answered, so this many hold any others.
                    _ => reads.away_waiting(&computer, WINDOW)?,
                },
            })
        })
        .await?;
        self.seen = look.newest;
        // As many as were read may not be all there are.
        let mut left = room == 0 || look.waiting.len() >= WINDOW;
        for message in look.waiting {
            if self.said.len() >= WINDOW {
                left = true;
                break;
            }
            if self.said.insert(message.id.clone()) {
                self.say(|line| line.message = Some(written(message)));
            }
        }
        for (id, is) in look.moved {
            self.say(|line| line.state = Some(AwayMoved { id, is }));
        }
        if !left && self.open.as_ref() != Some(&look.open) {
            self.say(|line| line.agents = Some(look.open.clone()));
            self.open = Some(look.open);
        }
        Ok(())
    }

    /// Does what `line` asks for.
    async fn answer(&mut self, line: MailLine) -> Result<(), Ended> {
        if let Some(agents) = line.agents {
            self.place.has(agents);
        }
        // Never by both, or each answer would be answered.
        if line.here.is_some() && self.dialled {
            self.say(|line| line.here = Some(true));
        }
        if let Some(message) = line.message {
            self.take(message).await?;
        }
        if let Some(took) = line.took {
            self.took(took).await?;
        }
        if let Some(AwayMoved { id, is }) = line.state {
            self.moved(id, is).await?;
        }
        if let Some(asked) = line.ask {
            self.tell(asked).await?;
        }
        Ok(())
    }

    /// Takes a message, once: the store is asked first whether it has it, and only then who it is
    /// for, as that agent may have closed since, or its name be another's. Answers where it stands
    /// now, or why it wasn't taken, which is kept too, so it stays that way.
    async fn take(&mut self, message: AwayMessage) -> Result<(), Ended> {
        let Some(id) = MessageId::parse(&message.id) else {
            // Once a line, however many it sends.
            if !self.nameless_logged {
                self.nameless_logged = true;
                let computer = &self.computer;
                tracing::warn!("bazhen: the computer {computer} sends messages whose id is none");
            }
            return Ok(());
        };
        let words = self.shared.mail.clone();
        let wording = tokio::task::spawn_blocking(move || words.now())
            .await
            .map_err(|err| failed(crate::joined::said(&err)))?;
        let took = {
            let (agents, id) = (Arc::clone(&self.agents), id.clone());
            let computer = self.computer.clone();
            let here = super::called(self.shared);
            self.shared
                .store
                .run(move |store| {
                    let mut fresh = Vec::new();
                    let took = store.write_durable(|w| {
                        // Read each time: the human may have connected another by its name since,
                        // and an answer to it would go there.
                        let computers = w.reads().computers_named(here)?;
                        let on = match computers.called_by_id(&computer) {
                            Ok(on) => on,
                            Err(why) => {
                                let mut known = computers.known.into_iter();
                                let whose = known.find(|other| other.id == computer);
                                return Ok(Err((why, whose)));
                            }
                        };
                        let from = Origin {
                            computer: &computer,
                            on: &on,
                        };
                        take(
                            w,
                            &agents,
                            &wording,
                            from,
                            (&id, message.held()),
                            &mut fresh,
                        )
                        .map(Ok)
                    })?;
                    // Committed: handed over here, so a line gone by now leaves none behind.
                    agents.hand(fresh);
                    Ok::<_, Sending>(took)
                })
                .await
                .map_err(|_| Ended::Stopping)?
                .map_err(failed)?
                .map_err(|(why, whose)| {
                    if let Some(whose) = whose {
                        turn_away(self.shared, &whose, why);
                    }
                    Ended::Refused(unnamed(why))
                })?
        };
        self.say(|line| {
            line.took = Some(match took {
                Taken::Mail { agent, state } => AwayTook {
                    id,
                    agent: Some(agent),
                    state: Some(state.into()),
                    refused: None,
                },
                Taken::Refused(code) => AwayTook {
                    id,
                    agent: None,
                    state: None,
                    refused: Some(refusal(&code, untaken(&code))),
                },
            });
        });
        Ok(())
    }

    /// The other end has a message, or won't take it, and then its sender is told in the same
    /// write, so it is told once.
    async fn took(&mut self, took: AwayTook) -> Result<(), Ended> {
        let AwayTook {
            id,
            agent,
            state,
            refused,
        } = took;
        let (computer, of) = (self.computer.clone(), id.clone());
        let agents = Arc::clone(&self.agents);
        self.shared
            .store
            .run(move |store| {
                let mut fresh = Vec::new();
                store.write(|w| {
                    let Some(why) = &refused else {
                        // Taken, whatever else it says.
                        let state = match state.map(state_of) {
                            None | Some(AwayState::Waiting) => AwayState::Arrived,
                            Some(state) => state,
                        };
                        w.away_moved(&computer, &of, state, agent.as_ref())?;
                        return Ok(());
                    };
                    let why = AwayRefused::of(&why.code);
                    if w.away_untaken(&computer, &of, why)? {
                        told::refused(w, &agents, &of, why, &mut fresh)?;
                    }
                    Ok::<_, Sending>(())
                })?;
                agents.hand(fresh);
                Ok::<_, Sending>(())
            })
            .await
            .map_err(|_| Ended::Stopping)?
            .map_err(failed)?;
        self.said.remove(&id);
        Ok(())
    }

    /// A message the other end has moved there. One it doesn't know waits here again: its store
    /// lost it.
    async fn moved(&self, id: MessageId, is: AwayStands) -> Result<(), Ended> {
        let computer = self.computer.clone();
        self.shared
            .store
            .run(move |store| store.write(|w| w.away_moved(&computer, &id, state_of(is), None)))
            .await
            .map_err(|_| Ended::Stopping)?
            .map_err(failed)?;
        Ok(())
    }

    /// Says where each message asked after stands.
    async fn tell(&self, asked: Vec<MessageId>) -> Result<(), Ended> {
        let computer = self.computer.clone();
        let stand = reading(self.shared, move |reads| {
            asked
                .into_iter()
                .map(|id| {
                    let is = match reads.away_taken(&computer, &id)? {
                        Some(Taken::Mail { state, .. }) => state.into(),
                        Some(Taken::Refused(_)) => AwayStands::Gone,
                        None => AwayStands::Unknown,
                    };
                    Ok(AwayMoved { id, is })
                })
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await?;
        for moved in stand {
            self.say(|line| line.state = Some(moved));
        }
        Ok(())
    }
}

/// What `read` reads on a connection of its own, off this thread.
async fn reading<T: Send + 'static>(
    shared: &Shared,
    read: impl FnOnce(bazhen_store::Reads<'_>) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, Ended> {
    let store = shared.store.clone();
    tokio::task::spawn_blocking(move || read(store.reader()?.reads()))
        .await
        .map_err(|err| failed(crate::joined::said(&err)))?
        .map_err(failed)
}

fn state_of(stands: AwayStands) -> AwayState {
    match stands {
        AwayStands::Arrived => AwayState::Arrived,
        AwayStands::Read => AwayState::Read,
        AwayStands::Delivered => AwayState::Delivered,
        AwayStands::Gone => AwayState::Gone,
        AwayStands::Unknown => AwayState::Waiting,
    }
}

fn written(message: HeldMessage) -> AwayMessage {
    let HeldMessage {
        id,
        from,
        to,
        text,
        heard,
    } = message;
    AwayMessage {
        id: id.to_string(),
        from: AwayFrom {
            id: from.id.to_string(),
            name: from.name.map(String::from),
        },
        to: to.into(),
        text,
        heard: heard.map(|heard| heard.to_string()),
    }
}

/// The computer a message is from.
#[derive(Clone, Copy)]
struct Origin<'a> {
    computer: &'a HostId,
    on: &'a ComputerName,
}

/// What the message `id` of another computer becomes here: what it became before, where it was
/// taken; else mail of the agent it is for, `message` worded as from an agent there; else a refusal.
fn take(
    w: &StoreWriter<'_>,
    agents: &Agents,
    wording: &MailWording,
    from: Origin<'_>,
    (id, message): (&MessageId, Option<HeldMessage>),
    fresh: &mut Vec<Queued>,
) -> Result<Taken, Sending> {
    let Origin { computer, on } = from;
    if let Some(taken) = w.reads().away_taken(computer, id)? {
        return Ok(taken);
    }
    let refused = |code: &str| {
        w.away_refused(computer, id, code)?;
        Ok(Taken::Refused(code.to_owned()))
    };
    let Some(message) = message else {
        return refused("bad_message");
    };
    let to = w.reads().resolve_agent(message.to.as_str())?;
    let Some(to) = to.and_then(|to| bazhen_protocol::ids::AgentId::parse(&to)) else {
        return refused("no_agent");
    };
    let text = wording.word(&PeerMail {
        from: &message.from.id,
        name: message.from.name.as_ref().map_or("", AgentName::as_str),
        place: PeerPlace::Away { on },
        body: &message.text,
    });
    let mail = NewMail {
        body: &text,
        sender: MessageSender::Away {
            computer: computer.clone(),
            on: on.clone(),
            agent_id: message.from.id.clone(),
            name: message.from.name.clone(),
        },
        words: Some(&message.text),
        answers: None,
    };
    let queued = match queue_written(w, agents.harnesses(), &to, mail, fresh) {
        Ok(queued) => queued,
        Err(Sending::Gone { .. }) => return refused("agent_gone"),
        Err(Sending::NoAgent(_) | Sending::Remote(_)) => return refused("no_mail"),
        Err(err) => return Err(err),
    };
    w.away_took(computer, id, &queued.message_id, message.heard.as_ref())?;
    w.reads()
        .away_taken(computer, id)?
        .ok_or_else(|| Sending::Internal(format!("{id} was taken and isn't there")))
}

/// Why a message isn't taken, by its code, as the end that didn't take it words it.
fn untaken(code: &str) -> &'static str {
    match code {
        "bad_message" => "it breaks a rule of messages",
        "no_agent" => "no open agent goes by that",
        "agent_gone" => "that agent is closed",
        "no_mail" => "that agent takes no messages",
        _ => "it wasn't taken",
    }
}
