//! Codex, reached through its app-server (foundation-design §5.8). The daemon keeps one connection
//! to the server; every Codex agent's TUI is a client of the same server, on its own thread, and
//! the thread's notifications say what the agent is doing.

mod approvals;
mod background;
mod launch;
mod mail;
mod models;
pub(crate) mod one_answer;
mod policy;
mod session;
mod signals;
mod started;
#[cfg(test)]
mod tests;
mod threads;
mod wire;

pub use launch::{CODEX_TAKES, CodexTakes};

use crate::HarnessId;
use crate::js::Js;
use crate::skills::Refusal;
use crate::{
    ActivitySource, AgentId, AgentRef, Answer, BoxFuture, Capabilities, ChannelError, ChannelPort,
    Delivery, Evidence, Gate, Handed, Harness, HarnessActivity, HarnessDeps, HarnessDoctor, Held,
    IngestContext, Ingested, Key, Keyed, LaunchError, LaunchRequest, LaunchSpec, LauncherFile,
    LimitStop, Listen, MailRefusal, Model, Observed, Outgoing, PastSession, Pending, PushPort,
    Pushed, ReadySource, Reply, Report, Resolution, RunPort, ServerCall, Session, SessionKey,
    SessionRef, Settled, StillWaits, ToolKey, Why,
};
use approvals::Asking;
use bazhen_core::cost::Spent;
use bazhen_protocol::agent_events::{CompactedSign, ReadySign};
use bazhen_protocol::agents::{ActivityValue, ExternalRef};
use bazhen_protocol::mail::ApprovalFiles;
use bazhen_protocol::names::LauncherName;
use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::tools::{AGENT_TOOLS, AgentTool, UnaskedVerb};
use session::{CodexSession, Home, Move};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const THEMES: [TuiTheme; 2] = [TuiTheme::Light, TuiTheme::Dark];

/// The detail of a turn a new server continued by itself after a restart or update.
pub(crate) const AUTO_CONTINUED: &str = "auto-continued after a Codex restart";
/// The detail of a thread whose turn a server's restart ended, until a turn starts on it.
pub(crate) const INTERRUPTED: &str = "interrupted by a Codex restart";
/// How many new threads are kept to find a title's thread in before the server is asked; the
/// oldest go first.
const SEEN: usize = 2000;
/// How long `bazhen doctor` waits on `codex --version`.
const CLI_TIMEOUT: Duration = Duration::from_secs(1);

/// What Bazhen holds of each thread with an agent on it, on the current connection and across one
/// that ends. A thread no running agent is bound to any more is forgotten, so it stays bounded.
#[derive(Debug, Default)]
struct Threads {
    /// Each thread's latest activity on the current connection.
    activity: HashMap<String, ActivityValue>,
    /// Threads whose last turn failed on this connection, so the idle after it doesn't hide it.
    failed: HashSet<String>,
    /// Threads busy when the last connection ended, until they are resumed.
    cut_off: HashSet<String>,
    /// Interrupted threads whose new turn hasn't shown its first item yet. Codex announces a turn
    /// before its items, so whether it is the new server's own waits for the first one.
    first_item: HashSet<String>,
    labels: HashMap<String, &'static str>,
    /// The latest turn each thread was seen to start, on any connection.
    turns: HashMap<String, String>,
    /// The server's requests no one has answered, by id as JSON text, to the thread and tool call
    /// each is for.
    requests: HashMap<String, (String, ToolKey)>,
    /// What the questions of a request are answered by, by the request's key, and its thread.
    questions: HashMap<String, (String, Vec<approvals::Answers>)>,
    /// What an open approval asked and in which turn, by its key, and its thread.
    asking: HashMap<String, (String, Asking)>,
    /// The files of each patch that has started and not ended, by the key its requests have, and
    /// its thread. A request to change files names none itself.
    files: HashMap<String, (String, ApprovalFiles)>,
    /// The commands each thread runs.
    commands: background::Commands,
    /// The threads the server announced, oldest first, where a title's thread is looked for
    /// before the server is asked.
    seen: VecDeque<String>,
    /// Each agent's move its title asked for that has bound no thread yet, until a follow binds
    /// it or gives up, its title settles on a blank or its own thread, or the agent goes.
    moves: HashMap<AgentId, Move>,
    /// The version the last handshake named, or none, which stands across a connection that ends.
    version: Option<String>,
}

