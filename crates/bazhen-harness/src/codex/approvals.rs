//! The app-server's requests for the human: an approval to run a command or change files, a
//! question, an MCP server's elicitation or a grant of more permissions, and the results that
//! answer them.

use super::wire::{field, nullish_string, object, optional_bool, optional_string, string, truthy};
use crate::asked::{Questions, Sent, has_only, is_chip, questions as questions_of};
use crate::js::Js;
use crate::title::{self, Title};
use crate::{Given, ServerCall, ToolInput, Why};
use bazhen_core::mail::quote_labels;
use bazhen_protocol::mail::{ApprovalDetail, ApprovalFiles};
use bazhen_protocol::mail_events::ApprovalDecision;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashSet;

/// A request for the human's approval, as the daemon acts on it.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Approval {
    pub(super) thread_id: String,
    /// The tool call it is for.
    pub(super) item_id: String,
    /// Its own id, where the item asks more than once.
    pub(super) own_id: Option<String>,
    pub(super) summary: String,
    pub(super) detail: ApprovalDetail,
    pub(super) input: Option<ToolInput>,
    pub(super) asking: Option<Asking>,
}

/// The turn an approval was asked in, and what it asked to do, as the agent is told it.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Asking {
    pub(super) turn_id: String,
    pub(super) to: String,
}

/// It quotes the tool call that asked: it shows only how long it is.
impl std::fmt::Debug for Asking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asking")
            .field("turn_id", &self.turn_id)
            .field("to", &self.to.len())
            .finish()
    }
}

/// `text` as a JSON string, so that a command's own words can't pass for the owner's around it.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The most characters of a command its agent is told it by: it may be a whole script.
const TOLD_COMMAND_CHARS: usize = 200;

impl Asking {
    fn of(params: &Js, command: bool, asked: Option<&str>) -> Option<Self> {
        let turn_id = string(params, "turnId")?.to_owned();
        let to = match (command, asked) {
            (false, _) => "change files".to_owned(),
            (true, None) => "run a command".to_owned(),
            (true, Some(asked)) => match asked.char_indices().nth(TOLD_COMMAND_CHARS) {
                Some((end, _)) => format!("run {}", quoted(&format!("{}…", asked.get(..end)?))),
                None => format!("run {}", quoted(asked)),
            },
        };
        Some(Self { turn_id, to })
    }

    /// The request that puts `why` into the turn on `thread`, which its next model request reads,
    /// as the owner's words only where they are. It goes before the denial, which may still fail, as
    /// when the terminal answers first.
    pub(super) fn told(&self, thread: &str, why: Why<'_>) -> ServerCall {
        let text = match why {
            Why::Human(reason) => {
                format!(
                    "About your request to {}, the owner says: {reason}",
                    self.to
                )
            }
            Why::Daemon(reason) => format!("About your request to {}: {reason}", self.to),
        };
        ServerCall {
            method: "turn/steer",
            params: json!({
                "threadId": thread,
                "expectedTurnId": self.turn_id,
                "input": [{ "type": "text", "text": quote_labels(&text) }],
            }),
        }
    }
}

/// A summary quotes the tool call that asked: it shows only how long it is.
impl std::fmt::Debug for Approval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approval")
            .field("thread_id", &self.thread_id)
            .field("item_id", &self.item_id)
            .field("own_id", &self.own_id)
            .field("summary", &self.summary.len())
            .field("detail", &self.detail)
            .field("input", &self.input)
            .field("asking", &self.asking)
            .finish()
    }
}

/// Whether a request is answered with a decision, allow or deny: an approval to run a command or
/// change files. Any other is answered otherwise, or not by Bazhen.
pub(super) fn takes_decision(method: &str) -> bool {
    method == "item/commandExecution/requestApproval" || changes_files(method)
}

/// Whether a request is to change files, which it names none of: its patch's `item/started` did.
pub(super) fn changes_files(method: &str) -> bool {
    method == "item/fileChange/requestApproval"
}

