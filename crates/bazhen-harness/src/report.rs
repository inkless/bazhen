//! What a harness reports, and the facts and reply an adapter reads from it.

use crate::detail::ToolInput;
use crate::launch::{ModelInUse, SessionRef};
use bazhen_core::cost::Spent;
use bazhen_protocol::agent_events::{CompactedSign, ReadySign};
use bazhen_protocol::agents::{ActivityValue, BackgroundItem, Usage, UsageLimit};
use bazhen_protocol::ids::AgentId;

/// One report from a harness.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Report<'a> {
    /// A hook the launch installed, by its event, with the harness's own input as JSON.
    Hook { event: &'a str, payload: &'a [u8] },
    /// A notification over the harness's own server, with its params as JSON.
    Notification { method: &'a str, params: &'a [u8] },
    /// A request from the harness's own server, which the daemon answers with [`Answer::Rpc`].
    ///
    /// [`Answer::Rpc`]: crate::Answer::Rpc
    ServerRequest {
        method: &'a str,
        params: &'a [u8],
        /// The request's id as JSON text, such as `7` or `"a"`, as a notification that it was
        /// resolved names it.
        id: &'a str,
    },
    /// The title the agent's terminal shows, as the terminal's runtime reports it.
    TerminalTitle { title: &'a str },
}

/// A hook's payload and a server's params are the harness's JSON, which may quote a prompt or a
/// tool's input: each shows only how long it is.
impl std::fmt::Debug for Report<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hook { event, payload } => f
                .debug_struct("Hook")
                .field("event", event)
                .field("payload", &payload.len())
                .finish(),
            Self::Notification { method, params } => f
                .debug_struct("Notification")
                .field("method", method)
                .field("params", &params.len())
                .finish(),
            Self::ServerRequest { method, params, id } => f
                .debug_struct("ServerRequest")
                .field("method", method)
                .field("params", &params.len())
                .field("id", id)
                .finish(),
            Self::TerminalTitle { title } => f
                .debug_struct("TerminalTitle")
                .field("title", title)
                .finish(),
        }
    }
}

/// What the daemon holds for the reporting agent that an adapter reads a report against.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IngestContext<'a> {
    /// The agent the report is for: the one a hook names, once the daemon has identified it, or
    /// the one bound to the session [`crate::Harness::route`] found for a channel's report.
    pub agent: Option<&'a AgentId>,
    /// The agent's messages a prompt may carry as a wake handed them over: written or offered
    /// before, and not yet seen, by id.
    pub offered: &'a [String],
    /// The session the agent is bound to, against which a harness tells a terminal title naming
    /// it from one naming another.
    pub session: Option<&'a SessionRef>,
    /// Whether the agent works on another computer, as its launch recorded: what it asks there is
    /// answered on its own screen alone.
    pub elsewhere: bool,
    /// The launcher the agent was started through, as far as a report is read by it; none for one
    /// started by its harness's own command.
    pub launcher: Option<ThroughLauncher>,
}

/// An agent started through a launcher, which may leave its harness no way to say how full its
/// context is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThroughLauncher {
    /// The tokens its launch has its harness shorten its context at; none for the harness's own.
    pub shortened_at: Option<u64>,
}

/// What an adapter read from one report.
#[derive(Debug, Clone, PartialEq)]
pub struct Ingested {
    pub observed: Vec<Keyed>,
    /// Which of the harness's sessions made the report, when it says.
    pub origin: Option<Origin>,
    pub reply: Reply,
    /// What the daemon must find of the report's session to hold the reply; when it doesn't, it
    /// answers quiet, or tells a waiter to ask again while the agent's start isn't recorded.
    pub reply_gate: Gate,
}

impl Ingested {
    /// A report that says nothing and wants no answer.
    pub fn nothing() -> Self {
        Self {
            observed: Vec::new(),
            origin: None,
            reply: Reply::Quiet,
            reply_gate: Gate::None,
        }
    }
}

/// What the report's sender is answered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Nothing: the harness goes on as it would.
    Quiet,
    /// This output, now.
    Now(crate::HookOutput),
    /// Held open until the daemon resolves it, then answered by [`crate::Harness::answer`].
    Hold(Held),
}

