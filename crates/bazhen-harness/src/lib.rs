//! The harnesses Bazhen runs agents in, each behind one trait (foundation-design §11.1). A harness
//! is reached by its hooks, by its own server over a channel the daemon provides, or both. An
//! adapter never opens a socket or a process and never touches the store: it is handed ports,
//! reads the reports it is given, and says what they mean and how to answer them. So the daemon
//! names no harness: it reaches the adapters it serves only through [`production`], and
//! [`compiled`], which also builds those it doesn't serve yet, is for tests and fuzz targets.

mod asked;
mod claude_code;
mod codex;
mod deliver;
mod detail;
mod js;
mod launch;
mod models;
mod one_answer;
mod opencode;
mod past;
#[cfg(test)]
mod redaction;
mod report;
mod skills;
mod text;
mod title;

/// The ids this API takes, so a caller needs no other crate to drive it.
pub use bazhen_core::server::ServerId;
pub use bazhen_opencode::{Ask, Looked, Offered, Seen};
pub use bazhen_protocol::agents::HarnessId;
pub use bazhen_protocol::ids::AgentId;
pub use bazhen_protocol::names::LauncherName;
pub use codex::{CODEX_TAKES, CodexTakes};
pub use deliver::{
    AgentRef, Answer, Given, HookOutput, Mail, MailRefusal, Outgoing, Pending, Pushed, Resolution,
    ServerCall, Why,
};
pub use detail::ToolInput;
pub use launch::{
    Evidence, LaunchError, LaunchRequest, LaunchSpec, Launcher, LauncherFile, ModelInUse,
    SessionRef,
};
pub use models::{MODEL_DESCRIPTION_MAX, MODEL_NAME_MAX, MODELS_MAX, Model};
pub use one_answer::{
    Listing, one_answer_argv, one_answer_listing, one_answer_model, one_answer_name,
    one_answer_program, one_answer_question, read_one_answer,
};
pub use past::{ListDir, Listed, PAST_SESSIONS_MAX, PAST_TITLE_MAX, PastSession};
pub use report::{
    Gate, HarnessActivity, Held, IngestContext, Ingested, Key, Keyed, LimitStop, Observed, Origin,
    Reply, Report, SentMessage, SessionKey, Settled, ThroughLauncher, ToolKey,
};

pub use skills::{SKILLS_OF, SkillFolders, skill_links, skills_manifest};

use bazhen_protocol::agents::{ActivityValue, ExternalRef, StartPhase};
use bazhen_protocol::daemon::{CommandSocket, ServerDown};
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::UnaskedVerb;
use serde_json::Value;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// The text a hook payload is parsed from, as the adapters' JSON reader prepares it: `text` with lone
/// surrogates' escapes made U+FFFD's, or none when it nests too deep. For the fuzz targets, which
/// judge what the adapters refuse by what serde_json refuses of this.
#[doc(hidden)]
#[must_use]
pub fn prepared_json(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    js::prepared(text)
}

