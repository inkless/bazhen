use bazhen_protocol::agents::{Activity, ActivitySource, ActivityValue, AgentState, StateSnapshot};
use bazhen_protocol::away::AwayAgent;
use bazhen_protocol::ids::{AgentId, HostId, MessageId, TerminalId};
use bazhen_protocol::mail::MailboxState;
use bazhen_protocol::mail_events::{AwayRefused, AwayState};
use bazhen_protocol::names::{AgentName, AgentRef, ComputerName};
use bazhen_protocol::shells::TerminalState;
use bazhen_protocol::waits::{AgentCondition, ShellCondition, WaitVerdict};
use bazhen_store::{AwaySent, Sent, TurnAfterMail};
use serde_json::json;

use super::{Judged, Judgement, Unknown, agent, away_reply, reply, shell};
use crate::away::Connected;

const AGENT: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const SHELL: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const MESSAGE: &str = "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const REPLY: &str = "msg_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d";

const ENV: &str = "env_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/// A snapshot of one running agent named `ada` and one running shell named `build`.
fn view() -> StateSnapshot {
    serde_json::from_value(json!({
        "epoch": "e1", "eventId": 1, "environments": [], "attention": [], "messages": [],
        "agents": [{ "id": AGENT, "name": "ada", "environmentId": ENV, "harness": "codex",
                     "project": "p", "cwd": "/w", "state": "running", "terminalId": null,
                     "generation": null, "externalRef": null, "exit": { "type": "unknown" },
                     "needsRestart": null }],
        "shells": [{ "id": SHELL, "name": "build", "environmentId": ENV, "state": "running",
                     "generation": 0, "cwd": "/w", "linkedAgentId": null, "theme": "light",
                     "attachCommand": null, "commands": [] }],
        "tasks": [],
        "assignments": [],
    }))
    .unwrap()
}

/// What a judgement says: done or not, its verdict and its line; or the target it can't read.
fn said(judged: Judgement) -> Result<(bool, WaitVerdict, String), Unknown> {
    judged.map(|j| (j.done, j.value.verdict, j.value.said))
}

fn ok(done: bool, verdict: WaitVerdict, said: &str) -> (bool, WaitVerdict, String) {
    (done, verdict, said.to_owned())
}

const ADA: &str = "ada (agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d)";

#[test]
fn judges_an_agent_by_its_state_and_one_gone_by_whether_it_was_ever_there() {
    use AgentCondition as C;
    use AgentState as S;
    use WaitVerdict::{Met, Never, Pending};
    let id = AgentId::parse(AGENT).unwrap();
    let at = |state: AgentState, want: AgentCondition| {
        let mut view = view();
        view.agents[0].state = state;
        said(agent(&view, &id, want, true, None))
    };
    let mut empty = view();
    empty.agents.clear();
    let gone = |want, first| said(agent(&empty, &id, want, first, None));
    assert_eq!(
        [
            at(S::Running, C::Ready),
            at(S::Starting, C::Ready),
            at(S::Exited, C::Exited),
            at(S::Failed, C::Ended),
            at(S::Lost, C::Ended),
            at(S::Closed, C::Running),
            at(S::Closing, C::Running),
            gone(C::Running, true),
            gone(C::Ended, false),
            gone(C::Running, false),
        ],
        [
            Ok(ok(true, Met, &format!("{ADA} is ready"))),
            Ok(ok(false, Pending, &format!("{ADA} is starting"))),
            Ok(ok(true, Met, &format!("{ADA} is exited"))),
            Ok(ok(true, Met, &format!("{ADA} is failed"))),
            Ok(ok(false, Pending, &format!("{ADA} is lost"))),
            Ok(ok(
                true,
                Never,
                &format!("{ADA} is closed, and can't be running now")
            )),
            Ok(ok(false, Pending, &format!("{ADA} is closing"))),
            Err(Unknown::Agent(id.clone())),
            Ok(ok(true, Met, &format!("{AGENT} is gone"))),
            Ok(ok(
                true,
                Never,
                &format!("{AGENT} is gone, and can't be running now")
            )),
        ]
    );
}

