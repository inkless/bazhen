//! opencode, on a server of each agent's own. What runs in the agent's terminal is the starter
//! (`bazhen opencode`, bazhen-opencode), which makes or opens the session, runs opencode's screen on
//! it, and reports as a hook does. This says what the starter is to do, and reads its reports.

mod models;
mod rules;
#[cfg(test)]
mod tests;

use bazhen_opencode::Plan;
use bazhen_protocol::agent_events::ReadySign;
use bazhen_protocol::agents::{ExternalRef, ExternalRefKind, HarnessId};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::UnaskedVerb;

use crate::claude_code::AGENT_VERBS;
use crate::js::Js;
use crate::{
    ActivitySource, AgentRef, Answer, BoxFuture, Capabilities, ChannelPort, Delivery, Evidence,
    Gate, Harness, HarnessDeps, HarnessDoctor, IngestContext, Ingested, Keyed, LaunchError,
    LaunchRequest, LaunchSpec, Listen, MailRefusal, Model, Observed, Origin, Outgoing, PastSession,
    Pending, PushPort, Pushed, ReadySource, Reply, Report, Resolution, RunPort, Session,
    SessionRef, own_program,
};

/// What an agent on opencode is told beside its instructions.
const ON_OPENCODE: &str = "A `bazhen` command with a `>` anywhere in it waits until your person \
    allows it. Write messages and tasks without that character.";

/// opencode's screen asks its terminal for its colours, so it is shown on either.
const THEMES: [TuiTheme; 2] = [TuiTheme::Light, TuiTheme::Dark];

/// The title of a session whose agent has no name.
const UNNAMED: &str = "Bazhen agent";

pub(crate) struct Opencode {
    /// A new session id.
    new_session_id: Box<dyn Fn() -> String + Send + Sync>,
    /// The `bazhen` that is the starter.
    cli: Option<String>,
    hook: String,
    /// The file opencode's servers start under the lock of, in the folder of its database: every
    /// Bazhen on that database takes the same one.
    lock: String,
}

impl std::fmt::Debug for Opencode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opencode")
            .field("lock", &self.lock)
            .finish_non_exhaustive()
    }
}

impl Opencode {
    pub(crate) fn new(
        deps: &HarnessDeps,
        new_session_id: Box<dyn Fn() -> String + Send + Sync>,
    ) -> Self {
        let data = (deps.user_env)("XDG_DATA_HOME")
            .filter(|folder| folder.starts_with('/'))
            .unwrap_or_else(|| format!("{}/.local/share", deps.home));
        Self {
            new_session_id,
            cli: deps.agent_cli.clone(),
            hook: deps.hook_command.clone(),
            lock: format!("{data}/opencode/bazhen-start.lock"),
        }
    }

    /// The start of `request` on `session`, which is there already where it is a `resume`.
    fn spec(
        &self,
        request: &LaunchRequest,
        session: String,
        resume: bool,
    ) -> Result<LaunchSpec, LaunchError> {
        request.fitting(HarnessId::Opencode)?;
        let refused = |why: String| LaunchError::Refused(why);
        let cli = self.cli.clone().ok_or_else(|| {
            LaunchError::Unavailable(
                "there is no `bazhen` beside the daemon to run opencode".into(),
            )
        })?;
        let model = request
            .model
            .as_ref()
            .map(|name| {
                bazhen_opencode::Model::parse(name.as_str()).ok_or_else(|| {
                    refused(format!(
                        "opencode has no model {}: it names each as <provider>/<model>",
                        name.as_str()
                    ))
                })
            })
            .transpose()?;
        let plan = Plan {
            program: own_program(HarnessId::Opencode).program.to_owned(),
            lock: self.lock.clone(),
            session: session.clone(),
            resume,
            title: request.name.clone().unwrap_or_else(|| UNNAMED.to_owned()),
            rules: Some(rules::of(
                request.permission_mode,
                request.folder.as_deref(),
            )),
            model,
            agent: rules::agent(request.permission_mode),
            instructions: request
                .instructions
                .as_ref()
                .map(|given| format!("{given}\n\n{ON_OPENCODE}")),
            hook: Some(self.hook.clone()),
        };
        let plan = serde_json::to_string(&plan).map_err(|err| refused(err.to_string()))?;
        Ok(LaunchSpec {
            argv: vec![cli, "opencode".to_owned(), plan],
            env: Vec::new(),
            theme: request.theme,
            session: Some(SessionRef {
                kind: ExternalRefKind::OpencodeSession,
                id: session,
            }),
            model: None,
        })
    }
}