/// A future an adapter's async method returns, boxed so a `dyn Harness` can be held.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One harness, as the daemon drives it.
pub trait Harness: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    /// The themes it can start its TUI in; asked for another, it starts in one of these.
    fn themes(&self) -> &'static [TuiTheme];
    /// How to start the TUI on a new session. A harness with a server may make the session over
    /// `channel` first; one with none is given none.
    fn launch<'a>(
        &'a self,
        request: &'a LaunchRequest,
        channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>>;
    /// How to start the TUI again on the agent's session, or none for a harness that can't: a
    /// fresh session would rebind the agent (foundation-design §3.1).
    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>>;
    /// The past conversations of the folder `cwd`, newest first, at most [`PAST_SESSIONS_MAX`].
    /// The call itself may read many files, so callers make it off the runtime. The future
    /// it returns must never block and callers may drop it at any time.
    fn past_sessions(
        &self,
        cwd: &str,
        channel: Option<Arc<dyn ChannelPort>>,
    ) -> BoxFuture<'static, Result<Vec<PastSession>, LaunchError>>;
    /// The models a launch may name, in the harness's own order, asked of the harness itself: over
    /// `channel` for one with a server, or by running its CLI through `run`. It lists what the
    /// user's own settings leave, whatever the folder.
    fn models<'a>(
        &'a self,
        channel: Option<&'a dyn ChannelPort>,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Vec<Model>, LaunchError>>;
    /// What is on the server elsewhere that `ask` says how to find, asked by running the harness's
    /// starter through `run`: only for a harness that opens sessions there.
    fn look<'a>(
        &'a self,
        _ask: &'a Ask,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Looked, LaunchError>> {
        Box::pin(std::future::ready(Err(LaunchError::Refused(
            "it has no sessions on another computer".to_owned(),
        ))))
    }
    /// Opens the way to a server elsewhere with a launcher's `command`, by running the harness's
    /// starter through `run`. It may start the computer the server is on, so only a person's word
    /// leads here.
    fn connect<'a>(
        &'a self,
        _command: &'a [String],
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<(), LaunchError>> {
        Box::pin(std::future::ready(Err(LaunchError::Refused(
            "it has no sessions on another computer".to_owned(),
        ))))
    }
    /// Whether a start may name the `folders` the person's skills are in: one whose settings refuse
    /// them wouldn't start. It is asked before each start that would.
    fn takes_skills<'a>(
        &'a self,
        _folders: &'a SkillFolders,
        _through_launcher: bool,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, bool> {
        Box::pin(std::future::ready(true))
    }
    /// Why it last didn't take the person's skills, for a person; none where it did, or wasn't given
    /// any.
    fn skills_refused(&self) -> Option<&'static str> {
        None
    }
    /// Whether it takes an effort where the launch names no model, or why it doesn't.
    ///
    /// # Errors
    ///
    /// Why it takes none, for a person.
    fn lone_effort(&self) -> Result<(), String> {
        Ok(())
    }
    /// How long [`Self::models`] may take, every question it asks for them included.
    fn models_within(&self) -> Duration {
        Duration::from_secs(10)
    }
    /// How to start the TUI on a copy of the past conversation `session`, which the agent holds
    /// alone: the original may be open somewhere Bazhen doesn't see, so it is never written to.
    fn fork<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a str,
        channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>>;
    /// Gives the agent's instructions, as `request` holds them, to `session`, which its server has
    /// loaded and which holds them no more, or never did. A harness that starts its TUI with them,
    /// so that no compaction drops them, does nothing.
    ///
    /// # Errors
    ///
    /// The request's.
    fn instruct<'a>(
        &'a self,
        _request: &'a LaunchRequest,
        _session: &'a str,
        _channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(std::future::ready(Ok(())))
    }
    /// Puts `text` on `session`, which its server has loaded, for the model to read at its next
    /// request and not as the user's words. A session at rest makes no request for it; a turn under
    /// way may make one more. Only a harness whose
    /// server tells how full its sessions are, or that one was compacted, is asked to.
    ///
    /// # Errors
    ///
    /// The request's.
    fn remind<'a>(
        &'a self,
        _text: &'a str,
        _session: &'a str,
        _channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(std::future::ready(Ok(())))
    }
    /// Whether [`Harness::resume`] would find the session, by what its reports said of it. A
    /// harness whose `resume` gives none answers `false`: this is all a client is told of whether
    /// starting the agent again resumes it.
    fn can_resume(&self, evidence: &Evidence<'_>) -> bool;
    /// Whether a session of it is one agent's at a time, so starting an agent again on one
    /// another agent holds is refused: two TUIs on it would each take the other's turns.
    fn session_held_alone(&self) -> bool;
    /// The session a report over its server's channel is from, none for a harness with no server.
    /// The daemon calls it before [`Harness::ingest`], and hands `ingest` the agent bound to that
    /// session and the session. It reads the report alone, so routing never waits on the
    /// connection, which may be picking up every bound session ([`Session::connected`]).
    fn route(&self, _report: &Report<'_>) -> Option<SessionKey> {
        None
    }
    /// One report in, the facts it gives and how to answer it out.
    fn ingest(&self, report: Report<'_>, context: &IngestContext<'_>) -> Ingested;
    /// Which of Bazhen's commands its agents run without asking.
    fn verbs(&self) -> Vec<UnaskedVerb>;
    /// What it tells an agent before the agent's text; none for a harness that adds nothing.
    fn opening(&self) -> Option<String> {
        None
    }
    /// Whether mail sent to a running agent now reaches it with nothing else happening.
    fn listening(&self, agent: &Listen) -> bool;
    /// What to tell the user when an agent's TUI never says it is up, for a harness whose sign
    /// of it can fail to come.
    fn not_ready_hint(&self) -> Option<&'static str>;
    /// The files a start through a [`Launcher`] reads, which the daemon writes for it; none for a
    /// harness that can't be started through one.
    fn launcher_files(&self) -> Option<Vec<LauncherFile>> {
        None
    }
    /// The longest a hook of `event` may wait for its agent's start to be recorded, short of when
    /// its client gives up on it: a hook its client dropped is never answered, and its refusal
    /// never logged. None when the client outlasts any start.
    fn hook_start_wait(&self, _event: &str) -> Option<Duration> {
        None
    }
    /// Whether the agent can be sent mail now, asked before the mail is queued.
    ///
    /// # Errors
    ///
    /// The harness's reason, when it takes no mail for the agent.
    fn accepts_mail(&self, agent: &AgentRef<'_>) -> Result<(), MailRefusal>;
    /// Hands one message to a harness that takes mail by push.
    fn push<'a>(&'a self, mail: &'a Outgoing<'a>, port: &'a dyn PushPort) -> BoxFuture<'a, Pushed>;
    /// Those of `handed`, the agent's messages the harness's server took and no turn is known to have
    /// taken, the oldest first, that the server dropped: no turn has them, nor will. Asked once as
    /// the agent starts, before it is handed anything more.
    fn lost<'a>(
        &'a self,
        _session: &'a SessionRef,
        _handed: &'a [Handed],
        _channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<String>, StillWaits>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Those of `handed`, the ids of the agent's messages the harness's server took and no turn is
    /// known to have taken, that a turn of `session` did take: asked once each time the daemon is
    /// told of the session again, since nobody told it of a turn begun before.
    ///
    /// # Errors
    ///
    /// Why it can't be said.
    fn taken<'a>(
        &'a self,
        _session: &'a SessionRef,
        _handed: &'a [String],
        _channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<String>, StillWaits>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    /// Has the harness's server go on with the mail it holds for `session`, asked once each time
    /// the session's agent has started: one whose turn the daemon ended waits with it until
    /// something else starts a turn. Only where what it holds first is one of `handed`, the ids of
    /// the agent's messages it took: anything else there is the user's to go on with.
    ///
    /// # Errors
    ///
    /// Why the mail may still wait. That there is nothing to go on with, or a turn runs already, is
    /// none.
    fn go_on<'a>(
        &'a self,
        _session: &'a SessionRef,
        _handed: &'a [String],
        _channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), StillWaits>> {
        Box::pin(async { Ok(()) })
    }
    /// The answer to a report the daemon held, once it is resolved.
    fn answer(&self, to: &Pending<'_>, with: Resolution<'_>) -> Answer;
    /// What tells the agent `why` the request `to` is denied, sent before the denial; none where
    /// the denial itself carries it, or nothing can.
    fn tell_reason(&self, _to: &Pending<'_>, _why: Why<'_>) -> Option<ServerCall> {
        None
    }
    /// The harness's own server, for one that has one (foundation-design §11.1 `connect`).
    fn session(&self) -> Option<Box<dyn Session>>;
    /// The harness's block of `bazhen doctor`, for one that has one.
    fn doctor<'a>(
        &'a self,
        channel: Option<&'a dyn ChannelPort>,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Option<HarnessDoctor>>;
}

