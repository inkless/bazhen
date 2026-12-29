//! `--json` of `tasks list`, `tasks show`, `agents list` and `projects list`: what a script is told it
//! may count on. Each test holds a whole answer, so a field more or fewer fails it.

use bazhen::bazhen_protocol::{agents, computers, tasks, views};
use serde_json::{Value, json};

use crate::support::fixtures::{
    AGENT, OTHER, TASK, TASK2, THIRD, agent, ago, assigned, detail, snapshot, task,
};
use crate::support::{Res, Scene};

const TASK3: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d";
const LINK: &str = "link_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const PROJECT: &str = "proj_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const PROJECT2: &str = "proj_0190c3b2a1d47a3b8c1d2e3f4a5b6c72";

fn state(s: &Scene, over: Value) -> Res<()> {
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(over))?;
    Ok(())
}

/// What `argv` prints, which must be JSON, with an exit of 0 and nothing on stderr.
fn printed(s: &Scene, argv: &[&str]) -> Res<Value> {
    let ran = s.bazhen(argv)?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{argv:?}");
    Ok(serde_json::from_str(&ran.stdout)?)
}

#[test]
fn tasks_list_json_holds_these_fields_and_no_others() -> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({
            "tasks": [
                task(TASK, "Fix the login test", json!({ "shortId": "LK-214", "createdBy": OTHER })),
                task(TASK2, "Nobody's", json!({ "parentTaskId": TASK })),
                task(TASK3, "Over", json!({ "state": "done" })),
            ],
            "assignments": [
                assigned(TASK, AGENT, json!({})),
                assigned(TASK, OTHER, json!({ "state": "ended", "endReason": "unassigned" })),
            ],
            "agents": [agent(AGENT, "LK-214", json!({})), agent(OTHER, "lead", json!({}))],
        }),
    )?;
    assert_eq!(
        printed(&s, &["tasks", "list", "--all", "--json"])?,
        json!({ "tasks": [
            { "id": "LK-214", "title": "Fix the login test", "agents": [{ "id": AGENT, "name": "LK-214" }] },
            { "id": TASK2, "title": "Nobody's", "agents": [] },
        ] })
    );
    Ok(())
}

#[test]
fn tasks_list_json_inside_an_agent_has_its_own_tasks_alone_as_the_text_does() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(Some(AGENT))?;
    state(
        &s,
        json!({
            "tasks": [
                task(TASK, "on it", json!({})),
                task(TASK2, "made it", json!({ "createdBy": AGENT })),
                task(TASK3, "another's", json!({ "createdBy": OTHER })),
            ],
            "assignments": [assigned(TASK, AGENT, json!({})), assigned(TASK3, OTHER, json!({}))],
        }),
    )?;
    let inside = &[("BAZHEN_AGENT_ID", AGENT)];
    let ran = s.bazhen_with(&["tasks", "--json"], inside)?;
    let listed: Value = serde_json::from_str(&ran.stdout)?;
    let ids: Vec<&Value> = listed["tasks"]
        .as_array()
        .ok_or("no tasks")?
        .iter()
        .map(|task| &task["id"])
        .collect();
    assert_eq!(ids, [TASK, TASK2]);
    Ok(())
}

#[test]
fn tasks_show_json_holds_these_fields_and_no_others() -> Res<()> {
    let s = Scene::new()?;
    let link = json!({
        "id": LINK, "address": "https://github.com/you/repo/pull/7", "name": "The pull request",
        "labels": [{ "text": "merged", "tone": "positive" }], "notReadSince": ago(60),
    });
    let note = json!({
        "eventId": 1, "taskId": TASK, "agentId": AGENT, "preset": "worker", "text": "Halfway.", "at": ago(60),
    });
    s.daemon.answer::<tasks::TaskDetail>(
        &format!("GET /v1/tasks/{TASK}"),
        detail(json!({
            "shortId": "LK-214",
            "title": "Fix the login test",
            "createdBy": OTHER,
            "parentTaskId": TASK3,
            "brief": "Find out why.",
            "note": "How it ended.",
            "project": "larkspur",
            "folder": "/n/larkspur/tasks/LK-214",
            "putOff": true,
            "waitsOn": [task(TASK3, "first", json!({}))],
            "notes": [note],
            "links": [link],
            "assignments": [
                assigned(TASK, AGENT, json!({})),
                assigned(TASK, OTHER, json!({ "state": "ended", "endReason": "unassigned" })),
            ],
            "subtasks": [
                task(TASK2, "The first part", json!({ "shortId": "LK-215", "state": "done", "parentTaskId": TASK })),
            ],
        })),
    )?;
    state(
        &s,
        json!({ "agents": [agent(AGENT, "LK-214", json!({})), agent(OTHER, "lead", json!({}))] }),
    )?;
    assert_eq!(
        printed(&s, &["tasks", "show", TASK, "--json"])?,
        json!({
            "id": "LK-214",
            "title": "Fix the login test",
            "project": "larkspur",
            "state": "open",
            "agents": [{ "id": AGENT, "name": "LK-214" }],
            "parts": [{ "id": "LK-215", "title": "The first part", "state": "done" }],
            "links": [{ "address": "https://github.com/you/repo/pull/7" }],
        })
    );
    Ok(())
}