/// A report the daemon holds open, and what it waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// The waiter, answered with mail when some comes, which wakes an idle session.
    Waiter,
    /// A tool call's end in the turn `prompt_id`, answered at once with any queued mail folded
    /// into the turn.
    Fold { prompt_id: String },
    /// A permission request, answered from the inbox within `wait_ms`, or left to the TUI. None
    /// for one with no deadline: the TUI asks the same request, and whichever answers first wins.
    Approval { key: ToolKey, wait_ms: Option<u64> },
}

/// A fact, who it is about, and what the daemon must find of the report's session to apply it.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyed {
    pub key: Key,
    pub gate: Gate,
    pub fact: Observed,
}

/// What the daemon must find of the session a report came from before it applies a fact or
/// holds a reply. It asks once per report, and skips what doesn't pass, keeping the order of the
/// rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Nothing: whichever of the agent's sessions or subagents made the report.
    None,
    /// That it came from the agent's session, or a subagent of it: a subagent says what the
    /// agent is doing too, another session never does.
    InSession,
    /// That it came from the agent's own session and no subagent: one that takes or confirms
    /// mail. A report with a [`Observed::SessionStarted`] may first move the agent's binding to
    /// its session, which then passes.
    Owner,
}

impl Keyed {
    pub(crate) fn agent(agent: &AgentId, gate: Gate, fact: Observed) -> Self {
        Self {
            key: Key::Agent(agent.clone()),
            gate,
            fact,
        }
    }
}

/// Who a fact is about. A report over a harness's server may belong to no agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// An agent, as a hook names the one it ran for.
    Agent(AgentId),
    /// A session of the harness's, such as a thread: the daemon finds the agents on it by their
    /// stored external refs, and never parses one itself.
    Session(SessionKey),
    /// The harness as a whole: its account, whose limits cover every agent on it, and what its
    /// server announces to all of them.
    Account,
}

/// A harness session as its reports name it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey(pub String);

/// Which of the harness's sessions made a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub session: Option<SessionRef>,
    /// Where that session's conversation is kept, as an absolute path.
    pub transcript: Option<String>,
    /// One of the session's subagents, by its id, when one made the report.
    pub subagent: Option<String>,
}