#[test]
fn judges_an_agent_idle_only_on_its_harness_saying_so_after_its_last_message() {
    use WaitVerdict::{Met, Pending};
    let id = AgentId::parse(AGENT).unwrap();
    let activity = |value, source| Activity {
        value,
        source,
        confidence: 1.0,
        observed_at: "2026-11-16T12:00:00.000Z".to_owned(),
        detail: None,
        resets_at: None,
    };
    let turn = |in_flight, activity, at, settled| TurnAfterMail {
        activity,
        activity_at: at,
        in_flight,
        last_settled: settled,
        last_native: None,
    };
    let idle = || Some(activity(ActivityValue::Idle, ActivitySource::Native));
    let judged = |state: AgentState, turn: Option<TurnAfterMail>| {
        let mut view = view();
        view.agents[0].state = state;
        said(agent(&view, &id, AgentCondition::Idle, true, turn.as_ref()))
    };
    let running = |why: &str| Ok(ok(false, Pending, &format!("{ADA} is running: {why}")));
    assert_eq!(
        [
            judged(AgentState::Running, Some(turn(0, idle(), Some(9), Some(7)))),
            judged(AgentState::Running, Some(turn(0, idle(), Some(9), None))),
            judged(AgentState::Running, Some(turn(1, idle(), Some(9), Some(7)))),
            judged(AgentState::Running, Some(turn(3, idle(), Some(9), Some(7)))),
            judged(AgentState::Running, Some(turn(0, idle(), Some(5), Some(7)))),
            judged(AgentState::Running, Some(turn(0, idle(), Some(7), Some(7)))),
            judged(
                AgentState::Running,
                Some(turn(
                    0,
                    Some(activity(ActivityValue::Idle, ActivitySource::Heuristic)),
                    Some(9),
                    None,
                )),
            ),
            judged(
                AgentState::Running,
                Some(turn(
                    0,
                    Some(activity(ActivityValue::Working, ActivitySource::Native)),
                    Some(9),
                    None,
                )),
            ),
            judged(AgentState::Running, Some(turn(0, None, None, None))),
            judged(AgentState::Starting, Some(turn(0, idle(), Some(9), None))),
        ],
        [
            Ok(ok(true, Met, &format!("{ADA} is idle"))),
            Ok(ok(true, Met, &format!("{ADA} is idle"))),
            running("1 message to it on the way"),
            running("3 messages on the way"),
            running("no turn since its last message"),
            running("no turn since its last message"),
            running("no turn reported"),
            running("working"),
            running("no turn reported"),
            Ok(ok(false, Pending, &format!("{ADA} is starting"))),
        ]
    );
}

#[test]
fn judges_an_agent_the_daemon_restarted_under_idle_on_what_its_harness_said_before_the_restart() {
    use WaitVerdict::{Met, Pending};
    let id = AgentId::parse(AGENT).unwrap();
    let activity = |value, source, detail: Option<&str>| Activity {
        value,
        source,
        confidence: 1.0,
        observed_at: "2026-11-16T12:00:00.000Z".to_owned(),
        detail: detail.map(str::to_owned),
        resets_at: None,
    };
    let guess = || {
        activity(
            ActivityValue::Unknown,
            ActivitySource::Heuristic,
            Some(crate::hooks::RESTARTED),
        )
    };
    let native = |value, at| Some((activity(value, ActivitySource::Native, None), at));
    let judged = |in_flight, before, settled| {
        let turn = TurnAfterMail {
            activity: Some(guess()),
            activity_at: Some(20),
            in_flight,
            last_settled: settled,
            last_native: before,
        };
        said(agent(&view(), &id, AgentCondition::Idle, true, Some(&turn)))
    };
    let running = |why: &str| Ok(ok(false, Pending, &format!("{ADA} is running: {why}")));
    let idle = ActivityValue::Idle;
    assert_eq!(
        [
            judged(0, native(idle, 9), Some(7)),
            judged(0, native(idle, 9), None),
            judged(0, native(idle, 7), Some(7)),
            judged(0, native(ActivityValue::Working, 9), Some(7)),
            judged(0, None, None),
            judged(1, native(idle, 9), Some(7)),
        ],
        [
            Ok(ok(
                true,
                Met,
                &format!("{ADA} is idle, as it was when the daemon restarted")
            )),
            Ok(ok(
                true,
                Met,
                &format!("{ADA} is idle, as it was when the daemon restarted")
            )),
            running("the daemon restarted before it reported a turn after its last message"),
            running("the daemon restarted while it was working; idle once it reports a turn ended"),
            running(
                "the daemon restarted while it was not reporting; idle once it reports a turn ended"
            ),
            running("1 message to it on the way"),
        ]
    );
}

