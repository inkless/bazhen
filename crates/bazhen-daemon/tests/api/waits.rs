//! An agent waiting on another through the CLI: until it is idle, a task it delegated is done, or
//! its message is answered.

use std::thread;

use bazhen_protocol::mail::MailboxState;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

use crate::support::{Daemon, Res, printed_after};

/// How a run of the CLI exited.
type Code = Option<i32>;

/// The message the coordinator sends the worker: its id, once the send has exited 0.
fn sent(daemon: &Daemon, coordinator: &str, worker: &str, body: &str) -> Res<String> {
    let ran = daemon.as_agent(coordinator, &["agents", "send", worker, body])?;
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

/// The coordinator's wait on the worker going idle, once sent mail: its code, whether it said
/// so, and the mail's state as it woke.
fn idle(
    daemon: &Daemon,
    coordinator: &str,
    worker: &str,
) -> Res<(Code, bool, Option<MailboxState>)> {
    let id = sent(daemon, coordinator, worker, "Rebase.")?;
    let waited = daemon.as_agent(
        coordinator,
        &["agents", "wait", worker, "idle", "--timeout", "25"],
    )?;
    Ok((
        waited.code,
        waited.out().contains(&format!("({worker}) is idle")),
        message(daemon, &id)?.map(|m| m.0),
    ))
}

/// The coordinator's waits on a subtask it delegated to the worker: one that times out while it
/// is open, the worker's `done`, and one that wakes on it.
fn task_done(daemon: &Daemon, coordinator: &str, worker: &str) -> Res<(Code, Code, Code, bool)> {
    let task = daemon.task("task", coordinator, "coordinator")?;
    let delegated = daemon.as_agent(
        coordinator,
        &[
            "tasks",
            "delegate",
            worker,
            "--task",
            &task,
            "--title",
            "Pin Node",
            "--brief",
            "Pin Node 24 in CI.",
        ],
    )?;
    let subtask = printed_after(&delegated.out(), "delegated ")?;
    let wait_done = |timeout: &str| {
        daemon.as_agent(
            coordinator,
            &["tasks", "wait", &subtask, "done", "--timeout", timeout],
        )
    };
    let open = wait_done("1")?;
    // The wait may register after the `done`, and then returns at once: the daemon shows no
    // pending waits to hold the `done` back for, as the TS couldn't either.
    thread::scope(|s| {
        let waiting = s.spawn(|| wait_done("25"));
        let done = daemon.as_agent(worker, &["tasks", "done", &subtask, "--note", "Pinned."])?;
        let waited = waiting.join().map_err(|_| "the wait panicked")??;
        Ok((
            open.code,
            done.code,
            waited.code,
            waited.out().contains("is done"),
        ))
    })
}

/// The coordinator's send with `--reply`, which the worker's turn answers: its code, and whom
/// the reply is for.
fn reply(daemon: &Daemon, coordinator: &str, worker: &str) -> Res<(Code, Option<String>)> {
    let answer = format!("[[fake:bash:bazhen agents send {coordinator} Rebased]]");
    let asked = daemon.as_agent(
        coordinator,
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

/// A wait on a reply to the coordinator's message, by the worker and by the human: their
/// statuses.
fn reply_waits(daemon: &Daemon, coordinator: &str, worker: &str) -> Res<(u16, u16)> {
    let id = sent(daemon, coordinator, worker, "Thanks.")?;
    let body = json!({ "condition": { "on": "reply", "messageId": id }, "timeoutMs": 1000 });
    let token = daemon.token_of(worker)?;
    let as_worker = daemon.call_with(
        "POST",
        "/v1/waits",
        &[("bazhen-agent-token", &token)],
        Some(&body),
    )?;
    let as_human = daemon.call("POST", "/v1/waits", Some(&body))?;
    Ok((as_worker.status, as_human.status))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn wakes_on_an_agent_idle_past_its_mail_a_delegated_task_done_and_a_reply_from_its_receiver_only() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())]).unwrap();
    let run = || -> Res<_> {
        let coordinator = daemon.launch_up("coordinator")?.agent_id.to_string();
        let worker = daemon.launch_up("worker")?.agent_id.to_string();
        Ok((
            idle(&daemon, &coordinator, &worker)?,
            task_done(&daemon, &coordinator, &worker)?,
            reply(&daemon, &coordinator, &worker)?,
            reply_waits(&daemon, &coordinator, &worker)?,
            coordinator,
        ))
    };
    let (idle, task, reply, refused, coordinator) = daemon.explained(run()).unwrap();
    assert_eq!(
        (idle, task, reply, refused),
        (
            // Idle before the message arrived would be the turn before it.
            (Some(0), true, Some(MailboxState::Delivered)),
            (Some(5), Some(0), Some(0), true),
            (Some(0), Some(coordinator)),
            (403, 403)
        ),
        "the idle wait past delivery, the task wait open then done, the reply's receiver, and a \
         reply wait refused the worker and the human"
    );
}
