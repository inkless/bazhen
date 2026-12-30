//! Bazhen's messages to a Codex agent: the text it reads, `codex queue`'s arguments that carry it,
//! and the turn that takes it.

use super::signals::number;
use super::wire::{field, optional_string, string};
use crate::Handed;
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

/// The turns a `thread/turns/list` gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Turns {
    turns: Vec<Turn>,
    /// Whether they are all the thread's.
    all: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Turn {
    /// The Bazhen message that opened it, if one did.
    mail: Option<String>,
    /// When it began, in Unix seconds, as Codex gives it.
    began: Option<u64>,
    /// What it is where it holds nothing, not even what opened it.
    empty: Option<Empty>,
}

/// A turn that holds nothing. Codex takes a message off its queue as the message's turn begins, and
/// puts its text on the thread only later, after its prompt hooks have run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Empty {
    /// It isn't over, so what opened it may still come. Codex lists one that has only just begun as
    /// interrupted, but gives no end of it.
    Open,
    /// It was interrupted before that and is over: Codex dropped what opened it.
    CutShort,
}

impl Turns {
    /// The Bazhen messages that each opened one of these turns.
    pub(super) fn mail(&self) -> Vec<String> {
        let mail = self.turns.iter().filter_map(|turn| turn.mail.clone());
        mail.collect()
    }

    /// Those of `gone`, the oldest first, that Codex dropped: they are no longer in its queue, and
    /// opened no turn. A person may have removed one from the queue, so each needs a turn of its
    /// own, begun since it was handed over, that was cut short. None is one whose turn may be there
    /// unseen: an open one begun since, or one older than these.
    pub(super) fn lost(&self, gone: &[Handed]) -> Vec<String> {
        let empty = |what| {
            self.turns
                .iter()
                .filter(move |turn| turn.empty == Some(what))
        };
        let mut cut: Vec<u64> = empty(Empty::CutShort)
            .filter_map(|turn| turn.began)
            .collect();
        cut.sort_unstable();
        let oldest = self.turns.iter().filter_map(|turn| turn.began).min();
        let took = self.mail();
        let mut lost = Vec::new();
        for message in gone {
            let since = |began: u64| began >= message.since;
            let may_come = empty(Empty::Open).any(|turn| turn.began.is_none_or(since));
            let listed_since = self.all || oldest.is_some_and(|began| began < message.since);
            if took.contains(&message.id) || may_come || !listed_since {
                continue;
            }
            if let Some(its) = cut.iter().position(|began| since(*began)) {
                cut.remove(its);
                lost.push(message.id.clone());
            }
        }
        lost
    }
}

/// The turns `listed`, a `thread/turns/list`, gives.
pub(super) fn read_turns(listed: &Js) -> Result<Turns, Unreadable> {
    let Some(Js::Array(turns)) = field(listed, "data") else {
        return Err(Unreadable);
    };
    let turns = turns.iter().map(|turn| {
        let items = match field(turn, "items") {
            Some(Js::Array(items)) => Some(items),
            _ => None,
        };
        let opening = items.and_then(|items| first_text(items.first()?));
        let over = number(turn, "completedAt").is_some();
        let empty = match string(turn, "status") {
            _ if !items.is_some_and(Vec::is_empty) => None,
            _ if !over => Some(Empty::Open),
            Some("interrupted") => Some(Empty::CutShort),
            _ => None,
        };
        Turn {
            mail: opening.and_then(leading_mail_id).map(str::to_owned),
            began: number(turn, "startedAt"),
            empty,
        }
    });
    Ok(Turns {
        turns: turns.collect(),
        all: ends(listed),
    })
}

/// Whether nothing comes after what `listed` gives.
fn ends(listed: &Js) -> bool {
    matches!(listed.field("nextCursor"), None | Some(Js::Null))
}

/// The Bazhen messages a thread's whole queue holds, from a `thread/queue/list`. One that goes on
/// past what is `listed` can't be read.
pub(super) fn read_queue(listed: &Js) -> Result<Vec<String>, Unreadable> {
    match listed.field("data") {
        Some(Js::Array(data)) if ends(listed) => Ok(data
            .iter()
            .filter_map(queued_mail)
            .map(str::to_owned)
            .collect()),
        _ => Err(Unreadable),
    }
}

/// The Bazhen message that `queued`, an entry of a thread's queue, is.
fn queued_mail(queued: &Js) -> Option<&str> {
    match queued.field("input") {
        Some(Js::Array(input)) => optional_string(input.first()?, "text").ok().flatten(),
        _ => None,
    }
    .and_then(leading_mail_id)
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
    Ok(Some(QueuedFirst {
        id: string(first, "id").ok_or(Unreadable)?.to_owned(),
        message_id: queued_mail(first).map(str::to_owned),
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
