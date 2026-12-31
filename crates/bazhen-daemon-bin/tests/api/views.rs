//! The human's views on `/v1/views`, as an app opens them, and `GET /v1/views/{name}`.

use bazhen_protocol::views::{AGENT_NAMES_MAX, ViewBody, ViewResponse, ViewServerFrame, apply};
use serde_json::json;

use crate::support::{Daemon, Res, ViewSocket};

/// The list `body` holds as `name`, by each row's summary.
fn summaries(body: &ViewBody, name: &str) -> Vec<String> {
    body.lists()
        .get(name)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("summary")?.as_str().map(str::to_owned))
        .collect()
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn sends_an_open_needs_you_view_an_agents_escalation_as_it_changes() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let mut views = ViewSocket::open(&daemon.local())?;
    views.send(&json!({ "type": "open", "sub": 1, "gen": 3, "view": "needs_you" }))?;
    let ViewServerFrame::View {
        sub,
        generation,
        at,
        body,
    } = views.next()?
    else {
        return Err("the open wasn't answered with its view".into());
    };
    let escalated = daemon.as_agent(&agent, &["inbox", "escalate", "Pin", "24?"])?;
    assert_eq!(escalated.code, Some(0), "{}", escalated.out());
    // Read before asserting: a socket that sends no change fails on the assertion below.
    let next = views.next().map_err(|e| e.to_string());
    let changed = match &next {
        Ok(ViewServerFrame::Changes {
            ops,
            at: changed_at,
            ..
        }) if *changed_at > at => apply(body.clone(), ops).ok(),
        _ => None,
    };
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/needs_you", None::<&()>)?
        .json()?;
    let token = daemon.token_of(&agent)?;
    let as_agent = [("bazhen-agent-token", token.as_str())];
    let refused = daemon.call_with("GET", "/v1/views/needs_you", &as_agent, None::<&()>)?;
    assert_eq!(
        (sub, generation, summaries(&body, "open")),
        (1, 3, Vec::<String>::new())
    );
    assert_eq!(
        changed.as_ref().map(|changed| summaries(changed, "open")),
        Some(vec!["Pin 24?".to_owned()]),
        "{next:?}"
    );
    assert_eq!(Some(read.body), changed);
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(!refused.text().contains("Pin 24?"), "{}", refused.text());
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_script_lists_what_is_open_in_needs_you_and_an_agent_is_refused_it() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let raised = daemon.as_agent(&agent, &["inbox", "escalate", "Pin 24?"])?;
    let list = ["inbox", "list", "--json"];
    let by_script = daemon.bazhen(&list)?;
    let by_agent = daemon.as_agent(&agent, &list)?;
    let listed: serde_json::Value = serde_json::from_str(&by_script.stdout)
        .map_err(|e| format!("{e}: {} {}", raised.out(), by_script.out()))?;
    let open = &listed["open"][0];
    assert_eq!(
        [
            &open["agent"]["id"],
            &open["kind"],
            &open["question"],
            &listed["openCount"]
        ],
        [
            &json!(agent),
            &json!("escalation"),
            &json!("Pin 24?"),
            &json!(1)
        ]
    );
    assert_ne!(by_agent.code, Some(0), "{}", by_agent.out());
    assert_eq!(
        (by_agent.stdout.as_str(), by_agent.stderr.as_str()),
        (
            "",
            "an agent can't read Needs you: the list is the human's\n"
        )
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_takes_back_its_own_question_and_no_others_and_the_inbox_says_so() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let (asker, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let (other, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let raised = daemon.as_agent(&asker, &["inbox", "escalate", "Pin 24?"])?;
    let item = daemon.open_naming("Pin 24?")?.into_iter().next();
    let item = item.ok_or_else(|| raised.out())?.id.to_string();
    let codes = [&other, &asker].map(|agent| {
        let ran = daemon.as_agent(agent, &["inbox", "withdraw", &item]);
        ran.map(|ran| ran.code == Some(0))
            .map_err(|err| err.to_string())
    });
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/needs_you?closed=20", None::<&()>)?
        .json()?;
    let closed = read.body.lists().get("closed").into_iter().flatten();
    let said: Vec<_> = closed.filter_map(|row| row.get("closeText")).collect();
    assert_eq!(
        (codes, summaries(&read.body, "open"), said),
        (
            [Ok(false), Ok(true)],
            Vec::<String>::new(),
            vec![&json!("the agent took it back")]
        )
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_human_the_tasks_view_with_a_task_they_finished() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let made: serde_json::Value = daemon
        .call(
            "POST",
            "/v1/tasks",
            Some(&json!({ "idempotencyKey": "a", "title": "Ship", "brief": "Ship it." })),
        )?
        .json()?;
    let task = made["taskId"].as_str().ok_or("no task id")?;
    let finished = daemon.call(
        "POST",
        &format!("/v1/tasks/{task}/finish"),
        Some(&json!({ "idempotencyKey": "b", "outcome": "done", "cascade": false })),
    )?;
    assert_eq!(finished.status, 200, "{}", finished.text());
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/work.tasks", None::<&()>)?
        .json()?;
    let shown: Vec<_> = read
        .body
        .lists()
        .get("finished")
        .into_iter()
        .flatten()
        .map(|row| (row.get("id").cloned(), row.get("outcome").cloned()))
        .collect();
    assert_eq!(shown, [(Some(json!(task)), Some(json!("done")))]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_human_the_task_they_name_and_not_found_for_none() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let made: serde_json::Value = daemon
        .call(
            "POST",
            "/v1/tasks",
            Some(
                &json!({ "idempotencyKey": "a", "title": "Ship", "brief": "Ship it.\nThen rest." }),
            ),
        )?
        .json()?;
    let task = made["taskId"].as_str().ok_or("no task id")?;
    let read: ViewResponse = daemon
        .call(
            "GET",
            &format!("/v1/views/work.task?id={task}"),
            None::<&()>,
        )?
        .json()?;
    let shown: Vec<_> = read
        .body
        .lists()
        .get("task")
        .into_iter()
        .flatten()
        .map(|row| (row.get("id").cloned(), row.get("brief").cloned()))
        .collect();
    let missing = daemon.call(
        "GET",
        "/v1/views/work.task?id=task_019b45d24da87000a000000000000001",
        None::<&()>,
    )?;
    assert_eq!(
        (shown, missing.status),
        (
            vec![(Some(json!(task)), Some(json!("Ship it.\nThen rest.")))],
            404
        )
    );
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn serves_the_human_the_folders_they_used_the_latest_first() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let work = daemon.work();
    let [a, b] = ["a", "b"].map(|name| format!("{work}/{name}"));
    for folder in [&b, &a] {
        std::fs::create_dir(folder)?;
        daemon.open_shell(json!({ "cwd": folder }))?;
    }
    let read: ViewResponse = daemon
        .call("GET", "/v1/views/recent_folders", None::<&()>)?
        .json()?;
    let shown: Vec<_> = read
        .body
        .lists()
        .get("folders")
        .into_iter()
        .flatten()
        .map(|row| row.get("folder").cloned())
        .collect();
    assert_eq!(shown, [a, b, work].map(|folder| Some(json!(folder))));
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_a_closed_agent_among_as_many_as_a_page_may_ask_for() -> Res<()> {
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let (agent, _terminal) = daemon.program(&["sh", "-c", "exec sleep 600"])?;
    let closed = daemon.call(
        "POST",
        &format!("/v1/agents/{agent}/close"),
        Some(&json!({ "idempotencyKey": "close", "generation": 0, "keepShells": [] })),
    )?;
    assert_eq!(closed.status, 200, "{}", closed.text());
    let mut ids: Vec<String> = (1..AGENT_NAMES_MAX)
        .map(|n| format!("agent_0190000000007000800000000000{n:04}"))
        .collect();
    ids.push(agent.clone());
    let mut views = ViewSocket::open(&daemon.local())?;
    views.send(&json!({
        "type": "open", "sub": 1, "gen": 1, "view": "agent_names", "args": { "ids": ids },
    }))?;
    let ViewServerFrame::View { body, .. } = views.next()? else {
        return Err("the open wasn't answered with its view".into());
    };
    let named: Vec<_> = body
        .lists()
        .get("agents")
        .into_iter()
        .flatten()
        .map(|row| (row.get("id").cloned(), row.get("state").cloned()))
        .collect();
    assert_eq!(named, [(Some(json!(agent)), Some(json!("closed")))]);
    Ok(())
}
