//! A terminal in memory and what the hub records of its views, for the tests of the hub and of what
//! serves it: the terminal keeps everything it printed and draws a snapshot by replaying it.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use bazhen_holder_proto::body::{Exited, Size};
use bazhen_protocol::events::AttachmentEndReason;
use bazhen_protocol::ids::{AttachmentId, TerminalId};
use bazhen_protocol::stream::AttachmentMode;
use tokio::sync::{Semaphore, mpsc, oneshot};

use super::hub::{
    Applied, AttachmentLog, JoinError, Opened, Runtime, StreamEnd, StreamEvent, TerminalEvents,
    TerminalStream,
};
use super::lease::Epoch;
use super::screen::Snapshot;
use super::seam::Position;

/// Waits for one of `gate`'s permits and takes it for good.
async fn pass(gate: &Semaphore) {
    if let Ok(permit) = gate.acquire().await {
        permit.forget();
    }
}

/// Why the fake's snapshot fails when the next may be taken.
pub(crate) const LATE: &str = "the holder didn't answer";

pub(crate) async fn yields(n: usize) {
    for _ in 0..n {
        tokio::task::yield_now().await;
    }
}

/// Something the fake's terminal does while it is being asked for a snapshot, or opened.
pub(crate) struct Hook(pub(crate) Box<dyn FnOnce(&mut Terminal) + Send>);

/// A snapshot asked for while snapshots are held, and the one taken for it, if one has been.
pub(crate) struct Asked {
    pub(crate) answer: oneshot::Sender<Snapshot>,
    pub(crate) taken: Option<Snapshot>,
}

pub(crate) struct Terminal {
    pub(crate) size: Size,
    /// Whether a view has set its size.
    pub(crate) sized: bool,
    /// Lines scrolled off its screen, which a snapshot puts above it.
    pub(crate) history: String,
    pub(crate) history_lines: u64,
    /// Everything printed, a respawn's reset among it, which a snapshot replays.
    pub(crate) printed: Vec<u8>,
    pub(crate) generation: u64,
    pub(crate) offset: u64,
    /// How many streams were opened on it.
    pub(crate) attaches: usize,
    pub(crate) resizes: Vec<Size>,
    /// How many resizes its streams have been told of.
    pub(crate) resizes_told: u64,
    pub(crate) written: Vec<String>,
    pub(crate) closes: usize,
    /// Each open stream's events.
    pub(crate) clients: Vec<(usize, mpsc::UnboundedSender<StreamEvent>)>,
    pub(crate) next_client: usize,
    /// What has been done, in order, of the resizes and snapshots asked for.
    pub(crate) asked: Vec<String>,
    pub(crate) holding: bool,
    pub(crate) held: Vec<Asked>,
    /// Resizes wait for a permit each while this is set.
    pub(crate) gate: Option<Arc<Semaphore>>,
    /// Events queued wait for a permit each to be taken while this is set.
    pub(crate) taking: Option<Arc<Semaphore>>,
    pub(crate) refuse_resizes: Option<String>,
    pub(crate) before_snapshot: Option<Hook>,
    pub(crate) during_snapshot: Option<Hook>,
    pub(crate) after_attach: Option<Hook>,
    /// Events its streams have yet to be told.
    pub(crate) unheard: Vec<StreamEvent>,
    /// Why snapshots asked for fail, when they do.
    pub(crate) snapshot_fails: Option<String>,
    /// How far from where the stream is a snapshot asked for says it was taken.
    pub(crate) skew: i64,
    /// The runtime's other terminals.
    pub(crate) others: Vec<(TerminalId, Fake)>,
}

impl Terminal {
    pub(crate) fn tell(&mut self, event: &StreamEvent) {
        for (_, client) in &self.clients {
            let _ = client.send(event.clone());
        }
    }

    pub(crate) fn print(&mut self, text: &str) {
        let printed = self.print_unheard(text);
        self.tell(&printed);
    }