#[test]
fn agents_list_json_holds_these_fields_and_no_others() -> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({
            "agents": [
                agent(AGENT, "LK-214", json!({
                    "activity": { "value": "working", "source": "native", "confidence": 1, "observedAt": ago(5) },
                    "headline": { "text": "Halfway.", "taskId": TASK, "at": ago(5) },
                    "listening": true,
                    "launchedBy": OTHER,
                })),
                agent(OTHER, "gone", json!({ "state": "closed" })),
            ],
            "tasks": [task(TASK, "t", json!({ "shortId": "LK-214" }))],
            "assignments": [
                assigned(TASK, AGENT, json!({})),
                assigned(TASK2, AGENT, json!({ "state": "ended", "endReason": "unassigned" })),
            ],
        }),
    )?;
    assert_eq!(
        printed(&s, &["agents", "list", "--json"])?,
        json!({ "agents": [{
            "id": AGENT, "name": "LK-214", "project": "bazhen", "state": "running",
            "activity": "working", "tasks": [{ "id": "LK-214" }],
        }] })
    );
    Ok(())
}

#[test]
fn agents_list_json_on_another_computer_holds_each_ones_id_and_name() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<computers::ComputersResponse>(
        "GET /v1/computers",
        json!({ "computers": [{
            "name": "mac", "connected": true, "agents": [{ "id": AGENT, "name": "bob" }, { "id": OTHER }],
        }] }),
    )?;
    assert_eq!(
        printed(&s, &["agents", "list", "--on", "mac", "--json"])?,
        json!({ "agents": [{ "id": AGENT, "name": "bob" }, { "id": OTHER, "name": null }] })
    );
    Ok(())
}

#[test]
fn projects_list_json_holds_these_fields_and_no_others() -> Res<()> {
    let s = Scene::new()?;
    let row = |name: &str, over: Value| {
        let mut row = json!({
            "id": PROJECT, "name": name, "folder": "/w/larkspur", "worktrees": true,
            "createdAt": ago(5), "aLaterField": 1,
        });
        if let (Some(row), Value::Object(over)) = (row.as_object_mut(), over) {
            row.extend(over);
        }
        row
    };
    s.daemon.answer::<views::ViewResponse>(
        "GET /v1/views/work.projects",
        json!({ "at": 5, "body": {
            "fields": { "projectCount": 501, "home": "/home/ada" },
            "lists": { "projects": [row("larkspur", json!({ "prefix": "LK" })), row("new", json!({ "id": PROJECT2 }))] },
        } }),
    )?;
    assert_eq!(
        printed(&s, &["projects", "list", "--json"])?,
        json!({
            "projects": [
                { "name": "larkspur", "folder": "/w/larkspur", "prefix": "LK" },
                { "name": "new", "folder": "/w/larkspur", "prefix": null },
            ],
            "projectCount": 501,
        })
    );
    Ok(())
}

#[test]
fn json_has_an_empty_list_or_a_null_for_what_there_is_none_of() -> Res<()> {
    let s = Scene::new()?;
    state(&s, json!({}))?;
    s.daemon.answer::<tasks::TaskDetail>(
        &format!("GET /v1/tasks/{TASK}"),
        detail(json!({ "assignments": [assigned(TASK, THIRD, json!({}))] })),
    )?;
    let none = [
        printed(&s, &["tasks", "list", "--all", "--json"])?,
        printed(&s, &["agents", "list", "--json"])?,
        printed(&s, &["tasks", "show", TASK, "--json"])?,
    ];
    state(
        &s,
        json!({ "agents": [agent(AGENT, "", json!({ "project": "" }))] }),
    )?;
    let quiet = printed(&s, &["agents", "list", "--json"])?;
    assert_eq!(
        (none, quiet),
        (
            [
                json!({ "tasks": [] }),
                json!({ "agents": [] }),
                json!({
                    "id": TASK, "title": "t", "project": null, "state": "open", "agents": [{ "id": THIRD, "name": null }],
                    "parts": [], "links": [],
                }),
            ],
            json!({ "agents": [{
                "id": AGENT, "name": null, "project": null, "state": "running", "activity": null, "tasks": [],
            }] }),
        )
    );
    Ok(())
}

#[test]
fn json_keeps_a_title_that_looks_like_fields_in_the_title() -> Res<()> {
    let s = Scene::new()?;
    let title = r#"x", "state": "done", "agents": [{"id": "me"}], "y": ""#;
    state(&s, json!({ "tasks": [task(TASK, title, json!({}))] }))?;
    s.daemon.answer::<tasks::TaskDetail>(
        &format!("GET /v1/tasks/{TASK}"),
        detail(json!({ "title": title })),
    )?;
    let listed = printed(&s, &["tasks", "list", "--all", "--json"])?;
    let shown = printed(&s, &["tasks", "show", TASK, "--json"])?;
    assert_eq!(
        (listed, shown),
        (
            json!({ "tasks": [{ "id": TASK, "title": title, "agents": [] }] }),
            json!({ "id": TASK, "title": title, "project": null, "state": "open", "agents": [], "parts": [], "links": [] }),
        )
    );
    Ok(())
}

#[test]
fn json_is_refused_with_find_and_by_the_tasks_verbs_that_print_none_before_anything_is_asked()
-> Res<()> {
    let s = Scene::new()?;
    let elsewhere = "--json is for agents list, agents send --reply, tasks list and tasks show\n";
    for (argv, why) in [
        (
            &["tasks", "--find", "login"][..],
            "--json doesn't go with --find\n",
        ),
        (
            &["tasks", "create", "--title", "t", "--brief", "b"],
            elsewhere,
        ),
        (&["tasks", "done", TASK], elsewhere),
        (&["tasks", "note", "Halfway."], elsewhere),
        (&["agents", "whoami"], elsewhere),
        (&["presets", "list"], elsewhere),
    ] {
        let ran = s.bazhen(&[argv, &["--json"]].concat())?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{argv:?}");
        assert!(ran.stderr.starts_with(why), "{argv:?}: {}", ran.stderr);
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