impl Threads {
    fn forget(&mut self, thread: &str) {
        self.activity.remove(thread);
        self.failed.remove(thread);
        self.cut_off.remove(thread);
        self.first_item.remove(thread);
        self.labels.remove(thread);
        self.turns.remove(thread);
        self.requests.retain(|_, (on, _)| on != thread);
        self.questions.retain(|_, (on, _)| on != thread);
        self.asking.retain(|_, (on, _)| on != thread);
        self.files.retain(|_, (on, _)| on != thread);
        self.commands.forget(thread);
    }

    /// The request `id` was answered in the TUI, or nothing where the inbox answered it first.
    fn resolved(&mut self, id: &str) -> Option<Keyed> {
        let (thread, key) = self.requests.remove(id)?;
        self.questions.remove(&key.key);
        self.asking.remove(&key.key);
        let how = Settled::AnsweredInTui;
        Some(on(&thread, Observed::ApprovalSettled { key, how }))
    }

    /// A thread the server announced, kept newest last.
    fn saw(&mut self, thread: &str) {
        self.seen.retain(|seen| seen != thread);
        self.seen.push_back(thread.to_owned());
        if self.seen.len() > SEEN {
            self.seen.pop_front();
        }
    }

    /// What the thread has spent, as a fact. The total of a thread copied from another holds the
    /// other's; a call in a turn seen to start is this thread's own.
    fn spent(&self, thread: &str, usage: &signals::TokenUsage) -> Keyed {
        let ours = self.turns.get(thread) == Some(&usage.turn_id);
        let spent = Spent {
            model: None,
            total: usage.total,
            fresh: usage.last.filter(|_| ours).unwrap_or_default(),
        };
        on(thread, Observed::Spent(spent))
    }

    /// The interrupted thread's activity as a fact, now continued by the server, when `item` is the
    /// first of the turn it was waited for in and isn't the user's input: nothing but the new
    /// server starts a turn on such a thread with none.
    fn first_of_turn(&mut self, thread: &str, item: &signals::ItemStarted) -> Option<Keyed> {
        if !self.first_item.remove(thread) || item.user_input {
            return None;
        }
        self.labels.insert(item.thread_id.clone(), AUTO_CONTINUED);
        let value = self.activity.get(thread).copied();
        Some(self.signal(thread, value.unwrap_or(ActivityValue::Working), None))
    }

    /// The thread's activity as a fact, with the error a failed turn names or the thread's label.
    fn signal(
        &mut self,
        thread: &str,
        value: ActivityValue,
        failure: Option<(Option<String>, Option<LimitStop>)>,
    ) -> Keyed {
        self.activity.insert(thread.to_owned(), value);
        let (error, limit) = failure.unwrap_or_default();
        let detail = error.or_else(|| self.labels.get(thread).map(|l| (*l).to_owned()));
        on(
            thread,
            Observed::Activity(HarnessActivity {
                value,
                detail,
                limit,
            }),
        )
    }
}

/// A fact about a thread. The server sends each thread's notifications only to its subscribers,
/// so one names the session it came from, whichever agent's it is, and the daemon finds the agent
/// by the session alone: nothing is gated. [`Gate::InSession`] and [`Gate::Owner`] tell an agent's
/// own session from another that ran its hook, and Codex has no hooks.
fn on(thread: &str, fact: Observed) -> Keyed {
    Keyed {
        key: Key::Session(SessionKey(thread.to_owned())),
        gate: Gate::None,
        fact,
    }
}

fn account(fact: Observed) -> Keyed {
    Keyed {
        key: Key::Account,
        gate: Gate::None,
        fact,
    }
}

fn facts(observed: Vec<Keyed>) -> Ingested {
    Ingested {
        observed,
        ..Ingested::nothing()
    }
}

/// The user's own Codex home. An empty `CODEX_HOME` is taken as it is, as the CLI the agents run
/// takes it.
fn users_home(deps: &HarnessDeps) -> String {
    (deps.user_env)("CODEX_HOME").unwrap_or_else(|| format!("{}/.codex", deps.home))
}

