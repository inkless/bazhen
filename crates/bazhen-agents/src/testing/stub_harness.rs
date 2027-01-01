//! A harness of the test's own, independent of any harness id, which records each call: the
//! daemon drives it as it drives any, so a test under each id in turn proves the daemon asks the
//! harness rather than naming one.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_harness::{
    AgentRef, Answer, Ask, BoxFuture, Capabilities, ChannelPort, Evidence, Harness, HarnessDoctor,
    Harnesses, IngestContext, Ingested, LaunchError, LaunchRequest, LaunchSpec, Listen, Looked,
    MailRefusal, Model, ModelInUse, Outgoing, PastSession, Pending, PushPort, Pushed, Report,
    Resolution, RunPort, Session, SessionRef, SkillFolders,
};
use bazhen_protocol::agents::{ExternalRef, ExternalRefKind, HarnessId};
use bazhen_protocol::names::{Effort, ModelName};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::UnaskedVerb;

/// What the stub's TUI starts with, which only it could give.
pub(crate) const STUB_ARGV: [&str; 2] = ["stub-tui", "--fresh"];
/// What its TUI starts on a copy of a past session with, before the session it copies.
pub(crate) const STUB_FORK_ARGV: [&str; 2] = ["stub-tui", "--fork"];
/// The session a copy of a past one is.
pub(crate) const STUB_FORKED: &str = "0f0f0f0f-0000-4000-8000-000000000001";
/// What its TUI starts again with, before the session it resumes.
pub(crate) const STUB_RESUME_ARGV: [&str; 2] = ["stub-tui", "--resume"];
/// The session its launch makes.
pub(crate) const STUB_SESSION: &str = "stub-session-1";

const THEMES: [TuiTheme; 1] = [TuiTheme::Dark];

/// The stub, with what each call it has had was given.
#[derive(Debug, Clone)]
pub struct StubHarness {
    caps: Capabilities,
    /// The kind of ref its sessions are bound by, where a test names one; else the one of the
    /// harness it is served as.
    session_kind: Option<ExternalRefKind>,
    /// Each launch's request, in order.
    pub launches: Arc<Mutex<Vec<LaunchRequest>>>,
    /// What each question of whether an agent listens was asked with, in order.
    pub(crate) listens: Arc<Mutex<Vec<Listen>>>,
    /// Each resume's request, with the session it resumed, in order.
    pub(crate) resumes_asked: Arc<Mutex<Vec<(LaunchRequest, ExternalRef)>>>,
    /// Each fork's request, with the past session it copied, in order.
    pub(crate) forks: Arc<Mutex<Vec<(LaunchRequest, String)>>>,
    /// The past sessions it lists for any folder.
    past: Vec<PastSession>,
    /// Reports when a delayed list starts waiting and how it ends.
    pub(crate) listing: Option<tokio::sync::mpsc::UnboundedSender<&'static str>>,
    /// Each folder its past sessions were asked for, in order.
    pub(crate) pasts_asked: Arc<Mutex<Vec<String>>>,
    /// What it answers when asked for its models, if it ever does: `opus`, which takes low and high,
    /// where a test says nothing.
    offers: Option<Result<Vec<Model>, LaunchError>>,
    /// Why it takes no effort without a model, if it takes none.
    lone_effort: Option<String>,
    /// What a look at another computer finds: nothing it can reach, where a test says nothing.
    finds: Result<Looked, LaunchError>,
    /// Each look it was asked for, in order.
    pub(crate) looks: Arc<Mutex<Vec<Ask>>>,
    /// Each command it was asked to open a way with, in order.
    pub(crate) connects: Arc<Mutex<Vec<Vec<String>>>>,
    /// How the next way it opens ends, once a test says so; else at once, and well.
    way: Arc<Mutex<Option<Opens>>>,
    /// What each launch is refused with, if it is.
    refusal: Option<LaunchError>,
    /// What each resume is refused with, if it is.
    resume_refusal: Option<LaunchError>,
    /// What it says of whether any session resumes.
    resumes: bool,
    /// What it says of whether a session is one agent's at a time.
    held_alone: bool,
    /// The model it says each session it starts is on, if it says one.
    model: Option<ModelInUse>,
    /// Why it takes no mail for any agent, if it takes none.
    mail_refusal: Option<String>,
    /// Whether it starts with the person's skills.
    pub(crate) takes_skills: bool,
    /// What each push answers, in turn; past the last, `NotNow`.
    pushed: Arc<Mutex<VecDeque<Pushed>>>,
    /// Each push it was handed, in order, with when, on the runtime's clock.
    pub pushes: Arc<Mutex<Vec<StubPush>>>,
    /// What the next push waits on before it answers, while a test holds it.
    gate: Arc<Mutex<Option<tokio::sync::oneshot::Receiver<()>>>>,
}