#[test]
fn judges_an_agent_a_restart_marked_idle_by_the_mark_past_a_subagents_word_unless_a_message_came() {
    let id = AgentId::parse(AGENT).unwrap();
    let activity = |value, source, detail: &str| Activity {
        value,
        source,
        confidence: 1.0,
        observed_at: "2026-11-16T12:00:00.000Z".to_owned(),
        detail: Some(detail.to_owned()),
        resets_at: None,
    };
    let judged = |marked, settled| {
        let turn = TurnAfterMail {
            activity: Some(activity(
                marked,
                ActivitySource::Heuristic,
                crate::hooks::RESTARTED,
            )),
            activity_at: Some(20),
            in_flight: 0,
            last_settled: Some(settled),
            last_native: Some((
                activity(
                    ActivityValue::Working,
                    ActivitySource::Native,
                    "subagent running",
                ),
                19,
            )),
        };
        said(agent(&view(), &id, AgentCondition::Idle, true, Some(&turn)))
    };
    let was_working = format!(
        "{ADA} is running: the daemon restarted while it was working; idle once it reports a turn ended"
    );
    let pending = Ok(ok(false, WaitVerdict::Pending, &was_working));
    assert_eq!(
        [
            judged(ActivityValue::Idle, 7),
            judged(ActivityValue::Idle, 21),
            judged(ActivityValue::Unknown, 7),
        ],
        [
            Ok(ok(
                true,
                WaitVerdict::Met,
                &format!("{ADA} is idle, as it was when the daemon restarted")
            )),
            pending.clone(),
            pending,
        ]
    );
}

#[test]
fn judges_a_shell_by_its_state_and_one_gone_by_whether_it_was_ever_there() {
    use ShellCondition as C;
    use TerminalState as S;
    use WaitVerdict::{Met, Never, Pending};
    let id = TerminalId::parse(SHELL).unwrap();
    let at = |state: TerminalState, want: ShellCondition| {
        let mut view = view();
        view.shells[0].state = state;
        said(shell(&view, &id, want, true))
    };
    let mut empty = view();
    empty.shells.clear();
    let gone = |want, first| said(shell(&empty, &id, want, first));
    let build = format!("build ({SHELL})");
    assert_eq!(
        [
            at(S::Running, C::Running),
            at(S::Closed, C::Ended),
            at(S::Creating, C::Running),
            at(S::Failed, C::Running),
            at(S::Exited, C::Ended),
            gone(C::Ended, true),
            gone(C::Ended, false),
            gone(C::Running, false),
        ],
        [
            Ok(ok(true, Met, &format!("{build} is running"))),
            Ok(ok(true, Met, &format!("{build} is closed"))),
            Ok(ok(false, Pending, &format!("{build} is creating"))),
            Ok(ok(
                true,
                Never,
                &format!("{build} is failed, and can't be running now")
            )),
            Ok(ok(false, Pending, &format!("{build} is exited"))),
            Err(Unknown::Shell(id.clone())),
            Ok(ok(true, Met, &format!("{SHELL} is gone"))),
            Ok(ok(
                true,
                Never,
                &format!("{SHELL} is gone, and can't be running now")
            )),
        ]
    );
}

#[test]
fn says_a_message_still_queued_for_an_ended_recipient_waits_for_its_next_start() {
    let id = MessageId::parse(MESSAGE).unwrap();
    let said_of = |recipient, state| {
        let mut view = view();
        view.agents[0].state = recipient;
        let sent = Sent {
            from: Some("agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d".to_owned()),
            to: AGENT.to_owned(),
            state,
            reply: None,
        };
        said(reply(&view, &id, Some(&sent)))
    };
    let pending = |reason: String| Ok(ok(false, WaitVerdict::Pending, &reason));
    let waits = |state| {
        pending(format!(
            "{ADA} is {state}, and gets the message once it is started again"
        ))
    };
    let unanswered = || pending(format!("{ADA} hasn't replied"));
    assert_eq!(
        [
            said_of(AgentState::Exited, MailboxState::Queued),
            said_of(AgentState::Lost, MailboxState::Queued),
            said_of(AgentState::Exited, MailboxState::Delivered),
            said_of(AgentState::Starting, MailboxState::Queued),
        ],
        [waits("exited"), waits("lost"), unanswered(), unanswered()]
    );
}