/// What a harness can do, which decides what the daemon does for its agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub delivery: Delivery,
    /// Whether mail joins a turn under way at a tool call's end. Mail for one that waits on an
    /// approval is held back to join there; for any other it goes to the waiter at once.
    pub folds: bool,
    /// How long its waiter must have been held before mail wakes the agent through it. What comes
    /// sooner waits for the rest of it, and goes over together.
    pub wakes_after: Duration,
    /// Whether its permission requests can be answered from the inbox.
    pub approvals: bool,
    pub activity: ActivitySource,
    pub ready: ReadySource,
}

/// How mail reaches an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// It doesn't: a send to the agent is refused.
    None,
    /// The agent's hooks take it: offered, folded into a turn, or woken for.
    Pull,
    /// The daemon hands each message over with [`Harness::push`].
    Push,
}

/// Where an agent's activity comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivitySource {
    /// Nowhere: none is shown.
    None,
    /// Its hooks, which say nothing again after a restart until the next one runs.
    Hooks,
    /// The harness's server, which says it again on each connect.
    Channel,
}

/// Where an agent's TUI says what it shows, which is where the daemon looks for the sign that it
/// is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadySource {
    /// Its hooks, which it runs itself.
    Hooks,
    /// Its terminal's title, which the daemon reads ([`Report::TerminalTitle`]).
    Title,
}

