//! Connects this computer to each other one the human pressed Connect for, and again whenever the
//! line is lost, by the table in `tries.rs`. Nothing is tried whose entry in `config.toml` isn't,
//! to the letter, what they connected.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bazhen_protocol::ids::HostId;
use bazhen_protocol::mail_events::AwayRefused;
use bazhen_protocol::names::ComputerName;
use bazhen_protocol::views::COMPUTERS;
use bazhen_store::ComputerLink;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, sleep_until};
use tokio_util::sync::CancellationToken;

use super::line::{Side, serve};
use super::tries::How;
use super::{Over, ssh, told};
use crate::config::{NamedComputer, NamedComputers};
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

/// The computers that are dialled, each by its entry as the human connected it.
type Dialling = HashMap<String, (NamedComputer, CancellationToken)>;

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
        let mut is_settled = false;
        match settle(&shared, &mut dialling).await {
            Ok((new, is_whole)) => {
                is_settled = is_whole;
                for (entry, over) in new {
                    let (shared, env, looks) = (shared.clone(), Arc::clone(&env), looks.clone());
                    tasks.spawn(async move {
                        tokio::select! {
                            () = over.cancelled() => {}
                            () = keep(&shared, &env, &entry, looks) => {}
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

/// Whether `named` holds the entry of `link`, to the letter.
fn is_as_connected(link: &ComputerLink, named: &NamedComputers) -> bool {
    let entry = named.named.get(link.name.as_str());
    matches!(entry, Some(Ok(entry)) if entry.ssh == link.destination)
}

/// Whether the human took the entry of `link` out of the file: not where it only can't be used, nor
/// where the table can't all be read, which may be why it isn't found.
fn is_taken_out(link: &ComputerLink, named: &NamedComputers) -> bool {
    let is = |name: &String| name.eq_ignore_ascii_case(link.name.as_str());
    named.problem.is_none() && !named.named.keys().any(is)
}

/// Goes by the entries and what the human connected, as both are now: disconnects each whose entry
/// was taken out, ends what is dialled otherwise than they connected it, and answers what is to be
/// dialled from now on, and whether each that was taken out could be disconnected.
async fn settle(
    shared: &Shared,
    dialling: &mut Dialling,
) -> Result<(Vec<(NamedComputer, CancellationToken)>, bool), String> {
    // Read before the entries: one is there before the human can connect it.
    let mut links = links(shared).await?;
    let now = shared.live.now();
    let mut is_whole = true;
    if now.found {
        for link in links.extract_if(.., |link| is_taken_out(link, &now.computers)) {
            if let Err(err) = disconnect(shared, &link.name, AwayRefused::Removed).await {
                tracing::error!("bazhen: {} can't be disconnected: {err}", link.name);
                is_whole = false;
            }
        }
    }
    let on: Vec<NamedComputer> = links
        .iter()
        .filter(|link| is_as_connected(link, &now.computers))
        .map(|link| NamedComputer {
            name: link.name.clone(),
            ssh: link.destination.clone(),
        })
        .collect();
    dialling.retain(|_, (entry, over)| {
        let stays = on.contains(entry);
        if !stays {
            over.cancel();
        }
        stays
    });
    let these: Vec<_> = links
        .into_iter()
        .map(|link| {
            let is_on = on.iter().any(|entry| entry.name == link.name);
            (link.name, link.computer, is_on)
        })
        .collect();
    shared.lines.dials_these(&these);
    let new = on.into_iter().filter_map(|entry| {
        let name = entry.name.as_str().to_owned();
        if dialling.contains_key(&name) {
            return None;
        }
        let over = CancellationToken::new();
        dialling.insert(name, (entry.clone(), over.clone()));
        Some((entry, over))
    });
    Ok((new.collect(), is_whole))
}

async fn links(shared: &Shared) -> Result<Vec<ComputerLink>, String> {
    let store = shared.store.clone();
    let read = move || Ok(store.reader()?.reads().computers()?.links);
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| crate::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}

/// Takes back that the human connected `name`: what waits for that computer is given up, for `why`,
/// and its line ends. Answers whether it was connected.
///
/// # Errors
///
/// The store's, in words.
pub(super) async fn disconnect(
    shared: &Shared,
    name: &ComputerName,
    why: AwayRefused,
) -> Result<bool, String> {
    let of = name.clone();
    let left = told::giving_up(shared, why, move |w| {
        let computers = w.reads().computers()?;
        let link = computers.links.iter().find(|link| link.name.is(&of));
        let computer = link.and_then(|link| link.computer.clone());
        let others = |id: &HostId| {
            let mut links = computers.links.iter();
            links.any(|link| !link.name.is(&of) && link.computer.as_ref() == Some(id))
        };
        // One the human connected by another name too keeps its line.
        let left = computer.filter(|id| !others(id));
        Ok(match w.disconnect_computer(&of, why)? {
            None => (None, Vec::new()),
            Some(gave_up) => (Some(left), gave_up),
        })
    })
    .await?;
    if let Some(Some(computer)) = &left {
        shared.lines.end(computer, Over::Disconnected);
    }
    shared.lines.settle();
    Ok(left.is_some())
}

/// Has a line stand to the computer of `entry`, for as long as this is awaited.
async fn keep(
    shared: &Shared,
    env: &EnvNow,
    entry: &NamedComputer,
    mut looks: watch::Receiver<bool>,
) {
    let name = &entry.name;
    loop {
        let computer = until_due(shared, name, &mut looks).await;
        shared.lines.tries(name);
        let mut call = match ssh::call(&env(), &entry.ssh) {
            Err(went) => {
                shared.lines.tried(name, went);
                continue;
            }
            Ok((mut call, says, lines)) => {
                let side = Side::dialling(name.clone());
                let ended = call.carries(serve(shared, &side, says, lines)).await;
                let by = Instant::now() + ENDS_WITHIN;
                let went = call.went(&ended, shared.lines.has_stood(name), by).await;
                shared.lines.tried(name, went.clone());
                if let (How::Held(held), Some(computer)) = (went.0, computer)
                    && let Err(err) = told::still_waits(shared, computer, held).await
                {
                    tracing::error!("bazhen: senders weren't told that a message waits: {err}");
                }
                (call, by)
            }
        };
        call.0.ends(call.1).await;
    }
}

/// Waits until the computer `name` is to be tried; answers which one it is, where one answered there.
async fn until_due(
    shared: &Shared,
    name: &ComputerName,
    looks: &mut watch::Receiver<bool>,
) -> Option<HostId> {
    let mut lines = shared.lines.changes();
    let mut committed = shared.store.committed();
    loop {
        lines.mark_unchanged();
        committed.mark_unchanged();
        let is_looked_at = *looks.borrow_and_update();
        let (computer, waits) = match leads(shared, name).await {
            Ok(leads) => leads,
            Err(err) => {
                tracing::error!("bazhen: what waits for {name} can't be read: {err}");
                (None, false)
            }
        };
        shared.lines.leads_to(name, computer.clone());
        let connected = shared.lines.connected();
        let stands = computer.as_ref().is_some_and(|id| connected.has(id));
        let due = if stands {
            shared.lines.needs_no_try(name);
            None
        } else {
            shared.lines.due(name, waits || is_looked_at)
        };
        if due.is_some_and(|due| due <= Instant::now()) {
            return computer;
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

/// The computer that answers at the link `name`, where one has, and whether a message waits for it.
async fn leads(shared: &Shared, name: &ComputerName) -> Result<(Option<HostId>, bool), String> {
    let (store, name) = (shared.store.clone(), name.clone());
    let read = move || {
        let reader = store.reader()?;
        let links = reader.reads().computers()?.links;
        let link = links.into_iter().find(|link| link.name.is(&name));
        let Some(computer) = link.and_then(|link| link.computer) else {
            return Ok((None, false));
        };
        let waits = reader.reads().away_waits()?.contains_key(&computer);
        Ok((Some(computer), waits))
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|err| crate::joined::said(&err))?
        .map_err(|err: rusqlite::Error| err.to_string())
}
