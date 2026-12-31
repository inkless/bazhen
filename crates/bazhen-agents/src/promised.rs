//! What a layer promises the parts that keep agents, in the shapes they take it: what an agent is
//! told and reminded of, where it starts, how its mail reads, and what the layer does in the core's
//! own writes, through [`LayerTx`]. `layer` makes each of them from the layers the daemon is given.
//! Those parts and this one never name `layer`, so that they can stand in a crate below it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use axum::response::Response;
use bazhen_core::text::{printable, printable_lines};
use bazhen_folders::Folders;
use bazhen_harness::Harnesses;
use bazhen_protocol::edge::LAYER_KEY_PREFIX;
use bazhen_protocol::ids::{AgentId, AttentionId};
use bazhen_protocol::mail::{AskedQuestion, SendMessageResponse};
use bazhen_protocol::names::{AgentName, ComputerName, LabelWord, NameOrNone};
use bazhen_store::{
    AppendError, AttentionItem, AttentionKindSpec, EarlierNote, Gated, LabelRefused, LayerActor,
    LayerEvent, OnceError, Owner, Prompt, Reader, Recorded,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::agents::AgentError;
use crate::mail::{Framed, Queued, Sending};
use crate::writer::Writer;

/// Why a layer's hook on the core's own writes failed, which the daemon's log says.
pub type HookError = Box<dyn std::error::Error + Send + Sync>;

/// A layer's hook on an agent's close (`Layer::on_close`).
/// It is given the agent closed and the id of the event that recorded it closed.
pub type CloseHook = fn(&LayerTx<'_>, &AgentId, u64) -> Result<Vec<u64>, HookError>;

/// Whether the work a worktree of this name was made for is finished (`Layer::finished`). It does
/// its reads and returns.
pub type FinishedOf = fn(&Gated<'_>, &str) -> rusqlite::Result<bool>;

/// What the agent of this id is told after what it was told at its launch (`Layer::also_told`).
/// It isn't asked of an agent launched to be told nothing. It does its reads and returns.
pub type AlsoToldOf = fn(&Gated<'_>, &Folders, &str) -> rusqlite::Result<Option<String>>;

/// What the human did to an item, as a layer's hook on it is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionTurn {
    /// Closed it with no answer.
    Dismissed,
    /// Opened it again, after dismissing it.
    Reopened,
}

/// A layer's hook on its own items (`Layer::on_attention`).
/// It is given the item as that left it, what the human did to it and the id of the event that recorded that.
pub type AttentionHook =
    fn(&LayerTx<'_>, &AttentionItem, AttentionTurn, u64) -> Result<Vec<u64>, HookError>;

/// A layer's hook on the daemon's start (`Layer::at_start`).
pub type StartHook = fn(&StartTx<'_, '_>) -> Result<(), HookError>;

/// What gives the wording of one agent's message to another in force now. The send stays the
/// core's route, as the human sends on the same path, so only its wording comes from a layer.
/// Taking the wording may read files, so the core takes it off the routes' threads and before the
/// store's write, once per send.
#[derive(Clone)]
pub struct WordMail(Arc<dyn Fn() -> MailWording + Send + Sync>);

impl WordMail {
    pub fn new(now: impl Fn() -> MailWording + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    /// The wording in force now.
    #[must_use]
    pub fn now(&self) -> MailWording {
        (self.0)()
    }
}

impl fmt::Debug for WordMail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WordMail").finish_non_exhaustive()
    }
}

/// What a start says of the project its agent is in (`Layer::project`).
#[derive(Debug, Clone, Copy)]
pub struct PlaceAsked<'a> {
    pub asked: Option<&'a NameOrNone>,
    /// The agent starting it, none for a person.
    pub by: Option<&'a AgentId>,
    /// Where it starts, a full path.
    pub cwd: &'a str,
}

/// The project a start's agent is in, empty for none, or why the start is refused
/// (`Layer::project`). It runs off the async threads, and may look at the disk between its reads.
pub type PlaceOf = fn(&PlaceReads<'_>, &PlaceAsked<'_>) -> rusqlite::Result<Result<String, String>>;

/// A layer's reads as it finds a start's project, through its gate.
#[derive(Debug)]
pub struct PlaceReads<'r> {
    reader: &'r Reader,
    owner: Owner,
}

impl PlaceReads<'_> {
    /// What `job` reads, in a transaction it keeps open: it does its reads and returns.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn reading<T>(
        &self,
        job: impl FnOnce(&Gated<'_>) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        self.reader.gated(self.owner, job)?
    }
}

