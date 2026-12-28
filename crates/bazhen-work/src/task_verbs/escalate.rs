//! `POST /v1/escalations`: an agent's question or problem, put in the human's inbox; and
//! `POST /v1/escalations/{id}/withdraw`: the agent takes it back.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, LayerTx, PathId, RouteCore, SUMMARY_MAX, Undelivered, length, printable,
    printable_lines,
};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::{
    AnswerOption, AskedQuestion, DismissAttentionRequest, DismissAttentionResponse,
};
use bazhen_protocol::tasks::{EscalateRequest, EscalateResponse};
use serde::Serialize;

use super::{Granting, answer, check_caller, once_in};
use crate::attention::{ESCALATION, fell};

/// The most UTF-16 units the first line of a question may be: it is the question's title.
const TITLE_MAX: usize = 120;

/// How many answers a question that offers any may offer.
const OPTIONS: std::ops::RangeInclusive<usize> = 2..=4;

/// The most UTF-16 units an answer to pick may be, and its label, what stands before the colon.
const OPTION_MAX: usize = 200;
const LABEL_MAX: usize = 80;

/// What ends the option an agent recommends.
const RECOMMENDED: &str = "(recommended)";

/// The escalation as the TypeScript daemon kept it under its key.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptEscalate<'a> {
    caller: Option<&'a str>,
    summary: &'a str,
    /// Left out where there are none, as in every question kept before there were any.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    options: &'a [String],
}

/// `POST /v1/escalations`: puts an agent's question in the human's inbox. Only an agent escalates; the human has nobody to escalate to. It sends
/// no mail, so it answers on a daemon that runs no agents.
pub(crate) async fn escalate(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    body: Bytes,
) -> Response {
    answer(escalated(&core, &caller, &body).await)
}

async fn escalated(
    core: &RouteCore,
    caller: &Caller,
    body: &[u8],
) -> Result<EscalateResponse, Granting> {
    let req = edge::<EscalateRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&KeptEscalate {
                caller: by.as_ref().map(AgentId::as_str),
                summary: &req.summary,
                options: &req.options,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                Escalating {
                    caller: by.as_ref(),
                    summary: &req.summary,
                    options: &req.options,
                }
                .record(tx)
            })
        })
        .await?
}

/// An escalation, as its caller asks it.
struct Escalating<'a> {
    caller: Option<&'a AgentId>,
    summary: &'a str,
    options: &'a [String],
}

/// `text` without the `(recommended)` at its end, and whether it had one.
fn recommended(text: &str) -> (&str, bool) {
    let at = text.len().saturating_sub(RECOMMENDED.len());
    match (text.get(..at), text.get(at..)) {
        (Some(rest), Some(end)) if end.eq_ignore_ascii_case(RECOMMENDED) => (rest.trim_end(), true),
        _ => (text, false),
    }
}

/// The answer to pick that an agent wrote as `written`: its label, and after a colon and a space
/// what it means, with `(recommended)` at the end of either.
fn option_of(written: &str) -> Result<AnswerOption, Undelivered> {
    let written = printable(written);
    let long = length(&written);
    if long > OPTION_MAX {
        return Err(Undelivered::invalid(format!(
            "an option is {long} characters, over the {OPTION_MAX} it may be: put what it takes to \
             choose in the question's text"
        )));
    }
    let (rest, whole) = recommended(&written);
    let (label, why) = rest.split_once(": ").unwrap_or((rest, ""));
    let (label, ahead) = recommended(label.trim_end().trim_end_matches(':').trim_end());
    if label.is_empty() {
        return Err(Undelivered::invalid(
            "an option has no words to pick: write the answer, then what it means after a colon"
                .to_owned(),
        ));
    }
    let long = length(label);
    if long > LABEL_MAX {
        return Err(Undelivered::invalid(format!(
            "an option's answer is {long} characters, over the {LABEL_MAX} it may be: make it \
             short, and say what it means after a colon"
        )));
    }
    Ok(AnswerOption {
        label: label.to_owned(),
        why: Some(why.trim().to_owned()).filter(|why| !why.is_empty()),
        recommended: whole || ahead,
    })
}

