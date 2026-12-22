//! `POST /v1/waits`: a wait on an agent, a shell, a task or a reply, judged from what `/v1/state`
//! shows. Every open wait judges from one snapshot a commit, with one read of what the waits on an
//! agent's turn or a reply watch besides, kept while any is open; a wait's first judgement reads
//! alone.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::{AgentId, MessageId};
use bazhen_protocol::text::literal;
use bazhen_protocol::waits::{
    AgentCondition, LayerWait, WaitCondition, WaitRequest, WaitResponse, WaitVerdict,
};
use bazhen_store::{Reader, Reads, Sent, SnapshotError, TurnAfterMail};

use super::judges::{self, Unknown};
use super::{Judged, On, Registry, Waiter, Waits, Watching};
use crate::accept::Holdable;
use crate::callers::Caller;
use crate::layer::{LayerJudged, LayerVerdict, WaitCall, WaitRefused};
use crate::paired::Viewer;
use crate::routes::{Shared, Snapshotter, fail, internal};

/// What a wait reads besides the snapshot: a wait for an agent to be idle, its turn against its
/// mail; a wait for a reply, the message it waits on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Target {
    Turn(AgentId),
    Reply(MessageId),
}

impl Target {
    fn of(condition: &WaitCondition) -> Option<Self> {
        match condition {
            WaitCondition::Agent {
                agent_id,
                until: AgentCondition::Idle,
            } => Some(Self::Turn(agent_id.clone())),
            WaitCondition::Reply { message_id } => Some(Self::Reply(message_id.clone())),
            WaitCondition::Agent { .. }
            | WaitCondition::Shell { .. }
            | WaitCondition::Task { .. }
            | WaitCondition::Layer(_) => None,
        }
    }
}

/// A target as read.
#[derive(Debug, Clone)]
pub(super) enum Found {
    Turn(TurnAfterMail),
    Sent(Option<Sent>),
}

/// What the open waits judge from, as last read: never on the writer, whose queue every hook,
/// send and launch waits in.
#[derive(Debug, Default)]
pub(super) struct Seen {
    /// The snapshot, with the commit at which, or after it, it and every target then watched
    /// were read; `None` until a read of them has finished.
    view: Option<(u64, Arc<StateSnapshot>)>,
    targets: HashMap<Target, Found>,
}

/// Why a wait on a condition can't be judged.
#[derive(Debug)]
enum Unjudged {
    Unknown(Unknown),
    /// A reply waited on by anyone but the message's sender: who mailed whom isn't in
    /// `/v1/state`.
    NotSender(MessageId),
    Snapshot(SnapshotError),
    Failed(String),
    /// A wait on a kind no layer serves.
    Unserved(String),
    /// A layer's judge refused the wait, with its status and what it said, after its kind.
    Layer(StatusCode, ErrorCode, String),
}

impl Unjudged {
    fn response(&self) -> Response {
        match self {
            Self::Unknown(unknown) => fail(
                StatusCode::NOT_FOUND,
                ErrorCode::NotFound,
                &unknown.to_string(),
            ),
            Self::NotSender(id) => fail(
                StatusCode::FORBIDDEN,
                ErrorCode::Forbidden,
                &format!("only the agent that sent {id} may wait for its reply"),
            ),
            Self::Snapshot(needs @ SnapshotError::NeedsView(_)) => fail(
                StatusCode::SERVICE_UNAVAILABLE,
                ErrorCode::Unavailable,
                &needs.to_string(),
            ),
            Self::Snapshot(err) => internal(err),
            Self::Failed(err) => internal(err),
            Self::Unserved(on) => fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &format!("no layer serves a wait on {on}"),
            ),
            Self::Layer(status, code, said) => fail(*status, *code, said),
        }
    }
}

impl Waits {
    /// Counts one more open wait on a condition, and marks its `target` as watched, until the
    /// guard is dropped, so each commit's read takes it in.
    fn hold(&self, target: Option<Target>) -> Open {
        self.0.conditions.fetch_add(1, Ordering::SeqCst);
        if let Some(target) = &target {
            *self
                .0
                .targets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(target.clone())
                .or_insert(0) += 1;
        }
        Open {
            waits: Arc::clone(&self.0),
            target,
        }
    }

