//! Mail out to a harness, and the answers to what it holds open.

use crate::ToolKey;
use crate::launch::SessionRef;
use bazhen_protocol::mail_events::ApprovalDecision;

/// A message the daemon hands a harness that takes mail by push.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Outgoing<'a> {
    pub message_id: &'a str,
    pub body: &'a str,
    /// The agent's session, which the message goes into.
    pub session: Option<&'a SessionRef>,
}

/// A message's body is mail: it shows only how long it is.
impl std::fmt::Debug for Outgoing<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Outgoing")
            .field("message_id", &self.message_id)
            .field("body", &self.body.len())
            .field("session", &self.session)
            .finish()
    }
}

/// What one push did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushed {
    /// The harness took it; `offline` when it was stored for its server to pick up later.
    Accepted { offline: bool },
    /// It failed this time, and may be tried again. The daemon logs `detail`, so it never holds
    /// the message's text.
    Failed { detail: String },
    /// Not now: it stays queued, to be pushed when the harness can take it.
    NotNow,
}

/// Why a harness refuses mail for an agent at send time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailRefusal {
    pub reason: String,
}

/// What the agent the daemon would send to holds, for whether its harness takes mail now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentRef<'a> {
    pub session: Option<&'a SessionRef>,
}

/// What the daemon held open and now answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending<'a> {
    Waiter,
    Fold,
    Approval,
    /// A question a hook asked, by the key it was asked under, which holds what the adapter needs
    /// to answer it.
    Question {
        key: &'a ToolKey,
    },
    /// A request from the harness's server, by its method and the key its approval was asked
    /// under, from which the adapter reads which request to answer.
    ServerRequest {
        method: &'a str,
        key: &'a ToolKey,
    },
}

/// The human's answer to one question: which of the answers it offers they picked, by their places,
/// and words of their own, or either alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Given {
    pub picks: Vec<usize>,
    pub words: String,
}

/// The words are what the human wrote: they show only how long they are.
impl std::fmt::Debug for Given {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Given")
            .field("picks", &self.picks)
            .field("words", &self.words.len())
            .finish()
    }
}

/// How the daemon resolved what it held.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Resolution<'a> {
    /// The agent's queued mail, oldest first, which the answer hands over as much of as fits.
    Mail(&'a [Mail<'a>]),
    /// The answer to an approval, and why, if a denial says why.
    Decision(ApprovalDecision, Option<&'a str>),
    /// The human's answers to what was asked at once, one for each question in its order.
    Answers(&'a [Given]),
    /// Nothing came: the harness decides, as it would have alone.
    Nothing,
}

/// A text answer and a denial's reason are what the human wrote: each shows only how long it is.
impl std::fmt::Debug for Resolution<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mail(value) => f.debug_tuple("Mail").field(value).finish(),
            Self::Decision(value, reason) => f
                .debug_tuple("Decision")
                .field(value)
                .field(&reason.map(str::len))
                .finish(),
            Self::Answers(value) => f.debug_tuple("Answers").field(value).finish(),
            Self::Nothing => f.write_str("Nothing"),
        }
    }
}

/// Why a request is denied, by whose words they are.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Why<'a> {
    Human(&'a str),
    /// The daemon's own, as nobody answered.
    Daemon(&'a str),
}

impl<'a> Why<'a> {
    pub fn text(self) -> &'a str {
        match self {
            Self::Human(text) | Self::Daemon(text) => text,
        }
    }
}

/// The human's words show only how long they are.
impl std::fmt::Debug for Why<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Human(_) => "Human",
            Self::Daemon(_) => "Daemon",
        };
        f.debug_tuple(name).field(&self.text().len()).finish()
    }
}

/// One message handed over, and when it was first offered if it was before.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mail<'a> {
    pub id: &'a str,
    pub body: &'a str,
    pub first_offered: Option<&'a str>,
}

/// A message's body is mail: it shows only how long it is.
impl std::fmt::Debug for Mail<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mail")
            .field("id", &self.id)
            .field("body", &self.body.len())
            .field("first_offered", &self.first_offered)
            .finish()
    }
}

/// The answer to what the daemon held.
#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    /// What a hook prints and exits with.
    Hook(HookOutput),
    /// A server request's JSON result.
    Rpc(String),
    /// It can't be answered now: the request's server has gone.
    Unavailable,
}

/// An RPC answer may carry mail or the human's reply: it shows only how long it is.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hook(value) => f.debug_tuple("Hook").field(value).finish(),
            Self::Rpc(value) => f.debug_tuple("Rpc").field(&value.len()).finish(),
            Self::Unavailable => f.write_str("Unavailable"),
        }
    }
}

/// A request to a harness's server.
#[derive(Clone, PartialEq)]
pub struct ServerCall {
    pub method: &'static str,
    pub params: serde_json::Value,
}

/// Its params may carry the human's words: they show only how long they are.
impl std::fmt::Debug for ServerCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerCall")
            .field("method", &self.method)
            .field("params", &self.params.to_string().len())
            .finish()
    }
}

/// What a hook client prints and exits with, verbatim; it knows no harness format.
#[derive(Clone, PartialEq, Eq)]
pub struct HookOutput {
    pub exit_code: u8,
    pub stdout: String,
    pub stderr: String,
    /// The messages it hands the harness, by id, which the daemon records as offered.
    pub carried: Vec<String>,
}

/// A hook's output is the mail it hands the harness: each stream shows only how long it is.
impl std::fmt::Debug for HookOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HookOutput")
            .field("exit_code", &self.exit_code)
            .field("stdout", &self.stdout.len())
            .field("stderr", &self.stderr.len())
            .field("carried", &self.carried)
            .finish()
    }
}

impl HookOutput {
    /// Nothing printed, exit 0: the harness goes on as it would.
    pub fn quiet() -> Self {
        Self {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
            carried: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn mail_shows_how_long_its_body_is_but_never_the_body() {
        let outgoing = Outgoing {
            message_id: "msg_1",
            body: "export TOKEN=s3cret",
            session: None,
        };
        hides_the_secret(&outgoing, &["body: 19", "\"msg_1\""]);
        let mail = [Mail {
            id: "msg_1",
            body: "export TOKEN=s3cret",
            first_offered: None,
        }];
        hides_the_secret(&mail[0], &["body: 19", "\"msg_1\""]);
        hides_the_secret(&Resolution::Mail(&mail), &["body: 19", "Mail("]);
    }

    #[test]
    fn a_text_answer_shows_how_long_it_is_but_never_the_text() {
        let given = Given {
            picks: vec![1],
            words: "export TOKEN=s3cret".to_owned(),
        };
        hides_the_secret(&Resolution::Answers(&[given]), &["words: 19", "Answers("]);
        let answer = Answer::Rpc(r#"{"answer":"export TOKEN=s3cret"}"#.to_owned());
        hides_the_secret(&answer, &["Rpc(32)"]);
    }

    #[test]
    fn a_hook_output_shows_how_long_its_streams_are_but_never_their_text() {
        let output = HookOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: "export TOKEN=s3cret".to_owned(),
            carried: vec!["msg_1".to_owned()],
        };
        hides_the_secret(&output, &["stdout: 0", "stderr: 19", "exit_code: 2"]);
    }
}
