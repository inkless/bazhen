//! Which dashboards are in sight, as each says on its event stream. A page in sight shows what
//! needs the human, so the host's desktop needn't; one that went quiet, as a phone whose screen
//! went off, stops counting once its last word is [`SEEN_FOR`] old.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bazhen_protocol::events::VISIBILITY_HEARTBEAT_MS;
use tokio::sync::Notify;
use tokio::time::Instant;

/// How long a page that said it was in sight counts as in sight with no word since: two
/// heartbeats, so one lost doesn't count it out.
pub(crate) const SEEN_FOR: Duration = Duration::from_millis(2 * VISIBILITY_HEARTBEAT_MS);

/// The views open now, each with when its page last said it was in sight, or `None` since it said
/// it wasn't. A view counts only once it has said either.
#[derive(Debug, Default)]
pub(crate) struct Presence {
    views: Mutex<HashMap<u64, Option<Instant>>>,
    next: AtomicU64,
    /// Told as a page opens in sight, or comes back into it, and at the daily look for a newer Bazhen.
    pub(crate) came: Notify,
}

impl Presence {
    fn views(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Option<Instant>>> {
        self.views.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A view for one event stream, forgotten as it drops.
    pub(crate) fn view(self: &Arc<Self>) -> View {
        View {
            presence: Arc::clone(self),
            id: self.next.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Whether some page is in sight at `now`: its last word said so, at most [`SEEN_FOR`] ago.
    pub(crate) fn seen(&self, now: Instant) -> bool {
        self.views()
            .values()
            .flatten()
            .any(|at| now.saturating_duration_since(*at) <= SEEN_FOR)
    }
}

/// One stream's view, given back when the stream ends however it ends.
#[derive(Debug)]
pub(crate) struct View {
    presence: Arc<Presence>,
    id: u64,
}

impl View {
    /// The stream's page said, at `now`, whether it is in sight.
    pub(crate) fn report(&self, visible: bool, now: Instant) {
        let before = self
            .presence
            .views()
            .insert(self.id, visible.then_some(now));
        if visible && before.flatten().is_none() {
            self.presence.came.notify_one();
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.presence.views().remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;

    use super::*;

    #[test]
    fn counts_a_page_in_sight_until_its_last_word_is_two_heartbeats_old_and_no_longer() {
        let presence = Arc::new(Presence::default());
        let start = Instant::now();
        let view = presence.view();
        let unsaid = presence.seen(start);
        view.report(true, start);
        let at = |after: Duration| presence.seen(start + after);
        assert_eq!(
            [
                unsaid,
                at(Duration::ZERO),
                at(SEEN_FOR),
                at(SEEN_FOR + Duration::from_millis(1)),
            ],
            [false, true, true, false]
        );
        assert_eq!(SEEN_FOR, Duration::from_secs(60));
    }

    #[test]
    fn tells_of_a_page_as_it_comes_in_sight_and_not_of_its_heartbeats() {
        let presence = Arc::new(Presence::default());
        let view = presence.view();
        let said = [false, true, true, false, true].map(|visible| {
            view.report(visible, Instant::now());
            presence.came.notified().now_or_never().is_some()
        });
        assert_eq!(said, [false, true, false, false, true]);
    }

    #[test]
    fn counts_no_page_once_it_says_it_is_out_of_sight_or_its_stream_ends_and_any_page_in_sight() {
        let presence = Arc::new(Presence::default());
        let now = Instant::now();
        let (one, other) = (presence.view(), presence.view());
        one.report(true, now);
        other.report(false, now);
        let both = presence.seen(now);
        one.report(false, now);
        let neither = presence.seen(now);
        other.report(true, now);
        let again = presence.seen(now);
        drop(other);
        assert_eq!(
            [both, neither, again, presence.seen(now)],
            [true, false, true, false]
        );
        let open = presence.views().len();
        drop(one);
        assert_eq!(
            (open, presence.views().len()),
            (1, 0),
            "a view kept after its stream"
        );
    }
}