    fn watched_targets(&self) -> Vec<Target> {
        self.0
            .targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    /// The snapshot as of the store's latest commit or later, with `target` as read then. One
    /// read of a commit serves every wait it wakes: the first judged after it reads the snapshot
    /// and every watched target, and the rest answer from that. The targets are read just after
    /// the snapshot's own transaction, so may be a commit or more newer than it.
    async fn seen(
        &self,
        shared: &Shared,
        target: Option<&Target>,
    ) -> Result<(Arc<StateSnapshot>, Option<Found>), Unjudged> {
        let mut seen = self.0.seen.lock().await;
        let at = *shared.store.committed().borrow();
        let view = match &seen.view {
            Some((filled, view)) if *filled == at => Arc::clone(view),
            _ => {
                let (view, found) = snapshot_with(shared, self.watched_targets()).await?;
                let view = Arc::new(view);
                seen.view = Some((at, Arc::clone(&view)));
                seen.targets = found;
                view
            }
        };
        // Watched only since the read: a wait that took its place after it.
        if let Some(target) = target.filter(|target| !seen.targets.contains_key(*target)) {
            let found = targets(shared, vec![target.clone()]).await?;
            seen.targets.extend(found);
        }
        let read = target.and_then(|target| seen.targets.get(target).cloned());
        Ok((view, read))
    }
}

/// One open wait on a condition and the target it watches, given back when it ends. The last
/// to end lets the shared read go, which no wait reads then; the next to open reads afresh.
#[derive(Debug)]
struct Open {
    waits: Arc<Registry>,
    target: Option<Target>,
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Some(target) = &self.target {
            let mut targets = self
                .waits
                .targets
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(on) = targets.get_mut(target) {
                *on = on.saturating_sub(1);
                if *on == 0 {
                    targets.remove(target);
                }
            }
        }
        // Locked only by an open wait's read, so free once none is open.
        if self.waits.conditions.fetch_sub(1, Ordering::SeqCst) == 1
            && let Ok(mut seen) = self.waits.seen.try_lock()
        {
            *seen = Seen::default();
        }
    }
}

/// `job` run on a read-only connection opened for it.
async fn on_a_reader<T: Send + 'static>(
    shared: &Shared,
    job: impl FnOnce(&Reader) -> Result<T, Unjudged> + Send + 'static,
) -> Result<T, Unjudged> {
    #[cfg(test)]
    shared
        .waits
        .0
        .reads
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let store = shared.store.clone();
    tokio::task::spawn_blocking(move || job(&store.reader()?))
        .await
        .map_err(|err| Unjudged::Failed(crate::joined::said(&err)))?
}

impl From<rusqlite::Error> for Unjudged {
    fn from(err: rusqlite::Error) -> Self {
        Self::Failed(err.to_string())
    }
}

/// Each of `targets` as `reads` finds it.
fn targets_on(reads: Reads<'_>, targets: Vec<Target>) -> Result<HashMap<Target, Found>, Unjudged> {
    targets
        .into_iter()
        .map(|target| {
            let read = match &target {
                Target::Turn(agent) => Found::Turn(reads.turn_after_mail(agent.as_str())?),
                Target::Reply(message) => Found::Sent(reads.sent(message.as_str())?),
            };
            Ok((target, read))
        })
        .collect()
}

/// The snapshot, as `/v1/state` gives the owner it, with each of `targets` read just after it on
/// the same connection.
async fn snapshot_with(
    shared: &Shared,
    targets: Vec<Target>,
) -> Result<(StateSnapshot, HashMap<Target, Found>), Unjudged> {
    let snapshotter = Snapshotter::of(shared);
    on_a_reader(shared, move |reader| {
        let view = snapshotter.take(reader).map_err(Unjudged::Snapshot)?;
        Ok((view, targets_on(reader.reads(), targets)?))
    })
    .await
}

/// Each of `targets`, alone.
async fn targets(
    shared: &Shared,
    targets: Vec<Target>,
) -> Result<HashMap<Target, Found>, Unjudged> {
    on_a_reader(shared, move |reader| targets_on(reader.reads(), targets)).await
}