/// The project each agent starts in, as the layer that knows projects says it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Places(Option<(PlaceOf, Owner)>);

impl Places {
    /// The hook of the layer that has it, if one does, and the owner its reads are checked as.
    pub const fn new(given: Option<(PlaceOf, Owner)>) -> Self {
        Self(given)
    }

    /// The project of the agent `start` starts, empty for none. It may look at the disk, so never
    /// call it on the async threads.
    pub(crate) fn find(self, store: &Writer, start: &PlaceAsked<'_>) -> Result<String, AgentError> {
        let Some((of, owner)) = self.0 else {
            return Ok(match start.asked {
                Some(NameOrNone::Name(project)) => project.clone(),
                Some(NameOrNone::None) | None => String::new(),
            });
        };
        let reader = store.reader()?;
        let reads = PlaceReads {
            reader: &reader,
            owner,
        };
        of(&reads, start)?.map_err(AgentError::Invalid)
    }
}

/// What an agent started again is told besides, as the layer that knows says it.
#[derive(Debug, Clone, Copy, Default)]
pub struct AlsoTold(Option<(AlsoToldOf, Owner)>);

impl AlsoTold {
    /// The hook of the layer that has it, if one does, and the owner its reads are checked as.
    pub const fn new(given: Option<(AlsoToldOf, Owner)>) -> Self {
        Self(given)
    }

    /// What `agent` is told besides, if anything. It reads the store, so never call it on the async
    /// threads.
    pub(crate) fn now(
        self,
        store: &Writer,
        folders: &Folders,
        agent: &AgentId,
    ) -> rusqlite::Result<Option<String>> {
        let Some((of, owner)) = self.0 else {
            return Ok(None);
        };
        (store.reader()?).gated(owner, |gated| of(gated, folders, agent.as_str()))?
    }
}

/// What gives the words an agent is told at a launch that gives it no prompt of its own, in force
/// now. What an agent is told is the core's, as it files and replays it; only its words come from
/// a layer. Taking them may read files, so the core takes them off the routes' threads, once per
/// launch.
///
/// An agent launched before the core kept what it was told is told these words again at its
/// restart, given its labels, which the core reads nothing of: so one the layer labelled with a
/// preset is told that preset's words again, as it was at its launch.
#[derive(Clone)]
pub struct Told {
    words: Arc<ToldWords>,
    plain: Arc<PlainWords>,
}

/// The words of a Plain agent.
type PlainWords = dyn Fn() -> Prompt + Send + Sync;

/// The words, given an agent's labels.
type ToldWords = dyn Fn(&BTreeMap<LabelWord, LabelWord>) -> ToldNow + Send + Sync;

/// What an agent with some labels is told now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToldNow {
    pub prompt: Prompt,
    /// Whether what its labels name is defined no more, so the prompt is what an agent without them
    /// is told.
    pub gone: bool,
}

impl<P: Into<Prompt>> From<P> for ToldNow {
    fn from(prompt: P) -> Self {
        Self {
            prompt: prompt.into(),
            gone: false,
        }
    }
}

impl Told {
    pub fn new<N: Into<ToldNow>>(
        now: impl Fn(&BTreeMap<LabelWord, LabelWord>) -> N + Send + Sync + 'static,
    ) -> Self {
        Self {
            words: Arc::new(move |labels| now(labels).into()),
            plain: Arc::new(Prompt::default),
        }
    }

    /// The same, a Plain agent told `now`'s words in place of nothing.
    #[must_use]
    pub fn and_plain(self, now: impl Fn() -> Prompt + Send + Sync + 'static) -> Self {
        Self {
            plain: Arc::new(now),
            ..self
        }
    }

    /// Nothing, for a daemon no layer words it for.
    pub fn nothing() -> Self {
        Self::new(|_| String::new())
    }

    /// The words in force now, for an agent labelled `labels`.
    #[must_use]
    pub fn now(&self, labels: &BTreeMap<LabelWord, LabelWord>) -> ToldNow {
        (self.words)(labels)
    }

    /// What a Plain agent launched now is told.
    #[must_use]
    pub fn plain_now(&self) -> Prompt {
        (self.plain)()
    }
}

impl fmt::Debug for Told {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Told").finish_non_exhaustive()
    }
}

