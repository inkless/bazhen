//! `agents wait`, `shells wait`, `tasks wait` and `agents send --reply`: the daemon waits, the CLI
//! asks again while it is pending and time is left, and exits by what the wait came to: 0 met,
//! 1 never, 4 bounced, 5 out of time, whether or not the daemon ever answered.

use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::mail::MESSAGE_WAIT_MAX_MS;
use bazhen::bazhen_protocol::{agents, mail, waits};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, MSG, MSG2, OTHER, TASK, agent, shell, snapshot};
use crate::support::{FakeDaemon, Ran, Res, Scene};

const SH1: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const WAITS: &str = "POST /v1/waits";
const NOT_RUNNING: &str = "bazhen is not running; start it with `bazhen start`";
const UNANSWERED: &str = "the daemon didn't answer the wait within 1 s\n";

fn starting_reviewer(s: &Scene) -> Res<()> {
    starting_on(&s.daemon)
}

fn starting_on(daemon: &FakeDaemon) -> Res<()> {
    daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [agent(AGENT, "reviewer", json!({ "state": "starting" }))] })),
    )?;
    Ok(())
}

/// The daemon's answers to the waits, in turn, the last kept once they run out.
fn answers(s: &Scene, each: Vec<Value>) -> Res<()> {
    s.daemon.answer_each::<waits::WaitResponse>(WAITS, each)?;
    Ok(())
}

/// What the CLI asked each wait.
fn asked(s: &Scene) -> Vec<Value> {
    s.daemon
        .calls(WAITS)
        .into_iter()
        .filter_map(|r| r.body)
        .collect()
}

fn timed(s: &Scene, args: &[&str]) -> Res<(Ran, Duration)> {
    let started = Instant::now();
    let ran = s.bazhen(args)?;
    Ok((ran, started.elapsed()))
}

#[test]
fn asks_the_daemon_to_wait_on_the_agent_named_a_second_short_of_the_timeout_and_prints_what_it_says()
-> Res<()> {
    let s = Scene::new()?;
    starting_reviewer(&s)?;
    answers(
        &s,
        vec![json!({ "verdict": "met", "said": format!("reviewer ({AGENT}) is idle") })],
    )?;
    let ran = s.bazhen(&["agents", "wait", "reviewer", "idle", "--timeout", "30"])?;
    assert_eq!(
        ran,
        Ran {
            code: 0,
            stdout: format!("reviewer ({AGENT}) is idle\n"),
            stderr: String::new()
        }
    );
    let [only] = &asked(&s)[..] else {
        return Err(format!("{:?}", asked(&s)).into());
    };
    assert_eq!(
        only["condition"],
        json!({ "on": "agent", "agentId": AGENT, "until": "idle" })
    );
    // A second early, so the daemon's answer arrives within the 30 s.
    let ms = only["timeoutMs"].as_u64().ok_or("no timeoutMs")?;
    assert!((28_501..=29_000).contains(&ms), "{ms}");
    Ok(())
}

#[test]
fn holds_no_one_call_longer_than_the_daemon_takes_and_asks_again_while_pending() -> Res<()> {
    let s = Scene::new()?;
    starting_reviewer(&s)?;
    answers(
        &s,
        vec![json!({ "verdict": "met", "said": "ship it is done" })],
    )?;
    let long = s.bazhen(&["tasks", "wait", TASK, "done", "--timeout", "3600"])?;
    assert_eq!(
        (long.code, asked(&s)[0]["timeoutMs"].as_u64()),
        (0, Some(MESSAGE_WAIT_MAX_MS))
    );
    answers(
        &s,
        vec![
            json!({ "verdict": "pending", "said": "reviewer is starting" }),
            json!({ "verdict": "met", "said": "reviewer is ready" }),
        ],
    )?;
    let again = s.bazhen(&["agents", "wait", "reviewer", "ready"])?;
    assert_eq!(
        (again.code, again.stdout.as_str()),
        (0, "reviewer is ready\n")
    );
    let resumed: Vec<Option<Value>> = asked(&s)[1..]
        .iter()
        .map(|b| b.get("resumed").cloned())
        .collect();
    assert_eq!(resumed, [None, Some(json!(true))]);
    Ok(())
}