/// Where `req`'s condition stands: at its first judgement read alone, refusing a reply waited on
/// by anyone but the agent `sender`, so the human's own mail too; after, from each commit's
/// shared read. A target missing at the first judgement is unknown, unless the caller waited on
/// it before. A wait on a layer's kind, a task's among them, is the layer's to judge.
async fn judge(
    shared: &Shared,
    req: &WaitRequest,
    target: Option<&Target>,
    sender: Option<&AgentId>,
    first: bool,
) -> Result<Judged<WaitResponse>, Unjudged> {
    match req.condition.layer() {
        Some(wait) => {
            layer_judgement(shared, &wait, sender, req.resumed == Some(true), first).await
        }
        None => judge_core(shared, req, target, sender, first).await,
    }
}

/// Where a wait on a layer's kind stands, as the layer's judge says from what it reads, on a
/// reader of its own under the layer's owner, in its turn on the layers' lane, which no core wait
/// takes. A judge slower than [`SLOW_JUDGE`] is logged, by its
/// kind, the first time.
async fn layer_judgement(
    shared: &Shared,
    wait: &LayerWait,
    sender: Option<&AgentId>,
    resumed: bool,
    first: bool,
) -> Result<Judged<WaitResponse>, Unjudged> {
    let Some((spec, owner)) = shared.layer_waits.kind(wait.on()) else {
        return Err(Unjudged::Unserved(wait.on().to_owned()));
    };
    let (fields, caller, store) = (wait.fields().clone(), sender.cloned(), shared.store.clone());
    let kinds = shared.layer_waits.clone();
    let turn = kinds.turn().await;
    let mut judging = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        let reader = kinds.reader(&store)?;
        let judged = reader.gated(owner, |store| {
            (spec.judge)(&WaitCall {
                fields: &fields,
                caller: caller.as_ref(),
                resumed,
                first,
                store,
            })
        })?;
        // A refusal may be a read failing, which a judge can say only as a refusal, so its reader
        // isn't read through again.
        if judged.is_ok() {
            kinds.give_back(reader);
        }
        Ok::<_, Unjudged>(judged)
    });
    let joined = if let Ok(joined) = tokio::time::timeout(SLOW_JUDGE, &mut judging).await {
        joined
    } else {
        shared.layer_waits.slow(spec.on);
        judging.await
    };
    // A panic's message can hold a field or a row the judge read, so it is told by kind alone.
    let judged = joined.map_err(|err| {
        Unjudged::Failed(format!(
            "layer wait {}'s judge {}",
            spec.on,
            crate::joined::ended(&err)
        ))
    })??;
    layer_answer(spec.on, judged, first && !resumed)
}

/// How long a layer's judge may run before the daemon logs its kind, while it still runs.
pub(crate) const SLOW_JUDGE: Duration = Duration::from_millis(50);

/// The answer to a wait on `on` that its layer judged so: what it says is the layer's fixed text
/// after the subject's id or the kind. A subject not an id fails the wait. What the wait is on
/// missing is unknown at a first judgement not `resumed`, and gone after.
fn layer_answer(
    on: &str,
    judged: Result<LayerJudged, WaitRefused>,
    unknown: bool,
) -> Result<Judged<WaitResponse>, Unjudged> {
    let answer = |done, verdict, said: String, task| Judged {
        done,
        value: WaitResponse {
            verdict,
            said,
            agent: None,
            shell: None,
            task,
            reply_id: None,
        },
    };
    let refused =
        |status, code, said: &str| Err(Unjudged::Layer(status, code, format!("{on}: {said}")));
    match judged {
        Ok(LayerJudged {
            verdict,
            said,
            subject,
            named,
            task,
        }) => {
            if subject
                .as_deref()
                .is_some_and(|id| !bazhen_store::id_shaped(id))
            {
                return Err(Unjudged::Failed(format!(
                    "layer wait {on}'s judge named a subject that isn't an id"
                )));
            }
            let said = match (subject.as_deref(), named) {
                (Some(id), Some(name)) => format!("{} ({id}) {said}", literal(&name)),
                (subject, _) => format!("{}: {said}", subject.unwrap_or(on)),
            };
            Ok(match verdict {
                LayerVerdict::Met => answer(true, WaitVerdict::Met, said, task),
                LayerVerdict::Never => answer(true, WaitVerdict::Never, said, task),
                LayerVerdict::Pending => answer(false, WaitVerdict::Pending, said, task),
            })
        }
        Err(WaitRefused::Invalid(said)) => {
            refused(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, said)
        }
        Err(WaitRefused::Forbidden(said)) => {
            refused(StatusCode::FORBIDDEN, ErrorCode::Forbidden, said)
        }
        Err(WaitRefused::Unknown(said)) if unknown => {
            refused(StatusCode::NOT_FOUND, ErrorCode::NotFound, said)
        }
        Err(WaitRefused::Unknown(said)) => Ok(answer(
            true,
            WaitVerdict::Never,
            format!("{on}: {said}"),
            None,
        )),
        Err(WaitRefused::Failed(said)) => Err(Unjudged::Failed(format!("{on}: {said}"))),
    }
}

