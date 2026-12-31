//! Agents whose session is on another computer's opencode, which a launcher's own command finds:
//! what is there to start on, and what a start there settles before anything is recorded.

use std::sync::Arc;

use bazhen_harness::{Ask, ELSEWHERE, LaunchError, Looked, Offered, Seen, ServerId};
use bazhen_protocol::agents::{
    ConnectState, HarnessModel, LaunchAgentRequest, LauncherConnection, PermissionMode,
    RemoteSession, RemoteSessionsResponse, RemoteWork,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{Effort, LauncherName, ModelName, NameOrNone};

use super::prompts::Composed;
use super::{AgentError, Agents, Settled, Through, check_launcher_shown, reader};
use crate::failure::failure_detail;
use crate::kept_program;
use crate::launchers::Found;

/// How many names a refusal lists of those there are.
const NAMED: usize = 20;

/// What a list of the sessions there is asked with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Words their titles have.
    pub search: Option<String>,
    /// The launcher's digest as the person asking was shown it.
    pub digest: Option<String>,
}

/// `all` in a sentence, or how many more there are than it names.
fn named(all: &[String]) -> String {
    let some = all.iter().take(NAMED).cloned().collect::<Vec<_>>();
    match all.len().saturating_sub(NAMED) {
        0 => some.join(", "),
        more => format!("{} and {more} more", some.join(", ")),
    }
}

/// Refuses what a start through the launcher `name` can't be asked for: what the settings there
/// decide, and what only a new session has.
fn check_asked(name: &LauncherName, req: &LaunchAgentRequest) -> Result<(), AgentError> {
    let remote = req.remote.clone().unwrap_or_default();
    let why = if req.permission_mode.is_some() {
        "takes no permission mode: the settings there decide what it may do unasked"
    } else if req.compact_window_tokens.is_some() {
        "takes no size to shorten its memory at: the settings there decide it"
    } else if req.session.is_some() {
        "goes on with a session there, which remote.session names, not with a past one here"
    } else if remote
        .folder
        .as_ref()
        .is_some_and(|folder| folder.contains(char::is_control))
    {
        "works in a folder whose path is one plain line"
    } else if remote.session.is_some() && remote.folder.is_some() {
        "goes on with a session in that session's own folder: name one or the other"
    } else if remote.session.is_some() && (req.model.is_some() || req.effort.is_some()) {
        "goes on with a session on that session's own model: change it on its own screen"
    } else {
        return Ok(());
    };
    Err(AgentError::Invalid(format!(
        "an agent through {name} {why}"
    )))
}

/// The folder a new session is to be in, of those `looked` found: the one `asked`, else the one
/// repository there is.
fn folder(
    name: &LauncherName,
    asked: Option<String>,
    looked: &Looked,
) -> Result<String, AgentError> {
    let refused = |why: String| {
        Err(AgentError::Invalid(format!(
            "say which folder of its computer an agent through {name} works in, with --dir: {why}"
        )))
    };
    match (asked, looked.repositories.as_slice()) {
        (Some(asked), _) => Ok(asked),
        (None, [one]) => Ok(one.clone()),
        (None, []) => refused("no session there is in a repository yet".to_owned()),
        (None, several) => refused(format!("its sessions are in {}", named(several))),
    }
}

/// Refuses a `model` that isn't among the `offered` ones, or an `effort` that one doesn't take.
fn check_model(
    name: &LauncherName,
    model: &ModelName,
    effort: Option<&str>,
    offered: &[Offered],
) -> Result<(), AgentError> {
    let refused = |why: String| Err(AgentError::Invalid(format!("the computer of {name} {why}")));
    let Some(found) = offered.iter().find(|one| one.name == model.as_str()) else {
        let names: Vec<String> = offered.iter().map(|one| one.name.clone()).collect();
        return refused(match names.as_slice() {
            [] => format!("offers no models, so not {model}"),
            names => format!("doesn't offer {model}; it offers {}", named(names)),
        });
    };
    match effort {
        Some(effort) if !found.efforts.iter().any(|one| one == effort) => {
            refused(match found.efforts.as_slice() {
                [] => format!("offers {model} with no choice of effort"),
                efforts => format!("offers {model} at {}, not {effort}", named(efforts)),
            })
        }
        _ => Ok(()),
    }
}

