//! `GET /v1/pass/computer`, on the socket alone: passes for the desktop app on another computer,
//! which asks through `bazhen remote app` over the person's own ssh. The app says which it is and is
//! sent a pass at once, another before that one ends, and one whenever it asks again. The stream is
//! held as the device's others are, so it ends as the device is revoked.

use std::io;
use std::pin::{Pin, pin};
use std::time::Duration;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocketUpgrade, close_code};
use axum::response::Response;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::remote::ComputerPassRequest;
use bazhen_store::Computer;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use tokio::time::{Instant, MissedTickBehavior};

use crate::accept::Held;
use crate::devices::{Hold, printable_name, sha256_hex};
use crate::heartbeat::{Beat, Pulse};
use crate::paired;
use crate::routes::{Shared, not_found};
use crate::socket::{self, Ending, closing, device_close, ended};

/// How long after a pass the next is sent unasked: before it ends, with time for a slow link.
const RENEW_AFTER: Duration = Duration::from_mins(8);
/// The most a frame of the app's may hold, far past an id and a name.
const FRAME_MAX_BYTES: usize = 4096;
/// What a device is called whose app gives a name that shows nothing.
const UNNAMED: &str = "Another computer";

/// Who asks on a stream, once it has said so.
struct Asking {
    app_id_hash: String,
    /// What it said it is called.
    name: String,
    device: DeviceId,
    hold: Hold,
}

pub(crate) async fn passes(
    State(shared): State<Shared>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    held: Option<Extension<Held>>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return not_found();
    };
    upgrade
        .max_message_size(FRAME_MAX_BYTES)
        .max_frame_size(FRAME_MAX_BYTES)
        .on_upgrade(move |socket| async move {
            let _held = held;
            let (sink, heard) = socket.split();
            over(sink, heard, &shared).await;
        })
}

/// Serves a stream whose app is sent what goes in `sink` and says what comes from `heard`.
async fn over<E>(
    sink: impl Sink<Message>,
    heard: impl Stream<Item = Result<Message, E>>,
    shared: &Shared,
) {
    let (mut sink, mut heard) = (pin!(sink), pin!(heard));
    let (ending, last) = follow(sink.as_mut(), heard.as_mut(), shared).await;
    let by = Instant::now() + shared.heartbeat.close_within();
    let writing = pin!(async {
        if let Some(last) = last {
            let _ = sink.send(last).await;
        }
        let _ = sink.flush().await;
    });
    socket::end(ending, heard, writing, by).await;
}

/// Answers the app until the stream ends, and says how it did, with the close to send.
async fn follow<E>(
    mut sink: Pin<&mut impl Sink<Message>>,
    mut heard: Pin<&mut impl Stream<Item = Result<Message, E>>>,
    shared: &Shared,
) -> (Ending, Option<Message>) {
    let close = |code, reason| (Ending::Closing, Some(closing(code, reason)));
    let every = shared.heartbeat.every;
    let mut pulse = Pulse::new(shared.heartbeat.patience);
    let mut beat = tokio::time::interval_at(Instant::now() + every, every);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut renew = pin!(tokio::time::sleep(RENEW_AFTER));
    let mut asking: Option<Asking> = None;
    loop {
        let cut = asking.as_ref().map(|asking| asking.hold.cut());
        let said = tokio::select! {
            // First, so a device revoked is sent no pass after.
            biased;
            () = ended(cut) => return close(device_close(cut), ""),
            () = shared.stop.token().cancelled() => return close(close_code::AWAY, ""),
            message = heard.next() => match message {
                None | Some(Err(_)) => return (Ending::Gone, None),
                Some(Ok(Message::Close(_))) => return (Ending::Answering, None),
                Some(Ok(Message::Text(said))) => {
                    pulse.heard();
                    Some(said)
                }
                Some(Ok(_)) => {
                    pulse.heard();
                    continue;
                }
            },
            () = renew.as_mut(), if asking.is_some() => None,
            _ = beat.tick() => {
                let ping = Message::Ping(Bytes::new());
                if pulse.beat(0) == Beat::Gone || !sent(sink.as_mut(), ping, every).await {
                    return (Ending::Gone, None);
                }
                continue;
            }
        };
        if let Some(said) = said {
            let Ok(asked) = edge::<ComputerPassRequest>(said.as_bytes()) else {
                return close(close_code::INVALID, "that asks for no pass");
            };
            let app_id_hash = sha256_hex(&asked.id);
            match &asking {
                Some(asking) if asking.app_id_hash != app_id_hash => {
                    return close(close_code::INVALID, "another app asked on this stream");
                }
                Some(asking) if asking.name == asked.name => {}
                // The first time, or under a new name, which its device takes.
                _ => match device_of(shared, app_id_hash, asked.name).await {
                    Ok(Some(device)) => asking = Some(device),
                    Ok(None) => return close(close_code::POLICY, ""),
                    Err(err) => return failed(&*err),
                },
            }
        }
        let Some(asking) = &asking else { continue };
        // Revoked between the look at the store and the hold: the next turn closes it.
        if asking.hold.cut().has_ended() {
            continue;
        }
        let pass = match pass_for(shared, &asking.device) {
            Ok(pass) => pass,
            Err(err) => return failed(&err),
        };
        if !sent(sink.as_mut(), Message::Text(pass.into()), every).await {
            return (Ending::Gone, None);
        }
        renew.as_mut().reset(Instant::now() + RENEW_AFTER);
    }
}

