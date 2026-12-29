//! Connects this computer to each other one the human turned messages on for, by the `ssh` they
//! pressed it for, and again whenever the line is lost, by the table in `tries.rs`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bazhen_protocol::ids::HostId;
use bazhen_protocol::views::COMPUTERS;
use bazhen_store::ComputerLink;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, sleep_until};
use tokio_util::sync::CancellationToken;

use super::line::{Side, serve};
use super::tries::How;
use super::{Over, ssh, told};
use crate::env::Env;
use crate::routes::Shared;

/// How often it is looked at whether the human has Settings open, and whether this computer slept.
const LOOKS_EVERY: Duration = Duration::from_secs(5);
/// By how much more than this daemon's own clock the wall's moved where this computer slept.
const SLEPT: Duration = Duration::from_secs(30);
/// How long an ssh whose line ended may take to end before another is started beside it: it ends by
/// itself in less.
const ENDS_WITHIN: Duration = Duration::from_secs(20);

/// Tells when this computer slept: this daemon's own clock stands still then, and the wall's doesn't.
#[derive(Debug)]
struct Clocks {
    ours: Instant,
    walls: SystemTime,
}

impl Clocks {
    /// Whether it slept since this was last asked.
    fn slept(&mut self, ours: Instant, walls: SystemTime) -> bool {
        let ran = ours.saturating_duration_since(self.ours);
        let passed = walls.duration_since(self.walls).unwrap_or_default();
        *self = Self { ours, walls };
        passed > ran + SLEPT
    }
}

/// Whether it slept where this daemon's own clock went on by `ours` seconds and the wall's by
/// `walls`.
#[cfg(test)]
pub(super) fn slept_for(ours: u64, walls: u64) -> bool {
    let (at, wall) = (Instant::now(), SystemTime::UNIX_EPOCH);
    let mut clocks = Clocks {
        ours: at,
        walls: wall,
    };
    clocks.slept(
        at + Duration::from_secs(ours),
        wall + Duration::from_secs(walls),
    )
}

/// The computers that are dialled, each by the `ssh` that reaches it.
type Dialling = HashMap<HostId, (String, CancellationToken)>;

/// The environment ssh is given, as agents get it now.
pub(crate) type EnvNow = Arc<dyn Fn() -> Env + Send + Sync>;

