//! What an opencode agent asks the human for, as its starter passes it on: opencode's own request,
//! the tool call it is for, and the folder the session is in. And the reply opencode takes.

use bazhen_core::mail::quote_labels;
use bazhen_protocol::mail::{ApprovalDetail, ApprovalDetailField};
use bazhen_protocol::mail_events::ApprovalDecision;
use serde_json::json;

use crate::js::Js;
use crate::title::{self, Title};
use crate::{HookOutput, Observed, ToolInput, ToolKey};

/// opencode's requests that are shown by more than their name.
const RUN: &str = "shell";
const EDIT: &str = "edit";
const READ: &str = "read";
const OUTSIDE: &str = "external_directory";
const FETCH: &str = "webfetch";
const SEARCH: &str = "websearch";

/// The request for a permission in `payload`, by the agent on `session` or a subagent of it.
pub(super) fn permission(payload: &Js, session: &str) -> Option<(ToolKey, Observed)> {
    let request = Request::of(payload)?;
    let asker = request.asked.field("sessionID").and_then(Js::as_str);
    let key = ToolKey {
        key: request.id.to_owned(),
        caller: asker.filter(|id| *id != session).map(str::to_owned),
        prompt_id: None,
    };
    let title = request.title();
    let mut detail = request.detail();
    detail.titled = title.whole;
    let fact = Observed::ApprovalAsked {
        key: key.clone(),
        summary: title.text,
        question: false,
        detail: Some(detail),
        input: request.input(),
    };
    Some((key, fact))
}

/// The questions of the form in `payload`. One that takes any text can be answered in the inbox,
/// and any other form on opencode's screen.
pub(super) fn question(payload: &Js, session: &str) -> Option<(ToolKey, Observed)> {
    let form = payload.field("form")?;
    let id = form.field("id").and_then(Js::as_str)?;
    let asker = form.field("sessionID").and_then(Js::as_str);
    let Js::Array(fields) = form.field("fields")? else {
        return None;
    };
    let key = ToolKey {
        key: id.to_owned(),
        caller: asker.filter(|id| *id != session).map(str::to_owned),
        prompt_id: None,
    };
    let questions: Vec<_> = fields.iter().filter_map(asked).collect();
    let summary = if questions.is_empty() {
        "The agent asks you a question".to_owned()
    } else {
        crate::text::question(&questions.join(" / "))
    };
    let takes_text = |field: &Js| {
        field.field("type").and_then(Js::as_str) == Some("string")
            && matches!(field.field("custom"), Some(Js::Bool(true)))
    };
    let fact = match fields.as_slice() {
        [only] if takes_text(only) => Observed::ApprovalAsked {
            key: key.clone(),
            summary,
            question: true,
            detail: None,
            input: None,
        },
        _ => Observed::QuestionAsked {
            key: key.clone(),
            summary,
        },
    };
    Some((key, fact))
}

/// A field's question, and the answers it offers.
fn asked(field: &Js) -> Option<String> {
    let text = |of: &Js, name| of.field(name).and_then(Js::as_str).map(str::to_owned);
    let question = text(field, "description").or_else(|| text(field, "title"))?;
    let offered: Vec<_> = match field.field("options") {
        Some(Js::Array(options)) => options.iter().filter_map(|o| text(o, "label")).collect(),
        _ => Vec::new(),
    };
    Some(if offered.is_empty() {
        question
    } else {
        format!("{question} ({})", offered.join(", "))
    })
}

struct Request<'a> {
    asked: &'a Js,
    id: &'a str,
    action: &'a str,
    /// What it asks to act on. For a command line these are the commands opencode reads in it,
    /// without what joins them.
    resources: Vec<&'a str>,
    /// What the tool was called with, where the starter found the call.
    call: Option<&'a Js>,
    /// The folder of the session.
    cwd: Option<&'a str>,
}

impl<'a> Request<'a> {
    fn of(payload: &'a Js) -> Option<Self> {
        let asked = payload.field("permission")?;
        let text = |name| {
            let text = asked.field(name).and_then(Js::as_str);
            text.filter(|text| !text.is_empty())
        };
        let Js::Array(resources) = asked.field("resources")? else {
            return None;
        };
        let call = payload.field("call").and_then(|call| call.field("input"));
        Some(Self {
            asked,
            id: text("id")?,
            action: text("action")?,
            resources: resources.iter().map(Js::as_str).collect::<Option<_>>()?,
            call: call.filter(|input| matches!(input, Js::Object(_))),
            cwd: payload.field("cwd").and_then(Js::as_str),
        })
    }