/// The state, never held across an await. A panic while it was held left it as it was.
fn lock(threads: &Mutex<Threads>) -> MutexGuard<'_, Threads> {
    threads.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Codex's adapter.
pub(crate) struct Codex {
    starts: launch::Starts,
    /// Shared with its session, which picks each thread up again on every connection.
    threads: Arc<Mutex<Threads>>,
    /// Why its server last didn't take the person's skills.
    skills: Refusal,
}

impl fmt::Debug for Codex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Codex").finish_non_exhaustive()
    }
}

impl Codex {
    /// Codex in the user's own Codex home, `CODEX_HOME` or `~/.codex`, on the app-server it manages
    /// there. Its threads reach the daemon on its socket.
    pub(crate) fn new(deps: &HarnessDeps) -> Self {
        Self::at(
            deps,
            Home::new(users_home(deps), Arc::clone(&deps.real_path)),
        )
    }

    /// Codex on the server that the launcher `name`'s `command` starts, in the home it gives it.
    pub(crate) fn through(deps: &HarnessDeps, name: LauncherName, command: Vec<String>) -> Self {
        let real_path = Arc::clone(&deps.real_path);
        Self::at(
            deps,
            Home::through(name, command, users_home(deps), real_path),
        )
    }

    fn at(deps: &HarnessDeps, home: Home) -> Self {
        Self::on(launch::Starts {
            home,
            socket: Some(deps.daemon_socket.clone()),
            cli: deps.agent_cli.clone(),
        })
    }

    fn on(starts: launch::Starts) -> Self {
        Self {
            starts,
            threads: Arc::default(),
            skills: Refusal::default(),
        }
    }

