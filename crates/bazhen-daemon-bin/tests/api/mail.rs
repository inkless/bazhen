//! Mail to a Claude Code agent: how it is woken, folded into a running turn, asked about, offered
//! again and given up on, and what the agent's activity and status line say meanwhile.

use std::path::Path;
use std::thread;
use std::time::Duration;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    Activity, ActivitySource, ActivityValue, AgentState, LaunchAgentResponse, StateSnapshot,
};
use bazhen_protocol::events::{Event, EventFrame};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::{
    Attention, AttentionAction, AttentionCloseReason, AttentionKind, AttentionState, MailboxState,
    ReplyAttentionResponse,
};
use bazhen_protocol::mail::{MessageSender, SendMessageResponse};
use bazhen_protocol::mail_events::{MailRequeued, RequeueReason};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_protocol::tasks::CreateTaskResponse;
use bazhen_testkit::fake_anthropic::{FAKE_QUESTION, FakeAnthropic};
use serde_json::json;

use crate::support::{Cursor, Daemon, EventStream, Res, UP, command_lines, terminal, wait_within};

/// Why the human denies a request.
const DENIED_FOR: &str = "Use the staging copy instead.";

/// Past a turn the fake model holds back, or one that runs a tool once allowed.
const TURN: Duration = Duration::from_secs(60);

/// Past every offer of a message whose turns all fail.
const GIVING_UP: Duration = Duration::from_secs(90);

/// Past the minute Claude Code once gave a permission request's hook.
const A_MINUTE_ON: Duration = Duration::from_secs(65);

/// Past the client's check that something still reads it, once a second, with room for a loaded
/// runner. falsify ends a test at four times its passing time, so a longer wait would end it
/// before it fails.
const CLIENT_GONE: Duration = Duration::from_secs(8);

/// Past the 8 quick wakes in a row after which Claude Code holds the next back.
const IN_A_ROW: usize = 10;

/// Ctrl+X Ctrl+K, which twice in a row stops Claude Code's background subagents.
const STOPS_SUBAGENTS: &str = "\u{18}\u{b}";

/// Past the end of a turn whose answer the fake model has been asked for. falsify ends a quick test
/// after 10 seconds, so a longer wait would end it before it fails.
const ANSWERED: Duration = Duration::from_secs(4);

/// How long after a read that found nothing to type the second one comes.
const AGAIN: Duration = Duration::from_millis(500);

/// A daemon on `model` whose agents take turns from it.
fn daemon(model: &FakeAnthropic) -> Res<Daemon> {
    Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])
}

/// A Claude Code agent up and running.
fn agent(daemon: &Daemon) -> Res<LaunchAgentResponse> {
    let launched = daemon.launch_up("mail")?;
    daemon.agent_running(launched.agent_id.as_str())?;
    Ok(launched)
}

/// Waits until an item naming `text` opens.
fn opens(daemon: &Daemon, text: &str) -> Res<Attention> {
    let mut item = None;
    wait_within(&format!("an item naming {text:?}"), UP, || {
        item = daemon.open_naming(text)?.into_iter().next();
        Ok(item.is_some())
    })?;
    item.ok_or_else(|| "no item".into())
}

/// Allows the item, keyed by `key`: the status, which may be a refusal.
fn allow_status(daemon: &Daemon, item: &Attention, key: &str) -> Res<u16> {
    let body = json!({ "idempotencyKey": key, "decision": "allow" });
    Ok(daemon
        .call(
            "POST",
            &format!("/v1/attention/{}/answer", item.id),
            Some(&body),
        )?
        .status)
}

/// The item as `/v1/state` shows it now.
fn item_now(daemon: &Daemon, item: &Attention) -> Res<Option<Attention>> {
    Ok(daemon
        .state()?
        .attention
        .into_iter()
        .find(|a| a.id == item.id))
}

/// Whether the agent's TUI is in the middle of a turn: its spinner, a glyph then a verb ending in
/// "…" (a finished turn's line, "✻ Worked for 3s", has none). With a status line set, as Bazhen
/// always sets one, the TUI shows no "esc to interrupt" hint.
fn busy(daemon: &Daemon, terminal: &str) -> Res<bool> {
    Ok(daemon.screen(terminal)?.lines().any(spins))
}

/// Whether `line` is the spinner's. Where motion is reduced, as Claude Code asks of a Mac, its glyph
/// is a "●" that stands still. A reply starts with one too, so there the verb is one word.
fn spins(line: &str) -> bool {
    let Some((glyph, doing)) = line.trim_start().split_once(' ') else {
        return false;
    };
    match glyph {
        "·" | "✢" | "✳" | "✶" | "✻" | "✽" | "*" => {
            doing.starts_with(|c: char| !c.is_whitespace()) && doing.contains('…')
        }
        "●" => doing
            .split(' ')
            .next()
            .is_some_and(|verb| verb.ends_with('…')),
        _ => false,
    }
}

/// Waits until the agent's TUI is in the middle of a turn.
fn busy_becomes(daemon: &Daemon, terminal: &str) -> Res<()> {
    wait_within("the turn's spinner", UP, || busy(daemon, terminal))
}

/// Opens an event stream from now on.
fn stream(daemon: &Daemon) -> Res<EventStream> {
    daemon.socket_events(&Cursor::of(&daemon.state()?))
}

/// Every event the stream has had about `entity`, once it has every event the store holds.
fn about(daemon: &Daemon, stream: &EventStream, entity: &str) -> Res<Vec<Event>> {
    daemon.caught_up(stream)?;
    Ok(stream
        .seen()?
        .frames
        .into_iter()
        .filter_map(|f| match f {
            EventFrame::Event { event } if event.entity_id == entity => Some(event),
            _ => None,
        })
        .collect())
}

/// The events' kinds, in order.
fn kinds(events: &[Event]) -> Vec<&str> {
    events.iter().map(|e| e.kind.as_str()).collect()
}

/// Why each requeue among the events happened, in order.
fn requeues(events: &[Event]) -> Res<Vec<RequeueReason>> {
    events
        .iter()
        .filter(|e| e.kind == "mailbox.requeued")
        .map(|e| Ok(serde_json::from_value::<MailRequeued>(e.payload.clone())?.reason))
        .collect()
}

/// Types what `keys` gives into the agent's TUI through a view, once a second, until it gives
/// nothing; fails after `UP`. A keystroke a slow runner lost is sent again, and none once the
/// screen has moved on.
fn type_while(
    daemon: &Daemon,
    terminal: &str,
    mut keys: impl FnMut() -> Res<Option<String>>,
) -> Res<()> {
    let view = daemon.view(terminal, AttachmentMode::Interactive)?;
    view.drive()?;
    let typed = wait_within("the TUI to take the keys", UP, || {
        // A read can catch the TUI mid-redraw: the screen has moved on only once a second read,
        // a moment later, agrees.
        let mut next = keys()?;
        if next.is_none() {
            thread::sleep(AGAIN);
            next = keys()?;
        }
        let Some(keys) = next else {
            return Ok(true);
        };
        view.type_text(&keys)?;
        thread::sleep(Duration::from_secs(1));
        Ok(false)
    });
    view.close();
    typed
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_the_users_status_line_and_says_what_the_agent_does_through_turns_asks_and_a_subagent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    // The user's own status line, which Bazhen's must keep drawing.
    daemon
        .claude_settings(json!({ "statusLine": {
            "type": "command",
            "command": "printf 'user line: '; cat >/dev/null; printf ok",
        } }))
        .unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        daemon.agent_shows(&launched, "user line: ok")?;
        wait_within("the model from the status line", UP, || {
            Ok(daemon
                .shown_agent(&agent)?
                .usage
                .is_some_and(|u| u.model.is_some()))
        })?;
        let usage = daemon.shown_agent(&agent)?.usage;
        Ok((
            usage.and_then(|u| u.context_window_tokens).is_some(),
            through_a_turn(&daemon, &launched)?,
            through_an_ask(&daemon, &agent)?,
            past_a_subagent(&daemon, &model, &agent)?,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            true,
            (Some(ActivityValue::Working), Some(ActivitySource::Native)),
            Some(ActivityValue::NeedsApproval),
            (
                Some("subagent running".to_owned()),
                Some(ActivityValue::Working),
                true
            ),
        ),
        "context use from the status line; idle, working through a turn and idle after; needing \
         approval at an ask; and working while a background subagent runs"
    );
}