/// What the daemon holds of a running agent, for whether mail reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listen {
    pub activity: Option<ActivityValue>,
    /// What of the agent's would take mail now, as its hooks last said.
    pub hooks: Waiting,
    /// Whether the agent is bound to a session its mail can go to.
    pub bound: bool,
    /// Whether its mail is held, as while its TUI moves between sessions.
    pub held: bool,
}

/// What of an agent's would take mail now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// Its waiter, which wakes the session.
    Waiter,
    /// A running turn, whose tool calls can fold mail in.
    Turn,
    Nothing,
}

/// A harness's own server, reached over a connection the daemon owns. The adapter exchanges
/// JSON-RPC messages; it never sees the socket.
pub trait ChannelPort: Send + Sync {
    /// One request's result.
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>>;
    /// One request's result, failed as a timeout if no reply comes within `within`: for a request
    /// whose answer is worth less than the wait a stalled server would cost.
    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>>;
    /// One notification, which the server answers with nothing: an error is the channel's.
    fn notify<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>>;
    /// Why no connection to the server is up, as far as the channel can say.
    fn down(&self) -> Option<ServerDown> {
        None
    }
}

/// A request over a channel that failed: the server's JSON-RPC error, or the channel's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelError {
    pub kind: ChannelErrorKind,
    pub message: String,
}

/// Why the mail a harness's server took may still wait there, or be shown to, for the log: in words
/// of ours alone, as the server's own may quote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StillWaits {
    pub why: &'static str,
    /// Whether asking again may help.
    pub again: bool,
}

/// A message of an agent's that its harness's server took, and no turn is known to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handed {
    pub id: String,
    /// When it last came to wait in Bazhen, before the server took it, in Unix seconds.
    pub since: u64,
}

/// Whether the server refused a request, or it failed some other way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelErrorKind {
    /// The server can't take the request as sent: JSON-RPC's invalid request, method not found or
    /// invalid params (-32600 to -32602). Sending it again won't help.
    Refused,
    /// Anything else: any other error the server answered, a timeout, or the connection ending.
    Failed,
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ChannelError {}

/// The daemon's bounded run of a command, such as a harness's CLI, in the user's environment as
/// the daemon captured it for agents, so the command finds the harness the agents run.
pub trait RunPort: Send + Sync {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>>;
    /// The same with `input`, then its end, on the command's stdin, failed if it prints more than
    /// `keep` bytes. A port that gives its commands no input refuses it.
    fn run_fed<'a>(
        &'a self,
        _argv: &'a [String],
        _input: &'a str,
        _keep: usize,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(std::future::ready(Err(RunError {
            message: "commands are given no input here".to_owned(),
        })))
    }
    /// The same with `held` as its stdin, so that a lock on it lasts as long as the command does. A
    /// port that can't give it refuses it.
    fn run_holding<'a>(
        &'a self,
        _argv: &'a [String],
        _held: std::fs::File,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        Box::pin(std::future::ready(Err(RunError {
            message: "commands are given nothing to hold here".to_owned(),
        })))
    }
}

/// What a command printed, as UTF-8 with any other byte replaced, and how it ended: none when a
/// signal ended it.
#[derive(Clone, PartialEq, Eq)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// What a harness's command printed may echo mail it was handed: each stream shows only how long it
/// is.
impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Output")
            .field("code", &self.code)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .finish()
    }
}

/// A command that couldn't be run, or ran past its timeout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub message: String,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RunError {}

/// What a push may use: a command, and the harness's channel while it is connected.
pub trait PushPort: RunPort {
    fn channel(&self) -> Option<&dyn ChannelPort>;
}

