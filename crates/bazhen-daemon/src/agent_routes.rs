//! The agents' routes (`POST /v1/agents`, and `POST /v1/agents/:id/` each command), and the
//! agents' failures as the protocol's errors.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_harness::BoxFuture;
use bazhen_protocol::agents::{
    AgentCommandResponse, CloseAgentRequest, ConnectLauncherRequest, DefaultAgentNameRequest,
    HarnessId, HarnessModelsResponse, LaunchAgentRequest, NoneFound, PastSessionsResponse,
    PinAgentRequest, RelaunchAgentRequest, RenameAgentRequest, RespawnAgentRequest,
    RestartAgentRequest, SignalAgentRequest,
};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::is_digest;
use bazhen_protocol::edge::{EdgeCheck, Refused, edge, is_remote_folder};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::LauncherName;
use bazhen_store::{OnceError, PinError, Rename, RenameError};
use serde::de::DeserializeOwned;

use crate::agents::elsewhere::Listing;
use crate::agents::{AgentError, Agents};
use crate::callers::{Caller, CallerProcess, caller_of};
use crate::routes::{PathId, Shared, fail, fail_closing, internal};
use crate::shells::ShellError;
use crate::stays::Stays;

/// The protocol's error for an agent's failure.
pub(crate) fn refusal(err: &AgentError) -> Response {
    let (status, code) = match err {
        AgentError::Invalid(_) => (StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest),
        AgentError::Unsupported(_) => (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::Unsupported),
        AgentError::Limit(_) => (StatusCode::CONFLICT, ErrorCode::TerminalLimit),
        AgentError::Idempotency(_) | AgentError::NameTaken(_) => {
            (StatusCode::CONFLICT, ErrorCode::Conflict)
        }
        AgentError::LaunchFailed { .. } | AgentError::HarnessRefused(_) => {
            (StatusCode::BAD_GATEWAY, ErrorCode::LaunchFailed)
        }
        AgentError::Unknown(_) | AgentError::NoSession(_) | AgentError::NoWorktree(_) => {
            (StatusCode::NOT_FOUND, ErrorCode::NotFound)
        }
        AgentError::Conflict(_) => (StatusCode::CONFLICT, ErrorCode::Conflict),
        AgentError::Stale { .. } => (StatusCode::CONFLICT, ErrorCode::StaleGeneration),
        AgentError::NotResumable(_) | AgentError::SessionTaken(_) => {
            (StatusCode::CONFLICT, ErrorCode::NotResumable)
        }
        AgentError::ServerUnconfirmed(_) => (StatusCode::CONFLICT, ErrorCode::ServerUnconfirmed),
        AgentError::NeedsRestart(_) => (StatusCode::CONFLICT, ErrorCode::NeedsRestart),
        AgentError::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
        AgentError::NotConnected(_) => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::NotConnected),
        AgentError::Forbidden(_) => (StatusCode::FORBIDDEN, ErrorCode::Forbidden),
        AgentError::LauncherChanged(_) => (StatusCode::CONFLICT, ErrorCode::LauncherChanged),
        AgentError::AtWork(_) => (StatusCode::CONFLICT, ErrorCode::Busy),
        AgentError::Closing { why, stays } => {
            let (status, code) = still_closing(why);
            return fail_closing(status, code, &err.to_string(), stays);
        }
        AgentError::Internal(_) => return internal(err),
        AgentError::Shells(err) => return crate::shell_routes::refusal(err),
    };
    fail(status, code, &err.to_string())
}

/// The status and code of a close that stands, by why it wasn't finished.
fn still_closing(why: &AgentError) -> (StatusCode, ErrorCode) {
    match why {
        AgentError::Conflict(_) | AgentError::Idempotency(_) => {
            (StatusCode::CONFLICT, ErrorCode::Conflict)
        }
        AgentError::ServerUnconfirmed(_) => (StatusCode::CONFLICT, ErrorCode::ServerUnconfirmed),
        AgentError::NeedsRestart(_) => (StatusCode::CONFLICT, ErrorCode::NeedsRestart),
        _ => (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable),
    }
}

/// The agents, where this daemon runs any.
pub(crate) fn agents_of(shared: &Shared) -> Result<&Arc<Agents>, AgentError> {
    shared
        .agents
        .as_ref()
        .ok_or_else(|| AgentError::Unavailable("this daemon runs no terminals".to_owned()))
}

