//! The approvals and questions a harness asks, while they are open: which tool call each is about,
//! the hook each approval holds, and the claim that ends one.
//!
//! Every path that ends an item claims its entry and closes the item in one job on the store's
//! writer: an answer, its client going, a fact that settles it, and the agent closing. The writer
//! runs one job at a time, so one path wins, and closes the item; the others find nothing to
//! claim. Dropping a claimed hook's sender answers its hook quiet, so the harness goes on as it
//! would alone. The hold's deadline ends only the hold, in a job on the writer too: the item stays
//! open, answered only in the TUI, as a question is, until a fact settles it.
//!
//! An item a harness's server asked holds that request, answered on the connection it came on
//! while that connection is open. The server asks its pending requests again on each new
//! connection, so each such item is marked when it's asked, and one not asked again on the next
//! connection is stale: its request went with the server that held it.
//!
//! A request the approver is asked about is held here before its item is open: what ends it then
//! closes nothing, as the store has no item by its id.
//!
//! The registry's lock is never held across an `.await`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use bazhen_harness::{ServerId, ToolKey};
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{AskedQuestion, HookReply};
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_store::Store;
use jiff::Timestamp;
use tokio::sync::oneshot;
use tokio_util::sync::{CancellationToken, DropGuard};

use crate::channel::rpc::{RequestId, Rpc};
use crate::deny_after::Clock;
use crate::terminals::Process;
use crate::writer::Writer;

/// The most tool calls an agent's started list keeps, the oldest going first: a call is only
/// matched to a request that comes while it runs.
const TOOLS_KEPT: usize = 64;

/// Who a held item's answer goes to.
#[derive(Debug)]
pub(crate) enum Responder {
    /// The hook that asked, held until it is answered; the reply is built before the claim. Where
    /// only the TUI answers it, it `answers` nothing here and is held as long as it is open.
    Hook {
        to: oneshot::Sender<HookReply>,
        answers: bool,
    },
    /// A request of the harness's server, answered on the connection it came on.
    Server(ServerHold),
}

impl Responder {
    /// Whether an answer can reach it now: a server's request only while its connection is open.
    fn reachable(&self) -> bool {
        match self {
            Self::Hook { answers, .. } => *answers,
            Self::Server(hold) => hold.on.open(),
        }
    }
}

/// What the item a report opens holds for the human's answer, its responder made in the job on the
/// writer that opens it, so no reader sees the item open with nothing to answer it.
pub(crate) enum Hold {
    Server(ServerHold),
    /// The report's hook, held until `wait` passes, the answer comes, or it goes.
    Hook {
        wait: Option<Duration>,
        store: Writer,
        stop: CancellationToken,
        /// The process its agent's terminal runs, where the host shows it.
        process: Option<Box<dyn Process>>,
        /// Whether it takes an answer from the inbox.
        answers: bool,
    },
}

impl Hold {
    /// The same for a request the inbox answers, `here`, or only the TUI: then a hook's alone, as a
    /// server keeps its own.
    pub(crate) fn answered(self, here: bool) -> Option<Self> {
        match self {
            held if here => Some(held),
            Self::Server(_) => None,
            Self::Hook {
                wait,
                store,
                stop,
                process,
                ..
            } => Some(Self::Hook {
                wait,
                store,
                stop,
                process,
                answers: false,
            }),
        }
    }
}

/// A server's request, by the connection it came on and its id there.
#[derive(Debug)]
pub(crate) struct ServerHold {
    pub(crate) on: Rpc,
    pub(crate) id: RequestId,
    pub(crate) method: String,
}

/// What an open item's server asked, for what is said to it before the item is claimed.
#[derive(Debug)]
pub(crate) struct Asked {
    pub(crate) server: ServerId,
    pub(crate) key: ToolKey,
    pub(crate) method: String,
    pub(crate) on: Rpc,
}

/// Whether an answer to an item may begin.
pub(crate) enum Begun {
    /// It may, and no other does until this is dropped.
    Ours(Answering),
    /// One under the same key is under way, and this ends with it.
    Underway(CancellationToken),
    /// One under another key is.
    Another,
}

/// An answer to an item under way, from before anything is said to the agent until it is recorded
/// or refused. Apart from what the item holds, which a server asking again replaces.
pub(crate) struct Answering {
    approvals: Arc<Approvals>,
    id: AttentionId,
    done: CancellationToken,
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.approvals.answering().remove(&self.id);
        self.done.cancel();
    }
}