/// The patch an `item/started` tells, by its item's id, and the files it changes: none known where
/// any of them can't be read.
pub(super) fn read_patch(method: &str, params: &Js) -> Option<(String, ApprovalFiles)> {
    if method != "item/started" {
        return None;
    }
    let item = field(params, "item")?;
    if string(item, "type")? != "fileChange" {
        return None;
    }
    let id = string(item, "id")?.to_owned();
    let files = changed(item).map(|names| crate::detail::files(&names));
    Some((id, files.unwrap_or_default()))
}

/// The files a patch changes, a renamed one by both its names.
fn changed(item: &Js) -> Option<Vec<&str>> {
    let Some(Js::Array(changes)) = field(item, "changes") else {
        return None;
    };
    let mut names = Vec::new();
    for change in changes {
        names.push(string(change, "path")?);
        let kind = field(change, "kind")?;
        match string(kind, "type")? {
            "add" | "delete" => {}
            "update" => match field(kind, "move_path")? {
                Js::Null => {}
                Js::String(to) => names.push(to),
                _ => return None,
            },
            _ => return None,
        }
    }
    Some(names)
}

/// The shells Codex runs a model's line in, where they are kept.
const SHELLS: [&str; 6] = [
    "/bin/bash",
    "/bin/sh",
    "/bin/zsh",
    "/usr/bin/bash",
    "/usr/bin/sh",
    "/usr/bin/zsh",
];

/// The line the model asked to run, without the shell Codex wraps it in: `/bin/bash -lc '…'`. All
/// of `command` where it isn't just that, or its quotes can't be undone exactly.
pub(super) fn unwrapped(command: &str) -> Cow<'_, str> {
    let script = || {
        let (shell, rest) = command.split_once(' ')?;
        let (flag, script) = rest.split_once(' ')?;
        let wraps = SHELLS.contains(&shell) && ["-lc", "-c"].contains(&flag);
        if wraps { one_word(script) } else { None }
    };
    script().map_or(Cow::Borrowed(command), Cow::Owned)
}

/// What a shell reads `text` as, where that is one word it changes nothing in; none for any other.
fn one_word(text: &str) -> Option<String> {
    let mut word = String::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match c {
            '\'' => loop {
                match rest.next()? {
                    '\'' => break,
                    c => word.push(c),
                }
            },
            '"' => loop {
                match rest.next()? {
                    '"' => break,
                    '$' | '`' => return None,
                    '\\' => match rest.next()? {
                        c @ ('"' | '\\' | '$' | '`') => word.push(c),
                        _ => return None,
                    },
                    c => word.push(c),
                }
            },
            '\\' => word.push(rest.next().filter(|c| *c != '\n')?),
            c if c.is_ascii_alphanumeric() || "_-./:=@%+,".contains(c) => word.push(c),
            _ => return None,
        }
    }
    (!word.is_empty()).then_some(word)
}

/// Why Codex asks, in the agent's words or its own, without the command, which it often repeats:
/// `` `<command>` requires approval by policy `` says nothing else.
fn said(reason: &str, asked: Option<&str>) -> Option<String> {
    let repeated = asked.and_then(|asked| reason.strip_prefix(&format!("`{asked}` ")));
    match repeated {
        Some("requires approval by policy") => None,
        rest => crate::detail::says(rest.unwrap_or(reason)),
    }
}

/// What a request for a command asks for beside running it, as its title starts with it.
fn beside(params: &Js) -> &'static str {
    let Some(more @ Js::Object(_)) = field(params, "additionalPermissions") else {
        return "";
    };
    let asks = |name| more.field(name).is_some_and(|asked| *asked != Js::Null);
    match (asks("network"), asks("fileSystem")) {
        (true, true) => "With network access and access to more files: ",
        (true, false) => "With network access: ",
        (false, true) => "With access to more files: ",
        (false, false) => "With more permissions: ",
    }
}

