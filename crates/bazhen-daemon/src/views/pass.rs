//! The pass: every open view built in one read transaction, as one commit, a nudge or the tick
//! calls for, at most once every [`PASS_EVERY`].

use std::sync::Arc;

use bazhen_protocol::views::ViewBody;
use bazhen_store::{Reader, Reads};
use tokio::sync::watch;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::hub::{Job, Key};
use super::{BuildError, Inputs, Nudge, PASS_EVERY, TICK, build};
use crate::routes::Shared;

/// Keeps the open views up to date until `stop`.
pub(crate) async fn follow(shared: Shared, stop: CancellationToken) {
    let views = Arc::clone(&shared.views);
    let inputs = Arc::new(Inputs::of(&shared));
    let store = shared.store.clone();
    let nudge = shared.hooks.approvals.nudge.clone();
    let mut schedule = Schedule::new(store.committed(), nudge, stop);
    let mut kept: Option<Reader> = None;
    while schedule.next().await {
        let jobs = views.jobs();
        if jobs.is_empty() {
            continue;
        }
        let (count, started) = (jobs.len(), Instant::now());
        let (store, inputs) = (store.clone(), Arc::clone(&inputs));
        let held = kept.take();
        let passed = tokio::task::spawn_blocking(move || {
            let reader = match held {
                Some(reader) => reader,
                None => store.reader()?,
            };
            let built = pass(reader.reads(), &inputs, jobs)?;
            Ok::<_, rusqlite::Error>((reader, built))
        })
        .await;
        match passed {
            Ok(Ok((reader, (at, built)))) => {
                kept = Some(reader);
                for (key, body) in built {
                    views.offer(&key, at, body);
                }
                tracing::debug!(
                    views = count,
                    at,
                    took_us = started.elapsed().as_micros(),
                    "views passed"
                );
            }
            Ok(Err(err)) => tracing::warn!(%err, "a views pass couldn't read the store"),
            Err(err) => tracing::error!(%err, "a views pass ended"),
        }
    }
}

/// What a pass built, for each instance.
pub(super) type Built = Vec<(Key, Result<ViewBody, BuildError>)>;

/// Builds each of `jobs` through `reads`, in one transaction, as of the event it reads at.
pub(super) fn pass(
    reads: Reads<'_>,
    inputs: &Inputs,
    jobs: Vec<Job>,
) -> rusqlite::Result<(u64, Built)> {
    reads.as_of(|at, reads| {
        let built = jobs
            .into_iter()
            .map(|job| {
                let body = build(job.spec, reads, inputs, &job.args, job.key.viewer);
                (job.key, body)
            })
            .collect();
        (at, built)
    })
}

/// When a pass runs: on a commit, a nudge or the tick, each start at least [`PASS_EVERY`] after
/// the last. What calls for one while one waits or runs folds into it or into one after it.
pub(super) struct Schedule {
    committed: watch::Receiver<u64>,
    nudge: Nudge,
    tick: Interval,
    stop: CancellationToken,
    last: Option<Instant>,
}

impl std::fmt::Debug for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schedule")
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

impl Schedule {
    pub(super) fn new(
        mut committed: watch::Receiver<u64>,
        nudge: Nudge,
        stop: CancellationToken,
    ) -> Self {
        committed.mark_unchanged();
        let mut tick = tokio::time::interval_at(Instant::now() + TICK, TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            committed,
            nudge,
            tick,
            stop,
            last: None,
        }
    }

    /// Resolves when the next pass is to start; false once the daemon stops.
    pub(super) async fn next(&mut self) -> bool {
        tokio::select! {
            biased;
            () = self.stop.cancelled() => return false,
            changed = self.committed.changed() => {
                if changed.is_err() {
                    return false;
                }
            }
            () = self.nudge.nudged() => {}
            _ = self.tick.tick() => {}
        }
        if let Some(last) = self.last {
            tokio::select! {
                () = self.stop.cancelled() => return false,
                () = tokio::time::sleep_until(last + PASS_EVERY) => {}
            }
        }
        // The pass reads after this, so it takes in every commit until now.
        self.committed.mark_unchanged();
        self.last = Some(Instant::now());
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::watch;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    use super::Schedule;
    use crate::testing::paused;
    use crate::views::Nudge;

    /// When each of the first `passes` passes starts, in ms from the schedule's making, with
    /// `calls` run alongside to call for them.
    async fn passes_at(
        passes: usize,
        calls: impl AsyncFnOnce(watch::Sender<u64>, Nudge),
    ) -> Vec<u128> {
        let (commit, committed) = watch::channel(0);
        let nudge = Nudge::default();
        let stop = CancellationToken::new();
        let mut schedule = Schedule::new(committed, nudge.clone(), stop.clone());
        let start = Instant::now();
        let counting = async {
            let mut at = Vec::new();
            while at.len() < passes && schedule.next().await {
                at.push(start.elapsed().as_millis());
            }
            at
        };
        let calling = async {
            // Held to the end: the schedule ends once its sender goes, as the store's does when
            // the daemon stops.
            calls(commit.clone(), nudge).await;
            std::future::pending::<()>().await;
            drop(commit);
        };
        tokio::select! {
            at = counting => at,
            () = calling => Vec::new(),
        }
    }

    async fn after(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    #[test]
    fn passes_at_most_once_every_50ms_however_fast_commits_come() {
        let at = paused().block_on(passes_at(3, async |commit, _| {
            for id in 1..=12 {
                commit.send_replace(id);
                after(10).await;
            }
        }));
        assert_eq!(at, [0, 50, 100]);
    }

    #[test]
    fn passes_on_a_nudge_and_every_30s_with_nothing_else() {
        let at = paused().block_on(passes_at(3, async |_, nudge| {
            after(1_000).await;
            nudge.nudge();
        }));
        assert_eq!(at, [1_000, 30_000, 60_000]);
    }
}
