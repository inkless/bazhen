//! `/v1/events` as a client reads it: every frame the daemon sent one open stream.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use bazhen_protocol::agents::StateSnapshot;
use bazhen_protocol::daemon::ErrorResponse;
use bazhen_protocol::events::EventFrame;
use tungstenite::client::IntoClientRequest as _;
use tungstenite::http::{HeaderName, HeaderValue};
use tungstenite::{HandshakeError, Message};

use super::http::{Conn, Via};
use super::{BOUND, Res};

/// How the daemon answers an upgrade: it opens, or refuses with a status and its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Open,
    Refused(u16, String),
}

/// Asks to upgrade `path` over `via`, saying `headers` beside a client's own, and hangs up: how
/// the daemon answered. Unlike `EventStream::open`, it reads a refusal's message, and opens any
/// route.
pub(crate) fn outcome(via: &Via, path: &str, headers: &[(&str, &str)]) -> Res<Outcome> {
    let mut request = format!("ws://localhost{path}").into_client_request()?;
    let sent = request.headers_mut();
    sent.insert("host", HeaderValue::from_str(&via.host())?);
    for (name, value) in headers {
        sent.insert(
            HeaderName::from_bytes(name.as_bytes())?,
            HeaderValue::from_str(value)?,
        );
    }
    match tungstenite::client(request, via.connect()?) {
        Ok(_) => Ok(Outcome::Open),
        Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
            let status = response.status().as_u16();
            let body = response.body().as_deref().unwrap_or_default();
            // As the daemon answers an upgrade of a path that isn't there.
            if body.is_empty() {
                return Ok(Outcome::Refused(status, String::new()));
            }
            let said: ErrorResponse = serde_json::from_slice(body).map_err(|e| {
                format!(
                    "{path} was refused {status}: {e}: {}",
                    String::from_utf8_lossy(body)
                )
            })?;
            Ok(Outcome::Refused(status, said.message))
        }
        Err(e) => Err(format!("upgrading {path}: {e}").into()),
    }
}

/// Where a stream resumes: after `after` in store `epoch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) epoch: String,
    pub(crate) after: u64,
}

impl Cursor {
    pub(crate) fn at(epoch: &str, after: u64) -> Self {
        Self {
            epoch: epoch.to_owned(),
            after,
        }
    }

    /// The cursor a snapshot gives, which resumes after the last event in it.
    pub(crate) fn of(state: &StateSnapshot) -> Self {
        Self::at(&state.epoch, state.event_id)
    }
}

/// What an upgrade says beside its cursor, where it differs from a client's own.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Upgrade<'a> {
    pub(crate) path: Option<&'a str>,
    pub(crate) origin: Option<&'a str>,
    pub(crate) host: Option<&'a str>,
    pub(crate) pass: Option<&'a str>,
    pub(crate) headers: &'a [(&'a str, &'a str)],
}

/// An upgrade the daemon refused, by the status it answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused(pub(crate) u16);

/// Every frame one stream has had, as the daemon sent them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    after: u64,
    pub(crate) frames: Vec<EventFrame>,
    /// Whether the stream has closed.
    pub(crate) ended: bool,
    /// A frame that wasn't an `EventFrame`, which fails whatever reads this.
    unread: Option<String>,
}

impl Seen {
    /// The ids of the events, in the order they came.
    pub(crate) fn ids(&self) -> Vec<u64> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                EventFrame::Event { event } => Some(event.id),
                EventFrame::Reset { .. } => None,
            })
            .collect()
    }

    /// The newest event's id, or the cursor the stream resumed after before any came.
    pub(crate) fn last(&self) -> u64 {
        self.ids().last().copied().unwrap_or(self.after)
    }

    /// The payloads of the events of type `kind`, in the order they came.
    pub(crate) fn payloads(&self, kind: &str) -> Vec<serde_json::Value> {
        self.frames
            .iter()
            .filter_map(|f| match f {
                EventFrame::Event { event } if event.kind == kind => Some(event.payload.clone()),
                _ => None,
            })
            .collect()
    }
}