#[test]
fn exits_1_when_it_cant_be_met_now_saying_what_the_daemon_said_on_stdout_with_json() -> Res<()> {
    let s = Scene::new()?;
    starting_reviewer(&s)?;
    let never = "reviewer is closed, and can't be running now";
    answers(&s, vec![json!({ "verdict": "never", "said": never })])?;
    let plain = s.bazhen(&["agents", "wait", "reviewer", "running"])?;
    let json = s.bazhen(&["tasks", "wait", TASK, "done", "--json"])?;
    assert_eq!(
        plain,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: format!("{never}\n")
        }
    );
    let printed: Value = serde_json::from_str(&json.stdout)?;
    assert_eq!(
        (json.code, &printed["verdict"], json.stderr.as_str()),
        (1, &json!("never"), "")
    );
    Ok(())
}

/// The timeout bounds the whole command: finding the name, each wait, and a daemon that never
/// answers either.
#[test]
fn exits_5_on_time_saying_where_it_stands_though_the_daemon_never_answers() -> Res<()> {
    let s = Scene::new()?;
    starting_reviewer(&s)?;
    s.daemon.answer_at_its_timeout::<waits::WaitResponse>(
        WAITS,
        json!({ "verdict": "pending", "said": "reviewer is starting" }),
    )?;
    let pending = s.bazhen(&["agents", "wait", "reviewer", "running", "--timeout", "1"])?;
    s.daemon.hang(WAITS);
    let (unanswered, took) = timed(
        &s,
        &["agents", "wait", "reviewer", "running", "--timeout", "1"],
    )?;
    let waits_before = asked(&s).len();
    s.daemon.hang("GET /v1/state");
    let (unfound, found_took) = timed(
        &s,
        &["agents", "wait", "reviewer", "running", "--timeout", "1"],
    )?;
    assert_eq!(
        pending,
        Ran {
            code: 5,
            stdout: String::new(),
            stderr: "reviewer is starting still, after 1 s\n".into()
        }
    );
    for (ran, took) in [(&unanswered, took), (&unfound, found_took)] {
        assert_eq!((ran.code, ran.stderr.as_str()), (5, UNANSWERED));
        assert!(took < Duration::from_millis(1800), "{took:?}");
    }
    assert_eq!(asked(&s).len(), waits_before);
    Ok(())
}

#[test]
fn asks_again_once_the_daemon_is_back_though_it_went_away_mid_wait() -> Res<()> {
    let mut s = Scene::new()?;
    starting_reviewer(&s)?;
    s.daemon.hang(WAITS);
    let mut run = s.start(&["agents", "wait", "reviewer", "running", "--timeout", "10"])?;
    s.daemon.until("a wait", |d| !d.calls(WAITS).is_empty())?;
    s.daemon.stop();
    // Past the first retry, half a second on, so the CLI finds no daemon at least once.
    thread::sleep(Duration::from_millis(800));
    s.daemon_back(|d| {
        starting_on(d)?;
        d.answer::<waits::WaitResponse>(
            WAITS,
            json!({ "verdict": "met", "said": "reviewer is running" }),
        )?;
        Ok(())
    })?;
    assert_eq!(
        run.ended()?,
        Ran {
            code: 0,
            stdout: "reviewer is running\n".into(),
            stderr: String::new()
        }
    );
    Ok(())
}

#[test]
fn waits_on_a_shell_named_and_on_a_task_printing_the_daemons_whole_answer_with_json() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "shells": [shell(SH1, json!({ "name": "build" }))] })),
    )?;
    let closed = json!({ "verdict": "met", "said": "build is closed", "shell": shell(SH1, json!({ "name": "build", "state": "closed" })) });
    let done = json!({ "verdict": "met", "said": format!("\"ship it\" ({TASK}) is done") });
    answers(&s, vec![closed.clone(), done.clone()])?;
    let shell_ran = s.bazhen(&["shells", "wait", "BUILD", "ended", "--json"])?;
    let task_ran = s.bazhen(&["tasks", "wait", TASK, "done", "--json"])?;
    for (ran, answer) in [(&shell_ran, &closed), (&task_ran, &done)] {
        assert_eq!(
            (ran.code, &serde_json::from_str::<Value>(&ran.stdout)?),
            (0, answer)
        );
    }
    let conditions: Vec<Value> = asked(&s)
        .into_iter()
        .map(|b| b["condition"].clone())
        .collect();
    assert_eq!(
        conditions,
        [
            json!({ "on": "shell", "shellId": SH1, "until": "ended" }),
            json!({ "on": "task", "taskId": TASK, "until": "done" }),
        ]
    );
    Ok(())
}

