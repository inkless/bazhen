//! Bazhen's messages to an opencode agent: the prompts its starter hands opencode, as the answer to
//! the wait it holds, and which of them opencode took.

use bazhen_core::mail::{mail_label, quote_labels};
use bazhen_protocol::mail::HOOK_REPLY_MAX_BYTES;
use serde::Serialize;

use crate::js::Js;
use crate::{HookOutput, Mail, Observed};

/// A prompt as opencode's server takes it. It keeps one of an `id`, so one handed over twice is read
/// once.
#[derive(Serialize)]
struct Prompt<'a> {
    id: &'a str,
    text: String,
    /// `steer` puts it into the turn under way at its next model request, and starts one where
    /// there is none.
    delivery: &'static str,
}

/// The oldest of `queued` that fit one reply, as a JSON list of prompts.
pub(super) fn prompts(queued: &[Mail<'_>]) -> HookOutput {
    let mut written: Vec<String> = Vec::new();
    let mut carried = Vec::new();
    // The list's brackets.
    let mut length = 2;
    for mail in queued {
        let prompt = Prompt {
            id: mail.id,
            text: format!("{}\n{}", mail_label(mail.id), quote_labels(mail.body)),
            delivery: "steer",
        };
        let Ok(prompt) = serde_json::to_string(&prompt) else {
            break;
        };
        length += prompt.len() + 1;
        if length > HOOK_REPLY_MAX_BYTES {
            break;
        }
        written.push(prompt);
        carried.push(mail.id.to_owned());
    }
    if carried.is_empty() {
        return HookOutput::quiet();
    }
    HookOutput {
        stdout: format!("[{}]", written.join(",")),
        carried,
        ..HookOutput::quiet()
    }
}

/// The messages the starter says, in `payload`, that opencode has.
pub(super) fn taken(payload: &Js) -> Vec<Observed> {
    let Some(Js::Array(ids)) = payload.field("messages") else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(Js::as_str)
        .map(|id| Observed::MailTaken {
            message_id: id.to_owned(),
        })
        .collect()
}