/// A moment of an agent's memory at which it may be reminded of something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryMoment {
    /// It filled up to `memory.remind_at`.
    NearlyFull,
    /// Its harness shortened it.
    Shortened,
}

/// What an agent is reminded of, and what the daemon's log calls it.
#[derive(Clone, PartialEq, Eq)]
pub struct Reminder {
    pub text: String,
    pub name: &'static str,
}

/// Its text is the user's own: it shows how long that is.
impl fmt::Debug for Reminder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminder")
            .field("name", &self.name)
            .field("text", &self.text.len())
            .finish()
    }
}

/// What gives the reminder at a moment of an agent's memory, or none: of an agent the core told
/// its words. Taking it may read files, so the core takes it off the async threads, once per
/// moment.
#[derive(Clone)]
pub struct Reminds(Arc<Reminding>);

/// The reminder, given the moment.
type Reminding = dyn Fn(MemoryMoment) -> Option<Reminder> + Send + Sync;

impl Reminds {
    pub fn new(now: impl Fn(MemoryMoment) -> Option<Reminder> + Send + Sync + 'static) -> Self {
        Self(Arc::new(now))
    }

    /// No reminder, for a daemon no layer gives one.
    pub fn nothing() -> Self {
        Self::new(|_| None)
    }

    /// The reminder in force now at `moment`.
    #[must_use]
    pub fn now(&self, moment: MemoryMoment) -> Option<Reminder> {
        (self.0)(moment)
    }
}

impl fmt::Debug for Reminds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminds").finish_non_exhaustive()
    }
}

/// What words one agent's message to another from what the core knows of it, as it was when
/// taken. It reads no file.
pub struct MailWording(Box<dyn Fn(&PeerMail<'_>) -> String + Send + Sync>);

impl MailWording {
    pub fn new(word: impl Fn(&PeerMail<'_>) -> String + Send + Sync + 'static) -> Self {
        Self(Box::new(word))
    }

    /// What the agent `mail` is to is sent.
    #[must_use]
    pub fn word(&self, mail: &PeerMail<'_>) -> String {
        (self.0)(mail)
    }
}

impl fmt::Debug for MailWording {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailWording").finish_non_exhaustive()
    }
}

/// One agent's message to another: who sent it, and its words.
#[derive(Clone, Copy)]
pub struct PeerMail<'a> {
    pub from: &'a AgentId,
    /// The sender's name; empty for an agent from before agents had names.
    pub name: &'a str,
    pub place: PeerPlace<'a>,
    pub body: &'a str,
}

/// Where the sender of a message is.
#[derive(Clone, Copy)]
pub enum PeerPlace<'a> {
    Here {
        harness: &'a str,
        /// The folder the sender was started in.
        cwd: &'a str,
    },
    /// On another computer, which goes by this name here.
    Away { on: &'a ComputerName },
}

/// By its harness or its computer: its folder may name what a person typed.
impl fmt::Debug for PeerPlace<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Here { harness, .. } => harness,
            Self::Away { on } => on.as_str(),
        })
    }
}

/// Its words are the sender's, and its folder may name what a person typed: it shows the sender
/// and how long the words are.
impl fmt::Debug for PeerMail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerMail")
            .field("from", &self.from)
            .field("place", &self.place)
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// The git worktree a launch starts its agent in, by the name of the agent it was made for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Worktree {
    /// None: `cwd` itself.
    #[default]
    Folder,
    /// The agent's own, of the repository `cwd` is in: the one an agent of its name had before, or
    /// a new one where [`Naming::worktree`] says so. A new one starts from the commit checked out
    /// in that of `from`, or else from the repository's main branch.
    Own { from: Option<String> },
    /// The one made for this name, in the folder its last agent works in, whatever `cwd` says.
    /// Whether the caller may is the layer's to check.
    Of(String),
}

impl Worktree {
    pub(crate) fn is_folder(&self) -> bool {
        *self == Self::Folder
    }
}

/// What a layer decides of its launch in the write that records it.
#[derive(Debug)]
pub struct Naming<A> {
    /// The agent's name, or none for the one the launch would take. It is refused as any other is,
    /// one in use too.
    pub name: Option<AgentName>,
    /// The title of what a worktree of the agent's own is for, whose branch may be named by it: one
    /// is made where none of the agent's name is there. None, and none is made, nor for an agent not
    /// named here.
    pub worktree: Option<String>,
    /// What to run once the agent is recorded, which alone can label it.
    pub also: A,
}

