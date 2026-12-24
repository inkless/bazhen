//! `bazhen agents send` and `tasks send`: one text, from the words or a file, sent once under a
//! fresh key; with `--wait`, the id said before the wait so no message is lost, and an exit status
//! that tells a script how the message stands.

use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;

use bazhen::bazhen_protocol::{agents, mail, tasks};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, MSG, MSG2, OTHER, TASK, agent, snapshot};
use crate::support::{KEY, Ran, Res, Scene, masked};

const AS_AGENT: &[(&str, &str)] = &[("BAZHEN_AGENT_ID", AGENT)];
const WAIT: &str = "POST /v1/messages/wait";

fn to_agent(agent: &str) -> String {
    format!("POST /v1/agents/{agent}/messages")
}

fn to_task() -> String {
    format!("POST /v1/tasks/{TASK}/messages")
}

fn send(s: &Scene, argv: &[&str]) -> Res<Ran> {
    s.bazhen_with(&[&["agents", "send"][..], argv].concat(), AS_AGENT)
}

fn task_send(s: &Scene, argv: &[&str]) -> Res<Ran> {
    s.bazhen_with(&[&["tasks", "send"][..], argv].concat(), AS_AGENT)
}

/// The daemon takes a message to `agent` as MSG.
fn takes_message(s: &Scene, agent: &str) -> Res<()> {
    s.daemon.answer::<mail::SendMessageResponse>(
        &to_agent(agent),
        json!({ "messageId": MSG, "eventIds": [1] }),
    )?;
    Ok(())
}

/// The wait answers each message as in `state`.
fn waited(s: &Scene, states: &[(&str, &str, &str)]) -> Res<()> {
    let messages: Vec<Value> = states
        .iter()
        .map(|(id, agent, state)| json!({ "id": id, "agentId": agent, "state": state }))
        .collect();
    s.daemon
        .answer::<mail::WaitMessagesResponse>(WAIT, json!({ "messages": messages }))?;
    Ok(())
}

fn broadcast(s: &Scene, sent: &[(&str, &str)], skipped: bool) -> Res<()> {
    let sent: Vec<Value> = sent
        .iter()
        .map(|(agent, id)| json!({ "agentId": agent, "messageId": id }))
        .collect();
    let skipped = if skipped {
        json!([{ "agentId": AGENT, "reason": "it is closing" }])
    } else {
        json!([])
    };
    s.daemon.answer::<tasks::BroadcastMessageResponse>(
        &to_task(),
        json!({ "sent": sent, "skipped": skipped, "eventIds": [1] }),
    )?;
    Ok(())
}

fn bodies(s: &Scene, route: &str) -> Vec<Value> {
    s.daemon
        .calls(route)
        .iter()
        .filter_map(|r| r.body.as_ref())
        .map(masked)
        .collect()
}

#[test]
fn agents_send_sends_the_words_as_one_message_or_a_files_text_and_says_what_it_sent() -> Res<()> {
    let s = Scene::new()?;
    fs::write(s.dir.join("notes.md"), "from a file\n")?;
    s.daemon.takes_agent_in(AGENT, &s.dir)?;
    takes_message(&s, OTHER)?;
    let words = send(&s, &[OTHER, "Is", "the", "build", "green?"])?;
    let file = send(&s, &[OTHER, "--file", "notes.md"])?;
    assert_eq!(
        (words.code, words.stdout),
        (0, format!("sent {MSG} to {OTHER}\n"))
    );
    assert_eq!(file.code, 0);
    assert_eq!(
        bodies(&s, &to_agent(OTHER)),
        [
            json!({ "idempotencyKey": KEY, "body": "Is the build green?" }),
            json!({ "idempotencyKey": KEY, "body": "from a file\n" }),
        ]
    );
    Ok(())
}

