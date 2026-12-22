//! The hub's runtime: a terminal's stream from the holder the store records it on.

use std::sync::Arc;

use bazhen_holder_proto::body::Size;
use bazhen_protocol::ids::TerminalId;
use bazhen_runtime_holder::{
    self as holder, ConnectError, ControlError, HolderLocator, HolderRef, HolderRuntime,
    HolderStream, RequestError, RuntimeError, StreamError, StreamEvents,
};

use super::hub::{
    Applied, JoinError, Opened, Runtime, StreamEnd, StreamEvent, TerminalEvents, TerminalStream,
};
use super::screen::Snapshot;
use super::seam::Position;
use crate::shells::RUNTIME;
use crate::writer::Writer;

/// Streams from each terminal's holder.
#[derive(Debug, Clone)]
pub(crate) struct HolderStreams {
    store: Writer,
    runtime: Arc<HolderRuntime>,
}

impl HolderStreams {
    pub(crate) fn new(store: Writer, runtime: Arc<HolderRuntime>) -> Self {
        Self { store, runtime }
    }
}

/// Why a terminal's stream didn't open.
#[derive(Debug, thiserror::Error)]
pub(crate) enum OpenError {
    #[error("no running terminal {0}")]
    NotRunning(TerminalId),
    /// It runs on a runtime this daemon doesn't run.
    #[error("terminal {0}: no {1} runtime here")]
    UnknownRuntime(TerminalId, String),
    #[error("terminal {0}: its holder's locator can't be read: {1}")]
    Locator(TerminalId, String),
    #[error("bazhen can't read the terminal: {0}")]
    Store(String),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
}

impl From<OpenError> for JoinError {
    fn from(err: OpenError) -> Self {
        let said = err.to_string();
        match err {
            OpenError::Runtime(err) if passes(&err) => Self::Unreachable(said),
            _ => Self::Open(said),
        }
    }
}

/// Whether the holder that failed an attach may answer the next one: it is late, or its
/// connection was lost.
fn passes(err: &RuntimeError) -> bool {
    match err {
        RuntimeError::Unreachable { .. } | RuntimeError::Unconfirmed { .. } => true,
        RuntimeError::Stream { source, .. } => stream_passes(source),
        _ => false,
    }
}

/// Whether a stream that failed for `err` may do what it was asked the next time.
fn stream_passes(err: &StreamError) -> bool {
    match err {
        StreamError::Closed => true,
        StreamError::Reader(err) => request_passes(err),
        StreamError::Control(err) => match err {
            // The writer's slot is another connection's until that one closes, and a stream whose
            // users have all left is opened afresh.
            ControlError::WriterTaken | ControlError::Ended => true,
            ControlError::Request(err) => request_passes(err),
            ControlError::Connect(err) => match &**err {
                ConnectError::Connect { .. } | ConnectError::Timeout { .. } => true,
                ConnectError::Hello { source, .. } => request_passes(source),
            },
            ControlError::AnotherHolder
            | ControlError::StoppedTakingInput
            | ControlError::OverUnsent { .. }
            | ControlError::Refused(_)
            | ControlError::Input(_)
            | ControlError::Retired => false,
        },
        StreamError::Unconfirmed { .. } | StreamError::Unsnapshotted => false,
    }
}

/// Whether the holder may answer the request the next time: it was late or its connection was
/// lost, and it didn't refuse.
fn request_passes(err: &RequestError) -> bool {
    matches!(
        err,
        RequestError::Disconnected(_) | RequestError::Unanswered { .. }
    )
}

/// The runtime and locator of the incarnation `terminal` runs in, as the store records it, or
/// `None` for one that isn't running in any.
///
/// # Errors
///
/// When the store can't be read.
pub(crate) async fn recorded(
    store: &Writer,
    terminal: &TerminalId,
) -> Result<Option<(String, String)>, String> {
    let id = terminal.clone();
    let row = store
        .run(move |store| store.reads().runtime_row(id.as_str()))
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())?;
    Ok(row.and_then(|row| Some((row.runtime, row.locator?))))
}

