//! Bazhen's messages to a Codex agent: the text it reads, `codex queue`'s arguments that carry it,
//! and the turn that takes it.

use super::wire::{field, optional_string, string};
use crate::js::Js;
use bazhen_core::mail::{leading_mail_id, mail_label, quote_labels};

/// The Bazhen message a turn takes as the user's input, and its thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UserMessage {
    pub(super) thread_id: String,
    /// None for input that isn't one of Bazhen's messages.
    pub(super) message_id: Option<String>,
}

/// The user's input an `item/started` gives; none for any other item or notification.
pub(super) fn read_user_message(method: &str, params: &Js) -> Option<UserMessage> {
    if method != "item/started" {
        return None;
    }
    let thread_id = string(params, "threadId")?;
    let text = first_text(field(params, "item")?)?;
    Some(UserMessage {
        thread_id: thread_id.to_owned(),
        message_id: leading_mail_id(text).map(str::to_owned),
    })
}

/// The first text part of the user's message `item`, empty where it has none; none for any other
/// item.
fn first_text(item: &Js) -> Option<&str> {
    if string(item, "type")? != "userMessage" {
        return None;
    }
    let Some(Js::Array(content)) = item.field("content") else {
        return None;
    };
    let texts = content
        .iter()
        .map(|part| match part {
            Js::Object(_) => optional_string(part, "text").ok(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(texts.first().copied().flatten().unwrap_or(""))
}

/// The Bazhen messages that each opened one of the turns `listed`, a `thread/turns/list`, gives.
pub(super) fn read_turns_mail(listed: &Js) -> Result<Vec<String>, Unreadable> {
    let Some(Js::Array(turns)) = field(listed, "data") else {
        return Err(Unreadable);
    };
    Ok(turns
        .iter()
        .filter_map(|turn| match field(turn, "items") {
            Some(Js::Array(items)) => {
                leading_mail_id(first_text(items.first()?)?).map(str::to_owned)
            }
            _ => None,
        })
        .collect())
}

/// What a thread's queue holds first, from a `thread/queue/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QueuedFirst {
    /// Codex's own id of it.
    pub(super) id: String,
    /// None for one that isn't Bazhen's.
    pub(super) message_id: Option<String>,
}

/// A thread's queue, or its turns, in a form that can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unreadable;

/// The first of the queue `listed` gives, none where it is empty.
pub(super) fn read_queued_first(listed: &Js) -> Result<Option<QueuedFirst>, Unreadable> {
    let Some(Js::Array(data)) = listed.field("data") else {
        return Err(Unreadable);
    };
    let Some(first) = data.first() else {
        return Ok(None);
    };
    let text = match first.field("input") {
        Some(Js::Array(input)) => input
            .first()
            .and_then(|part| optional_string(part, "text").ok().flatten()),
        _ => None,
    };
    Ok(Some(QueuedFirst {
        id: string(first, "id").ok_or(Unreadable)?.to_owned(),
        message_id: text.and_then(leading_mail_id).map(str::to_owned),
    }))
}

/// A message's text as the agent reads it. It always carries the message's id, so the turn that
/// takes it can be matched to it, whenever and however Codex delivers it (foundation-design §5.8).
pub(super) fn message_text(id: &str, body: &str) -> String {
    format!("{}\n{}", mail_label(id), quote_labels(body))
}

/// `codex queue`'s arguments for one message: to the app-server at `remote`, which wakes an idle
/// thread and otherwise waits for the turn boundary, or, with no server to reach, into the Codex
/// home, which holds it until one comes up. Never `turn/start` or `turn/steer`, which would cut
/// off a running turn's reply.
pub(super) fn queue_args(thread_id: &str, text: &str, remote: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "queue".to_owned(),
        "--thread".to_owned(),
        thread_id.to_owned(),
    ];
    if let Some(remote) = remote {
        args.extend(["--remote".to_owned(), remote.to_owned()]);
    }
    args.extend(["--message".to_owned(), text.to_owned()]);
    args
}