/// Why a layer's mail queued nothing, which a route answers as the core's send does.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Undelivered(Sending);

impl Undelivered {
    /// The response the core's send gives for this refusal.
    #[must_use]
    pub fn response(&self) -> Response {
        crate::mail::refusal(&self.0)
    }

    /// Whether it was refused for an agent that takes no mail now, gone or never there, as a
    /// layer that tells agents what it did passes over: what it did happened all the same.
    #[must_use]
    pub const fn to_no_one(&self) -> bool {
        matches!(
            self.0,
            Sending::NoAgent(_) | Sending::Gone { .. } | Sending::Remote(_)
        )
    }

    /// Refuses mail `body` past the mailbox's limit, as a verb checks what it will tell before it
    /// writes anything, so it is refused even when no one it tells takes mail now.
    ///
    /// # Errors
    ///
    /// [`Undelivered`] when `body` is past [`MAIL_LIMIT`](crate::mail::MAIL_LIMIT).
    pub fn within_limit(body: &str) -> Result<(), Self> {
        crate::mail::within_limit(body).map_err(Self)
    }

    /// No agent the store knows by `reference`, its id or its live name, as the core's send
    /// refuses mail to one.
    #[must_use]
    pub fn unnamed(reference: &str) -> Self {
        Self(Sending::Unnamed(reference.to_owned()))
    }

    /// A request the edge refused, for `reason`, as the core's send refuses a body it can't take.
    #[must_use]
    pub const fn invalid(reason: String) -> Self {
        Self(Sending::Invalid(reason))
    }
}

/// Why [`LayerTx::label_launched`] labelled nothing.
#[derive(Debug, thiserror::Error)]
pub enum LabelError {
    #[error("no agent to label: only the write that launches an agent labels it")]
    NoLaunch,
    /// Past what an agent's labels may take, those its `Launch` gave among them, or `SQLite`'s, a
    /// key's among them for one the agent is already labelled with.
    #[error("the launched agent can't be labelled: {0}")]
    Refused(#[from] LabelRefused),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// A layer's write transaction at the daemon's start, which only the core makes and only a
/// layer's hook at start (`Layer::at_start`) is given: a [`LayerTx`], and what a layer may do
/// only once, before the daemon takes any command.
#[derive(Debug)]
pub struct StartTx<'t, 'a>(pub(crate) &'t LayerTx<'a>);

impl StartTx<'_, '_> {
    /// Files the notes agents wrote before the layer filed each with the core, from the layer's
    /// own record of them, each at the time it kept. It passes over a note on an event that is
    /// there and isn't one of the layer's types, one whose event has a note already, one whose
    /// agent the store no longer has, and one about something that isn't an id. Answers how many
    /// it filed.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused, filing none, for a note on an event after the store's latest;
    /// `SQLite`'s.
    pub fn file_earlier_notes(&self, notes: &[EarlierNote]) -> Result<usize, AppendError> {
        self.0.writer.file_earlier_notes(self.0.owner, notes)
    }
}

impl<'a> Deref for StartTx<'_, 'a> {
    type Target = LayerTx<'a>;

    fn deref(&self) -> &LayerTx<'a> {
        self.0
    }
}

/// A layer's write transaction: its own SQL, and the core's typed reads.
#[derive(Debug)]
pub struct LayerTx<'a> {
    gated: Gated<'a>,
    writer: &'a bazhen_store::Writer<'a>,
    owner: Owner,
    layer: &'static str,
    actor: LayerActor,
    /// The agent this transaction has recorded the launch of, if it has.
    launching: Option<&'a AgentId>,
    /// The harnesses the daemon's agents run, none on a daemon that runs no terminals or before
    /// it runs them.
    harnesses: Option<&'a Harnesses>,
    /// The mail this transaction queued, handed over once it commits and dropped if it doesn't.
    queued: &'a RefCell<Vec<Queued>>,
}

/// [`LayerTx::opened`] for the daemon. It stands by itself, not on the type, since a layer is
/// handed the type and must not open one.
pub fn layer_tx<'a>(
    w: &'a bazhen_store::Writer<'a>,
    of: (Owner, &'static str),
    actor: LayerActor,
    launching: Option<&'a AgentId>,
    harnesses: Option<&'a Harnesses>,
    queued: &'a RefCell<Vec<Queued>>,
) -> LayerTx<'a> {
    LayerTx::opened(w, of, actor, launching, harnesses, queued)
}