impl Runtime for HolderStreams {
    type Stream = HolderStream;
    type Events = StreamEvents;
    type Error = OpenError;

    async fn attach(
        &self,
        terminal: &TerminalId,
    ) -> Result<Opened<HolderStream, StreamEvents>, OpenError> {
        let (runtime, locator) = recorded(&self.store, terminal)
            .await
            .map_err(OpenError::Store)?
            .ok_or_else(|| OpenError::NotRunning(terminal.clone()))?;
        if runtime != RUNTIME {
            return Err(OpenError::UnknownRuntime(terminal.clone(), runtime));
        }
        let locator = HolderLocator::decode(&locator)
            .map_err(|err| OpenError::Locator(terminal.clone(), err.to_string()))?;
        let found = HolderRef {
            terminal_id: terminal.clone(),
            locator,
        };
        let attached = self.runtime.attach(&found).await?;
        Ok(Opened {
            snapshot: Snapshot::new(
                attached.vt().to_vec(),
                Position {
                    generation: attached.generation.get(),
                    offset: attached.offset.get(),
                },
            ),
            size: attached.stream.size().0,
            // A holder that can't say has been open a while, so some view has most likely sized it.
            sized: attached.sized.unwrap_or(true),
            history_lines: attached.history_lines.get(),
            stream: attached.stream,
            events: attached.events,
        })
    }
}

impl TerminalStream for HolderStream {
    type Error = StreamError;

    fn size(&self) -> Applied {
        let (size, resizes) = HolderStream::size(self);
        Applied { size, resizes }
    }

    fn write(&self, input: &[u8]) {
        HolderStream::write(self, input);
    }

    async fn resize(&self, size: Size) -> Result<(), StreamError> {
        HolderStream::resize(self, size).await
    }

    async fn snapshot(&self) -> Result<Snapshot, StreamError> {
        let taken = HolderStream::snapshot(self).await?;
        let at = Position {
            generation: taken.generation.get(),
            offset: taken.offset.get(),
        };
        Ok(Snapshot::new(taken.bytes, at))
    }

    fn passes(err: &StreamError) -> bool {
        stream_passes(err)
    }

    fn close(&self) {
        HolderStream::close(self);
    }
}

impl TerminalEvents for StreamEvents {
    async fn recv(&mut self) -> Option<StreamEvent> {
        StreamEvents::recv(self).await.map(told)
    }
}

