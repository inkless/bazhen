//! The channel to one harness's server, made again whenever it ends for as long as any agent is
//! bound: nothing announces a server's restart or update, and only a client that picked up a
//! session hears its approvals. Where nothing listens, the harness's own command starts the server;
//! the daemon never runs one of its own.
//!
//! One task drives the connections: it dials, says the [`Session::handshake`], forwards what the
//! server sends to the daemon's queue, picks up every bound session ([`Session::connected`]), and
//! tells of the connection ending. Forwarding never waits on the server, nor on the session: a
//! message that comes while the bound sessions are picked up is in the queue at once, as the
//! TypeScript daemon handled its listener's messages during the resumes, but for one that comes
//! between a reply and the pickup's next step, which waits for that step so the pickup's facts
//! land where its last reply did (`Driver::serve`).

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bazhen_harness::{
    Bound, BoxFuture, ChannelError, ChannelErrorKind, ChannelPort, Endpoint, Install, Keyed,
    RunPort, Session,
};
use bazhen_protocol::agents::StartDetail;
use bazhen_protocol::daemon::ServerDown;
use futures_util::FutureExt as _;
use serde_json::Value;
use tokio::sync::{Mutex, MutexGuard, Notify, mpsc, watch};
use tokio::task::coop::unconstrained;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::rpc::{self, Heard, Inbound, Rpc};
pub use bazhen_config::launchers::Kept;

/// The first wait before connecting again after a connection ends or fails.
pub const FIRST_RETRY: Duration = Duration::from_secs(1);
/// The longest wait before connecting again: it doubles up to this.
const MAX_RETRY: Duration = Duration::from_secs(60);
/// A connection that lasted this long was a good one: the wait starts again from the first.
const STABLE: Duration = Duration::from_secs(30);
/// How long the harness's command to start its server may take, unless it installs it first.
pub const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How many servers a request is tried on when each is draining as it arrives.
const DRAINING_ATTEMPTS: u32 = 3;
/// Why a server that isn't started by itself can't be reached.
const NOT_RUNNING: &str = "its server isn't running: launching or respawning an agent through its \
     launcher starts it";
/// Why a launch failed whose server was started, and didn't stay up.
const WENT_AWAY: &str = "its server went away again as soon as it was started";

/// The wait before the connection after next, after one that failed, or that lived `lived`: it
/// doubles up to a minute, so a server that accepts and drops at once isn't dialled every second,
/// and starts again from `first` after a connection that held.
fn next_delay(current: Duration, lived: Option<Duration>, first: Duration) -> Duration {
    match lived {
        Some(lived) if lived >= STABLE => first,
        _ => (current * 2).min(MAX_RETRY),
    }
}

/// What the channel tells the daemon, in the order it happened.
#[derive(Debug)]
pub enum Event {
    /// The server's own request or notification, and the connection to answer a request on.
    Inbound { message: Inbound, on: Rpc },
    /// A connection's handshake named the server's version, none when it named none.
    Version(Option<String>),
    /// A connection picked up every bound session, and is still up: which it picked up. A
    /// connection that ended meanwhile tells nothing of that, as it picks them up on the next.
    Connected(Vec<Keyed>),
    /// A session was picked up on the connection still up, after everything the server sent
    /// before its reply: what holds of it now. One the server unloaded, picked up again alone, or
    /// one of those a new connection picks up, each as its own reply is read.
    Reloaded(Vec<Keyed>),
    /// A connection that passed its handshake ended.
    Disconnected(Vec<Keyed>),
    /// The server can't be reached, and nothing starts it but a launch: what holds of each bound
    /// session until one does. Told once until a connection is up again.
    Unserved(Vec<Keyed>),
}

/// What the channel needs of the daemon.
pub struct Options {
    pub session: Box<dyn Session>,
    /// The agents bound to the harness's sessions, each picked up on every new connection.
    pub bound: Box<dyn Fn() -> Vec<Bound> + Send + Sync>,
    pub run: Arc<dyn RunPort>,
    /// For a server that a launcher's command starts, which may ask a person to log in: it is
    /// started only for [`Channel::connect_to_launch`], and once by itself when one that was up is
    /// gone from under its agents.
    /// None for one started whenever nothing listens.
    pub kept: Option<Box<dyn Kept>>,
    /// The daemon's queue, which the channel waits on when it is full.
    pub events: mpsc::Sender<Event>,
    /// Called as what [`Channel::installing`] says changes.
    pub installing_changed: Box<dyn Fn() + Send + Sync>,
    /// The first wait before connecting again, [`FIRST_RETRY`] but in tests.
    pub first_retry: Duration,
}

/// The connection that is up, and the last failure to make one.
#[derive(Debug, Clone, Default)]
struct Link {
    up: Option<Rpc>,
    failures: u64,
    failed: Option<ChannelError>,
    /// Whether a launch waits for a try, which may then start a server that isn't always started,
    /// until one that could start it fails or a connection is up.
    launching: bool,
    /// How many of the failures were of a try that could start the server.
    unstarted: u64,
}

impl Link {
    /// Fails every launch that waits for a start, and lets no later try start the server for them.
    fn launches_fail(&mut self, error: ChannelError) {
        self.unstarted += 1;
        self.launching = false;
        self.failed = Some(error);
    }

    fn is_up(&self) -> bool {
        self.up.as_ref().is_some_and(Rpc::open)
    }
}

struct Shared {
    session: Mutex<Box<dyn Session>>,
    bound: Box<dyn Fn() -> Vec<Bound> + Send + Sync>,
    link: watch::Sender<Link>,
    /// A request, or an agent newly bound, wants a connection now.
    wanted: Notify,
    /// Each session picked up again, as it is asked and as it ends.
    reloads: mpsc::UnboundedSender<Reload>,
    installing: std::sync::Mutex<Option<StartDetail>>,
    installing_changed: Box<dyn Fn() + Send + Sync>,
    stop: CancellationToken,
}

impl Shared {
    fn installing(&self) -> std::sync::MutexGuard<'_, Option<StartDetail>> {
        self.installing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// An install under way, which [`Channel::installing`] tells of until this is dropped.
struct Installing<'a>(&'a Shared);

impl<'a> Installing<'a> {
    fn begin(shared: &'a Shared, install: &Install) -> Self {
        *shared.installing() = Some(StartDetail {
            phase: install.phase,
            doing: install.doing.clone(),
        });
        (shared.installing_changed)();
        Self(shared)
    }
}

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        *self.0.installing() = None;
        (self.0.installing_changed)();
    }
}

/// A handle to the channel. It connects on first use, or at once when an agent is bound, and ends
/// when its stop token is cancelled.
#[derive(Clone)]
pub struct Channel {
    shared: Arc<Shared>,
}

/// Where the channel's task stands in what the server sent: its queue, and the message it holds.
/// Gathered only to keep `Driver::serve` within clippy's line limit.
struct Place<'a> {
    inbox: &'a mut rpc::Inbox,
    held: &'a mut Option<Heard>,
}

/// A pickup on a connection, as the channel's task is told of it.
#[derive(Debug)]
enum Reload {
    /// One of its requests is about to be asked, the counted replies read numbering `before`.
    Asked { on: Rpc, before: u64 },
    /// It found `event` to tell where its reply that was read last came, read once the counted
    /// replies numbered `last`, and goes on.
    Found { on: Rpc, event: Event, last: u64 },
    /// It ended, with what it found to tell, if anything, and the counted replies read once its
    /// last reply was, none when none of its own was read.
    Ended {
        on: Rpc,
        found: Option<Event>,
        last: Option<u64>,
    },
}

/// Sessions being picked up on a connection, and the port their requests go through: a
/// connection's pickup of every bound session, or one taken from a [`Locked`]
/// ([`Locked::pickup`]), which borrows the lock, so it can neither outlive it nor ask on another
/// connection. Each holds the session's lock, so one runs on a connection at a time, and only its
/// requests are counted ([`Rpc::request_counted`]) while it does. It asks one request at a time:
/// what the server sent is placed by the order of its replies. Until it ends, a message the
/// server sends after one of its replies waits for its next request or its end, whatever else is
/// asked meanwhile, so what the pickup found is told where its last reply came. Dropped without
/// [`Pickup::ended`], it ends with nothing to tell.
#[derive(Debug)]
pub struct Pickup<'a> {
    reloads: &'a mpsc::UnboundedSender<Reload>,
    on: &'a Rpc,
    /// What it found is told as.
    found: fn(Vec<Keyed>) -> Event,
    /// The counted replies read when it was taken.
    first: u64,
    ended: AtomicBool,
}

impl<'a> Pickup<'a> {
    fn new(
        reloads: &'a mpsc::UnboundedSender<Reload>,
        on: &'a Rpc,
        found: fn(Vec<Keyed>) -> Event,
    ) -> Self {
        let first = on.counted();
        Self {
            reloads,
            on,
            found,
            first,
            ended: AtomicBool::new(false),
        }
    }
}

impl Pickup<'_> {
    /// The pickup found `facts`, or nothing to tell.
    pub fn ended(self, facts: Option<Vec<Keyed>>) {
        self.end(facts);
    }

    /// What one of the sessions it picks up holds, as its reply that was read last says: told
    /// where that reply came, ahead of what the server sent after it.
    fn found_at_reply(&self, facts: Vec<Keyed>) {
        let last = self.on.counted();
        if facts.is_empty() || last == self.first {
            return;
        }
        let found = Reload::Found {
            on: self.on.clone(),
            event: Event::Reloaded(facts),
            last,
        };
        // Unread only once the channel's task has ended, when nothing is told any more.
        let _ = self.reloads.send(found);
    }

    fn end(&self, facts: Option<Vec<Keyed>>) {
        if !self.ended.swap(true, Ordering::AcqRel) {
            // Every counted reply read since it was taken is its own, even one whose request was
            // dropped before it returned, as one pickup runs on a connection at a time.
            let last = self.on.counted();
            let ended = Reload::Ended {
                on: self.on.clone(),
                found: facts.map(self.found),
                last: (last > self.first).then_some(last),
            };
            // Unread only once the channel's task has ended, when nothing is told any more.
            let _ = self.reloads.send(ended);
        }
    }
}

impl Drop for Pickup<'_> {
    fn drop(&mut self) {
        self.end(None);
    }
}

impl ChannelPort for Pickup<'_> {
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        self.request_within(method, params, rpc::REQUEST_TIMEOUT)
    }

    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        Box::pin(async move {
            let before = self.on.counted();
            let _ = self.reloads.send(Reload::Asked {
                on: self.on.clone(),
                before,
            });
            Ok(self.on.request_counted(method, params, within).await?)
        })
    }

    fn notify<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        ChannelPort::notify(self.on, method, params)
    }
}

/// The session, held from the channel's own task, and the connection that was up when it was
/// taken. Nothing said under it may go through [`Channel`]: a connection made again waits on it.
pub struct Locked<'a> {
    session: MutexGuard<'a, Box<dyn Session>>,
    on: Option<Rpc>,
    reloads: &'a mpsc::UnboundedSender<Reload>,
}

impl Locked<'_> {
    /// The session, and a pickup of one of its sessions on the connection up when this was taken,
    /// if one was ([`Pickup`]): ask through it alone, and end it before this is let go.
    pub fn pickup(&mut self) -> Option<(&mut dyn Session, Pickup<'_>)> {
        let on = self.on.as_ref()?;
        let pickup = Pickup::new(self.reloads, on, Event::Reloaded);
        Some((&mut **self.session, pickup))
    }

    /// Whether the connection up when it was taken is `on`.
    pub fn is_on(&self, on: &Rpc) -> bool {
        self.on.as_ref().is_some_and(|up| up.same(on))
    }

    /// The connection up when it was taken, if one was.
    pub fn on(&self) -> Option<Rpc> {
        self.on.clone()
    }

    /// The session, and the connection it was up on, if one was.
    pub fn parts(&mut self) -> (&mut dyn Session, Option<&dyn ChannelPort>) {
        (
            &mut **self.session,
            self.on.as_ref().map(|on| on as &dyn ChannelPort),
        )
    }
}

impl fmt::Debug for Options {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("first_retry", &self.first_retry)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Channel")
            .field("link", &*self.shared.link.borrow())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Locked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Locked")
            .field("on", &self.on)
            .finish_non_exhaustive()
    }
}

fn closed() -> ChannelError {
    ChannelError {
        kind: ChannelErrorKind::Failed,
        message: "the daemon is stopping".to_owned(),
    }
}

