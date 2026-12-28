//! Where a wait on an agent, a shell or a reply stands, judged from what the caller's
//! `/v1/state` shows, so that a wait tells no one more than they can already read.

use std::fmt;

use bazhen_protocol::agents::{
    Activity, ActivitySource, ActivityValue, Agent, AgentState, StateSnapshot,
};
use bazhen_protocol::ids::{AgentId, MessageId, TerminalId};
use bazhen_protocol::mail::{AwayHeld, MailboxState};
use bazhen_protocol::mail_events::{AwayRefused, AwayState};
use bazhen_protocol::waits::{AgentCondition, ShellCondition, WaitResponse, WaitVerdict};
use bazhen_store::{AwaySent, Sent, TurnAfterMail};

use super::Judged;
use crate::away::Connected;
use crate::hooks::RESTARTED;

/// A target the caller can't read, refused at a wait's first judgement as a 404.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unknown {
    Agent(AgentId),
    Shell(TerminalId),
    Message(MessageId),
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Agent(id) => write!(f, "no agent {id}"),
            Self::Shell(id) => write!(f, "no shell {id}"),
            Self::Message(id) => write!(f, "no message {id}"),
        }
    }
}

/// A judgement, or the target it can't read.
pub(crate) type Judgement = Result<Judged<WaitResponse>, Unknown>;

/// What a response is on, besides its verdict and what it says.
#[derive(Default)]
struct On {
    agent: Option<Agent>,
    shell: Option<bazhen_protocol::shells::Shell>,
    reply_id: Option<MessageId>,
}

fn judged(done: bool, verdict: WaitVerdict, said: String, on: On) -> Judged<WaitResponse> {
    Judged {
        done,
        value: WaitResponse {
            verdict,
            said,
            agent: on.agent,
            shell: on.shell,
            reply_id: on.reply_id,
        },
    }
}

fn met(said: String, on: On) -> Judged<WaitResponse> {
    judged(true, WaitVerdict::Met, said, on)
}

fn never(said: String, on: On) -> Judged<WaitResponse> {
    judged(true, WaitVerdict::Never, said, on)
}

fn pending(said: String, on: On) -> Judged<WaitResponse> {
    judged(false, WaitVerdict::Pending, said, on)
}

/// A name with its id, or the id alone where there is no name.
fn named(name: Option<&str>, id: &str) -> String {
    match name {
        Some(name) if !name.is_empty() => format!("{name} ({id})"),
        _ => id.to_owned(),
    }
}

/// What was there when the wait began is gone now, as a closed shell leaves `/v1/state`.
fn gone(id: &str, want: &str) -> Judged<WaitResponse> {
    if want == "ended" {
        met(format!("{id} is gone"), On::default())
    } else {
        never(
            format!("{id} is gone, and can't be {want} now"),
            On::default(),
        )
    }
}

/// Why an agent isn't idle, for a person.
enum NotIdle {
    Yet(String),
    /// It stopped short of the end of its turn, and nothing but a message has it go on.
    Stopped(String),
}