    /// Prints `text`, and returns the event that tells it.
    pub(crate) fn print_unheard(&mut self, text: &str) -> StreamEvent {
        let at = Position {
            generation: self.generation,
            offset: self.offset,
        };
        self.printed.extend_from_slice(text.as_bytes());
        self.offset += text.len() as u64;
        StreamEvent::Data {
            at,
            output: text.as_bytes().to_vec(),
        }
    }

    /// The history above a clear screen, then everything printed since from its top.
    pub(crate) fn snapshot_now(&self) -> Snapshot {
        let mut vt = Vec::new();
        if !self.history.is_empty() {
            vt.extend_from_slice(self.history.replace('\n', "\r\n").as_bytes());
            vt.extend_from_slice("\r\n".repeat(self.rows()).as_bytes());
            vt.extend_from_slice(b"\x1b[0m\x1b[H");
        }
        vt.extend_from_slice(&self.printed);
        Snapshot::new(
            vt,
            Position {
                generation: self.generation,
                offset: self.offset,
            },
        )
    }

    fn rows(&self) -> usize {
        usize::try_from(self.size.rows.get()).unwrap_or_default()
    }

    /// Someone else sized the terminal: every stream hears it, as they would from its holder.
    pub(crate) fn sized_elsewhere(&mut self, to: Size) {
        self.size = to;
        self.sized = true;
        self.resizes_told += 1;
        self.tell(&StreamEvent::Resized(to));
    }

    pub(crate) fn vanish(&mut self) {
        self.tell(&StreamEvent::Closed(StreamEnd::Ended));
        self.clients.clear();
    }

    /// Every stream on it closes as too far behind its output, and their snapshots fail.
    pub(crate) fn fall_behind(&mut self) {
        self.tell(&StreamEvent::Closed(StreamEnd::Behind));
        self.clients.clear();
        self.held.clear();
    }
}

/// A runtime with one terminal, whose program echoes nothing.
#[derive(Clone)]
pub struct Fake(Arc<Mutex<Terminal>>);

impl std::fmt::Debug for Fake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fake").finish_non_exhaustive()
    }
}

impl Fake {
    pub fn new(size: Size, history: &str, history_lines: u64) -> Self {
        Self(Arc::new(Mutex::new(Terminal {
            size,
            sized: true,
            history: history.to_owned(),
            history_lines,
            printed: Vec::new(),
            generation: 0,
            offset: 0,
            attaches: 0,
            resizes: Vec::new(),
            resizes_told: 0,
            written: Vec::new(),
            closes: 0,
            clients: Vec::new(),
            next_client: 0,
            asked: Vec::new(),
            holding: false,
            held: Vec::new(),
            gate: None,
            taking: None,
            refuse_resizes: None,
            before_snapshot: None,
            during_snapshot: None,
            after_attach: None,
            unheard: Vec::new(),
            snapshot_fails: None,
            skew: 0,
            others: Vec::new(),
        })))
    }

    pub(crate) fn terminal(&self) -> std::sync::MutexGuard<'_, Terminal> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn print(&self, text: &str) {
        self.terminal().print(text);
    }

    pub fn vanish(&self) {
        self.terminal().vanish();
    }

    /// Snapshots asked for from now on wait until [`Fake::release`].
    pub fn hold_snapshots(&self) {
        self.terminal().holding = true;
    }

    pub fn falls_behind(&self) {
        self.terminal().fall_behind();
    }

    /// Tells its streams what they have yet to be told.
    pub fn tell_unheard(&self) {
        let mut t = self.terminal();
        for event in std::mem::take(&mut t.unheard) {
            t.tell(&event);
        }
    }

    /// Resolves every held snapshot, each as taken or as of now, and stops holding them.
    pub fn release(&self) {
        let mut t = self.terminal();
        t.holding = false;
        for asked in std::mem::take(&mut t.held) {
            let shown = asked.taken.unwrap_or_else(|| t.snapshot_now());
            let _ = asked.answer.send(shown);
        }
    }

    pub fn written(&self) -> Vec<String> {
        self.terminal().written.clone()
    }

    pub fn resizes(&self) -> Vec<Size> {
        self.terminal().resizes.clone()
    }
}

