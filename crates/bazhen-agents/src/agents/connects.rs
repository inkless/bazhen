//! The ways to other computers that people had opened: one run of a launcher's `connect` at a time,
//! joined by whoever asks for the same meanwhile, and how the last one went.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bazhen_protocol::agents::{ConnectState, LauncherConnection};
use tokio::task::JoinSet;
use tokio::time::Instant;

#[derive(Debug)]
enum Way {
    Opening(Instant),
    Open,
    /// Why, for a person.
    Failed(String),
}

/// Each by the digest of its launcher, so one that was changed starts anew.
type Ways = Arc<Mutex<HashMap<String, Way>>>;

#[derive(Debug, Default)]
pub(super) struct Connects {
    ways: Ways,
    /// The runs, which end with the daemon.
    running: Mutex<JoinSet<()>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Connects {
    /// Runs `connect` for the launcher of `digest`, unless it runs already. It goes on whoever stops
    /// waiting for it.
    pub(super) fn begin(
        &self,
        digest: &str,
        connect: impl Future<Output = Result<(), String>> + Send + 'static,
    ) {
        let mut ways = lock(&self.ways);
        if matches!(ways.get(digest), Some(Way::Opening(_))) {
            return;
        }
        ways.insert(digest.to_owned(), Way::Opening(Instant::now()));
        drop(ways);
        let (ways, digest) = (Arc::clone(&self.ways), digest.to_owned());
        let mut running = lock(&self.running);
        while running.try_join_next().is_some() {}
        running.spawn(async move {
            let way = match connect.await {
                Ok(()) => Way::Open,
                Err(why) => Way::Failed(why),
            };
            lock(&ways).insert(digest, way);
        });
    }

    /// How the last `connect` of the launcher of `digest` goes, or went.
    pub(super) fn of(&self, digest: &str) -> LauncherConnection {
        let (state, for_seconds, why) = match lock(&self.ways).get(digest) {
            None => (ConnectState::None, None, None),
            Some(Way::Opening(since)) => (
                ConnectState::Connecting,
                Some(since.elapsed().as_secs()),
                None,
            ),
            Some(Way::Open) => (ConnectState::Connected, None, None),
            Some(Way::Failed(why)) => (ConnectState::Failed, None, Some(why.clone())),
        };
        LauncherConnection {
            state,
            for_seconds,
            why,
        }
    }
}