/// Whether an agent in permission mode `own` may see what is on another computer and start agents
/// there: what they do there is by the settings there, which nothing here can hold to a mode.
pub(super) fn may_go(own: Option<PermissionMode>) -> bool {
    own == Some(PermissionMode::Auto)
}

/// Why an agent `by`, in mode `own`, may not.
pub(super) fn held_here(by: &AgentId, own: Option<PermissionMode>) -> AgentError {
    let runs = own.map_or_else(
        || "was started in no permission mode".to_owned(),
        |own| format!("runs in permission mode {}", own.as_str()),
    );
    AgentError::Invalid(format!(
        "{by} {runs}, and only an agent in auto may list or start sessions on another computer"
    ))
}

/// Why nothing was found on the computer of the launcher `name`, whose way a person can have opened,
/// which stands at `connection`: for one who can, or for an agent, which can't.
fn not_connected(
    name: &LauncherName,
    connection: &LauncherConnection,
    why: &str,
    to_person: bool,
) -> AgentError {
    let ask = format!(
        " Connecting it may start its computer, so a person does that: ask them to press Connect \
         where they start an agent through {name}, or to run bazhen agents connect {name}."
    );
    AgentError::NotConnected(match connection.state {
        ConnectState::Connecting => format!(
            "{name} is connecting, for {}. Try again once it is connected",
            connection.lasting()
        ),
        _ if to_person => format!("{name} isn't connected. {}", sentence(&failure_detail(why))),
        _ => format!(
            "{name} isn't connected.{ask} {}",
            sentence(&failure_detail(why))
        ),
    })
}

/// `words` with a capital first, to stand after a full stop.
fn sentence(words: &str) -> String {
    let mut rest = words.chars();
    let first = rest.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(rest).collect()
}

/// A model `offered` there, as a form lists it; none for one whose name a launch couldn't give.
fn as_listed(offered: Offered) -> Option<HarnessModel> {
    let efforts = offered.efforts.iter();
    Some(HarnessModel {
        id: ModelName::parse(&offered.name)?,
        name: offered.name,
        description: None,
        efforts: efforts.filter_map(|effort| Effort::parse(effort)).collect(),
    })
}

impl Agents {
    /// The permission mode the agent `by` was launched in, none where none was recorded.
    pub(super) async fn mode_of(&self, by: &AgentId) -> Result<Option<PermissionMode>, AgentError> {
        let (store, id) = (self.deps.store.clone(), by.clone());
        let launch = self
            .deps
            .tracker
            .spawn_blocking(move || -> Result<_, AgentError> {
                Ok(store.reader()?.reads().agent_launch(id.as_str())?)
            })
            .await
            .map_err(|err| {
                AgentError::Internal(format!(
                    "a launcher's permission mode's read {}",
                    crate::joined::ended(&err)
                ))
            })??;
        let launch = launch.ok_or_else(|| AgentError::Unknown(by.as_str().to_owned()))?;
        Ok(launch.permission_mode)
    }

    /// Refuses to run the command of the launcher `found` for one who may not: an agent that isn't
    /// in auto, or a person who wasn't `shown` it as it is.
    async fn may_run(
        &self,
        found: &Found,
        by: Option<&AgentId>,
        shown: Option<&str>,
    ) -> Result<(), AgentError> {
        if let Some(by) = by {
            let own = self.mode_of(by).await?;
            return if may_go(own) {
                Ok(())
            } else {
                Err(held_here(by, own))
            };
        }
        let through = Through::of(found, shown);
        self.write(move |w| check_launcher_shown(w.reads(), &through))
            .await
    }