pub struct FakeStream {
    terminal: Fake,
    client: usize,
    /// How many resizes streams had been told of before this one opened.
    resizes_before: u64,
}

impl std::fmt::Debug for FakeStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeStream").finish_non_exhaustive()
    }
}

impl FakeStream {
    fn open(&self) -> bool {
        self.terminal
            .terminal()
            .clients
            .iter()
            .any(|(n, _)| *n == self.client)
    }
}

impl TerminalStream for FakeStream {
    type Error = String;

    fn size(&self) -> Applied {
        let t = self.terminal.terminal();
        Applied {
            size: t.size,
            resizes: t.resizes_told - self.resizes_before,
        }
    }

    fn write(&self, input: &[u8]) {
        self.terminal
            .terminal()
            .written
            .push(String::from_utf8_lossy(input).into_owned());
    }

    async fn resize(&self, to: Size) -> Result<(), String> {
        let gate = {
            let mut t = self.terminal.terminal();
            t.asked
                .push(format!("resize {}x{}", to.cols.get(), to.rows.get()));
            t.gate.clone()
        };
        match gate {
            Some(gate) => pass(&gate).await,
            None => tokio::task::yield_now().await,
        }
        let mut t = self.terminal.terminal();
        if let Some(why) = &t.refuse_resizes {
            return Err(why.clone());
        }
        t.resizes.push(to);
        t.sized_elsewhere(to);
        Ok(())
    }

    fn passes(why: &String) -> bool {
        why == LATE
    }

    async fn snapshot(&self) -> Result<Snapshot, String> {
        if !self.open() {
            return Err("the stream closed".to_owned());
        }
        let waiting = {
            let mut t = self.terminal.terminal();
            t.asked.push("snapshot".to_owned());
            if let Some(why) = &t.snapshot_fails {
                return Err(why.clone());
            }
            if let Some(hook) = t.before_snapshot.take() {
                (hook.0)(&mut t);
            }
            let now = t.snapshot_now();
            let now = Snapshot::new(
                now.vt().to_vec(),
                Position {
                    generation: now.at().generation,
                    offset: now.at().offset.saturating_add_signed(t.skew),
                },
            );
            if let Some(hook) = t.during_snapshot.take() {
                (hook.0)(&mut t);
            }
            if !t.holding {
                return Ok(now);
            }
            let (answer, waiting) = oneshot::channel();
            t.held.push(Asked {
                answer,
                taken: None,
            });
            waiting
        };
        waiting.await.map_err(|_| "the stream closed".to_owned())
    }

    fn close(&self) {
        let mut t = self.terminal.terminal();
        t.closes += 1;
        let client = self.client;
        if let Some(index) = t.clients.iter().position(|(n, _)| *n == client) {
            let (_, events) = t.clients.remove(index);
            let _ = events.send(StreamEvent::Closed(StreamEnd::Ended));
        }
    }
}

pub struct FakeEvents {
    terminal: Fake,
    queued: mpsc::UnboundedReceiver<StreamEvent>,
}

impl std::fmt::Debug for FakeEvents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeEvents").finish_non_exhaustive()
    }
}

impl TerminalEvents for FakeEvents {
    async fn recv(&mut self) -> Option<StreamEvent> {
        let event = self.queued.recv().await;
        let gate = self.terminal.terminal().taking.clone();
        if let Some(gate) = gate {
            pass(&gate).await;
        }
        event
    }
}

impl From<String> for JoinError {
    fn from(why: String) -> Self {
        Self::Open(why)
    }
}