/// One fact a report gives, which the daemon turns into events. A report's facts come in the
/// order the daemon applies them, each under its [`Gate`]: a turn's end settles the mail it took
/// before its activity is recorded.
#[derive(Clone, PartialEq)]
pub enum Observed {
    /// The report came from the agent's session: when it passes [`Gate::Owner`] and came from the
    /// TUI the daemon started, the TUI is up.
    Ready {
        sign: ReadySign,
    },
    /// The session started or started over, which may move the agent's binding; `compacted` when
    /// it only compacted the session the agent is in.
    SessionStarted {
        compacted: bool,
    },
    Compacted {
        sign: CompactedSign,
    },
    /// The last completed summary in a session snapshot, empty before the first.
    LastSummary {
        id: String,
        sign: CompactedSign,
    },
    Activity(HarnessActivity),
    Usage {
        usage: Usage,
        /// What the session has spent, when the report says.
        spent: Option<Spent>,
    },
    /// What the session has spent, from a harness that reports it apart from its usage.
    Spent(Spent),
    /// How many tokens the session's context holds, and how many its model's window takes, when
    /// the report says.
    Filled {
        tokens: u64,
        window: Option<u64>,
        /// The whole percent it holds of the size its harness shortens it at, when the report says.
        share: Option<u8>,
    },
    /// The model the session is on, from a harness that says it apart from its usage.
    Model(ModelInUse),
    /// The account's usage limits, under [`Key::Account`].
    AccountLimits(Vec<UsageLimit>),
    /// The server unloaded the session, so its facts stop until [`crate::Session::reload`] picks
    /// it up again.
    Unloaded,
    /// The server couldn't start the agent's tools for the session, which goes on without them: why,
    /// when it says.
    ToolsFailed {
        why: Option<String>,
    },
    /// The new connection picked the session up again ([`crate::Session::connected`]), and never
    /// one it failed to: the requests the server sends for it come again, so one asked on an
    /// earlier connection that doesn't was lost with the server that held it.
    Resumed,
    /// The server started a session, under [`Key::Account`]: each follow that is pending, or gave
    /// up, and [`crate::Session::may_follow_to`] it, is tried again.
    SessionAnnounced {
        session: SessionKey,
    },
    /// A tool call started, keyed as the permission request about it will be.
    ToolStarted {
        key: ToolKey,
        use_id: String,
    },
    /// A tool call ended.
    ToolSettled {
        use_id: String,
    },
    /// A permission request the inbox can answer.
    ApprovalAsked {
        key: ToolKey,
        summary: String,
        /// What it asks to do, where the harness says.
        detail: Option<bazhen_protocol::mail::ApprovalDetail>,
        /// What the tool is called with, where its harness says it.
        input: Option<ToolInput>,
    },
    /// A question for the human, or several at once.
    QuestionAsked {
        key: ToolKey,
        summary: String,
        /// Each question, with the answers it offers; none where they can't be shown whole.
        asks: Vec<bazhen_protocol::mail::AskedQuestion>,
        /// Whether the inbox takes the answer, or only the harness's own screen.
        here: bool,
    },
    /// Every request only the TUI can take an answer to that waits now, each with its summary: any
    /// asked before that isn't among them is over.
    AskedOnScreen(Vec<(ToolKey, String)>),
    /// Where the server elsewhere was seen that the session is on, and the session's folder as it
    /// names that; none while it can't be reached.
    SeenAt(Option<(std::net::SocketAddr, String)>),
    /// A request the inbox could answer was settled elsewhere.
    ApprovalSettled {
        key: ToolKey,
        how: Settled,
    },
    /// A prompt started a turn, carrying these of [`IngestContext::offered`] as a wake handed
    /// them over.
    PromptStarted {
        prompt_id: Option<String>,
        carries: Vec<String>,
    },
    TurnStarted,
    /// A turn ended, whoever's session it ran in: the questions it asked are over.
    TurnOver,
    TurnEnded {
        prompt_id: Option<String>,
    },
    TurnFailed {
        prompt_id: Option<String>,
        /// The harness's name for the error, such as `server_error`.
        error: Option<String>,
    },
    /// A message the agent sent with the harness's own messaging, in the tool call `use_id`.
    MessageObserved {
        use_id: String,
        sent: SentMessage,
    },
    /// A message the harness has, which its agent will read: a server's, under the session it was
    /// taken on, or a hook's, from the agent's own session.
    MailTaken {
        message_id: String,
    },
    SubagentStarted {
        id: String,
    },
    SubagentStopped {
        id: String,
    },
    /// A turn of the agent's own ended while the subagents in `running` still work. With `others`,
    /// more of them may, which the harness didn't say.
    SubagentsLeft {
        running: Vec<String>,
        others: bool,
    },
    /// All the agent's session has in the background: as a turn of its own ended, or `live`, from
    /// a harness that tells each change of it as it comes.
    Background {
        items: Vec<BackgroundItem>,
        live: bool,
    },
    /// These of what it had in the background, by their ids, have ended.
    BackgroundOver(Vec<String>),
    /// A subagent stopped, whoever's session it ran in: the requests it made are over.
    SubagentOver {
        id: String,
    },
    /// Hold the agent's mail: its TUI is moving between sessions.
    Hold,
    Release,
    /// The terminal's title isn't the agent's session: it names another, or perhaps none at all.
    /// [`Session::follow`](crate::Session::follow) reads the candidate, and leaves the agent
    /// untracked when it names no session.
    TitleNames {
        candidate: String,
    },
}

/// What asks the human something, less what is its own.
fn asks_human<'a, 'b>(
    f: &'a mut std::fmt::Formatter<'b>,
    name: &str,
    key: &ToolKey,
    summary: &str,
) -> std::fmt::DebugStruct<'a, 'b> {
    let mut asked = f.debug_struct(name);
    asked.field("key", key).field("summary", &summary.len());
    asked
}

