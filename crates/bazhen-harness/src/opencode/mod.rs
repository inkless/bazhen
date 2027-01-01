//! opencode, on a server of each agent's own. What runs in the agent's terminal is the starter
//! (`bazhen opencode`, bazhen-opencode), which makes or opens the session, runs opencode's screen on
//! it, and reports as a hook does. This says what the starter is to do, and reads its reports.

mod asks;
mod background;
mod mail;
mod models;
mod remote;
mod rules;
#[cfg(test)]
mod tests;
mod usage;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bazhen_opencode::{Ask, Looked, Plan};
use bazhen_protocol::agent_events::ReadySign;
use bazhen_protocol::agents::{ActivityValue, ExternalRef, ExternalRefKind, HarnessId};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::UnaskedVerb;

use crate::claude_code::{AGENT_VERBS, APPROVAL_WAIT_MS};
use crate::js::Js;
use crate::{
    ActivitySource, AgentRef, Answer, BoxFuture, Capabilities, ChannelPort, Delivery, Evidence,
    Gate, Harness, HarnessActivity, HarnessDeps, HarnessDoctor, Held, HookOutput, IngestContext,
    Ingested, Keyed, LaunchError, LaunchRequest, LaunchSpec, LauncherFile, Listen, Lookup,
    MailRefusal, Model, Observed, Origin, Outgoing, PastSession, Pending, PushPort, Pushed,
    ReadySource, Reply, Report, Resolution, RunPort, Session, SessionRef, ToolKey, Waiting,
    own_program, there,
};

/// What an agent on opencode is told beside its instructions.
const ON_OPENCODE: &str = "A `bazhen` command with a `>` anywhere in it waits until your person \
    allows it. Write messages and tasks without that character.";

/// What a person is told of a session that the agent's mode and instructions don't hold in.
const LACKING: &str = "A session on its screen doesn't have this agent's mode and instructions yet. \
    Bazhen keeps trying. Until then your own opencode settings decide there, or the mode it had \
    before.";

/// opencode's screen asks its terminal for its colours, so it is shown on either.
const THEMES: [TuiTheme; 2] = [TuiTheme::Light, TuiTheme::Dark];

/// The title of a session whose agent has no name.
const UNNAMED: &str = "Bazhen agent";

pub(crate) struct Opencode {
    /// A new session id.
    new_session_id: Box<dyn Fn() -> String + Send + Sync>,
    /// The `bazhen` that is the starter.
    cli: Option<String>,
    real_path: Arc<Lookup>,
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

/// Why an effort alone is refused: a session keeps it only as part of its model.
const NO_MODEL: &str = "opencode takes an effort only with a model: name the model too";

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
            real_path: Arc::clone(&deps.real_path),
            hook: deps.hook_command.clone(),
            lock: format!("{data}/opencode/bazhen-start.lock"),
        }
    }

    fn starter(&self) -> Result<String, LaunchError> {
        let cli = self.cli.as_deref().ok_or_else(|| {
            LaunchError::Unavailable(
                "there is no `bazhen` beside the daemon to run opencode".into(),
            )
        })?;
        there(&*self.real_path, cli)?;
        Ok(cli.to_owned())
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
        let cli = self.starter()?;
        let model = request.model.as_ref();
        let model = model.map(|name| remote::model(name.as_str())).transpose()?;
        if request.effort.is_some() && model.is_none() {
            return Err(refused(NO_MODEL.to_owned()));
        }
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
            effort: request.effort.as_ref().map(|e| e.as_str().to_owned()),
            agent: rules::agent(request.permission_mode),
            instructions: request
                .instructions
                .as_ref()
                .map(|given| format!("{given}\n\n{ON_OPENCODE}")),
            hook: Some(self.hook.clone()),
            skills: request.skills.as_ref().map(|skills| skills.named.clone()),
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

/// What an agent whose starter tells `state` is doing. One that waits for a person is at work too.
/// One whose server is elsewhere and can't be reached may be doing anything there.
fn doing(state: &Js) -> HarnessActivity {
    let some = |what: &str| matches!(state.field(what), Some(Js::Array(all)) if !all.is_empty());
    let mut detail = None;
    let value = if let Some(why) = state.field("away").and_then(Js::as_str) {
        detail = Some(why.to_owned());
        ActivityValue::Unknown
    } else if some("permissions") {
        ActivityValue::NeedsApproval
    } else if some("forms") {
        ActivityValue::WaitingInput
    } else if some("lacking") {
        detail = Some(LACKING.to_owned());
        ActivityValue::WaitingInput
    } else if some("active") {
        ActivityValue::Working
    } else {
        ActivityValue::Idle
    };
    HarnessActivity {
        detail,
        ..HarnessActivity::of(value)
    }
}

/// The most requests of one agent elsewhere told of at once: how many there are is that server's to
/// say. The rest follow as these are answered.
const ASKS_MAX: usize = 20;

/// What an agent `elsewhere` waits for a person's answer to on its screen, as `state` names it. One
/// that can't be reached may wait for the same still, or not: that says nothing.
fn asks_on_screen(state: &Js, elsewhere: bool) -> Option<Observed> {
    if !elsewhere || state.field("away").is_some() {
        return None;
    }
    let all = |what: &str, summary: &'static str| {
        let ids = match state.field(what) {
            Some(Js::Array(ids)) => ids.as_slice(),
            _ => &[],
        };
        let ids: Vec<_> = ids.iter().filter_map(Js::as_str).collect();
        ids.into_iter().map(move |id| {
            let key = ToolKey {
                key: id.to_owned(),
                caller: None,
                prompt_id: None,
            };
            (key, summary.to_owned())
        })
    };
    let permissions = all("permissions", "It asks for permission");
    let asked = permissions.chain(all("forms", "It asks you a question"));
    Some(Observed::AskedOnScreen(asked.take(ASKS_MAX).collect()))
}

