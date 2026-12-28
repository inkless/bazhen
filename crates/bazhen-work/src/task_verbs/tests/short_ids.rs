//! Tasks' short ids: how each task gets one, what each names, and the letters they start with.

use bazhen_protocol::tasks::TaskState;

use super::routes::{router, send};
use super::set::set_as;
use super::start::{repeated, start_as};
use super::*;

/// What `POST /v1/tasks` answers `by` for a task under `key`, with what `more` adds to it.
fn asks(f: &Fixture, by: Option<&AgentId>, key: &str, more: &Value) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    create_as(f, by, &body)
}

/// The task `by` makes under `key`, by its long id and its short one.
fn makes(f: &Fixture, by: Option<&AgentId>, key: &str) -> (String, String) {
    let answer = asks(f, by, key, &json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    let id = |field: &str| answer.1[field].as_str().unwrap().to_owned();
    (id("taskId"), id("shortId"))
}

fn post(f: &Fixture, path: &str, body: &Value) -> (u16, Value) {
    send(f, &router(f, true), "POST", path, Some(body))
}

/// A project named `name`, as the human makes one.
fn project(f: &Fixture, name: &str) {
    let body = json!({ "idempotencyKey": format!("p-{name}"), "name": name, "folder": "~" });
    let answer = post(f, "/v1/projects", &body);
    assert_eq!(answer.0, 200, "{}", answer.1);
}

/// Has the human choose `prefix` for `project` under `key`.
fn chooses(f: &Fixture, project: &str, key: &str, prefix: &str) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "prefix": prefix });
    post(f, &format!("/v1/projects/{project}/prefix"), &body)
}

/// An agent in the project `name`, launched under `key`.
fn agent_in(f: &Fixture, key: &str, name: &str) -> AgentId {
    let project = NameOrNone::Name(name.to_owned());
    f.launched(key, "lead", "~/repo", Some(project))
}

#[test]
fn gives_each_task_the_next_number_of_its_project_however_it_is_made_and_answers_it() {
    let f = fixture();
    let lead = agent_in(&f, "lead", "lark");
    let human = [makes(&f, None, "a"), makes(&f, None, "b")];
    let (parent, first) = makes(&f, Some(&lead), "c");
    let part = asks(
        &f,
        Some(&lead),
        "d",
        &json!({ "parentTaskId": parent, "launch": { "harness": "claude-code", "cwd": "~/repo" } }),
    );
    assert_eq!(part.0, 200, "{}", part.1);
    let under = asks(&f, None, "e", &json!({ "parentTaskId": parent }));
    let ids = [
        human[0].1.clone(),
        human[1].1.clone(),
        first,
        part.1["shortId"].as_str().unwrap().to_owned(),
        under.1["shortId"].as_str().unwrap().to_owned(),
    ];
    let kept = [
        human[0].0.as_str(),
        &human[1].0,
        &parent,
        part.1["taskId"].as_str().unwrap(),
        under.1["taskId"].as_str().unwrap(),
    ]
    .map(|task| f.called(task));
    assert_eq!((&ids, &kept), (&ids, &ids));
    assert_eq!(ids, ["T-1", "T-2", "LR-1", "LR-2", "LR-3"]);
}

#[test]
fn uses_no_number_for_a_task_it_refuses_or_answers_again_and_takes_none_a_request_names() {
    let f = fixture();
    let first = makes(&f, None, "a");
    let missing = "task_01900000000070008000000000000009";
    let refusals = [
        asks(&f, None, "b", &json!({ "parentTaskId": missing })).0,
        asks(&f, None, "c", &json!({ "parentTaskId": "T-9" })).0,
    ];
    let again = makes(&f, None, "a");
    let named = asks(
        &f,
        None,
        "e",
        &json!({ "shortId": "T-90", "shortPrefix": "ZZ", "shortNumber": 90 }),
    );
    assert_eq!(
        (refusals, again == first, &named.1["shortId"]),
        ([404; 2], true, &json!("T-2"))
    );
}

#[test]
fn gives_two_tasks_made_at_once_a_number_each() {
    let f = fixture();
    let ask = |key: &str| {
        let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
        crate::tasks::create_task(
            State(f.core.clone()),
            Extension(caller(None)),
            Bytes::from(body.to_string()),
        )
    };
    let (one, two) = f
        .runtime
        .block_on(async { tokio::join!(ask("a"), ask("b")) });
    let mut ids = [one, two].map(|answer| {
        let answer = f.answer(async { answer });
        answer.1["shortId"].as_str().unwrap().to_owned()
    });
    ids.sort();
    assert_eq!(ids, ["T-1", "T-2"]);
}