/// An approval to run a command or change files, as one for the inbox (foundation-design §5.8);
/// none for any other request, which is not Bazhen's to answer.
pub(super) fn read_approval(method: &str, params: &Js) -> Option<Approval> {
    if !takes_decision(method) {
        return None;
    }
    let command = method == "item/commandExecution/requestApproval";
    let thread_id = string(params, "threadId")?;
    let item_id = string(params, "itemId")?;
    let asked = nullish_string(params, "command").ok()?;
    let reason = nullish_string(params, "reason").ok()?;
    let host = field(params, "networkApprovalContext").and_then(|to| string(to, "host"));
    let line = truthy(asked).map(unwrapped);
    let title = match (command, host, line.as_deref()) {
        (true, Some(host), _) => Title::words(&format!("{}Connect to {host}", beside(params))),
        (true, None, Some(line)) => title::command(beside(params), line),
        (true, None, None) => Title::words(&format!("{}Run a command", beside(params))),
        (false, ..) => title::change(CHANGE, &ApprovalFiles::default(), None),
    };
    let mut detail = if command {
        // A directory that isn't a string leaves the approval as it is, only without one.
        let cwd = nullish_string(params, "cwd").ok().flatten();
        crate::detail::approval("commandExecution", asked, None, cwd)
    } else {
        // Codex takes an allow for this one request, whatever root it asks for.
        let root = nullish_string(params, "grantRoot").ok().flatten();
        crate::detail::approval("fileChange", None, root, None)
    };
    let shown: &[&str] = if command {
        &["command", "cwd"]
    } else {
        &["grantRoot"]
    };
    let is_shown = |name: &str, value: &Js| match value {
        Js::Null => true,
        Js::String(_) => IDS.contains(&name) || shown.contains(&name),
        Js::Number(_) => name == "startedAtMs",
        _ => false,
    };
    let input = crate::detail::rest(params, is_shown);
    detail.says = truthy(reason).and_then(|reason| said(reason, asked));
    detail.titled = title.whole;
    if let Js::Object(fields) = params {
        let rest = fields.iter().filter(|(name, value)| {
            !is_shown(name, value) && name != "reason" && !OFFERS.contains(&name.as_str())
        });
        let rest = rest.map(|(name, value)| (name.as_str(), value));
        detail = crate::detail::with_input(detail, rest);
    }
    Some(Approval {
        thread_id: thread_id.to_owned(),
        item_id: item_id.to_owned(),
        own_id: nullish_string(params, "approvalId")
            .ok()?
            .map(str::to_owned),
        input,
        asking: Asking::of(params, command, line.as_deref()),
        summary: title.text,
        detail,
    })
}

/// The fields that say which request it is, not what it asks.
const IDS: [&str; 4] = ["threadId", "turnId", "itemId", "approvalId"];

/// The fields that say how a client may show a request and answer it, not what it asks: a person
/// answers it here with an allow or a deny for this one time.
const OFFERS: [&str; 5] = [
    "availableDecisions",
    "commandActions",
    "kind",
    "proposedExecpolicyAmendment",
    "proposedNetworkPolicyAmendments",
];

/// What a title says a request to change files does to them.
const CHANGE: &str = "Change";

/// The title of a request to change `files`: Codex doesn't say which folder it is in.
pub(super) fn change_title(files: &ApprovalFiles) -> String {
    title::change(CHANGE, files, None).text
}

/// The result that answers an approval request with the inbox's decision.
pub(super) fn approval_result(decision: ApprovalDecision) -> Value {
    let decision = match decision {
        ApprovalDecision::Allow => "accept",
        ApprovalDecision::Deny => "decline",
    };
    json!({ "decision": decision })
}

/// A request that asks the human something other than allow or deny. The inbox answers the questions
/// of the agent itself, unless one is of a secret; the TUI takes the rest.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Question {
    pub(super) thread_id: String,
    /// The tool call it is for; none for an elicitation, which names none.
    pub(super) item_id: Option<String>,
    /// What tells it apart on its thread, the same when a resumed thread sends it again: its tool
    /// call, or for an elicitation its server and message, since it names no call.
    pub(super) key: String,
    pub(super) asked: Questions,
    /// What each question is answered by, where the inbox may answer them.
    pub(super) answers: Vec<Answers>,
}

