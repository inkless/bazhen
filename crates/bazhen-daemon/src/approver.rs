//! The approver: Claude Code or Codex, asked about each permission request before the human is, while
//! its switch is on. It is given the request as one JSON object, and says `yes`, `no` or `pass`, then
//! a line that says why. What it goes by is the rules'; the daemon only carries the answer.
//!
//! While it is asked the request is held as any is, with no item in the store yet, so whatever ends
//! the request ends it here too. A yes or a no opens the item and answers it in one write. Whatever
//! else it does, the item opens for the human, whose time starts then.

use std::sync::Arc;
use std::time::Duration;

use bazhen_core::text::hidden;
use bazhen_harness::ToolInput;
use bazhen_protocol::approver::TryApproverResponse;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{ApprovalDetail, ApprovalDetailField, AskedQuestion, AttentionKind};
use bazhen_protocol::mail_events::ApprovalDecision;
use bazhen_protocol::views::ApproverBy;
use bazhen_store::{AppendError, Approver, Asked, Because, Store, Writer as StoreWriter};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agents::Agents;
use crate::agents_shared::AgentsShared;
use crate::deny_after::Clock;
use crate::failure::failure_detail;
use crate::writer::Writer;
use bazhen_protocol::text::whole;

mod own;

use own::Answered;
pub(crate) use own::Own;

/// The most of an agent's last note the approver is given, in UTF-16 units.
const NOTE_MAX: usize = 4096;

/// What an item a harness asks opens with.
#[derive(Clone)]
pub(crate) struct Card {
    pub(crate) agent: AgentId,
    pub(crate) kind: AttentionKind,
    pub(crate) summary: String,
    pub(crate) detail: Option<ApprovalDetail>,
    /// The questions, for a question.
    pub(crate) asks: Vec<AskedQuestion>,
    pub(crate) use_id: Option<String>,
    pub(crate) main_agent: bool,
}

impl Card {
    /// Opens the item `id`; whether it did, which it doesn't for an agent gone or going.
    pub(crate) fn open(&self, w: &StoreWriter<'_>, id: &AttentionId) -> Result<bool, AppendError> {
        let asked = Asked {
            kind: self.kind.clone(),
            summary: &self.summary,
            detail: self.detail.clone(),
            asks: self.asks.clone(),
            tool_use_id: self.use_id.clone(),
            main_agent: self.main_agent,
        };
        w.ask_attention_as(id, &self.agent, asked)
    }
}

/// The approver a request that comes now is asked of. Where that can't be read, the human is asked.
pub(crate) fn in_force(shared: &AgentsShared, store: &Store) -> Option<Approver> {
    shared.own.as_ref()?;
    store.reads().approver().unwrap_or_else(|err| {
        tracing::warn!("bazhen: whether the approver is on couldn't be read: {err}");
        None
    })
}

/// Whether a model can be shown all of a request that it must judge. Of a tool that acts on a path
/// alone its longest text may be cut, as what a file is to hold often is. It is given all the
/// `input` kept, so what the card has room for of it doesn't count.
fn is_whole(detail: &ApprovalDetail, input: Option<&ToolInput>) -> bool {
    let on_a_path = detail.path.is_some() && detail.command.is_none() && detail.files.is_none();
    let shown = |field: &ApprovalDetailField| *field == ApprovalDetailField::Input;
    detail.cut.iter().all(shown) && (on_a_path || !input.is_some_and(|input| input.cut))
}

/// The rules it answers by, on or off, and what is wrong with the user's if they can't be used.
pub(crate) fn shown(own: Option<&Arc<Own>>) -> (Option<ApproverBy>, Option<String>) {
    match own.map(|own| own.rules()) {
        None => (None, None),
        Some(Ok(rules)) if rules.are_users => (Some(ApproverBy::UserRules), None),
        Some(Ok(_)) => (Some(ApproverBy::BazhenRules), None),
        Some(Err(why)) => (Some(ApproverBy::UserRules), Some(why)),
    }
}

/// Asks it about the sample, switched on or not: a real call of the model.
pub(crate) async fn tried(own: &Arc<Own>, store: &Writer) -> TryApproverResponse {
    match own.ask(store, &sample()).await {
        Ok(Some(answered)) => TryApproverResponse {
            exit_code: Some(0),
            problem: None,
            stdout: answered.text,
            stderr: String::new(),
        },
        Ok(None) => unanswered(
            "it was busy with other requests, or its rules changed: try again".to_owned(),
        ),
        Err(how) => unanswered(how),
    }
}

const fn unanswered(problem: String) -> TryApproverResponse {
    TryApproverResponse {
        exit_code: None,
        problem: Some(problem),
        stdout: String::new(),
        stderr: String::new(),
    }
}

/// A request the approver is asked about.
pub(crate) struct Asking {
    pub(crate) id: AttentionId,
    pub(crate) card: Card,
    pub(crate) input: Option<ToolInput>,
    /// The approver as it was when the request came: no other's answer counts.
    pub(crate) by: Approver,
    /// How long the human has, once they are asked.
    pub(crate) time: Option<Duration>,
    /// Cancelled as the request ends.
    pub(crate) over: CancellationToken,
}

#[derive(Debug, PartialEq, Eq)]
enum Said {
    Answer(ApprovalDecision, Because),
    Pass,
    /// How it failed, in words that hold nothing it said of the request.
    Failed(String),
}