#[test]
fn numbers_the_tasks_a_store_had_before_by_age_at_start_and_none_twice() {
    let f = fixture();
    let lead = agent_in(&f, "lead", "lark");
    let tasks = [
        makes(&f, None, "a").0,
        makes(&f, Some(&lead), "b").0,
        makes(&f, None, "c").0,
        makes(&f, Some(&lead), "d").0,
    ];
    // As a store from before short ids has them, the third made first.
    let oldest = tasks[2].clone();
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET short_prefix = NULL, short_number = NULL",
            (),
        )?;
        db.execute("DELETE FROM task_prefixes WHERE prefix <> 'T'", ())?;
        db.execute("UPDATE task_prefixes SET last = 0", ())?;
        db.execute(
            "UPDATE tasks SET created_event_id = 1 WHERE id = ?",
            [oldest],
        )
    });
    let start = || {
        f.try_start_hooks(&[crate::layer()]).unwrap();
        tasks.clone().map(|task| f.called(&task))
    };
    let (once, twice) = (start(), start());
    assert_eq!(once, ["T-2", "LR-1", "T-1", "LR-2"]);
    assert_eq!(
        (once, makes(&f, Some(&lead), "e").1),
        (twice, "LR-3".to_owned())
    );
}

#[test]
fn takes_a_task_by_its_short_id_in_either_case_wherever_it_takes_one() {
    let f = fixture();
    let lead = agent_in(&f, "lead", "lark");
    let (task, _) = makes(&f, Some(&lead), "a");
    let (other, _) = makes(&f, None, "b");
    let get = |path: &str| send(&f, &router(&f, true), "GET", path, None);
    let shown = ["lr-1", "LR-1"].map(|id| get(&format!("/v1/tasks/{id}")).1["id"].clone());
    let page = get("/v1/views/work.task?id=lr-1").1;
    let waits = set_as(&f, None, "lr-1", "w", json!({ "waitsOn": ["t-1", other] }));
    let part = asks(&f, None, "p", &json!({ "parentTaskId": "lr-1" }));
    let note = post(
        &f,
        "/v1/tasks/lr-1/notes",
        &json!({ "idempotencyKey": "n", "text": "Half." }),
    );
    let done = finish_as(&f, None, "t-1", &finishing("f", "done", None, false));
    let condition = json!({ "on": "task", "taskId": "t-1", "until": "done" });
    let waited = f
        .try_wait(None, &json!({ "condition": condition, "timeoutMs": 0 }))
        .unwrap();
    let detail = f.detail(&task);
    assert_eq!(
        (
            shown,
            &page["body"]["lists"]["task"][0]["id"],
            [waits.0, part.0, note.0, done.0],
            waited.1["verdict"].as_str(),
        ),
        (
            [json!(task), json!(task)],
            &json!(task),
            [200; 4],
            Some("met")
        )
    );
    assert_eq!(
        (
            detail.waits_on.len(),
            detail.subtasks.len(),
            detail.notes.len(),
            f.detail(&other).state,
        ),
        (1, 1, 1, TaskState::Done)
    );
}

#[test]
fn answers_a_request_repeated_by_a_task_s_other_id_as_it_first_did() {
    let f = fixture();
    let (task, _) = makes(&f, None, "a");
    let finish = |id: &str| finish_as(&f, None, id, &finishing("f", "done", None, false));
    let set = |id: &str| set_as(&f, None, id, "s", json!({ "putOff": true }));
    let (by_long, by_short) = (set(&task), set("t-1"));
    assert_eq!((by_long.0, &by_short), (200, &by_long));
    let (by_short, by_long) = (finish("T-1"), finish(&task));
    assert_eq!((by_short.0, &by_long), (200, &by_short));
}