#[test]
fn agents_send_says_the_agent_by_the_name_it_was_given() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes_agent_in(AGENT, &s.dir)?;
    takes_message(&s, "dev-27")?;
    waited(&s, &[(MSG, OTHER, "seen")])?;
    let plain = send(&s, &["dev-27", "hi"])?;
    let waiting = send(&s, &["dev-27", "hi", "--wait"])?;
    assert_eq!(
        [plain, waiting],
        [
            Ran {
                code: 0,
                stdout: format!("sent {MSG} to dev-27\n"),
                stderr: String::new()
            },
            Ran {
                code: 0,
                stdout: format!("{MSG} to dev-27: seen\n"),
                stderr: format!("sent {MSG} to dev-27\nwaiting up to 60 s\n"),
            },
        ]
    );
    Ok(())
}

#[test]
fn agents_send_takes_a_message_to_oneself_but_refuses_to_wait_on_one_saying_why() -> Res<()> {
    let s = Scene::new()?;
    s.daemon
        .takes(Some(AGENT))?
        .answer::<agents::StateSnapshot>(
            "GET /v1/state",
            snapshot(json!({ "agents": [
                agent(OTHER, "dev-27", json!({ "state": "closed" })),
                agent(AGENT, "dev-27", json!({})),
            ] })),
        )?;
    let wait = "you can't --wait on a message to yourself: it reaches you as your turn goes on, \
                which waiting holds up; send it without --wait";
    let reply = "you can't wait for a --reply to a message to yourself: only you could give it; \
                 send it without --reply";
    for (to, option, says) in [
        (AGENT, "--wait", wait),
        ("DEV-27", "--wait", wait),
        (AGENT, "--reply", reply),
        ("DEV-27", "--reply", reply),
    ] {
        let ran = send(&s, &[to, "check the build", option])?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (2, Some(says)),
            "{to} {option}"
        );
    }
    let routes = s.daemon.routes();
    assert!(
        routes.iter().all(|r| !r.contains("/messages")),
        "{routes:?}"
    );

    takes_message(&s, AGENT)?;
    let alone = send(&s, &[AGENT, "check the build"])?;
    assert_eq!(
        (alone.code, alone.stdout),
        (0, format!("sent {MSG} to {AGENT}\n"))
    );
    Ok(())
}

#[test]
fn wait_sends_as_ever_where_the_daemon_cant_say_whose_call_it_is_or_whom_the_name_is() -> Res<()> {
    let refused = json!({ "error": "unavailable", "message": "stopping" });
    let unknown: fn(&Scene, &Value) -> Res<()> = |_, _| Ok(());
    let no_caller: fn(&Scene, &Value) -> Res<()> = |s, refused| {
        s.daemon.fail("GET /v1/caller", 503, refused.clone())?;
        Ok(())
    };
    let no_state: fn(&Scene, &Value) -> Res<()> = |s, refused| {
        s.daemon
            .takes(Some(AGENT))?
            .fail("GET /v1/state", 503, refused.clone())?;
        Ok(())
    };
    for (case, set) in [
        ("a daemon without the call", unknown),
        ("a refused caller", no_caller),
        ("a refused state", no_state),
    ] {
        let s = Scene::new()?;
        s.daemon.answer::<mail::SendMessageResponse>(
            &to_agent("dev-27"),
            json!({ "messageId": MSG, "eventIds": [1] }),
        )?;
        waited(&s, &[(MSG, OTHER, "seen")])?;
        set(&s, &refused)?;
        let ran = send(&s, &["dev-27", "hi", "--wait"])?;
        assert_eq!(
            (ran.code, ran.stdout),
            (0, format!("{MSG} to dev-27: seen\n")),
            "{case}: {}",
            ran.stderr
        );
    }
    Ok(())
}

#[test]
fn wait_says_what_it_sent_first_waits_as_long_as_asked_from_none_to_ten_minutes() -> Res<()> {
    let s = Scene::new()?;
    takes_message(&s, OTHER)?;
    waited(&s, &[(MSG, OTHER, "seen")])?;
    let ten = send(&s, &[OTHER, "hi", "--wait", "--timeout", "10"])?;
    for timeout in [None, Some("0"), Some("600")] {
        let mut argv = vec![OTHER, "hi", "--wait"];
        argv.extend(timeout.iter().flat_map(|t| ["--timeout", t]));
        assert_eq!(send(&s, &argv)?.code, 0, "{timeout:?}");
    }
    assert_eq!(
        ten,
        Ran {
            code: 0,
            stdout: format!("{MSG} to {OTHER}: seen\n"),
            stderr: format!("sent {MSG} to {OTHER}\nwaiting up to 10 s\n"),
        }
    );
    let timeouts: Vec<Value> = bodies(&s, WAIT);
    assert_eq!(
        timeouts,
        [10_000, 60_000, 0, 600_000].map(|ms| json!({ "messageIds": [MSG], "timeoutMs": ms }))
    );
    Ok(())
}