/// Whether a launch's body names a preset: it isn't the body's to name, and read past, the agent
/// would start as one told nothing of the preset it was asked in. Its values are skipped as the
/// request's own reading skips a field it doesn't know, so no body it takes hides a preset here.
#[must_use]
pub fn names_preset(body: &[u8]) -> bool {
    serde_json::from_slice::<BTreeMap<String, Option<serde::de::IgnoredAny>>>(body)
        .is_ok_and(|body| body.contains_key("preset"))
}

/// `POST /v1/agents`: an agent launched for whoever calls.
pub(crate) async fn launch(
    State(shared): State<Shared>,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let by = caller_of(caller);
    let launched = async {
        let req =
            edge::<LaunchAgentRequest>(&body).map_err(|Refused(why)| AgentError::Invalid(why))?;
        if names_preset(&body) {
            return Err(AgentError::Invalid(
                "a launch names no preset: POST /v1/presets/{preset}/agents launches an agent in one"
                    .to_owned(),
            ));
        }
        agents_of(&shared)?
            .completing(move |agents| async move {
                match &by {
                    Some(by) => agents.launch_by(&req, by).await,
                    None => agents.launch(&req).await,
                }
            })
            .await
    };
    match launched.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/agents/default-name`: what a launch asking for no name would be called now.
pub(crate) async fn default_name(State(shared): State<Shared>, body: Bytes) -> Response {
    let answered = async {
        let req = edge::<DefaultAgentNameRequest>(&body)
            .map_err(|Refused(why)| AgentError::Invalid(why))?;
        agents_of(&shared)?.default_name(req).await
    };
    match answered.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/harnesses/:harness/sessions?cwd=<dir>`: the folder's past sessions on the harness,
/// each with the agent that holds it, if one does.
pub(crate) async fn past_sessions(
    State(shared): State<Shared>,
    PathId(harness): PathId,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
) -> Response {
    let Some(harness) = HarnessId::parse(&harness) else {
        return no_such_harness();
    };
    let Some(cwd) = query.ok().and_then(|Query(query)| folder(query)) else {
        return fail(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidRequest,
            "cwd names the folder, once",
        );
    };
    let answered = async { agents_of(&shared)?.past_sessions(harness, &cwd).await };
    match answered.await {
        Ok(sessions) => axum::Json(PastSessionsResponse { sessions }).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/harnesses/:harness/models`: the models the harness offers now, asked of it each time.
pub(crate) async fn models(State(shared): State<Shared>, PathId(harness): PathId) -> Response {
    let Some(harness) = HarnessId::parse(&harness) else {
        return no_such_harness();
    };
    let answered = async {
        let agents = agents_of(&shared)?;
        let crate::mail::PushTo(run) = shared
            .push
            .as_ref()
            .ok_or_else(|| AgentError::Unavailable("this daemon runs no commands".to_owned()))?;
        agents.models(harness, run.as_ref()).await
    };
    match answered.await {
        Ok(models) => axum::Json(HarnessModelsResponse { models }).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/launchers`: the launchers `config.toml` names, each with why no agent can be started
/// through it now, if none can.
pub(crate) async fn launchers(State(shared): State<Shared>) -> Response {
    let listed = async {
        let now = agents_of(&shared)?.in_force();
        let of = Arc::clone(&now);
        let started = shared.store.run(move |store| {
            let reads = store.reads();
            of.launchers
                .started(|name, digest| reads.launcher_started(name, digest))
        });
        let mut listed = now.listed(&started.await??);
        listed.none_found = now.launchers.finds_none().then(|| NoneFound {
            unanswered: shared
                .doctor
                .as_ref()
                .and_then(|settled| settled.current.unanswered()),
        });
        Ok::<_, AgentError>(listed)
    };
    match listed.await {
        Ok(listed) => axum::Json(listed).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/launchers/:name/sessions?search=<words>&digest=<digest>`: the sessions on the computer
/// of a launcher whose agents work elsewhere, each with the agent on it, if one is.
pub(crate) async fn sessions_at(
    State(shared): State<Shared>,
    caller: axum::Extension<Caller>,
    PathId(name): PathId,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
) -> Response {
    let by = caller_of(caller);
    let answered = async {
        let name = launcher_named(&name)?;
        let listing = query.ok().and_then(|Query(query)| listing(query));
        let listing = listing.ok_or_else(|| {
            AgentError::Invalid(format!(
                "search is words of at most {SEARCH_MAX} characters, and digest a launcher's, each once"
            ))
        })?;
        let agents = agents_of(&shared)?;
        agents.remote_sessions(&name, by.as_ref(), listing).await
    };
    match answered.await {
        Ok(listed) => axum::Json(listed).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/launchers/:name/models?folder=<path>&digest=<digest>`: the models a new session may
/// start on in that folder of the launcher's computer.
pub(crate) async fn models_at(
    State(shared): State<Shared>,
    PathId(name): PathId,
    query: Result<Query<Vec<(String, String)>>, QueryRejection>,
) -> Response {
    let answered = async {
        let name = launcher_named(&name)?;
        let asked = query.ok().and_then(|Query(query)| offering(query));
        let (folder, digest) = asked.ok_or_else(|| {
            AgentError::Invalid(
                "folder is a path from / there, and digest a launcher's, each once".to_owned(),
            )
        })?;
        let agents = agents_of(&shared)?;
        agents.remote_models(&name, folder, digest.as_deref()).await
    };
    match answered.await {
        Ok(models) => axum::Json(HarnessModelsResponse { models }).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/launchers/:name/connect`: has the way to a launcher's computer opened, for a person who
/// was shown the launcher as it is. It answers at once.
pub(crate) async fn connect_at(
    State(shared): State<Shared>,
    PathId(name): PathId,
    body: Bytes,
) -> Response {
    let answered = async {
        let name = launcher_named(&name)?;
        let ConnectLauncherRequest { digest } =
            edge(&body).map_err(|Refused(why)| AgentError::Invalid(why))?;
        agents_of(&shared)?.connect(&name, &digest).await
    };
    match answered.await {
        Ok(connection) => axum::Json(connection).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/launchers/:name/connect`: how that goes.
pub(crate) async fn connection_at(State(shared): State<Shared>, PathId(name): PathId) -> Response {
    let answered =
        || -> Result<_, AgentError> { agents_of(&shared)?.connection(&launcher_named(&name)?) };
    match answered() {
        Ok(connection) => axum::Json(connection).into_response(),
        Err(err) => refusal(&err),
    }
}

fn launcher_named(name: &str) -> Result<LauncherName, AgentError> {
    LauncherName::parse(name)
        .ok_or_else(|| AgentError::Invalid(format!("no launcher is named {name:?}")))
}

/// The folder a query asks for the models of, and the launcher's digest where it says one.
fn offering(query: Vec<(String, String)>) -> Option<(String, Option<String>)> {
    let (mut folder, mut digest) = (None, None);
    for (name, value) in query {
        let (into, fits) = match name.as_str() {
            "folder" => (&mut folder, is_remote_folder(&value)),
            "digest" => (&mut digest, is_digest(&value)),
            _ => continue,
        };
        if !fits || into.replace(value).is_some() {
            return None;
        }
    }
    Some((folder?, digest))
}

/// The most characters a search among the sessions elsewhere has.
const SEARCH_MAX: usize = 200;

/// What a query asks of the sessions elsewhere, none where it says a thing twice or that can't be.
fn listing(query: Vec<(String, String)>) -> Option<Listing> {
    let mut asked = Listing::default();
    for (name, value) in query {
        let (into, fits) = match name.as_str() {
            "search" => (&mut asked.search, value.chars().count() <= SEARCH_MAX),
            "digest" => (&mut asked.digest, is_digest(&value)),
            _ => continue,
        };
        if !fits || into.replace(value).is_some() {
            return None;
        }
    }
    asked.search = asked.search.filter(|words| !words.trim().is_empty());
    Some(asked)
}

fn no_such_harness() -> Response {
    fail(
        StatusCode::NOT_FOUND,
        ErrorCode::NotFound,
        &format!(
            "no such harness: {} are the harnesses",
            HarnessId::ALL.map(HarnessId::as_str).join(" and ")
        ),
    )
}

/// The folder a query names, as its one non-empty `cwd`.
fn folder(query: Vec<(String, String)>) -> Option<String> {
    let mut named = query.into_iter().filter(|(name, _)| name == "cwd");
    match (named.next(), named.next()) {
        (Some((_, cwd)), None) if !cwd.is_empty() => Some(cwd),
        _ => None,
    }
}

/// Why an agent wasn't renamed, or that the path named no agent.
#[derive(Debug)]
enum Renaming {
    Invalid(String),
    /// The path names no agent: by its id, none the store knows; by its name, none live.
    Unnamed(String),
    Refused(RenameError),
    /// The store's writer has stopped.
    Closed(String),
}

/// The agent a path names by its id, in any state, or by its live name.
async fn resolved(shared: &Shared, reference: String) -> Result<String, AgentError> {
    shared
        .store
        .run(move |store| {
            store.reads().resolve_agent(&reference)?.ok_or_else(|| {
                AgentError::Unknown(if AgentId::parse(&reference).is_some() {
                    reference
                } else {
                    format!("{reference} by that name")
                })
            })
        })
        .await?
}

/// A command on the agent the path names: its body held to its schema, then the agent resolved,
/// then the command, run to its end whether or not the caller waits for the answer.
async fn command<R, F>(
    shared: &Shared,
    reference: String,
    body: &[u8],
    run: impl FnOnce(Arc<Agents>, String, R) -> F,
) -> Response
where
    R: DeserializeOwned + EdgeCheck,
    F: Future<Output = Result<AgentCommandResponse, AgentError>> + Send + 'static,
{
    let answered = async {
        let req = edge::<R>(body).map_err(|Refused(why)| AgentError::Invalid(why))?;
        let id = resolved(shared, reference).await?;
        agents_of(shared)?
            .completing(move |agents| run(agents, id, req))
            .await
    };
    match answered.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// `POST /v1/agents/:id/close`, over either listener: the agent with its linked shells.
pub(crate) async fn close(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    process: Option<axum::Extension<CallerProcess>>,
    body: Bytes,
) -> Response {
    let process = CallerProcess::of(process);
    let (shells, by) = (shared.shells.clone(), caller_of(caller));
    command(
        &shared,
        reference,
        &body,
        move |agents, id, req: CloseAgentRequest| async move {
            if by.is_some() {
                check_agents_close(&req)?;
            }
            let close = agents.close(&id, &req, by.as_ref());
            let closed = match shells {
                Some(shells) => {
                    shells
                        .close_agent(&id, &req, process, close, AgentError::Shells)
                        .await
                }
                None => close.await,
            };
            match by {
                Some(_) => closed.map_err(|err| as_told_an_agent(&id, err)),
                None => closed,
            }
        },
    )
    .await
}

/// Why agent `id`'s close was refused, or stands unfinished, as the agent that asked for it is
/// told: where the way on is to confirm the close, force it or end a process, which are the
/// human's, it is to ask them.
fn as_told_an_agent(id: &str, err: AgentError) -> AgentError {
    match err {
        // Not as busy, which a client answers by confirming.
        AgentError::Shells(ShellError::Busy { busy, .. }) => {
            let programs: Vec<&str> = busy.iter().map(|b| b.program.as_str()).collect();
            let verb = if busy.len() == 1 { "runs" } else { "run" };
            AgentError::Conflict(format!(
                "{} {verb} in agent {id}'s shells, which only the human may end: ask them to \
                 close the agent",
                programs.join(", ")
            ))
        }
        AgentError::Closing { why, .. }
            if matches!(
                *why,
                AgentError::ServerUnconfirmed(_) | AgentError::NeedsRestart(_)
            ) =>
        {
            AgentError::Closing {
                why: Box::new(AgentError::ServerUnconfirmed(format!(
                    "agent {id} stays closing, and nothing shows yet that all it runs has ended"
                ))),
                stays: Stays::AsksHuman,
            }
        }
        // Its shells, read before anything was recorded.
        AgentError::Shells(ShellError::ServerUnconfirmed(_) | ShellError::NeedsRestart(_)) => {
            AgentError::ServerUnconfirmed(format!(
                "nothing shows that all agent {id} runs has ended, which only the human can \
                 settle: ask them to close the agent"
            ))
        }
        err => err,
    }
}

/// Refuses an agent's close that carries any option: only the human opens a shell, so an agent
/// neither ends what runs in one nor unlinks it.
fn check_agents_close(req: &CloseAgentRequest) -> Result<(), AgentError> {
    let CloseAgentRequest {
        idempotency_key: _,
        generation: _,
        force,
        keep_shells,
        confirm_busy,
        confirmed_busy,
    } = req;
    if force.is_some()
        || keep_shells.is_some()
        || confirm_busy.is_some()
        || confirmed_busy.is_some()
    {
        return Err(AgentError::Forbidden(
            "an agent's close takes no options: forcing it, and what becomes of the shells \
             beside the agent, are the human's"
                .to_owned(),
        ));
    }
    Ok(())
}

/// `POST /v1/agents/:id/respawn`, over either listener: the exited agent started again on its
/// session, once its hooks have let go of the process it replaces.
pub(crate) async fn respawn(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let (hooks, by) = (shared.clone(), caller_of(caller));
    command(
        &shared,
        reference,
        &body,
        |agents, id, req: RespawnAgentRequest| async move {
            let replaced = move |agent: AgentId| -> BoxFuture<'static, ()> {
                Box::pin(async move { crate::hooks::replaced(&hooks, &agent).await })
            };
            agents.respawn(&id, &req, by.as_ref(), replaced).await
        },
    )
    .await
}

/// `POST /v1/agents/:id/restart`, over either listener: the running agent stopped, then started
/// again as a respawn starts it.
pub(crate) async fn restart(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let (hooks, by) = (shared.clone(), caller_of(caller));
    command(
        &shared,
        reference,
        &body,
        |agents, id, req: RestartAgentRequest| async move {
            let replaced = move |agent: AgentId| -> BoxFuture<'static, ()> {
                Box::pin(async move { crate::hooks::replaced(&hooks, &agent).await })
            };
            agents.restart(&id, &req, by.as_ref(), replaced).await
        },
    )
    .await
}

/// `POST /v1/agents/:id/relaunch`, over either listener: the lost agent started again on a new
/// terminal, once its hooks have let go of the process it replaces.
pub(crate) async fn relaunch(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let (hooks, by) = (shared.clone(), caller_of(caller));
    command(
        &shared,
        reference,
        &body,
        |agents, id, req: RelaunchAgentRequest| async move {
            let replaced = move |agent: AgentId| -> BoxFuture<'static, ()> {
                Box::pin(async move { crate::hooks::replaced(&hooks, &agent).await })
            };
            agents.relaunch(&id, &req, by.as_ref(), replaced).await
        },
    )
    .await
}

/// `POST /v1/agents/:id/signal`, over either listener.
pub(crate) async fn signal(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let by = caller_of(caller);
    command(
        &shared,
        reference,
        &body,
        |agents, id, req: SignalAgentRequest| async move {
            agents.signal(&id, &req, by.as_ref()).await
        },
    )
    .await
}

/// `POST /v1/agents/:id/rename`: the human or an agent renames any agent, over either
/// listener. The path names the agent by its id or its live name, resolved before
/// the key is replayed.
pub(crate) async fn rename(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let renamed = async {
        let req =
            edge::<RenameAgentRequest>(&body).map_err(|Refused(why)| Renaming::Invalid(why))?;
        let caller = caller_of(caller).map(|agent| agent.as_str().to_owned());
        shared
            .store
            .run(move |store| {
                let agent = store
                    .reads()
                    .resolve_agent(&reference)
                    .map_err(|err| Renaming::Refused(err.into()))?
                    .and_then(|agent| AgentId::parse(&agent))
                    .ok_or_else(|| Renaming::Unnamed(reference.clone()))?;
                store
                    .rename_agent(&Rename {
                        key: req.idempotency_key,
                        caller,
                        agent,
                        name: req.name.as_str().to_owned(),
                    })
                    .map_err(Renaming::Refused)
            })
            .await
            .map_err(|err| Renaming::Closed(err.to_string()))?
    };
    renaming(renamed.await)
}

/// `POST /v1/agents/:id/pin`: the human or an agent pins or unpins any agent, over either listener.
pub(crate) async fn pin(
    State(shared): State<Shared>,
    PathId(reference): PathId,
    caller: axum::Extension<Caller>,
    body: Bytes,
) -> Response {
    let answered = async {
        let req =
            edge::<PinAgentRequest>(&body).map_err(|Refused(why)| AgentError::Invalid(why))?;
        let id = resolved(&shared, reference).await?;
        let agent = AgentId::parse(&id).ok_or(AgentError::Unknown(id))?;
        let by = caller_of(caller);
        let pinned = shared
            .store
            .run(move |store| {
                store.pin_agent(&req.idempotency_key, by.as_ref(), &agent, req.pinned)
            })
            .await?;
        pinned.map_err(|err| match err {
            PinError::Ended { .. } => AgentError::Conflict(err.to_string()),
            PinError::Once(err) => err.into(),
            PinError::Append(err) => err.into(),
            PinError::Sqlite(err) => err.into(),
        })
    };
    match answered.await {
        Ok(response) => axum::Json(response).into_response(),
        Err(err) => refusal(&err),
    }
}

/// The answer to a rename, or its failure as the protocol's error.
fn renaming(renamed: Result<AgentCommandResponse, Renaming>) -> Response {
    match renamed {
        Ok(answer) => axum::Json(answer).into_response(),
        Err(Renaming::Invalid(message)) => {
            fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, &message)
        }
        Err(Renaming::Unnamed(reference)) => {
            let message = if AgentId::parse(&reference).is_some() {
                format!("no agent {reference}")
            } else {
                format!("no agent {reference} by that name")
            };
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &message)
        }
        Err(Renaming::Refused(err @ RenameError::Unknown(_))) => {
            fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &err.to_string())
        }
        Err(Renaming::Refused(err @ (RenameError::Ended { .. } | RenameError::NameTaken(_)))) => {
            fail(StatusCode::CONFLICT, ErrorCode::Conflict, &err.to_string())
        }
        Err(Renaming::Refused(RenameError::Once(OnceError::Conflict(key)))) => fail(
            StatusCode::CONFLICT,
            ErrorCode::Conflict,
            &format!("idempotency key {key} was first used for a different request"),
        ),
        Err(Renaming::Refused(err)) => internal(&err),
        Err(Renaming::Closed(err)) => internal(&err),
    }
}

/// `GET /v1/agents/:id/told`.
pub(crate) async fn told(State(shared): State<Shared>, PathId(id): PathId) -> Response {
    let answer = match agents_of(&shared) {
        Ok(agents) => agents.told_at_launch(id).await,
        Err(err) => Err(err),
    };
    match answer {
        Ok(told) => axum::Json(told).into_response(),
        Err(err) => refusal(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_folder_a_sessions_query_names_once_and_refuses_any_other() {
        let q = |pairs: &[(&str, &str)]| {
            folder(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            )
        };
        assert_eq!(
            [
                q(&[("cwd", "~/w")]),
                q(&[("x", "1"), ("cwd", "/w")]),
                q(&[]),
                q(&[("cwd", "")]),
                q(&[("cwd", "/a"), ("cwd", "/b")]),
                q(&[("dir", "/w")]),
            ],
            [
                Some("~/w".to_owned()),
                Some("/w".to_owned()),
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn answers_a_sessions_list_for_no_harness_and_a_launch_on_no_listed_session_as_not_found() {
        use crate::testing::stub_harness::{StubHarness, pull};
        let body = |response: Response| {
            let status = response.status().as_u16();
            let bytes = crate::testing::runtime()
                .block_on(axum::body::to_bytes(response.into_body(), 4096))
                .unwrap();
            let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            (status, json["error"].clone())
        };
        let stub = StubHarness::new(pull()).with_past(vec![bazhen_harness::PastSession {
            id: "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b".to_owned(),
            title: None,
            updated_at: "2026-12-01T09:30:00.000Z".to_owned(),
        }]);
        let f = crate::testing::agents::stubbed(&stub);
        let shared = crate::routes::Shared::new(
            &"f".repeat(64),
            crate::routes::Stop::default(),
            f.store.clone(),
        )
        .with_agents(Arc::clone(&f.agents));
        let ask = |harness: &str, cwd: &str| {
            crate::testing::runtime().block_on(past_sessions(
                State(shared.clone()),
                PathId(harness.to_owned()),
                Ok(Query(vec![("cwd".to_owned(), cwd.to_owned())])),
            ))
        };
        let listed = ask("claude-code", "~/repo");
        assert_eq!(listed.status().as_u16(), 200);
        assert_eq!(
            [
                body(ask("gemini", "~/repo")),
                body(ask("claude-code", "relative/dir")),
                body(refusal(&AgentError::NoSession("x".to_owned())))
            ],
            [
                (404, serde_json::json!("not_found")),
                (400, serde_json::json!("invalid_request")),
                (404, serde_json::json!("not_found"))
            ]
        );
    }

    #[test]
    fn lists_a_harnesss_models_and_answers_why_it_cant() {
        use bazhen_harness::LaunchError;

        use crate::testing::stub_harness::{StubHarness, pull};
        let model = |id: &str, description: Option<&str>| bazhen_harness::Model {
            id: bazhen_protocol::names::ModelName::parse(id).unwrap(),
            name: id.to_uppercase(),
            description: description.map(str::to_owned),
            efforts: Vec::new(),
        };
        let ask = |offers: Result<Vec<bazhen_harness::Model>, LaunchError>, harness: &str| {
            let stub = StubHarness::new(pull()).offering(offers);
            let f = crate::testing::agents::stubbed(&stub);
            let mut shared = crate::routes::Shared::new(
                &"f".repeat(64),
                crate::routes::Stop::default(),
                f.store.clone(),
            )
            .with_agents(Arc::clone(&f.agents));
            shared.push = Some(crate::mail::PushTo(Arc::new(
                crate::commands::Commands::new(crate::env::Env::default()),
            )));
            let runtime = crate::testing::runtime();
            let response = runtime.block_on(models(State(shared), PathId(harness.to_owned())));
            let status = response.status().as_u16();
            let bytes = runtime
                .block_on(axum::body::to_bytes(response.into_body(), 4096))
                .unwrap();
            (
                status,
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            )
        };
        let offered = vec![model("b", Some("the second")), model("a", None)];
        assert_eq!(
            ask(Ok(offered), "claude-code"),
            (
                200,
                serde_json::json!({ "models": [
                    { "id": "b", "name": "B", "description": "the second" },
                    { "id": "a", "name": "A", "description": null },
                ] })
            )
        );
        let failed = |refusal: LaunchError| {
            let (status, body) = ask(Err(refusal), "claude-code");
            (status, body["error"].clone(), body["message"].clone())
        };
        let why = "it said no".to_owned();
        let unavailable = (
            503,
            serde_json::json!("unavailable"),
            serde_json::json!("it said no"),
        );
        assert_eq!(
            [
                failed(LaunchError::Refused(why.clone())),
                failed(LaunchError::Unavailable(why)),
            ],
            [unavailable.clone(), unavailable]
        );
        let status_of = |harness| {
            let (status, body) = ask(Ok(Vec::new()), harness);
            (status, body["error"].clone())
        };
        assert_eq!(
            [status_of("gemini"), status_of("codex")],
            [
                (404, serde_json::json!("not_found")),
                (422, serde_json::json!("unsupported")),
            ]
        );
    }

    #[test]
    fn reads_words_to_search_by_and_what_a_person_was_shown_each_once() {
        let read = |query: &[(&str, &str)]| {
            let owned = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
            listing(query.iter().map(owned).collect())
        };
        let digest = "0a".repeat(32);
        let asked = Listing {
            search: Some("fix login".to_owned()),
            digest: Some(digest.clone()),
        };
        assert_eq!(
            read(&[("search", "fix login"), ("new", "x"), ("digest", &digest)]),
            Some(asked)
        );
        let nothing = Some(Listing::default());
        assert_eq!(
            [read(&[]), read(&[("search", " ")])],
            [nothing.clone(), nothing]
        );
        let long = "a".repeat(SEARCH_MAX + 1);
        for refused in [
            [("search", "a"), ("search", "b")].as_slice(),
            &[("search", &long)],
            &[("digest", "0A")],
        ] {
            assert_eq!(read(refused), None);
        }
    }

    #[test]
    fn reads_the_one_folder_there_whose_models_are_asked_for() {
        let read = |query: &[(&str, &str)]| {
            let owned = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
            offering(query.iter().map(owned).collect())
        };
        let digest = "0a".repeat(32);
        let folder = || "/work/an app".to_owned();
        assert_eq!(
            [
                read(&[("folder", "/work/an app"), ("digest", &digest)]),
                read(&[("new", "x"), ("folder", "/work/an app")]),
            ],
            [
                Some((folder(), Some(digest.clone()))),
                Some((folder(), None))
            ]
        );
        for refused in [
            [("digest", digest.as_str())].as_slice(),
            &[("folder", "work")],
            &[("folder", "/a\nb")],
            &[("folder", "/a"), ("folder", "/b")],
            &[("folder", "/a"), ("digest", "0A")],
        ] {
            assert_eq!(read(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn lists_the_launchers_config_names() {
        let stub =
            crate::testing::stub_harness::StubHarness::new(crate::testing::stub_harness::pull());
        let f = crate::testing::agents::behind_gateway(&stub);
        crate::testing::agents::name_defaults(&f, "big[1m]", "high");
        let shared = crate::routes::Shared::new(
            &"f".repeat(64),
            crate::routes::Stop::default(),
            f.store.clone(),
        )
        .with_agents(Arc::clone(&f.agents));
        let runtime = crate::testing::runtime();
        let response = runtime.block_on(launchers(State(shared)));
        let bytes = runtime
            .block_on(axum::body::to_bytes(response.into_body(), 4096))
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({
                "launchers": [{
                    "name": "gateway",
                    "harness": "claude-code",
                    "command": ["wrapper", "claude"],
                    "models": [],
                    "remote": false,
                    "started": "no",
                    "digest": crate::testing::agents::gateway_digest(&["wrapper", "claude"]),
                    "problem": null,
                }],
                "harnesses": [
                    { "harness": "claude-code", "model": "big[1m]", "effort": "high", "models": [] },
                ],
                "problem": null,
            })
        );
    }

    #[test]
    fn gives_up_on_a_harness_that_never_lists_its_models() {
        use crate::testing::stub_harness::{StubHarness, pull};

        let stub = StubHarness::new(pull()).silent_of_models();
        let f = crate::testing::agents::stubbed(&stub);
        let run = crate::commands::Commands::new(crate::env::Env::default());
        let asked = crate::testing::paused().block_on(async {
            let start = tokio::time::Instant::now();
            let asked = f.agents.models(HarnessId::ClaudeCode, &run).await;
            (asked, start.elapsed().as_secs())
        });
        assert_eq!(
            asked,
            (
                Err(AgentError::Unavailable(
                    "claude-code didn't list its models in 10 seconds".to_owned()
                )),
                10
            )
        );
    }

    #[test]
    fn answers_each_failure_with_its_status_and_code() {
        let stands = |why| AgentError::Closing {
            why: Box::new(why),
            stays: Stays::Answers,
        };
        let limit = crate::budget::TerminalLimit {
            message: "4 terminals are open".to_owned(),
            open: 4,
            host: false,
        };
        let answered = [
            AgentError::Invalid("x".to_owned()),
            AgentError::Unsupported("x".to_owned()),
            AgentError::Limit(limit),
            AgentError::Idempotency("k".to_owned()),
            AgentError::NameTaken("lead".to_owned()),
            AgentError::LaunchFailed {
                agent: "agent_1".to_owned(),
                why: "x".to_owned(),
            },
            AgentError::HarnessRefused("x".to_owned()),
            AgentError::Unavailable("x".to_owned()),
            AgentError::Internal("x".to_owned()),
            AgentError::Unknown("x".to_owned()),
            AgentError::Conflict("x".to_owned()),
            AgentError::Stale {
                id: "x".to_owned(),
                generation: None,
            },
            AgentError::ServerUnconfirmed("x".to_owned()),
            AgentError::NotResumable("x".to_owned()),
            AgentError::SessionTaken("x".to_owned()),
            AgentError::NeedsRestart("x".to_owned()),
            AgentError::LauncherChanged("x".to_owned()),
            AgentError::AtWork("x".to_owned()),
            AgentError::Shells(ShellError::Busy {
                message: "vim is running in agent x's shells".to_owned(),
                busy: Vec::new(),
            }),
            AgentError::Shells(ShellError::Unavailable("x".to_owned())),
            AgentError::Shells(ShellError::Conflict("x".to_owned())),
            stands(AgentError::NeedsRestart("x".to_owned())),
            stands(AgentError::Unavailable("x".to_owned())),
        ]
        .map(|err| {
            let response = refusal(&err);
            let status = response.status().as_u16();
            let body = crate::testing::runtime()
                .block_on(axum::body::to_bytes(response.into_body(), 4096))
                .unwrap();
            let code = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|json| json["error"].as_str().map(str::to_owned));
            (status, code)
        });
        let code = |c: &str| Some(c.to_owned());
        assert_eq!(
            answered,
            [
                (400, code("invalid_request")),
                (422, code("unsupported")),
                (409, code("terminal_limit")),
                (409, code("conflict")),
                (409, code("conflict")),
                (502, code("launch_failed")),
                (502, code("launch_failed")),
                (503, code("unavailable")),
                (500, None),
                (404, code("not_found")),
                (409, code("conflict")),
                (409, code("stale_generation")),
                (409, code("server_unconfirmed")),
                (409, code("not_resumable")),
                (409, code("not_resumable")),
                (409, code("needs_restart")),
                (409, code("launcher_changed")),
                (409, code("busy")),
                (409, code("busy")),
                (503, code("unavailable")),
                (409, code("conflict")),
                (409, code("needs_restart")),
                (503, code("unavailable")),
            ]
        );
    }
}