#[test]
fn answers_a_start_repeated_by_its_task_s_other_id_as_it_first_did() {
    let f = fixture();
    let lead = agent_in(&f, "lead", "lark");
    let (task, _) = makes(&f, Some(&lead), "a");
    let (open, _) = makes(&f, Some(&lead), "b");
    let parts = |key: &str, id: &str| {
        let launch = json!({ "harness": "claude-code", "cwd": "~/repo" });
        let more = json!({ "parentTaskId": id, "launch": launch });
        asks(&f, Some(&lead), key, &more)
    };
    let starts = |id: &str| start_as(&f, Some(&lead), id, "s", &json!({ "cwd": "~/repo" }));
    let started = [
        ["lr-1", "LR-1", &task].map(|id| parts("d", id)),
        [&task, "lr-1", "LR-1"].map(|id| parts("e", id)),
        ["lr-2", "LR-2", &open].map(starts),
    ]
    .map(|[first, second, third]| [repeated(first), second, third]);
    for [first, second, third] in &started {
        assert_eq!((first.0, second, third), (200, first, first));
    }
}

#[test]
fn refuses_a_short_id_no_task_has_naming_it() {
    let f = fixture();
    makes(&f, None, "a");
    let show = |id: &str| {
        let path = format!("/v1/tasks/{id}");
        refused(&send(&f, &router(&f, true), "GET", &path, None))
    };
    let missing = |id: &str| (404, format!("no task {id}"));
    assert_eq!(
        [
            show("t-2"),
            show("ZZ-1"),
            show("T-0"),
            refused(&asks(&f, None, "b", &json!({ "parentTaskId": "t-2" }))),
            refused(&set_as(&f, None, "t-1", "s", json!({ "waitsOn": ["T-2"] }))),
        ],
        [
            missing("t-2"),
            missing("ZZ-1"),
            missing("T-0"),
            missing("T-2"),
            missing("T-2"),
        ]
    );
}

#[test]
fn starts_a_project_s_new_tasks_with_the_letters_chosen_and_leaves_the_ids_already_given() {
    let f = fixture();
    let lead = agent_in(&f, "lead", "Lark");
    let (task, first) = makes(&f, Some(&lead), "a");
    let chosen = chooses(&f, "lark", "c", "lk");
    let same = chooses(&f, "lark", "d", "LK");
    let next = makes(&f, Some(&lead), "b").1;
    let back = chooses(&f, "lark", "e", "lr");
    let last = makes(&f, Some(&lead), "f").1;
    assert_eq!(
        [&chosen, &same, &back].map(|answer| (
            answer.0,
            answer.1["prefix"].clone(),
            answer.1["eventIds"].as_array().map(Vec::len),
        )),
        [
            (200, json!("LK"), Some(1)),
            (200, json!("LK"), Some(0)),
            (200, json!("LR"), Some(1)),
        ]
    );
    assert_eq!(
        [first, next, f.called(&task), last],
        ["LR-1", "LK-1", "LR-1", "LR-2"]
    );
}

#[test]
fn never_gives_one_project_s_letters_to_another_even_once_it_is_forgotten() {
    let f = fixture();
    project(&f, "lark");
    let lark = agent_in(&f, "lark", "lark");
    let first = makes(&f, Some(&lark), "a").1;
    let forgotten = post(
        &f,
        "/v1/projects/lark/forget",
        &json!({ "idempotencyKey": "g" }),
    );
    assert_eq!(forgotten.0, 200, "{}", forgotten.1);
    let loro = agent_in(&f, "loro", "loro");
    let other = makes(&f, Some(&loro), "b").1;
    let taken = refused(&chooses(&f, "loro", "c", "LR"));
    let without = makes(&f, Some(&lark), "d").1;
    let anew = json!({ "idempotencyKey": "h", "name": "lark", "folder": "~" });
    assert_eq!(post(&f, "/v1/projects", &anew).0, 200);
    let again = makes(&f, Some(&lark), "i").1;
    assert_eq!(
        [first, other, without, again],
        ["LR-1", "LO-1", "T-1", "LR-2"]
    );
    assert_eq!(taken, (409, "LR is already used by lark".to_owned()));
}

/// Has the human make a project named `name` under `key`, its tasks' letters `prefix`.
fn makes_with(f: &Fixture, key: &str, name: &str, prefix: &str) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "name": name, "folder": "~", "prefix": prefix });
    post(f, "/v1/projects", &body)
}

fn get(f: &Fixture, path: &str) -> Value {
    let (status, view) = send(f, &router(f, true), "GET", path, None);
    assert_eq!(status, 200, "{view}");
    view["body"].clone()
}

/// The names of the projects saved.
fn saved_names(f: &Fixture) -> Vec<Value> {
    let projects = get(f, "/v1/views/work.projects")["lists"]["projects"].clone();
    let rows = projects.as_array().unwrap().iter();
    rows.map(|row| row["name"].clone()).collect()
}