impl Channel {
    /// Starts the channel's task under `tasks`. It connects at once if any agent is bound.
    pub fn start(options: Options, tasks: &TaskTracker, stop: CancellationToken) -> Self {
        let mut session = options.session;
        if let Some(address) = options.kept.as_ref().and_then(|kept| kept.read()) {
            session.kept(&address);
        }
        let (reloads, reloaded) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            session: Mutex::new(session),
            bound: options.bound,
            link: watch::Sender::new(Link::default()),
            wanted: Notify::new(),
            reloads,
            installing: std::sync::Mutex::default(),
            installing_changed: options.installing_changed,
            stop,
        });
        let driver = Driver {
            shared: Arc::clone(&shared),
            kept: options.kept,
            run: options.run,
            events: options.events,
            first: options.first_retry,
            tasks: tasks.clone(),
        };
        tasks.spawn(driver.drive(reloaded));
        Self { shared }
    }

    /// Connects for a launch, which alone may start a server that isn't always started.
    ///
    /// # Errors
    ///
    /// Why no server could be reached or started, after one try that could start it.
    pub async fn connect_to_launch(&self) -> Result<(), ChannelError> {
        let before = self.shared.link.borrow().unstarted;
        // Asked each time none is up: a try that began before this may not have started the
        // server, and one that was up can be gone before this saw it. Not once it has failed.
        let ask = || {
            self.shared.link.send_if_modified(|link| {
                link.launching |= !link.is_up() && link.unstarted == before;
                false
            });
        };
        self.connected_since(|link| link.unstarted > before, ask)
            .await
            .map(|_| ())
    }

    /// Connects now if any agent is bound and no connection is up, so its approvals reach the
    /// inbox without waiting for a request.
    pub fn keep_connected(&self) {
        if !self.shared.link.borrow().is_up() && !(self.shared.bound)().is_empty() {
            self.shared.wanted.notify_one();
        }
    }

    /// What the harness's start command installs now, as [`Install::doing`] words it, while a
    /// start that installs first runs.
    pub fn installing(&self) -> Option<StartDetail> {
        self.shared.installing().clone()
    }

    /// Whether a connection is up.
    #[cfg(feature = "testing")]
    pub fn up(&self) -> bool {
        self.shared.link.borrow().is_up()
    }

    /// The connection up now, if one is: a request on it fails at once once it drops, rather
    /// than waiting for the next, as one through [`Channel`] does.
    pub fn connection(&self) -> Option<Rpc> {
        self.shared.link.borrow().up.clone().filter(Rpc::open)
    }

    /// The session, once the channel's task isn't using it, and the connection up then. While it
    /// is held the channel can neither pick up the bound sessions on a new connection nor tell of
    /// one that ended, so never call [`Channel::request`] or [`Channel::notify`] while holding
    /// it: they wait on a connection only that task can make. Use the one [`Locked::parts`] gives.
    pub async fn locked(&self) -> Locked<'_> {
        let session = self.shared.session.lock().await;
        let on = self.shared.link.borrow().up.clone();
        let reloads = &self.shared.reloads;
        Locked {
            session,
            on,
            reloads,
        }
    }

    /// One request's result. A server draining before it exits refuses new work, so the request
    /// waits for that server to go and is sent to the next one, up to three.
    ///
    /// # Errors
    ///
    /// No connection could be made, or the request's own, as [`Rpc::request`] fails it.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ChannelError> {
        self.request_within(method, params, rpc::REQUEST_TIMEOUT)
            .await
    }

    /// The same, with no reply waited for past `within` on each server it is sent to.
    ///
    /// # Errors
    ///
    /// As [`Channel::request`] fails it, or with no reply within `within`.
    pub async fn request_within(
        &self,
        method: &str,
        params: Value,
        within: Duration,
    ) -> Result<Value, ChannelError> {
        let mut attempt = 1;
        loop {
            let on = self.connected().await?;
            match on.request_within(method, params.clone(), within).await {
                Err(error) if error.draining() && attempt < DRAINING_ATTEMPTS => {
                    self.ended(&on).await;
                    attempt += 1;
                }
                outcome => return Ok(outcome?),
            }
        }
    }

    /// One notification.
    ///
    /// # Errors
    ///
    /// No connection could be made, or it ended.
    pub async fn notify(&self, method: &str, params: Value) -> Result<(), ChannelError> {
        Ok(self.connected().await?.notify(method, params)?)
    }

    /// The connection that is up, or the next one made, which a connection that can't be made
    /// fails.
    async fn connected(&self) -> Result<Rpc, ChannelError> {
        let before = self.shared.link.borrow().failures;
        self.connected_since(|link| link.failures > before, || ())
            .await
    }

    /// The same, but failed only once what the channel says has `failed` it, and `ask`ing for more
    /// than a connection each time none is up.
    async fn connected_since(
        &self,
        failed: impl Fn(&Link) -> bool,
        ask: impl Fn(),
    ) -> Result<Rpc, ChannelError> {
        let mut link = self.shared.link.subscribe();
        loop {
            {
                let now = link.borrow_and_update();
                if let Some(up) = now.up.as_ref().filter(|up| up.open()) {
                    return Ok(up.clone());
                }
                if failed(&now) {
                    return Err(now.failed.clone().unwrap_or_else(closed));
                }
            }
            if self.shared.stop.is_cancelled() {
                return Err(closed());
            }
            // Asked again on every change that shows none up: a connection that came and went
            // before this request looked took its ask with it, and with no agent bound nothing
            // else would make the next.
            ask();
            self.shared.wanted.notify_one();
            if link.changed().await.is_err() {
                return Err(closed());
            }
        }
    }

    /// Once `on` has ended, which the channel's task tells as it lets the connection go, or a
    /// request's timeout has passed, for a draining server that holds its connections.
    async fn ended(&self, on: &Rpc) {
        let mut link = self.shared.link.subscribe();
        // The sender lives as long as this handle does; a server still there is asked again.
        let _ = tokio::time::timeout(rpc::REQUEST_TIMEOUT, link.wait_for(|_| !on.open())).await;
    }
}

impl ChannelPort for Channel {
    fn request<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        Box::pin(Self::request(self, method, params))
    }

    fn request_within<'a>(
        &'a self,
        method: &'a str,
        params: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, ChannelError>> {
        Box::pin(Self::request_within(self, method, params, within))
    }

    fn notify<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(Self::notify(self, method, params))
    }

    fn down(&self) -> Option<ServerDown> {
        if self.connection().is_some() {
            return None;
        }
        if let Some(StartDetail { doing: why, .. }) = self.installing() {
            return Some(ServerDown {
                starting: true,
                why,
            });
        }
        let failed = self.shared.link.borrow().failed.clone()?;
        Some(ServerDown {
            starting: false,
            why: failed.message,
        })
    }
}

/// The channel's task.
struct Driver {
    shared: Arc<Shared>,
    kept: Option<Box<dyn Kept>>,
    run: Arc<dyn RunPort>,
    events: mpsc::Sender<Event>,
    first: Duration,
    tasks: TaskTracker,
}

/// A connection that passed its handshake.
struct Opened {
    on: Rpc,
    inbox: rpc::Inbox,
    /// Cancelled to end it.
    ending: CancellationToken,
}

impl Driver {
    async fn drive(self, mut reloads: mpsc::UnboundedReceiver<Reload>) {
        let stop = self.shared.stop.clone();
        let mut retry = self.first;
        let mut wait = Duration::ZERO;
        // One whose address only its start says is started only for a launch, or when it was lost.
        let always = self
            .shared
            .session
            .lock()
            .await
            .endpoint()
            .through
            .is_none();
        // Whether the server that was up is gone from under its agents, and may be started for that.
        let mut lost = false;
        // Whether the last start was for that, and has yet to hold: it isn't followed by another.
        let mut alone = false;
        let mut told = false;
        loop {
            let bound = !(self.shared.bound)().is_empty();
            tokio::select! {
                biased;
                () = stop.cancelled() => break,
                () = self.shared.wanted.notified() => {}
                () = tokio::time::sleep(wait), if bound => {}
            }
            let launching = self.shared.link.borrow().launching;
            let may_start = always || launching || lost;
            // One start is for all that asked for it.
            lost = false;
            let mut ran = false;
            let opened = tokio::select! {
                biased;
                () = stop.cancelled() => break,
                opened = self.open(may_start, &mut ran) => opened,
            };
            alone = !launching && (alone || ran);
            let lived = match opened {
                Ok(Opened { on, inbox, ending }) => {
                    told = false;
                    let lived = self.serve(on, inbox, ending, &mut reloads).await.elapsed();
                    if ran && !always && lived < STABLE {
                        // A launch that waits is told, as the command isn't run again for it.
                        self.shared.link.send_modify(|link| {
                            link.launches_fail(ChannelError {
                                kind: ChannelErrorKind::Failed,
                                message: WENT_AWAY.to_owned(),
                            });
                        });
                    }
                    alone &= lived < STABLE;
                    lost = !alone && !(self.shared.bound)().is_empty();
                    Some(lived)
                }
                Err(error) => {
                    let address = self.shared.session.lock().await.endpoint().address;
                    tracing::warn!(
                        "bazhen: can't connect to {}: {}",
                        address.as_deref().unwrap_or("a server not started yet"),
                        error.message
                    );
                    // What asked while it was tried is told of the failure: the next try waits.
                    let _ = self.shared.wanted.notified().now_or_never();
                    self.shared.link.send_modify(|link| {
                        link.failures += 1;
                        // A launch that asked while it ran is told of it too: the command isn't
                        // run again for each.
                        if may_start {
                            link.launches_fail(error);
                        } else {
                            link.failed = Some(error);
                        }
                    });
                    let bound = (self.shared.bound)();
                    let asked = self.shared.link.borrow().launching;
                    if !always && !told && !asked && !bound.is_empty() {
                        let facts = self.shared.session.lock().await.unserved(&bound);
                        told = self.tell(Event::Unserved(facts)).await;
                    }
                    None
                }
            };
            wait = retry;
            retry = next_delay(retry, lived, self.first);
        }
        self.shared.link.send_modify(|link| {
            link.up = None;
            link.failures += 1;
            link.launches_fail(closed());
        });
    }

    /// A connection that passed its handshake, starting the server first where nothing listens, if
    /// it `may_start` it: `ran` once the command that does is.
    async fn open(&self, may_start: bool, ran: &mut bool) -> Result<Opened, ChannelError> {
        let ending = self.shared.stop.child_token();
        let endpoint = self.shared.session.lock().await.endpoint();
        let connected = match &endpoint.address {
            Some(address) => {
                match rpc::connect(Path::new(address), &self.tasks, ending.clone()).await {
                    Err(error) if error.absent => None,
                    connected => Some(connected?),
                }
            }
            None => None,
        };
        let (on, inbox) = if let Some(connected) = connected {
            connected
        } else if !may_start {
            return Err(ChannelError {
                kind: ChannelErrorKind::Failed,
                message: NOT_RUNNING.to_owned(),
            });
        } else {
            *ran = true;
            let address = self.start_server(&endpoint).await?;
            rpc::connect(Path::new(&address), &self.tasks, ending.clone()).await?
        };
        // A handshake that fails drops the connection's every handle, which ends it.
        let mut session = self.shared.session.lock().await;
        let version = session.handshake(&on).await?;
        let reached = session.endpoint().address;
        drop(session);
        if let (Some(kept), Some(address)) = (&self.kept, &reached) {
            kept.write(address);
        }
        self.tell(Event::Version(version)).await;
        Ok(Opened { on, inbox, ending })
    }

    /// Tells the daemon `event`, unless the channel stops first; false when it did, or when
    /// nobody reads the queue any more.
    async fn tell(&self, event: Event) -> bool {
        tokio::select! {
            biased;
            () = self.shared.stop.cancelled() => false,
            sent = self.events.send(event) => sent.is_ok(),
        }
    }

    /// The install the next start makes first, if it has yet to be made. A path that can't be read
    /// is no sign of one.
    async fn pending_install(endpoint: &Endpoint) -> Option<&Install> {
        let install = endpoint.install.as_ref()?;
        let Some(done) = &install.done else {
            return Some(install);
        };
        // The link itself: a harness installs nothing over a broken one.
        let found = tokio::fs::symlink_metadata(done).await;
        found
            .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            .then_some(install)
    }