#[test]
fn wait_says_what_it_sent_though_the_wait_then_fails() -> Res<()> {
    let s = Scene::new()?;
    takes_message(&s, OTHER)?;
    s.daemon.fail(
        WAIT,
        503,
        json!({ "error": "unavailable", "message": "stopping" }),
    )?;
    let ran = send(&s, &[OTHER, "hi", "--wait"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(
        ran.stderr
            .starts_with(&format!("sent {MSG} to {OTHER}\nwaiting up to 60 s\n")),
        "{}",
        ran.stderr
    );
    Ok(())
}

/// The exit statuses triage's send gives, which scripts already read.
#[test]
fn wait_exits_as_the_message_stands() -> Res<()> {
    let s = Scene::new()?;
    takes_message(&s, OTHER)?;
    for (state, code) in [
        ("seen", 0),
        ("delivered", 0),
        ("undeliverable", 4),
        ("queued", 5),
        ("offered", 5),
        ("queued_in_codex", 5),
    ] {
        waited(&s, &[(MSG, OTHER, state)])?;
        let ran = send(&s, &[OTHER, "hi", "--wait"])?;
        assert_eq!(
            (ran.code, ran.stdout),
            (code, format!("{MSG} to {OTHER}: {state}\n")),
            "{state}"
        );
    }
    Ok(())
}

#[test]
fn tasks_send_sends_one_text_to_the_tasks_assignees_whatever_options_come_before_the_task()
-> Res<()> {
    let s = Scene::new()?;
    broadcast(&s, &[(OTHER, MSG)], false)?;
    s.daemon.takes_agent_in(AGENT, &s.dir)?;
    fs::write(s.dir.join("m.md"), "file text")?;
    let words = task_send(&s, &[TASK, "Rebase", "now."])?;
    let file = task_send(&s, &["--file", "m.md", TASK])?;
    let piped = s.bazhen_fed(
        &["tasks", "send", TASK, "--file", "/dev/stdin"],
        AS_AGENT,
        "from a pipe\n",
    )?;
    assert_eq!(
        (words.code, words.stdout),
        (0, format!("sent {MSG} to {OTHER}\n"))
    );
    assert_eq!([file.code, piped.code], [0, 0]);
    assert_eq!(
        bodies(&s, &to_task()),
        ["Rebase now.", "file text", "from a pipe\n"]
            .map(|body| json!({ "idempotencyKey": KEY, "body": body }))
    );
    Ok(())
}

#[test]
fn tasks_send_exits_as_bounced_when_it_skipped_anyone_and_waits_on_nothing_it_didnt_send() -> Res<()>
{
    let skipped = format!("skipped {AGENT}: it is closing\n");
    let s = Scene::new()?;
    broadcast(&s, &[(OTHER, MSG)], true)?;
    let some = task_send(&s, &[TASK, "hi"])?;
    waited(&s, &[(MSG, OTHER, "seen")])?;
    let landed = task_send(&s, &[TASK, "hi", "--wait"])?;
    broadcast(&s, &[], true)?;
    let none = task_send(&s, &[TASK, "hi"])?;
    let none_waiting = task_send(&s, &[TASK, "hi", "--wait"])?;
    assert_eq!(
        [some, landed, none, none_waiting].map(|r| (r.code, r.stdout)),
        [
            (4, format!("sent {MSG} to {OTHER}\n{skipped}")),
            (4, format!("{skipped}{MSG} to {OTHER}: seen\n")),
            (4, skipped.clone()),
            (4, skipped.clone()),
        ]
    );
    assert_eq!(s.daemon.calls(WAIT).len(), 1);
    Ok(())
}

#[test]
fn tasks_send_waits_on_every_message_and_exits_with_the_worst() -> Res<()> {
    let s = Scene::new()?;
    broadcast(&s, &[(OTHER, MSG), (AGENT, MSG2)], false)?;
    for (first, second, code) in [
        ("seen", "delivered", 0),
        ("seen", "queued", 5),
        ("queued", "undeliverable", 4),
    ] {
        waited(&s, &[(MSG, OTHER, first), (MSG2, AGENT, second)])?;
        let ran = task_send(&s, &[TASK, "hi", "--wait"])?;
        assert_eq!(
            (ran.code, ran.stderr),
            (
                code,
                format!("sent {MSG} to {OTHER}\nsent {MSG2} to {AGENT}\nwaiting up to 60 s\n")
            ),
            "{first} {second}"
        );
    }
    assert_eq!(bodies(&s, WAIT).len(), 3);
    assert!(
        bodies(&s, WAIT)
            .iter()
            .all(|b| *b == json!({ "messageIds": [MSG, MSG2], "timeoutMs": 60_000 })),
        "{:?}",
        bodies(&s, WAIT)
    );
    Ok(())
}

#[test]
fn tasks_send_refuses_sending_nothing_a_file_that_isnt_a_whole_readable_message() -> Res<()> {
    let s = Scene::new()?;
    let fifo = s.dir.join("fifo");
    assert!(Command::new("mkfifo").arg(&fifo).status()?.success());
    let big = s.dir.join("big");
    fs::write(&big, "x".repeat((1 << 20) + 1))?;
    let (fifo, big) = (fifo.display().to_string(), big.display().to_string());
    for (path, why) in [
        ("/dev/zero", "not a regular file"),
        (fifo.as_str(), "not a regular file"),
        (big.as_str(), "more than 1048576 bytes"),
    ] {
        let ran = task_send(&s, &[TASK, "--file", path])?;
        assert_eq!(
            ran,
            Ran {
                code: 1,
                stdout: String::new(),
                stderr: format!("can't read {path}: {why}\n")
            }
        );
    }
    let missing = task_send(&s, &[TASK, "--file", "missing.md"])?;
    assert_eq!((missing.code, missing.stdout.as_str()), (1, ""));
    assert!(missing.stderr.contains("missing.md"), "{}", missing.stderr);
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

/// A file outside the scene's directory, which the agent is launched in, holding "outside".
fn outside(s: &Scene) -> Res<String> {
    let path = s.root.join("secret.txt");
    fs::write(&path, "outside")?;
    Ok(path.display().to_string())
}

#[test]
fn an_agent_sends_a_file_only_from_under_the_directory_it_was_launched_in() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes_agent_in(AGENT, &s.dir)?;
    takes_message(&s, OTHER)?;
    let secret = outside(&s)?;
    fs::write(s.dir.join("notes.md"), "inside")?;
    fs::create_dir(s.dir.join("sub"))?;
    symlink("notes.md", s.dir.join("in.md"))?;
    symlink(&secret, s.dir.join("out.md"))?;
    let beside = s.root.join("work-other");
    fs::create_dir(&beside)?;
    fs::write(beside.join("x.md"), "beside")?;
    let beside = beside.join("x.md").display().to_string();
    let mut codes = Vec::new();
    for path in [
        "notes.md",
        "in.md",
        "sub/../notes.md",
        &secret,
        "../secret.txt",
        "sub/../../secret.txt",
        "out.md",
        &beside,
    ] {
        codes.push(send(&s, &[OTHER, "--file", path])?.code);
    }
    let refused = send(&s, &[OTHER, "--file", &secret])?;
    assert_eq!(codes, [0, 0, 0, 1, 1, 1, 1, 1]);
    assert_eq!(
        (refused.stdout.as_str(), refused.stderr),
        (
            "",
            format!(
                "can't read {secret}: an agent reads files only under the directory it was \
                 launched in, {}; send other text in quotes or by --file /dev/stdin\n",
                s.dir.display()
            )
        )
    );
    assert_eq!(
        bodies(&s, &to_agent(OTHER)),
        ["inside"; 3].map(|body| json!({ "idempotencyKey": KEY, "body": body }))
    );
    Ok(())
}

#[test]
fn the_human_sends_a_file_from_anywhere() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(None)?;
    takes_message(&s, OTHER)?;
    let secret = outside(&s)?;
    let ran = s.bazhen(&["agents", "send", OTHER, "--file", &secret])?;
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(
        bodies(&s, &to_agent(OTHER)),
        [json!({ "idempotencyKey": KEY, "body": "outside" })]
    );
    Ok(())
}

#[test]
fn sends_no_file_when_the_daemon_cant_say_whose_call_it_is_or_has_no_such_agent() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.fail(
        "GET /v1/caller",
        503,
        json!({ "error": "unavailable", "message": "stopping" }),
    )?;
    takes_message(&s, OTHER)?;
    let secret = outside(&s)?;
    let unanswered = s.bazhen(&["agents", "send", OTHER, "--file", &secret])?;
    s.daemon
        .takes(Some(AGENT))?
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    let unknown = send(&s, &[OTHER, "--file", &secret])?;
    assert_ne!(unanswered.code, 0);
    assert_eq!(
        (unknown.code, unknown.stderr),
        (1, format!("the daemon has no agent {AGENT}\n"))
    );
    assert_eq!(s.daemon.calls(&to_agent(OTHER)).len(), 0);
    Ok(())
}