/// Why an agent whose harness reported `activity`, and no turn since, goes on no more by itself;
/// none for one that may.
fn stopped(activity: &Activity) -> Option<String> {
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
fn idleness(turn: &TurnAfterMail) -> Result<&'static str, NotIdle> {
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

/// The agent `id` as `want` asks, read from `view`; `turn` is its turn against its mail, which
/// only `idle` reads. One not in the view is unknown at the first judgement, and gone after.
pub(crate) fn agent(
    view: &StateSnapshot,
    id: &AgentId,
    want: AgentCondition,
    first: bool,
    turn: Option<&TurnAfterMail>,
) -> Judgement {
    let Some(agent) = view.agents.iter().find(|a| &a.id == id) else {
        return if first {
            Err(Unknown::Agent(id.clone()))
        } else {
            Ok(gone(id.as_str(), want.as_str()))
        };
    };
    let label = named(Some(&agent.name), agent.id.as_str());
    let now = agent.state;
    let on = || On {
        agent: Some(agent.clone()),
        ..On::default()
    };
    let is = format!("{label} is {}", now.as_str());
    Ok(match want {
        AgentCondition::Ended if now.ended() => met(is, on()),
        AgentCondition::Ended => pending(is, on()),
        AgentCondition::Ready if now == AgentState::Running => {
            met(format!("{label} is ready"), on())
        }
        AgentCondition::Idle if now == AgentState::Running => {
            let unreported = || Err(NotIdle::Yet("no turn reported".to_owned()));
            match turn.map_or_else(unreported, idleness) {
                Ok(how) => met(format!("{label} is idle{how}"), on()),
                Err(NotIdle::Yet(why)) => pending(format!("{label} is running: {why}"), on()),
                Err(NotIdle::Stopped(why)) => never(
                    format!("{label} can't be idle until it is sent a message: {why}"),
                    on(),
                ),
            }
        }
        _ if want.as_str() == now.as_str() => met(is, on()),
        _ if now.ended() => never(format!("{is}, and can't be {} now", want.as_str()), on()),
        AgentCondition::Idle | AgentCondition::Ready | AgentCondition::Running
            if matches!(now, AgentState::Exited | AgentState::Lost) =>
        {
            let until = format!("can't be {} until it is started again", want.as_str());
            never(format!("{is}, and {until}"), on())
        }
        _ => pending(is, on()),
    })
}

/// The shell `id` as `want` asks, read from `view`.
pub(crate) fn shell(
    view: &StateSnapshot,
    id: &TerminalId,
    want: ShellCondition,
    first: bool,
) -> Judgement {
    let Some(shell) = view.shells.iter().find(|s| &s.id == id) else {
        return if first {
            Err(Unknown::Shell(id.clone()))
        } else {
            Ok(gone(id.as_str(), want.as_str()))
        };
    };
    let label = named(shell.name.as_deref(), shell.id.as_str());
    let now = shell.state;
    let on = On {
        shell: Some(shell.clone()),
        ..On::default()
    };
    let is = format!("{label} is {}", now.as_str());
    let reached = match want {
        ShellCondition::Ended => now.ended(),
        _ => want.as_str() == now.as_str(),
    };
    Ok(if reached {
        met(is, on)
    } else if now.ended() {
        never(format!("{is}, and can't be {} now", want.as_str()), on)
    } else {
        pending(is, on)
    })
}

/// The reply to the message `id`, as `sent` reads it, with its recipient as `view` shows it: the
/// first message the recipient queued back to its sender after it reached the recipient.
pub(crate) fn reply(view: &StateSnapshot, id: &MessageId, sent: Option<&Sent>) -> Judgement {
    let Some(sent) = sent else {
        return Err(Unknown::Message(id.clone()));
    };
    let agent = view.agents.iter().find(|a| a.id.as_str() == sent.to);
    let label = agent.map_or_else(
        || sent.to.clone(),
        |agent| named(Some(&agent.name), agent.id.as_str()),
    );
    let on = || On {
        agent: agent.cloned(),
        ..On::default()
    };
    if let Some(reply) = &sent.reply {
        let on = On {
            reply_id: MessageId::parse(reply),
            ..on()
        };
        return Ok(met(format!("{label} replied"), on));
    }
    if sent.state == MailboxState::Undeliverable {
        let said = format!("the message to {label} bounced");
        return Ok(judged(true, WaitVerdict::Bounced, said, on()));
    }
    Ok(match agent {
        None => never(format!("{label} is gone"), On::default()),
        Some(agent) if agent.state.ended() => never(
            format!("{label} is {}, and can't reply now", agent.state.as_str()),
            on(),
        ),
        Some(agent)
            if sent.state == MailboxState::Queued
                && matches!(agent.state, AgentState::Exited | AgentState::Lost) =>
        {
            let is = agent.state.as_str();
            pending(
                format!("{label} is {is}, and gets the message once it is started again"),
                on(),
            )
        }
        Some(_) => pending(format!("{label} hasn't replied"), on()),
    })
}

/// The `reply` to a message `sent` to an agent of another computer, with the computers connected as
/// they were before both were read, so an agent that answered and closed since has its answer here.
pub(crate) fn away_reply(
    sent: &AwaySent,
    reply: Option<&MessageId>,
    connected: &Connected,
) -> Judged<WaitResponse> {
    let (to, on) = (sent.called(), &sent.on);
    let label = format!("{to} on {}", on.as_str());
    let away = !connected.has(&sent.computer);
    if let Some(reply) = reply {
        let on = On {
            reply_id: Some(reply.clone()),
            ..On::default()
        };
        return met(format!("{label} replied"), on);
    }
    let bounced = |said| judged(true, WaitVerdict::Bounced, said, On::default());
    match sent.state {
        AwayState::Refused => {
            let why = sent
                .refused
                .map(|why| format!(": {}", why.why(to.as_str(), on)));
            let why = why.unwrap_or_default();
            let given_up = sent.refused.is_some_and(AwayRefused::given_up);
            let end = if given_up {
                "was given up"
            } else {
                "wasn't taken"
            };
            bounced(format!("the message to {label} {end}{why}"))
        }
        AwayState::Gone => bounced(format!("the message to {label} bounced")),
        AwayState::Waiting if away => {
            let held = connected.held(&sent.computer);
            let why = held.unwrap_or(AwayHeld::Unreachable).reason(on);
            pending(
                format!("the message to {label} waits here: {why}"),
                On::default(),
            )
        }
        AwayState::Waiting => pending(
            format!("the message is on its way to {label}"),
            On::default(),
        ),
        AwayState::Arrived | AwayState::Read | AwayState::Delivered => {
            let agent = sent.agent.as_ref();
            if agent.is_some_and(|agent| connected.lacks(&sent.computer, &agent.id)) {
                return never(
                    format!("{label} is closed, and can't reply now"),
                    On::default(),
                );
            }
            let out = if away {
                ", and that computer can't be reached now"
            } else {
                ""
            };
            pending(format!("{label} hasn't replied{out}"), On::default())
        }
    }
}

#[cfg(test)]
mod tests;