/// A harness's server as the daemon keeps one connection to it.
pub trait Session: Send {
    /// Where its server listens, and how to start it.
    fn endpoint(&self) -> Endpoint;
    /// The command [`Endpoint::start`] names ran to its end and printed `stdout`: for a server
    /// whose address only that says, [`Session::endpoint`] has it from now on.
    ///
    /// # Errors
    ///
    /// In words that quote none of `stdout`, why no address could be read from it.
    fn started(&mut self, _stdout: &str) -> Result<(), String> {
        Ok(())
    }
    /// The command [`Endpoint::start`] names failed and printed `stderr`: in one line why the server
    /// can't start, and what to do about it where that is known; none where `stderr` says it best.
    fn refused(&self, _stderr: &str) -> Option<String> {
        None
    }
    /// `address` is where the server listened when the daemon last reached it, for one whose
    /// address only its start says.
    fn kept(&mut self, _address: &str) {}
    /// What the daemon says first on each connection, before anything else is sent: the server's
    /// version, none when the server names none, or why the server can't be used.
    ///
    /// # Errors
    ///
    /// The request's, or the server's refusal to serve Bazhen, as one set up for another home.
    fn handshake<'a>(
        &'a mut self,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Option<String>, ChannelError>>;
    /// The connection is up, after [`Session::handshake`]: picks up each bound session again, so
    /// its facts come back, and returns [`Observed::Resumed`] of each it picked up.
    ///
    /// It asks one request at a time: the daemon places what the server sent by the order of its
    /// replies, so requests that overlap would tell it out of order. It hands what each session's
    /// reply says of it to `found` as that reply is read, before its next request: the daemon
    /// tells those facts where the reply came among what the server sent, and the server's
    /// messages after the reply are newer. Between one reply and its next request, or its return,
    /// it does only synchronous work: the daemon holds what the server sends after a reply until
    /// then, so an await there stretches the hold, and a long one could fill the daemon's queue of
    /// what the server sends.
    fn connected<'a>(
        &'a mut self,
        channel: &'a dyn ChannelPort,
        bound: &'a [Bound],
        found: &'a (dyn Fn(Vec<Keyed>) + Sync),
    ) -> BoxFuture<'a, Vec<Keyed>>;
    /// Picks up one session the server unloaded ([`Observed::Unloaded`]), alone: what holds of
    /// the rest of the connection stands. The daemon asks again, from 1 s doubling to 60 s apart,
    /// until it is loaded, the agent leaves the session, or the connection drops: on the next,
    /// [`Session::connected`] picks up every bound session again.
    ///
    /// It asks one request and returns once its reply is read, awaiting nothing after: the daemon
    /// tells what it found where that reply came among what the server sent, holding what came
    /// after the reply until it returns, so any await after it stretches the hold, and a long one
    /// could fill the daemon's queue of what the server sends.
    fn reload<'a>(
        &'a mut self,
        agent: &'a Bound,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Reloaded>;
    /// Stops the server telling this connection of `session`, which no agent is on any more, so
    /// the server may unload it. One the connection isn't told of already is no error. The session
    /// is kept: picking it up again brings it back. What the server answered is told, for the log.
    ///
    /// # Errors
    ///
    /// The request's.
    fn release<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<String, ChannelError>>;
    /// Ends what the server runs in `session`, whose agent's program has ended: its turn, and every
    /// command left running there, those put in the background too. Nothing running there is no
    /// error. A subagent's work is its own session's ([`Session::subagents`]).
    ///
    /// # Errors
    ///
    /// That of the first request to fail; the rest are asked all the same.
    fn stop<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>>;
    /// The sessions the server has loaded for the subagents of `session`, and for theirs, each
    /// after the one that started it.
    ///
    /// # Errors
    ///
    /// The request's.
    fn subagents<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<SessionKey>, ChannelError>>;
    /// The connection went down.
    fn disconnected(&mut self) -> Vec<Keyed>;
    /// The server can't be reached, and nothing starts it but a launch: what holds of each
    /// `bound` session until one does.
    fn unserved(&self, _bound: &[Bound]) -> Vec<Keyed> {
        Vec::new()
    }
    /// One try at moving an agent to the session its terminal's title names. Between one reply
    /// and its next request, or its return, it does only synchronous work: the daemon holds what
    /// the server sends after a reply until the next request or the end, so an await there
    /// stretches the hold, and a long one could fill the daemon's queue of what the server sends.
    /// What [`Followed::Bound`] found is told only once the daemon has written the binding.
    fn follow<'a>(
        &'a mut self,
        agent: &'a Bound,
        candidate: &'a str,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Followed>;
    /// Whether a follow of `candidate` that is pending, or gave up, may find the session the
    /// server just announced ([`Observed::SessionAnnounced`]). On a match the daemon reads the
    /// terminal's title again and sends it as a fresh [`Report::TerminalTitle`], rather than
    /// trying the old candidate. A follow with no candidate, its title unread, is never asked
    /// about.
    fn may_follow_to(&self, candidate: &str, announced: &SessionKey) -> bool;
    /// The daemon gave up on moving `agent`, or no TUI is starting in its terminal any more, its
    /// respawn refused or the terminal closing: what its follows waited on is dropped, so the
    /// next follow is a first try.
    fn settled(&mut self, _agent: &AgentId) {}
}

