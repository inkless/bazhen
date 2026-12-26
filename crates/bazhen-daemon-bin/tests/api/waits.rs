//! An agent waiting on another through the CLI: until it is idle, a task it started is done, or
//! its message is answered.

use std::thread;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{ActivityValue, AgentState};
use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{Daemon, Res, Started, UP, printed_after};

/// How a run of the CLI exited.
type Code = Option<i32>;

/// The message the lead sends the worker: its id, once the send has exited 0.
fn sent(daemon: &Daemon, lead: &str, worker: &str, body: &str) -> Res<String> {
    let ran = daemon.as_agent(lead, &["agents", "send", worker, body])?;
    if ran.code != Some(0) {
        return Err(format!("the send exited {:?}: {}", ran.code, ran.out()).into());
    }
    printed_after(&ran.out(), "sent ")
}

/// The message's state, and who it is for.
fn message(daemon: &Daemon, id: &str) -> Res<Option<(MailboxState, String)>> {
    Ok(daemon
        .state()?
        .messages
        .into_iter()
        .find(|m| m.id.as_str() == id)
        .map(|m| (m.state, m.agent_id.to_string())))
}

/// The lead's wait on the worker going idle, once sent mail: its code, whether it said
/// so, and the mail's state as it woke.
fn idle(daemon: &Daemon, lead: &str, worker: &str) -> Res<(Code, bool, Option<MailboxState>)> {
    let id = sent(daemon, lead, worker, "Rebase.")?;
    let waited = daemon.as_agent(lead, &["agents", "wait", worker, "idle", "--timeout", "25"])?;
    Ok((
        waited.code,
        waited.out().contains(&format!("({worker}) is idle")),
        message(daemon, &id)?.map(|m| m.0),
    ))
}

/// The lead's waits on the part it started on the worker: one that times out while it
/// is open, the worker's `done`, and one that wakes on it.
fn task_done(daemon: &Daemon, lead: &str, part: &Started) -> Res<(Code, Code, Code, bool)> {
    let (subtask, worker) = (part.task.as_str(), part.id());
    let wait_done = |timeout: &str| {
        daemon.as_agent(
            lead,
            &["tasks", "wait", subtask, "done", "--timeout", timeout],
        )
    };
    let open = wait_done("1")?;
    // The wait may register after the `done`, and then returns at once: the daemon shows no
    // pending waits to hold the `done` back for, as the TS couldn't either.
    thread::scope(|s| {
        let waiting = s.spawn(|| wait_done("25"));
        let done = daemon.as_agent(worker, &["tasks", "done", subtask, "--note", "Pinned."])?;
        let waited = waiting.join().map_err(|_| "the wait panicked")??;
        Ok((
            open.code,
            done.code,
            waited.code,
            waited.out().contains("is done"),
        ))
    })
}

/// The lead's send with `--reply`, which the worker's turn answers: its code, and whom
/// the reply is for.
fn reply(daemon: &Daemon, lead: &str, worker: &str) -> Res<(Code, Option<String>)> {
    let answer = format!("[[fake:bash:bazhen agents send {lead} Rebased]]");
    let asked = daemon.as_agent(
        lead,
        &[
            "agents",
            "send",
            worker,
            &answer,
            "--reply",
            "--timeout",
            "25",
        ],
    )?;
    let id = printed_after(&asked.out(), "replied: ")?;
    Ok((asked.code, message(daemon, &id)?.map(|m| m.1)))
}

/// A wait on a reply to the lead's message, by the worker and by the human, then the human's on a
/// message never sent: their statuses.
fn reply_waits(daemon: &Daemon, lead: &str, worker: &str) -> Res<[u16; 3]> {
    let id = sent(daemon, lead, worker, "Thanks.")?;
    let on =
        |id: &str| json!({ "condition": { "on": "reply", "messageId": id }, "timeoutMs": 1000 });
    let body = on(&id);
    let token = daemon.token_of(worker)?;
    let as_worker = daemon.call_with(
        "POST",
        "/v1/waits",
        &[("bazhen-agent-token", &token)],
        Some(&body),
    )?;
    let as_human = daemon.call("POST", "/v1/waits", Some(&body))?;
    let unsent = on("msg_01900000000070008000000000000001");
    let on_none = daemon.call("POST", "/v1/waits", Some(&unsent))?;
    Ok([as_worker.status, as_human.status, on_none.status])
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn wakes_on_an_agent_idle_past_its_mail_a_part_done_and_a_reply_from_its_receiver_only() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let leading = daemon.started("task", "claude-code", "lead")?;
        let part = daemon.part(leading.id(), &leading.task, "claude-code")?;
        let (lead, worker) = (leading.id(), part.id());
        Ok((
            idle(&daemon, lead, worker)?,
            task_done(&daemon, lead, &part)?,
            reply(&daemon, lead, worker)?,
            reply_waits(&daemon, lead, worker)?,
            lead.to_owned(),
        ))
    };
    let (idle, task, reply, waits, lead) = daemon.explained(run()).unwrap();
    assert_eq!(
        (idle, task, reply, waits),
        (
            // Idle before the message arrived would be the turn before it.
            (Some(0), true, Some(MailboxState::Delivered)),
            (Some(5), Some(0), Some(0), true),
            (Some(0), Some(lead)),
            [200, 200, 404]
        ),
        "the idle wait past delivery, the task wait open then done, the reply's receiver, and a \
         reply wait taken from the worker and the human but on no message never sent"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ends_a_leads_wait_on_a_worker_killed_in_the_middle_of_its_turn() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let leading = daemon.started("task", "claude-code", "lead")?;
        let part = daemon.part(leading.id(), &leading.task, "claude-code")?;
        let (lead, worker) = (leading.id(), part.id());
        sent(&daemon, lead, worker, "[[fake:slow:60000]] go")?;
        daemon.doing_becomes(worker, ActivityValue::Working, UP)?;
        daemon.signal_agent(worker, Signal::Sigkill)?;
        // The daemon looks at what runs every 5 s. Waiting only once it has seen this keeps the
        // test short where the wait fails to end.
        daemon.agent_becomes(worker, AgentState::Exited)?;
        let waited =
            daemon.as_agent(lead, &["agents", "wait", worker, "idle", "--timeout", "2"])?;
        let why = "is exited, and can't be idle until it is started again";
        Ok((waited.code, waited.stderr.contains(why)))
    };
    assert_eq!(daemon.explained(run()).unwrap(), (Some(1), true));
}