/// What a question is answered by: its id, and the labels it offers.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Answers {
    pub(super) id: String,
    labels: Vec<String>,
}

/// The labels quote what an agent works on: they show only how many they are.
impl std::fmt::Debug for Answers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answers")
            .field("id", &self.id)
            .field("labels", &self.labels.len())
            .finish()
    }
}

/// A key may hold an elicitation's message, and a summary quotes the question: each shows only how
/// long it is.
impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question")
            .field("thread_id", &self.thread_id)
            .field("item_id", &self.item_id)
            .field("key", &self.key.len())
            .field("asked", &self.asked)
            .field("answers", &self.answers)
            .finish()
    }
}

/// One of a `requestUserInput`'s questions.
struct Asked<'a> {
    id: &'a str,
    sent: Sent<'a>,
    secret: bool,
}

fn asked(value: &Js) -> Option<Asked<'_>> {
    let id = string(value, "id")?;
    let question = string(value, "question")?;
    let other = optional_bool(value, "isOther").ok()?;
    let secret = optional_bool(value, "isSecret").ok()?;
    let option = |option| {
        Some((
            string(option, "label")?,
            optional_string(option, "description").ok()?,
        ))
    };
    let options: Vec<_> = match value.field("options") {
        None | Some(Js::Null) => Vec::new(),
        Some(Js::Array(options)) => options.iter().map(option).collect::<Option<_>>()?,
        Some(_) => return None,
    };
    Some(Asked {
        id,
        sent: Sent {
            question,
            picks_only: !options.is_empty() && other != Some(true),
            options,
            many: false,
        },
        secret: secret == Some(true),
    })
}

/// Whether the inbox shows all `question` holds, but for a header that is only a chip.
fn is_plain(question: &Js) -> bool {
    let known = ["id", "header", "question", "isOther", "isSecret", "options"];
    let options = match question.field("options") {
        Some(Js::Array(options)) => options.as_slice(),
        _ => &[],
    };
    let mut options = options.iter();
    has_only(question, &known)
        && is_chip(question.field("header"))
        && options.all(|option| has_only(option, &["label", "description"]))
}

fn user_input(params: &Js) -> Option<Question> {
    let thread_id = string(params, "threadId")?;
    let item_id = string(params, "itemId")?;
    let Some(Js::Array(questions)) = field(params, "questions") else {
        return None;
    };
    let asked = questions.iter().map(asked).collect::<Option<Vec<_>>>()?;
    let mut ids = HashSet::new();
    // A secret is typed where it is asked, never through the inbox.
    let here =
        questions.iter().all(is_plain) && asked.iter().all(|one| !one.secret && ids.insert(one.id));
    let answers = asked.iter().map(|one| Answers {
        id: one.id.to_owned(),
        labels: one
            .sent
            .options
            .iter()
            .map(|(label, _)| (*label).to_owned())
            .collect(),
    });
    let answers = answers.collect();
    let texts: Vec<_> = asked.iter().map(|one| one.sent.question).collect();
    let sent = asked.into_iter().map(|one| one.sent).collect();
    Some(Question {
        thread_id: thread_id.to_owned(),
        item_id: Some(item_id.to_owned()),
        key: item_id.to_owned(),
        asked: questions_of(&texts, Some(sent), here),
        answers,
    })
}

fn elicitation(params: &Js) -> Option<Question> {
    let thread_id = string(params, "threadId")?;
    let server = string(params, "serverName")?;
    let message = optional_string(params, "message").ok()?;
    let summary = format!(
        "{server} asks: {}",
        message.unwrap_or("input in the terminal")
    );
    let key = Js::Array(vec![
        Js::String("elicitation".to_owned()),
        Js::String(server.to_owned()),
        message.map_or(Js::Null, |m| Js::String(m.to_owned())),
    ]);
    Some(Question {
        thread_id: thread_id.to_owned(),
        item_id: None,
        key: key.stringify(),
        asked: Questions::of_the_terminal(&summary),
        answers: Vec::new(),
    })
}