    /// What `ask` finds on the computer of the launcher `found`. Nothing of it is logged.
    async fn look(
        &self,
        found: &Found,
        ask: &Ask,
        by: Option<&AgentId>,
    ) -> Result<Looked, AgentError> {
        let server = ServerId::of(ELSEWHERE, Some(found.name.clone()));
        let harness = self.harness_at(&server)?;
        let looked = harness.look(ask, self.deps.run.as_ref()).await;
        looked.map_err(|err| {
            let name = &found.name;
            if let (LaunchError::Unavailable(why), Some(_)) = (&err, &found.launcher.connect) {
                let connection = self.connects.of(&found.digest);
                return not_connected(name, &connection, why, by.is_none());
            }
            AgentError::Unavailable(match err {
                LaunchError::Refused(why) => {
                    format!("reached {name}, but {}", failure_detail(&why))
                }
                LaunchError::Missing(fact) => kept_program::missing(&fact, reader(by.is_none())),
                LaunchError::Unavailable(why) | LaunchError::Unloading(why) => {
                    format!("couldn't reach {name}. {}", sentence(&failure_detail(&why)))
                }
            })
        })
    }

    /// Has the way to the computer of the launcher `name` opened, for a person who was `shown` the
    /// launcher, or joins them to one who does so already. It may start that computer, so nothing
    /// else leads here: neither a look nor a start.
    ///
    /// # Errors
    ///
    /// No such launcher, or one that isn't as they were `shown` it.
    pub async fn connect(
        &self,
        name: &LauncherName,
        shown: &str,
    ) -> Result<LauncherConnection, AgentError> {
        let found = self.in_force().launchers.elsewhere(name);
        let found = found.map_err(AgentError::Invalid)?;
        self.may_run(&found, None, Some(shown)).await?;
        let command = found.launcher.connect.ok_or_else(|| {
            AgentError::Invalid(format!(
                "config.toml gives the launcher {name} no connect, the command that would open \
                 the way to its computer"
            ))
        })?;
        let server = ServerId::of(ELSEWHERE, Some(found.name));
        self.harness_at(&server)?;
        let (harnesses, run) = (Arc::clone(&self.deps.harnesses), Arc::clone(&self.deps.run));
        self.connects.begin(&found.digest, async move {
            let gone = || "its harness isn't served".to_owned();
            let harness = harnesses.at(&server).ok_or_else(gone)?;
            let connected = harness.connect(&command, run.as_ref()).await;
            connected.map_err(|err| match err {
                LaunchError::Missing(fact) => kept_program::missing(&fact, reader(true)),
                LaunchError::Refused(why)
                | LaunchError::Unavailable(why)
                | LaunchError::Unloading(why) => sentence(&failure_detail(&why)),
            })
        });
        Ok(self.connects.of(&found.digest))
    }

    /// How the way to the computer of the launcher `name` goes that a person last had opened.
    ///
    /// # Errors
    ///
    /// No such launcher, or none whose way was opened.
    pub fn connection(&self, name: &LauncherName) -> Result<LauncherConnection, AgentError> {
        let found = self.in_force().launchers.elsewhere(name);
        let found = found.map_err(AgentError::Invalid)?;
        Ok(self.connects.of(&found.digest))
    }

    /// The sessions on the computer of the launcher `name`, each with the agent on it, if one is.
    ///
    /// # Errors
    ///
    /// No such launcher, no way to its computer, or what that computer answered instead.
    pub async fn remote_sessions(
        &self,
        name: &LauncherName,
        by: Option<&AgentId>,
        listing: Listing,
    ) -> Result<RemoteSessionsResponse, AgentError> {
        let found = self.in_force().launchers.elsewhere(name);
        let found = found.map_err(AgentError::Invalid)?;
        self.may_run(&found, by, listing.digest.as_deref()).await?;
        let ask = Ask {
            server: found.launcher.command.clone(),
            search: listing.search,
            session: None,
            models: false,
            folder: None,
        };
        let looked = self.look(&found, &ask, by).await?;
        let sessions = self.held(looked.sessions).await?;
        Ok(RemoteSessionsResponse {
            on: looked.on,
            sessions,
            repositories: looked.repositories,
        })
    }