/// Where a harness's server listens, and the command that starts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// None until the server's start has said it, for one whose address only that says.
    pub address: Option<String>,
    pub start: Vec<String>,
    /// The launcher `start` is the command of, which only a person may be shown; none for the
    /// harness's own command.
    pub through: Option<LauncherName>,
    /// What `start` installs before the server's first start, for a harness whose command does.
    pub install: Option<Install>,
}

/// What a harness's start command does before the server runs, once: an install, or whatever a
/// launcher's command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// The path that is there, if only as a broken link, once nothing is left to install; none
    /// while only the start can say where it is.
    pub done: Option<String>,
    /// How long a start that installs first may take, the server's own start included.
    pub within: Duration,
    /// What a start waits on meanwhile.
    pub phase: StartPhase,
    /// What it is doing, as it follows "while".
    pub doing: String,
}

/// A running agent, the session it is bound to, and the launch it was last started with, which
/// picking the session up again keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    pub agent: AgentId,
    pub session: ExternalRef,
    pub launch: LaunchRequest,
}

/// What one try at picking up an unloaded session did.
#[derive(Debug, Clone, PartialEq)]
pub enum Reloaded {
    /// It is loaded again, with what holds of it now.
    Loaded(Vec<Keyed>),
    /// It isn't yet: try again later.
    NotYet,
}

/// What an agent whose moves between sessions aren't followed shows, as a follow gave it up or its
/// title names no session.
pub const UNTRACKED: &str = "thread switches are not being tracked";

/// What one try at following a title did.
#[derive(Debug, Clone, PartialEq)]
pub enum Followed {
    /// The agent is on that session now. The daemon refuses a session another agent is on as
    /// [`Followed::Untracked`], as one session holds one agent; the harness doesn't know who is on
    /// which.
    Bound {
        session: ExternalRef,
        /// The session it was copied from, whose instructions it then holds.
        forked_from: Option<String>,
        /// What holds of it as its pickup found it: none for the session the agent was already on.
        facts: Vec<Keyed>,
    },
    /// The session can't be found yet: try again.
    Pending,
    /// It won't be: the agent stays where it was.
    Untracked { detail: String },
}

/// Looks up one text by name, such as a variable in an environment or a file's text by its path.
pub type Lookup = dyn Fn(&str) -> Option<String> + Send + Sync;

/// Reads the transcript at a path, one complete line after another, until `line` says it is the one
/// looked for: whether one was. A path that can't be read holds none.
pub type ScanTranscript = dyn Fn(&str, &mut dyn FnMut(&str) -> bool) -> bool + Send + Sync;

/// What the adapters [`production`] builds take from the world.
pub struct HarnessDeps {
    /// A new session id, for a harness whose sessions Bazhen names.
    pub new_session_id: Box<dyn Fn() -> String + Send + Sync>,
    /// The hook client as a shell command; the adapter appends the event.
    pub hook_command: String,
    /// The daemon's own environment, by name, for the settings Bazhen takes for a harness.
    pub daemon_env: Box<Lookup>,
    /// The user's environment as the daemon captured it, by name, where a harness's own
    /// configuration is found.
    pub user_env: Box<Lookup>,
    /// The user's home directory.
    pub home: String,
    /// A file's text, any byte that isn't UTF-8 replaced, or none for one that can't be read: an
    /// adapter reads its harness's settings with it, knowing their format where the daemon doesn't.
    pub read_file: Box<Lookup>,
    /// Reads a session's transcript for a line it can be resumed from.
    pub scan_transcript: Box<ScanTranscript>,
    /// Reads a session's transcript from its last complete line back, no further than a bound: how
    /// full its context is stands near its end.
    pub scan_transcript_back: Box<ScanTranscript>,
    /// The files of a folder, for a harness that keeps its conversations in one.
    pub list_dir: Box<ListDir>,
    /// The time in ms, for how long a transcript's answer stands.
    pub now_ms: Box<dyn Fn() -> i64 + Send + Sync>,
    /// The daemon's socket, for a harness's server to reach the daemon back on.
    pub daemon_socket: String,
    /// A path with every link in it resolved, as `realpath` gives it, or none for one that
    /// doesn't exist: a harness's server may name the same directory by another path.
    pub real_path: Arc<Lookup>,
    /// The `bazhen` built with this daemon, which speaks its protocol, for a harness to run as its
    /// agents' tool server; none when none is built beside it. An install that lacks it gives the
    /// path where it should be.
    pub agent_cli: Option<String>,
}