/// Where `state` says that the server of an agent `elsewhere` is: on this computer's own loopback, or
/// it isn't one a launcher's command may name.
fn seen_at(state: &Js, elsewhere: bool) -> Option<Observed> {
    let text = |name: &str| state.field(name).and_then(Js::as_str);
    let at = text("at").and_then(|at| at.parse::<SocketAddr>().ok());
    let at = at.filter(|at| at.ip().is_loopback());
    let folder = text("folder").filter(|folder| folder.starts_with('/'));
    let seen = at.zip(folder.map(str::to_owned));
    elsewhere.then_some(Observed::SeenAt(seen))
}

/// What says that an agent's session is there, and its screen with it.
fn began() -> Vec<Observed> {
    let sign = ReadySign::OpencodeStarter;
    vec![
        Observed::Ready { sign },
        Observed::SessionStarted { compacted: false },
    ]
}

/// The answer to a state, so the starter knows the daemon has it: the hook client prints nothing
/// when the daemon is gone.
fn taken() -> HookOutput {
    HookOutput {
        exit_code: 0,
        stdout: "taken".to_owned(),
        stderr: String::new(),
        carried: Vec::new(),
    }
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
            delivery: Delivery::Pull,
            folds: false,
            wakes_after: Duration::ZERO,
            approvals: true,
            activity: ActivitySource::Hooks,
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
        if let Some(work) = &request.remote {
            return now(self.joined(request, work, None));
        }
        // As opencode's own ids begin.
        now(self.spec(request, format!("ses_{}", (self.new_session_id)()), false))
    }

    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>> {
        let session = session.id.clone();
        Some(now(match &request.remote {
            Some(work) => self.joined(request, work, Some(session)),
            None => self.spec(request, session, true),
        }))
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
        Box::pin(async move {
            let program = own_program(HarnessId::Opencode).program;
            models::list(run, self.starter()?, program, &self.lock).await
        })
    }

    fn look<'a>(
        &'a self,
        ask: &'a Ask,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Looked, LaunchError>> {
        Box::pin(async move { remote::look(run, self.starter()?, ask).await })
    }

    fn connect<'a>(
        &'a self,
        command: &'a [String],
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<(), LaunchError>> {
        Box::pin(async move { remote::connect(run, self.starter()?, command).await })
    }

    /// Its start reads nothing but the starter's own plan.
    fn launcher_files(&self) -> Option<Vec<LauncherFile>> {
        Some(Vec::new())
    }

    fn lone_effort(&self) -> Result<(), String> {
        Err(NO_MODEL.to_owned())
    }

    /// A second past what the list itself may take, so its own failure is the one told.
    fn models_within(&self) -> Duration {
        models::ASKED_WITHIN + Duration::from_secs(1)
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
        let Some(said) = Js::parse(payload) else {
            return Ingested::nothing();
        };
        let Some(session) = said
            .field("session_id")
            .and_then(Js::as_str)
            .filter(|id| !id.is_empty())
            .map(|id| SessionRef {
                kind: ExternalRefKind::OpencodeSession,
                id: id.to_owned(),
            })
        else {
            return Ingested::nothing();
        };
        let (observed, reply, gate) = match event {
            "SessionStart" => (began(), Reply::Quiet, Gate::Owner),
            // A person may go over to another session on opencode's screen.
            "State" => {
                let started = match context.session {
                    // Its session is known only once it is made, and its start is told once: where
                    // that was lost, this says it.
                    None if context.elsewhere => began(),
                    Some(bound) if *bound != session => {
                        vec![Observed::SessionStarted { compacted: false }]
                    }
                    _ => Vec::new(),
                };
                let doing = Observed::Activity(doing(&said));
                // A message is delivered once the work it began is known.
                let facts = started.into_iter().chain([doing]);
                let facts = facts
                    .chain(background::left(&said))
                    .chain(usage::observed(&said));
                let facts = facts.chain(mail::taken(&said));
                let facts = facts
                    .chain(asks_on_screen(&said, context.elsewhere))
                    .chain(seen_at(&said, context.elsewhere))
                    .collect();
                (facts, Reply::Now(taken()), Gate::Owner)
            }
            "wait" => (Vec::new(), Reply::Hold(Held::Waiter), Gate::Owner),
            // One elsewhere never has the daemon, nor a program it asks, decide for it.
            "PermissionRequest" if context.elsewhere => return Ingested::nothing(),
            "PermissionRequest" => {
                let asked = asks::permission(&said, &session.id);
                let asked = asked.or_else(|| asks::question(&said, &session.id));
                let Some((key, asked)) = asked else {
                    return Ingested::nothing();
                };
                let held = Held::Approval {
                    key,
                    wait_ms: Some(APPROVAL_WAIT_MS),
                };
                (vec![asked], Reply::Hold(held), Gate::None)
            }
            _ => return Ingested::nothing(),
        };
        let of_agent = |fact| Keyed::agent(agent, gate, fact);
        Ingested {
            observed: observed.into_iter().map(of_agent).collect(),
            origin: Some(Origin {
                session: Some(session),
                transcript: None,
                subagent: None,
            }),
            reply,
            reply_gate: gate,
        }
    }

    fn listening(&self, agent: &Listen) -> bool {
        agent.hooks == Waiting::Waiter
    }

    fn not_ready_hint(&self) -> Option<&'static str> {
        Some("If opencode isn't on its screen, its terminal says why.")
    }

    fn accepts_mail(&self, _agent: &AgentRef<'_>) -> Result<(), MailRefusal> {
        Ok(())
    }

    fn push<'a>(
        &'a self,
        _mail: &'a Outgoing<'a>,
        _port: &'a dyn PushPort,
    ) -> BoxFuture<'a, Pushed> {
        now(Pushed::NotNow)
    }

    fn answer(&self, to: &Pending<'_>, with: Resolution<'_>) -> Answer {
        match (to, with) {
            (Pending::Waiter, Resolution::Mail(queued)) => Answer::Hook(mail::prompts(queued)),
            (Pending::Approval, Resolution::Decision(decision, reason)) => {
                Answer::Hook(asks::decided(decision, reason))
            }
            (Pending::Question { .. }, Resolution::Answers(given)) => {
                Answer::Hook(asks::answered(given))
            }
            (Pending::ServerRequest { .. }, _) => Answer::Unavailable,
            _ => Answer::Hook(HookOutput::quiet()),
        }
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