    fn called(&self, name: &str) -> Option<&'a str> {
        self.call?.field(name).and_then(Js::as_str)
    }

    fn command(&self) -> Option<&'a str> {
        self.called("command")
    }

    /// The one path it asks to read or to leave its folder for.
    fn path(&self) -> Option<&'a str> {
        match self.resources.as_slice() {
            [path] if [READ, OUTSIDE].contains(&self.action) => Some(path),
            _ => None,
        }
    }

    /// Whether its resources say nothing: `*` is all opencode gives for a tool with none.
    fn names_nothing(&self) -> bool {
        self.resources.iter().all(|resource| *resource == "*")
    }

    /// The commands opencode reads in a line that isn't known.
    fn commands(&self) -> Option<String> {
        (self.action == RUN && self.command().is_none()).then(|| self.resources.join("\n"))
    }

    fn title(&self) -> Title {
        let commands = self.commands();
        match (self.action, self.command().or(commands.as_deref())) {
            (RUN, Some(line)) => {
                let title = title::command("", line);
                // What joins the commands isn't known, so not even one says it whole.
                let whole = title.whole && commands.is_none();
                Title { whole, ..title }
            }
            (EDIT, _) => title::change("Edit", &crate::detail::files(&self.resources), self.cwd),
            (OUTSIDE, line) => match self.path() {
                Some(path) => {
                    let title = title::on_path("Reach outside its folder:", path, None);
                    let whole = title.whole && line.is_none();
                    Title { whole, ..title }
                }
                None => Title::words("Reach outside its folder"),
            },
            (READ, _) if let Some(path) = self.path() => title::on_path("Read", path, self.cwd),
            (FETCH, _) if let [address] = self.resources[..] => title::fetch(address),
            (SEARCH, _) => Title::words("Search the web"),
            _ => Title::words(self.action),
        }
    }

    fn detail(&self) -> ApprovalDetail {
        let line = self.command();
        let commands = self.commands();
        let cwd = self.called("workdir").or(self.cwd);
        let command = line.or(commands.as_deref());
        let mut detail = crate::detail::approval(self.action, command, self.path(), cwd);
        // Without the line it is not known what it runs, so nobody is to take it as shown whole.
        let unknown = commands.is_some() || (self.action == OUTSIDE && self.call.is_none());
        if unknown && !detail.cut.contains(&ApprovalDetailField::Command) {
            detail.cut.push(ApprovalDetailField::Command);
        }
        let runs = self.action == RUN;
        detail.says = self
            .called("description")
            .filter(|_| runs)
            .and_then(crate::detail::says);
        let beside = self.beside();
        let beside = beside.iter().filter(|(name, value)| {
            !(runs && name == "description" && matches!(value, Js::String(_)))
        });
        let beside = beside.map(|(name, value)| (name.as_str(), value));
        detail = crate::detail::with_input(detail, beside);
        // Without the call nobody knows all it asks.
        if self.call.is_none() && !detail.cut.contains(&ApprovalDetailField::Input) {
            detail.cut.push(ApprovalDetailField::Input);
        }
        if self.action == EDIT {
            let files = crate::detail::files(&self.resources);
            return crate::detail::changing(detail, files);
        }
        detail
    }

    /// What it asks beside the command, the path, the files and the folder its detail shows.
    fn beside(&self) -> Vec<(String, Js)> {
        let mut beside: Vec<(String, Js)> = match self.call {
            Some(Js::Object(given)) => given
                .iter()
                .filter(|(name, value)| {
                    !(["command", "workdir"].contains(&name.as_str())
                        && matches!(value, Js::String(_)))
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let shown = self.action == EDIT
            || self.path().is_some()
            || self.names_nothing()
            || self.command().is_some_and(|line| self.resources == [line]);
        // Named apart from what a tool is called with, so that neither passes for the other.
        let mut add = |name: &str| {
            if let Some(value) = self.asked.field(name) {
                beside.push((format!("permission.{name}"), value.clone()));
            }
        };
        if !shown {
            add("resources");
        }
        add("message");
        if self.call.is_none() {
            add("metadata");
        }
        beside
    }

    /// All of it as JSON, said to be cut where the call isn't known.
    fn input(&self) -> Option<ToolInput> {
        let known = crate::detail::rest(&Js::Object(self.beside()), |_, _| false);
        if self.call.is_some() {
            return known;
        }
        Some(ToolInput {
            text: known.map_or_else(|| "{}".to_owned(), |known| known.text),
            cut: true,
        })
    }
}

/// The reply to a request for a permission. An allow is for this one request: what the person
/// always allows is theirs to say, in opencode. The model reads a refusal's message.
pub(super) fn decided(decision: ApprovalDecision, reason: Option<&str>) -> HookOutput {
    let reply = match decision {
        ApprovalDecision::Allow => json!({ "decision": "once" }),
        ApprovalDecision::Deny => {
            let message =
                reason.map_or_else(|| "Denied from the Bazhen inbox.".to_owned(), quote_labels);
            json!({ "decision": "reject", "message": message })
        }
    };
    HookOutput {
        stdout: reply.to_string(),
        ..HookOutput::quiet()
    }
}

/// The human's answer to a question, which the starter gives to the form's one field.
pub(super) fn answered(text: &str) -> HookOutput {
    HookOutput {
        stdout: json!({ "text": text }).to_string(),
        ..HookOutput::quiet()
    }
}