/// How a way that is being opened ends.
type Opens = tokio::sync::oneshot::Receiver<Result<(), LaunchError>>;

/// A message handed to the stub to push.
#[derive(Clone, PartialEq, Eq)]
pub struct StubPush {
    pub(crate) message_id: String,
    pub body: String,
    pub(crate) session: Option<String>,
    pub(crate) at: tokio::time::Instant,
}

impl std::fmt::Debug for StubPush {
    /// Its body's length, not its words, as mail's are shown.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StubPush")
            .field("message_id", &self.message_id)
            .field("body_len", &self.body.len())
            .field("session", &self.session)
            .field("at", &self.at)
            .finish()
    }
}

/// The models a stub offers: each by its id, with the efforts it takes.
pub(crate) fn stub_models(offered: &[(&str, &[&str])]) -> Vec<Model> {
    let model = |(id, efforts): &(&str, &[&str])| {
        Some(Model {
            id: ModelName::parse(id)?,
            name: (*id).to_owned(),
            description: None,
            efforts: efforts.iter().filter_map(|e| Effort::parse(e)).collect(),
        })
    };
    offered.iter().filter_map(model).collect()
}

impl StubHarness {
    /// A stub that can do what `caps` says, launching each agent at once.
    pub fn new(caps: Capabilities) -> Self {
        Self {
            caps,
            session_kind: None,
            launches: Arc::default(),
            resumes_asked: Arc::default(),
            forks: Arc::default(),
            past: Vec::new(),
            listing: None,
            offers: Some(Ok(stub_models(&[("opus", &["low", "high"])]))),
            lone_effort: None,
            finds: Err(LaunchError::Unavailable("nobody answers".to_owned())),
            looks: Arc::default(),
            connects: Arc::default(),
            way: Arc::default(),
            pasts_asked: Arc::default(),
            refusal: None,
            resume_refusal: None,
            resumes: false,
            held_alone: false,
            model: None,
            mail_refusal: None,
            takes_skills: true,
            pushed: Arc::default(),
            pushes: Arc::default(),
            gate: Arc::default(),
            listens: Arc::default(),
        }
    }

    /// What ends the next way it opens.
    #[cfg(test)]
    pub(crate) fn opening(&self) -> tokio::sync::oneshot::Sender<Result<(), LaunchError>> {
        let (end, ends) = tokio::sync::oneshot::channel();
        *self.way.lock().unwrap_or_else(PoisonError::into_inner) = Some(ends);
        end
    }

    /// The same, listing `past` as any folder's past sessions.
    #[must_use]
    pub fn with_past(self, past: Vec<PastSession>) -> Self {
        Self { past, ..self }
    }

    /// The same, unable to say what its models are.
    #[must_use]
    pub fn signed_out(self) -> Self {
        let why = LaunchError::Unavailable("it is signed out".to_owned());
        Self {
            offers: Some(Err(why)),
            ..self
        }
    }