impl Asking {
    pub(crate) async fn run(self, shared: AgentsShared, agents: Arc<Agents>) {
        let said = tokio::select! {
            biased;
            () = shared.stop.token().cancelled() => return,
            () = self.over.cancelled() => return,
            said = self.asked(&shared) => said,
        };
        if let Said::Answer(decision, because) = &said
            && crate::attention::approver_answered(&shared, &agents, &self, *decision, because)
                .await
        {
            return;
        }
        let by = self.by;
        self.left_to_the_human(&shared, &agents).await;
        if let Said::Failed(how) = said {
            let told = shared
                .store
                .run(move |store| match store.reads().approver()? {
                    Some(now) if now == by => store.approver_failed(&how),
                    // Touched since: its failure is no news.
                    _ => Ok(false),
                })
                .await;
            if !matches!(told, Ok(Ok(_))) {
                tracing::warn!("bazhen: that the approver failed couldn't be told: {told:?}");
            }
        }
    }

    /// What it says of the request.
    async fn asked(&self, shared: &AgentsShared) -> Said {
        let detail = self.card.detail.as_ref();
        let can_judge = detail.is_some_and(|detail| is_whole(detail, self.input.as_ref()));
        let Some(own) = shared.own.as_ref().filter(|_| can_judge) else {
            return Said::Pass;
        };
        let agent = self.card.agent.clone();
        let whose = shared
            .store
            .run(move |store| {
                let reads = store.reads();
                Ok::<_, rusqlite::Error>((
                    reads.agent_project(agent.as_str())?,
                    reads.last_note(&agent)?,
                ))
            })
            .await;
        let (project, note) = match whose {
            Ok(Ok(whose)) => whose,
            Ok(Err(err)) => return Said::Failed(err.to_string()),
            Err(err) => return Said::Failed(err.to_string()),
        };
        let words = given(
            detail,
            self.input.as_ref(),
            project.as_deref(),
            note.as_deref(),
        );
        match own.ask(&shared.store, &words).await {
            Ok(Some(answered)) => said(answered),
            Ok(None) => Said::Pass,
            Err(how) => Said::Failed(how),
        }
    }

    /// Opens the item for the human, whose time starts now, if the request still waits.
    async fn left_to_the_human(self, shared: &AgentsShared, agents: &Arc<Agents>) {
        let (clock, running) = self.time.map(Clock::start).unzip();
        let approvals = Arc::clone(&shared.hooks.approvals);
        let (id, card) = (self.id.clone(), self.card);
        let opened = shared
            .store
            .run(move |store| {
                if approvals.agent_of(&id).is_none() {
                    return Ok(false);
                }
                let opened = store.write(|w| card.open(w, &id));
                match &opened {
                    Ok(true) => approvals.asks_the_human(&id, clock),
                    // Nobody can be asked: its harness goes on as it would alone.
                    Ok(false) | Err(_) => drop(approvals.claim(&id)),
                }
                opened
            })
            .await;
        match opened {
            Ok(Ok(true)) => {
                if let Some(running) = running {
                    agents.spawn(running.run(shared.clone(), Arc::clone(agents), self.id));
                }
            }
            Ok(Ok(false)) => {}
            Ok(Err(err)) => tracing::warn!("bazhen: a request couldn't be opened: {err}"),
            Err(err) => tracing::warn!("bazhen: a request couldn't be opened: {err}"),
        }
    }
}

/// What it is given: the request as its item shows it, the tool's `input`, and who asks.
fn given(
    detail: Option<&ApprovalDetail>,
    input: Option<&ToolInput>,
    project: Option<&str>,
    note: Option<&str>,
) -> String {
    let mut given = json!(detail);
    if let Some(given) = given.as_object_mut() {
        // Only the card's: the input is given whole below, with the agent's own words in it.
        given.remove("says");
        given.remove("titled");
    }
    let last_note = note.map(|note| whole(note, NOTE_MAX));
    if let Some(Value::Array(cut)) = given.get_mut("cut") {
        cut.retain(|field| field != "input");
        if input.is_some_and(|input| input.cut) {
            cut.push(json!("input"));
        }
        if last_note != note {
            cut.push(json!("lastNote"));
        }
    }
    if let Some(given) = given.as_object_mut() {
        given.insert("input".to_owned(), json!(input.map(|input| &input.text)));
        given.insert("project".to_owned(), json!(project));
        given.insert("lastNote".to_owned(), json!(last_note));
    }
    given.to_string()
}

/// What a Try gives it: a request that changes nothing.
fn sample() -> String {
    let detail = ApprovalDetail {
        tool: "Bash".to_owned(),
        command: Some("ls".to_owned()),
        path: None,
        cwd: Some("/tmp".to_owned()),
        files: None,
        input: Vec::new(),
        says: None,
        titled: false,
        cut: Vec::new(),
    };
    given(Some(&detail), None, None, None)
}

/// What it `answered`: only just an answer and why is one.
fn said(answered: Answered) -> Said {
    let lines: Vec<&str> = answered.text.trim().lines().map(str::trim).collect();
    let (decision, because) = match lines[..] {
        ["pass", ..] => return Said::Pass,
        ["yes", because] => (ApprovalDecision::Allow, because),
        ["no", because] => (ApprovalDecision::Deny, because),
        _ => return not_an_answer(),
    };
    let because: String = because.chars().filter(|&c| !hidden(c)).collect();
    if because.is_empty() {
        return not_an_answer();
    }
    let because = Because {
        words: failure_detail(&because),
        rules: answered.rules,
    };
    Said::Answer(decision, because)
}

fn not_an_answer() -> Said {
    Said::Failed("what it said isn't an answer".to_owned())
}

#[cfg(test)]
pub(crate) mod tests;
