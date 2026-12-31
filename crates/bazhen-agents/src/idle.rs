//! Whether an agent is idle, by its turn against the mail it was given.

use bazhen_protocol::agents::{Activity, ActivitySource, ActivityValue};
use bazhen_store::TurnAfterMail;

use crate::hooks::RESTARTED;

/// Why an agent isn't idle, for a person.
pub enum NotIdle {
    Yet(String),
    /// It stopped short of the end of its turn, and nothing but a message has it go on.
    Stopped(String),
}

/// Why may hold its harness's words: this shows only how long it is.
impl std::fmt::Debug for NotIdle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, why) = match self {
            Self::Yet(why) => ("Yet", why),
            Self::Stopped(why) => ("Stopped", why),
        };
        f.debug_tuple(name).field(&why.len()).finish()
    }
}

/// Why an agent whose harness reported `activity`, and no turn since, goes on no more by itself;
/// none for one that may.
pub(crate) fn stopped(activity: &Activity) -> Option<String> {
    let (why, more) = match activity.value {
        ActivityValue::Failed => (
            "its turn failed",
            activity
                .detail
                .as_ref()
                .map(|detail| format!(" ({detail})")),
        ),
        ActivityValue::Limited => (
            "its limit is used up",
            activity.resets_at.as_ref().map(|at| format!(" until {at}")),
        ),
        _ => return None,
    };
    Some(format!("{why}{}", more.unwrap_or_default()))
}

/// Idle: its harness said itself that a turn ended, nothing sent to it is still on the way, and
/// that turn ended after the last message reached it, with how where it says more. A daemon
/// restart puts a guess over what the harness last said, until its next hook; a parked agent
/// sends none, so an idle it reported before the restart, after its last message, still counts,
/// and the answer says so; a guess of idle is itself that judgement, which stands whatever its
/// subagents report after it. Otherwise, why not: a turn that failed or was cut off by a limit
/// counts as one that ended does, only after its last message.
///
/// # Errors
///
/// [`NotIdle`]: why it isn't.
pub fn idleness(turn: &TurnAfterMail) -> Result<&'static str, NotIdle> {
    let yet = |why: &str| Err(NotIdle::Yet(why.to_owned()));
    match turn.in_flight {
        0 => {}
        1 => return yet("1 message to it on the way"),
        n => return yet(&format!("{n} messages on the way")),
    }
    let after_mail = |at: Option<u64>| {
        turn.last_settled
            .is_none_or(|settled| at.unwrap_or(0) > settled)
    };
    let guess = turn.activity.as_ref().filter(|a| {
        a.source == ActivitySource::Heuristic && a.detail.as_deref() == Some(RESTARTED)
    });
    if let Some(guess) = guess {
        let kept = ", as it was when the daemon restarted";
        if guess.value == ActivityValue::Idle && after_mail(turn.activity_at) {
            return Ok(kept);
        }
        let Some((before, at)) = &turn.last_native else {
            return yet(
                "the daemon restarted while it was not reporting; idle once it reports a turn ended",
            );
        };
        let stopped = stopped(before);
        if before.value != ActivityValue::Idle && stopped.is_none() {
            return yet(&format!(
                "the daemon restarted while it was {}; idle once it reports a turn ended",
                before.value.as_str()
            ));
        }
        if !after_mail(Some(*at)) {
            return yet("the daemon restarted before it reported a turn after its last message");
        }
        return match stopped {
            Some(why) => Err(NotIdle::Stopped(why)),
            None => Ok(kept),
        };
    }
    let Some(activity) = turn
        .activity
        .as_ref()
        .filter(|a| a.source == ActivitySource::Native)
    else {
        return yet("no turn reported");
    };
    let stopped = stopped(activity);
    if activity.value != ActivityValue::Idle && stopped.is_none() {
        return yet(activity.value.as_str());
    }
    if !after_mail(turn.activity_at) {
        return yet("no turn since its last message");
    }
    match stopped {
        Some(why) => Err(NotIdle::Stopped(why)),
        None => Ok(""),
    }
}

/// Whether an agent whose turn stands so is idle, as a wait for it to be judges.
pub(crate) fn was_idle(turn: &TurnAfterMail) -> bool {
    idleness(turn).is_ok()
}
