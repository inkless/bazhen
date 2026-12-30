//! What a harness's own server tells of the agents it serves, applied as their hooks' facts are:
//! each in its agent's turn, through the same appliers. What it tells of the account goes to every
//! agent it serves, and a message it says a turn took is confirmed by the message, not the session.

use std::collections::HashMap;
use std::sync::Arc;

use bazhen_harness::{HarnessId, Key, Keyed, Observed, Origin, ServerId, SessionKey, SessionRef};
use bazhen_protocol::agents::UsageLimit;
use bazhen_protocol::ids::{AgentId, MessageId};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::mail_events::AttentionClosedReason;
use bazhen_store::{MailChange, Store};

use super::{Hold, Hooks, Passes, Source, limits, settled_for, write};
use crate::agents_shared::AgentsShared;
use crate::writer::Writer;

/// What a server's report passes: none of a hook's gates, which tell an agent's own session from
/// another that ran its hook. A server names the session it speaks of.
const SERVED: Passes = Passes {
    in_session: false,
    owner: false,
};

/// The one agent `server` serves on `session`, none where there is none or two.
///
/// # Errors
///
/// The store's.
pub(crate) async fn served_on(
    shared: &AgentsShared,
    server: &ServerId,
    session: &SessionKey,
) -> Result<Option<AgentId>, String> {
    let (server, session) = (server.clone(), session.0.clone());
    let id = shared
        .store
        .run(move |store| alone_on(store.reads(), &server, &session))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(id.as_deref().and_then(AgentId::parse))
}

/// The same, by id, as `reads` sees it.
fn alone_on(
    reads: bazhen_store::Reads<'_>,
    server: &ServerId,
    session: &str,
) -> rusqlite::Result<Option<String>> {
    let ids = reads.served_there(server, session)?;
    Ok(<[String; 1]>::try_from(ids).ok().map(|[id]| id))
}