fn permissions(params: &Js) -> Option<Question> {
    let thread_id = string(params, "threadId")?;
    let item_id = string(params, "itemId")?;
    let summary = match truthy(nullish_string(params, "reason").ok()?) {
        Some(reason) => format!("Grant more permissions ({reason})"),
        None => "Grant more permissions".to_owned(),
    };
    Some(Question {
        thread_id: thread_id.to_owned(),
        item_id: Some(item_id.to_owned()),
        key: item_id.to_owned(),
        asked: Questions::of_the_terminal(&summary),
        answers: Vec::new(),
    })
}

/// A request as a question for the inbox, or none for any other request.
pub(super) fn read_question(method: &str, params: &Js) -> Option<Question> {
    match method {
        "item/tool/requestUserInput" => user_input(params),
        "mcpServer/elicitation/request" => elicitation(params),
        "item/permissions/requestApproval" => permissions(params),
        _ => None,
    }
}

/// The result that answers each of the questions `asked` with what the human has `given`, as the TUI
/// writes it: the label picked, then their words as a note to it. Words alone are the answer. None
/// where they don't fit what was asked.
pub(super) fn question_result(asked: &[Answers], given: &[Given]) -> Option<Value> {
    if asked.len() != given.len() {
        return None;
    }
    let answer = |(asked, given): (&Answers, &Given)| {
        let picked = given.picks.iter().map(|&at| asked.labels.get(at).cloned());
        let mut texts: Vec<_> = picked.collect::<Option<_>>()?;
        let note = if texts.is_empty() { "" } else { "user_note: " };
        texts.extend(given.own_words().map(|words| format!("{note}{words}")));
        Some((asked.id.clone(), json!({ "answers": texts })))
    };
    let answers = asked.iter().zip(given).map(answer);
    Some(json!({ "answers": Value::Object(answers.collect::<Option<_>>()?) }))
}

/// The id of one of the app-server's own requests, unique on its connection.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum RequestId {
    Number(f64),
    Text(String),
}

/// The request a `serverRequest/resolved` notification says was answered, by another client or
/// the TUI; none for any other notification.
pub(super) fn read_resolved(method: &str, params: &Js) -> Option<RequestId> {
    if method != "serverRequest/resolved" {
        return None;
    }
    match object(params)?.field("requestId")? {
        Js::Number(n) => Some(RequestId::Number(*n)),
        Js::String(s) => Some(RequestId::Text(s.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn an_approval_shows_how_long_its_summary_is_but_never_the_summary() {
        let approval = Approval {
            thread_id: "t1".to_owned(),
            item_id: "i1".to_owned(),
            own_id: None,
            input: Some(crate::detail::input("export TOKEN=s3cret")),
            summary: "export TOKEN=s3cret".to_owned(),
            detail: ApprovalDetail {
                tool: "commandExecution".to_owned(),
                command: Some("export TOKEN=s3cret".to_owned()),
                path: None,
                cwd: None,
                files: None,
                input: Vec::new(),
                says: None,
                titled: false,
                cut: Vec::new(),
            },
            asking: Some(Asking {
                turn_id: "turn-1".to_owned(),
                to: "run export TOKEN=s3cret".to_owned(),
            }),
        };
        hides_the_secret(
            &approval,
            &[
                "summary: 19",
                "\"t1\"",
                "commandExecution",
                "turn-1",
                "to: 23",
            ],
        );
    }

    #[test]
    fn a_question_shows_how_long_its_key_and_summary_are_but_never_their_text() {
        let question = Question {
            thread_id: "t1".to_owned(),
            item_id: None,
            key: "export TOKEN=s3cret".to_owned(),
            asked: questions_of(&["export TOKEN=s3cret"], None, false),
            answers: vec![Answers {
                id: "q1".to_owned(),
                labels: vec!["export TOKEN=s3cret".to_owned()],
            }],
        };
        hides_the_secret(
            &question,
            &["key: 19", "summary: 19", "\"t1\"", "labels: 1"],
        );
    }
}
