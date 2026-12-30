//! The daily look for a newer Bazhen: an install asks GitHub once a day for `latest.json`, the small
//! file of the newest release, and keeps what it heard for the page and for doctor. Nothing is
//! downloaded or installed. A checkout never looks, nor does a build between releases, nor one whose
//! human turned it off in Settings.

mod ask;
pub(crate) mod routes;

use std::sync::Arc;
use std::time::Duration;

use bazhen_install::release::Source;
use bazhen_protocol::daemon::InstalledBy;
use bazhen_protocol::latest::{Latest, Released};
use bazhen_protocol::updates::{Looking, NewerVersion, Updates as Doctor};
use bazhen_protocol::views::ThisBazhen;
use bazhen_store::{AppendError, Updates as Kept};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::commands::Commands;
use crate::routes::Shared;

/// How long after its start the daemon first sees whether a look is due, so that a start does nothing
/// else meanwhile.
const FIRST: Duration = Duration::from_mins(1);
/// How often it sees after that. It goes by the clock on the wall, so a computer that slept for a week
/// looks soon after it wakes.
const EVERY: Duration = Duration::from_hours(1);
/// How far from now the last look is once another is due.
const APART: SignedDuration = SignedDuration::from_hours(24);

/// An install that may look: which version it is, who installed it, and what it asks.
#[derive(Debug, Clone)]
pub(crate) struct Install {
    version: Released,
    by: Option<InstalledBy>,
    source: Source,
}

impl Install {
    /// `this`, where it may look; none for a checkout, and for a version that isn't a release's.
    pub(crate) fn of(this: &ThisBazhen) -> Option<Self> {
        let version = Released::parse(&this.version)?;
        (!this.checkout).then(|| Self {
            version,
            by: this.by,
            source: Source::github(),
        })
    }

    #[cfg(test)]
    pub(crate) fn asking(version: &str, by: Option<InstalledBy>, source: Source) -> Self {
        Self {
            version: Released::parse(version).unwrap(),
            by,
            source,
        }
    }
}

/// What the daemon knows of its looks beside what the store keeps.
#[derive(Debug, Default)]
pub(crate) struct Updates {
    /// None where it never looks.
    install: Option<Install>,
    /// None where it can't tell where it runs.
    this: Option<ThisBazhen>,
    /// Told as a look may have become due before its hour.
    changed: Notify,
}

impl Updates {
    pub(crate) fn of(install: Option<Install>) -> Self {
        Self {
            install,
            ..Self::default()
        }
    }

    /// Those of the Bazhen that runs, `this`; it never looks where that isn't known.
    pub(crate) fn by(this: Option<ThisBazhen>) -> Self {
        let install = this.as_ref().and_then(Install::of);
        Self {
            this,
            ..Self::of(install)
        }
    }

    /// The Bazhen that runs.
    pub(crate) fn this(&self) -> Option<&ThisBazhen> {
        self.this.as_ref()
    }

    /// Has the daemon see at once whether a look is due, as its human may just have turned it on.
    pub(crate) fn see(&self) {
        self.changed.notify_one();
    }

    /// Whether it looks, where `kept` says what the switch is.
    fn looking(&self, kept: &Kept) -> Looking {
        match (&self.install, kept.look) {
            (None, _) => Looking::Never,
            (Some(_), false) => Looking::Off,
            (Some(_), true) => Looking::On,
        }
    }

    /// Whether it looks, and the newer version it knows of, with how that is got; none while it doesn't
    /// look.
    pub(crate) fn state<'a>(
        &self,
        kept: &'a Kept,
    ) -> (Looking, Option<(NewerVersion, &'a Latest)>) {
        let looking = self.looking(kept);
        let newer = (looking == Looking::On).then(|| self.heard_newer(kept));
        (looking, newer.flatten())
    }

    /// The version last heard of, where that is offered to who has this one. It is compared each time it
    /// is shown, so that it is gone once this Bazhen is that version.
    fn heard_newer<'a>(&self, kept: &'a Kept) -> Option<(NewerVersion, &'a Latest)> {
        let install = self.install.as_ref()?;
        let (version, latest) = kept.heard.as_ref()?;
        version
            .is_offered_to(install.version)
            .then(|| (NewerVersion::of(*version, install.by), latest))
    }

    /// What doctor says of the looks; nothing where it never looks.
    pub(crate) fn doctor(&self, kept: &Kept) -> Option<Doctor> {
        let (looking, newer) = self.state(kept);
        (looking != Looking::Never).then(|| Doctor {
            looking,
            looked_at: kept.looked_at.map(|at| format!("{at:.3}")),
            newer: newer.map(|(newer, _)| newer),
            failed: kept.failed.clone(),
        })
    }
}

/// Looks once a day until `stop`, which gives up one under way, in the environment of `commands`.
pub(crate) async fn follow(shared: Shared, commands: Arc<Commands>, stop: CancellationToken) {
    let Some(install) = &shared.updates.install else {
        return;
    };
    let (shared, commands) = (&shared, &commands);
    each_hour(&shared.updates.changed, &stop, move || async move {
        if let Err(err) = look(shared, install, commands, Timestamp::now()).await {
            tracing::error!("the look for a newer Bazhen wasn't kept: {err}");
        }
    })
    .await;
}

/// Runs `see` after `FIRST` and each `EVERY` from then on, and at once whenever `changed` is told,
/// until `stop`, which ends one under way.
async fn each_hour<F: Future<Output = ()>>(
    changed: &Notify,
    stop: &CancellationToken,
    mut see: impl FnMut() -> F,
) {
    let mut wait = FIRST;
    loop {
        let due = async {
            // Either is a reason to see.
            let _ = tokio::time::timeout(wait, changed.notified()).await;
            see().await;
        };
        if stop.run_until_cancelled(due).await.is_none() {
            return;
        }
        wait = EVERY;
    }
}

/// Why nothing was kept of a look.
#[derive(Debug, thiserror::Error)]
enum Unkept {
    #[error(transparent)]
    Store(#[from] AppendError),
    #[error(transparent)]
    Closed(#[from] crate::writer::Closed),
}

/// Looks, if at `now` a look is due and wanted, and keeps what came of it. That it began is kept before
/// anything is asked, so one that a stop or a crash cuts short isn't asked again that day.
async fn look(
    shared: &Shared,
    install: &Install,
    commands: &Commands,
    now: Timestamp,
) -> Result<(), Unkept> {
    let begun = shared.store.run(move |store| {
        let kept = store.reads().updates()?;
        let begins = kept.look && is_due(kept.looked_at, now);
        if begins {
            store.write(|w| Ok::<_, AppendError>(w.look_began(now)?))?;
        }
        Ok::<_, AppendError>(begins)
    });
    if !begun.await?? {
        return Ok(());
    }
    let heard = ask::ask(&install.source, commands).await;
    let kept = shared.store.run(move |store| {
        store.write(|w| {
            match &heard {
                Ok(latest) => w.look_heard(latest)?,
                Err(why) => w.look_failed(&why.to_string())?,
            }
            Ok::<_, AppendError>(())
        })
    });
    kept.await??;
    // No event says it.
    shared.hooks.approvals.nudge.nudge();
    Ok(())
}

/// Whether a look is due at `now`, the last having begun at `last`. A last look far in the future is one
/// a clock that was wrong left, which would keep the daemon from looking until then.
fn is_due(last: Option<Timestamp>, now: Timestamp) -> bool {
    last.is_none_or(|last| now.duration_since(last).abs() >= APART)
}

#[cfg(test)]
pub(crate) use ask::tests as testing;
#[cfg(test)]
mod tests;