/// Idle once started, working through a slow turn while the TUI spins, idle after: what it
/// said mid-turn, and where its idle came from.
fn through_a_turn(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
) -> Res<(Option<ActivityValue>, Option<ActivitySource>)> {
    let agent = launched.agent_id.as_str();
    // A fresh agent's SessionStart says it waits for its first prompt.
    daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
    let message = daemon.mail(agent, "activity", "[[fake:slow:4000]] Take a moment.")?;
    daemon.doing_becomes(agent, ActivityValue::Working, UP)?;
    busy_becomes(daemon, &terminal(launched)?)?;
    let mid = daemon.doing(agent)?;
    daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
    daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
    let source = daemon.shown_agent(agent)?.activity.map(|a| a.source);
    Ok((mid, source))
}

/// What the agent says while its turn asks to run a tool, which is then allowed.
fn through_an_ask(daemon: &Daemon, agent: &str) -> Res<Option<ActivityValue>> {
    let message = daemon.mail(agent, "activity-tool", "[[fake:bash:touch activity-tool]]")?;
    let item = opens(daemon, "touch activity-tool")?;
    let asking = daemon.doing(agent)?;
    daemon.answer(&item, "activity-allow", "allow")?;
    daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
    daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
    Ok(asking)
}

/// A turn that starts a background subagent and stops at once, which answers 8 s later: the
/// detail while it runs, what the agent says 3 s on, and whether its result reached the model.
fn past_a_subagent(
    daemon: &Daemon,
    model: &FakeAnthropic,
    agent: &str,
) -> Res<(Option<String>, Option<ActivityValue>, bool)> {
    let message = daemon.mail(agent, "subagent", "[[fake:agent]] Start a helper.")?;
    daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
    // A turn's end records its mail delivered before what the agent does after it, so the
    // turn's own working, with no detail, can still show once the message is delivered.
    let mut detail = None;
    wait_within("what the agent does after its turn", UP, || {
        let activity = daemon.shown_agent(agent)?.activity;
        let after = activity
            .as_ref()
            .is_some_and(|a| a.value != ActivityValue::Working || a.detail.is_some());
        detail = activity.and_then(|a| a.detail);
        Ok(after)
    })?;
    thread::sleep(Duration::from_secs(3));
    let later = daemon.doing(agent)?;
    // Its result starts one more main turn; when that stops, nothing is left running.
    daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
    let ran = model
        .requests()
        .iter()
        .any(|r| r.contains("A background task."));
    Ok((detail, later, ran))
}

/// Claude Code tells no end of a subagent the person stops: only its next turn's end, which leaves
/// nothing running, says so.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_an_agent_idle_once_the_person_stops_the_subagent_its_turn_left() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.as_str();
        daemon.mail(agent, "subagent", "[[fake:agent]] Start a helper.")?;
        wait_within("the turn to leave its subagent", TURN, || {
            let activity = daemon.shown_agent(agent)?.activity;
            Ok(activity.is_some_and(|a| a.detail.as_deref() == Some("subagent running")))
        })?;
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text(STOPS_SUBAGENTS)?;
        daemon.agent_shows(&launched, "again to stop background agents")?;
        view.type_text(STOPS_SUBAGENTS)?;
        daemon.agent_shows(&launched, "was stopped by the user")?;
        // The turn that tells the agent so is its last.
        wait_within("the agent to be told", UP, || {
            let told = |r: &String| r.contains("was stopped by the user");
            Ok(model.requests().iter().any(told))
        })?;
        daemon.doing_becomes(agent, ActivityValue::Idle, ANSWERED)?;
        view.close();
        Ok(())
    };
    daemon.explained(run()).unwrap();
}

/// Asks for a background subagent that wants to run `command`, and waits for its request.
fn subagent_asks(daemon: &Daemon, agent: &str, command: &str) -> Res<Attention> {
    let body = format!("[[fake:agent:{command}]] Start a helper.");
    let message = daemon.mail(agent, command, &body)?;
    let item = opens(daemon, command)?;
    daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
    Ok(item)
}

/// Whether `item`, once allowed, has its subagent make the file `made`: the answer's status, and
/// that the command ran.
fn runs_once_allowed(daemon: &Daemon, item: &Attention, made: &str) -> Res<(u16, bool)> {
    let status = allow_status(daemon, item, made)?;
    let ran = daemon.in_work(made);
    if status == 200 {
        wait_within("the allowed command to run", UP, || Ok(ran.exists()))?;
    }
    Ok((status, ran.exists()))
}