    /// Runs the command that starts the server: where it listens then.
    async fn start_server(&self, endpoint: &Endpoint) -> Result<String, ChannelError> {
        // An agent may read this: a launcher's command, and what that prints, are a person's.
        let command = match &endpoint.through {
            Some(launcher) => format!("the command of the launcher {launcher}"),
            None => format!("`{}`", endpoint.start.join(" ")),
        };
        let install = Self::pending_install(endpoint).await;
        let (limit, during) = match install {
            Some(install) => {
                tracing::info!(
                    "bazhen: {command} is {}, which may take up to {:?}",
                    install.doing,
                    install.within
                );
                // A launcher's is named already.
                let during = match endpoint.through {
                    Some(_) => String::new(),
                    None => format!(" while {}", install.doing),
                };
                (install.within, during)
            }
            None => (START_TIMEOUT, String::new()),
        };
        let _installing = install.map(|install| Installing::begin(&self.shared, install));
        let hint = endpoint
            .through
            .as_ref()
            .map_or_else(String::new, |launcher| {
                format!(". Run the command of {launcher} in a terminal to see why")
            });
        let failed = |why: &str| ChannelError {
            kind: ChannelErrorKind::Failed,
            message: format!("{command} didn't start the server{during}: {why}{hint}"),
        };
        let output = self
            .run
            .run(&endpoint.start, limit)
            .await
            .map_err(|error| failed(&error.message))?;
        // What a launcher's command prints is never told, not even in the harness's words.
        if output.code != Some(0) && endpoint.through.is_none() {
            let session = self.shared.session.lock().await;
            if let Some(message) = session.refused(&output.stderr) {
                return Err(ChannelError {
                    kind: ChannelErrorKind::Failed,
                    message,
                });
            }
        }
        let why = match (output.code, output.stderr.trim()) {
            (Some(0), _) => {
                let mut session = self.shared.session.lock().await;
                let read = session.started(&output.stdout);
                read.map_err(|why| failed(&why))?;
                return session
                    .endpoint()
                    .address
                    .ok_or_else(|| failed("it didn't say where the server is"));
            }
            (_, stderr) if !stderr.is_empty() && endpoint.through.is_none() => stderr.to_owned(),
            (Some(code), stderr) if !stderr.is_empty() => {
                format!("it exited {code} with {} bytes on stderr", stderr.len())
            }
            (Some(code), _) => format!("it exited {code}"),
            (None, _) => "a signal ended it".to_owned(),
        };
        Err(failed(&why))
    }

    /// Until the connection ends: forwards what the server sends while the bound sessions are
    /// picked up, then tells of the end. When they were picked up, from which the connection
    /// counts as held, as the TypeScript daemon counted it.
    ///
    /// `Connected` falls where the pickup's last reply did among what the server sent: after
    /// everything before it, a resumed session's requests asked again among them, and before
    /// everything after it, which is newer than the facts the reply gave. The reader queues each
    /// message in the order it came, with how many of the pickup's replies it had read then, and
    /// a reply skips the queue, so what came before the reply is already queued once the pickup
    /// has it. A message that came after one of the pickup's replies waits until the pickup asks
    /// another, which puts it before that one's reply, or ends, which puts it after `Connected`,
    /// whatever other requests wait. Nothing else waits: the pickup's next step after a reply is
    /// to ask again or end, so it waits on neither the server nor the session. Its asks and its
    /// end come down one queue, so the task reads each in the order it was taken.
    ///
    /// A session picked up again, one at a time under the session's lock, is told the same way:
    /// `Reloaded` falls where its last reply did.
    async fn serve(
        &self,
        on: Rpc,
        mut inbox: rpc::Inbox,
        ending: CancellationToken,
        reloads: &mut mpsc::UnboundedReceiver<Reload>,
    ) -> Instant {
        let forward = async {
            // The message that waits, and everything queued behind it.
            let mut held: Option<Heard> = None;
            // The counted replies whose pickup's next step, an ask or its end, has been read: a
            // message that came after more waits until it has, which places it.
            let mut settled = on.counted();
            loop {
                let told = tokio::select! {
                    // A pickup's step first, as it was taken before the replies that came after
                    // it, so where its facts fall is fixed by what arrived, not by a random pick.
                    biased;
                    Some(reload) = reloads.recv() => {
                        let at = Place { inbox: &mut inbox, held: &mut held };
                        self.tell_reload(&on, at, &mut settled, reload).await
                    }
                    heard = inbox.next(), if held.is_none() => match heard {
                        Some(heard) if heard.counted > settled => {
                            held = Some(heard);
                            true
                        }
                        Some(heard) => self.tell_heard(&on, heard).await,
                        None => break,
                    },
                };
                if !told {
                    // Nobody reads what the server says any more, or the channel stopped.
                    ending.cancel();
                }
            }
        };
        let resume = async {
            let mut session = self.shared.session.lock().await;
            // Read under the lock, so a follow that moved an agent before it is picked up whole.
            let bound = (self.shared.bound)();
            let pickup = Pickup::new(&self.shared.reloads, &on, Event::Connected);
            let found = |facts| pickup.found_at_reply(facts);
            let facts = session.connected(&pickup, &bound, &found).await;
            let picked_up = Instant::now();
            // The connection ended while they were picked up: the pickup, dropped, tells nothing.
            if !on.open() {
                return picked_up;
            }
            self.shared.link.send_modify(|link| {
                link.up = Some(on.clone());
                // One that asked meanwhile needs no start: the server is up.
                link.launching = false;
            });
            // A request that asked for a connection while this one was made has it.
            let _ = self.shared.wanted.notified().now_or_never();
            // Ended under the lock, so a session picked up again is told after it.
            pickup.ended(Some(facts));
            drop(session);
            picked_up
        };
        let ((), picked_up) = tokio::join!(forward, resume);
        let facts = {
            let mut session = self.shared.session.lock().await;
            self.shared.link.send_modify(|link| link.up = None);
            session.disconnected()
        };
        self.tell(Event::Disconnected(facts)).await;
        picked_up
    }

    /// Tells what a pickup on `on` says ([`Pickup`]): asked again, the replies before this ask
    /// are `settled`, and a message `at` holds that came before this ask's reply goes; found, what
    /// it found where its reply came, holding what came after until its next step; ended, what it
    /// found where its last reply came, its replies settled. A message held that came after a
    /// later pickup's reply waits for that pickup's next step.
    async fn tell_reload(
        &self,
        on: &Rpc,
        at: Place<'_>,
        settled: &mut u64,
        reload: Reload,
    ) -> bool {
        match reload {
            Reload::Asked { on: from, before } if from.same(on) => {
                *settled = before;
            }
            Reload::Found {
                on: from,
                event,
                last,
            } if from.same(on) => {
                return self.tell_at(on, at.inbox, at.held, event, last).await;
            }
            Reload::Ended {
                on: from,
                found,
                last,
            } if from.same(on) => {
                // Settled first, so what came after its replies isn't held once it can't be told.
                if let Some(last) = last {
                    *settled = last;
                }
                // With no reply of its own, it ended after every reply settled, and before any
                // reply not yet settled, a later pickup's.
                let after = last.unwrap_or(*settled + 1);
                if let Some(event) = found
                    && !self.tell_at(on, at.inbox, at.held, event, after).await
                {
                    return false;
                }
            }
            // Picked up on a connection that ended: the next picked it up again.
            Reload::Asked { .. } | Reload::Found { .. } | Reload::Ended { .. } => return true,
        }
        match at.held.take_if(|heard| heard.counted <= *settled) {
            Some(heard) => self.tell_heard(on, heard).await,
            None => true,
        }
    }

    /// Tells one message of the server's own; false when it couldn't be told.
    async fn tell_heard(&self, on: &Rpc, heard: Heard) -> bool {
        let on = on.clone();
        self.tell(Event::Inbound {
            message: heard.message,
            on,
        })
        .await
    }

    /// Tells what the server sent before a pickup's place that is still queued, then `event`,
    /// what the pickup found, holding the first message queued that the counted replies numbered
    /// `after` or more when it came: its place is its last reply, read once they numbered
    /// `after`, or, with no reply of its own, every reply settled, so what came after a later
    /// pickup's reply waits for it. False when one of the server's messages couldn't be told.
    async fn tell_at(
        &self,
        on: &Rpc,
        inbox: &mut rpc::Inbox,
        held: &mut Option<Heard>,
        event: Event,
        after: u64,
    ) -> bool {
        // A message held came after the pickup's last reply, as only a reply not yet settled
        // holds one, and the ask before settled every reply before it.
        if held.is_none() {
            // Out of the task's coop budget, a receive would say there is nothing though there is.
            while let Some(Some(heard)) = unconstrained(inbox.next()).now_or_never() {
                if heard.counted >= after {
                    *held = Some(heard);
                    break;
                }
                if !self.tell_heard(on, heard).await {
                    return false;
                }
            }
        }
        self.tell(event).await;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::RequestId;
    use crate::testing::{Server, TempDir, accepted, heard, paused, say, within};
    use bazhen_harness::{
        AgentId, Endpoint, Followed, Gate, HarnessActivity, Install, Key, LaunchRequest, Observed,
        Output, Reloaded, RunError, SessionKey,
    };
    use bazhen_protocol::agents::{ActivityValue, ExternalRef, ExternalRefKind, StartPhase};
    use bazhen_protocol::ids::EnvironmentId;
    use bazhen_protocol::names::LauncherName;
    use futures_util::StreamExt as _;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::atomic::AtomicUsize;
    use tokio::net::UnixListener;
    use tokio::sync::Semaphore;
    use tokio::task::JoinHandle;
    use tokio_tungstenite::tungstenite::Message;

    /// Long enough for any test in paused time, where waiting costs nothing.
    const LIMIT: Duration = Duration::from_secs(3600);
    /// For one step that comes at once or never, as `bounded` gives a whole test: a step that never
    /// comes fails at the test's own line, saying what didn't happen.
    const PROMPTLY: Duration = Duration::from_secs(5);
    const START: [&str; 2] = ["serve", "--start"];

    /// A harness's session as the channel drives it: `initialize` names the version, and each
    /// bound session is picked up with a `resume`, which finds it idle when its reply says so.
    struct Fake {
        /// None until a start prints it, or it was kept.
        socket: Option<String>,
        through: Option<LauncherName>,
        install: Option<Install>,
    }

    impl Session for Fake {
        fn endpoint(&self) -> Endpoint {
            Endpoint {
                address: self.socket.clone(),
                start: START.map(str::to_owned).to_vec(),
                through: self.through.clone(),
                install: self.install.clone(),
            }
        }

        fn started(&mut self, stdout: &str) -> Result<(), String> {
            if stdout.starts_with('/') {
                self.socket = Some(stdout.to_owned());
            } else if self.socket.is_none() {
                return Err("it printed no path".to_owned());
            }
            Ok(())
        }

        fn refused(&self, stderr: &str) -> Option<String> {
            let why = stderr.strip_prefix("known: ")?;
            Some(format!("it can't start: {why}"))
        }

        fn kept(&mut self, address: &str) {
            self.socket = Some(address.to_owned());
        }

        fn handshake<'a>(
            &'a mut self,
            channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Result<Option<String>, ChannelError>> {
            Box::pin(async move {
                let answer = channel.request("initialize", json!({})).await?;
                Ok(answer["version"].as_str().map(str::to_owned))
            })
        }

        fn connected<'a>(
            &'a mut self,
            channel: &'a dyn ChannelPort,
            bound: &'a [Bound],
            found: &'a (dyn Fn(Vec<Keyed>) + Sync),
        ) -> BoxFuture<'a, Vec<Keyed>> {
            Box::pin(async move {
                let mut picked = Vec::new();
                for agent in bound {
                    let id = &agent.session.id;
                    let params = json!({ "session": id });
                    if let Ok(answer) = channel.request("resume", params).await {
                        if answer["idle"] == true {
                            found(vec![idle(id)]);
                        }
                        picked.push(resumed(id));
                    }
                }
                picked
            })
        }

        fn reload<'a>(
            &'a mut self,
            _agent: &'a Bound,
            _channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Reloaded> {
            Box::pin(async { Reloaded::NotYet })
        }

        fn release<'a>(
            &'a mut self,
            _session: &'a SessionKey,
            _channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Result<String, ChannelError>> {
            Box::pin(async { Ok(String::new()) })
        }

        fn stop<'a>(
            &'a mut self,
            _session: &'a SessionKey,
            _channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Result<(), ChannelError>> {
            Box::pin(async { Ok(()) })
        }

        fn subagents<'a>(
            &'a mut self,
            _session: &'a SessionKey,
            _channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Result<Vec<SessionKey>, ChannelError>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn disconnected(&mut self) -> Vec<Keyed> {
            vec![ended()]
        }