    fn threads(&self) -> MutexGuard<'_, Threads> {
        lock(&self.threads)
    }

    fn notification(&self, method: &str, params: &Js, bound: bool) -> Vec<Keyed> {
        if let Some(limits) = signals::read_rate_limits(method, params) {
            // The account's, which every thread on this Codex home shares.
            return vec![account(Observed::AccountLimits(limits))];
        }
        if let Some(thread) = threads::read_thread_started(method, params) {
            self.threads().saw(&thread);
            return vec![account(Observed::SessionAnnounced {
                session: SessionKey(thread),
            })];
        }
        let mut t = self.threads();
        if let Some(id) = approvals::read_resolved(method, params) {
            return t.resolved(&request_key(&id)).into_iter().collect();
        }
        let Some(thread) = thread_of(params) else {
            return Vec::new();
        };
        // On any thread: the daemon confirms a message by the message, not by the thread, so one
        // that Codex held for a thread no agent is on any more is still taken there.
        let mut out: Vec<Keyed> = mail::read_user_message(method, params)
            .and_then(|m| m.message_id)
            .map(|message_id| on(&thread, Observed::MailTaken { message_id }))
            .into_iter()
            .collect();
        // Told as the thread is loaded, which for a new agent is before it is bound to it.
        if let Some(failed) = signals::read_tools_failed(method, params) {
            out.push(on(&thread, failed));
        }
        if !bound {
            t.forget(&thread);
            return out;
        }
        if signals::read_compaction(method, params).is_some() {
            out.push(on(
                &thread,
                Observed::Compacted {
                    sign: CompactedSign::CodexItem,
                },
            ));
        } else if let Some(status) = signals::read_thread_status(method, params) {
            if status.not_loaded {
                out.push(t.signal(&thread, ActivityValue::Unknown, None));
                out.push(on(&thread, Observed::Unloaded));
            } else if !(status.activity == ActivityValue::Idle && t.failed.contains(&thread)) {
                out.push(t.signal(&thread, status.activity, None));
            }
        } else if let Some(usage) = signals::read_token_usage(method, params) {
            out.push(t.spent(&thread, &usage));
            out.extend(usage.filled().map(|fact| on(&thread, fact)));
        } else if let Some(model) = signals::read_model(method, params) {
            out.push(on(&thread, Observed::Model(model)));
        } else if let Some(turn) = signals::read_turn(method, params) {
            t.files.retain(|_, (on, _)| *on != thread);
            if turn.started {
                if let Some(id) = turn.id {
                    t.turns.insert(thread.clone(), id);
                }
                t.failed.remove(&thread);
                if t.labels.get(&thread) == Some(&INTERRUPTED) {
                    t.labels.remove(&thread);
                    t.first_item.insert(thread.clone());
                }
                out.push(on(&thread, Observed::TurnStarted));
                out.push(t.signal(&thread, ActivityValue::Working, None));
            } else {
                t.first_item.remove(&thread);
                if t.labels.get(&thread) == Some(&AUTO_CONTINUED) {
                    t.labels.remove(&thread);
                }
                match turn.ended.as_deref() {
                    Some("failed") => {
                        t.failed.insert(thread.clone());
                        out.push(on(
                            &thread,
                            Observed::TurnFailed {
                                prompt_id: None,
                                error: turn.error.clone(),
                            },
                        ));
                        let failure = Some((turn.error, turn.limit));
                        out.push(t.signal(&thread, ActivityValue::Failed, failure));
                    }
                    // One that doesn't say how it ended is left to the thread's status.
                    Some(_) => out.push(t.signal(&thread, ActivityValue::Idle, None)),
                    None => {}
                }
                out.extend(t.commands.left(&thread, false));
            }
        } else {
            let item = signals::read_item_started(method, params);
            out.extend(item.and_then(|item| t.first_of_turn(&thread, &item)));
        }
        if let Some((item, files)) = approvals::read_patch(method, params) {
            t.files
                .insert(call_key(&thread, &item), (thread.clone(), files));
        }
        if let Some(command) = background::read_command(method, params) {
            t.commands.started(&thread, command);
        }
        if let Some(item) = signals::read_item_ended(method, params) {
            t.files.remove(&call_key(&thread, item));
            out.extend(t.commands.ended(&thread, item));
        }
        out
    }

    fn request(&self, method: &str, params: &Js, id: &str, bound: bool) -> Ingested {
        let mut approval = approvals::read_approval(method, params);
        let question = match approval {
            None => approvals::read_question(method, params),
            Some(_) => None,
        };
        if approvals::changes_files(method)
            && let Some(approval) = &mut approval
        {
            let call = call_key(&approval.thread_id, &approval.item_id);
            let files = self.threads().files.get(&call).cloned();
            let (_, files) = files.unwrap_or_default();
            approval.summary = approvals::change_title(&files);
            approval.detail = crate::detail::changing(approval.detail.clone(), files);
        }
        // Not an approval or a question: the TUI answers it.
        let (thread, tool) = match (&approval, &question) {
            (Some(a), _) => (&a.thread_id, &a.item_id),
            (None, Some(q)) => (&q.thread_id, &q.key),
            (None, None) => return Ingested::nothing(),
        };
        let call = call_key(thread, tool);
        let own = approval.as_ref().and_then(|a| a.own_id.as_deref());
        let key = ToolKey {
            key: own.map_or_else(|| call.clone(), |own| call_key(&call, own)),
            caller: None,
            prompt_id: None,
        };
        let detail = approval.as_ref().map(|a| a.detail.clone());
        let fact = match (&approval, &question) {
            (Some(a), _) => Observed::ApprovalAsked {
                key: key.clone(),
                summary: a.summary.clone(),
                detail,
                input: a.input.clone(),
            },
            (None, Some(q)) => q.asked.clone().fact(key.clone()),
            (None, None) => return Ingested::nothing(),
        };
        let mut t = self.threads();
        if !bound {
            // Left to the TUI, with nothing of the thread kept, but still told under its key: one
            // asked again of an item an agent had on the thread holds nothing of what it held.
            t.forget(thread);
            return Ingested {
                observed: vec![on(thread, fact)],
                origin: None,
                reply: Reply::Quiet,
                reply_gate: Gate::None,
            };
        }
        // As serverRequest/resolved names it, so the same id matches however it was written. One
        // that isn't JSON could never be matched, and is left to the TUI.
        let Some(id) = Js::parse(id.as_bytes()).map(|id| id.stringify()) else {
            return Ingested::nothing();
        };
        t.requests.insert(id, (thread.clone(), key.clone()));
        if let Some(asking) = approval.as_ref().and_then(|a| a.asking.clone()) {
            t.asking.insert(key.key.clone(), (thread.clone(), asking));
        }
        let reply = match &question {
            Some(question) if !question.asked.here => Reply::Quiet,
            question => {
                if let Some(question) = question {
                    let answers = question.answers.clone();
                    t.questions
                        .insert(key.key.clone(), (thread.clone(), answers));
                }
                // No deadline: the TUI asks the same request, and the first answer wins.
                Reply::Hold(Held::Approval { key, wait_ms: None })
            }
        };
        Ingested {
            observed: vec![on(thread, fact)],
            origin: None,
            reply,
            reply_gate: Gate::None,
        }
    }
}