/// The letters `work.prefix` says a project named `name` has or would be given.
fn suggested(f: &Fixture, name: &str) -> Value {
    get(f, &format!("/v1/views/work.prefix?name={name}"))["fields"]["prefix"].clone()
}

#[test]
fn starts_a_project_s_tasks_with_the_letters_it_was_made_with_and_answers_a_repeat_the_same() {
    let f = fixture();
    let made = makes_with(&f, "a", "lark", "lk");
    let again = makes_with(&f, "a", "lark", "LK");
    let first = makes(&f, Some(&agent_in(&f, "lead", "lark")), "b").1;
    assert_eq!(
        (
            made.0,
            &made.1["prefix"],
            made.1["eventIds"].as_array().map(Vec::len),
            first.as_str(),
        ),
        (200, &json!("LK"), Some(2), "LK-1"),
        "{}",
        made.1
    );
    assert_eq!(again, made);
}

#[test]
fn makes_no_project_with_another_s_letters_or_ones_a_prefix_cant_be() {
    let f = with_no_project();
    assert_eq!(makes_with(&f, "a", "lark", "LK").0, 200);
    let taken = refused(&makes_with(&f, "b", "loro", "lk"));
    let bad = makes_with(&f, "c", "fern", "F").0;
    assert_eq!(
        (taken, bad, saved_names(&f)),
        (
            (409, "LK is already used by lark".to_owned()),
            400,
            vec![json!("lark")]
        )
    );
}

#[test]
fn keeps_neither_a_project_nor_its_event_where_its_letters_were_taken() {
    let f = with_no_project();
    makes_with(&f, "a", "lark", "LK");
    let before = events(&f);
    makes_with(&f, "b", "loro", "LK");
    assert_eq!((saved_names(&f), events(&f)), (vec![json!("lark")], before));
}

#[test]
fn suggests_the_letters_a_name_would_be_given_and_those_a_project_has() {
    let f = fixture();
    let free = suggested(&f, "lark");
    let asked_twice = suggested(&f, "lark");
    assert_eq!(makes_with(&f, "a", "loro", "LR").0, 200);
    assert_eq!(makes_with(&f, "b", "fern", "FE").0, 200);
    assert_eq!(
        [
            free,
            asked_twice,
            suggested(&f, "lark"),
            suggested(&f, "Fern")
        ],
        ["LR", "LR", "LA", "FE"]
    );
}

#[test]
fn refuses_letters_a_prefix_cant_be_and_a_project_the_human_didnt_make() {
    let f = fixture();
    project(&f, "lark");
    let bad = ["T", "ABCDE", "L1", "", "Ł K"].map(|prefix| chooses(&f, "lark", "a", prefix).0);
    assert_eq!(bad, [400; 5]);
    assert_eq!(
        refused(&chooses(&f, "fern", "b", "FN")),
        (404, "no project fern".to_owned())
    );
}

#[test]
fn shows_a_project_s_letters_once_it_has_some() {
    let f = with_no_project();
    project(&f, "lark");
    let shown = || {
        let path = "/v1/views/work.projects";
        let view = send(&f, &router(&f, true), "GET", path, None).1;
        view["body"]["lists"]["projects"][0]["prefix"].clone()
    };
    let before = shown();
    makes(&f, Some(&agent_in(&f, "lead", "lark")), "a");
    assert_eq!((before, shown()), (Value::Null, json!("LR")));
}

#[test]
fn tells_a_worktrees_task_finished_only_once_it_is_done() {
    let f = fixture();
    let of = crate::layer().finished.unwrap();
    let told = |name: &'static str| {
        let work = crate::testing::system(&f);
        let read = work.write(move |tx| of(tx, name));
        f.runtime.block_on(read).unwrap().unwrap()
    };
    let [open, done, cancelled] = ["a", "b", "c"].map(|key| makes(&f, None, key));
    for (task, outcome) in [(&done, "done"), (&cancelled, "cancelled")] {
        let answer = finish_as(&f, None, &task.0, &finishing(outcome, outcome, None, false));
        assert_eq!(answer.0, 200, "{}", answer.1);
    }
    assert_eq!([open.1, done.1, cancelled.1], ["T-1", "T-2", "T-3"]);
    let names = ["T-1", "T-2", "T-3", "T-99", "notes"];
    assert_eq!(names.map(told), [false, true, false, false, false]);
}
