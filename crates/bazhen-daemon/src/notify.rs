//! The host's desktop, told what needs the human: each item for them as it opens, unless a
//! dashboard is in sight to show it, each notice, and each device as it pairs. A notification shows
//! on a locked screen, so one for an item never carries its summary, which can hold a command, a
//! URL or a token: only the agent's project, and a fixed line for its kind.
//!
//! What shows them is behind [`Show`], so this file starts no process and sends no signal.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::mail::AttentionKind;
use bazhen_protocol::mail_events::AttentionOpened;
use bazhen_protocol::notices::{
    ASKED_CHANGED, PLUGIN_CONFIRMED, PLUGIN_STOPPED, PROGRAM_CONFIRMED, PROGRAM_STOPPED,
};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::in_force::Live;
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
#[must_use]
pub fn says(kind: Option<&AttentionKind>) -> &'static str {
    match kind {
        None | Some(AttentionKind::Approval) => "A tool call needs your approval",
        Some(AttentionKind::Question) => "The agent asks you a question",
        Some(AttentionKind::Failed) => "A turn failed",
        Some(AttentionKind::Undeliverable) => "A message could not be delivered",
        Some(AttentionKind::Escalation) => "The agent needs you",
        Some(AttentionKind::TaskDone) => "A task is done",
        Some(AttentionKind::StuckStarting) => "An agent hasn't started: see Needs you",
        Some(AttentionKind::Unknown(_)) => "Something needs you",
    }
}

/// What waits to show, kept bounded however much arrives: the next to show, and how many arrived
/// since.
#[derive(Debug, Default)]
struct Queue {
    /// What shows once nothing does.
    next: Option<(String, String)>,
    /// How many arrived while one showed or waited to, gathered into one line once it is shown.
    waiting: usize,
    /// Whether one shows now.
    showing: bool,
    /// Whether the notifier was found missing, which turns notifications off.
    off: bool,
}

/// The queue, and what wakes the task showing it.
#[derive(Debug, Default)]
struct Queued {
    queue: StdMutex<Queue>,
    wake: Notify,
}

impl Queued {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The desktop's queue: what to show, shown one at a time by a task of its own.
#[derive(Debug, Clone)]
pub(crate) struct Desktop(Arc<Queued>);

impl Desktop {
    /// Shows what it is given through `show`, on `tracker`, until `stop`: a stop drops a show
    /// under way, and with it the process showing it.
    pub(crate) fn start(
        show: Arc<dyn Show>,
        tracker: &TaskTracker,
        stop: CancellationToken,
    ) -> Self {
        let queued = Arc::new(Queued::default());
        tracker.spawn(showing(show, Arc::clone(&queued), stop));
        Self(queued)
    }