/// The key of what is asked of `call` on `thread`.
fn call_key(thread: &str, call: &str) -> String {
    Js::Array(vec![
        Js::String(thread.to_owned()),
        Js::String(call.to_owned()),
    ])
    .stringify()
}

/// The request id a `serverRequest/resolved` names, as JSON text, as the daemon reports a request's.
fn request_key(id: &approvals::RequestId) -> String {
    match id {
        approvals::RequestId::Number(n) => Js::Number(*n).stringify(),
        approvals::RequestId::Text(s) => Js::String(s.clone()).stringify(),
    }
}

/// The thread a notification is about, when it names one: those about the account, or a thread
/// the server announces, are read before it.
fn thread_of(params: &Js) -> Option<String> {
    wire::string(params, "threadId").map(str::to_owned)
}

/// What a terminal's title says of its agent: up, on the thread it is bound to; moving, to the
/// thread it names; or, blank as the TUI leaves it when it exits, nothing held any longer.
///
/// A title that names no thread, as the user's own title config makes, is its own candidate:
/// [`Session::follow`](crate::Session::follow) reads no thread in it and leaves the agent where it
/// was, untracked, settling any move the title had started.
fn title(title: &str, context: &IngestContext<'_>) -> Ingested {
    let Some(agent) = context.agent else {
        return Ingested::nothing();
    };
    let fact = match threads::title_prefix(title) {
        None if bazhen_protocol::text::trim(title).is_empty() => Observed::Release,
        None => Observed::TitleNames {
            candidate: title.to_owned(),
        },
        Some(prefix) => match context.session {
            Some(session) if session.id.starts_with(prefix) => Observed::Ready {
                sign: ReadySign::CodexTitle,
            },
            _ => Observed::TitleNames {
                candidate: prefix.to_owned(),
            },
        },
    };
    facts(vec![Keyed::agent(agent, Gate::None, fact)])
}

/// What to tell the user when a Codex agent's TUI never titles its terminal with its thread.
pub(crate) const NOT_READY_HINT: &str = "If Codex is up with no dialog, Bazhen didn't see it title its terminal with its thread: check that this Codex honours tui.terminal_title.";

/// The app-server's channel, or why there is none.
fn connected(channel: Option<&dyn ChannelPort>) -> Result<&dyn ChannelPort, LaunchError> {
    channel.ok_or_else(|| LaunchError::Unavailable("Codex's app-server isn't connected".to_owned()))
}

impl Harness for Codex {
    fn verbs(&self) -> Vec<UnaskedVerb> {
        let verb = |tool: AgentTool| UnaskedVerb {
            verb: tool.verb.to_owned(),
            read_only: tool.read_only,
        };
        AGENT_TOOLS.map(verb).to_vec()
    }