/// Claude Code goes on waiting for a background subagent's request while its agent takes another
/// turn or is cleared. It ends that wait, and tells no end of the subagent, when the person stops it.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_subagents_request_past_mail_and_a_clear_until_it_is_answered_or_the_subagent_stopped() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.as_str();
        let item = subagent_asks(&daemon, agent, "touch past-mail")?;
        let beside = daemon.mail(agent, "beside", "Reply to confirm you got this.")?;
        daemon.message_becomes(&beside, MailboxState::Delivered, TURN)?;
        let past_mail = runs_once_allowed(&daemon, &item, "past-mail")?;

        let item = subagent_asks(&daemon, agent, "touch past-clear")?;
        let session = daemon.session_of(agent)?;
        daemon.prompt(&launched, "/clear")?;
        wait_within("the session /clear starts", UP, || {
            Ok(daemon.session_of(agent)? != session)
        })?;
        let after = daemon.mail(agent, "after-clear", "Reply to confirm, after the clear.")?;
        daemon.message_becomes(&after, MailboxState::Delivered, TURN)?;
        let past_clear = runs_once_allowed(&daemon, &item, "past-clear")?;

        let item = subagent_asks(&daemon, agent, "touch never-made")?;
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text(STOPS_SUBAGENTS)?;
        daemon.agent_shows(&launched, "again to stop background agents")?;
        view.type_text(STOPS_SUBAGENTS)?;
        let _ = wait_within("the stopped subagent's request to close", ANSWERED, || {
            Ok(item_now(&daemon, &item)?.is_none_or(|a| a.state == AttentionState::Closed))
        });
        view.close();
        let stopped = item_now(&daemon, &item)?.and_then(|a| a.close_reason);
        Ok((past_mail, past_clear, stopped))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (200, true),
            (200, true),
            Some(AttentionCloseReason::AnsweredInTui)
        ),
        "an answer that reaches the subagent after mail to its agent and after a /clear, and the \
         request of a stopped one closed"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn wakes_the_idle_agent_asks_the_inbox_before_a_tool_and_refuses_a_closed_items_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let hello = daemon.mail(&agent, "hello", "Reply to confirm you got this.")?;
        daemon.message_becomes(&hello, MailboxState::Delivered, TURN)?;
        let introduced = format!("📨 Message for you from Bazhen ({hello}):");
        let woken = model
            .requests()
            .iter()
            .any(|r| r.contains(&introduced) && r.contains("Reply to confirm"));
        let screen = daemon.agent_shows(&launched, "A message through Bazhen")?;
        // Not only "Stop hook": as a turn ends, Claude Code says for a moment that it runs those.
        let says_so = !screen.contains("Stop hook feedback");

        let tool = daemon.mail(&agent, "tool", "[[fake:bash:touch approved-by-inbox]]")?;
        let item = opens(&daemon, "touch approved-by-inbox")?;
        daemon.answer(&item, "allow", "allow")?;
        let ran = daemon.in_work("approved-by-inbox");
        wait_within("the allowed tool to run", UP, || Ok(ran.exists()))?;
        let closed = item_now(&daemon, &item)?.map(|a| (a.state, a.close_reason));
        daemon.message_becomes(&tool, MailboxState::Delivered, TURN)?;

        let late = daemon.mail(&agent, "late", "[[fake:bash:touch answered-once]]")?;
        let item = opens(&daemon, "touch answered-once")?;
        let answers = (
            allow_status(&daemon, &item, "first")?,
            allow_status(&daemon, &item, "second")?,
        );
        daemon.message_becomes(&late, MailboxState::Delivered, TURN)?;
        Ok((woken, says_so, closed, answers))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            true,
            true,
            Some((AttentionState::Closed, Some(AttentionCloseReason::Answered))),
            (200, 409)
        ),
        "the message in the woken turn and the screen saying that one came, the tool run once \
         allowed and its item closed answered, and a second answer refused"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_the_agent_why_its_tool_was_denied_and_lets_its_turn_go_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        let tool = daemon.mail(&agent, "tool", "[[fake:bash:touch denied-one]]")?;
        let item = opens(&daemon, "touch denied-one")?;
        let given = daemon.deny_for(&item, DENIED_FOR)?;
        daemon.message_becomes(&tool, MailboxState::Delivered, TURN)?;
        let told = model.requests().iter().any(|r| r.contains(DENIED_FOR));
        Ok((given, told, daemon.in_work("denied-one").exists()))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (Some(true), true, false),
        "the reason given, in the turn that went on after it, and the tool never run"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_tool_the_inbox_allows_more_than_a_minute_after_it_asked() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        daemon.mail(&agent, "tool", "[[fake:bash:touch allowed-late]]")?;
        let item = opens(&daemon, "touch allowed-late")?;
        thread::sleep(A_MINUTE_ON);
        let waiting = item_now(&daemon, &item)?.map(|a| (a.state, a.actions));
        let status = allow_status(&daemon, &item, "late")?;
        let ran = daemon.in_work("allowed-late");
        if status == 200 {
            wait_within("the allowed tool to run", UP, || Ok(ran.exists()))?;
        }
        Ok((waiting, status))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            Some((
                AttentionState::Open,
                vec![AttentionAction::Allow, AttentionAction::Deny]
            )),
            200
        ),
        "a request still open to the inbox's answer, and the answer taken"
    );
}