#[test]
fn judges_a_reply_met_once_queued_bounced_once_undeliverable_and_never_once_its_recipient_ends() {
    use WaitVerdict::{Bounced, Met, Never, Pending};
    let id = MessageId::parse(MESSAGE).unwrap();
    let sent = |state, reply: Option<&str>| Sent {
        from: Some("agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d".to_owned()),
        to: AGENT.to_owned(),
        state,
        reply: reply.map(str::to_owned),
    };
    let judged = |recipient: Option<AgentState>, sent: &Sent| {
        let mut view = view();
        match recipient {
            Some(state) => view.agents[0].state = state,
            None => view.agents.clear(),
        }
        let judged = reply(&view, &id, Some(sent));
        let on = judged
            .as_ref()
            .ok()
            .map(|j| (j.value.agent.is_some(), j.value.reply_id.clone()));
        (said(judged), on)
    };
    let running = Some(AgentState::Running);
    let delivered = sent(MailboxState::Delivered, None);
    assert_eq!(
        [
            judged(running, &sent(MailboxState::Seen, Some(REPLY))),
            judged(running, &sent(MailboxState::Undeliverable, None)),
            judged(running, &delivered),
            judged(Some(AgentState::Closed), &delivered),
            judged(None, &delivered),
        ],
        [
            (
                Ok(ok(true, Met, &format!("{ADA} replied"))),
                Some((true, MessageId::parse(REPLY)))
            ),
            (
                Ok(ok(true, Bounced, &format!("the message to {ADA} bounced"))),
                Some((true, None))
            ),
            (
                Ok(ok(false, Pending, &format!("{ADA} hasn't replied"))),
                Some((true, None))
            ),
            (
                Ok(ok(
                    true,
                    Never,
                    &format!("{ADA} is closed, and can't reply now")
                )),
                Some((true, None))
            ),
            (
                Ok(ok(true, Never, &format!("{AGENT} is gone"))),
                Some((false, None))
            ),
        ]
    );
    assert_eq!(
        said(reply(&view(), &id, None)),
        Err(Unknown::Message(id.clone()))
    );
}

#[test]
fn judges_a_reply_from_another_computer_by_what_that_computer_said_last() {
    use WaitVerdict::{Bounced, Met, Never, Pending};
    let bob = AwayAgent {
        id: AgentId::parse(AGENT).unwrap(),
        name: Some(AgentName::parse("bob").unwrap()),
    };
    let mac = HostId::parse("host_01900000000070008000000000000001").unwrap();
    let sent = |state, refused| AwaySent {
        computer: mac.clone(),
        on: ComputerName::parse("mac").unwrap(),
        from: AgentId::parse("agent_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d").unwrap(),
        to: AgentRef::parse("Bob").unwrap(),
        agent: Some(bob.clone()),
        state,
        refused,
    };
    let away = Connected::default();
    let up = |agents: Option<&[AwayAgent]>| Connected::one(&mac, agents);
    let (unsaid, open, closed) = (
        up(None),
        up(Some(std::slice::from_ref(&bob))),
        up(Some(&[])),
    );
    let judged = |state, connected: &Connected| {
        let Judged { done, value } = away_reply(&sent(state, None), None, connected);
        (done, value.verdict, value.said)
    };
    let hasnt = ok(false, Pending, "bob on mac hasn't replied");
    assert_eq!(
        [
            judged(AwayState::Waiting, &away),
            judged(AwayState::Waiting, &closed),
            judged(AwayState::Read, &unsaid),
            judged(AwayState::Delivered, &open),
            judged(AwayState::Arrived, &away),
            judged(AwayState::Delivered, &closed),
            judged(AwayState::Gone, &open),
        ],
        [
            ok(
                false,
                Pending,
                "the message to bob on mac waits here: mac can't be reached"
            ),
            ok(false, Pending, "the message is on its way to bob on mac"),
            hasnt.clone(),
            hasnt,
            ok(
                false,
                Pending,
                "bob on mac hasn't replied, and that computer can't be reached now"
            ),
            ok(true, Never, "bob on mac is closed, and can't reply now"),
            ok(true, Bounced, "the message to bob on mac bounced"),
        ]
    );
    let refused = sent(AwayState::Refused, Some(AwayRefused::NoAgent));
    let refused = away_reply(&refused, None, &open).value;
    assert_eq!(
        (refused.verdict, refused.said.as_str()),
        (
            Bounced,
            "the message to bob on mac wasn't taken: mac has no open agent bob"
        )
    );
    // Its answer counts, whatever became of it or of the message since.
    let id = MessageId::parse(REPLY).unwrap();
    for (state, connected) in [(AwayState::Delivered, &closed), (AwayState::Gone, &away)] {
        let met = away_reply(&sent(state, None), Some(&id), connected).value;
        assert_eq!((met.verdict, met.reply_id), (Met, Some(id.clone())));
    }
}