/// What a layer's hook at start is given of `tx`, for the daemon, as [`layer_tx`] is.
pub fn start_tx<'t, 'a>(tx: &'t LayerTx<'a>) -> StartTx<'t, 'a> {
    StartTx(tx)
}

impl<'a> LayerTx<'a> {
    /// The write `w` as `layer`'s own, whose mail goes to `queued`. Only the core opens one.
    pub(crate) fn opened(
        w: &'a bazhen_store::Writer<'a>,
        (owner, layer): (Owner, &'static str),
        actor: LayerActor,
        launching: Option<&'a AgentId>,
        harnesses: Option<&'a Harnesses>,
        queued: &'a RefCell<Vec<Queued>>,
    ) -> Self {
        Self {
            gated: w.gated(owner),
            writer: w,
            owner,
            layer,
            actor,
            launching,
            harnesses,
            queued,
        }
    }
}

impl LayerTx<'_> {
    /// Appends `event`, of a type the layer appends, in this transaction, from the human, the
    /// system or the agent its handle writes for, answering its id and the time it records, for
    /// the layer's rows to keep: what the layer shows of it can't read the event back, which the
    /// store may retire. Once it commits, the event stream sends it, its payload cut to the keys
    /// its type streams.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a type the layer doesn't append.
    pub fn append(&self, event: &LayerEvent) -> Result<Recorded, AppendError> {
        self.writer.append_layer(self.owner, &self.actor, event)
    }

    /// Labels the agent this transaction launches with each of `labels`, beside those its
    /// `Launch` gave and by the same rule for what a label holds. No other transaction labels an
    /// agent, so its labels never change once its launch commits. Refused, it writes none of them.
    ///
    /// # Errors
    ///
    /// [`LabelError`]: a transaction that launches no agent or hasn't recorded it yet, more than
    /// an agent's labels may take, or a key the agent is already labelled with.
    pub fn label_launched(
        &self,
        labels: &BTreeMap<LabelWord, LabelWord>,
    ) -> Result<(), LabelError> {
        let agent = self.launching.ok_or(LabelError::NoLaunch)?;
        self.writer
            .undoable(|w| w.label_launched(agent.as_str(), labels))??;
        Ok(())
    }

    /// Opens an item for the human of `kind`, one of the layer's kinds, about `agent`, in this
    /// transaction; answers its id. It says `summary` on one line, cut short as the core's items
    /// are, and offers the kind's actions.
    ///
    /// The human and agents reading items see `summary`, so it is in Bazhen's own words: never
    /// words a person typed, nor a caller's. A title it names is quoted as
    /// [`bazhen_protocol::text::literal`] writes one.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for a kind the layer doesn't raise, or a summary with nothing
    /// printable.
    pub fn raise(
        &self,
        kind: &str,
        agent: &AgentId,
        summary: &str,
    ) -> Result<AttentionId, AppendError> {
        self.raise_saying(kind, agent, &printable(summary), Vec::new())
    }

    /// Opens an item as [`Self::raise`] does, but in the lines of `asked`, a question in `agent`'s
    /// own words, with the answers it offers in `asks`, each of them [`printable`]. Only for a kind
    /// that is shown as a question everywhere: in any other, a line of a caller's could pass for one
    /// of Bazhen's.
    ///
    /// # Errors
    ///
    /// As [`Self::raise`]'s.
    pub fn raise_asked(
        &self,
        kind: &str,
        agent: &AgentId,
        asked: &str,
        asks: Vec<AskedQuestion>,
    ) -> Result<AttentionId, AppendError> {
        self.raise_saying(kind, agent, &printable_lines(asked), asks)
    }

    /// Opens an item that says `summary`, which is printable.
    fn raise_saying(
        &self,
        kind: &str,
        agent: &AgentId,
        summary: &str,
        asks: Vec<AskedQuestion>,
    ) -> Result<AttentionId, AppendError> {
        if summary.is_empty() {
            return Err(AppendError::Refused {
                event: "attention.opened",
                reason: "the summary has nothing printable".to_owned(),
            });
        }
        self.writer
            .raise_layer_attention(self.owner, &self.actor, kind, agent, summary, asks)
    }

    /// Files `text` as a note `agent` wrote about `about`, an id of the layer's, in this
    /// transaction, with `noted`, the id of the event the layer appended for it, at that event's
    /// time. `agent`'s headline is its latest note, cut to one line of a list.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for an event that isn't one of the layer's types or has a note
    /// already, an agent the store doesn't have, or an `about` that isn't an id.
    pub fn note_agent(
        &self,
        noted: u64,
        agent: &AgentId,
        about: &str,
        text: &str,
    ) -> Result<(), AppendError> {
        self.writer
            .note_agent(self.owner, noted, agent, about, text)
    }