/// How many clients of `daemon`'s agents wait on a permission request's answer.
fn asking_clients(daemon: &Daemon) -> Res<usize> {
    let socket = daemon.socket();
    let home = socket.ancestors().nth(2).and_then(Path::file_name);
    // macOS names the same home under /tmp and /private/tmp.
    let home = format!("/{}/", home.ok_or("no home")?.display());
    let asking = command_lines()?
        .iter()
        .filter(|line| {
            let mut args = line.split_whitespace();
            args.next()
                .is_some_and(|a| a.contains(&home) && a.ends_with("/bazhen-hook"))
                && args.next() == Some("PermissionRequest")
        })
        .count();
    Ok(asking)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_the_request_and_leaves_no_client_waiting_once_claude_code_is_killed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        daemon.mail(&agent, "tool", "[[fake:bash:touch never-answered]]")?;
        let item = opens(&daemon, "touch never-answered")?;
        let before = asking_clients(&daemon)?;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        let mut now = (false, None);
        let _ = wait_within(
            "no client asking and the request closed",
            CLIENT_GONE,
            || {
                now = (
                    asking_clients(&daemon)? == 0,
                    item_now(&daemon, &item)?.and_then(|a| a.close_reason),
                );
                Ok(now.0 && now.1.is_some())
            },
        );
        Ok((before, now.0, now.1))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (1, true, Some(AttentionCloseReason::Stale)),
        "one client asking, then none, and the request closed as nobody answered it"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_what_an_approval_asks_to_do_to_the_human_and_none_of_it_to_an_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        let tool = daemon.mail(&agent, "tool", "[[fake:bash:touch shown-to-you]]")?;
        let item = opens(&daemon, "touch shown-to-you")?;
        let token = daemon.token_of(&agent)?;
        let agents_view = daemon
            .call_with(
                "GET",
                "/v1/state",
                &[("bazhen-agent-token", &token)],
                None::<&()>,
            )?
            .json::<StateSnapshot>()?
            .attention
            .into_iter()
            .find(|a| a.id == item.id)
            .map(|a| a.detail);
        daemon.answer(&item, "allow", "allow")?;
        daemon.message_becomes(&tool, MailboxState::Delivered, TURN)?;
        let humans_view = item
            .detail
            .map(|d| (d.tool, d.command, d.path, d.cwd.is_some(), d.cut));
        Ok((humans_view, agents_view))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            Some((
                "Bash".to_owned(),
                Some("touch shown-to-you".to_owned()),
                None,
                true,
                Vec::new()
            )),
            Some(None)
        ),
        "the tool, its command and its directory for the human, and the item with none of them \
         for the agent"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_back_the_humans_and_a_peers_words_with_who_sent_each_and_when() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        let peer = daemon.launch_up("peer")?.agent_id.to_string();
        let hello = daemon.mail(&agent, "hello", "Reply to confirm you got this.")?;
        daemon.message_becomes(&hello, MailboxState::Delivered, TURN)?;
        let token = daemon.token_of(&peer)?;
        let from_peer = daemon
            .call_with(
                "POST",
                &format!("/v1/agents/{agent}/messages"),
                &[("bazhen-agent-token", &token)],
                Some(&json!({ "idempotencyKey": "from-peer", "body": "Rebased; take a look." })),
            )?
            .json::<SendMessageResponse>()?
            .message_id
            .to_string();
        daemon.message_becomes(&from_peer, MailboxState::Delivered, TURN)?;
        let read = daemon.mailed(&agent)?;
        let refused = daemon
            .call_with(
                "GET",
                &format!("/v1/agents/{agent}/messages"),
                &[("bazhen-agent-token", &token)],
                None::<&()>,
            )?
            .status;
        let peer = AgentId::parse(&peer).ok_or("a peer id")?;
        Ok((
            read.into_iter()
                .map(|m| {
                    (
                        m.id.to_string(),
                        m.sender,
                        m.text,
                        m.state,
                        !m.sent_at.is_empty(),
                        m.settled_at.is_some(),
                    )
                })
                .collect::<Vec<_>>(),
            refused,
            (hello, from_peer, peer),
        ))
    };
    let (read, refused, (hello, from_peer, peer)) = daemon.explained(run()).unwrap();
    assert_eq!(
        (read, refused),
        (
            vec![
                (
                    hello,
                    MessageSender::Human,
                    "Reply to confirm you got this.".to_owned(),
                    MailboxState::Delivered,
                    true,
                    true
                ),
                (
                    from_peer,
                    MessageSender::Agent { agent_id: peer },
                    "Rebased; take a look.".to_owned(),
                    MailboxState::Delivered,
                    true,
                    true
                ),
            ],
            403
        ),
        "each message's own words, who wrote it, and when it was sent and delivered, for the \
         human only"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delivers_mail_once_respawned_on_its_session_and_follows_it_to_the_session_clear_starts() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        // A session with no turn on disk has nothing to resume, and a respawn is refused.
        let first = daemon.mail(&agent, "before-respawn", "Reply to confirm.")?;
        daemon.message_becomes(&first, MailboxState::Delivered, TURN)?;
        wait_within("the turn in its transcript", UP, || {
            Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
        })?;
        // Mail reaches Claude Code only through hooks installed at launch, so this shows a
        // respawn resumes the session with them.
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let generation = daemon.shown_agent(&agent)?.generation;
        let respawned = daemon.agent_verb(
            &agent,
            "respawn",
            "respawn",
            json!({ "generation": generation }),
        )?;
        // The resumed TUI replays the conversation, which can push its banner off the screen;
        // its SessionStart says it is up, and a respawn's first activity is its own, since the
        // store forgets the last process's.
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        let after = daemon.mail(
            &agent,
            "after-respawn",
            "Reply to confirm, after the respawn.",
        )?;
        daemon.message_becomes(&after, MailboxState::Delivered, TURN)?;

        let session = |daemon: &Daemon| -> Res<Option<String>> {
            Ok(daemon.shown_agent(&agent)?.external_ref.map(|r| r.id))
        };
        let before = session(&daemon)?;
        daemon.prompt(&launched, "/clear")?;
        // The new session's SessionStart, from the terminal's own process, moves the binding.
        wait_within("the session /clear starts", UP, || {
            Ok(session(&daemon)? != before)
        })?;
        let cleared = daemon.mail(&agent, "after-clear", "Reply to confirm, after the clear.")?;
        daemon.message_becomes(&cleared, MailboxState::Delivered, TURN)?;
        Ok((respawned, before.is_some()))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (200, true),
        "respawned, then mail delivered there and on the session /clear started"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn takes_a_prompt_typed_mid_turn_as_part_of_it_and_offers_mail_again_after_an_interrupt() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let terminal = terminal(&launched)?;

        let events = stream(&daemon)?;
        let typed_over = daemon.mail(&agent, "typed-over", "[[fake:slow:6000]] Take your time.")?;
        busy_becomes(&daemon, &terminal)?;
        daemon.prompt(&launched, "Also say hi.")?;
        daemon.message_becomes(&typed_over, MailboxState::Delivered, TURN)?;
        let typed = about(&daemon, &events, &typed_over)?;

        let interrupted =
            daemon.mail(&agent, "interrupted", "[[fake:slow:15000]] Take your time.")?;
        // The last turn's spinner can still show after its Stop: the turn to interrupt is the
        // one that took this message, under way once the message is seen.
        daemon.message_becomes(&interrupted, MailboxState::Seen, UP)?;
        // Mid-reply: the TUI offers to interrupt while the model's answer is held back. Esc at
        // the prompt opens a menu, so none is sent once the turn has stopped.
        busy_becomes(&daemon, &terminal)?;
        type_while(&daemon, &terminal, || {
            Ok(busy(&daemon, &terminal)?.then(|| "\x1b".to_owned()))
        })?;
        daemon.prompt(&launched, "Something else, please.")?;
        daemon.message_becomes(&interrupted, MailboxState::Delivered, TURN)?;
        let story = about(&daemon, &events, &interrupted)?;
        Ok((
            kinds(&typed).contains(&"mailbox.delivered"),
            requeues(&typed)?,
            requeues(&story)?,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (true, vec![], vec![RequeueReason::Interrupted]),
        "a typed prompt taken into the turn, and an interrupted turn's mail offered again"
    );
}

/// The number of the "No" choice a dialog on `screen` offers, if one shows: a digit, ". No" and
/// no more of a word, as the rendered grid spaces it.
fn no_choice(screen: &str) -> Option<String> {
    screen.lines().find_map(|line| {
        line.match_indices(". No").find_map(|(at, _)| {
            let digit = line
                .get(..at)?
                .chars()
                .last()
                .filter(char::is_ascii_digit)?;
            let after = line.get(at + ". No".len()..)?.chars().next();
            after
                .is_none_or(|c| !c.is_alphanumeric())
                .then(|| digit.to_string())
        })
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn delivers_mail_after_the_human_says_no_at_claude_codes_dialog_then_asks_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let terminal = terminal(&launched)?;
        let events = stream(&daemon)?;
        let denied = daemon.mail(&agent, "denied", "[[fake:bash:touch denied-tool]]")?;
        opens(&daemon, "touch denied-tool")?;
        // The item opens on the hook, which can come before the TUI draws its dialog.
        wait_within("Claude Code's dialog", UP, || {
            Ok(no_choice(&daemon.screen(&terminal)?).is_some())
        })?;
        // "No" in Claude Code's own permission dialog, while it shows.
        type_while(&daemon, &terminal, || {
            Ok(no_choice(&daemon.screen(&terminal)?))
        })?;
        // No hook follows the No: the waiter beside the request is what takes this.
        let next = daemon.mail(&agent, "after-deny", "Are you still there?")?;
        daemon.message_becomes(&next, MailboxState::Delivered, TURN)?;
        // The denied message, requeued by the turn that took the next, asks again.
        let item = opens(&daemon, "touch denied-tool")?;
        daemon.answer(&item, "denied-allow", "allow")?;
        daemon.message_becomes(&denied, MailboxState::Delivered, TURN)?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        requeues(&about(&daemon, &events, &denied)?)
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        [RequeueReason::Interrupted],
        "the denied message offered again once, then delivered"
    );
}

/// Sends `text` to the agent's prompt as its page does, pasted and then submitted by Ctrl+X Ctrl+S,
/// while a dialog of Claude Code's is on `terminal`.
fn send_beside_a_dialog(daemon: &Daemon, terminal: &str, text: &str) -> Res<()> {
    let view = daemon.view(terminal, AttachmentMode::Interactive)?;
    view.drive()?;
    view.type_text(&format!("\u{1b}[200~{text}\u{1b}[201~"))?;
    thread::sleep(AGAIN);
    view.type_text("\u{18}\u{13}")?;
    view.close();
    wait_within("the message on the screen", UP, || {
        Ok(daemon.screen(terminal)?.contains(text))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_request_open_past_a_message_sent_beside_it_until_it_is_answered_here_or_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let after = |in_terminal: bool| -> Res<_> {
        let model = FakeAnthropic::start()?;
        let daemon = daemon(&model)?;
        let run = || -> Res<_> {
            let launched = agent(&daemon)?;
            let agent = launched.agent_id.to_string();
            let terminal = terminal(&launched)?;
            daemon.prompt(&launched, "[[fake:bash:touch ran]]")?;
            let item = opens(&daemon, "touch ran")?;
            wait_within("Claude Code's dialog", UP, || {
                Ok(no_choice(&daemon.screen(&terminal)?).is_some())
            })?;
            send_beside_a_dialog(&daemon, &terminal, "A word beside it.")?;
            // The message's hook has long reported it by then.
            thread::sleep(ANSWERED);
            let waits = (
                item_now(&daemon, &item)?.map(|a| a.state),
                daemon.doing(&agent)?,
                no_choice(&daemon.screen(&terminal)?).is_some(),
            );
            if in_terminal {
                type_while(&daemon, &terminal, || {
                    Ok(no_choice(&daemon.screen(&terminal)?))
                })?;
            } else {
                daemon.answer(&item, "beside", "allow")?;
            }
            daemon.doing_becomes(&agent, ActivityValue::Idle, TURN)?;
            let reached = model
                .requests()
                .iter()
                .any(|r| r.contains("A word beside it."));
            let closed = item_now(&daemon, &item)?.map(|a| (a.state, a.close_reason));
            Ok((waits, closed, reached, daemon.in_work("ran").exists()))
        };
        let went = run();
        daemon.explained(went)
    };
    let waits = (
        Some(AttentionState::Open),
        Some(ActivityValue::NeedsApproval),
        true,
    );
    assert_eq!(
        [after(false).unwrap(), after(true).unwrap()],
        [
            (
                waits,
                Some((AttentionState::Closed, Some(AttentionCloseReason::Answered))),
                true,
                true
            ),
            (
                waits,
                Some((
                    AttentionState::Closed,
                    Some(AttentionCloseReason::AnsweredInTui)
                )),
                true,
                false
            ),
        ],
        "open and waiting past the message, then answered from the inbox or at the dialog"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn folds_mail_sent_during_a_turn_into_it_and_leaves_mail_too_long_to_fold_for_a_wake() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let short_body = "A message for the running turn.";
    // Claude Code cuts a fold's text at about 10,000 characters; a wake's arrives whole.
    let long_body = format!("{} END-OF-LONG", "z".repeat(12_000));
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        let events = stream(&daemon)?;
        let short = during_a_tool_call(&daemon, &agent, "fold", short_body)?;
        let held_back = daemon.log().contains(&held_back_from(&agent));
        let came = came(&about(&daemon, &events, &short)?, held_back)?;
        let requests = model.requests();
        let copies = requests.iter().map(|r| r.matches(short_body).count()).max();
        let beside_the_result = requests
            .iter()
            .find(|r| r.contains("tool_result"))
            .is_some_and(|r| r.contains(short_body));
        let long = during_a_tool_call(&daemon, &agent, "long", &long_body)?;
        let long = about(&daemon, &events, &long)?;
        let whole = model.requests().iter().any(|r| r.contains(&long_body));
        Ok((
            came,
            copies,
            beside_the_result,
            (kinds(&long).contains(&"mailbox.seen"), whole),
        ))
    };
    let (came, copies, beside_the_result, long) = daemon.explained(run()).unwrap();
    assert_eq!(
        (came.is_ok(), copies, beside_the_result, long),
        (true, Some(1), came == Ok(Came::Folded), (true, true)),
        "short mail folded beside the tool's result, or woken after a missed or late fold, and \
         read once either way; long mail woken and whole. The short mail came {came:?}"
    );
}

/// How mail sent while a tool call ran reached the agent.
#[derive(Debug, PartialEq, Eq)]
enum Came {
    /// Folded into the turn at the tool call's end: no prompt carried it, so it was never seen.
    Folded,
    /// The fold's hook client gave up on a slow daemon and wrote nothing, so the turn's end took
    /// the unacked offer back and the Stop's waiter woke the agent with it. A fold written whose
    /// ack was lost gives these same events, and the model reads the message twice.
    WokenAfterAMissedFold,
    /// The daemon answered the fold after its hook client had stopped waiting, so it handed
    /// nothing over, said so in its log, and left the message queued for the Stop's waiter to
    /// wake the agent with. Mail never folded at all gives these same events, with no such line.
    HeldBackFromALateFold,
}

/// The line the daemon logs when it holds a fold of `agent`'s mail back from a client gone.
fn held_back_from(agent: &str) -> String {
    format!("held back a fold of agent {agent}'s mail")
}

/// How the message whose events these are came, or its events' kinds when no way fits; a fold
/// held back counts only once the daemon logged one, as `held_back` says.
fn came(events: &[Event], held_back: bool) -> Res<Result<Came, Vec<String>>> {
    const FOLDED: [&str; 4] = [
        "mailbox.queued",
        "mailbox.offered",
        "mailbox.emitted",
        "mailbox.delivered",
    ];
    const WOKEN_AFTER_A_MISSED_FOLD: [&str; 7] = [
        "mailbox.queued",
        "mailbox.offered",
        "mailbox.requeued",
        "mailbox.offered",
        "mailbox.emitted",
        "mailbox.seen",
        "mailbox.delivered",
    ];
    const HELD_BACK_FROM_A_LATE_FOLD: [&str; 5] = [
        "mailbox.queued",
        "mailbox.offered",
        "mailbox.emitted",
        "mailbox.seen",
        "mailbox.delivered",
    ];
    let kinds = kinds(events);
    Ok(if kinds == FOLDED {
        Ok(Came::Folded)
    } else if kinds == WOKEN_AFTER_A_MISSED_FOLD && requeues(events)? == [RequeueReason::NotWritten]
    {
        Ok(Came::WokenAfterAMissedFold)
    } else if kinds == HELD_BACK_FROM_A_LATE_FOLD && held_back {
        Ok(Came::HeldBackFromALateFold)
    } else {
        Err(kinds.into_iter().map(str::to_owned).collect())
    })
}

/// Sends `body` while the agent's turn runs a tool call that waits for a task, then finishes the
/// task: the message's id, once it and the turn's own are delivered.
///
/// The call is one Claude Code runs without asking. A permission request would start a waiter
/// beside it, and that waiter takes any offer that runs after the inbox's answer, so whether the
/// message folded would depend on timing.
fn during_a_tool_call(daemon: &Daemon, agent: &str, key: &str, body: &str) -> Res<String> {
    let task = unassigned_task(daemon, &format!("{key}-gate"))?;
    let first = daemon.mail(
        agent,
        &format!("{key}-tool"),
        &format!("[[fake:bash:bazhen tasks wait {task} done --timeout 60]]"),
    )?;
    // Its wake took the only waiter, and the turn it started waits in the tool call.
    daemon.message_becomes(&first, MailboxState::Seen, TURN)?;
    let sent = daemon.mail(agent, key, body)?;
    finish(daemon, &task, &format!("{key}-done"))?;
    for message in [&first, &sent] {
        daemon.message_becomes(message, MailboxState::Delivered, TURN)?;
    }
    Ok(sent)
}

/// A task the human makes and assigns to nobody, so no mail goes out about it: its id.
fn unassigned_task(daemon: &Daemon, key: &str) -> Res<String> {
    let body = json!({ "idempotencyKey": key, "title": format!("task {key}"), "brief": "A gate." });
    let created: CreateTaskResponse = daemon.call("POST", "/v1/tasks", Some(&body))?.json()?;
    Ok(created.task_id.to_string())
}

/// The human finishes `task` as done.
fn finish(daemon: &Daemon, task: &str, key: &str) -> Res<()> {
    let body = json!({ "idempotencyKey": key, "outcome": "done" });
    let status = daemon
        .call("POST", &format!("/v1/tasks/{task}/finish"), Some(&body))?
        .status;
    if status == 200 {
        Ok(())
    } else {
        Err(format!("finishing {task} answered {status}").into())
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_a_question_answered_in_the_terminal_while_the_inbox_could_answer_it_too() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let terminal = terminal(&launched)?;
        let events = stream(&daemon)?;
        let message = daemon.mail(&agent, "ask", "[[fake:ask]]")?;
        let item = opens(&daemon, FAKE_QUESTION)?;
        let shown = (item.kind.clone(), item.actions.clone());
        let asking = daemon.doing(&agent)?;
        // Enter takes the question's first choice, then submits; none is typed once it closes.
        type_while(&daemon, &terminal, || {
            let open = daemon
                .state()?
                .attention
                .iter()
                .any(|a| a.id == item.id && a.state == AttentionState::Open);
            Ok(open.then(|| "\r".to_owned()))
        })?;
        daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        let closed = item_now(&daemon, &item)?.and_then(|a| a.close_reason);
        Ok((
            shown,
            asking,
            closed,
            around_the_close(&daemon, &events, &agent, item.id.as_str())?,
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (AttentionKind::Question, vec![AttentionAction::Reply]),
            Some(ActivityValue::WaitingInput),
            Some(AttentionCloseReason::AnsweredInTui),
            (Some(ActivityValue::Working), true)
        ),
        "a question to reply to while the agent waits for input, answered in the TUI, which \
         set it working before the close and idle only after"
    );
}

/// The hooks' docs don't say how an `AskUserQuestion` is answered: this holds the answer's form to
/// what the real Claude Code takes, and tells its model.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_claude_codes_question_from_the_inbox_with_the_pick_and_the_humans_words() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let words = "but \"only\" for é\nand not in tests";
    let run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let message = daemon.mail(&agent, "ask", "[[fake:ask]]")?;
        let item = opens(&daemon, FAKE_QUESTION)?;
        let reply = json!({
            "idempotencyKey": "answer",
            "body": format!("SQLite\n\n{words}"),
            "answers": [{ "picks": ["SQLite"], "words": words }],
        });
        let path = format!("/v1/attention/{}/reply", item.id);
        let replied = daemon.call("POST", &path, Some(&reply))?.status;
        daemon.message_becomes(&message, MailboxState::Delivered, TURN)?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        let closed = item_now(&daemon, &item)?.and_then(|a| a.close_reason);
        Ok((replied, closed, results(&model)))
    };
    let (replied, closed, results) = daemon.explained(run()).unwrap();
    assert_eq!(
        (replied, closed),
        (200, Some(AttentionCloseReason::Replied))
    );
    let answered = format!("\"{FAKE_QUESTION}\"=\"SQLite\n\n{words}\"");
    assert!(
        results.iter().any(|result| result.contains(&answered)),
        "{answered} isn't in what the model was told: {results:?}"
    );
}

/// The text of each tool result the model was sent.
fn results(model: &FakeAnthropic) -> Vec<String> {
    let mut results = Vec::new();
    for request in model.requests() {
        let request: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
        let messages = request.get("messages").and_then(|all| all.as_array());
        let blocks = messages
            .into_iter()
            .flatten()
            .filter_map(|message| message.get("content")?.as_array())
            .flatten();
        for block in blocks {
            let is_result = block.get("type").is_some_and(|kind| kind == "tool_result");
            if let Some(content) = block.get("content").filter(|_| is_result) {
                let text = content.as_str();
                let text = text.or_else(|| content.pointer("/0/text")?.as_str());
                results.push(text.unwrap_or_default().to_owned());
            }
        }
    }
    results
}

/// What the agent's activity was just before the item closed, and whether it went idle after.
/// The answer's tool result closes the item before the turn ends.
fn around_the_close(
    daemon: &Daemon,
    events: &EventStream,
    agent: &str,
    item: &str,
) -> Res<(Option<ActivityValue>, bool)> {
    daemon.caught_up(events)?;
    let mut story = Vec::new();
    for frame in events.seen()?.frames {
        let EventFrame::Event { event } = frame else {
            continue;
        };
        if event.entity_id == item {
            story.push(Err(event.kind));
        } else if event.kind == "agent.activity" && event.entity_id == agent {
            let activity: Activity = serde_json::from_value(event.payload)?;
            story.push(Ok(activity.value));
        }
    }
    let closed = story
        .iter()
        .position(|e| e.as_ref().err().is_some_and(|k| k == "attention.closed"))
        .ok_or("the item never closed")?;
    let before = story
        .get(..closed)
        .and_then(|s| s.last())
        .and_then(|e| e.as_ref().ok().copied());
    let idle_after = story
        .iter()
        .skip(closed)
        .any(|e| e.as_ref().ok() == Some(&ActivityValue::Idle));
    Ok((before, idle_after))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_up_on_mail_after_four_failed_turns_and_sends_the_inbox_reply_as_mail() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let agent = agent(&daemon)?.agent_id.to_string();
        let events = stream(&daemon)?;
        let message = daemon.mail(&agent, "fails", "[[fake:error]] This turn always fails.")?;
        // Each offer is woken and seen, and its turn ends in StopFailure, which requeues it.
        daemon.message_becomes(&message, MailboxState::Undeliverable, GIVING_UP)?;
        let story = about(&daemon, &events, &message)?;
        let count = |kind: &str| kinds(&story).iter().filter(|k| **k == kind).count();
        let offers = (
            count("mailbox.offered"),
            count("mailbox.seen"),
            requeues(&story)?,
        );
        let marked = model
            .requests()
            .iter()
            .any(|r| r.contains(&format!("possible re-delivery of {message}")));
        Ok((offers, marked, replied(&daemon, &model)?, agent))
    };
    let (offers, marked, replied, agent) = daemon.explained(run()).unwrap();
    assert_eq!(
        (offers, marked, replied),
        (
            (4, 4, vec![RequeueReason::StopFailed; 4]),
            true,
            (
                true,
                Some(agent),
                Some(AttentionCloseReason::Replied),
                Some(AttentionState::Closed)
            )
        ),
        "four offers each seen and failed, marked as possible re-deliveries; then both items in \
         the inbox, and the reply mail to the agent that reached its model, closing both"
    );
}

/// What the human's reply to an undeliverable item comes to: whether the inbox showed it and the
/// failed turn, open with their actions; whom the reply is for, once it reached the model; the
/// undeliverable item's close reason; and the failed item's state.
type Replied = (
    bool,
    Option<String>,
    Option<AttentionCloseReason>,
    Option<AttentionState>,
);

/// Replies to the open undeliverable item, beside the open failed one. The failed item opens in a
/// write of its own after the one that gives the mail up, so the mail can read as undeliverable
/// before it does.
fn replied(daemon: &Daemon, model: &FakeAnthropic) -> Res<Replied> {
    let mut open = Vec::new();
    wait_within("the undeliverable and failed items open", UP, || {
        open = daemon
            .state()?
            .attention
            .into_iter()
            .filter(|a| a.state == AttentionState::Open)
            .collect();
        let has = |kind| open.iter().any(|a: &Attention| a.kind == kind);
        Ok(has(AttentionKind::Undeliverable) && has(AttentionKind::Failed))
    })?;
    let listed = |kind, actions: &[AttentionAction]| {
        open.iter().any(|a| a.kind == kind && a.actions == actions)
    };
    let shown = listed(
        AttentionKind::Undeliverable,
        &[
            AttentionAction::Reply,
            AttentionAction::Resend,
            AttentionAction::Dismiss,
        ],
    ) && listed(
        AttentionKind::Failed,
        &[AttentionAction::Reply, AttentionAction::Dismiss],
    );
    let of = |kind| {
        open.iter()
            .find(|a| a.kind == kind)
            .map(|a| a.id.to_string())
            .ok_or_else(|| format!("no open {kind:?} item"))
    };
    let (undeliverable, failed) = (
        of(AttentionKind::Undeliverable)?,
        of(AttentionKind::Failed)?,
    );
    let reply: ReplyAttentionResponse = daemon
        .call(
            "POST",
            &format!("/v1/attention/{undeliverable}/reply"),
            Some(&json!({ "idempotencyKey": "reply", "body": "Never mind that, just say hello." })),
        )?
        .json()?;
    let reply = reply.message_id.ok_or("the reply carried no message")?;
    // The failed prompt still sits unanswered before the reply, so the fake model fails the
    // reply's turn too: reaching the model is as far as this agent can show it.
    wait_within("the reply to reach the model", UP, || {
        Ok(model
            .requests()
            .iter()
            .any(|r| r.contains("Never mind that, just say hello.")))
    })?;
    let state = daemon.state()?;
    let item = |id: &str| state.attention.iter().find(|a| a.id.as_str() == id);
    Ok((
        shown,
        state
            .messages
            .iter()
            .find(|m| m.id == reply)
            .map(|m| m.agent_id.to_string()),
        item(&undeliverable).and_then(|a| a.close_reason),
        item(&failed).map(|a| a.state),
    ))
}

/// The longest body the edge takes, in code points: past `MAIL_LIMIT` once Bazhen names its
/// sender or its task above it.
const LONGEST: usize = 20_000;

/// A body the message rule refuses: a bell, then a terminal escape sequence.
const UNSAFE: &str = "a\u{7}b\u{1b}[2Jc";

/// What the human's mail, an agent's and a reply to mail given up on come to: a body the rule
/// refuses gets 400, queues nothing and leaves the item open, and the same key then takes a
/// good one; the longest bodies the edge takes, the human's and an agent's, are delivered.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_unsafe_mail_or_an_unsafe_reply_and_takes_its_retry_and_delivers_the_longest_bodies() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let sender = daemon.launch_up("sender")?.agent_id.to_string();
        let peer = daemon.launch_up("peer")?.agent_id.to_string();
        daemon.agent_running(&peer)?;
        let queued = || -> Res<usize> {
            Ok(daemon
                .state()?
                .messages
                .iter()
                .filter(|m| m.agent_id.as_str() == peer)
                .count())
        };
        let human_mail = |key: &str, body: &str| {
            daemon.call(
                "POST",
                &format!("/v1/agents/{peer}/messages"),
                Some(&json!({ "idempotencyKey": key, "body": body })),
            )
        };
        let before = queued()?;
        let refused_mail = human_mail("b", UNSAFE)?.status;
        let after_refusal = queued()?;
        let retried_mail = human_mail("b", "Rebased; take a look.")?.status;
        let longest = "x".repeat(LONGEST);
        let long_human = human_mail("long-human", &longest)?;
        let long_human = (
            long_human.status,
            long_human.json::<SendMessageResponse>()?.message_id,
        );
        let token = daemon.token_of(&sender)?;
        let long_mail = daemon.call_with(
            "POST",
            &format!("/v1/agents/{peer}/messages"),
            &[("bazhen-agent-token", &token)],
            Some(&json!({ "idempotencyKey": "long-mail", "body": longest })),
        )?;
        let long_mail = (
            long_mail.status,
            long_mail.json::<SendMessageResponse>()?.message_id,
        );
        for id in [&long_human.1, &long_mail.1] {
            daemon.message_becomes(id.as_str(), MailboxState::Delivered, TURN)?;
        }
        // A failed turn's own item closes once the mail is offered again; the item for mail given
        // up on waits for the human.
        let fails = daemon.mail(&peer, "fails", "[[fake:error]] This turn fails.")?;
        daemon.message_becomes(&fails, MailboxState::Undeliverable, GIVING_UP)?;
        let given_up = daemon
            .state()?
            .attention
            .into_iter()
            .find(|a| {
                a.agent_id.as_str() == peer
                    && a.kind == AttentionKind::Undeliverable
                    && a.state == AttentionState::Open
            })
            .ok_or("no open item for the mail given up on")?;
        let reply = |body: &str| {
            daemon.call(
                "POST",
                &format!("/v1/attention/{}/reply", given_up.id),
                Some(&json!({ "idempotencyKey": "reply", "body": body })),
            )
        };
        let refused_reply = reply(UNSAFE)?.status;
        let open_after_refusal = item_now(&daemon, &given_up)?.map(|a| a.state);
        let retried_reply = reply("Never mind, carry on.")?.status;
        Ok((
            (refused_mail, after_refusal - before, retried_mail),
            (long_human.0, long_mail.0),
            (refused_reply, open_after_refusal, retried_reply),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (400, 0, 200),
            (200, 200),
            (400, Some(AttentionState::Open), 200)
        ),
        "the human's unsafe mail refused and its key then taken; the longest mail of the human's \
         and an agent's delivered; an unsafe reply to undeliverable mail refused with its item left open, and its \
         key then taken"
    );
}

/// Launches the agents "one" and "two", each asking to run a tool of its own: their items. Each is
/// prompted at its terminal, since a daemon that starts offers mail still in flight again, and the
/// agent would ask anew for that.
fn two_ask(daemon: &Daemon) -> Res<[Attention; 2]> {
    let ask = |name: &str| -> Res<Attention> {
        let launched = daemon.launch_up(name)?;
        daemon.agent_running(launched.agent_id.as_str())?;
        daemon.prompt(&launched, &format!("[[fake:bash:touch asked-by-{name}]]"))?;
        opens(daemon, &format!("touch asked-by-{name}"))
    };
    Ok([ask("one")?, ask("two")?])
}

/// Two agents' requests, answered once the daemon `goes` and is back: whether each had an item
/// open other than its first, whether the first was told why it was denied, and which tools ran,
/// the second's being allowed.
fn answered_after(goes: fn(&mut Daemon) -> Res<()>) -> Res<(bool, bool, [bool; 2])> {
    let model = FakeAnthropic::start()?;
    let mut daemon = daemon(&model)?;
    let went = (|| {
        let before = two_ask(&daemon)?;
        goes(&mut daemon)?;
        daemon.restart()?;
        let one = opens(&daemon, "touch asked-by-one")?;
        let two = opens(&daemon, "touch asked-by-two")?;
        let anew = one.id != before[0].id && two.id != before[1].id;
        daemon.deny_for(&one, DENIED_FOR)?;
        let told = || model.requests().iter().any(|r| r.contains(DENIED_FOR));
        wait_within("the denied agent to be told", UP, || Ok(told()))?;
        let ran = ["one", "two"].map(|name| daemon.in_work(&format!("asked-by-{name}")));
        let early = ran[1].exists();
        daemon.answer(&two, "allow-two", "allow")?;
        wait_within("the allowed tool to run", UP, || Ok(ran[1].exists()))?;
        Ok((anew, early, ran.map(|file| file.exists())))
    })();
    daemon.explained(went)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_again_after_the_daemon_is_killed_and_each_agent_gets_its_own_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    assert_eq!(
        answered_after(Daemon::crash).unwrap(),
        (true, false, [false, true]),
        "a new item each, the second's tool not run by the first's answer, then run once allowed, \
         and the denied one never"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_again_after_the_daemon_is_stopped_and_each_agent_gets_its_own_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let stops = |daemon: &mut Daemon| {
        daemon.signal(bazhen_test_signal::Signal::TERM)?;
        daemon.ended()?;
        Ok(())
    };
    assert_eq!(
        answered_after(stops).unwrap(),
        (true, false, [false, true]),
        "a new item each, the second's tool not run by the first's answer, then run once allowed, \
         and the denied one never"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_answer_given_as_the_daemon_dies_reaches_its_own_agent_or_is_asked_for_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let [one, _] = two_ask(&daemon)?;
        daemon.answer(&one, "allow-one", "allow")?;
        daemon.crash()?;
        daemon.restart()?;
        opens(&daemon, "touch asked-by-two")?;
        let ran = ["one", "two"].map(|name| daemon.in_work(&format!("asked-by-{name}")));
        // The answer reached the client before the daemon died, or it asks again: never neither.
        let mut asks = false;
        wait_within("the allowed tool to run, or be asked for again", UP, || {
            asks = !daemon.open_naming("touch asked-by-one")?.is_empty();
            Ok(asks || ran[0].exists())
        })?;
        let [one_ran, two_ran] = ran.map(|file| file.exists());
        Ok((asks != one_ran, two_ran))
    };
    let went = run();
    assert_eq!(
        daemon.explained(went).unwrap(),
        (true, false),
        "the allowed tool run or asked for again, not both, and the other agent's never run"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_item_left_over_from_an_outage_runs_nothing_again_and_what_comes_next_brings_the_mail_it_held()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let after = |decision: &str, typed: bool| -> Res<_> {
        let model = FakeAnthropic::start()?;
        let mut daemon = daemon(&model)?;
        let went = (|| {
            let launched = agent(&daemon)?;
            let agent = launched.agent_id.to_string();
            let terminal = terminal(&launched)?;
            daemon.prompt(&launched, "[[fake:bash:echo once >> ran]]")?;
            opens(&daemon, "echo once >> ran")?;
            wait_within("Claude Code's dialog", UP, || {
                Ok(no_choice(&daemon.screen(&terminal)?).is_some())
            })?;
            daemon.crash()?;
            let asked = model.requests().len();
            // A key typed as the dialog redraws can be lost, so it goes again while one shows.
            wait_within("the dialog to take the yes", UP, || {
                let shown = daemon.holder_shows(&terminal)?.screen().join("\n");
                let asks = no_choice(&shown).is_some();
                if asks {
                    daemon.type_on_holder(&terminal, "1")?;
                    thread::sleep(Duration::from_secs(1));
                }
                Ok(!asks)
            })?;
            let ran = daemon.in_work("ran");
            wait_within("the tool to run", UP, || Ok(ran.exists()))?;
            wait_within("the model to be told", UP, || {
                Ok(model.requests().len() > asked)
            })?;
            // The turn's last hook asks once, so it must find no daemon.
            thread::sleep(CLIENT_GONE);
            daemon.restart()?;
            let item = opens(&daemon, "echo once >> ran")?;
            let reached = |text: &str| model.requests().iter().any(|r| r.contains(text));
            let held = daemon.mail(&agent, "held-back", "The first message.")?;
            thread::sleep(CLIENT_GONE);
            let before = reached("The first message.");
            daemon.answer(&item, "left-over", decision)?;
            thread::sleep(CLIENT_GONE);
            let pressed = reached("The first message.");
            if typed {
                daemon.prompt(&launched, "Go on, please.")?;
            } else {
                let next = daemon.mail(&agent, "next", "The second message.")?;
                daemon.message_becomes(&next, MailboxState::Delivered, TURN)?;
            }
            daemon.message_becomes(&held, MailboxState::Delivered, TURN)?;
            Ok((before, pressed, std::fs::read_to_string(&ran)?))
        })();
        daemon.explained(went)
    };
    let expected = || (false, false, "once\n".to_owned());
    assert_eq!(
        [("allow", false), ("deny", true)].map(|(decision, typed)| after(decision, typed).unwrap()),
        [expected(), expected()],
        "mail held back while the item is open and once it is pressed, then brought by the next \
         message or a typed prompt, and the tool run by neither button"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_an_item_asked_again_and_answered_in_the_terminal_until_its_turn_ends() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let terminal = terminal(&launched)?;
        // What the tool prints has the model take 20 s over the reply that ends the turn.
        let slowly = r"printf '[[fake:slow:20000\135\135'";
        daemon.prompt(&launched, &format!("[[fake:bash:touch ran; {slowly}]]"))?;
        opens(&daemon, "touch ran")?;
        daemon.crash()?;
        daemon.restart()?;
        let item = opens(&daemon, "touch ran")?;
        type_while(&daemon, &terminal, || {
            Ok(no_choice(&daemon.screen(&terminal)?).map(|_| "1".to_owned()))
        })?;
        let ran = daemon.in_work("ran");
        wait_within("the tool to run", UP, || Ok(ran.exists()))?;
        let meanwhile = item_now(&daemon, &item)?.map(|a| a.state);
        let mut now = None;
        wait_within("the item to close", TURN, || {
            now = item_now(&daemon, &item)?;
            Ok(now.as_ref().is_none_or(|a| a.state != AttentionState::Open))
        })?;
        Ok((meanwhile, now.and_then(|a| a.close_reason)))
    };
    let went = run();
    assert_eq!(
        daemon.explained(went).unwrap(),
        (
            Some(AttentionState::Open),
            Some(AttentionCloseReason::AnsweredInTui)
        ),
        "open while the turn goes on, and closed as answered in the terminal at its end"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_held_mail_once_and_lets_the_tool_finish_when_an_item_asked_again_is_allowed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let body = "A message for the running turn.";
    let mut run = || -> Res<_> {
        let launched = agent(&daemon)?;
        let agent = launched.agent_id.to_string();
        let command = "echo begun >> ran; sleep 5; echo ended >> ran";
        daemon.prompt(&launched, &format!("[[fake:bash:{command}]]"))?;
        opens(&daemon, command)?;
        daemon.crash()?;
        daemon.restart()?;
        let item = opens(&daemon, command)?;
        let events = stream(&daemon)?;
        let mail = daemon.mail(&agent, "held-back", body)?;
        daemon.answer(&item, "allow-live", "allow")?;
        daemon.message_becomes(&mail, MailboxState::Delivered, TURN)?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, TURN)?;
        let requests = model.requests();
        let copies = requests.iter().map(|r| r.matches(body).count()).max();
        let offered_again = requeues(&about(&daemon, &events, &mail)?)?;
        let ran = std::fs::read_to_string(daemon.in_work("ran"))?;
        Ok((copies, offered_again, ran))
    };
    let went = run();
    assert_eq!(
        daemon.explained(went).unwrap(),
        (Some(1), vec![], "begun\nended\n".to_owned()),
        "the mail read once and offered once, and the tool run once, to its end"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn wakes_an_idle_agent_for_each_of_many_messages_that_each_come_as_its_last_turn_ends() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<usize> {
        let agent = agent(&daemon)?.agent_id.to_string();
        for n in 0..IN_A_ROW {
            let id = daemon.mail(&agent, &format!("m{n}"), &format!("Number {n}."))?;
            if daemon
                .message_becomes(&id, MailboxState::Delivered, Duration::from_secs(10))
                .is_err()
            {
                return Ok(n);
            }
        }
        Ok(IN_A_ROW)
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        IN_A_ROW,
        "the messages that woke it"
    );
}
