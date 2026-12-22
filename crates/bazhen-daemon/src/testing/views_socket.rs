//! A views socket on the test daemon, as the human's app holds one, its views kept up to date by
//! a pass as the daemon's are: so a layer's test sees what its writes send an open view.

use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::ws::Message;
use bazhen_store::ViewerClass;
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_util::sync::CancellationToken;

use super::{Daemon, Failed};
use crate::events::Streaming;
use crate::heartbeat::Heartbeat;
use crate::layer::Layer;
use crate::views::route::{Watching, over};
use crate::views::{Inputs, Views, follow};

/// A heartbeat that keeps the app a day: the paused clock leaps ahead to the next timer whenever
/// the runtime waits on another thread, the writer's among them, so the daemon's two minutes
/// would end the socket in a test that only writes.
const PATIENT: Heartbeat = Heartbeat {
    every: Duration::from_hours(24),
    patience: 8,
};

/// How long a test waits on the daemon's paused clock for a frame, a step at a time.
const STEP: Duration = Duration::from_millis(50);
const STEPS: u32 = 200;

/// How long, on the wall's clock, each step lets a pass's thread run: the paused clock moves on
/// while it does, as no task of the runtime's is ready.
const STEP_ON_THE_WALL: Duration = Duration::from_millis(5);

/// A views socket open on the daemon as the human: what it says, and what it hears.
#[derive(Debug)]
pub struct ViewsSocket {
    says: UnboundedSender<Message>,
    gets: Mutex<UnboundedReceiver<Message>>,
    stop: CancellationToken,
}

impl Drop for ViewsSocket {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Daemon {
    /// A views socket served as the human, with `layers`' views beside the core's, and a pass
    /// that keeps them up to date as the daemon's does, until the socket is dropped.
    ///
    /// # Errors
    ///
    /// A layer's views refused.
    pub fn try_views_socket(&self, layers: &[Layer]) -> Result<ViewsSocket, Failed> {
        let shared = self
            .shared
            .clone()
            .with_views(Views::of(&self.shared.store, layers)?);
        let stop = CancellationToken::new();
        let (to_app, gets) = unbounded_channel::<Message>();
        let (says, from_app) = unbounded_channel::<Message>();
        let sink = futures_util::sink::unfold(to_app, |to, message| async move {
            to.send(message).map(|()| to)
        });
        let heard = futures_util::stream::unfold(from_app, |mut from| async move {
            let message = from.recv().await?;
            Some((Ok::<_, Infallible>(message), from))
        });
        let watching = Watching {
            views: Arc::clone(&shared.views),
            inputs: Arc::new(Inputs::of(&shared)),
            viewer: ViewerClass::Owner,
        };
        let how = Streaming {
            store: shared.store.clone(),
            stop: stop.clone(),
            device: None,
            heartbeat: PATIENT,
            presence: Arc::default(),
        };
        // Not on the daemon's tracker, which `settle` waits on to empty.
        self.runtime.spawn(follow(shared, stop.clone()));
        self.runtime.spawn(over(sink, heard, how, watching, None));
        Ok(ViewsSocket {
            says,
            gets: Mutex::new(gets),
            stop,
        })
    }

    /// Says `frame` on `socket`, as the app does.
    pub fn say(&self, socket: &ViewsSocket, frame: &Value) {
        // The socket's serving ended: what it would hear next is none, which the test sees.
        let _ = socket.says.send(Message::text(frame.to_string()));
    }

    /// The next frame `socket` hears, as JSON, within ten seconds of the daemon's clock; none if
    /// it hears none, or one that isn't JSON text.
    pub fn heard(&self, socket: &ViewsSocket) -> Option<Value> {
        let mut gets = socket.gets.lock().unwrap_or_else(PoisonError::into_inner);
        let message = (0..STEPS).find_map(|_| {
            let heard = self
                .runtime
                .block_on(async { tokio::time::timeout(STEP, gets.recv()).await });
            if heard.is_err() {
                std::thread::sleep(STEP_ON_THE_WALL);
            }
            heard.ok()
        })??;
        match message {
            Message::Text(text) => serde_json::from_str(&text).ok(),
            _ => None,
        }
    }
}