    /// The same, answering `offers` when asked for its models.
    #[must_use]
    pub fn offering(self, offers: Result<Vec<Model>, LaunchError>) -> Self {
        Self {
            offers: Some(offers),
            ..self
        }
    }

    /// The same, finding `finds` on another computer.
    #[cfg(test)]
    pub(crate) fn finding(self, finds: Result<Looked, LaunchError>) -> Self {
        Self { finds, ..self }
    }

    /// The same, taking an effort only with a model, for the reason `why`.
    #[cfg(test)]
    pub(crate) fn pairing_efforts(self, why: &str) -> Self {
        Self {
            lone_effort: Some(why.to_owned()),
            ..self
        }
    }

    /// The same, never answering when asked for its models.
    #[must_use]
    pub fn silent_of_models(self) -> Self {
        Self {
            offers: None,
            ..self
        }
    }

    /// The same, binding its sessions by `kind` whatever harness it is served as.
    #[cfg(test)]
    pub(crate) fn binding(self, kind: ExternalRefKind) -> Self {
        Self {
            session_kind: Some(kind),
            ..self
        }
    }

    /// The same, saying each session it starts is on `model`, at the effort high.
    #[cfg(test)]
    pub(crate) fn on_model(self, model: &str) -> Self {
        Self {
            model: Some(ModelInUse {
                name: model.to_owned(),
                effort: Effort::parse("high"),
            }),
            ..self
        }
    }

    /// The same, saying every session resumes.
    #[must_use]
    pub fn resuming(self) -> Self {
        Self {
            resumes: true,
            ..self
        }
    }

    /// The same, saying a session is one agent's at a time.
    #[must_use]
    pub fn held_alone(self) -> Self {
        Self {
            held_alone: true,
            ..self
        }
    }

    /// The same, refusing every resume with `refusal`, but no launch.
    #[cfg(test)]
    pub(crate) fn refusing_resumes(self, refusal: LaunchError) -> Self {
        Self {
            resume_refusal: Some(refusal),
            ..self
        }
    }

    /// The same, taking no mail for any agent, for `reason`.
    #[must_use]
    pub fn refusing_mail(mut self, reason: &str) -> Self {
        self.mail_refusal = Some(reason.to_owned());
        self
    }

    /// The same, answering its pushes with `answers` in turn.
    #[must_use]
    pub fn pushing(self, answers: impl IntoIterator<Item = Pushed>) -> Self {
        self.pushed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(answers);
        self
    }

    /// Holds the next push open until what this answers is sent or dropped.
    #[cfg(test)]
    pub(crate) fn holding_push(&self) -> tokio::sync::oneshot::Sender<()> {
        let (open, gate) = tokio::sync::oneshot::channel();
        *self.gate.lock().unwrap_or_else(PoisonError::into_inner) = Some(gate);
        open
    }

    /// The same, refusing every launch with `refusal`.
    #[cfg(test)]
    pub(crate) fn refusing(refusal: LaunchError) -> Self {
        Self {
            refusal: Some(refusal),
            ..Self::new(pull())
        }
    }

    /// The kind of ref its sessions are bound by: a stub not served as a harness binds them as
    /// the first harness does.
    fn session_kind(&self) -> ExternalRefKind {
        let [first, ..] = HarnessId::ALL;
        self.session_kind.unwrap_or_else(|| first.session_kind())
    }

    /// Harnesses serving the stub alone, as `id`, its sessions bound as `id`'s are.
    pub fn served_as(&self, id: HarnessId) -> Harnesses {
        let stub = Self {
            session_kind: Some(self.session_kind.unwrap_or_else(|| id.session_kind())),
            ..self.clone()
        };
        Harnesses::new(vec![(id, Box::new(stub))])
    }
}