#[test]
fn ends_a_wait_for_an_agent_to_be_up_or_idle_once_its_program_is_gone() {
    use AgentCondition as C;
    use WaitVerdict::{Met, Never, Pending};
    let id = AgentId::parse(AGENT).unwrap();
    let at = |state: AgentState, want: AgentCondition| {
        let mut view = view();
        view.agents[0].state = state;
        said(agent(&view, &id, want, true, None))
    };
    let until_started = |is: &str, want: &str| {
        let said = format!("{ADA} is {is}, and can't be {want} until it is started again");
        Ok(ok(true, Never, &said))
    };
    assert_eq!(
        [
            at(AgentState::Exited, C::Idle),
            at(AgentState::Exited, C::Ready),
            at(AgentState::Exited, C::Running),
            at(AgentState::Lost, C::Idle),
            at(AgentState::Lost, C::Lost),
            at(AgentState::Exited, C::Starting),
            at(AgentState::Unknown, C::Idle),
        ],
        [
            until_started("exited", "idle"),
            until_started("exited", "ready"),
            until_started("exited", "running"),
            until_started("lost", "idle"),
            Ok(ok(true, Met, &format!("{ADA} is lost"))),
            Ok(ok(false, Pending, &format!("{ADA} is exited"))),
            Ok(ok(false, Pending, &format!("{ADA} is unknown"))),
        ]
    );
}

/// What a wait for `ada` to be idle says once its harness reported `value` at event 9, with
/// `in_flight` messages on their way and the last one there at event `settled`; with `restarted`,
/// under the guess a daemon restart puts over that report.
fn after_a_stop(
    (value, detail, resets_at): (ActivityValue, Option<&str>, Option<&str>),
    (in_flight, settled): (u64, u64),
    restarted: bool,
) -> (bool, WaitVerdict, String) {
    let activity = |value, source, detail: Option<&str>, resets_at: Option<&str>| Activity {
        value,
        source,
        confidence: 1.0,
        observed_at: "2026-11-16T12:00:00.000Z".to_owned(),
        detail: detail.map(str::to_owned),
        resets_at: resets_at.map(str::to_owned),
    };
    let reported = activity(value, ActivitySource::Native, detail, resets_at);
    let guess = activity(
        ActivityValue::Unknown,
        ActivitySource::Heuristic,
        Some(crate::hooks::RESTARTED),
        None,
    );
    let (latest, at, before) = if restarted {
        (guess, 20, Some((reported, 9)))
    } else {
        (reported, 9, None)
    };
    let turn = TurnAfterMail {
        activity: Some(latest),
        activity_at: Some(at),
        in_flight,
        last_settled: Some(settled),
        last_native: before,
    };
    let id = AgentId::parse(AGENT).unwrap();
    said(agent(&view(), &id, AgentCondition::Idle, true, Some(&turn))).unwrap()
}

const RESET: &str = "2026-11-16T15:00:00Z";

#[test]
fn ends_a_wait_for_an_agent_to_be_idle_once_its_turn_failed_or_its_limit_is_used_up() {
    let failed = (ActivityValue::Failed, Some("overloaded"), None);
    let unexplained = (ActivityValue::Failed, None, None);
    let limited = (ActivityValue::Limited, Some("rate_limit"), Some(RESET));
    let unknown_reset = (ActivityValue::Limited, None, None);
    let stopped = |why: &str| {
        let said = format!("{ADA} can't be idle until it is sent a message: {why}");
        ok(true, WaitVerdict::Never, &said)
    };
    assert_eq!(
        [
            after_a_stop(failed, (0, 7), false),
            after_a_stop(unexplained, (0, 7), false),
            after_a_stop(limited, (0, 7), false),
            after_a_stop(unknown_reset, (0, 7), false),
            after_a_stop(failed, (0, 7), true),
            after_a_stop(limited, (0, 7), true),
        ],
        [
            stopped("its turn failed (overloaded)"),
            stopped("its turn failed"),
            stopped(&format!("its limit is used up until {RESET}")),
            stopped("its limit is used up"),
            stopped("its turn failed (overloaded)"),
            stopped(&format!("its limit is used up until {RESET}")),
        ]
    );
}

#[test]
fn goes_on_waiting_for_an_agent_whose_turn_failed_before_its_latest_message() {
    let failed = (ActivityValue::Failed, None, None);
    let running = |why: &str| {
        let said = format!("{ADA} is running: {why}");
        ok(false, WaitVerdict::Pending, &said)
    };
    assert_eq!(
        [
            after_a_stop(failed, (1, 7), false),
            after_a_stop(failed, (0, 12), false),
            after_a_stop(failed, (0, 12), true),
        ],
        [
            running("1 message to it on the way"),
            running("no turn since its last message"),
            running("the daemon restarted before it reported a turn after its last message"),
        ]
    );
}