/// What an item a harness's server asked keeps of that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Served {
    pub(crate) server: ServerId,
    /// Asked since the server's last connection ended, so held by the one it's on now.
    pub(crate) asked_since: bool,
}

/// An open item, by what it is about.
#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) agent: AgentId,
    pub(crate) key: ToolKey,
    /// The session whose hook asked it, whose turn or next prompt settles it, unless it outlives
    /// those.
    pub(crate) session: Option<String>,
    pub(crate) use_id: Option<String>,
    /// The questions the human is asked, none for an approval.
    pub(crate) asks: Option<Vec<AskedQuestion>>,
    /// The held request it answers; none for a question only the TUI takes, or an approval whose
    /// hold ran out.
    pub(crate) responder: Option<Responder>,
    /// The server that asked it, none for a hook's.
    pub(crate) served: Option<Served>,
    /// Its time until the answer is no; none for one that waits until it is answered.
    pub(crate) clock: Option<Clock>,
    /// While the approver is asked and no item is open yet: what ends its run as this goes.
    pub(crate) asking: Option<DropGuard>,
}

impl Entry {
    /// Whether it still waits as its agent takes another prompt or starts a new session: a
    /// subagent's, while its hook is held. Claude Code keeps a background subagent waiting through
    /// both. It may not say that one was stopped, but it ends the hook then, which ends the item.
    /// With no hook held nothing would tell of that, so such an item goes with the prompt.
    pub(crate) fn outlives_its_turn(&self) -> bool {
        !self.key.main_agent() && matches!(self.responder, Some(Responder::Hook { .. }))
    }
}

#[derive(Debug, Default)]
struct Registry {
    open: HashMap<AttentionId, Entry>,
    /// Each agent's tool calls started and not yet settled, oldest first.
    tools: HashMap<AgentId, VecDeque<(ToolKey, String)>>,
}

/// The open items and the tool calls they are matched to.
#[derive(Debug, Default)]
pub(crate) struct Approvals {
    registry: StdMutex<Registry>,
    /// The answer under way to each item, by the key it was sent under, and what ends with it.
    answering: StdMutex<HashMap<AttentionId, (String, CancellationToken)>>,
    /// Nudged as an item opens, is held or let go, or goes: what the human can do about it
    /// changes with no event of its own.
    pub(crate) nudge: crate::views::Nudge,
}

impl Approvals {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answering(&self) -> MutexGuard<'_, HashMap<AttentionId, (String, CancellationToken)>> {
        self.answering
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins the answer sent under `key` to the item `id`, unless one is under way.
    pub(crate) fn begin(self: &Arc<Self>, id: &AttentionId, key: &str) -> Begun {
        let mut answering = self.answering();
        if let Some((under, done)) = answering.get(id) {
            return if under == key {
                Begun::Underway(done.clone())
            } else {
                Begun::Another
            };
        }
        let done = CancellationToken::new();
        answering.insert(id.clone(), (key.to_owned(), done.clone()));
        Begun::Ours(Answering {
            approvals: Arc::clone(self),
            id: id.clone(),
            done,
        })
    }

    /// `agent`'s tool call `use_id` started, keyed as a request about it will be.
    pub(crate) fn started(&self, agent: &AgentId, key: ToolKey, use_id: String) {
        let mut registry = self.registry();
        let tools = registry.tools.entry(agent.clone()).or_default();
        if tools.len() == TOOLS_KEPT {
            tools.pop_front();
        }
        tools.push_back((key, use_id));
    }

