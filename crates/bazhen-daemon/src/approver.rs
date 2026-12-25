//! The approver: the program the human confirmed under the name [`APPROVER`], or Bazhen's own where
//! they have none, asked about each permission request before they are, while its switch is on. It
//! is given the request as one JSON object, and prints `yes`, `no` or `pass`, then a line that says
//! why. What it goes by is the script's own, or the rules'; the daemon only carries the answer.
//!
//! While it is asked the request is held as any is, with no item in the store yet, so whatever ends
//! the request ends it here too. A yes or a no opens the item and answers it in one write. Whatever
//! else the program does, the item opens for the human, whose time starts then.

use std::sync::Arc;
use std::time::Duration;

use bazhen_harness::ToolInput;
use bazhen_host_guard::OUTPUT_MAX;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{ApprovalDetail, AttentionKind};
use bazhen_protocol::mail_events::ApprovalDecision;
use bazhen_protocol::programs::{APPROVER, TryProgramResponse};
use bazhen_protocol::views::ApproverBy;
use bazhen_store::{AppendError, Approver, Asked, Because, Reads, Store, Writer as StoreWriter};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agents::Agents;
use crate::answers::Clock;
use crate::devices::whole;
use crate::failure::failure_detail;
use crate::programs::{ProgramError, Programs, hidden};
use crate::routes::Shared;

mod own;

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
            tool_use_id: self.use_id.clone(),
            main_agent: self.main_agent,
        };
        w.ask_attention_as(id, &self.agent, asked)
    }
}

/// The approver a request that comes now is asked of. Where that can't be read, the human is asked.
pub(crate) fn in_force(shared: &Shared, store: &Store) -> Option<Approver> {
    let on = store.reads().approver().unwrap_or_else(|err| {
        tracing::warn!("bazhen: whether the approver is on couldn't be read: {err}");
        None
    });
    on.filter(|on| on.is_script() || own_answers(shared.own.as_ref(), &shared.programs))
}

/// Whether Bazhen's own is there to answer where no script is confirmed: never in place of one
/// `config.toml` names, or may name where its programs can't be read, which waits to be confirmed or
/// was stopped.
fn own_answers(own: Option<&Arc<Own>>, programs: &Programs) -> bool {
    own.is_some() && programs.problem().is_none() && !programs.entries().contains_key(APPROVER)
}

/// Whether a model can be shown all of a request that it must judge. Of a tool that acts on a path
/// alone its longest text may be cut, as what a file is to hold often is.
fn is_whole(detail: &ApprovalDetail, input: Option<&ToolInput>) -> bool {
    let on_a_path = detail.path.is_some() && detail.command.is_none() && detail.files.is_none();
    detail.cut.is_empty() && (on_a_path || !input.is_some_and(|input| input.cut))
}

/// Who answers now, or would once the approver is switched on, and what is wrong with the user's
/// rules if they can't be used.
pub(crate) fn shown(
    reads: Reads<'_>,
    own: Option<&Arc<Own>>,
    programs: &Programs,
) -> rusqlite::Result<(Option<ApproverBy>, Option<String>)> {
    if reads.program_in_force(APPROVER)?.is_some() {
        return Ok((Some(ApproverBy::Script), None));
    }
    let stopped = reads.approver_on()? && reads.approver()?.is_none();
    let own = own.filter(|_| !stopped && own_answers(own, programs));
    Ok(match own.map(|own| own.rules()) {
        None => (None, None),
        Some(Ok(rules)) if rules.are_users => (Some(ApproverBy::UserRules), None),
        Some(Ok(_)) => (Some(ApproverBy::BazhenRules), None),
        Some(Err(why)) => (Some(ApproverBy::UserRules), Some(why)),
    })
}