    fn opening(&self) -> Option<String> {
        Some(launch::opening())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            delivery: Delivery::Push,
            folds: false,
            wakes_after: Duration::ZERO,
            approvals: true,
            activity: ActivitySource::Channel,
            ready: ReadySource::Title,
        }
    }

    fn themes(&self) -> &'static [TuiTheme] {
        &THEMES
    }

    fn launch<'a>(
        &'a self,
        request: &'a LaunchRequest,
        channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        Box::pin(async move {
            request.fitting(HarnessId::Codex)?;
            let channel = connected(channel)?;
            self.starts.launch(request, &self.skills, channel).await
        })
    }

    fn resume<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a ExternalRef,
        channel: Option<&'a dyn ChannelPort>,
    ) -> Option<BoxFuture<'a, Result<LaunchSpec, LaunchError>>> {
        Some(Box::pin(async move {
            request.fitting(HarnessId::Codex)?;
            // What its last agent left running was ended with it, maybe unheard.
            self.threads().commands.forget(&session.id);
            self.starts
                .resume(request, &session.id, connected(channel)?)
                .await
        }))
    }

    fn past_sessions(
        &self,
        cwd: &str,
        channel: Option<Arc<dyn ChannelPort>>,
    ) -> BoxFuture<'static, Result<Vec<PastSession>, LaunchError>> {
        let cwd = cwd.to_owned();
        Box::pin(async move { launch::Starts::past(&cwd, connected(channel.as_deref())?).await })
    }

    fn models<'a>(
        &'a self,
        channel: Option<&'a dyn ChannelPort>,
        _run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Result<Vec<Model>, LaunchError>> {
        Box::pin(async move { models::list(connected(channel)?).await })
    }

    fn fork<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a str,
        channel: Option<&'a dyn ChannelPort>,
    ) -> BoxFuture<'a, Result<LaunchSpec, LaunchError>> {
        Box::pin(async move {
            request.fitting(HarnessId::Codex)?;
            self.starts
                .fork(request, session, connected(channel)?)
                .await
        })
    }

    fn instruct<'a>(
        &'a self,
        request: &'a LaunchRequest,
        session: &'a str,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(self.starts.instruct(request, session, channel))
    }

    fn remind<'a>(
        &'a self,
        text: &'a str,
        session: &'a str,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(launch::remind(text, session, channel))
    }

    /// The server keeps every thread, so any the agent was bound to can be resumed.
    fn can_resume(&self, _evidence: &Evidence<'_>) -> bool {
        true
    }

    /// A thread's turns go to whichever TUI the server last saw on it.
    fn session_held_alone(&self) -> bool {
        true
    }

    /// The thread a notification or a request names.
    fn route(&self, report: &Report<'_>) -> Option<SessionKey> {
        let (Report::Notification { params, .. } | Report::ServerRequest { params, .. }) = report
        else {
            return None;
        };
        thread_of(&Js::parse(params)?).map(SessionKey)
    }

    fn ingest(&self, report: Report<'_>, context: &IngestContext<'_>) -> Ingested {
        let bound = context.agent.is_some();
        match report {
            Report::Notification { method, params } => Js::parse(params)
                .map_or_else(Ingested::nothing, |params| {
                    facts(self.notification(method, &params, bound))
                }),
            Report::ServerRequest { method, params, id } => Js::parse(params)
                .map_or_else(Ingested::nothing, |params| {
                    self.request(method, &params, id, bound)
                }),
            Report::TerminalTitle { title: text } => {
                let ingested = title(text, context);
                // Back on its own thread, or the TUI gone: no move waits any longer.
                if let (Some(agent), [fact]) = (context.agent, ingested.observed.as_slice())
                    && matches!(fact.fact, Observed::Release | Observed::Ready { .. })
                {
                    self.threads().moves.remove(agent);
                }
                ingested
            }
            Report::Hook { .. } => Ingested::nothing(),
        }
    }

    /// The server wakes an idle thread for mail and holds it for a busy one's next turn, so it
    /// reaches an agent bound to a thread, unless the agent's mail is held.
    fn listening(&self, agent: &Listen) -> bool {
        agent.bound && !agent.held
    }

    fn skills_refused(&self) -> Option<&'static str> {
        self.skills.now()
    }

    /// Codex's one sign it is up is the title, and a build that ignores the setting never gives it.
    /// None are needed: its command starts only the server, and the daemon the TUI on it.
    fn launcher_files(&self) -> Option<Vec<LauncherFile>> {
        Some(Vec::new())
    }

    fn not_ready_hint(&self) -> Option<&'static str> {
        Some(NOT_READY_HINT)
    }

    /// A Codex agent with no thread has nowhere to take mail, and the sender hears so now. The
    /// reason qualifies "no agent <id>", as the TypeScript daemon's refusal did.
    fn accepts_mail(&self, agent: &AgentRef<'_>) -> Result<(), MailRefusal> {
        match agent.session {
            Some(_) => Ok(()),
            None => Err(MailRefusal {
                reason: "bound to a Codex thread".to_owned(),
            }),
        }
    }

    fn push<'a>(&'a self, mail: &'a Outgoing<'a>, port: &'a dyn PushPort) -> BoxFuture<'a, Pushed> {
        Box::pin(self.starts.push(mail, port))
    }

    fn lost<'a>(
        &'a self,
        session: &'a SessionRef,
        handed: &'a [Handed],
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<String>, StillWaits>> {
        let version = self.threads().version.clone();
        Box::pin(
            async move { launch::lost(&session.id, handed, version.as_deref(), channel).await },
        )
    }

    fn taken<'a>(
        &'a self,
        session: &'a SessionRef,
        handed: &'a [String],
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<String>, StillWaits>> {
        let version = self.threads().version.clone();
        Box::pin(
            async move { launch::taken(&session.id, handed, version.as_deref(), channel).await },
        )
    }

    fn go_on<'a>(
        &'a self,
        session: &'a SessionRef,
        handed: &'a [String],
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), StillWaits>> {
        Box::pin(launch::go_on(&session.id, handed, channel))
    }

    fn answer(&self, to: &Pending<'_>, with: Resolution<'_>) -> Answer {
        let Pending::ServerRequest { method, key } = to else {
            return Answer::Unavailable;
        };
        let result = match with {
            Resolution::Decision(decision, _) if approvals::takes_decision(method) => {
                approvals::approval_result(decision)
            }
            Resolution::Answers(given) => {
                let asked = self.threads().questions.remove(&key.key);
                let result = asked.and_then(|(_, asked)| approvals::question_result(&asked, given));
                let Some(result) = result else {
                    return Answer::Unavailable;
                };
                result
            }
            Resolution::Decision(..) | Resolution::Mail(_) | Resolution::Nothing => {
                return Answer::Unavailable;
            }
        };
        // The inbox answered it, so the server saying it was resolved settles nothing more.
        let mut t = self.threads();
        t.requests.retain(|_, (_, asked)| asked.key != key.key);
        t.asking.remove(&key.key);
        Answer::Rpc(result.to_string())
    }

    fn tell_reason(&self, to: &Pending<'_>, why: Why<'_>) -> Option<ServerCall> {
        let Pending::ServerRequest { key, .. } = to else {
            return None;
        };
        let t = self.threads();
        let (thread, asking) = t.asking.get(&key.key)?;
        Some(asking.told(thread, why))
    }

    fn session(&self) -> Option<Box<dyn Session>> {
        Some(Box::new(CodexSession::new(
            self.starts.clone(),
            Arc::clone(&self.threads),
        )))
    }

    /// The version the last handshake named, and the CLI's on the agents' `PATH`, if it answers
    /// within a second, as `bazhen doctor` waits on it. Whether the peer reader knows the server
    /// is the daemon's to read.
    fn doctor<'a>(
        &'a self,
        channel: Option<&'a dyn ChannelPort>,
        run: &'a dyn RunPort,
    ) -> BoxFuture<'a, Option<HarnessDoctor>> {
        Box::pin(async move {
            let argv = ["codex", "--version"].map(str::to_owned);
            let ran = run.run(&argv, CLI_TIMEOUT).await;
            let there = ran.is_ok();
            let cli = match ran {
                Ok(output) if output.code == Some(0) => session::cli_version(&output.stdout),
                Ok(_) | Err(_) => None,
            };
            let mut down = channel.and_then(ChannelPort::down);
            let mut command_socket = None;
            // A server being installed isn't waited for. One that is down is tried again, so what is
            // said of it holds now.
            if let Some(channel) = channel.filter(|_| !down.as_ref().is_some_and(|d| d.starting)) {
                let read = policy::read(channel, None).await.0.socket();
                down = channel.down();
                command_socket = down.is_none().then_some(read);
            }
            Some(HarnessDoctor {
                server: self.threads().version.clone(),
                cli,
                command_socket,
                server_down: down.filter(|_| there),
            })
        })
    }
}
