//! Where a wait on an agent, a shell or a reply stands, judged from what the caller's
//! `/v1/state` shows, so that a wait tells no one more than they can already read.

use std::fmt;

use bazhen_protocol::agents::{ActivitySource, ActivityValue, Agent, AgentState, StateSnapshot};
use bazhen_protocol::ids::{AgentId, MessageId, TerminalId};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::waits::{AgentCondition, ShellCondition, WaitResponse, WaitVerdict};
use bazhen_store::{Sent, TurnAfterMail};

use super::Judged;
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

/// Idle: its harness said itself that a turn ended, nothing sent to it is still on the way, and
/// that turn ended after the last message reached it, with how where it says more. A daemon
/// restart puts a guess over what the harness last said, until its next hook; a parked agent
/// sends none, so an idle it reported before the restart, after its last message, still counts,
/// and the answer says so. Otherwise, why not, for a person.
fn idleness(turn: &TurnAfterMail) -> Result<&'static str, String> {
    match turn.in_flight {
        0 => {}
        1 => return Err("1 message to it on the way".to_owned()),
        n => return Err(format!("{n} messages on the way")),
    }
    let after_mail = |at: Option<u64>| {
        turn.last_settled
            .is_none_or(|settled| at.unwrap_or(0) > settled)
    };
    let restarted = turn.activity.as_ref().is_some_and(|a| {
        a.source == ActivitySource::Heuristic && a.detail.as_deref() == Some(RESTARTED)
    });
    if restarted {
        return match &turn.last_native {
            Some((before, at)) if before.value == ActivityValue::Idle => {
                if after_mail(Some(*at)) {
                    Ok(", as it was when the daemon restarted")
                } else {
                    Err(
                        "the daemon restarted before it reported a turn after its last message"
                            .to_owned(),
                    )
                }
            }
            before => Err(format!(
                "the daemon restarted while it was {}; idle once it reports a turn ended",
                before
                    .as_ref()
                    .map_or("not reporting", |(before, _)| before.value.as_str())
            )),
        };
    }
    let Some(activity) = turn
        .activity
        .as_ref()
        .filter(|a| a.source == ActivitySource::Native)
    else {
        return Err("no turn reported".to_owned());
    };
    if activity.value != ActivityValue::Idle {
        return Err(activity.value.as_str().to_owned());
    }
    if after_mail(turn.activity_at) {
        Ok("")
    } else {
        Err("no turn since its last message".to_owned())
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
            match turn.map_or_else(|| Err("no turn reported".to_owned()), idleness) {
                Ok(how) => met(format!("{label} is idle{how}"), on()),
                Err(why) => pending(format!("{label} is running: {why}"), on()),
            }
        }
        _ if want.as_str() == now.as_str() => met(is, on()),
        _ if now.ended() => never(format!("{is}, and can't be {} now", want.as_str()), on()),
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

#[cfg(test)]
mod tests;