/// The answers to pick that an agent wrote as `written`, as the item keeps them; nothing for none.
fn offered(written: &[String]) -> Result<Vec<AskedQuestion>, Undelivered> {
    if written.is_empty() {
        return Ok(Vec::new());
    }
    if !OPTIONS.contains(&written.len()) {
        return Err(Undelivered::invalid(format!(
            "a question has from {} to {} options, or none, not {}: the human can always answer in \
             their own words",
            OPTIONS.start(),
            OPTIONS.end(),
            written.len()
        )));
    }
    let mut options: Vec<AnswerOption> = Vec::with_capacity(written.len());
    for written in written {
        let option = option_of(written)?;
        if options.iter().any(|other| other.label == option.label) {
            return Err(Undelivered::invalid(
                "two options have the same answer: the human couldn't tell which they pick"
                    .to_owned(),
            ));
        }
        options.push(option);
    }
    if options.iter().filter(|option| option.recommended).count() > 1 {
        return Err(Undelivered::invalid(format!(
            "more than one option ends with {RECOMMENDED}: recommend one, or none"
        )));
    }
    Ok(vec![AskedQuestion {
        question: None,
        options,
        many: false,
    }])
}

impl Escalating<'_> {
    /// Checks it as the TypeScript daemon did, in its order, and raises it.
    fn record(&self, tx: &LayerTx<'_>) -> Result<EscalateResponse, Granting> {
        let Some(caller) = self.caller else {
            return Err(refused(Refusal::Forbidden, "only an agent escalates"));
        };
        check_caller(tx, Some(caller))?;
        let length = length(self.summary);
        if length > SUMMARY_MAX {
            return Err(Undelivered::invalid(format!(
                "the question is {length} characters, over the {SUMMARY_MAX} one may be: put \
                 the rest in a file of your task's folder, or your project's, and give the file's \
                 whole path, which is a link there"
            ))
            .into());
        }
        let text = printable_lines(self.summary);
        if text.is_empty() {
            return Err(Undelivered::invalid(
                "the summary has nothing printable: say what the human should know".to_owned(),
            )
            .into());
        }
        let title = self::length(text.split('\n').next().unwrap_or_default());
        if title > TITLE_MAX {
            return Err(Undelivered::invalid(format!(
                "the first line is {title} characters, over the {TITLE_MAX} it may be, as it is \
                 the title: put the question alone there, and below it, after a line break, only \
                 what they need to decide. Two decisions are two questions"
            ))
            .into());
        }
        let asks = offered(self.options)?;
        let attention_id = tx.raise_asked(ESCALATION, caller, &text, asks)?;
        Ok(EscalateResponse { attention_id })
    }
}

/// What a withdrawal's key is kept for.
#[derive(Serialize)]
struct KeptWithdraw<'a> {
    caller: Option<&'a str>,
    withdraw: &'a str,
}

/// `POST /v1/escalations/{id}/withdraw`: closes an open question of the calling agent's own, which
/// no longer needs the human. The agent is told nothing, as it is the one who knows.
pub(crate) async fn withdraw(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(id): PathId,
    body: Bytes,
) -> Response {
    answer(withdrawn(&core, &caller, id, &body).await)
}

async fn withdrawn(
    core: &RouteCore,
    caller: &Caller,
    id: String,
    body: &[u8],
) -> Result<DismissAttentionResponse, Granting> {
    let req =
        edge::<DismissAttentionRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let by = caller.agent().cloned();
    core.acting_for(caller)
        .write(move |tx| {
            let kept = serde_json::to_string(&KeptWithdraw {
                caller: by.as_ref().map(AgentId::as_str),
                withdraw: &id,
            })?;
            once_in(tx, &req.idempotency_key, &kept, || {
                take_back(tx, by.as_ref(), &id)
            })
        })
        .await?
}

fn take_back(
    tx: &LayerTx<'_>,
    caller: Option<&AgentId>,
    id: &str,
) -> Result<DismissAttentionResponse, Granting> {
    let Some(caller) = caller else {
        return Err(refused(
            Refusal::Forbidden,
            "only an agent takes back a question; you dismiss one",
        ));
    };
    let open = tx.reads().open_attention(caller.as_str())?;
    let asked = open
        .into_iter()
        .find(|item| item.id.as_str() == id && item.kind.as_str() == ESCALATION);
    let item = match asked {
        Some(item) if !fell(tx, &item.id)? => item,
        _ => {
            return Err(refused(
                Refusal::Conflict,
                &format!("you have no open question {id}"),
            ));
        }
    };
    Ok(DismissAttentionResponse {
        event_ids: vec![tx.withdraw(&item.id)?],
    })
}

fn refused(refusal: Refusal, message: &str) -> Granting {
    Granting::Refused(TaskRefused {
        refusal,
        message: message.to_owned(),
    })
}