#[test]
fn waits_on_a_task_by_its_short_id_in_either_case() -> Res<()> {
    let s = Scene::new()?;
    answers(
        &s,
        vec![json!({ "verdict": "met", "said": "\"ship it\" (LK-214) is done" })],
    )?;
    let ran = s.bazhen(&["tasks", "wait", "lk-214", "done"])?;
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(
        asked(&s)
            .into_iter()
            .map(|b| b["condition"].clone())
            .collect::<Vec<_>>(),
        [json!({ "on": "task", "taskId": "LK-214", "until": "done" })]
    );
    Ok(())
}

/// Each is refused before any wait: a usage error exits 2, a target the daemon hasn't 1, and no
/// daemon 3.
#[test]
fn refuses_a_wait_it_cant_ask_before_asking() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({
            "agents": [agent(AGENT, "reviewer", json!({ "state": "starting" }))],
            "shells": [shell(SH1, json!({}))],
        })),
    )?;
    let refused: &[(&[&str], i32, &str)] = &[
        (
            &["agents", "wait", "reviewer", "creating"],
            2,
            "an agent is waited on to be starting, running, exited, unknown, lost, closing, closed, failed, ended, ready, or idle; not creating",
        ),
        (
            &["shells", "wait", SH1, "idle"],
            2,
            "a shell is waited on to be creating, running, exited, unknown, lost, closing, closed, failed, or ended; not idle",
        ),
        (
            &["tasks", "wait", TASK, "cancelled"],
            2,
            "a task is waited on to be done; not cancelled",
        ),
        (
            &["tasks", "wait", "ship-it", "done"],
            2,
            "<task> is a task's id, not ship-it",
        ),
        (
            &["agents", "wait", "nobody", "running"],
            1,
            "the daemon has no agent nobody",
        ),
        (
            &["shells", "wait", "reviewer", "running"],
            1,
            "the daemon has no open shell reviewer",
        ),
        (
            &["agents", "wait", "reviewer", "running", "--timeout", "soon"],
            2,
            "--timeout is whole seconds, not soon",
        ),
        (
            &["agents", "wait", "reviewer"],
            2,
            "missing what to wait for",
        ),
        (
            &["agents", "wait", "reviewer", "idle", "now"],
            2,
            "agents wait takes no now",
        ),
        (
            &["tasks", "wait", TASK, "done", "--all"],
            2,
            "tasks wait takes no --all",
        ),
    ];
    for (argv, code, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (*code, Some(*says)),
            "{argv:?}"
        );
    }
    assert_eq!(asked(&s), Vec::<Value>::new());
    s.daemon.stop();
    // Refused before any call: with no daemon, it is still a usage error.
    let zero = s.bazhen(&["agents", "wait", "reviewer", "running", "--timeout", "0"])?;
    assert_eq!(
        (zero.code, zero.stderr.lines().next()),
        (2, Some("--timeout is at least 1 s"))
    );
    for argv in [
        &["agents", "wait", "reviewer", "running"][..],
        &["tasks", "wait", TASK, "done"],
    ] {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (3, Some(NOT_RUNNING)),
            "{argv:?}"
        );
    }
    Ok(())
}

/// The send `--reply` makes, from an agent: the daemon takes it, and queues the message.
fn sent(s: &Scene) -> Res<()> {
    s.daemon.takes(Some(AGENT))?;
    s.daemon.answer::<mail::SendMessageResponse>(
        &format!("POST /v1/agents/{OTHER}/messages"),
        json!({ "messageId": MSG, "eventIds": [1] }),
    )?;
    Ok(())
}

#[test]
fn send_reply_sends_then_waits_printing_who_replied_and_its_id_but_not_its_text() -> Res<()> {
    let s = Scene::new()?;
    sent(&s)?;
    answers(
        &s,
        vec![
            json!({ "verdict": "met", "said": format!("worker ({OTHER}) replied"), "replyId": MSG2 }),
        ],
    )?;
    let ran = s.bazhen(&["agents", "send", OTHER, "review", "this", "--reply"])?;
    assert_eq!(
        ran,
        Ran {
            code: 0,
            stdout: format!("worker ({OTHER}) replied: {MSG2}\n"),
            stderr: format!("sent {MSG} to {OTHER}\nwaiting up to 60 s for a reply\n"),
        }
    );
    let conditions: Vec<Value> = asked(&s)
        .into_iter()
        .map(|b| b["condition"].clone())
        .collect();
    assert_eq!(conditions, [json!({ "on": "reply", "messageId": MSG })]);
    Ok(())
}

