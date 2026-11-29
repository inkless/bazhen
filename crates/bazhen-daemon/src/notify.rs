//! The host's desktop, told what needs the human (`notify/desktop.ts`): each item for them as it
//! opens, unless a dashboard is in sight to show it, and each notice. A notification shows on a
//! locked screen, so one for an item never carries its summary, which can hold a command, a URL or
//! a token: only the agent's project, and a fixed line for its kind.
//!
//! What shows them is behind [`Show`], so this file starts no process and sends no signal.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionOpened;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::presence::Presence;
use crate::writer::Writer;

/// How showing one notification ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shown {
    Ok,
    /// The notifier isn't there, or can't be run: no later one would show either.
    Missing,
    /// This one didn't show; the next may.
    Failed(String),
}

/// What shows one notification on the host's desktop. It never fails its caller.
pub(crate) trait Show: Send + Sync {
    fn show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Shown> + Send + 'a>>;
}

/// What a notification for an item of `kind` says, never anything the item says itself. A kind
/// this build doesn't know gets a line of its own, not its name.
fn says(kind: Option<&AttentionKind>) -> &'static str {
    match kind {
        None | Some(AttentionKind::Approval) => "A tool call needs your approval",
        Some(AttentionKind::Question) => "The agent asks you a question",
        Some(AttentionKind::Failed) => "A turn failed",
        Some(AttentionKind::Undeliverable) => "A message could not be delivered",
        Some(AttentionKind::Escalation) => "The agent needs you",
        Some(AttentionKind::TaskDone) => "A task is done",
        Some(AttentionKind::StuckStarting) => {
            "An agent hasn't started: look for a dialog in its terminal"
        }
        Some(AttentionKind::Unknown(_)) => "Something needs you",
    }
}

/// The desktop's queue: what to show, shown one at a time by a task of its own.
#[derive(Debug, Clone)]
pub(crate) struct Desktop(mpsc::UnboundedSender<(String, String)>);

impl Desktop {
    /// Shows what it is given through `show`, on `tracker`, until `stop`: a stop drops a show
    /// under way, and with it the process showing it.
    pub(crate) fn start(
        show: Arc<dyn Show>,
        tracker: &TaskTracker,
        stop: CancellationToken,
    ) -> Self {
        let (queue, queued) = mpsc::unbounded_channel();
        tracker.spawn(showing(show, queued, stop));
        Self(queue)
    }

    /// Shows `title` and `body`, once what shows now is shown. Once the notifier is found
    /// missing, nothing more is shown.
    pub(crate) fn notify(&self, title: String, body: String) {
        let _ = self.0.send((title, body));
    }
}

/// Shows each notification `queued` gives, one at a time: what arrives while one shows is
/// gathered into a single "N items need you" once it is shown, so a burst starts two notifiers,
/// not fifty. A notifier found missing ends it, which turns notifications off; that, and any other
/// failure, is said once.
async fn showing(
    show: Arc<dyn Show>,
    mut queued: mpsc::UnboundedReceiver<(String, String)>,
    stop: CancellationToken,
) {
    let mut warned = false;
    let mut warn = |message: String| {
        if !std::mem::replace(&mut warned, true) {
            tracing::warn!("bazhen: {message}");
        }
    };
    loop {
        let (mut title, mut body) = tokio::select! {
            () = stop.cancelled() => return,
            next = queued.recv() => match next {
                Some(next) => next,
                None => return,
            },
        };
        loop {
            let shown = tokio::select! {
                () = stop.cancelled() => return,
                shown = show.show(&title, &body) => shown,
            };
            match shown {
                Shown::Ok => {}
                Shown::Missing => {
                    warn("desktop notifications are off: the notifier would not start".to_owned());
                    return;
                }
                Shown::Failed(why) => warn(format!("desktop notifications failed ({why})")),
            }
            let mut gathered = 0_usize;
            while queued.try_recv().is_ok() {
                gathered += 1;
            }
            if gathered == 0 {
                break;
            }
            "Bazhen".clone_into(&mut title);
            body = if gathered == 1 {
                "1 item needs you".to_owned()
            } else {
                format!("{gathered} items need you")
            };
        }
    }
}