/// Refuses what needs `cli`, the `bazhen` agents are given, where that file isn't there: a terminal
/// would say that its holder failed, and Codex nothing at all.
pub(crate) fn there(real_path: &Lookup, cli: &str) -> Result<(), LaunchError> {
    match real_path(cli) {
        Some(_) => Ok(()),
        None => Err(LaunchError::Missing(format!(
            "{cli} isn't there, which Bazhen runs for its agents"
        ))),
    }
}

impl fmt::Debug for HarnessDeps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HarnessDeps")
            .field("hook_command", &self.hook_command)
            .field("home", &self.home)
            .field("daemon_socket", &self.daemon_socket)
            .field("agent_cli", &self.agent_cli)
            .finish_non_exhaustive()
    }
}

/// A harness's block of `bazhen doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessDoctor {
    /// The version of the harness's server that answered, if one did.
    pub server: Option<String>,
    /// The version of the harness's CLI, if it ran.
    pub cli: Option<String>,
    /// Whether an agent's commands keep the daemon's socket, where the harness's server can say.
    pub command_socket: Option<CommandSocket>,
    /// Why the harness's server isn't connected, where its CLI is there to start it.
    pub server_down: Option<ServerDown>,
}

/// The harnesses the daemon runs agents in, by the server each talks to: what one server said is
/// kept by the harness it said it to, so each has a harness of its own.
pub struct Harnesses {
    served: Vec<(ServerId, Box<dyn Harness>)>,
}

impl fmt::Debug for Harnesses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.served.iter().map(|(server, _)| server))
            .finish()
    }
}

impl Harnesses {
    /// These harnesses, each on its own server, as a test drives the daemon with its own.
    pub fn new(served: Vec<(HarnessId, Box<dyn Harness>)>) -> Self {
        let own = |(id, harness)| (ServerId::own(id), harness);
        Self {
            served: served.into_iter().map(own).collect(),
        }
    }

    /// These, and `harness` for the agents on `server`.
    #[must_use]
    pub fn and(mut self, server: ServerId, harness: Box<dyn Harness>) -> Self {
        self.served.push((server, harness));
        self
    }

    /// The harness by its id, or none for one this daemon doesn't serve: what it says that holds
    /// for each of its agents, whichever server it is on.
    pub fn get(&self, id: HarnessId) -> Option<&dyn Harness> {
        self.on(&ServerId::own(id))
    }

    /// The harness that talks to `server`. One that runs no server is the same through any
    /// launcher; for one that does, there is none for a launcher it isn't served through.
    pub fn at(&self, server: &ServerId) -> Option<&dyn Harness> {
        self.on(server).or_else(|| {
            self.get(server.harness)
                .filter(|harness| harness.session().is_none())
        })
    }

    fn on(&self, server: &ServerId) -> Option<&dyn Harness> {
        self.iter()
            .find_map(|(served, harness)| (served == server).then_some(harness))
    }

    /// Each server with its harness.
    pub fn iter(&self) -> impl Iterator<Item = (&ServerId, &dyn Harness)> {
        self.served
            .iter()
            .map(|(server, harness)| (server, harness.as_ref()))
    }
}

/// Codex on the server of the Codex home `deps` name, for the agents on that one alone.
pub fn codex_on(deps: &HarnessDeps) -> Box<dyn Harness> {
    Box::new(codex::Codex::new(deps))
}

/// `harness` on the server that the launcher `name`'s `command` starts, for its agents alone; none
/// for a harness that runs no server, which is the same through any launcher.
pub fn through(
    deps: &HarnessDeps,
    harness: HarnessId,
    name: LauncherName,
    command: Vec<String>,
) -> Option<Box<dyn Harness>> {
    match harness {
        HarnessId::ClaudeCode | HarnessId::Opencode => None,
        HarnessId::Codex => Some(Box::new(codex::Codex::through(deps, name, command))),
    }
}

/// The program that is a harness, where no launcher starts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnProgram {
    /// What a person calls it.
    pub name: &'static str,
    /// The command that runs it.
    pub program: &'static str,
}