/// A holder stream's event, as the hub takes it.
fn told(event: holder::StreamEvent) -> StreamEvent {
    match event {
        holder::StreamEvent::Data { at, bytes } => StreamEvent::Data {
            at: Position {
                generation: at.generation.get(),
                offset: at.offset.get(),
            },
            output: bytes,
        },
        holder::StreamEvent::Respawned {
            generation,
            scrolled,
        } => StreamEvent::Respawned {
            generation: generation.get(),
            scrolled,
        },
        holder::StreamEvent::Exited(exit) => StreamEvent::Exited(exit),
        holder::StreamEvent::Resized(size) => StreamEvent::Resized(size),
        holder::StreamEvent::Failed(failure) => StreamEvent::Failed {
            what: failure.what,
            message: failure.cause.to_string(),
        },
        holder::StreamEvent::Closed(holder::StreamEnd::Ended) => {
            StreamEvent::Closed(StreamEnd::Ended)
        }
        holder::StreamEvent::Closed(holder::StreamEnd::Behind) => {
            StreamEvent::Closed(StreamEnd::Behind)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_protocol::stream::StreamErrorCode;
    use bazhen_runtime_holder::{HolderDisconnected, HolderEnd, HolderRefusal, StaleReason};

    use super::*;
    use crate::agents::tests::{request, stubbed};
    use crate::testing::runtime;
    use crate::testing::stub_harness::{StubHarness, pull};

    #[test]
    fn finds_an_agents_terminal_where_its_runtime_keeps_it_as_it_does_a_shells() {
        let f = stubbed(&StubHarness::new(pull()));
        let launched = runtime().block_on(f.launch(request("k-1"))).unwrap();
        let terminal = launched.terminal_id.clone().unwrap();
        let row = f
            .store
            .reader()
            .unwrap()
            .reads()
            .runtime_row(terminal.as_str())
            .unwrap()
            .unwrap();
        let missing = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789a1").unwrap();
        assert_eq!(
            runtime().block_on(async {
                (
                    recorded(&f.store, &terminal).await.unwrap(),
                    recorded(&f.store, &missing).await.unwrap(),
                )
            }),
            (Some((row.runtime, row.locator.unwrap())), None)
        );
    }

    fn refusal(request: &str) -> RequestError {
        RequestError::Refused(HolderRefusal {
            code: bazhen_holder_proto::body::ErrorCode::Unavailable,
            raw_code: "unavailable".to_owned(),
            request: request.to_owned(),
            reason: "no".to_owned(),
            protocol: None,
        })
    }

    #[test]
    fn takes_a_snapshot_again_only_of_a_holder_late_or_lost_as_it_was_asked() {
        let path = || "/run/holders/term.sock".into();
        let after = Duration::from_secs(2);
        let lost = || {
            RequestError::Disconnected(HolderDisconnected {
                end: HolderEnd::Eof,
            })
        };
        let hello = |source| {
            ControlError::Connect(Arc::new(ConnectError::Hello {
                path: path(),
                source: Box::new(source),
            }))
        };
        let passes = |err| HolderStream::passes(&StreamError::Control(err));
        let again = [
            ControlError::Request(Arc::new(RequestError::Unanswered {
                request: "snapshot",
                after,
            })),
            ControlError::Request(Arc::new(lost())),
            ControlError::Connect(Arc::new(ConnectError::Timeout {
                path: path(),
                after,
            })),
            hello(lost()),
            ControlError::WriterTaken,
            ControlError::Ended,
        ]
        .map(passes);
        let never = [
            ControlError::Request(Arc::new(refusal("snapshot"))),
            hello(refusal("hello")),
            ControlError::AnotherHolder,
            ControlError::Retired,
        ]
        .map(passes);
        assert_eq!((again, never), ([true; 6], [false; 4]));
    }

    #[test]
    fn has_a_view_ask_again_only_of_a_holder_late_or_lost_as_it_attached() {
        let terminal_id = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789a1").unwrap();
        let late = || ConnectError::Timeout {
            path: "/run/holders/term.sock".into(),
            after: Duration::from_secs(2),
        };
        let attaching = |source| RuntimeError::Stream {
            terminal_id: terminal_id.clone(),
            source: Box::new(source),
        };
        let coded = |err| JoinError::from(OpenError::Runtime(err)).code();
        let again = [
            RuntimeError::Unreachable {
                terminal_id: terminal_id.clone(),
                source: late(),
            },
            RuntimeError::Unconfirmed {
                terminal_id: terminal_id.clone(),
                source: late(),
            },
            attaching(StreamError::Closed),
            attaching(StreamError::Reader(RequestError::Disconnected(
                HolderDisconnected {
                    end: HolderEnd::Eof,
                },
            ))),
            attaching(StreamError::Reader(RequestError::Unanswered {
                request: "attach",
                after: Duration::from_secs(10),
            })),
        ]
        .map(coded);
        let never = [
            RuntimeError::Stale {
                terminal_id: terminal_id.clone(),
                reason: StaleReason::Gone,
            },
            RuntimeError::Unservable {
                terminal_id: terminal_id.clone(),
                protocol: None,
                holder_pid: 4242,
            },
            attaching(StreamError::Unsnapshotted),
            attaching(StreamError::Reader(refusal("attach"))),
        ]
        .map(coded);
        assert_eq!(
            (again, never),
            (
                [StreamErrorCode::Unavailable; 5],
                [StreamErrorCode::Refused; 4]
            )
        );
        assert_eq!(
            JoinError::from(OpenError::NotRunning(terminal_id)).code(),
            StreamErrorCode::Refused
        );
    }
}