        fn follow<'a>(
            &'a mut self,
            _agent: &'a Bound,
            _candidate: &'a str,
            _channel: &'a dyn ChannelPort,
        ) -> BoxFuture<'a, Followed> {
            Box::pin(async { Followed::Pending })
        }

        fn unserved(&self, bound: &[Bound]) -> Vec<Keyed> {
            bound.iter().map(|agent| idle(&agent.session.id)).collect()
        }

        fn may_follow_to(&self, _candidate: &str, _announced: &SessionKey) -> bool {
            false
        }
    }

    fn resumed(id: &str) -> Keyed {
        Keyed {
            key: Key::Session(SessionKey(id.to_owned())),
            gate: Gate::None,
            fact: Observed::Resumed,
        }
    }

    fn idle(id: &str) -> Keyed {
        Keyed {
            key: Key::Session(SessionKey(id.to_owned())),
            gate: Gate::None,
            fact: Observed::Activity(HarnessActivity {
                value: ActivityValue::Idle,
                detail: None,
                limit: None,
            }),
        }
    }

    /// What the fake session says when a connection ends, to tell it from the rest.
    fn ended() -> Keyed {
        Keyed {
            key: Key::Account,
            gate: Gate::None,
            fact: Observed::Resumed,
        }
    }

    fn bound(id: &str) -> Bound {
        Bound {
            agent: AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap(),
            session: ExternalRef {
                environment_id: EnvironmentId::parse("env_0190a1b2c3d47abc8def0123456789ab")
                    .unwrap(),
                kind: ExternalRefKind::CodexThread,
                id: id.to_owned(),
            },
            launch: LaunchRequest::default(),
        }
    }

    type Then = dyn Fn() -> Result<Output, RunError> + Send + Sync;

    /// The command that starts the server: it records each run, and ends as `then` says.
    struct Starts {
        ran: std::sync::Mutex<Vec<(Vec<String>, Duration, Instant)>>,
        then: Box<Then>,
        /// A run ends once it can take a permit: a test takes the one there is to hold it open.
        ends: Semaphore,
    }

    impl RunPort for Starts {
        fn run<'a>(
            &'a self,
            argv: &'a [String],
            timeout: Duration,
        ) -> BoxFuture<'a, Result<Output, RunError>> {
            let mut ran = self.ran.lock().unwrap();
            ran.push((argv.to_vec(), timeout, Instant::now()));
            let outcome = (self.then)();
            Box::pin(async move {
                let _end = self.ends.acquire().await;
                outcome
            })
        }
    }

    fn exited(code: Option<i32>, stderr: &str) -> Output {
        Output {
            code,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }

    fn never_started() -> Box<Then> {
        Box::new(|| {
            Err(RunError {
                message: "no such command".to_owned(),
            })
        })
    }

    /// What the channel told the daemon, with the connection an inbound message came on left out.
    #[derive(Debug, PartialEq)]
    enum Told {
        Inbound(Inbound),
        Version(Option<String>),
        Connected(Vec<Keyed>),
        Reloaded(Vec<Keyed>),
        Disconnected(Vec<Keyed>),
        Unserved(Vec<Keyed>),
    }

    struct Rig {
        channel: Channel,
        events: mpsc::Receiver<Event>,
        starts: Arc<Starts>,
        /// How often the channel said that what it installs changed.
        changes: Arc<AtomicUsize>,
        stop: CancellationToken,
        tasks: TaskTracker,
    }

    impl Rig {
        async fn next(&mut self) -> Event {
            self.events.recv().await.unwrap()
        }

        async fn told(&mut self) -> Told {
            match self.next().await {
                Event::Inbound { message, .. } => Told::Inbound(message),
                Event::Version(version) => Told::Version(version),
                Event::Connected(facts) => Told::Connected(facts),
                Event::Reloaded(facts) => Told::Reloaded(facts),
                Event::Disconnected(facts) => Told::Disconnected(facts),
                Event::Unserved(facts) => Told::Unserved(facts),
            }
        }

        fn ran(&self) -> Vec<(Vec<String>, Duration)> {
            let ran = self.starts.ran.lock().unwrap();
            ran.iter().map(|(argv, t, _)| (argv.clone(), *t)).collect()
        }
    }

    fn socket(dir: &TempDir) -> std::path::PathBuf {
        dir.path().join("server.sock")
    }

    /// A channel to the server at `dir`'s socket, which waits a second before connecting again.
    fn rig(dir: &TempDir, bound: Vec<Bound>, then: Box<Then>) -> Rig {
        rig_with(dir, bound, then, 64)
    }

    /// The same, with room in the daemon's queue for `capacity` events.
    fn rig_with(dir: &TempDir, bound: Vec<Bound>, then: Box<Then>, capacity: usize) -> Rig {
        rig_over(dir, Box::new(move || bound.clone()), then, capacity)
    }

    /// The same, the agents bound read from `bound` each time.
    fn rig_over(
        dir: &TempDir,
        bound: Box<dyn Fn() -> Vec<Bound> + Send + Sync>,
        then: Box<Then>,
        capacity: usize,
    ) -> Rig {
        rig_installing(dir, bound, then, capacity, None)
    }

    /// The same, the command that starts the server making `install` first.
    fn rig_installing(
        dir: &TempDir,
        bound: Box<dyn Fn() -> Vec<Bound> + Send + Sync>,
        then: Box<Then>,
        capacity: usize,
        install: Option<Install>,
    ) -> Rig {
        let session = Fake {
            socket: Some(socket(dir).display().to_string()),
            through: None,
            install,
        };
        rig_on(session, bound, then, capacity, None)
    }

    /// Where a launcher's server was last reached, as the daemon keeps it.
    #[derive(Clone, Default)]
    struct Memory(Arc<std::sync::Mutex<Option<String>>>);

    impl Memory {
        fn of(address: &Path) -> Self {
            let address = address.display().to_string();
            Self(Arc::new(std::sync::Mutex::new(Some(address))))
        }
    }

    impl Kept for Memory {
        fn read(&self) -> Option<String> {
            self.0.lock().unwrap().clone()
        }

        fn write(&self, address: &str) {
            *self.0.lock().unwrap() = Some(address.to_owned());
        }
    }

    /// A channel to the server a launcher's command starts, known only as `kept` has it.
    fn rig_launched(bound: Vec<Bound>, then: Box<Then>, kept: &Memory) -> Rig {
        let session = Fake {
            socket: None,
            through: LauncherName::parse("gateway"),
            install: None,
        };
        let kept = Box::new(kept.clone());
        rig_on(
            session,
            Box::new(move || bound.clone()),
            then,
            64,
            Some(kept),
        )
    }

    fn rig_on(
        session: Fake,
        bound: Box<dyn Fn() -> Vec<Bound> + Send + Sync>,
        then: Box<Then>,
        capacity: usize,
        kept: Option<Box<dyn Kept>>,
    ) -> Rig {
        let (sender, events) = mpsc::channel(capacity);
        let starts = Arc::new(Starts {
            ran: std::sync::Mutex::default(),
            then,
            ends: Semaphore::new(1),
        });
        let changes = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&changes);
        let stop = CancellationToken::new();
        let tasks = TaskTracker::new();
        let options = Options {
            session: Box::new(session),
            bound,
            run: Arc::clone(&starts) as Arc<dyn RunPort>,
            kept,
            events: sender,
            installing_changed: Box::new(move || {
                counted.fetch_add(1, Ordering::Relaxed);
            }),
            first_retry: FIRST_RETRY,
        };
        let channel = Channel::start(options, &tasks, stop.clone());
        Rig {
            channel,
            events,
            starts,
            changes,
            stop,
            tasks,
        }
    }

    /// Answers the next request, which must be `method`, with `outcome`; its params.
    async fn reply(server: &mut Server, method: &str, outcome: Value) -> Value {
        let request = heard(server).await;
        assert_eq!(request["method"], json!(method), "{request}");
        let mut answer = outcome;
        answer["id"] = request["id"].clone();
        say(server, answer).await;
        request["params"].clone()
    }

    async fn answer(server: &mut Server, method: &str, result: Value) -> Value {
        reply(server, method, json!({ "result": result })).await
    }

    async fn handshake(server: &mut Server, version: Option<&str>) {
        let named = version.map_or_else(|| json!({}), |v| json!({ "version": v }));
        answer(server, "initialize", named).await;
    }

    /// Whether the client ended the connection.
    async fn ends(server: &mut Server) -> bool {
        loop {
            match server.next().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => return true,
                Some(Ok(Message::Text(_))) => return false,
                Some(Ok(_)) => {}
            }
        }
    }

    fn draining() -> Value {
        json!({ "error": { "code": -32600, "message": "Server is draining",
            "data": { "reason": "serverShuttingDown" } } })
    }

    fn listen(dir: &TempDir) -> UnixListener {
        UnixListener::bind(socket(dir)).unwrap()
    }

    #[test]
    fn waits_twice_as_long_after_each_failure_up_to_a_minute_and_starts_again_after_a_held_connection()
     {
        let first = Duration::from_secs(1);
        let mut wait = first;
        let mut waits = vec![wait];
        for _ in 0..8 {
            wait = next_delay(wait, None, first);
            waits.push(wait);
        }
        let secs: Vec<u64> = waits.iter().map(Duration::as_secs).collect();
        assert_eq!(secs, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        let four = Duration::from_secs(4);
        let dropped_at_once = next_delay(four, Some(Duration::from_millis(200)), first);
        let held = next_delay(four, Some(STABLE), first);
        let just_short = next_delay(four, Some(Duration::from_millis(29_999)), first);
        assert_eq!(
            [dropped_at_once, held, just_short],
            [Duration::from_secs(8), first, Duration::from_secs(8)]
        );
    }

    #[test]
    fn starts_the_server_where_nothing_listens_then_connects_to_it() {
        let dir = TempDir::new("channel-start");
        paused().block_on(within(LIMIT, async {
            let (sender, mut started) = mpsc::unbounded_channel();
            let path = socket(&dir);
            let then: Box<Then> = Box::new(move || {
                let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
                listener.set_nonblocking(true).unwrap();
                sender.send(listener).unwrap();
                Ok(exited(Some(0), ""))
            });
            let mut rig = rig(&dir, vec![], then);
            let server = async {
                let listener = UnixListener::from_std(started.recv().await.unwrap()).unwrap();
                let mut server = accepted(&listener).await;
                handshake(&mut server, Some("1.0")).await;
                answer(&mut server, "work", json!("ok")).await;
                server
            };
            let (done, _server) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(done, Ok(json!("ok")));
            let start = START.map(str::to_owned).to_vec();
            assert_eq!(rig.ran(), [(start, START_TIMEOUT)]);
            assert_eq!(rig.told().await, Told::Version(Some("1.0".to_owned())));
            assert_eq!(rig.told().await, Told::Connected(vec![]));
        }));
    }

    /// A start that brings a server up at `dir`'s socket and prints where it is, and each listener
    /// it made.
    fn starting(dir: &TempDir) -> (Box<Then>, mpsc::UnboundedReceiver<UnixListener>) {
        let (sender, started) = mpsc::unbounded_channel();
        let path = socket(dir);
        let then: Box<Then> = Box::new(move || {
            sender.send(UnixListener::bind(&path).unwrap()).unwrap();
            Ok(Output {
                stdout: path.display().to_string(),
                ..exited(Some(0), "")
            })
        });
        (then, started)
    }

    fn not_running() -> ChannelError {
        ChannelError {
            kind: ChannelErrorKind::Failed,
            message: NOT_RUNNING.to_owned(),
        }
    }

    #[test]
    fn starts_a_launchers_server_for_a_launch_and_never_for_a_request_or_by_itself() {
        let dir = TempDir::new("channel-launch");
        paused().block_on(within(LIMIT * 2, async {
            let (then, mut started) = starting(&dir);
            let kept = Memory::default();
            let rig = rig_launched(vec![bound("one")], then, &kept);
            let asked = rig.channel.request("work", json!({})).await;
            tokio::time::sleep(LIMIT).await;
            assert_eq!((asked, rig.ran()), (Err(not_running()), vec![]));
            let server = async {
                let listener = started.recv().await.unwrap();
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "resume", json!({})).await;
                server
            };
            let (launched, _server) = tokio::join!(rig.channel.connect_to_launch(), server);
            assert_eq!(
                (launched, rig.ran().len(), kept.read()),
                (Ok(()), 1, Some(socket(&dir).display().to_string()))
            );
        }));
    }

    #[test]
    fn joins_a_launchers_server_where_it_was_last_reached_and_runs_nothing() {
        let dir = TempDir::new("channel-kept");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig_launched(
                vec![bound("one")],
                never_started(),
                &Memory::of(&socket(&dir)),
            );
            let mut server = accepted(&listener).await;
            handshake(&mut server, Some("1.0")).await;
            assert_eq!(
                (rig.told().await, rig.ran()),
                (Told::Version(Some("1.0".to_owned())), vec![])
            );
        }));
    }

    #[test]
    fn starts_a_launchers_server_that_went_away_once_then_says_it_is_gone() {
        let dir = TempDir::new("channel-lost");
        paused().block_on(within(LIMIT * 2, async {
            let listener = listen(&dir);
            let mut rig = rig_launched(
                vec![bound("one")],
                never_started(),
                &Memory::of(&socket(&dir)),
            );
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            answer(&mut server, "resume", json!({})).await;
            rig.told().await;
            rig.told().await;
            drop(listener);
            std::fs::remove_file(socket(&dir)).unwrap();
            drop(server);
            tokio::time::sleep(LIMIT).await;
            let asked = rig.channel.request("work", json!({})).await;
            assert_eq!((rig.ran().len(), asked), (1, Err(not_running())));
            let gone = [
                Told::Disconnected(vec![ended()]),
                Told::Unserved(vec![idle("one")]),
            ];
            assert_eq!(told_until_quiet(&mut rig).await, gone, "told once");
        }));
    }

    /// Which `config.toml` names, but whose address the daemon has nowhere to keep.
    #[test]
    fn starts_no_launchers_server_by_itself_where_its_address_cant_be_kept() {
        paused().block_on(within(LIMIT * 2, async {
            let session = Fake {
                socket: None,
                through: LauncherName::parse("gateway"),
                install: None,
            };
            let one = Box::new(|| vec![bound("one")]);
            let rig = rig_on(session, one, never_started(), 64, None);
            tokio::time::sleep(LIMIT).await;
            let asked = rig.channel.request("work", json!({})).await;
            assert_eq!((asked, rig.ran()), (Err(not_running()), vec![]));
        }));
    }

    #[test]
    fn starts_a_launchers_server_that_keeps_going_away_once_by_itself() {
        let dir = TempDir::new("channel-flapping");
        paused().block_on(within(LIMIT * 10, async {
            let (then, mut started) = starting(&dir);
            let rig = rig_launched(vec![bound("one")], then, &Memory::default());
            let going_away = async {
                loop {
                    let listener = started.recv().await.unwrap();
                    let mut server = accepted(&listener).await;
                    handshake(&mut server, None).await;
                    answer(&mut server, "resume", json!({})).await;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    std::fs::remove_file(socket(&dir)).unwrap();
                }
            };
            let launch = async {
                let launched = rig.channel.connect_to_launch().await;
                tokio::time::sleep(LIMIT * 5).await;
                (launched, rig.ran().len())
            };
            let ran = tokio::select! {
                ran = launch => ran,
                () = going_away => return,
            };
            assert_eq!(ran, (Ok(()), 2), "for the launch, then once by itself");
        }));
    }

    #[test]
    fn a_launch_whose_server_goes_away_before_it_took_up_its_agents_is_told_so() {
        let dir = TempDir::new("channel-short-lived");
        paused().block_on(within(LIMIT * 10, async {
            let (then, mut started) = starting(&dir);
            let rig = rig_launched(vec![bound("one")], then, &Memory::default());
            let going_away = async {
                loop {
                    let listener = started.recv().await.unwrap();
                    let mut server = accepted(&listener).await;
                    handshake(&mut server, None).await;
                    std::fs::remove_file(socket(&dir)).unwrap();
                }
            };
            let launch = async {
                let launched = tokio::time::timeout(LIMIT, rig.channel.connect_to_launch()).await;
                tokio::time::sleep(LIMIT).await;
                (launched.ok(), rig.ran().len())
            };
            let ran = tokio::select! {
                ran = launch => ran,
                () = going_away => return,
            };
            let why = ChannelError {
                kind: ChannelErrorKind::Failed,
                message: WENT_AWAY.to_owned(),
            };
            assert_eq!(
                ran,
                (Some(Err(why)), 2),
                "for the launch, then once by itself"
            );
        }));
    }

    /// A launcher's server that was up is gone, as `rig`'s kept address said where it was.
    async fn lost(dir: &TempDir, then: Box<Then>) -> Rig {
        let listener = listen(dir);
        let mut rig = rig_launched(vec![bound("one")], then, &Memory::of(&socket(dir)));
        let mut server = accepted(&listener).await;
        handshake(&mut server, None).await;
        answer(&mut server, "resume", json!({})).await;
        assert_eq!(rig.told().await, Told::Version(None));
        assert_eq!(rig.told().await, Told::Connected(vec![resumed("one")]));
        std::fs::remove_file(socket(dir)).unwrap();
        rig
    }

    #[test]
    fn a_launch_right_after_the_server_went_away_makes_its_one_start() {
        let dir = TempDir::new("channel-lost-launch");
        paused().block_on(within(LIMIT * 2, async {
            let mut rig = lost(&dir, never_started()).await;
            assert_eq!(rig.told().await, Told::Disconnected(vec![ended()]));
            let launched = rig.channel.connect_to_launch().await;
            tokio::time::sleep(LIMIT).await;
            assert_eq!((launched.is_err(), rig.ran().len()), (true, 1));
        }));
    }

    #[test]
    fn a_start_by_itself_reached_only_later_is_still_its_one_start() {
        let dir = TempDir::new("channel-slow");
        paused().block_on(within(LIMIT * 3, async {
            let said: Box<Then> = Box::new(|| Ok(exited(Some(0), "")));
            let rig = lost(&dir, said).await;
            while rig.ran().is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let listener = listen(&dir);
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            answer(&mut server, "resume", json!({})).await;
            drop(listener);
            std::fs::remove_file(socket(&dir)).unwrap();
            drop(server);
            tokio::time::sleep(LIMIT).await;
            assert_eq!(rig.ran().len(), 1);
        }));
    }

    #[test]
    fn a_launch_that_comes_while_anothers_start_fails_is_told_so_and_runs_none_again() {
        paused().block_on(within(LIMIT, async {
            let said: Box<Then> = Box::new(|| Ok(exited(Some(3), "")));
            let rig = rig_launched(vec![], said, &Memory::default());
            assert_eq!(rig.starts.ends.forget_permits(1), 1);
            let meanwhile = async {
                while rig.ran().is_empty() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                let second = rig.channel.connect_to_launch();
                let ends = async {
                    tokio::task::yield_now().await;
                    rig.starts.ends.add_permits(1);
                };
                tokio::join!(second, ends).0
            };
            let (first, second) = tokio::join!(rig.channel.connect_to_launch(), meanwhile);
            assert_eq!((first.is_err(), rig.ran().len()), (true, 1));
            assert_eq!(first, second);
        }));
    }

    #[test]
    fn starts_no_launchers_server_that_went_away_from_no_agent() {
        let dir = TempDir::new("channel-unneeded");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig_launched(vec![], never_started(), &Memory::of(&socket(&dir)));
            let serve = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!("ok")).await;
                server
            };
            let (done, server) = tokio::join!(rig.channel.request("work", json!({})), serve);
            drop(listener);
            std::fs::remove_file(socket(&dir)).unwrap();
            drop(server);
            while rig.channel.up() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let asked = rig.channel.request("work", json!({})).await;
            assert_eq!(
                (done, asked, rig.ran()),
                (Ok(json!("ok")), Err(not_running()), vec![])
            );
        }));
    }

    #[test]
    fn a_launch_that_comes_while_a_try_that_cant_start_the_server_fails_has_the_next_start_it() {
        let dir = TempDir::new("channel-meanwhile");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig_launched(
                vec![bound("one")],
                never_started(),
                &Memory::of(&socket(&dir)),
            );
            let server = accepted(&listener).await;
            let leave = async {
                tokio::task::yield_now().await;
                drop(listener);
                std::fs::remove_file(socket(&dir)).unwrap();
                drop(server);
            };
            let (launched, ()) = tokio::join!(rig.channel.connect_to_launch(), leave);
            let why = launched.unwrap_err().message;
            assert!(why.contains("no such command"), "{why}");
            assert_eq!(rig.ran().len(), 1);
        }));
    }

    #[test]
    fn a_launch_fails_with_why_its_server_cant_be_reached_whatever_fails() {
        let dir = TempDir::new("channel-refused");
        paused().block_on(within(LIMIT, async {
            // One that is up and refuses the handshake: no start is tried, and none is waited for.
            let listener = listen(&dir);
            let up = rig_launched(vec![], never_started(), &Memory::of(&socket(&dir)));
            let refuse = async {
                let mut server = accepted(&listener).await;
                let refusal = json!({ "error": { "code": -32600, "message": "not you" } });
                reply(&mut server, "initialize", refusal).await;
            };
            let (refused, ()) = tokio::join!(up.channel.connect_to_launch(), refuse);
            // One whose start prints no address.
            let kept = Memory::default();
            let said: Box<Then> = Box::new(|| Ok(exited(Some(0), "")));
            let silent = rig_launched(vec![], said, &kept);
            let unread = silent.channel.connect_to_launch().await;
            let words = |failed: Result<(), ChannelError>| failed.unwrap_err().message;
            let (refused, unread) = (words(refused), words(unread));
            assert!(refused.contains("not you"), "{refused}");
            assert!(unread.contains("it printed no path"), "{unread}");
            assert_eq!(
                (up.ran().len(), silent.ran().len(), kept.read()),
                (0, 1, None)
            );
        }));
    }

    /// An agent reads why its launch of another failed, and what the user's command says when it
    /// fails can hold a secret.
    #[test]
    fn a_launchers_failed_start_names_the_launcher_and_neither_its_command_nor_what_it_said() {
        paused().block_on(within(LIMIT, async {
            let said: Box<Then> = Box::new(|| Ok(exited(Some(3), "token s3cret\n")));
            let rig = rig_launched(vec![], said, &Memory::default());
            let failed = rig.channel.connect_to_launch().await.unwrap_err();
            assert_eq!(
                failed.message,
                "the command of the launcher gateway didn't start the server: it exited 3 with \
                 12 bytes on stderr. Run the command of gateway in a terminal to see why"
            );
        }));
    }

    #[test]
    fn fails_a_request_with_why_the_server_couldnt_be_started() {
        let dir = TempDir::new("channel-unstarted");
        paused().block_on(within(LIMIT, async {
            let outcomes = std::sync::Mutex::new(VecDeque::from([
                Err(RunError {
                    message: "no such command".to_owned(),
                }),
                Ok(exited(Some(1), "  no home\n")),
                Ok(exited(Some(2), " ")),
                Ok(exited(None, "")),
            ]));
            let rig = rig(
                &dir,
                vec![],
                Box::new(move || outcomes.lock().unwrap().pop_front().unwrap()),
            );
            let mut why = Vec::new();
            for _ in 0..4 {
                let failed = rig.channel.request("work", json!({})).await.unwrap_err();
                assert_eq!(failed.kind, ChannelErrorKind::Failed);
                why.push(failed.message);
            }
            let said = "`serve --start` didn't start the server: ";
            assert_eq!(
                why,
                [
                    "no such command",
                    "no home",
                    "it exited 2",
                    "a signal ended it"
                ]
                .map(|why| format!("{said}{why}"))
            );
        }));
    }

    /// How long each of two failed starts was given, and what it said, where the command installs
    /// `current` in `dir` first: `installed` is handed that path between the two.
    async fn starts_installing(
        dir: &TempDir,
        installed: impl FnOnce(&Path),
    ) -> [(Duration, String); 2] {
        let done = dir.path().join("current");
        let install = Install {
            done: Some(done.display().to_string()),
            within: Duration::from_secs(600),
            phase: StartPhase::Installing,
            doing: "unpacking it".to_owned(),
        };
        let then = Box::new(|| Ok(exited(Some(1), "no room")));
        let rig = rig_installing(dir, Box::new(Vec::new), then, 64, Some(install));
        let first = rig.channel.request("work", json!({})).await.unwrap_err();
        installed(&done);
        let second = rig.channel.request("work", json!({})).await.unwrap_err();
        let ran = rig.ran();
        assert_eq!(ran.len(), 2, "{ran:?}");
        [(ran[0].1, first.message), (ran[1].1, second.message)]
    }

    #[test]
    fn gives_a_start_that_installs_first_the_installs_time_and_says_so_until_it_is_installed() {
        let dir = TempDir::new("channel-install");
        paused().block_on(within(LIMIT, async {
            let starts = starts_installing(&dir, |done| std::fs::create_dir(done).unwrap()).await;
            assert_eq!(
                starts,
                [
                    (
                        Duration::from_secs(600),
                        "`serve --start` didn't start the server while unpacking it: no room"
                            .to_owned()
                    ),
                    (
                        START_TIMEOUT,
                        "`serve --start` didn't start the server: no room".to_owned()
                    ),
                ]
            );
        }));
    }

    #[test]
    fn takes_a_broken_link_to_the_install_for_one_that_is_done() {
        let dir = TempDir::new("channel-install-broken");
        paused().block_on(within(LIMIT, async {
            let broken = |done: &Path| std::os::unix::fs::symlink("gone", done).unwrap();
            let [_, (given, _)] = starts_installing(&dir, broken).await;
            assert_eq!(given, START_TIMEOUT);
        }));
    }

    /// A channel whose start command, held open, installs `current` in `dir` first, and what its
    /// request came to, once the command runs.
    async fn installing(dir: &TempDir, then: Box<Then>) -> (Rig, JoinHandle<bool>) {
        let install = Install {
            done: Some(dir.path().join("current").display().to_string()),
            within: Duration::from_secs(600),
            phase: StartPhase::Installing,
            doing: "unpacking it".to_owned(),
        };
        let rig = rig_installing(dir, Box::new(Vec::new), then, 64, Some(install));
        let asked = asked_held(&rig).await;
        (rig, asked)
    }

    /// Asks for a connection, holding the command that starts the server open once it runs:
    /// whether the request was answered.
    async fn asked_held(rig: &Rig) -> JoinHandle<bool> {
        assert_eq!(rig.starts.ends.forget_permits(1), 1);
        let channel = rig.channel.clone();
        let request = async move { channel.request("work", json!({})).await.is_ok() };
        let asked = rig.tasks.spawn(request);
        while rig.ran().is_empty() {
            let failed = rig.channel.shared.link.borrow().failed.clone();
            assert!(!asked.is_finished(), "the command never ran: {failed:?}");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        asked
    }

    /// What is told of a start that unpacks its server first.
    fn unpacking() -> StartDetail {
        StartDetail {
            phase: StartPhase::Installing,
            doing: "unpacking it".to_owned(),
        }
    }

    /// What the channel says it installs, and how often it said that changed.
    fn told_installing(rig: &Rig) -> (Option<StartDetail>, usize) {
        (
            rig.channel.installing(),
            rig.changes.load(Ordering::Relaxed),
        )
    }

    #[test]
    fn says_what_a_start_installs_until_its_command_ends_however_it_ends() {
        let dir = TempDir::new("channel-installing");
        paused().block_on(within(LIMIT, async {
            for code in [0, 1] {
                let then = Box::new(move || Ok(exited(Some(code), "")));
                let (rig, asked) = installing(&dir, then).await;
                let during = told_installing(&rig);
                rig.starts.ends.add_permits(1);
                assert!(!asked.await.unwrap(), "no server listens");
                assert_eq!(
                    (during, told_installing(&rig)),
                    ((Some(unpacking()), 1), (None, 2)),
                    "exit {code}"
                );
            }
        }));
    }

    #[test]
    fn says_in_the_harness_s_words_why_a_start_failed_and_that_the_server_is_down_for_it() {
        let dir = TempDir::new("channel-refused");
        paused().block_on(within(LIMIT, async {
            let then = || Box::new(|| Ok(exited(Some(1), "known: no package")));
            let (rig, asked) = installing(&dir, then()).await;
            let during = ChannelPort::down(&rig.channel);
            rig.starts.ends.add_permits(1);
            assert!(!asked.await.unwrap(), "no server listens");
            let after = ChannelPort::down(&rig.channel);
            let down = |starting, why: &str| {
                Some(ServerDown {
                    starting,
                    why: why.to_owned(),
                })
            };
            assert_eq!(
                (during, after),
                (
                    down(true, "unpacking it"),
                    down(false, "it can't start: no package")
                )
            );
            // What a launcher's command printed is never told, whatever the harness makes of it.
            let launched = rig_launched(vec![], then(), &Memory::default());
            let failed = launched.channel.connect_to_launch().await.unwrap_err();
            assert!(!failed.message.contains("no package"), "{failed}");
        }));
    }

    #[test]
    fn says_it_is_down_no_longer_once_it_is_connected() {
        let dir = TempDir::new("channel-down-up");
        paused().block_on(within(LIMIT, async {
            let rig = rig(&dir, vec![], never_started());
            assert_eq!(ChannelPort::down(&rig.channel), None, "not tried yet");
            rig.channel.request("work", json!({})).await.unwrap_err();
            let before = ChannelPort::down(&rig.channel).map(|down| down.starting);
            let listener = UnixListener::bind(socket(&dir)).unwrap();
            let serve = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!({})).await;
                server
            };
            let params = json!({});
            let (worked, _server) = tokio::join!(rig.channel.request("work", params), serve);
            worked.unwrap();
            let after = ChannelPort::down(&rig.channel);
            assert_eq!((before, after), (Some(false), None));
        }));
    }

    #[test]
    fn says_it_installs_nothing_once_the_daemon_stops_mid_install() {
        let dir = TempDir::new("channel-install-stop");
        paused().block_on(within(LIMIT, async {
            let (rig, asked) = installing(&dir, never_started()).await;
            let during = told_installing(&rig);
            rig.stop.cancel();
            assert!(!asked.await.unwrap());
            assert_eq!(
                (during, told_installing(&rig)),
                ((Some(unpacking()), 1), (None, 2))
            );
        }));
    }

    #[test]
    fn says_it_installs_nothing_while_a_start_with_nothing_to_install_runs() {
        let dir = TempDir::new("channel-installing-none");
        paused().block_on(within(LIMIT, async {
            let rig = rig(&dir, vec![], never_started());
            let asked = asked_held(&rig).await;
            let during = told_installing(&rig);
            rig.starts.ends.add_permits(1);
            assert!(!asked.await.unwrap());
            assert_eq!((during, told_installing(&rig)), ((None, 0), (None, 0)));
        }));
    }

    #[test]
    fn connects_again_on_the_next_request_after_the_connection_ends() {
        let dir = TempDir::new("channel-again");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![], never_started());
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, Some("1.0")).await;
                answer(&mut server, "work", json!("one")).await;
                server
            };
            let (first, mut server) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(first, Ok(json!("one")));
            assert_eq!(rig.told().await, Told::Version(Some("1.0".to_owned())));
            assert_eq!(rig.told().await, Told::Connected(vec![]));
            // The session is lent with the connection that is up, to say what it says alone.
            let mut locked = rig.channel.locked().await;
            locked
                .parts()
                .1
                .unwrap()
                .notify("ping", json!(1))
                .await
                .unwrap();
            drop(locked);
            assert_eq!(
                heard(&mut server).await,
                json!({ "method": "ping", "params": 1 })
            );
            drop(server);
            assert_eq!(rig.told().await, Told::Disconnected(vec![ended()]));
            assert!(rig.channel.locked().await.parts().1.is_none());
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!("two")).await;
                server
            };
            let (second, _server) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(second, Ok(json!("two")));
            assert_eq!(rig.told().await, Told::Version(None));
            assert_eq!(rig.told().await, Told::Connected(vec![]));
        }));
    }

    #[test]
    fn picks_up_every_bound_session_again_by_itself_a_second_after_the_server_goes_away() {
        let dir = TempDir::new("channel-bound");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1"), bound("s2")], never_started());
            let mut server = accepted(&listener).await;
            handshake(&mut server, Some("1.0")).await;
            for id in ["s1", "s2"] {
                let params = answer(&mut server, "resume", json!({})).await;
                assert_eq!(params, json!({ "session": id }));
            }
            assert_eq!(rig.told().await, Told::Version(Some("1.0".to_owned())));
            let both = vec![resumed("s1"), resumed("s2")];
            assert_eq!(rig.told().await, Told::Connected(both.clone()));
            // A connection is up: there is nothing to make now, nor sooner after it ends.
            rig.channel.keep_connected();
            drop(server);
            let dropped = Instant::now();
            assert_eq!(rig.told().await, Told::Disconnected(vec![ended()]));
            let mut server = accepted(&listener).await;
            assert_eq!(dropped.elapsed(), FIRST_RETRY);
            handshake(&mut server, Some("1.1")).await;
            assert_eq!(rig.told().await, Told::Version(Some("1.1".to_owned())));
            // What comes while the bound sessions are picked up reaches the daemon at once, and
            // is answered on its own connection.
            let resume = heard(&mut server).await;
            let asked = json!({ "id": 9, "method": "approve", "params": { "session": "s1" } });
            say(&mut server, asked).await;
            let Event::Inbound { message, on } = rig.next().await else {
                panic!("the server's request isn't the next thing told");
            };
            assert_eq!(
                message,
                Inbound::Request {
                    id: RequestId::Number(9.into()),
                    method: "approve".to_owned(),
                    params: Some(json!({ "session": "s1" })),
                }
            );
            on.respond(RequestId::Number(9.into()), json!("yes"));
            assert_eq!(
                heard(&mut server).await,
                json!({ "id": 9, "result": "yes" })
            );
            say(&mut server, json!({ "id": resume["id"], "result": {} })).await;
            answer(&mut server, "resume", json!({})).await;
            assert_eq!(rig.told().await, Told::Connected(both));
        }));
    }

    #[test]
    fn tells_what_the_server_sent_before_the_pickup_ended_ahead_of_connected() {
        let dir = TempDir::new("channel-order");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            // Room for one event, which the version holds until it is read, so each event after
            // it waits its turn, in the order the channel told it.
            let mut rig = rig_with(&dir, vec![bound("s1")], never_started(), 1);
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            let resume = heard(&mut server).await;
            // A resumed session's requests, asked again before its resume is answered.
            for id in [9, 10] {
                let asked = json!({ "id": id, "method": "approve", "params": { "session": "s1" } });
                say(&mut server, asked).await;
            }
            say(&mut server, json!({ "id": resume["id"], "result": {} })).await;
            // Everything the channel can do before the daemon reads anything is done.
            tokio::time::sleep(Duration::from_millis(1)).await;
            let mut told = Vec::new();
            for _ in 0..4 {
                let next = tokio::time::timeout(PROMPTLY, rig.told()).await;
                told.push(next.expect("the channel told fewer than four events"));
            }
            let asked = |id: u64| {
                Told::Inbound(Inbound::Request {
                    id: RequestId::Number(id.into()),
                    method: "approve".to_owned(),
                    params: Some(json!({ "session": "s1" })),
                })
            };
            assert_eq!(
                told,
                [
                    Told::Version(None),
                    asked(9),
                    asked(10),
                    Told::Connected(vec![resumed("s1")]),
                ]
            );
        }));
    }

    #[test]
    fn tells_every_request_asked_again_ahead_of_connected_however_many() {
        const ASKED: u64 = 300;
        let dir = TempDir::new("channel-many");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            // Room for every event, so no tell waits: the task's coop budget, which a tell that
            // waits would renew, runs out partway through what is queued.
            let room = usize::try_from(ASKED).unwrap() + 2;
            let mut rig = rig_with(&dir, vec![bound("s1")], never_started(), room);
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            let resume = heard(&mut server).await;
            for id in 0..ASKED {
                let asked = json!({ "id": id, "method": "approve", "params": { "session": "s1" } });
                say(&mut server, asked).await;
            }
            say(&mut server, json!({ "id": resume["id"], "result": {} })).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            let mut told = Vec::new();
            for _ in 0..ASKED + 2 {
                let next = tokio::time::timeout(PROMPTLY, rig.told()).await;
                told.push(next.expect("the channel told fewer events than the server sent"));
            }
            let at = told
                .iter()
                .position(|event| matches!(event, Told::Connected(_)));
            assert_eq!(
                at,
                Some(told.len() - 1),
                "Connected told before the last request"
            );
        }));
    }

    /// A notification of the server's own, to tell one message from another.
    fn note(n: u64) -> Value {
        json!({ "method": "note", "params": n })
    }

    fn noted(n: u64) -> Told {
        Told::Inbound(Inbound::Notification {
            method: "note".to_owned(),
            params: Some(json!(n)),
        })
    }

    #[test]
    fn tells_what_the_server_sent_after_the_pickup_ended_behind_connected() {
        let dir = TempDir::new("channel-after");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            let resume = heard(&mut server).await;
            say(&mut server, note(1)).await;
            // The pickup's facts hold as of its reply: what the server says after it is newer.
            say(&mut server, json!({ "id": resume["id"], "result": {} })).await;
            say(&mut server, note(2)).await;
            say(&mut server, note(3)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            let mut told = Vec::new();
            for _ in 0..5 {
                let next = tokio::time::timeout(PROMPTLY, rig.told()).await;
                told.push(next.expect("the channel told fewer than five events"));
            }
            assert_eq!(
                told,
                [
                    Told::Version(None),
                    noted(1),
                    Told::Connected(vec![resumed("s1")]),
                    noted(2),
                    noted(3),
                ]
            );
        }));
    }

    #[test]
    fn tells_each_resumed_sessions_facts_where_its_own_reply_came() {
        let dir = TempDir::new("channel-between");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1"), bound("s2")], never_started());
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            let first = heard(&mut server).await;
            // Sent before the second resume is asked: newer than s1's facts, older than s2's.
            say(
                &mut server,
                json!({ "id": first["id"], "result": { "idle": true } }),
            )
            .await;
            say(&mut server, note(1)).await;
            answer(&mut server, "resume", json!({ "idle": true })).await;
            say(&mut server, note(2)).await;
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [
                    Told::Version(None),
                    Told::Reloaded(vec![idle("s1")]),
                    noted(1),
                    Told::Reloaded(vec![idle("s2")]),
                    Told::Connected(vec![resumed("s1"), resumed("s2")]),
                    noted(2),
                ]
            );
        }));
    }

    /// What the channel tells until it has told nothing for a while.
    async fn told_until_quiet(rig: &mut Rig) -> Vec<Told> {
        let mut told = Vec::new();
        while let Ok(next) = tokio::time::timeout(Duration::from_millis(100), rig.told()).await {
            told.push(next);
        }
        told
    }

    /// Asks a reload through `pickup`, as a reload clock does: one request, which the server
    /// answers with a note before its reply and one after.
    async fn reloaded_with_notes(pickup: &Pickup<'_>, server: &mut Server) {
        asked_through(pickup, server, "reload", Some(1), Some(2)).await;
    }

    /// Asks `method` through `pickup`, which the server answers with the note `before` ahead of
    /// its reply and the note `after` behind it, then lets the channel's task read them.
    async fn asked_through(
        pickup: &Pickup<'_>,
        server: &mut Server,
        method: &str,
        before: Option<u64>,
        after: Option<u64>,
    ) {
        let serve = async {
            let asked = heard(server).await;
            assert_eq!(asked["method"], method, "{asked}");
            if let Some(n) = before {
                say(server, note(n)).await;
            }
            say(server, json!({ "id": asked["id"], "result": {} })).await;
            if let Some(n) = after {
                say(server, note(n)).await;
            }
        };
        let (answer, ()) = tokio::join!(pickup.request(method, json!({})), serve);
        answer.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    /// Asks `method` on `on` as a request outside the session's lock does, answered at once.
    async fn asked_outside(on: &Rpc, server: &mut Server, method: &str) {
        let answer = async {
            let asked = heard(server).await;
            say(server, json!({ "id": asked["id"], "result": {} })).await;
        };
        let (asked, ()) = tokio::join!(on.request(method, json!({})), answer);
        asked.unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
    }

    /// A connection up on `listener`, with `s1` picked up on it and told so.
    async fn picked_up(rig: &mut Rig, listener: &UnixListener) -> Server {
        let mut server = accepted(listener).await;
        handshake(&mut server, None).await;
        answer(&mut server, "resume", json!({})).await;
        assert_eq!(rig.told().await, Told::Version(None));
        assert_eq!(rig.told().await, Told::Connected(vec![resumed("s1")]));
        server
    }

    #[test]
    fn tells_what_a_session_picked_up_again_holds_where_its_reply_came() {
        let dir = TempDir::new("channel-reload");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let (_, reloading) = locked.pickup().unwrap();
            reloaded_with_notes(&reloading, &mut server).await;
            reloading.ended(Some(vec![resumed("s1")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), Told::Reloaded(vec![resumed("s1")]), noted(2)]
            );
        }));
    }

    #[test]
    fn keeps_what_waits_on_a_session_picked_up_again_behind_it_whatever_else_is_asked() {
        let dir = TempDir::new("channel-reload-asked");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let on = locked.on.clone().unwrap();
            let (_, reloading) = locked.pickup().unwrap();
            reloaded_with_notes(&reloading, &mut server).await;
            // Another request on the connection, as a launch makes outside the lock.
            asked_outside(&on, &mut server, "thread/start").await;
            reloading.ended(Some(vec![resumed("s1")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), Told::Reloaded(vec![resumed("s1")]), noted(2)]
            );
        }));
    }

    #[test]
    fn keeps_what_came_after_a_sessions_reply_behind_it_while_an_outside_request_waits() {
        let dir = TempDir::new("channel-reload-waits");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let on = locked.on.clone().unwrap();
            let (_, reloading) = locked.pickup().unwrap();
            // As a launch asks outside the lock, still waiting when the server speaks after the
            // reload's reply.
            let outside = on.clone();
            let starting = rig
                .tasks
                .spawn(async move { outside.request("thread/start", json!({})).await });
            let start = heard(&mut server).await;
            assert_eq!(start["method"], "thread/start", "{start}");
            reloaded_with_notes(&reloading, &mut server).await;
            say(&mut server, json!({ "id": start["id"], "result": {} })).await;
            starting.await.unwrap().unwrap();
            reloading.ended(Some(vec![resumed("s1")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), Told::Reloaded(vec![resumed("s1")]), noted(2)]
            );
        }));
    }

    #[test]
    fn tells_what_came_after_an_outside_reply_ahead_of_a_session_whose_reply_came_later() {
        let dir = TempDir::new("channel-reload-ahead");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let on = locked.on.clone().unwrap();
            let (_, reloading) = locked.pickup().unwrap();
            let outside = on.clone();
            let starting = rig
                .tasks
                .spawn(async move { outside.request("thread/start", json!({})).await });
            let start = heard(&mut server).await;
            assert_eq!(start["method"], "thread/start", "{start}");
            let serve = async {
                let reload = heard(&mut server).await;
                assert_eq!(reload["method"], "reload", "{reload}");
                say(&mut server, json!({ "id": start["id"], "result": {} })).await;
                say(&mut server, note(1)).await;
                say(&mut server, json!({ "id": reload["id"], "result": {} })).await;
            };
            let (answer, ()) = tokio::join!(reloading.request("reload", json!({})), serve);
            answer.unwrap();
            starting.await.unwrap().unwrap();
            reloading.ended(Some(vec![resumed("s1")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), Told::Reloaded(vec![resumed("s1")])]
            );
        }));
    }

    #[test]
    fn keeps_what_came_after_a_later_pickups_reply_behind_it_though_read_with_an_earlier_end() {
        let dir = TempDir::new("channel-reload-later");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig_with(&dir, vec![bound("s1")], never_started(), 1);
            let mut server = picked_up(&mut rig, &listener).await;
            // The daemon's queue holds one, so the channel's task waits to tell the second while
            // both pickups below run: it reads the first's end with the second's note queued.
            say(&mut server, note(1)).await;
            say(&mut server, note(2)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            let mut locked = rig.channel.locked().await;
            let (_, first) = locked.pickup().unwrap();
            asked_through(&first, &mut server, "reload", None, None).await;
            first.ended(Some(vec![resumed("s1")]));
            drop(locked);
            let mut locked = rig.channel.locked().await;
            let (_, second) = locked.pickup().unwrap();
            asked_through(&second, &mut server, "reload", None, Some(3)).await;
            second.ended(Some(vec![resumed("s2")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [
                    noted(1),
                    noted(2),
                    Told::Reloaded(vec![resumed("s1")]),
                    Told::Reloaded(vec![resumed("s2")]),
                    noted(3),
                ]
            );
        }));
    }

    #[test]
    fn lets_what_came_after_a_reply_go_once_a_pickup_is_dropped_before_its_request_returns() {
        let dir = TempDir::new("channel-reload-cut");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let (_, reloading) = locked.pickup().unwrap();
            let mut asking = reloading.request("reload", json!({}));
            assert!(asking.as_mut().now_or_never().is_none());
            let asked = heard(&mut server).await;
            say(&mut server, json!({ "id": asked["id"], "result": {} })).await;
            say(&mut server, note(1)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            // Its reply read, the request is dropped before it returns, and the pickup with it.
            drop(asking);
            drop(reloading);
            drop(locked);
            assert_eq!(told_until_quiet(&mut rig).await, [noted(1)]);
        }));
    }

    #[test]
    fn stops_though_what_came_before_a_pickups_reply_couldnt_be_told() {
        let dir = TempDir::new("channel-reload-stop");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig_with(&dir, vec![bound("s1")], never_started(), 1);
            let mut server = picked_up(&mut rig, &listener).await;
            // The daemon's queue holds one, so the channel's task waits to tell the second while
            // the pickup below runs, and reads its end with what came around its reply queued.
            say(&mut server, note(1)).await;
            say(&mut server, note(2)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            let mut locked = rig.channel.locked().await;
            let (_, reloading) = locked.pickup().unwrap();
            asked_through(&reloading, &mut server, "reload", Some(3), Some(4)).await;
            reloading.ended(Some(vec![resumed("s1")]));
            drop(locked);
            // Stopped, it can tell nothing more, and tells the note before the reply first.
            rig.stop.cancel();
            rig.tasks.close();
            tokio::time::timeout(PROMPTLY, rig.tasks.wait())
                .await
                .expect("the channel's task outlives the stop");
        }));
    }

    #[test]
    fn keeps_what_came_after_a_later_pickups_reply_behind_it_though_read_with_an_end_that_asked_nothing()
     {
        let dir = TempDir::new("channel-reload-bare");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig_with(&dir, vec![bound("s1")], never_started(), 1);
            let mut server = picked_up(&mut rig, &listener).await;
            // The daemon's queue holds one, so the channel's task waits to tell the second while
            // both pickups below run: it reads the first's end with the second's note queued.
            say(&mut server, note(1)).await;
            say(&mut server, note(2)).await;
            tokio::time::sleep(Duration::from_millis(1)).await;
            // As a follow that found what it looked for without asking: facts, and no reply.
            let mut locked = rig.channel.locked().await;
            let (_, first) = locked.pickup().unwrap();
            first.ended(Some(vec![resumed("s1")]));
            drop(locked);
            let mut locked = rig.channel.locked().await;
            let (_, second) = locked.pickup().unwrap();
            asked_through(&second, &mut server, "reload", None, Some(3)).await;
            second.ended(Some(vec![resumed("s2")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [
                    noted(1),
                    noted(2),
                    Told::Reloaded(vec![resumed("s1")]),
                    Told::Reloaded(vec![resumed("s2")]),
                    noted(3),
                ]
            );
        }));
    }

    /// A follow's last reply and an outside request after it; that a follow's earlier pages let
    /// what waited go is its sibling's, `tells_what_waited_after_a_follows_page_once_it_asks_for_the_next`.
    #[test]
    fn keeps_what_waits_on_a_follow_behind_what_it_found_whatever_else_is_asked() {
        let dir = TempDir::new("channel-follow-asked");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let on = locked.on.clone().unwrap();
            let (_, pickup) = locked.pickup().unwrap();
            asked_through(&pickup, &mut server, "thread/list", None, None).await;
            asked_through(&pickup, &mut server, "thread/resume", None, Some(2)).await;
            // As a launch asks outside the lock, before the follow's binding is written.
            asked_outside(&on, &mut server, "thread/start").await;
            pickup.ended(Some(vec![resumed("s2")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [Told::Reloaded(vec![resumed("s2")]), noted(2)]
            );
        }));
    }

    #[test]
    fn tells_what_waited_after_a_follows_page_once_it_asks_for_the_next() {
        let dir = TempDir::new("channel-follow-pages");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let (_, pickup) = locked.pickup().unwrap();
            asked_through(&pickup, &mut server, "thread/list", None, Some(1)).await;
            asked_through(&pickup, &mut server, "thread/resume", None, Some(2)).await;
            pickup.ended(Some(vec![resumed("s2")]));
            drop(locked);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), Told::Reloaded(vec![resumed("s2")]), noted(2)]
            );
        }));
    }

    #[test]
    fn ends_a_pickup_at_the_replies_read_by_its_own_last_not_by_one_read_since() {
        let dir = TempDir::new("channel-pickup-last");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let locked = rig.channel.locked().await;
            let on = locked.on.clone().unwrap();
            let (reloads, mut told) = mpsc::unbounded_channel();
            let pickup = Pickup::new(&reloads, &on, Event::Reloaded);
            asked_through(&pickup, &mut server, "thread/resume", None, None).await;
            let own = on.counted();
            asked_outside(&on, &mut server, "thread/start").await;
            pickup.ended(None);
            let mut last = None;
            while let Ok(reload) = told.try_recv() {
                if let Reload::Ended { last: at, .. } = reload {
                    last = Some(at);
                }
            }
            assert_eq!(last, Some(Some(own)));
        }));
    }

    #[test]
    fn picks_up_on_a_new_connection_the_session_a_follow_moved_an_agent_to_meanwhile() {
        let dir = TempDir::new("channel-follow-bound");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let binding = Arc::new(std::sync::Mutex::new(vec![bound("s1")]));
            let read = Arc::clone(&binding);
            let bound_now = Box::new(move || read.lock().unwrap().clone());
            let rig = rig_over(&dir, bound_now, never_started(), 64);
            let mut server = accepted(&listener).await;
            // The handshake holds the session's lock: a follow waiting on it takes it next.
            let initialize = heard(&mut server).await;
            let follow = async {
                let _locked = rig.channel.locked().await;
                *binding.lock().unwrap() = vec![bound("s2")];
            };
            let shake = async {
                tokio::time::sleep(Duration::from_millis(1)).await;
                say(&mut server, json!({ "id": initialize["id"], "result": {} })).await;
            };
            // The follow is polled first, so it waits on the lock before the handshake ends.
            tokio::join!(follow, shake);
            let resume = heard(&mut server).await;
            assert_eq!(resume["params"]["session"], "s2", "{resume}");
        }));
    }

    #[test]
    fn tells_what_waited_on_a_session_picked_up_again_once_it_ends_with_nothing_to_tell() {
        let dir = TempDir::new("channel-reload-none");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = picked_up(&mut rig, &listener).await;
            let mut locked = rig.channel.locked().await;
            let (_, reloading) = locked.pickup().unwrap();
            reloaded_with_notes(&reloading, &mut server).await;
            drop(reloading);
            drop(locked);
            drop(server);
            assert_eq!(
                told_until_quiet(&mut rig).await,
                [noted(1), noted(2), Told::Disconnected(vec![ended()])]
            );
        }));
    }

    #[test]
    fn tells_nothing_of_a_connection_that_ended_while_it_picked_up_the_bound_sessions() {
        let dir = TempDir::new("channel-mid-resume");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![bound("s1")], never_started());
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            heard(&mut server).await;
            drop(server);
            assert_eq!(rig.told().await, Told::Version(None));
            assert_eq!(rig.told().await, Told::Disconnected(vec![ended()]));
            // And it is made again.
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            assert_eq!(rig.told().await, Told::Version(None));
        }));
    }

    #[test]
    fn a_request_waiting_on_its_reply_holds_up_nothing_the_server_says() {
        let dir = TempDir::new("channel-inbox");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![], never_started());
            let channel = rig.channel.clone();
            let slow = rig
                .tasks
                .spawn(async move { channel.request("slow", json!({})).await });
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            let asked = heard(&mut server).await;
            say(&mut server, json!({ "method": "note", "params": 1 })).await;
            assert_eq!(rig.told().await, Told::Version(None));
            assert_eq!(rig.told().await, Told::Connected(vec![]));
            let note = Inbound::Notification {
                method: "note".to_owned(),
                params: Some(json!(1)),
            };
            let told = tokio::time::timeout(PROMPTLY, rig.told())
                .await
                .expect("the server's note waits behind the request");
            assert_eq!(told, Told::Inbound(note));
            assert!(!slow.is_finished());
            say(&mut server, json!({ "id": asked["id"], "result": "late" })).await;
            assert_eq!(slow.await.unwrap(), Ok(json!("late")));
        }));
    }

    #[test]
    fn tries_again_while_an_agent_is_bound_waiting_twice_as_long_each_time() {
        let dir = TempDir::new("channel-backoff");
        paused().block_on(within(LIMIT, async {
            let began = Instant::now();
            let rig = rig(&dir, vec![bound("s1")], never_started());
            while rig.starts.ran.lock().unwrap().len() < 9 {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let ran = rig.starts.ran.lock().unwrap();
            let at: Vec<u64> = ran.iter().map(|(.., at)| (*at - began).as_secs()).collect();
            assert_eq!(at, [0, 1, 3, 7, 15, 31, 63, 123, 183]);
        }));
    }

    #[test]
    fn asks_again_for_a_connection_that_ended_before_the_request_saw_it() {
        paused().block_on(within(LIMIT, async {
            // No task drives this channel: the test plays it, so the end comes between the
            // connection being made and the request looking.
            let shared = Arc::new(Shared {
                session: Mutex::new(Box::new(Fake {
                    socket: None,
                    through: None,
                    install: None,
                })),
                bound: Box::new(Vec::new),
                link: watch::Sender::new(Link::default()),
                wanted: Notify::new(),
                reloads: mpsc::unbounded_channel().0,
                installing: std::sync::Mutex::default(),
                installing_changed: Box::new(|| {}),
                stop: CancellationToken::new(),
            });
            let channel = Channel {
                shared: Arc::clone(&shared),
            };
            let driver = async {
                shared.wanted.notified().await;
                shared.link.send_modify(|link| link.up = None);
                shared.wanted.notified().await;
                shared.stop.cancel();
                shared.link.send_modify(|_| {});
            };
            let (outcome, ()) = tokio::join!(channel.request("work", json!({})), driver);
            assert_eq!(outcome.unwrap_err().message, "the daemon is stopping");
        }));
    }

    #[test]
    fn counts_a_connection_held_only_from_when_its_sessions_were_picked_up() {
        let dir = TempDir::new("channel-held");
        paused().block_on(within(LIMIT, async {
            let began = Instant::now();
            let listener = listen(&dir);
            let _rig = rig(&dir, vec![bound("s1"), bound("s2")], never_started());
            let mut at = Vec::new();
            // The first takes 40 s to pick up its two sessions, then ends at once: it never held.
            for resuming in [20, 0, 0] {
                let mut server = accepted(&listener).await;
                at.push((Instant::now() - began).as_secs());
                handshake(&mut server, None).await;
                for _ in 0..2 {
                    tokio::time::sleep(Duration::from_secs(resuming)).await;
                    answer(&mut server, "resume", json!({})).await;
                }
            }
            assert_eq!(at, [0, 41, 43]);
        }));
    }

    #[test]
    fn waits_out_the_backoff_after_a_failure_a_request_was_told_of() {
        let dir = TempDir::new("channel-asked");
        paused().block_on(within(LIMIT, async {
            let began = Instant::now();
            let listener = listen(&dir);
            let rig = rig(&dir, vec![bound("s1")], never_started());
            let asking = async {
                tokio::time::sleep(Duration::from_secs(10)).await;
                rig.channel.request("work", json!({})).await
            };
            // Each server takes the connection and never answers its handshake.
            let accepting = async {
                let mut held = Vec::new();
                for _ in 0..2 {
                    held.push(accepted(&listener).await);
                }
                (Instant::now() - began).as_secs()
            };
            let (failed, second) = tokio::join!(asking, accepting);
            assert_eq!(
                failed.unwrap_err().message,
                "initialize: no reply in 30000 ms"
            );
            assert_eq!(second, 31);
        }));
    }

    #[test]
    fn connects_by_itself_only_while_an_agent_is_bound() {
        let dir = TempDir::new("channel-unbound");
        paused().block_on(within(LIMIT, async {
            let rig = rig(&dir, vec![], never_started());
            tokio::time::sleep(Duration::from_secs(600)).await;
            rig.channel.keep_connected();
            tokio::time::sleep(Duration::from_secs(600)).await;
            assert_eq!(rig.ran(), []);
        }));
    }

    #[test]
    fn tries_at_once_when_kept_connected_rather_than_wait_out_the_backoff() {
        let dir = TempDir::new("channel-keep");
        paused().block_on(within(LIMIT, async {
            let began = Instant::now();
            let rig = rig(&dir, vec![bound("s1")], never_started());
            tokio::time::sleep(Duration::from_millis(500)).await;
            rig.channel.keep_connected();
            tokio::time::sleep(Duration::from_millis(100)).await;
            let ran = rig.starts.ran.lock().unwrap();
            let at: Vec<u128> = ran
                .iter()
                .map(|(.., at)| (*at - began).as_millis())
                .collect();
            assert_eq!(at, [0, 500]);
        }));
    }

    #[test]
    fn sends_a_request_a_draining_server_refused_to_the_server_that_comes_next() {
        let dir = TempDir::new("channel-drain");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let servers = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                reply(&mut server, "work", draining()).await;
                // A draining server holds its connections a while before it exits.
                tokio::time::sleep(Duration::from_secs(1)).await;
                drop(server);
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!("done")).await;
                server
            };
            let (done, _server) = tokio::join!(rig.channel.request("work", json!({})), servers);
            assert_eq!(done, Ok(json!("done")));
        }));
    }

    #[test]
    fn tries_three_servers_while_each_drains_then_fails_with_the_last_as_no_refusal() {
        let dir = TempDir::new("channel-drained");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let servers = async {
                for _ in 0..3 {
                    let mut server = accepted(&listener).await;
                    handshake(&mut server, None).await;
                    reply(&mut server, "work", draining()).await;
                }
            };
            let (failed, ()) = tokio::join!(rig.channel.request("work", json!({})), servers);
            assert_eq!(
                failed,
                Err(ChannelError {
                    kind: ChannelErrorKind::Failed,
                    message: "work: Server is draining (-32600)".to_owned(),
                })
            );
        }));
    }

    #[test]
    fn a_request_the_server_refuses_is_refused_and_one_it_fails_inside_is_not() {
        let dir = TempDir::new("channel-refused");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                let refusal = json!({ "error": { "code": -32601, "message": "no such method" } });
                reply(&mut server, "work", refusal).await;
                let inside = json!({ "error": { "code": -32603, "message": "can't read" } });
                reply(&mut server, "read", inside).await;
                server
            };
            let asked = async {
                let work = rig.channel.request("work", json!({})).await;
                (work, rig.channel.request("read", json!({})).await)
            };
            let ((work, read), _server) = tokio::join!(asked, server);
            let kinds = [work.unwrap_err().kind, read.unwrap_err().kind];
            assert_eq!(kinds, [ChannelErrorKind::Refused, ChannelErrorKind::Failed]);
        }));
    }

    #[test]
    fn leaves_a_server_whose_handshake_fails_and_fails_the_request_with_why() {
        let dir = TempDir::new("channel-handshake");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let mut rig = rig(&dir, vec![], never_started());
            let server = async {
                let mut server = accepted(&listener).await;
                let wrong = json!({ "error": { "code": -32603, "message": "another home" } });
                reply(&mut server, "initialize", wrong).await;
                ends(&mut server).await
            };
            let (failed, ended) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(
                failed.unwrap_err().message,
                "initialize: another home (-32603)"
            );
            assert!(ended, "the connection is left");
            assert!(rig.events.try_recv().is_err(), "nothing is told of it");
        }));
    }

    #[test]
    fn ends_its_connection_and_fails_what_waits_once_stopped() {
        let dir = TempDir::new("channel-stop");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let channel = rig.channel.clone();
            let slow = rig
                .tasks
                .spawn(async move { channel.request("slow", json!({})).await });
            let mut server = accepted(&listener).await;
            handshake(&mut server, None).await;
            heard(&mut server).await;
            rig.stop.cancel();
            let ended = tokio::time::timeout(PROMPTLY, ends(&mut server))
                .await
                .expect("the connection outlives the stop");
            assert!(ended);
            let failed = slow.await.unwrap().unwrap_err();
            assert_eq!(failed.message, "slow: the connection ended");
            let refused = rig.channel.request("work", json!({})).await.unwrap_err();
            assert_eq!(refused.message, "the daemon is stopping");
            rig.tasks.close();
            rig.tasks.wait().await;
        }));
    }

    #[test]
    fn stops_though_the_daemon_never_takes_what_it_is_told() {
        let dir = TempDir::new("channel-full");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig_with(&dir, vec![], never_started(), 1);
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!("done")).await;
                for method in ["a", "b"] {
                    say(&mut server, json!({ "method": method, "params": {} })).await;
                }
                server
            };
            let (done, _server) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(done, Ok(json!("done")));
            // The version filled the queue: the rest wait on it.
            tokio::time::sleep(Duration::from_secs(1)).await;
            rig.stop.cancel();
            rig.tasks.close();
            rig.tasks.wait().await;
        }));
    }

    #[test]
    fn gives_up_waiting_for_a_draining_server_that_holds_its_connection() {
        let dir = TempDir::new("channel-held-drain");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let began = Instant::now();
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                for _ in 0..DRAINING_ATTEMPTS {
                    reply(&mut server, "work", draining()).await;
                }
                server
            };
            let (failed, _server) = tokio::join!(rig.channel.request("work", json!({})), server);
            assert_eq!(
                failed.unwrap_err().message,
                "work: Server is draining (-32600)"
            );
            assert_eq!(Instant::now() - began, rpc::REQUEST_TIMEOUT * 2);
        }));
    }

    #[test]
    fn ends_the_connection_once_nobody_reads_what_the_server_says() {
        let dir = TempDir::new("channel-unread");
        paused().block_on(within(LIMIT, async {
            let listener = listen(&dir);
            let rig = rig(&dir, vec![], never_started());
            let Rig {
                channel, events, ..
            } = rig;
            drop(events);
            let server = async {
                let mut server = accepted(&listener).await;
                handshake(&mut server, None).await;
                answer(&mut server, "work", json!("ok")).await;
                say(&mut server, json!({ "method": "note" })).await;
                ends(&mut server).await
            };
            let (done, ended) = tokio::join!(channel.request("work", json!({})), server);
            assert_eq!((done, ended), (Ok(json!("ok")), true));
        }));
    }
}