type Shared = Arc<(Mutex<Seen>, Condvar)>;

fn lock(seen: &Mutex<Seen>) -> MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One open stream, read on a thread of its own until it closes or this drops.
#[derive(Debug)]
pub(crate) struct EventStream {
    seen: Shared,
    conn: Conn,
    reader: Option<JoinHandle<()>>,
}

impl EventStream {
    /// Opens `/v1/events` (or `upgrade.path`) over `via` at `cursor`: the stream, or the status
    /// the daemon refused it with.
    pub(crate) fn open(
        via: &Via,
        cursor: &Cursor,
        upgrade: Upgrade<'_>,
    ) -> Res<Result<Self, Refused>> {
        let path = upgrade.path.unwrap_or("/v1/events");
        let mut request = format!(
            "ws://localhost{path}?epoch={}&after={}",
            cursor.epoch, cursor.after
        )
        .into_client_request()?;
        let headers = request.headers_mut();
        let host = upgrade.host.map_or_else(|| via.host(), str::to_owned);
        headers.insert("host", HeaderValue::from_str(&host)?);
        for (name, value) in [("origin", upgrade.origin), ("authorization", upgrade.pass)] {
            if let Some(value) = value {
                headers.insert(name, HeaderValue::from_str(value)?);
            }
        }
        for (name, value) in upgrade.headers {
            headers.insert(
                HeaderName::from_bytes(name.as_bytes())?,
                HeaderValue::from_str(value)?,
            );
        }
        let conn = via.connect()?;
        let kept = conn.try_clone()?;
        let mut socket = match tungstenite::client(request, conn) {
            Ok((socket, _)) => socket,
            Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
                return Ok(Err(Refused(response.status().as_u16())));
            }
            Err(e) => return Err(format!("upgrading {path}: {e}").into()),
        };
        socket.get_ref().unbounded_reads()?;
        let seen: Shared = Arc::new((
            Mutex::new(Seen {
                after: cursor.after,
                ..Seen::default()
            }),
            Condvar::new(),
        ));
        let shared = Arc::clone(&seen);
        let reader = thread::spawn(move || {
            let (seen, changed) = &*shared;
            loop {
                let frame = match socket.read() {
                    Ok(Message::Text(text)) => serde_json::from_str::<EventFrame>(&text)
                        .map_err(|e| format!("{e}: {text}")),
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => continue,
                };
                let mut seen = lock(seen);
                match frame {
                    Ok(frame) => seen.frames.push(frame),
                    Err(unread) => seen.unread = Some(unread),
                }
                changed.notify_all();
            }
            lock(seen).ended = true;
            changed.notify_all();
        });
        Ok(Ok(Self {
            seen,
            conn: kept,
            reader: Some(reader),
        }))
    }

    /// Everything the stream has had so far.
    pub(crate) fn seen(&self) -> Res<Seen> {
        let seen = lock(&self.seen.0).clone();
        match &seen.unread {
            Some(unread) => Err(format!("a frame that isn't an event frame: {unread}").into()),
            None => Ok(seen),
        }
    }

    /// Waits until what the stream has had satisfies `done`, failing with `what` and all it had
    /// if that takes past the bound.
    pub(crate) fn wait_for(&self, what: &str, done: impl Fn(&Seen) -> bool) -> Res<Seen> {
        let deadline = Instant::now() + BOUND;
        let (seen, changed) = &*self.seen;
        let mut guard = lock(seen);
        loop {
            if let Some(unread) = &guard.unread {
                return Err(format!("a frame that isn't an event frame: {unread}").into());
            }
            if done(&guard) {
                return Ok(guard.clone());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("waited {BOUND:?} for {what}, and had {:?}", *guard).into());
            }
            guard = changed
                .wait_timeout(guard, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Waits until the daemon has closed the stream.
    pub(crate) fn ended(&self) -> Res<Seen> {
        self.wait_for("the stream to end", |seen| seen.ended)
    }
}

impl Drop for EventStream {
    fn drop(&mut self) {
        self.conn.shutdown();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