    /// The answer first given to the layer's idempotency `key`, if it was given for `request`,
    /// for a request whose answer comes after work it does outside the transaction. A layer's keys
    /// are its own: no other layer's, none of its launches' and none of the core's meet them.
    ///
    /// But a layer that adopts a core table took over the routes that wrote it, and the keys
    /// their callers gave the core: a key it hasn't answered is answered as the core first
    /// answered it, so a repeat of a request the core took before the layer was there is
    /// answered as it was, and runs nothing twice. No key the core took starts as a layer's
    /// do, so one that does is never read this way: it would be another layer's, or a launch's.
    ///
    /// # Errors
    ///
    /// [`OnceError::Conflict`] when the key was first used for another request.
    pub fn replay<R: DeserializeOwned>(
        &self,
        key: &str,
        request: &str,
    ) -> Result<Option<R>, OnceError> {
        match self.writer.replay(&self.keyed(key), request)? {
            None if self.owner.adopts() && !key.starts_with(LAYER_KEY_PREFIX) => {
                self.writer.replay(key, request)
            }
            answered => Ok(answered),
        }
    }

    /// Records `response` as the answer to the layer's idempotency `key` for `request`, in this
    /// transaction, for [`LayerTx::replay`].
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or `serde_json`'s writing the answer.
    pub fn answered<R: Serialize>(
        &self,
        key: &str,
        request: &str,
        response: &R,
    ) -> Result<(), OnceError> {
        self.writer.answered(&self.keyed(key), request, response)
    }

    /// The layer's `key` as the store keeps it, under the layer's name, which holds no `:`, apart
    /// from the keys of the layer's launches and its mail.
    fn keyed(&self, key: &str) -> String {
        format!("layer:{}:once:{key}", self.layer)
    }

    /// The key of the layer's mail as the store keeps it, apart from its other keys.
    fn delivered(&self, key: &str) -> String {
        format!("layer:{}:deliver:{key}", self.layer)
    }

    /// The key of a sender's mail the layer sends as the store keeps it, apart from its other keys.
    fn sent(&self, key: &str) -> String {
        format!("layer:{}:send:{key}", self.layer)
    }