/// A summary quotes the tool call or question that asked: it shows only how long it is.
impl std::fmt::Debug for Observed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ready { sign } => f.debug_struct("Ready").field("sign", sign).finish(),
            Self::SessionStarted { compacted } => f
                .debug_struct("SessionStarted")
                .field("compacted", compacted)
                .finish(),
            Self::Compacted { sign } => f.debug_struct("Compacted").field("sign", sign).finish(),
            Self::LastSummary { .. } => f.write_str("LastSummary"),
            Self::Activity(value) => f.debug_tuple("Activity").field(value).finish(),
            Self::Usage { usage, spent } => f
                .debug_struct("Usage")
                .field("usage", usage)
                .field("spent", spent)
                .finish(),
            Self::Spent(value) => f.debug_tuple("Spent").field(value).finish(),
            Self::Filled {
                tokens,
                window,
                share,
            } => write!(f, "Filled({tokens} of {window:?}, share {share:?})"),
            Self::Model(value) => f.debug_tuple("Model").field(value).finish(),
            Self::AccountLimits(value) => f.debug_tuple("AccountLimits").field(value).finish(),
            Self::Unloaded => f.write_str("Unloaded"),
            Self::Resumed => f.write_str("Resumed"),
            Self::ToolsFailed { why } => f.debug_struct("ToolsFailed").field("why", why).finish(),
            Self::SessionAnnounced { session } => write!(f, "SessionAnnounced({session:?})"),
            Self::ToolStarted { key, use_id } => f
                .debug_struct("ToolStarted")
                .field("key", key)
                .field("use_id", use_id)
                .finish(),
            Self::ToolSettled { use_id } => write!(f, "ToolSettled({use_id:?})"),
            Self::ApprovalAsked {
                key,
                summary,
                detail,
                input,
            } => asks_human(f, "ApprovalAsked", key, summary)
                .field("detail", detail)
                .field("input", input)
                .finish(),
            Self::QuestionAsked {
                key,
                summary,
                asks,
                here,
            } => asks_human(f, "QuestionAsked", key, summary)
                .field("asks", asks)
                .field("here", here)
                .finish(),
            Self::AskedOnScreen(asked) => write!(f, "AskedOnScreen({})", asked.len()),
            Self::SeenAt(seen) => f.debug_tuple("SeenAt").field(seen).finish(),
            Self::ApprovalSettled { key, how } => f
                .debug_struct("ApprovalSettled")
                .field("key", key)
                .field("how", how)
                .finish(),
            Self::PromptStarted { prompt_id, carries } => f
                .debug_struct("PromptStarted")
                .field("prompt_id", prompt_id)
                .field("carries", carries)
                .finish(),
            Self::TurnStarted => f.write_str("TurnStarted"),
            Self::TurnOver => f.write_str("TurnOver"),
            Self::TurnEnded { prompt_id } => f
                .debug_struct("TurnEnded")
                .field("prompt_id", prompt_id)
                .finish(),
            Self::TurnFailed { prompt_id, error } => f
                .debug_struct("TurnFailed")
                .field("prompt_id", prompt_id)
                .field("error", error)
                .finish(),
            Self::MessageObserved { use_id, sent } => f
                .debug_struct("MessageObserved")
                .field("use_id", use_id)
                .field("sent", sent)
                .finish(),
            Self::MailTaken { message_id } => f
                .debug_struct("MailTaken")
                .field("message_id", message_id)
                .finish(),
            Self::SubagentStarted { id } => with_id(f, "SubagentStarted", id),
            Self::SubagentStopped { id } => with_id(f, "SubagentStopped", id),
            Self::SubagentsLeft { running, others } => f
                .debug_struct("SubagentsLeft")
                .field("running", running)
                .field("others", others)
                .finish(),
            Self::Background { items, live } => with_items(f, items, *live),
            Self::BackgroundOver(ids) => f.debug_tuple("BackgroundOver").field(ids).finish(),
            Self::SubagentOver { id } => with_id(f, "SubagentOver", id),
            Self::Hold => f.write_str("Hold"),
            Self::Release => f.write_str("Release"),
            Self::TitleNames { candidate } => f
                .debug_struct("TitleNames")
                .field("candidate", candidate)
                .finish(),
        }
    }
}

fn with_items(
    f: &mut std::fmt::Formatter<'_>,
    items: &[BackgroundItem],
    live: bool,
) -> std::fmt::Result {
    let mut shown = f.debug_struct("Background");
    shown.field("items", &items).field("live", &live).finish()
}

/// Shows a fact called `name` that carries only an `id`.
fn with_id(
    f: &mut std::fmt::Formatter<'_>,
    name: &str,
    id: &dyn std::fmt::Debug,
) -> std::fmt::Result {
    f.debug_struct(name).field("id", id).finish()
}

/// Which tool call a permission request is about, as far as the harness says: who made it, in
/// which prompt, and the call itself. A request carries no call id, so it is matched to the
/// started call with the same key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ToolKey {
    /// The text that keys the call, equal for the same call however it is reported.
    pub key: String,
    /// The subagent that made it, by its id; none for the agent's own.
    pub caller: Option<String>,
    pub prompt_id: Option<String>,
}