/// Asks Bazhen's own about the sample, where it is who would answer: a real call of the model.
pub(crate) async fn try_own(shared: &Shared) -> Option<TryProgramResponse> {
    let own = shared.own.as_ref();
    let own = own.filter(|_| own_answers(own, &shared.programs))?;
    let script = shared
        .store
        .run(|store| store.reads().program_in_force(APPROVER));
    if !matches!(script.await, Ok(Ok(None))) {
        return None;
    }
    Some(match own.ask(&shared.store, &sample()).await {
        Ok(Some(answered)) => printed(answered.text),
        Ok(None) => unanswered(
            "it was busy with other requests, or its rules changed: try again".to_owned(),
        ),
        Err(how) => unanswered(how),
    })
}

/// An answer as a program would have printed it.
const fn printed(stdout: String) -> TryProgramResponse {
    TryProgramResponse {
        exit_code: Some(0),
        problem: None,
        stdout,
        stderr: String::new(),
    }
}

const fn unanswered(problem: String) -> TryProgramResponse {
    TryProgramResponse {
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
    /// How it failed, in words that hold nothing the program printed.
    Failed(String),
}

impl Asking {
    pub(crate) async fn run(self, shared: Shared, agents: Arc<Agents>) {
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
                    Some(now) if now == by => store.program_failed(APPROVER, &how),
                    // Touched since: its failure is no news.
                    _ => Ok(false),
                })
                .await;
            if !matches!(told, Ok(Ok(_))) {
                tracing::warn!("bazhen: that the approver failed couldn't be told: {told:?}");
            }
        }
    }

    /// What the program says of the request.
    async fn asked(&self, shared: &Shared) -> Said {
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
            self.card.detail.as_ref(),
            self.input.as_ref(),
            project.as_deref(),
            note.as_deref(),
        );
        if !self.by.is_script() {
            let detail = self.card.detail.as_ref();
            let can_judge = detail.is_some_and(|detail| is_whole(detail, self.input.as_ref()));
            let Some(own) = shared.own.as_ref().filter(|_| can_judge) else {
                return Said::Pass;
            };
            return match own.ask(&shared.store, &words).await {
                Ok(Some(answered)) => said(&printed(answered.text), Some(answered.rules)),
                Ok(None) => Said::Pass,
                Err(how) => Said::Failed(how),
            };
        }
        let (programs, name) = (&shared.programs, APPROVER.to_owned());
        match programs.run(&shared.store, name, words.as_bytes()).await {
            Ok(ran) => said(&ran, None),
            // Stopped since: the human wants no answer of its.
            Err(ProgramError::NotConfirmed(_)) => Said::Pass,
            Err(err) => Said::Failed(err.to_string()),
        }
    }

    /// Opens the item for the human, whose time starts now, if the request still waits.
    async fn left_to_the_human(self, shared: &Shared, agents: &Arc<Agents>) {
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

/// What the program is given: the request as its item shows it, the tool's `input`, and who asks.
fn given(
    detail: Option<&ApprovalDetail>,
    input: Option<&ToolInput>,
    project: Option<&str>,
    note: Option<&str>,
) -> String {
    let mut given = json!(detail);
    let last_note = note.map(|note| whole(note, NOTE_MAX));
    if let Some(Value::Array(cut)) = given.get_mut("cut") {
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
pub(crate) fn sample() -> String {
    let detail = ApprovalDetail {
        tool: "Bash".to_owned(),
        command: Some("ls".to_owned()),
        path: None,
        cwd: Some("/tmp".to_owned()),
        files: None,
        cut: Vec::new(),
    };
    given(Some(&detail), None, None, None)
}

/// What a run that ended as `ran` answers: only one that ended well and printed just an answer and
/// why gives one.
fn said(ran: &TryProgramResponse, rules: Option<String>) -> Said {
    if let Some(how) = crate::alert::failure(ran) {
        return Said::Failed(how);
    }
    // Cut, it may have said more.
    if ran.stdout.len() >= OUTPUT_MAX {
        return not_an_answer();
    }
    let lines: Vec<&str> = ran.stdout.trim().lines().map(str::trim).collect();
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
    let words = failure_detail(&because);
    Said::Answer(decision, Because { words, rules })
}

fn not_an_answer() -> Said {
    Said::Failed("what it printed isn't an answer".to_owned())
}

#[cfg(test)]
pub(crate) mod tests;