/// Where a wait on one of the core's kinds stands.
async fn judge_core(
    shared: &Shared,
    req: &WaitRequest,
    target: Option<&Target>,
    sender: Option<&AgentId>,
    first: bool,
) -> Result<Judged<WaitResponse>, Unjudged> {
    let (view, read) = if first {
        let (view, mut found) =
            snapshot_with(shared, target.into_iter().cloned().collect()).await?;
        let read = target.and_then(|target| found.remove(target));
        if let (WaitCondition::Reply { message_id }, Some(Found::Sent(Some(sent)))) =
            (&req.condition, &read)
            && (sent.from.is_none() || sent.from.as_deref() != sender.map(AgentId::as_str))
        {
            return Err(Unjudged::NotSender(message_id.clone()));
        }
        (Arc::new(view), read)
    } else {
        shared.waits.seen(shared, target).await?
    };
    let unknown = first && req.resumed != Some(true);
    let judged = match &req.condition {
        WaitCondition::Agent { agent_id, until } => {
            let turn = match &read {
                Some(Found::Turn(turn)) => Some(turn),
                _ => None,
            };
            judges::agent(&view, agent_id, *until, unknown, turn)
        }
        WaitCondition::Shell { shell_id, until } => judges::shell(&view, shell_id, *until, unknown),
        WaitCondition::Reply { message_id } => {
            let sent = match &read {
                Some(Found::Sent(sent)) => sent.as_ref(),
                _ => None,
            };
            judges::reply(&view, message_id, sent)
        }
        WaitCondition::Task { .. } | WaitCondition::Layer(_) => {
            return Err(Unjudged::Failed(
                "a layer's wait reached the core's judges".to_owned(),
            ));
        }
    };
    judged.map_err(Unjudged::Unknown)
}

/// `POST /v1/waits`: answered once the condition is met or can't be, or at `timeoutMs`, with where
/// it stands then. A target the caller can't read is refused at once, as is a reply waited on by
/// anyone but the message's sender.
pub(crate) async fn wait(
    State(shared): State<Shared>,
    Extension(on): Extension<On>,
    caller: Option<Extension<Caller>>,
    viewer: Option<Extension<Viewer>>,
    holdable: Option<Extension<Holdable>>,
    body: Bytes,
) -> Response {
    let req = match edge::<WaitRequest>(&body) {
        Ok(req) => req,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let sender = caller
        .as_ref()
        .and_then(|Extension(Caller(agent))| agent.clone());
    let target = Target::of(&req.condition);
    let judging = |first| judge(&shared, &req, target.as_ref(), sender.as_ref(), first);
    let timeout = Duration::from_millis(req.timeout_ms);
    let (first, watching) =
        match Watching::first(shared.store.committed(), timeout, || judging(true)).await {
            Ok(first) => first,
            Err(unjudged) => return unjudged.response(),
        };
    let answer = |mut value: WaitResponse| {
        if let Some(shell) = &mut value.shell {
            crate::callers::shell_for(sender.as_ref(), shell);
        }
        Json(value).into_response()
    };
    if first.done || req.timeout_ms == 0 {
        return answer(first.value);
    }
    let holder = Waiter::of(
        caller.as_ref().map(|Extension(caller)| caller),
        viewer.as_ref().map(|Extension(viewer)| viewer),
    );
    let _slot = match shared.waits.enter(on, holder) {
        Ok(slot) => slot,
        Err(crowded) => {
            return fail(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::RateLimited,
                &crowded.to_string(),
            );
        }
    };
    let _open = shared.waits.hold(target.clone());
    // A stop drops the wait unanswered, so its client asks the next daemon.
    let _holding = holdable.as_ref().map(|Extension(holdable)| holdable.hold());
    match watching.until(first, || judging(false)).await {
        Ok(value) => answer(value),
        Err(unjudged) => unjudged.response(),
    }
}

#[cfg(test)]
mod tests;