/// Keeps a line to each computer the human connected, each ssh in the environment `env` gives as it
/// starts, until `stop`.
pub(crate) async fn follow(shared: Shared, env: EnvNow, stop: CancellationToken) {
    let mut tasks = JoinSet::new();
    let mut dialling = Dialling::new();
    let (tell, looks) = watch::channel(false);
    let mut clocks = Clocks {
        ours: Instant::now(),
        walls: SystemTime::now(),
    };
    let mut tick = tokio::time::interval(LOOKS_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut called = shared.live.now().computer_name.clone();
    let mut changes = shared.lines.changes();
    loop {
        let calls = shared.live.now().computer_name.clone();
        if calls != called {
            called = calls;
            // Each other computer is told this one's name as a line begins.
            shared.lines.end_all(Over::Anew);
        }
        let settled = settle(&shared, &mut dialling).await;
        let is_settled = settled.is_ok();
        match settled {
            Ok(new) => {
                for (link, over) in new {
                    let (shared, env, looks) = (shared.clone(), Arc::clone(&env), looks.clone());
                    tasks.spawn(async move {
                        tokio::select! {
                            biased;
                            () = over.cancelled() => {}
                            () = keep(&shared, &env, &link, looks, &over) => {}
                        }
                    });
                }
            }
            Err(err) => tracing::error!("bazhen: the other computers can't be read: {err}"),
        }
        loop {
            tokio::select! {
                () = stop.cancelled() => return,
                () = shared.lines.to_settle() => break,
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
                // Nothing the views follow says that a line came or went, or how a try did.
                Ok(()) = changes.changed() => shared.hooks.approvals.nudge.nudge(),
                _ = tick.tick() => {
                    let now = Instant::now();
                    let is_looked_at = shared.views.is_open(COMPUTERS) && shared.presence.seen(now);
                    tell.send_if_modified(|looks| std::mem::replace(looks, is_looked_at) != is_looked_at);
                    if clocks.slept(now, SystemTime::now()) {
                        shared.lines.woke();
                    }
                    if !is_settled {
                        break;
                    }
                }
            }
        }
    }
}

/// Goes by what the human connected, as it is now: ends what is dialled otherwise, and answers what
/// is to be dialled from now on.
async fn settle(
    shared: &Shared,
    dialling: &mut Dialling,
) -> Result<Vec<(ComputerLink, CancellationToken)>, String> {
    let links = links(shared).await?;
    let these: Vec<HostId> = links.iter().map(|link| link.id.clone()).collect();
    shared.lines.dials_these(&these);
    dialling.retain(|id, (ssh, over)| {
        let link = links.iter().find(|link| link.id == *id);
        let stays = link.is_some_and(|link| link.destination == *ssh);
        if !stays {
            over.cancel();
        }
        if !stays && link.is_some() {
            shared.lines.dials_anew(id);
        }
        stays
    });
    let new = links.into_iter().filter_map(|link| {
        if dialling.contains_key(&link.id) {
            return None;
        }
        let over = CancellationToken::new();
        let dialled = (link.destination.clone(), over.clone());
        dialling.insert(link.id.clone(), dialled);
        Some((link, over))
    });
    Ok(new.collect())
}

async fn links(shared: &Shared) -> Result<Vec<ComputerLink>, String> {
    let store = shared.store.clone();
    let read = move || store.reader()?.reads().computer_links();
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| crate::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}

/// Has a line stand to the computer of `link`, until `over`.
async fn keep(
    shared: &Shared,
    env: &EnvNow,
    link: &ComputerLink,
    mut looks: watch::Receiver<bool>,
    over: &CancellationToken,
) {
    let computer = &link.id;
    loop {
        until_due(shared, computer, &mut looks).await;
        // What is due may be the ssh that took this one's place.
        if !shared.lines.tries(computer, over) {
            return;
        }
        let mut call = match ssh::call(&env(), &link.destination) {
            Err(went) => {
                shared.lines.tried(computer, went, over);
                continue;
            }
            Ok((mut call, says, lines)) => {
                let side = Side::dialling(computer.clone());
                let ended = call.carries(serve(shared, &side, says, lines)).await;
                let by = Instant::now() + ENDS_WITHIN;
                let stood = shared.lines.has_stood(computer);
                let went = call.went(&ended, stood, by).await;
                shared.lines.tried(computer, went.clone(), over);
                if let How::Held(held) = went.0
                    && let Err(err) = told::still_waits(shared, computer.clone(), held).await
                {
                    tracing::error!("bazhen: senders weren't told that a message waits: {err}");
                }
                (call, by)
            }
        };
        call.0.ends(call.1).await;
    }
}

/// Waits until `computer` is to be tried.
async fn until_due(shared: &Shared, computer: &HostId, looks: &mut watch::Receiver<bool>) {
    let mut lines = shared.lines.changes();
    let mut committed = shared.store.committed();
    loop {
        lines.mark_unchanged();
        committed.mark_unchanged();
        let is_looked_at = *looks.borrow_and_update();
        let stands = shared.lines.connected().has(computer);
        let due = if stands {
            shared.lines.needs_no_try(computer);
            None
        } else {
            let waits = waits(shared, computer).await.unwrap_or_else(|err| {
                tracing::error!("bazhen: what waits for {computer} can't be read: {err}");
                false
            });
            shared.lines.due(computer, waits || is_looked_at)
        };
        if due.is_some_and(|due| due <= Instant::now()) {
            return;
        }
        let waiting = async {
            match due {
                Some(due) => sleep_until(due).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = waiting => {}
            _ = lines.changed() => {}
            // While a line stands nothing that is written has it dialled.
            _ = committed.changed(), if !stands => {}
            _ = looks.changed() => {}
        }
    }
}

/// Whether a message waits for `computer`.
async fn waits(shared: &Shared, computer: &HostId) -> Result<bool, String> {
    let (store, computer) = (shared.store.clone(), computer.clone());
    let read = move || {
        Ok(store
            .reader()?
            .reads()
            .away_waits()?
            .contains_key(&computer))
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| crate::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}