pub const fn own_program(harness: HarnessId) -> OwnProgram {
    let (name, program) = match harness {
        HarnessId::ClaudeCode => ("Claude Code", "claude"),
        HarnessId::Codex => ("Codex", "codex"),
        HarnessId::Opencode => ("opencode", "opencode"),
    };
    OwnProgram { name, program }
}

/// The harness whose sessions may be on another computer, where a launcher's command finds its
/// server.
pub const ELSEWHERE: HarnessId = HarnessId::Opencode;

/// Whether a launcher of the person's may start `harness`, in place of its own program.
pub const fn takes_launcher(harness: HarnessId) -> bool {
    match harness {
        HarnessId::ClaudeCode | HarnessId::Codex => true,
        HarnessId::Opencode => false,
    }
}

/// Whether a launch can tell this harness at what size to shorten a conversation.
#[must_use]
pub const fn takes_compact_window(harness: HarnessId) -> bool {
    match harness {
        HarnessId::ClaudeCode | HarnessId::Codex => true,
        HarnessId::Opencode => false,
    }
}

/// Whether a model of `harness` is named with its provider, as `provider/model`. Such a harness takes
/// an effort only beside a model, as its [`Harness::lone_effort`] says of a launch.
#[must_use]
pub const fn names_provider(harness: HarnessId) -> bool {
    matches!(harness, HarnessId::Opencode)
}

/// The harnesses this build serves, each on its own server.
pub fn production(deps: HarnessDeps) -> Harnesses {
    let mut deps = deps;
    let codex = codex_on(&deps);
    let ids: Arc<dyn Fn() -> String + Send + Sync> = Arc::from(deps.new_session_id);
    let shared = Arc::clone(&ids);
    deps.new_session_id = Box::new(move || shared());
    let opencode = opencode::Opencode::new(&deps, Box::new(move || ids()));
    Harnesses::new(vec![
        (
            HarnessId::ClaudeCode,
            Box::new(claude_code::ClaudeCode::new(deps)),
        ),
        (HarnessId::Codex, codex),
        (HarnessId::Opencode, Box::new(opencode)),
    ])
}

/// Every adapter this build has, as a test or a fuzz target drives one. The daemon serves each
/// one there is, so this is [`production`]; the daemon's own code builds from that.
pub fn compiled(deps: HarnessDeps) -> Harnesses {
    production(deps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    fn deps() -> HarnessDeps {
        HarnessDeps {
            new_session_id: Box::new(|| "session-1".to_owned()),
            hook_command: "hook".to_owned(),
            daemon_env: Box::new(|_| None),
            user_env: Box::new(|_| None),
            home: "/home/u".to_owned(),
            read_file: Box::new(|_| None),
            scan_transcript: Box::new(|_, _| false),
            scan_transcript_back: Box::new(|_, _| false),
            list_dir: Box::new(|_| Vec::new()),
            now_ms: Box::new(|| 0),
            daemon_socket: "/run/b.sock".to_owned(),
            real_path: Arc::new(|path| Some(path.to_owned())),
            agent_cli: None,
        }
    }

    /// An agent whose launcher has no server here must not reach the harness's own, which is on
    /// another account.
    #[test]
    fn serves_a_launchers_agents_by_the_harness_on_its_server_and_by_no_other() {
        let through = |id, name| ServerId::of(id, LauncherName::parse(name));
        let harnesses =
            production(deps()).and(through(HarnessId::Codex, "gateway"), codex_on(&deps()));
        let at = |server: ServerId| {
            let found = harnesses.at(&server)?;
            harnesses
                .iter()
                .find(|(_, harness)| std::ptr::addr_eq(*harness, found))
                .map(|(server, _)| server.to_string())
        };
        assert_eq!(
            [
                at(ServerId::own(HarnessId::Codex)),
                at(through(HarnessId::Codex, "gateway")),
                at(through(HarnessId::Codex, "gone")),
                at(through(HarnessId::ClaudeCode, "gateway")),
            ],
            [
                Some("codex".to_owned()),
                Some("codex through gateway".to_owned()),
                None,
                Some("claude-code".to_owned()),
            ]
        );
    }

    #[test]
    fn a_command_shows_how_long_its_output_is_but_never_the_output() {
        let output = Output {
            code: Some(0),
            stdout: "export TOKEN=s3cret".to_owned(),
            stderr: String::new(),
        };
        hides_the_secret(&output, &["stdout: 19", "stderr: 0", "code: Some(0)"]);
    }
}