/// How many events one read takes.
const PAGE: u32 = 500;

/// What an event opened that the desktop may be told of.
#[derive(Debug, PartialEq, Eq)]
enum Opened {
    /// A notice, by its summary, which carries nothing a device chose.
    Notice(String),
    /// An item for the human, by the project of the agent it is for and the line for its kind.
    Item {
        project: Option<String>,
        says: &'static str,
    },
}

/// What `event` opened, as its payload reads; one that doesn't read is passed over rather than
/// allowed to stop the notifications after it.
fn opened(reads: bazhen_store::Reads<'_>, event: &bazhen_store::StoredEvent) -> Option<Opened> {
    match event.kind.as_str() {
        "notice.opened" => serde_json::from_str::<NoticeOpened>(&event.payload)
            .ok()
            .map(|notice| Opened::Notice(notice.summary)),
        "attention.opened" => {
            let item = serde_json::from_str::<AttentionOpened>(&event.payload).ok()?;
            Some(Opened::Item {
                project: reads.agent_project(item.agent_id.as_str()).ok().flatten(),
                says: says(item.kind.as_ref()),
            })
        }
        _ => None,
    }
}

/// What a page read gives: each event after the cursor, with what it opened.
type Page = Vec<(u64, Option<Opened>)>;

/// The events after `cursor`, a page of them, each with what it opened, read on `reader`, a
/// read-only connection, never the writer; the reader is handed back with them.
async fn page(
    reader: bazhen_store::Reader,
    cursor: u64,
) -> Result<(bazhen_store::Reader, Result<Page, String>), String> {
    tokio::task::spawn_blocking(move || {
        let read = (|| {
            let reads = reader.reads();
            let events = reads.events(cursor, PAGE)?;
            Ok(events
                .iter()
                .map(|event| (event.id, opened(reads, event)))
                .collect())
        })()
        .map_err(|err: rusqlite::Error| err.to_string());
        (reader, read)
    })
    .await
    .map_err(|err| err.to_string())
}

/// Tells `desktop` of each notice, and of each item for the human while no page is in sight, that
/// opens after `cursor`, read again on each commit `committed` says of, until `stop`. Nothing is
/// kept across a restart, so nothing is told twice, and what opened while the daemon was down
/// isn't news.
pub(crate) async fn watch(
    store: Writer,
    mut committed: watch::Receiver<u64>,
    mut cursor: u64,
    presence: Arc<Presence>,
    desktop: Desktop,
    stop: CancellationToken,
) {
    let mut warned = false;
    let mut warn = |err: String| {
        if !std::mem::replace(&mut warned, true) {
            tracing::warn!("bazhen: what opened can't be read to notify of: {err}");
        }
    };
    // One read-only connection for the watch, as a stream keeps one.
    let mut reader = match store.reader() {
        Ok(reader) => reader,
        Err(err) => return warn(err.to_string()),
    };
    loop {
        loop {
            let read = match page(reader, cursor).await {
                Ok((kept, read)) => {
                    reader = kept;
                    read
                }
                Err(lost) => return warn(lost),
            };
            let read = match read {
                Ok(read) => read,
                Err(err) => {
                    warn(err);
                    break;
                }
            };
            let Some(&(last, _)) = read.last() else {
                break;
            };
            cursor = last;
            for (_, opened) in read {
                match opened {
                    // Not held back while a page is in sight: the page of the device that just
                    // paired is, the moment it loads.
                    Some(Opened::Notice(summary)) => desktop.notify("Bazhen".to_owned(), summary),
                    Some(Opened::Item { project, says }) if !presence.seen(Instant::now()) => {
                        desktop.notify(
                            project.unwrap_or_else(|| "Bazhen".to_owned()),
                            says.to_owned(),
                        );
                    }
                    Some(Opened::Item { .. }) | None => {}
                }
            }
        }
        tokio::select! {
            () = stop.cancelled() => return,
            changed = committed.changed() => if changed.is_err() {
                return;
            },
        }
    }
}

#[cfg(test)]
mod tests;
