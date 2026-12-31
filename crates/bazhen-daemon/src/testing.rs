//! What a test of the daemon, or of a layer the daemon serves, builds the daemon's parts from: what
//! the agents' tests build theirs from, and the socket's router with a layer's routes mounted.
//! Compiled only under the `testing` feature, which this crate's own test builds turn on and a
//! shipped build never does, so each part fails as an error, not a panic: a test unwraps it.

use crate::layer::Routes;
use crate::routes::{Shared, Stop};
use crate::writer::Thread;

#[cfg(test)]
pub(crate) mod agents;
#[cfg(test)]
pub(crate) mod away;
mod daemon;
#[cfg(test)]
pub(crate) mod mail;
#[cfg(test)]
mod own;
mod views_read;
mod views_socket;

pub use bazhen_access::testing::{Browser, caller};
pub(crate) use bazhen_agents::testing::a_key;
#[cfg(test)]
pub(crate) use bazhen_agents::testing::stub_harness;
pub use bazhen_agents::testing::{
    Failed, HeldCreates, Runtime, Store, StubHarness, TempDir, pull, taking, try_paused,
    try_runtime,
};
#[cfg(test)]
pub(crate) use bazhen_agents::testing::{Said, waits};
#[cfg(test)]
pub(crate) use bazhen_config::testing::Echo;
pub use daemon::Daemon;
#[cfg(test)]
pub(crate) use own::*;
pub use views_read::ViewRead;
pub use views_socket::ViewsSocket;

/// What a start makes of `layers` once its store is open, on a store of their own: their routes,
/// the kinds of wait they serve, what an agent is told and what words agents' mail, with no
/// configuration written. Answers why the daemon won't start with them, if it won't.
///
/// # Errors
///
/// The store unopened, or the start refused, in the line the daemon says.
pub fn try_start_layers(layers: &[crate::layer::Layer]) -> Result<(), Failed> {
    let dir = TempDir::try_new("start-layers")?;
    let path = dir.path().join("bazhen.db");
    let segments: Vec<_> = layers.iter().map(crate::layer::Layer::segment).collect();
    let opened = bazhen_store::Store::open_layered(&path, &segments)?;
    let (store, thread) = crate::writer::start(opened, &path)?;
    let [config, served] = ["config", "served"].map(|name| dir.path().join(name));
    let brought = crate::serve::brought(layers, &store, &config, &served);
    drop(store);
    thread.finish();
    brought
        .map(drop)
        .map_err(|refused| refused.to_string().into())
}

/// The daemon's core on an empty store of its own, serving no agent, shell or terminal: what a
/// layer's routes need to be called through the socket's router.
pub struct Core {
    shared: Shared,
    thread: Option<Thread>,
    _dir: TempDir,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core").finish_non_exhaustive()
    }
}

impl Core {
    /// # Errors
    ///
    /// Making its directory, or opening the store or its writer thread.
    pub fn try_new(name: &str) -> Result<Self, Failed> {
        let dir = TempDir::try_new(name)?;
        let path = dir.path().join("bazhen.db");
        let (writer, thread) = crate::writer::start(bazhen_store::Store::open(&path)?, &path)?;
        Ok(Self {
            shared: Shared::new(&"f".repeat(64), Stop::default(), writer),
            thread: Some(thread),
            _dir: dir,
        })
    }

    pub fn store(&self) -> Store {
        Store::of(self.shared.store.clone())
    }

    /// The socket's router, `layers` mounted beside the core's routes, behind the same guard. A
    /// request that carries no socket is the human's.
    pub fn socket_router(&self, layers: Routes) -> axum::Router {
        crate::routes::socket_router_with(self.shared.clone(), layers)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bazhen_peer::Refused;
    use tower::ServiceExt as _;

    use super::*;
    use crate::peer::Peers;
    use crate::testing::Said;

    /// How often the caller guard's warning of a caller it can't read, which it logs from a
    /// blocking thread, is captured on the runtime `build` makes.
    fn refusals_captured(build: fn() -> Result<Runtime, Failed>) -> usize {
        let said = Said::default();
        let _logging = said.logging();
        let router = on_an_empty_store(|store| {
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
            shared.peers = Peers::with(Duration::from_secs(5), |_, _| Err(Refused::Endless));
            connected(crate::routes::socket_router(shared))
        });
        let request = axum::http::Request::get("/v1/state")
            .body(axum::body::Body::empty())
            .unwrap();
        let answer = build().unwrap().block_on(router.oneshot(request)).unwrap();
        assert_eq!(answer.status(), axum::http::StatusCode::FORBIDDEN);
        said.times("refused a caller: the caller's process can't be read for sure")
    }

    #[test]
    fn captures_what_the_daemon_logs_from_a_blocking_thread_on_either_runtime() {
        assert_eq!(
            [
                refusals_captured(try_runtime),
                refusals_captured(try_paused)
            ],
            [1, 1]
        );
    }
}