fn failed(err: &dyn std::fmt::Display) -> (Ending, Option<Message>) {
    tracing::error!("bazhen: can't give another computer a pass: {err}");
    let close = closing(close_code::ERROR, "internal error");
    (Ending::Closing, Some(close))
}

/// Whether `message` went out within `within`: an app that reads nothing is gone.
async fn sent(mut sink: Pin<&mut impl Sink<Message>>, message: Message, within: Duration) -> bool {
    matches!(
        tokio::time::timeout(within, sink.send(message)).await,
        Ok(Ok(()))
    )
}

/// The device the app whose id hashes to `app_id_hash` is, made as it first asks and called what it
/// `said`, with a hold on this stream; none for one revoked.
async fn device_of(
    shared: &Shared,
    app_id_hash: String,
    said: String,
) -> Result<Option<Asking>, Box<dyn std::error::Error + Send + Sync>> {
    let name = printable_name(&said).unwrap_or_else(|| UNNAMED.to_owned());
    let hash = app_id_hash.clone();
    let found = shared
        .store
        .run(move |store| store.computer_device(&hash, &name))
        .await??;
    Ok(match found {
        Computer::Revoked => None,
        Computer::Device(device) => Some(Asking {
            app_id_hash,
            name: said,
            hold: shared
                .pairing
                .holds
                .hold(device.as_str(), shared.stop.token()),
            device,
        }),
    })
}

/// A pass for `device`, as its frame.
fn pass_for(shared: &Shared, device: &DeviceId) -> io::Result<String> {
    let given = paired::give(shared, device.clone(), None)?;
    Ok(serde_json::to_string(&given)?)
}

#[cfg(test)]
mod tests {
    use crate::testing::Made as _;
    use tokio::sync::mpsc;

    use super::*;
    use crate::routes::{Reason, Stop};

    const APP: &str = "0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210";

    /// A daemon over a store of its own.
    struct Daemon {
        shared: Shared,
        thread: Option<crate::writer::Thread>,
        _dir: crate::testing::TempDir,
    }

    impl Drop for Daemon {
        fn drop(&mut self) {
            if let Some(thread) = self.thread.take() {
                thread.finish();
            }
        }
    }

    fn daemon() -> Daemon {
        let dir = crate::testing::TempDir::new("computer");
        let path = dir.path().join("bazhen.db");
        let store = bazhen_store::Store::open(&path).unwrap();
        let (store, thread) = crate::writer::start(store, &path).unwrap();
        Daemon {
            shared: Shared::new("f".repeat(64).as_str(), Stop::default(), store),
            thread: Some(thread),
            _dir: dir,
        }
    }

    /// An app on a stream of its own.
    struct App {
        gets: mpsc::UnboundedReceiver<Message>,
        says: mpsc::UnboundedSender<Message>,
    }

    impl Daemon {
        /// To be called in a runtime.
        fn open(&self) -> App {
            let (to_app, gets) = mpsc::unbounded_channel();
            let (says, from_app) = mpsc::unbounded_channel::<Message>();
            let sink = futures_util::sink::unfold(
                to_app,
                |to: mpsc::UnboundedSender<Message>, message| async move {
                    to.send(message).map(|()| to)
                },
            );
            let heard = futures_util::stream::unfold(from_app, |mut from| async move {
                let message = from.recv().await?;
                Some((Ok::<_, std::convert::Infallible>(message), from))
            });
            let shared = self.shared.clone();
            tokio_util::task::TaskTracker::new()
                .spawn(async move { over(sink, heard, &shared).await });
            App { gets, says }
        }

        fn devices(&self) -> Vec<bazhen_protocol::notices::Device> {
            let reader = self.shared.store.reader().unwrap();
            reader.reads().devices().unwrap()
        }

        /// The device `pass` was given to.
        fn whose(&self, pass: &str) -> Option<DeviceId> {
            let held = self.shared.pairing.passes.held(pass, 0)?;
            assert_eq!(held.origin, None);
            Some(held.device)
        }
    }

    impl App {
        fn ask(&self, id: &str) {
            self.ask_as(id, "PC");
        }

        fn ask_as(&self, id: &str, name: &str) {
            let asks = serde_json::json!({ "id": id, "name": name });
            self.says.send(Message::text(asks.to_string())).unwrap();
        }