/// `value`, ready at once: nothing here waits, since the starter does the work.
fn now<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(value))
}

fn no_past<T>() -> Result<T, LaunchError> {
    Err(LaunchError::Refused(
        "Bazhen can't start opencode from a past conversation yet".to_owned(),
    ))
}

impl Harness for Opencode {
    /// Its rules hold in every mode.
    fn verbs(&self) -> Vec<UnaskedVerb> {
        let verb = |verb: &str| UnaskedVerb {
            verb: verb.to_owned(),
            read_only: true,
        };
        AGENT_VERBS.map(verb).to_vec()
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            delivery: Delivery::None,
            approvals: false,
            activity: ActivitySource::None,
            ready: ReadySource::Hooks,
        }
    }

    fn themes(&self) -> &'static [TuiTheme] {
        &THEMES
    }

    fn launch<'a>(
        &'a self,
        request: &'a LaunchRequest,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        // As opencode's own ids begin.
        now(self.spec(request, format!("ses_{}", (self.new_session_id)()), false))
    }

    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>> {
        Some(now(self.spec(request, session.id.clone(), true)))
    }

    fn past_sessions<'a>(
        &'a self,
        _cwd: &'a str,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<Vec<PastSession>, LaunchError>> {
        now(no_past())
    }

    fn models<'a>(
        &'a self,
        _channel: Option<&'a dyn ChannelPort>,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Vec<Model>, LaunchError>> {
        Box::pin(models::list(run, &self.lock))
    }

    fn fork<'a>(
        &'a self,
        _request: &'a LaunchRequest,
        _session: &'a str,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        now(no_past())
    }

    /// The starter makes the session before anything is shown, so one an agent is bound to is
    /// there. One that is gone all the same is said so in the terminal.
    fn can_resume(&self, _evidence: &Evidence<'_>) -> bool {
        true
    }

    /// Two servers on one session each run its turns, and one breaks off the other's.
    fn session_held_alone(&self) -> bool {
        true
    }

    fn ingest(&self, report: Report<'_>, context: &IngestContext<'_>) -> Ingested {
        let (Report::Hook { event, payload }, Some(agent)) = (report, context.agent) else {
            return Ingested::nothing();
        };
        let Some(session) = (event == "SessionStart")
            .then(|| Js::parse(payload))
            .flatten()
            .and_then(|payload| Some(payload.field("session_id")?.as_str()?.to_owned()))
            .filter(|id| !id.is_empty())
        else {
            return Ingested::nothing();
        };
        let ready = Observed::Ready {
            sign: ReadySign::OpencodeStarter,
        };
        Ingested {
            observed: vec![Keyed::agent(agent, Gate::Owner, ready)],
            origin: Some(Origin {
                session: Some(SessionRef {
                    kind: ExternalRefKind::OpencodeSession,
                    id: session,
                }),
                transcript: None,
                subagent: None,
            }),
            reply: Reply::Quiet,
            reply_gate: Gate::None,
        }
    }

    fn listening(&self, _agent: &Listen) -> bool {
        false
    }

    fn not_ready_hint(&self) -> Option<&'static str> {
        Some("If opencode isn't on its screen, its terminal says why.")
    }

    fn accepts_mail(&self, _agent: &AgentRef<'_>) -> Result<(), MailRefusal> {
        Err(MailRefusal {
            reason: "Bazhen can't send messages to opencode agents yet".to_owned(),
        })
    }

    fn push<'a>(
        &'a self,
        _mail: &'a Outgoing<'a>,
        _port: &'a dyn PushPort,
    ) -> BoxFuture<'a, Pushed> {
        now(Pushed::NotNow)
    }

    fn answer(&self, _to: &Pending<'_>, _with: Resolution<'_>) -> Answer {
        Answer::Unavailable
    }

    fn session(&self) -> Option<Box<dyn Session>> {
        None
    }

    fn doctor<'a>(
        &'a self,
        _channel: Option<&'a dyn ChannelPort>,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Option<HarnessDoctor>> {
        now(None)
    }
}