impl Runtime for Fake {
    type Stream = FakeStream;
    type Events = FakeEvents;
    type Error = String;

    fn attach(
        &self,
        terminal: &TerminalId,
    ) -> impl Future<Output = Result<Opened<FakeStream, FakeEvents>, String>> + Send {
        let other = self
            .terminal()
            .others
            .iter()
            .find(|(id, _)| id == terminal)
            .map(|(_, other)| other.clone());
        std::future::ready(Ok(other.unwrap_or_else(|| self.clone()).opened()))
    }
}

impl Fake {
    /// A stream opened on this terminal.
    fn opened(&self) -> Opened<FakeStream, FakeEvents> {
        let mut t = self.terminal();
        t.attaches += 1;
        let (tx, rx) = mpsc::unbounded_channel();
        let client = t.next_client;
        t.next_client += 1;
        t.clients.push((client, tx));
        let snapshot = t.snapshot_now();
        let (drawn_at, sized) = (t.size, t.sized);
        let resizes_before = t.resizes_told;
        if let Some(hook) = t.after_attach.take() {
            (hook.0)(&mut t);
        }
        Opened {
            snapshot,
            size: drawn_at,
            sized,
            history_lines: t.history_lines,
            stream: FakeStream {
                terminal: self.clone(),
                client,
                resizes_before,
            },
            events: FakeEvents {
                terminal: self.clone(),
                queued: rx,
            },
        }
    }
}

#[derive(Default)]
pub(crate) struct Book {
    pub(crate) events: Vec<String>,
    /// The sizes recorded, apart from the events, which most tests compare whole.
    pub(crate) sizes: Vec<Size>,
    pub(crate) closing: bool,
    pub(crate) refuse_exits: Option<String>,
    /// What else to note as an exit is recorded, once its recording has given every task a
    /// chance to run.
    pub(crate) as_exit_recorded: Option<Box<dyn Fn() -> String + Send>>,
}

/// What the hub records, as lines.
#[derive(Clone, Default)]
pub struct Log(pub(crate) Arc<Mutex<Book>>);

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Log").finish_non_exhaustive()
    }
}

impl Log {
    pub(crate) fn push(&self, event: String) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .events
            .push(event);
    }

    pub fn events(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .events
            .clone()
    }
}

impl AttachmentLog for Log {
    type Error = String;

    fn started(&self, attachment: &AttachmentId, _: &TerminalId, _: AttachmentMode) {
        self.push(format!("started {attachment}"));
    }

    fn ended(&self, attachment: &AttachmentId, reason: AttachmentEndReason) {
        let reason = serde_json::to_value(reason).unwrap_or_default();
        self.push(format!(
            "ended {attachment} {}",
            reason.as_str().unwrap_or_default()
        ));
    }

    fn granted(&self, _: &TerminalId, attachment: &AttachmentId, epoch: Epoch) {
        self.push(format!("granted {attachment} {}", epoch.get()));
    }

    fn resized(&self, _: &TerminalId, size: Size) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sizes
            .push(size);
    }

    fn epoch(&self, _: &TerminalId) -> impl Future<Output = Result<Epoch, String>> + Send {
        std::future::ready(Ok(Epoch::new(4)))
    }

    fn closing(&self, _: &TerminalId) -> impl Future<Output = bool> + Send {
        std::future::ready(
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .closing,
        )
    }

    async fn exited(&self, terminal: &TerminalId, exit: &Exited) -> Result<(), String> {
        self.push(format!("exited {terminal} {}", exit.generation.get()));
        // A view told before the record finishes would hear of it meanwhile.
        yields(16).await;
        let (noted, refused) = {
            let book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            (
                book.as_exit_recorded.as_ref().map(|note| note()),
                book.refuse_exits.clone(),
            )
        };
        if let Some(noted) = noted {
            self.push(noted);
        }
        refused.map_or(Ok(()), Err)
    }
}
