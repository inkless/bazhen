//! What Bazhen tells the sender of a message that another computer didn't take, or doesn't have yet.
//! None of it is that computer's own words, or ssh's: whoever is there could have written them, and
//! ssh's name a host.

use bazhen_protocol::ids::{HostId, MessageId};
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::mail_events::AwayRefused;
use bazhen_store::{AppendError, Writer as StoreWriter};

use super::AwayShared;
use bazhen_agents::agents::Agents;
use bazhen_agents::mail::{Queued, Sending, bazhen, queue};

/// How old a message is that waits on, before its sender is told so: what sent a younger one still
/// waits to say it.
const TOLD_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_secs(5);

/// Tells the sender of `id` what `words` makes of who it was to. One that takes no more mail isn't
/// told.
fn tell(
    w: &StoreWriter<'_>,
    agents: &Agents,
    id: &MessageId,
    words: impl FnOnce(&bazhen_store::AwaySent) -> String,
    fresh: &mut Vec<Queued>,
) -> Result<(), Sending> {
    let Some(sent) = w.reads().away_sent(id)? else {
        return Ok(());
    };
    let (to, on) = (&sent.to, &sent.on);
    let note = format!(
        "Your message {id} to {to} on the computer {on} {}",
        words(&sent)
    );
    match queue(w, agents.harnesses(), &sent.from, bazhen(&note), fresh) {
        Ok(_) | Err(Sending::Gone { .. } | Sending::NoAgent(_) | Sending::Remote(_)) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Tells the sender of `id` that it wasn't taken, or was given up here, and `why`.
pub(super) fn refused(
    w: &StoreWriter<'_>,
    agents: &Agents,
    id: &MessageId,
    why: AwayRefused,
    fresh: &mut Vec<Queued>,
) -> Result<(), Sending> {
    let words = |sent: &bazhen_store::AwaySent| {
        let reason = why.why(sent.to.as_str(), &sent.on);
        if why.given_up() {
            format!("was given up: {reason}. It may still have arrived.")
        } else {
            format!("didn't arrive: {reason}.")
        }
    };
    tell(w, agents, id, words, fresh)
}

/// Has the store give up messages as `leave` does, as the human turned messages with their computer
/// off, and tells each one's sender in the same write; what `leave` answered.
///
/// # Errors
///
/// The store's, in words.
pub async fn giving_up<T: Send + 'static>(
    shared: &AwayShared,
    leave: impl FnOnce(&StoreWriter<'_>) -> Result<(T, Vec<MessageId>), AppendError> + Send + 'static,
) -> Result<T, String> {
    let agents = shared.agents.clone().ok_or("this daemon runs no agents")?;
    let done = shared
        .store
        .run(move |store| {
            let mut fresh = Vec::new();
            let answered = store.write_durable(|w| {
                let (answer, gave_up) = leave(w).map_err(Sending::from)?;
                for id in &gave_up {
                    refused(w, &agents, id, AwayRefused::Disconnected, &mut fresh)?;
                }
                Ok::<_, Sending>(answer)
            })?;
            agents.hand(fresh);
            Ok::<_, Sending>(answered)
        })
        .await
        .map_err(|err| err.to_string())?;
    done.map_err(|err| err.to_string())
}

/// Tells each sender once that its message to `computer` still waits, where only the human can have
/// it go on.
///
/// # Errors
///
/// The store's, in words.
pub(super) async fn still_waits(
    shared: &AwayShared,
    computer: HostId,
    held: AwayHeld,
) -> Result<(), String> {
    let is_told = matches!(
        held,
        AwayHeld::NotLetIn
            | AwayHeld::HostUnknown
            | AwayHeld::OlderHere
            | AwayHeld::OlderThere
            | AwayHeld::AnotherComputer
    );
    if !is_told {
        return Ok(());
    }
    let agents = shared.agents.clone().ok_or("this daemon runs no agents")?;
    let before = super::written(jiff::Timestamp::now() - TOLD_AFTER);
    let done = shared
        .store
        .run(move |store| {
            let mut fresh = Vec::new();
            store.write(|w| {
                for id in w.away_to_tell(&computer, &before)? {
                    let words = |sent: &bazhen_store::AwaySent| {
                        format!("still waits here: {}", held.why(&sent.on))
                    };
                    tell(w, &agents, &id, words, &mut fresh)?;
                }
                Ok::<_, Sending>(())
            })?;
            agents.hand(fresh);
            Ok::<_, Sending>(())
        })
        .await
        .map_err(|err| err.to_string())?;
    done.map_err(|err| err.to_string())
}