/// What a harness whose hooks take mail can do.
pub fn pull() -> Capabilities {
    use bazhen_harness::{ActivitySource, Delivery, ReadySource};
    Capabilities {
        delivery: Delivery::Pull,
        folds: true,
        wakes_after: std::time::Duration::ZERO,
        approvals: true,
        activity: ActivitySource::Hooks,
        ready: ReadySource::Hooks,
    }
}

/// The harnesses this build serves, over a world that answers nothing and names each session
/// `session-1`.
pub fn production_for_test() -> Harnesses {
    bazhen_harness::production(deps_for_test())
}

/// The same, with a `bazhen` beside the daemon for a harness to run.
pub fn production_with_cli_for_test() -> Harnesses {
    bazhen_harness::production(bazhen_harness::HarnessDeps {
        agent_cli: Some("/opt/bazhen".to_owned()),
        real_path: Arc::new(|path| (path == "/opt/bazhen").then(|| path.to_owned())),
        ..deps_for_test()
    })
}

/// Codex on the server a launcher's command starts, over the same world, for the launcher `name`.
#[cfg(test)]
pub(crate) fn codex_through_for_test(name: &str) -> Box<dyn Harness> {
    let name = bazhen_protocol::names::LauncherName::parse(name).unwrap();
    let command = vec!["wrapper".to_owned()];
    bazhen_harness::through(&deps_for_test(), HarnessId::Codex, name, command).unwrap()
}

fn deps_for_test() -> bazhen_harness::HarnessDeps {
    bazhen_harness::HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: "/home/u".to_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|_| None),
        agent_cli: None,
    }
}

fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, T> {
    Box::pin(std::future::ready(value))
}

impl Harness for StubHarness {
    fn capabilities(&self) -> Capabilities {
        self.caps
    }