    /// Shows `title` and `body`, unless one shows or waits to, which it is then counted with. Once
    /// the notifier is found missing, nothing more is shown.
    pub(crate) fn notify(&self, title: String, body: String) {
        let mut queue = self.0.lock();
        if queue.off {
            return;
        }
        if queue.showing || queue.next.is_some() {
            queue.waiting = queue.waiting.saturating_add(1);
            return;
        }
        queue.next = Some((title, body));
        drop(queue);
        self.0.wake.notify_one();
    }
}

/// Shows each notification `queued` gives, one at a time: what arrives while one shows is
/// gathered into a single "N items need you" once it is shown, so a burst starts two notifiers,
/// not fifty. A notifier found missing ends it, which turns notifications off; that, and any other
/// failure, is said once.
async fn showing(show: Arc<dyn Show>, queued: Arc<Queued>, stop: CancellationToken) {
    let mut warned = false;
    let mut warn = |message: String| {
        if !std::mem::replace(&mut warned, true) {
            tracing::warn!("bazhen: {message}");
        }
    };
    loop {
        let next = {
            let mut queue = queued.lock();
            let next = queue.next.take();
            queue.showing = next.is_some();
            next
        };
        let Some((mut title, mut body)) = next else {
            tokio::select! {
                () = stop.cancelled() => return,
                () = queued.wake.notified() => continue,
            }
        };
        loop {
            let shown = tokio::select! {
                () = stop.cancelled() => return,
                shown = show.show(&title, &body) => shown,
            };
            match shown {
                Shown::Ok => {}
                Shown::Missing => {
                    queued.lock().off = true;
                    warn("desktop notifications are off: the notifier would not start".to_owned());
                    return;
                }
                Shown::Failed(why) => warn(format!("desktop notifications failed ({why})")),
            }
            let gathered = {
                let mut queue = queued.lock();
                let gathered = std::mem::take(&mut queue.waiting);
                queue.showing = gathered > 0;
                gathered
            };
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
    /// A notice, by its summary, or by a line for its kind where a device's name is in that; or a
    /// device paired. Nothing a device chose is shown.
    Notice(String),
    /// An item for the human, by the project of the agent it is for, if it is in one, and the
    /// line for its kind.
    Item {
        project: Option<String>,
        says: &'static str,
    },
}

/// What `event` opened, as its payload reads; one that doesn't read is passed over rather than
/// allowed to stop the notifications after it.
fn opened(reads: bazhen_store::Reads<'_>, event: &bazhen_store::StoredEvent) -> Option<Opened> {
    match event.kind.as_str() {
        "device.paired" => Some(Opened::Notice("A new device paired".to_owned())),
        "notice.opened" => serde_json::from_str::<NoticeOpened>(&event.payload)
            .ok()
            .map(|notice| {
                Opened::Notice(match notice.kind.as_str() {
                    PLUGIN_CONFIRMED => "A paired device confirmed a plugin".to_owned(),
                    PLUGIN_STOPPED => "A paired device stopped a plugin".to_owned(),
                    PROGRAM_CONFIRMED => "A paired device confirmed a program".to_owned(),
                    PROGRAM_STOPPED => "A paired device stopped a program".to_owned(),
                    ASKED_CHANGED => "A paired device changed who is asked".to_owned(),
                    _ => notice.summary,
                })
            }),
        "attention.opened" => {
            // One the approver answered opened closed: there is nothing to do about it.
            let there = reads.attention_item(&event.entity_id).ok().flatten();
            if there.is_some_and(|item| !item.open) {
                return None;
            }
            let item = serde_json::from_str::<AttentionOpened>(&event.payload).ok()?;
            Some(Opened::Item {
                project: reads
                    .agent_project(item.agent_id.as_str())
                    .ok()
                    .flatten()
                    .filter(|project| !project.is_empty()),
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
/// A reader of `store`'s, opened off the runtime, as opening checks the file is the store's by
/// reading it.
pub(crate) async fn open_reader(store: &Writer) -> Result<bazhen_store::Reader, String> {
    let store = store.clone();
    tokio::task::spawn_blocking(move || store.reader().map_err(|err| err.to_string()))
        .await
        .map_err(|err| crate::joined::said(&err))
        .and_then(|open| open)
}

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
    .map_err(|err| crate::joined::said(&err))
}

/// The desktop, shown through `show`, told of what opens after the store's newest event now, on
/// `tracker` until `stop`; whether it is told anything. The watch on commits is taken, then the
/// cursor read, so nothing committed between is missed; and both before anything the start
/// writes, so what it opens is told. A cursor that can't be read is said, and the desktop told
/// nothing.
pub(crate) async fn start(
    show: Arc<dyn Show>,
    store: &Writer,
    presence: Arc<Presence>,
    live: Live,
    tracker: &TaskTracker,
    stop: CancellationToken,
) -> bool {
    let mut committed = store.committed();
    committed.mark_unchanged();
    let reader = store.clone();
    let cursor = tokio::task::spawn_blocking(move || {
        reader
            .reader()
            .and_then(|reader| reader.reads().latest_event_id())
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| crate::joined::said(&err))
    .and_then(|read| read);
    let cursor = match cursor {
        Ok(cursor) => cursor,
        Err(err) => {
            tracing::warn!("bazhen: desktop notifications are off: the log can't be read: {err}");
            return false;
        }
    };
    let desktop = Desktop::start(show, tracker, stop.clone());
    tracker.spawn(watch(
        store.clone(),
        committed,
        cursor,
        (presence, live),
        desktop,
        stop,
    ));
    true
}

/// While `live` has notifications on, tells `desktop` of each notice, and of each item for the human
/// while no page is in sight, that opens after `cursor`, read again on each commit `committed` says
/// of, until `stop`. Nothing is kept across a restart, so nothing is told twice, and what opened
/// while the daemon was down isn't news.
pub(crate) async fn watch(
    store: Writer,
    mut committed: watch::Receiver<u64>,
    mut cursor: u64,
    (presence, live): (Arc<Presence>, Live),
    desktop: Desktop,
    stop: CancellationToken,
) {
    let ended = |why: String| tracing::warn!("bazhen: desktop notifications are off: {why}");
    // A read that fails is tried again on the next commit, so warned of only the first time.
    let mut warned = false;
    let mut unread = |err: String| {
        if std::mem::replace(&mut warned, true) {
            tracing::debug!("bazhen: notify: a read failed again: {err}; tried again next commit");
        } else {
            tracing::warn!("bazhen: what opened can't be read to notify of: {err}");
        }
    };
    // One read-only connection for the watch, as a stream keeps one, opened again on the next
    // commit where it can't be, as a read that fails is tried again.
    let mut reader = None;
    loop {
        loop {
            if stop.is_cancelled() {
                return;
            }
            let open = match reader.take() {
                Some(open) => open,
                None => match open_reader(&store).await {
                    Ok(open) => open,
                    Err(err) => {
                        unread(err);
                        break;
                    }
                },
            };
            let read = match page(open, cursor).await {
                Ok((kept, read)) => {
                    reader = Some(kept);
                    read
                }
                Err(lost) => return ended(format!("the log's read was lost: {lost}")),
            };
            let read = match read {
                Ok(read) => read,
                Err(err) => {
                    unread(err);
                    break;
                }
            };
            let Some(&(last, _)) = read.last() else {
                break;
            };
            cursor = last;
            for (_, opened) in read {
                if !live.now().desktop_notifications {
                    continue;
                }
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