    /// The models a new session may start on in `folder` on the computer of the launcher `name`,
    /// for a person who was `shown` it. A folder that isn't there is refused in words.
    ///
    /// # Errors
    ///
    /// As [`Agents::remote_sessions`], or a launcher that isn't as they were `shown` it.
    pub async fn remote_models(
        &self,
        name: &LauncherName,
        folder: String,
        shown: Option<&str>,
    ) -> Result<Vec<HarnessModel>, AgentError> {
        let found = self.in_force().launchers.elsewhere(name);
        let found = found.map_err(AgentError::Invalid)?;
        self.may_run(&found, None, shown).await?;
        let ask = Ask {
            server: found.launcher.command.clone(),
            search: None,
            session: None,
            models: true,
            folder: Some(folder),
        };
        let looked = self.look(&found, &ask, None).await?;
        let models = looked.models.unwrap_or_default().into_iter();
        Ok(models.filter_map(as_listed).collect())
    }

    /// `seen`, each with the agent on it.
    async fn held(&self, seen: Vec<Seen>) -> Result<Vec<RemoteSession>, AgentError> {
        let read = self.deps.store.run(move |store| {
            let reads = store.reads();
            seen.into_iter()
                .map(|one| {
                    let on = reads.holders_of(ELSEWHERE.session_kind(), &one.id)?;
                    Ok(RemoteSession {
                        held_by: on.first().and_then(|id| AgentId::parse(id)),
                        updated_at: bazhen_store::iso_ms(
                            i64::try_from(one.updated).unwrap_or(i64::MAX),
                        ),
                        id: one.id,
                        title: one.title,
                        folder: one.folder,
                        working: one.working,
                    })
                })
                .collect::<rusqlite::Result<_>>()
        });
        Ok(read.await??)
    }

    /// Settles where on the computer of the launcher `found` the agent `req` asks for works, and
    /// on what model, having looked there. Nothing is recorded, so a start that can't go on is
    /// refused with nothing left of it.
    pub(super) async fn settle_elsewhere(
        &self,
        req: &LaunchAgentRequest,
        by: Option<&AgentId>,
        found: &Found,
    ) -> Result<Settled, AgentError> {
        let name = &found.name;
        check_asked(name, req)?;
        if let Some(unfound) = self.in_force().launchers.unfound(ELSEWHERE) {
            return Err(AgentError::Unavailable(unfound.told(by.is_none())));
        }
        self.may_run(found, by, req.launcher_digest.as_deref())
            .await?;
        let start = req.remote.clone().unwrap_or_default();
        let new = start.session.is_none();
        let (model, effort) = if new {
            found.starts_on(req.model.as_ref(), req.effort.as_ref())
        } else {
            (None, None)
        };
        if effort.is_some() && model.is_none() {
            let harness = self.harness_at(&ServerId::own(ELSEWHERE))?;
            harness.lone_effort().map_err(AgentError::Invalid)?;
        }
        let ask = Ask {
            server: found.launcher.command.clone(),
            search: None,
            session: start.session.clone(),
            models: model.is_some(),
            folder: start.folder.clone(),
        };
        let looked = self.look(found, &ask, by).await?;
        let folder = match (&start.session, &looked.session) {
            (Some(_), Some(there)) => there.folder.clone(),
            (Some(id), None) => {
                return Err(AgentError::NoSession(format!(
                    "the computer of {name} has no session {id}: bazhen agents sessions {name} \
                     lists those it has"
                )));
            }
            (None, _) => folder(name, start.folder, &looked)?,
        };
        if let Some(model) = &model {
            let offered = looked.models.as_deref().unwrap_or_default();
            let effort = effort.as_ref().map(Effort::as_str);
            check_model(name, model, effort, offered)?;
        }
        // It is in no folder here, so for a person none says its project either.
        let nowhere = by.is_none().then_some(NameOrNone::None);
        let cwd = self.deps.home.clone();
        let project = req.project.clone().or(nowhere);
        Ok(Settled {
            project: self.project(project, by, &cwd).await?,
            cwd,
            worktree: None,
            folder: None,
            // The settings there are what it is told.
            prompt: Composed::given(""),
            compact_window_tokens: None,
            model,
            effort,
            // Checked above, against what the other computer lists.
            effort_unchecked: false,
            remote: Some(RemoteWork {
                folder,
                on: looked.on,
                session: start.session,
            }),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