        /// The pass the daemon sends next, or the code it closes with. Pings are answered.
        async fn next(&mut self) -> Result<String, u16> {
            loop {
                match self.gets.recv().await.unwrap() {
                    Message::Ping(_) => self.says.send(Message::Pong(Bytes::new())).unwrap(),
                    Message::Close(close) => return Err(close.unwrap().code),
                    Message::Text(text) => {
                        let given: bazhen_protocol::notices::PassResponse =
                            serde_json::from_str(&text).unwrap();
                        assert_eq!(given.expires_in_ms, 600_000);
                        return Ok(given.pass);
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
    }

    fn run(test: impl Future<Output = ()>) {
        crate::testing::runtime().block_on(async {
            tokio::time::timeout(Duration::from_secs(9), test)
                .await
                .unwrap();
        });
    }

    #[test]
    fn gives_an_app_a_pass_each_time_it_asks_all_for_the_one_device_it_is() {
        let daemon = daemon();
        run(async {
            let mut app = daemon.open();
            app.ask(APP);
            let first = app.next().await.unwrap();
            app.ask(APP);
            let second = app.next().await.unwrap();
            assert_ne!(first, second);
            let devices = daemon.devices();
            assert_eq!(devices.len(), 1);
            let itself = devices.first().map(|device| device.id.clone());
            assert_eq!(
                [&first, &second].map(|p| daemon.whose(p)),
                [itself.clone(), itself]
            );
        });
    }

    #[test]
    fn calls_a_device_what_its_app_said_last_on_the_stream_it_has_or_another() {
        let daemon = daemon();
        run(async {
            let mut app = daemon.open();
            let mut names = Vec::new();
            for name in ["PC", "Desk"] {
                app.ask_as(APP, name);
                app.next().await.unwrap();
                names.extend(daemon.devices().into_iter().map(|device| device.name));
            }
            let mut again = daemon.open();
            again.ask_as(APP, "Hall");
            again.next().await.unwrap();
            names.extend(daemon.devices().into_iter().map(|device| device.name));
            assert_eq!(names, ["PC", "Desk", "Hall"]);
        });
    }

    #[test]
    fn sends_the_next_pass_8_minutes_after_the_last_was_given() {
        let daemon = daemon();
        crate::testing::runtime().block_on(async {
            let mut app = daemon.open();
            app.ask(APP);
            app.next().await.unwrap();
            // The device is known by now, so nothing waits for the store's thread any more.
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(5)).await;
            app.ask(APP);
            app.next().await.unwrap();
            let asked = Instant::now();
            app.next().await.unwrap();
            let unasked = asked.elapsed();
            app.next().await.unwrap();
            let minutes = |past: Duration| (past.as_secs_f64() / 60.0).round();
            assert_eq!((minutes(unasked), minutes(asked.elapsed())), (8.0, 16.0));
        });
    }

    #[test]
    fn closes_a_revoked_devices_stream_and_gives_its_app_no_pass_from_then_on() {
        let daemon = daemon();
        run(async {
            let mut app = daemon.open();
            let mut other = daemon.open();
            app.ask(APP);
            let pass = app.next().await.unwrap();
            other.ask(OTHER);
            other.next().await.unwrap();
            let id = daemon.whose(&pass).unwrap().to_string();
            let store = &daemon.shared.store;
            let revoking = id.clone();
            let revoked = store.run(move |store| store.revoke_device(&revoking));
            revoked.await.unwrap().unwrap();
            daemon.shared.pairing.holds.revoke(&id);
            assert_eq!(app.next().await, Err(close_code::POLICY));
            let mut again = daemon.open();
            again.ask(APP);
            assert_eq!(again.next().await, Err(close_code::POLICY));
            other.ask(OTHER);
            assert!(other.next().await.is_ok());
        });
    }

    #[test]
    fn closes_a_stream_that_asks_for_no_pass_or_for_another_apps() {
        let daemon = daemon();
        run(async {
            let mut garbled = daemon.open();
            garbled.says.send(Message::text("{}")).unwrap();
            assert_eq!(garbled.next().await, Err(close_code::INVALID));
            let mut app = daemon.open();
            app.ask(APP);
            app.next().await.unwrap();
            app.ask(OTHER);
            assert_eq!(app.next().await, Err(close_code::INVALID));
            assert_eq!(daemon.devices().len(), 1);
        });
    }

    #[test]
    fn makes_no_device_for_a_stream_that_never_asks_and_closes_it_as_the_daemon_stops() {
        let daemon = daemon();
        run(async {
            let mut app = daemon.open();
            app.says.send(Message::Pong(Bytes::new())).unwrap();
            daemon.shared.stop.now(Reason::Requested);
            assert_eq!(app.next().await, Err(close_code::AWAY));
            assert_eq!(daemon.devices(), []);
        });
    }
}