#[test]
fn an_agent_sends_its_stdin_whatever_feeds_it_but_no_other_spelling_of_it_outside() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes_agent_in(AGENT, &s.dir)?;
    takes_message(&s, OTHER)?;
    let secret = outside(&s)?;
    let mut codes = Vec::new();
    for path in ["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"] {
        let argv = ["agents", "send", OTHER, "--file", path];
        codes.push(
            s.bazhen_from(&argv, AS_AGENT, fs::File::open(&secret)?)?
                .code,
        );
    }
    assert_eq!(codes, [0, 1, 1]);
    assert_eq!(
        bodies(&s, &to_agent(OTHER)),
        [json!({ "idempotencyKey": KEY, "body": "outside" })]
    );
    Ok(())
}

/// Each is a usage error, exit 2 and nothing on stdout, said before anything reaches the daemon.
#[test]
fn refuses_a_send_without_one_text_or_with_another_verbs_option_as_usage() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["agents", "send"], "the agent"),
        (&["agents", "send", OTHER], "the text"),
        (&["agents", "send", OTHER, "hi", "--file", "f"], "not both"),
        (
            &["agents", "send", "../tasks", "hi"],
            "not an agent's name or id",
        ),
        (
            &["agents", "send", OTHER, "run", "it", "with", "--all"],
            "quotes: it holds --all",
        ),
        (
            &["agents", "send", OTHER, "use", "--task", TASK],
            "agents send takes no --task: to send to a task's agents, use tasks send",
        ),
        (
            &["inbox", "escalate", "Pin", "it?", "--file", "q.md"],
            "--file is for agents send and tasks send",
        ),
        (
            &["agents", "send", OTHER, "hi", "--timeout", "5"],
            "give --wait too",
        ),
        (
            &["agents", "send", OTHER, "hi", "--wait", "--timeout", "601"],
            "at most 600",
        ),
        (
            &["agents", "send", OTHER, "hi", "--wait", "--timeout", "1.5"],
            "not 1.5",
        ),
        (
            &["tasks", "list", "--wait"],
            "--wait is for agents send and tasks send",
        ),
        (
            &["tasks", "list", "--timeout", "5"],
            "--timeout is for agents send and tasks send",
        ),
        (&["tasks", "send"], "missing the task to send to"),
        (&["tasks", "send", TASK], "the text"),
        (&["tasks", "send", TASK, "hi", "--file", "f"], "not both"),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen_with(argv, AS_AGENT)?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{argv:?}");
        assert!(ran.stderr.contains(says), "{argv:?}: {}", ran.stderr);
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