    fn themes(&self) -> &'static [TuiTheme] {
        &THEMES
    }

    fn verbs(&self) -> Vec<UnaskedVerb> {
        vec![UnaskedVerb {
            verb: "stub go".to_owned(),
            read_only: false,
        }]
    }

    fn takes_skills<'a>(
        &'a self,
        _folders: &'a SkillFolders,
        _through_launcher: bool,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, bool> {
        ready(self.takes_skills)
    }

    fn opening(&self) -> Option<String> {
        Some("The stub says so.".to_owned())
    }

    fn launch<'a>(
        &'a self,
        request: &'a LaunchRequest,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        self.launches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request.clone());
        if let Some(refusal) = &self.refusal {
            return ready(Err(refusal.clone()));
        }
        // On another computer it knows of no session until that is made.
        let session = match &request.remote {
            Some(work) => work.session.clone(),
            None => Some(STUB_SESSION.to_owned()),
        };
        ready(Ok(LaunchSpec {
            argv: STUB_ARGV.map(str::to_owned).to_vec(),
            env: vec![("STUB_HOME".to_owned(), "/stub".to_owned())],
            // Whatever it was asked for, it draws for its one theme.
            theme: request.theme.map(|_| TuiTheme::Dark),
            session: session.map(|id| SessionRef {
                kind: self.session_kind(),
                id,
            }),
            model: self.model.clone(),
        }))
    }

    fn look<'a>(
        &'a self,
        ask: &'a Ask,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Looked, LaunchError>> {
        self.looks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ask.clone());
        ready(self.finds.clone())
    }

    fn connect<'a>(
        &'a self,
        command: &'a [String],
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<(), LaunchError>> {
        self.connects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(command.to_vec());
        let way = self
            .way
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        Box::pin(async move {
            let Some(way) = way else {
                return Ok(());
            };
            let ended = way.await;
            ended.unwrap_or_else(|_| Err(LaunchError::Unavailable("the test is over".to_owned())))
        })
    }

    fn past_sessions(
        &self,
        cwd: &str,
        _channel: Option<Arc<dyn ChannelPort>>,
    ) -> BoxFuture<'static, Result<Vec<PastSession>, LaunchError>> {
        self.pasts_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(cwd.to_owned());
        if let Some(events) = self.listing.clone() {
            struct Waiting(tokio::sync::mpsc::UnboundedSender<&'static str>);
            impl Drop for Waiting {
                fn drop(&mut self) {
                    let failed = std::thread::panicking();
                    let _ = self.0.send(if failed { "panic" } else { "dropped" });
                }
            }
            return Box::pin(async move {
                let waiting = Waiting(events);
                let _ = waiting.0.send("waiting");
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok(Vec::new())
            });
        }
        ready(Ok(self.past.clone()))
    }

    fn models<'a>(
        &'a self,
        _channel: Option<&'a dyn ChannelPort>,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Vec<Model>, LaunchError>> {
        match &self.offers {
            Some(offers) => ready(offers.clone()),
            None => Box::pin(std::future::pending()),
        }
    }

    fn lone_effort(&self) -> Result<(), String> {
        self.lone_effort.clone().map_or(Ok(()), Err)
    }

    /// Copies the past session it is given into [`STUB_FORKED`], on the TUI's own flag.
    fn fork<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a str,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        self.forks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request.clone(), session.to_owned()));
        if let Some(refusal) = &self.refusal {
            return ready(Err(refusal.clone()));
        }
        let mut argv: Vec<String> = STUB_FORK_ARGV.map(str::to_owned).to_vec();
        argv.push(session.to_owned());
        ready(Ok(LaunchSpec {
            argv,
            env: vec![("STUB_HOME".to_owned(), "/stub".to_owned())],
            theme: request.theme.map(|_| TuiTheme::Dark),
            session: Some(SessionRef {
                kind: self.session_kind(),
                id: STUB_FORKED.to_owned(),
            }),
            model: self.model.clone(),
        }))
    }

    /// Resumes the session it is given, where it says sessions resume, on the TUI's own flag.
    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        _channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>> {
        if !self.resumes {
            return None;
        }
        self.resumes_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((request.clone(), session.clone()));
        if let Some(refusal) = &self.resume_refusal {
            return Some(ready(Err(refusal.clone())));
        }
        let mut argv: Vec<String> = STUB_RESUME_ARGV.map(str::to_owned).to_vec();
        argv.push(session.id.clone());
        Some(ready(Ok(LaunchSpec {
            argv,
            env: vec![("STUB_HOME".to_owned(), "/stub".to_owned())],
            theme: request.theme.map(|_| TuiTheme::Dark),
            session: Some(SessionRef {
                kind: session.kind,
                id: session.id.clone(),
            }),
            model: self.model.clone(),
        })))
    }

    fn session_held_alone(&self) -> bool {
        self.held_alone
    }

    fn can_resume(&self, _evidence: &Evidence<'_>) -> bool {
        self.resumes
    }

    fn ingest(&self, _report: Report<'_>, _context: &IngestContext<'_>) -> Ingested {
        Ingested::nothing()
    }

    fn listening(&self, agent: &Listen) -> bool {
        self.listens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(*agent);
        false
    }

    fn not_ready_hint(&self) -> Option<&'static str> {
        Some("the stub never says it is up")
    }

    fn accepts_mail(&self, _agent: &AgentRef<'_>) -> Result<(), MailRefusal> {
        self.mail_refusal.as_ref().map_or(Ok(()), |reason| {
            Err(MailRefusal {
                reason: reason.clone(),
            })
        })
    }

    fn push<'a>(
        &'a self,
        mail: &'a Outgoing<'a>,
        _port: &'a dyn PushPort,
    ) -> BoxFuture<'a, Pushed> {
        self.pushes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(StubPush {
                message_id: mail.message_id.to_owned(),
                body: mail.body.to_owned(),
                session: mail.session.map(|s| s.id.clone()),
                at: tokio::time::Instant::now(),
            });
        let answer = self
            .pushed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        let gate = self
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        Box::pin(async move {
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            answer.unwrap_or(Pushed::NotNow)
        })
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
        ready(None)
    }
}
