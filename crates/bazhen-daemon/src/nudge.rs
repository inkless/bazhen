//! How state no event tells of has the views look again.

use std::sync::Arc;

use tokio::sync::Notify;

/// What starts a pass when state a view shows changes with no event: one the pass waits on, which
/// anything may nudge. Nudges while a pass runs fold into one more after it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Nudge(Arc<Notify>);

impl Nudge {
    pub(crate) fn nudge(&self) {
        self.0.notify_one();
    }

    pub(crate) async fn nudged(&self) {
        self.0.notified().await;
    }

    /// Whether this was nudged since it was last asked or awaited.
    #[cfg(test)]
    pub(crate) fn was_nudged(&self) -> bool {
        use std::future::Future as _;
        let mut nudged = std::pin::pin!(self.nudged());
        nudged
            .as_mut()
            .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            .is_ready()
    }
}