    /// `agent`'s tool call `use_id` ended: it leaves the started list, and the open items about it
    /// are answered.
    pub(crate) fn tool_settled(&self, agent: &AgentId, use_id: &str) -> Vec<AttentionId> {
        let mut registry = self.registry();
        if let Some(tools) = registry.tools.get_mut(agent) {
            tools.retain(|(_, started)| started != use_id);
        }
        registry
            .open
            .iter()
            .filter(|(_, entry)| &entry.agent == agent && entry.use_id.as_deref() == Some(use_id))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The earliest call `agent` started under `key` that no request has taken, which a request
    /// under that key is about; it leaves the list.
    pub(crate) fn take_use_id(&self, agent: &AgentId, key: &ToolKey) -> Option<String> {
        let mut registry = self.registry();
        let tools = registry.tools.get_mut(agent)?;
        let at = tools.iter().position(|(started, _)| started == key)?;
        tools.remove(at).map(|(_, use_id)| use_id)
    }

    /// Forgets the calls `agent` started, as a turn's end or a new session does.
    pub(crate) fn forget_tools(&self, agent: &AgentId) {
        self.registry().tools.remove(agent);
    }

    /// Forgets the calls `agent` started in turns other than `prompt`'s, as that prompt does.
    pub(crate) fn forget_tools_before(&self, agent: &AgentId, prompt: Option<&str>) {
        if let Some(tools) = self.registry().tools.get_mut(agent) {
            tools.retain(|(key, _)| of_turn(key, prompt));
        }
    }

    /// Whether a request `agent` asked in the turn of `prompt` is open.
    pub(crate) fn asks_in_turn(&self, agent: &AgentId, prompt: Option<&str>) -> bool {
        self.registry()
            .open
            .values()
            .any(|entry| &entry.agent == agent && of_turn(&entry.key, prompt))
    }

    pub(crate) fn opened(&self, id: AttentionId, entry: Entry) {
        self.registry().open.insert(id, entry);
        self.nudge.nudge();
    }

    /// The item `id`, which the approver was asked about, opened for the human, who has `clock`.
    pub(crate) fn asks_the_human(&self, id: &AttentionId, clock: Option<Clock>) {
        if let Some(entry) = self.registry().open.get_mut(id) {
            entry.clock = clock;
            entry.asking = None;
        }
        self.nudge.nudge();
    }

    /// Holds `responder` for the open item `id`; false when it isn't open.
    #[cfg(test)]
    pub(crate) fn hold(&self, id: &AttentionId, responder: Responder) -> bool {
        match self.registry().open.get_mut(id) {
            Some(entry) => {
                entry.responder = Some(responder);
                self.nudge.nudge();
                true
            }
            None => false,
        }
    }

    /// Whether the item `id` is open with a request held for its answer that an answer can reach:
    /// a hook's, or a server's on a connection still open.
    pub(crate) fn held(&self, id: &AttentionId) -> bool {
        self.registry()
            .open
            .get(id)
            .and_then(|entry| entry.responder.as_ref())
            .is_some_and(Responder::reachable)
    }

    /// The questions of the item `id` and the key they were asked under, while an answer can reach
    /// what asked them.
    pub(crate) fn questions(&self, id: &AttentionId) -> Option<(ToolKey, Vec<AskedQuestion>)> {
        let registry = self.registry();
        let entry = registry.open.get(id)?;
        let reachable = entry.responder.as_ref().is_some_and(Responder::reachable);
        let asks = entry.asks.as_ref().filter(|_| reachable)?;
        Some((entry.key.clone(), asks.clone()))
    }

    /// When the answer to the open item `id` becomes no, where it is `now`; none while a no can't
    /// reach what asked.
    pub(crate) fn refuses_at(&self, id: &AttentionId, now: Timestamp) -> Option<Timestamp> {
        let registry = self.registry();
        let entry = registry.open.get(id)?;
        let reachable = entry.responder.as_ref().is_some_and(Responder::reachable);
        entry.clock.as_ref().filter(|_| reachable)?.runs_out(now)
    }

    /// Whether `agent`'s own session waits on the inbox's answer to a hook. A subagent's request
    /// doesn't count: its agent may be idle beside it, and can take mail.
    pub(crate) fn hook_held(&self, agent: &AgentId) -> bool {
        self.registry().open.values().any(|entry| {
            &entry.agent == agent
                && entry.key.main_agent()
                && matches!(entry.responder, Some(Responder::Hook { answers: true, .. }))
        })
    }

    /// Whether the item `id` is open holding a server's request, on a connection open or not.
    pub(crate) fn held_by_server(&self, id: &AttentionId) -> bool {
        let registry = self.registry();
        let entry = registry.open.get(id);
        matches!(
            entry.and_then(|e| e.responder.as_ref()),
            Some(Responder::Server(_))
        )
    }

    /// What the open item `id`'s server asked, and the connection it waits on.
    pub(crate) fn asked(&self, id: &AttentionId) -> Option<Asked> {
        let registry = self.registry();
        let entry = registry.open.get(id)?;
        let Some(Responder::Server(hold)) = &entry.responder else {
            return None;
        };
        Some(Asked {
            server: entry.served.as_ref()?.server.clone(),
            key: entry.key.clone(),
            method: hold.method.clone(),
            on: hold.on.clone(),
        })
    }

    /// The open item `server` asked under `key`, marked asked again and holding what
    /// `hold`, taken, makes, in place of what it held, which the server may no longer wait on; and
    /// the hook's holding where `hold` is one. None when there is none, and the request is new.
    pub(crate) fn asked_again(
        self: &Arc<Self>,
        server: &ServerId,
        key: &ToolKey,
        hold: &mut Option<Hold>,
    ) -> Option<(AttentionId, Option<Holding>)> {
        let mut registry = self.registry();
        let (id, entry) = registry
            .open
            .iter_mut()
            .find(|(_, entry)| served_by(entry, server) && &entry.key == key)?;
        entry.served = Some(Served {
            server: server.clone(),
            asked_since: true,
        });
        let (responder, holding) = hold.take().map(|hold| self.holder(id, hold)).unzip();
        entry.responder = responder;
        self.nudge.nudge();
        Some((id.clone(), holding.flatten()))
    }

    /// Drops the requests held for the open items `server` asked under `key`, which it
    /// has asked again where no one agent is found to hold the new one for: the one held may be
    /// one the server no longer waits on.
    pub(crate) fn unhold(&self, server: &ServerId, key: &ToolKey) {
        for entry in self.registry().open.values_mut() {
            if served_by(entry, server) && &entry.key == key {
                entry.responder = None;
            }
        }
        self.nudge.nudge();
    }

    /// Drops what the open item `id` holds for its answer; whether it is open.
    fn unhold_item(&self, id: &AttentionId) -> bool {
        let unheld = self
            .registry()
            .open
            .get_mut(id)
            .map(|entry| entry.responder = None)
            .is_some();
        self.nudge.nudge();
        unheld
    }

    /// The open items `server` asked under `key`, whichever agent each is of.
    pub(crate) fn served_matching(&self, server: &ServerId, key: &ToolKey) -> Vec<AttentionId> {
        self.registry()
            .open
            .iter()
            .filter(|(_, entry)| served_by(entry, server) && &entry.key == key)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Marks each open item `server` asked as not asked since its connection ended.
    pub(crate) fn disconnected(&self, server: &ServerId) {
        for entry in self.registry().open.values_mut() {
            if let Some(served) = entry.served.as_mut().filter(|s| s.server == *server) {
                served.asked_since = false;
            }
        }
        // Its requests are no longer reachable: what they held can't be answered from the inbox.
        self.nudge.nudge();
    }

    /// The open items `server` asked and hasn't asked again since its last connection ended: what
    /// held their requests is gone.
    pub(crate) fn not_asked_again(&self, server: &ServerId) -> Vec<AttentionId> {
        self.registry()
            .open
            .iter()
            .filter(|(_, entry)| {
                let by = entry.served.as_ref();
                by.is_some_and(|by| by.server == *server && !by.asked_since)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The agent the open item `id` belongs to.
    pub(crate) fn agent_of(&self, id: &AttentionId) -> Option<AgentId> {
        self.registry()
            .open
            .get(id)
            .map(|entry| entry.agent.clone())
    }

    /// Takes the item `id`'s entry, which only one path ending it can.
    pub(crate) fn claim(&self, id: &AttentionId) -> Option<Entry> {
        let claimed = self.registry().open.remove(id);
        self.nudge.nudge();
        claimed
    }

    /// Puts back an entry claimed for a close that didn't commit.
    pub(crate) fn put_back(&self, id: AttentionId, entry: Entry) {
        self.registry().open.insert(id, entry);
        self.nudge.nudge();
    }

    /// The open items of `agent` that `settles` picks.
    pub(crate) fn matching(
        &self,
        agent: &AgentId,
        settles: impl Fn(&Entry) -> bool,
    ) -> Vec<AttentionId> {
        self.registry()
            .open
            .iter()
            .filter(|(_, entry)| &entry.agent == agent && settles(entry))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Claims each of `ids` still open and closes it for `reason`, in one job on the writer.
    ///
    /// # Errors
    ///
    /// The store's, once the claimed entries are put back without what they held, whose
    /// requests the harness then decides alone.
    pub(crate) async fn settle(
        self: &Arc<Self>,
        store: &Writer,
        ids: Vec<AttentionId>,
        reason: AttentionClosedReason,
    ) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }
        let approvals = Arc::clone(self);
        store
            .run(move |store| {
                let claimed = ids
                    .into_iter()
                    .filter_map(|id| approvals.claim(&id).map(|entry| (id, entry)))
                    .collect();
                approvals.close(store, claimed, |_| reason)
            })
            .await
            .map_err(|err| err.to_string())?
    }

    /// Closes the `claimed` items, each for the reason `reason_of` gives, in one transaction. A
    /// close that doesn't commit puts each entry back without its responder, whose request the
    /// harness then decides alone: the item waits for a later settle, or the next boot.
    fn close(
        &self,
        store: &mut Store,
        claimed: Vec<(AttentionId, Entry)>,
        reason_of: impl Fn(&Entry) -> AttentionClosedReason,
    ) -> Result<(), String> {
        if claimed.is_empty() {
            return Ok(());
        }
        let reasons: Vec<_> = claimed
            .iter()
            .map(|(id, entry)| (id.clone(), reason_of(entry)))
            .collect();
        let closed = store.write(|w| {
            for (id, reason) in &reasons {
                w.settle_attention(id, *reason, "system")?;
            }
            Ok::<_, bazhen_store::AppendError>(())
        });
        if let Err(err) = closed {
            for (id, mut entry) in claimed {
                entry.responder = None;
                self.put_back(id, entry);
            }
            return Err(err.to_string());
        }
        Ok(())
    }

    /// The responder `hold` makes for the item `id`, and a hook's holding, which ends the item
    /// once it is dropped unanswered.
    pub(crate) fn holder(
        self: &Arc<Self>,
        id: &AttentionId,
        hold: Hold,
    ) -> (Responder, Option<Holding>) {
        match hold {
            Hold::Server(request) => (Responder::Server(request), None),
            Hold::Hook {
                wait,
                store,
                stop,
                process,
                answers,
            } => {
                let (to, answered) = oneshot::channel();
                let holding = Holding {
                    answered,
                    wait,
                    guard: Guard {
                        approvals: Arc::clone(self),
                        id: Some(id.clone()),
                        store,
                        stop,
                        process,
                    },
                };
                (Responder::Hook { to, answers }, Some(holding))
            }
        }
    }
}

/// Whether the call under `key` was made in the turn of `prompt`. One of the two without a prompt's
/// id says nothing of that, so it isn't.
pub(crate) fn of_turn(key: &ToolKey, prompt: Option<&str>) -> bool {
    prompt.is_some() && key.prompt_id.as_deref() == prompt
}

fn served_by(entry: &Entry, server: &ServerId) -> bool {
    let by = entry.served.as_ref();
    by.is_some_and(|by| by.server == *server)
}

/// An approval's hook, held for the human's answer.
#[derive(Debug)]
pub(crate) struct Holding {
    answered: oneshot::Receiver<HookReply>,
    wait: Option<Duration>,
    guard: Guard,
}

impl Holding {
    /// The human's answer for the hook, or none once the item ends some other way.
    pub(crate) async fn answered(mut self) -> Option<HookReply> {
        let reply = match self.wait {
            None => (&mut self.answered).await.ok(),
            Some(wait) => match tokio::time::timeout(wait, &mut self.answered).await {
                Ok(answered) => answered.ok(),
                Err(_) if self.guard.left_to_the_tui().await => None,
                // An answer claimed it first, and its send comes in the job that claimed it.
                Err(_) => (&mut self.answered).await.ok(),
            },
        };
        self.guard.id = None;
        reply
    }
}

/// Ends the held item when its hook goes unanswered: its client went, as when the human answered
/// in the TUI or the agent's process ended. Which of the two is asked of the process as the hook
/// goes, so it doesn't hang on how soon the store hears of an exit.
#[derive(Debug)]
struct Guard {
    approvals: Arc<Approvals>,
    /// The item, until the hold ends on its own.
    id: Option<AttentionId>,
    store: Writer,
    stop: CancellationToken,
    process: Option<Box<dyn Process>>,
}

/// Why an item ends whose hook went, by its agent's state in the store, none for an agent it
/// doesn't have, and by whether the agent's process had `ended` as the hook went, none where that
/// isn't known.
fn why_it_went<E>(state: Result<Option<&str>, E>, ended: Option<bool>) -> AttentionClosedReason {
    match (state, ended) {
        (Ok(None | Some("closing" | "closed")), _) => AttentionClosedReason::AgentClosed,
        (_, Some(true)) | (Ok(Some("exited" | "lost")), None) => AttentionClosedReason::Stale,
        (_, Some(false) | None) => AttentionClosedReason::AnsweredInTui,
    }
}

impl Guard {
    /// Drops what the item holds for the inbox's answer, leaving it open to the TUI's, in one job;
    /// whether it was still there.
    async fn left_to_the_tui(&mut self) -> bool {
        let Some(id) = self.id.take() else {
            return false;
        };
        let approvals = Arc::clone(&self.approvals);
        let left = self.store.run(move |_| approvals.unhold_item(&id)).await;
        // A store that closed has nothing to answer: the daemon is stopping.
        !matches!(left, Ok(false))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else {
            return;
        };
        // A stopping daemon leaves the item to the next boot, which closes it stale.
        if self.stop.is_cancelled() {
            return;
        }
        // Read now: by the time the writer gets to the job, an agent whose human answered may have
        // ended too.
        let ended = self.process.as_ref().and_then(|process| process.ended());
        let approvals = Arc::clone(&self.approvals);
        let queued = self.store.queue(move |store| {
            let Some(entry) = approvals.claim(&id) else {
                return;
            };
            let binding = store.reads().agent_binding(entry.agent.as_str());
            let state = binding.map(|found| found.map(|binding| binding.state));
            let reason = why_it_went(state.as_ref().map(Option::as_deref), ended);
            let closed = approvals.close(store, vec![(id, entry)], |_| reason);
            if let Err(err) = closed {
                tracing::warn!("bazhen: an approval whose hook went stays open: {err}");
            }
        });
        if queued.is_err() {
            tracing::warn!("bazhen: an approval whose hook went stays open: the store has closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::task::{Context, Waker};

    use bazhen_harness::{HarnessId, ServerId, ToolKey};
    use bazhen_protocol::ids::{AgentId, AttentionId};

    use super::{Approvals, Entry, Served};

    /// Whether `approvals` nudged the views since this last asked.
    fn nudged(approvals: &Approvals) -> bool {
        let mut nudged = pin!(approvals.nudge.nudged());
        nudged
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_ready()
    }

    fn entry(key: &ToolKey) -> Entry {
        Entry {
            agent: AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap(),
            key: key.clone(),
            session: None,
            use_id: None,
            asks: None,
            responder: None,
            served: Some(Served {
                server: ServerId::own(HarnessId::Codex),
                asked_since: true,
            }),
            clock: None,
            asking: None,
        }
    }

    #[test]
    fn nudges_the_views_as_an_item_opens_is_let_go_and_goes() {
        let approvals = Approvals::default();
        let id = AttentionId::parse("attn_0190a1b2c3d47abc8def0123456789ab").unwrap();
        let key = ToolKey {
            key: "call".to_owned(),
            caller: None,
            prompt_id: None,
        };
        let unasked = nudged(&approvals);
        approvals.opened(id.clone(), entry(&key));
        let opened = nudged(&approvals);
        let once = nudged(&approvals);
        approvals.unhold(&ServerId::own(HarnessId::Codex), &key);
        let unheld = nudged(&approvals);
        approvals.disconnected(&ServerId::own(HarnessId::Codex));
        let disconnected = nudged(&approvals);
        let claimed = approvals.claim(&id);
        let claim = nudged(&approvals);
        if let Some(entry) = claimed {
            approvals.put_back(id.clone(), entry);
        }
        let put_back = nudged(&approvals);
        approvals.unhold_item(&id);
        let unheld_item = nudged(&approvals);
        assert_eq!(
            [
                unasked,
                opened,
                once,
                unheld,
                disconnected,
                claim,
                put_back,
                unheld_item
            ],
            [false, true, false, true, true, true, true, true]
        );
    }
}