    /// Queues `text` for `agent` in this transaction, as Bazhen's mail, once for the layer's
    /// idempotency `key`: a repeat of the key queues nothing and answers what the first did. Once
    /// the transaction commits, the mail goes to the agent as the core's does; if it rolls back,
    /// none goes.
    ///
    /// `text` is in Bazhen's own words: never words a person typed, nor a caller's. A title it
    /// names is quoted as [`bazhen_protocol::text::literal`] writes one.
    ///
    /// # Errors
    ///
    /// [`Undelivered`]: refused for mail past the mailbox's limit, an agent that takes none now
    /// or is gone, a key first used for another request, or a daemon that runs no agents.
    pub fn deliver(
        &self,
        agent: &AgentId,
        key: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_under(
            self.writer,
            harnesses,
            agent,
            &self.delivered(key),
            text,
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// Queues the own `words` of whoever this transaction acts for to `agent`, in it, once for
    /// the layer's idempotency `key`, as that sender's message: from the agent whose call it is,
    /// never another, or from the human. The agent reads `text`, under the sender's name, and
    /// `text` carries nothing of the sender's but `words`: it is only the layer's own wording
    /// around them. The message keeps `words` as they were written, which is what the human sees.
    /// A repeat of the key answers what the first did. Once the transaction commits, the mail
    /// goes to the agent as the core's does; if it rolls back, none goes.
    ///
    /// # Errors
    ///
    /// [`Undelivered`]: refused for the system, which has no words of its own to send (Bazhen's
    /// go through [`LayerTx::deliver`]); for a sender that isn't open, or that sends to itself;
    /// for words that aren't a message's body by the edge's rule, an agent that takes no mail now
    /// or is gone, a key first used for another request, or a daemon that runs no agents.
    pub fn send(
        &self,
        agent: &AgentId,
        key: &str,
        words: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let from = match &self.actor {
            LayerActor::Agent(caller) => Some(caller),
            LayerActor::User => None,
            LayerActor::System => {
                let none = "the system sends no one's words: Bazhen's own go as delivered mail";
                return Err(Undelivered(Sending::Invalid(none.to_owned())));
            }
        };
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_as(
            self.writer,
            harnesses,
            from,
            agent,
            &self.sent(key),
            Framed {
                text,
                words,
                answers: None,
            },
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// Queues the human's own `words` to the agent that raised the open item `id`, of one of the
    /// layer's kinds, as [`LayerTx::send`] does, as what answers that item. The item stays open:
    /// [`LayerTx::close_answered`] closes it.
    ///
    /// # Errors
    ///
    /// As [`LayerTx::send`]'s; refused too for anyone but the human, whose items these are, and for
    /// an item that isn't open or isn't of the layer's kinds.
    pub fn send_answering(
        &self,
        id: &AttentionId,
        key: &str,
        words: &str,
        text: &str,
    ) -> Result<SendMessageResponse, Undelivered> {
        let refused = |why: String| Undelivered(Sending::Invalid(why));
        if self.actor != LayerActor::User {
            return Err(refused("only the human answers an item".to_owned()));
        }
        let item = (self.writer.reads().attention_item(id.as_str()))
            .map_err(|err| Undelivered(Sending::from(err)))?;
        let raises = |item: &AttentionItem| item.open && self.owner.raises(&item.kind);
        let Some(item) = item.filter(raises) else {
            return Err(refused(format!("no open item {id} of the layer's")));
        };
        let harnesses = self.harnesses.ok_or(Undelivered(Sending::Unavailable))?;
        let mut queued = self.queued.borrow_mut();
        crate::mail::send_as(
            self.writer,
            harnesses,
            None,
            &item.agent,
            &self.sent(key),
            Framed {
                text,
                words,
                answers: Some(id),
            },
            &mut queued,
        )
        .map_err(Undelivered)
    }

    /// A new id of kind `K` for an entity the layer makes, minted now as the core mints its own.
    ///
    /// # Errors
    ///
    /// [`AppendError::NoId`] when the kernel gives no random bytes.
    pub fn mint<K: bazhen_protocol::ids::Kind>(
        &self,
    ) -> Result<bazhen_protocol::ids::Id<K>, AppendError> {
        self.writer.mint()
    }

    /// Withdraws the open item `id`, of one of the layer's kinds, in this transaction: it no
    /// longer needs the human, and closes as stale.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for an item of a core kind or another layer's, or one not open.
    pub fn withdraw(&self, id: &AttentionId) -> Result<u64, AppendError> {
        self.writer
            .close_layer_attention(self.owner, &self.actor, id)
    }

    /// Closes the open item `id`, of one of the layer's kinds, in this transaction, as answered;
    /// answers its event's id. Only in a call of the human's: no agent and no work of the system's
    /// answers for them.
    ///
    /// # Errors
    ///
    /// [`AppendError`]: refused for any other caller, an item that isn't open, or one that isn't of
    /// the layer's kinds.
    pub fn close_answered(&self, id: &AttentionId) -> Result<u64, AppendError> {
        self.writer
            .close_layer_attention_replied(self.owner, &self.actor, id)
    }
}

impl<'a> Deref for LayerTx<'a> {
    type Target = Gated<'a>;

    fn deref(&self) -> &Gated<'a> {
        &self.gated
    }
}

/// The layers' hooks on an agent's close, each with the owner its writes are checked as, and what
/// says whether its worktree's work is finished.
#[derive(Debug, Clone, Default)]
pub struct OnCloses(Arc<[OnClose]>, Option<(FinishedOf, Owner)>);

#[derive(Debug, Clone, Copy)]
pub struct OnClose {
    pub owner: Owner,
    pub layer: &'static str,
    pub run: CloseHook,
}

impl OnCloses {
    /// The hooks of the layers that have one, in their order.
    pub fn new(hooks: Vec<OnClose>, finished: Option<(FinishedOf, Owner)>) -> Self {
        Self(hooks.into(), finished)
    }

    /// Whether the work the worktree `name` was made for is finished. It reads the store, so never
    /// call it on the async threads.
    pub(crate) fn finished(&self, store: &Writer, name: &str) -> rusqlite::Result<bool> {
        match self.1 {
            Some((of, owner)) => store.reader()?.gated(owner, |gated| of(gated, name))?,
            None => Ok(false),
        }
    }

    /// Runs each hook on `agent`'s close, in the close's write, adding the mail it queued to
    /// `queued`; answers the ids of the events they appended. One that fails is undone alone.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, in undoing a hook: the close's write can't be trusted then.
    pub(crate) fn run(
        &self,
        w: &bazhen_store::Writer<'_>,
        harnesses: &Harnesses,
        agent: &AgentId,
        closed: u64,
        queued: &mut Vec<Queued>,
    ) -> rusqlite::Result<Vec<u64>> {
        let mut ids = Vec::new();
        for hook in self.0.iter() {
            let ran = run_hook(w, harnesses, (hook.owner, hook.layer), queued, |tx| {
                (hook.run)(tx, agent, closed)
            })?;
            match ran {
                Some(appended) => ids.extend(appended),
                None => hook_failed(hook.layer, Hooked::Close(agent)),
            }
        }
        Ok(ids)
    }
}

/// The layers' hooks on their own items, each with the owner its writes are checked as.
#[derive(Debug, Clone, Default)]
pub struct OnItems(Arc<[OnItem]>);

#[derive(Debug, Clone, Copy)]
pub struct OnItem {
    pub owner: Owner,
    pub layer: &'static str,
    pub kinds: &'static [AttentionKindSpec],
    pub run: AttentionHook,
}

impl OnItems {
    /// The hooks of the layers that have one, in their order.
    pub fn new(hooks: Vec<OnItem>) -> Self {
        Self(hooks.into())
    }

    /// Runs the hook of the layer that raises `item`'s kind, if it has one, on `turn`, recorded by
    /// `event`, in that event's write, adding the mail it queued to `queued`; answers the ids of
    /// the events it appended. Where it fails, it alone is undone.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, in undoing the hook: the write can't be trusted then.
    pub fn run(
        &self,
        w: &bazhen_store::Writer<'_>,
        harnesses: &Harnesses,
        item: &AttentionItem,
        (turn, event): (AttentionTurn, u64),
        queued: &mut Vec<Queued>,
    ) -> rusqlite::Result<Vec<u64>> {
        let kind = item.kind.as_str();
        let raises = |hook: &&OnItem| hook.kinds.iter().any(|raised| raised.name == kind);
        let Some(hook) = self.0.iter().find(raises) else {
            return Ok(Vec::new());
        };
        let ran = run_hook(w, harnesses, (hook.owner, hook.layer), queued, |tx| {
            (hook.run)(tx, item, turn, event)
        })?;
        if ran.is_none() {
            hook_failed(hook.layer, Hooked::Item(&item.id));
        }
        Ok(ran.unwrap_or_default())
    }
}

/// Runs `hook` for the layer `layer` in `w`'s write, as the system's, adding the mail it queued to
/// `queued`; answers the ids of the events it appended, or none where it failed and was undone.
///
/// # Errors
///
/// `SQLite`'s, in undoing the hook.
fn run_hook(
    w: &bazhen_store::Writer<'_>,
    harnesses: &Harnesses,
    (owner, layer): (Owner, &'static str),
    queued: &mut Vec<Queued>,
    hook: impl FnOnce(&LayerTx<'_>) -> Result<Vec<u64>, HookError>,
) -> rusqlite::Result<Option<Vec<u64>>> {
    let mine = RefCell::new(Vec::new());
    let ran = w.undoable(|w| {
        hook(&LayerTx::opened(
            w,
            (owner, layer),
            LayerActor::System,
            None,
            Some(harnesses),
            &mine,
        ))
    })?;
    Ok(ran.ok().inspect(|_| queued.extend(mine.into_inner())))
}

/// What a layer's hook ran in.
#[derive(Debug, Clone, Copy)]
pub enum Hooked<'a> {
    Close(&'a AgentId),
    Item(&'a AttentionId),
    Start,
}

/// Logs that `layer` kept nothing of what its hook did in `hooked`, as the hook failed. It takes
/// no text, so the hook's error, whose words may be a person's, can't reach the log.
pub fn hook_failed(layer: &'static str, hooked: Hooked<'_>) {
    match hooked {
        Hooked::Close(agent) => tracing::warn!(
            "bazhen: layer {layer} kept nothing of what it did as agent {agent} closed: its hook \
             failed"
        ),
        Hooked::Item(item) => tracing::warn!(
            "bazhen: layer {layer} kept nothing of what it did as the human dismissed or reopened \
             {item}: its hook failed"
        ),
        Hooked::Start => {
            tracing::warn!("bazhen: layer {layer} kept nothing of its start: its hook failed");
        }
    }
}