/// A key holds the tool call's whole input, which may be a command with a secret: it shows only how
/// long it is.
impl std::fmt::Debug for ToolKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolKey")
            .field("key", &self.key.len())
            .field("caller", &self.caller)
            .field("prompt_id", &self.prompt_id)
            .finish()
    }
}

impl ToolKey {
    /// Whether the agent itself made the call, as opposed to one of its subagents.
    pub fn main_agent(&self) -> bool {
        self.caller.is_none()
    }
}

/// How a request the inbox could answer was settled elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    AnsweredInTui,
    Superseded,
    AgentClosed,
    Stale,
}

/// What a report says the agent is doing, before the daemon stamps and records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessActivity {
    pub value: ActivityValue,
    pub detail: Option<String>,
    pub limit: Option<LimitStop>,
}

impl HarnessActivity {
    pub(crate) fn of(value: ActivityValue) -> Self {
        Self {
            value,
            detail: None,
            limit: None,
        }
    }
}

/// A turn's end the account's limit may have caused: `Quota` when the harness names the usage
/// limit, `Rate` for a rate limit it can't tell from one that passes in moments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitStop {
    Quota,
    Rate,
}

/// A message the agent sent with the harness's own messaging, as its report gives it.
#[derive(Clone, PartialEq, Eq)]
pub struct SentMessage {
    /// The session's name as the agent wrote it.
    pub to: String,
    pub text: String,
    pub summary: Option<String>,
    /// Whether the harness said it was sent.
    pub accepted: bool,
}

/// What an agent sent, and its summary, are mail: each shows only how long it is.
impl std::fmt::Debug for SentMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentMessage")
            .field("to", &self.to)
            .field("text", &self.text.len())
            .field("summary", &self.summary.as_ref().map(String::len))
            .field("accepted", &self.accepted)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_report_shows_how_long_its_json_is_but_never_the_json() {
        let json = br#"{"prompt":"export TOKEN=s3cret"}"#;
        let reports = [
            Report::Hook {
                event: "UserPromptSubmit",
                payload: json,
            },
            Report::Notification {
                method: "item/started",
                params: json,
            },
            Report::ServerRequest {
                method: "item/tool/requestUserInput",
                params: json,
                id: "7",
            },
        ];
        for report in reports {
            hides_the_secret(&report, &["32"]);
        }
        hides_the_secret(&reports[0], &["payload: 32", "UserPromptSubmit"]);
        hides_the_secret(&reports[2], &["params: 32", "id: \"7\""]);
    }

    #[test]
    fn an_asked_approval_shows_how_long_its_summary_is_but_never_the_summary() {
        let key = ToolKey {
            key: "Bash".to_owned(),
            caller: None,
            prompt_id: None,
        };
        let asked = Observed::ApprovalAsked {
            key: key.clone(),
            summary: "export TOKEN=s3cret".to_owned(),
            detail: None,
            input: Some(crate::detail::input("export TOKEN=s3cret")),
        };
        hides_the_secret(&asked, &["summary: 19", "text: 19"]);
        let question = Observed::QuestionAsked {
            key: key.clone(),
            summary: "export TOKEN=s3cret".to_owned(),
            asks: vec![bazhen_protocol::mail::AskedQuestion {
                question: Some("export TOKEN=s3cret".to_owned()),
                options: Vec::new(),
                many: false,
                picks_only: false,
            }],
            here: true,
        };
        hides_the_secret(
            &question,
            &["summary: 19", "question: Some(19)", "here: true"],
        );
        let on_screen = Observed::AskedOnScreen(vec![(key, "export TOKEN=s3cret".to_owned())]);
        hides_the_secret(&on_screen, &["AskedOnScreen(1)"]);
    }

    #[test]
    fn a_tool_key_shows_how_long_it_is_but_never_the_call() {
        let key = ToolKey {
            key: r#"["main",null,"Bash",{"command":"export TOKEN=s3cret"}]"#.to_owned(),
            caller: Some("helper".to_owned()),
            prompt_id: None,
        };
        hides_the_secret(&key, &["key: 54", "\"helper\""]);
    }

    #[test]
    fn a_sent_message_shows_how_long_it_is_but_never_the_text() {
        let sent = SentMessage {
            to: "lead".to_owned(),
            text: "export TOKEN=s3cret".to_owned(),
            summary: Some("export TOKEN=s3cret".to_owned()),
            accepted: true,
        };
        hides_the_secret(&sent, &["text: 19", "summary: Some(19)", "\"lead\""]);
    }
}