#[test]
fn send_reply_with_json_prints_the_replys_wait_as_json() -> Res<()> {
    let s = Scene::new()?;
    sent(&s)?;
    let said = format!("worker ({OTHER}) replied");
    answers(
        &s,
        vec![json!({ "verdict": "met", "said": said, "replyId": MSG2 })],
    )?;
    let ran = s.bazhen(&["agents", "send", OTHER, "hi", "--reply", "--json"])?;
    let printed: Option<Value> = serde_json::from_str(&ran.stdout).ok();
    assert_eq!(
        (ran.code, printed.map(|p| p["replyId"].clone()), ran.stderr),
        (
            0,
            Some(json!(MSG2)),
            format!("sent {MSG} to {OTHER}\nwaiting up to 60 s for a reply\n")
        ),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn send_reply_exits_4_when_the_message_bounced_and_5_when_no_reply_came_in_time() -> Res<()> {
    let s = Scene::new()?;
    sent(&s)?;
    answers(
        &s,
        vec![json!({ "verdict": "bounced", "said": "the message to worker bounced" })],
    )?;
    let bounced = s.bazhen(&["agents", "send", OTHER, "hi", "--reply"])?;
    s.daemon.answer_at_its_timeout::<waits::WaitResponse>(
        WAITS,
        json!({ "verdict": "pending", "said": "worker hasn't replied" }),
    )?;
    let late = s.bazhen(&["agents", "send", OTHER, "hi", "--reply", "--timeout", "1"])?;
    assert_eq!((bounced.code, late.code), (4, 5));
    assert_eq!(
        late.stderr.lines().last(),
        Some("worker hasn't replied still, after 1 s")
    );
    Ok(())
}

#[test]
fn send_reply_exits_5_on_time_though_the_daemon_never_says_who_calls_or_never_takes_the_send()
-> Res<()> {
    let s = Scene::new()?;
    s.daemon.hang("GET /v1/caller");
    let unsaid = s.bazhen(&["agents", "send", OTHER, "hi", "--reply", "--timeout", "1"])?;
    s.daemon.takes(Some(AGENT))?;
    s.daemon.hang(&format!("POST /v1/agents/{OTHER}/messages"));
    let untaken = s.bazhen(&["agents", "send", OTHER, "hi", "--reply", "--timeout", "1"])?;
    for ran in [unsaid, untaken] {
        assert_eq!((ran.code, ran.stderr.as_str()), (5, UNANSWERED));
    }
    assert_eq!(asked(&s), Vec::<Value>::new());
    Ok(())
}

#[test]
fn send_reply_with_a_file_exits_5_on_time_though_the_daemon_never_says_whose_call_or_its_state()
-> Res<()> {
    let s = Scene::new()?;
    std::fs::write(s.dir.join("notes.md"), "inside")?;
    let reply = [
        "agents",
        "send",
        OTHER,
        "--file",
        "notes.md",
        "--reply",
        "--timeout",
        "1",
    ];
    s.daemon.hang("GET /v1/caller");
    let began = Instant::now();
    let unsaid = s.bazhen(&reply)?;
    let unsaid_took = began.elapsed();
    s.daemon.takes(Some(AGENT))?;
    s.daemon.hang("GET /v1/state");
    let began = Instant::now();
    let stateless = s.bazhen(&reply)?;
    let stateless_took = began.elapsed();
    for ran in [unsaid, stateless] {
        assert_eq!((ran.code, ran.stderr.as_str()), (5, UNANSWERED));
    }
    assert!(
        unsaid_took < Duration::from_secs(4) && stateless_took < Duration::from_secs(4),
        "--timeout 1 holds the lookups a file needs: {unsaid_took:?}, {stateless_took:?}"
    );
    assert_eq!(asked(&s), Vec::<Value>::new());
    Ok(())
}

#[test]
fn send_reply_refuses_the_human_and_reply_beside_wait_or_on_tasks_send_before_sending() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(None)?;
    let refused: &[(&[&str], &str)] = &[
        (
            &["agents", "send", OTHER, "hi", "--reply"],
            "agents send --reply runs inside an agent Bazhen launched: only an agent can be replied to",
        ),
        (
            &["agents", "send", OTHER, "hi", "--reply", "--wait"],
            "give --wait or --reply, not both: a reply comes after the message arrives",
        ),
        (
            &["tasks", "send", TASK, "hi", "--reply"],
            "--reply is for agents send",
        ),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (2, Some(*says)),
            "{argv:?}"
        );
    }
    assert!(
        s.daemon.routes().iter().all(|r| !r.contains("/messages")),
        "{:?}",
        s.daemon.routes()
    );
    Ok(())
}