/// The agent `server` serves on `session`, as [`served_on`] finds it, and the session
/// that agent is bound to, which may be another, in one job on the writer.
///
/// # Errors
///
/// The store's.
pub(crate) async fn served_with_session(
    shared: &AgentsShared,
    server: &ServerId,
    session: &SessionKey,
) -> Result<(Option<AgentId>, Option<SessionRef>), String> {
    let (server, session) = (server.clone(), session.0.clone());
    let (id, binding) = shared
        .store
        .run(move |store| {
            let reads = store.reads();
            let Some(id) = alone_on(reads, &server, &session)? else {
                return Ok((None, None));
            };
            let binding = reads.agent_binding(&id)?;
            Ok((Some(id), binding))
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err: rusqlite::Error| err.to_string())?;
    let bound = binding.and_then(|b| b.session).map(|session| SessionRef {
        kind: session.kind,
        id: session.id,
    });
    Ok((id.as_deref().and_then(AgentId::parse), bound))
}

/// What [`served_on`] finds for each of `sessions`, in one job on the writer: each session's own
/// answer, so the store's failing to read one leaves the others' as they are.
///
/// # Errors
///
/// The store's, when the job itself can't run.
pub(crate) async fn served_on_each(
    shared: &AgentsShared,
    server: &ServerId,
    sessions: Vec<SessionKey>,
) -> Result<HashMap<SessionKey, Result<Option<AgentId>, String>>, String> {
    if sessions.is_empty() {
        return Ok(HashMap::new());
    }
    let server = server.clone();
    shared
        .store
        .run(move |store| {
            let reads = store.reads();
            sessions
                .into_iter()
                .map(|session| {
                    let agent = alone_on(reads, &server, &session.0)
                        .map(|id| id.as_deref().and_then(AgentId::parse))
                        .map_err(|err| err.to_string());
                    (session, agent)
                })
                .collect()
        })
        .await
        .map_err(|err| err.to_string())
}

impl Hooks {
    /// Applies what one report from `server` says, in order: each fact of a session to
    /// the agent served on it, and none to no agent's; the account's limits to every agent it
    /// serves; and a message a turn took, by the message. `routed` is the session the report was
    /// routed to and the agent found served on it, which its facts of that session go to, so that
    /// one report is never split between two agents by a binding moved meanwhile. A request the
    /// server settled closes the item it asked, by the request, whichever agent the item is of.
    /// The item a request in the report opens, or asks again, holds `held`, the request, from the
    /// job that opens it.
    ///
    /// # Errors
    ///
    /// The store's, or an applier's; the facts before it are applied.
    pub(crate) async fn channel(
        &self,
        shared: &AgentsShared,
        server: &ServerId,
        observed: Vec<Keyed>,
        routed: Option<(&SessionKey, Option<&AgentId>)>,
        mut held: Option<Hold>,
    ) -> Result<(), String> {
        let origin = Origin {
            session: None,
            transcript: None,
            subagent: None,
        };
        // The agents served on the sessions the facts name, found together before any is applied.
        // None of what the facts apply here moves an agent on or off a session: the activity,
        // usage, compaction, turn, mail and attention events they append leave `state` and
        // `external_ref` as they are, and only a hook's own start of a session, which this
        // report is not, binds one. A fact's lookup that failed fails there, after the facts
        // before it are applied.
        let mut named: Vec<SessionKey> = Vec::new();
        for keyed in &observed {
            if let (Key::Session(session), fact) = (&keyed.key, &keyed.fact)
                && !matches!(
                    fact,
                    Observed::MailTaken { .. } | Observed::ApprovalSettled { .. }
                )
                && !matches!(routed, Some((on, _)) if on == session)
                && !named.contains(session)
            {
                named.push(session.clone());
            }
        }
        let harness = server.harness;
        let on_each = served_on_each(shared, server, named).await?;
        for keyed in observed {
            let agent = match (&keyed.key, &keyed.fact) {
                (Key::Account, Observed::AccountLimits(update)) => {
                    self.account(shared, server, update.clone()).await?;
                    continue;
                }
                // Tools that failed are told in the log as that comes in.
                (Key::Account, _) | (_, Observed::ToolsFailed { .. }) => continue,
                (Key::Session(session), Observed::MailTaken { message_id }) => {
                    taken(&shared.store, harness, session, message_id).await?;
                    continue;
                }
                // By the request: its thread may have no agent on it now, or another.
                (Key::Session(_), Observed::ApprovalSettled { key, how }) => {
                    let ids = self.approvals.served_matching(server, key);
                    let reason = settled_for(*how);
                    self.approvals.settle(&shared.store, ids, reason).await?;
                    continue;
                }
                (Key::Session(session), _) => match routed {
                    Some((on, agent)) if on == session => agent.cloned(),
                    _ => on_each.get(session).cloned().transpose()?.flatten(),
                },
                (Key::Agent(agent), _) => Some(agent.clone()),
            };
            let Some(agent) = agent else {
                // Asked again where it can't be routed: what was held for it may not be answered.
                if let Observed::ApprovalAsked { key, .. } | Observed::QuestionAsked { key, .. } =
                    &keyed.fact
                {
                    self.approvals.unhold(server, key);
                }
                continue;
            };
            if let (Key::Session(session), Observed::Spent(spent)) = (&keyed.key, &keyed.fact) {
                let (session, spent, now) =
                    (session.0.clone(), spent.clone(), jiff::Timestamp::now());
                let count = move |store: &mut Store| {
                    super::count_spent(store, &agent, &session, &spent, now);
                };
                shared
                    .store
                    .run(count)
                    .await
                    .map_err(|err| err.to_string())?;
                continue;
            }
            // What it calls for is read on the connection that told it, where a reminder goes
            // (`channels`).
            if let Observed::Filled { tokens, window, .. } = keyed.fact {
                let (limits, now) = (Arc::clone(&self.limits), jiff::Timestamp::now());
                write(&shared.store, move |w| {
                    limits.filled(w, &agent, (tokens, window), now)
                })
                .await?;
                continue;
            }
            if let Observed::Model(model) = keyed.fact {
                write(&shared.store, move |w| limits::runs_on(w, &agent, model)).await?;
                continue;
            }
            let one = Keyed {
                key: Key::Agent(agent.clone()),
                ..keyed
            };
            let _turn = self.turn(&agent).await;
            let source = Source::Server(server);
            let observed = (&[one][..], &mut held);
            self.apply(shared, &agent, source, &origin, (SERVED, None), observed)
                .await?;
        }
        Ok(())
    }

    /// `server` is connected again, and has asked again each request it still holds: each item it
    /// asked before and hasn't asked again is stale, as what held its request is gone.
    ///
    /// # Errors
    ///
    /// The store's.
    pub(crate) async fn connected(
        &self,
        shared: &AgentsShared,
        server: &ServerId,
    ) -> Result<(), String> {
        let ids = self.approvals.not_asked_again(server);
        let stale = AttentionClosedReason::Stale;
        self.approvals.settle(&shared.store, ids, stale).await
    }

    /// Records an update of the account's limits for every agent `server` serves, as each shares
    /// its account. Another of the harness's servers may be on another account.
    async fn account(
        &self,
        shared: &AgentsShared,
        server: &ServerId,
        update: Vec<UsageLimit>,
    ) -> Result<(), String> {
        let (limits, now) = (Arc::clone(&self.limits), jiff::Timestamp::now());
        let server = server.clone();
        write(&shared.store, move |w| {
            let ids = w.reads().served_agents(&server)?;
            let agents: Vec<AgentId> = ids.iter().filter_map(|id| AgentId::parse(id)).collect();
            limits.account_limits(w, &agents, &update, now)
        })
        .await
    }
}

/// Confirms the message `message_id` delivered, as `harness`'s server says a turn on `session`
/// took it, while it is still queued for a live agent of that harness's: when that agent is the
/// one served on the session, or no agent is and the server already held the message, as one it
/// held for a session the agent has since moved off is still taken there. A session another
/// agent is on, or two are, confirms nothing of this one's, whatever its turn quotes. A message
/// confirmed already, or never queued, is left as it is.
///
/// # Errors
///
/// The store's.
pub(crate) async fn taken(
    store: &Writer,
    harness: HarnessId,
    session: &SessionKey,
    message_id: &str,
) -> Result<(), String> {
    let Some(message) = MessageId::parse(message_id) else {
        tracing::debug!("bazhen: a turn took {message_id:?}, which no message could be");
        return Ok(());
    };
    let session = session.0.clone();
    write(store, move |w| {
        let reads = w.reads();
        let Some(queued) = reads.message(message.as_str())? else {
            return Ok(());
        };
        let held = match queued.state {
            MailboxState::Queued => false,
            MailboxState::QueuedInCodex => true,
            _ => return Ok(()),
        };
        let live = reads.agent_binding(&queued.agent)?.is_some_and(|binding| {
            binding.harness == harness.as_str()
                && matches!(binding.state.as_str(), "starting" | "running")
        });
        if !live {
            return Ok(());
        }
        let owners = reads.served_by(harness, &session)?;
        let own = owners == [queued.agent.as_str()];
        if own || (owners.is_empty() && held) {
            w.mail_step(&message, MailChange::Delivered)?;
        }
        Ok(())
    })
    .await
}
