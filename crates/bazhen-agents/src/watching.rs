//! Something awaited, judged again after each commit to the store until it is done or its time is up.

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

/// Where a wait stands: `done` once no later commit can change the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged<T> {
    pub done: bool,
    pub value: T,
}

/// A wait's watch on the store's commits, and when its time is up: every commit after it starts
/// calls for another judgement, however soon after the first it comes.
#[derive(Debug)]
pub struct Watching {
    committed: watch::Receiver<u64>,
    /// What else calls for one; nothing unless [`Watching::also`] says.
    also: Option<watch::Receiver<u64>>,
    deadline: Instant,
}

impl Watching {
    /// A wait of `timeout` from now judged for the first time, with the commits `committed` says
    /// of watched from before the judgement, so one that lands while it is made isn't missed.
    ///
    /// # Errors
    ///
    /// What `judge` failed with.
    pub async fn first<T, E, F, Judging>(
        mut committed: watch::Receiver<u64>,
        timeout: Duration,
        mut judge: F,
    ) -> Result<(Judged<T>, Self), E>
    where
        F: FnMut() -> Judging,
        Judging: Future<Output = Result<Judged<T>, E>>,
    {
        let deadline = Instant::now() + timeout;
        committed.mark_unchanged();
        let first = judge().await?;
        Ok((
            first,
            Self {
                committed,
                also: None,
                deadline,
            },
        ))
    }

    /// This wait, judged again after each change of `also` too. One taken before the first judgement
    /// misses none that comes while it is made.
    #[must_use]
    pub fn also(self, also: watch::Receiver<u64>) -> Self {
        Self {
            also: Some(also),
            ..self
        }
    }

    /// Answers with the first judgement that is done: `first`, else one `judge` makes after a
    /// commit. At the deadline, which no commit moves, it answers with one made then; once the
    /// store's writer is gone, with the last made.
    ///
    /// # Errors
    ///
    /// What `judge` failed with.
    pub async fn until<T, E, F, Judging>(mut self, first: Judged<T>, mut judge: F) -> Result<T, E>
    where
        F: FnMut() -> Judging,
        Judging: Future<Output = Result<Judged<T>, E>>,
    {
        let mut timer = std::pin::pin!(tokio::time::sleep_until(self.deadline));
        let mut last = first;
        while !last.done {
            tokio::select! {
                biased;
                () = &mut timer => return judge().await.map(|judged| judged.value),
                changed = self.committed.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    last = judge().await?;
                }
                () = changed(&mut self.also) => last = judge().await?,
            }
        }
        Ok(last.value)
    }
}

/// Waits for the next change of `also`: forever where there is none to come.
async fn changed(also: &mut Option<watch::Receiver<u64>>) {
    if let Some(also) = also
        && also.changed().await.is_ok()
    {
        return;
    }
    std::future::pending::<()>().await;
}
