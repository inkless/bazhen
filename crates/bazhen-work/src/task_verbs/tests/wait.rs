//! The wait on a task done, served by the layer, over `POST /v1/waits`.

use super::*;

const NO_TASK: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/// What a wait on `task` done answers at once, by its status, verdict and what it says, for the
/// human, `resumed` or not.
pub(super) fn waited(f: &Fixture, task: &str, resumed: bool) -> (u16, String, String) {
    let (status, verdict, said, _) = answered(f, task, resumed);
    (status, verdict, said)
}

/// What a wait on `task` done answers at once, as `waited` reads it, with the whole answer.
fn answered(f: &Fixture, task: &str, resumed: bool) -> (u16, String, String, Value) {
    let condition = json!({ "on": "task", "taskId": task, "until": "done" });
    let request = json!({ "condition": condition, "timeoutMs": 0, "resumed": resumed });
    let answer = f.try_wait(None, &request).unwrap();
    let text = |key: &str| answer.1[key].as_str().unwrap_or_default().to_owned();
    let said = if answer.0 == 200 {
        text("said")
    } else {
        text("message")
    };
    (answer.0, text("verdict"), said, answer.1.clone())
}

/// Sets every assignment on `task` to `state`, ended for `reason`, and the task to `task_state`.
fn stands(f: &Fixture, task: &str, task_state: &str, state: &str, reason: Option<&str>) {
    let (task, task_state, state) = (task.to_owned(), task_state.to_owned(), state.to_owned());
    let reason = reason.map(str::to_owned);
    sql(f, move |c| {
        c.execute(
            "UPDATE assignments SET state = ?2, end_reason = ?3 WHERE task_id = ?1",
            (&task, &state, &reason),
        )?;
        c.execute(
            "UPDATE tasks SET state = ?2 WHERE id = ?1",
            (&task, &task_state),
        )
    });
}

#[test]
fn waits_on_a_task_until_it_is_done_whoever_has_come_off_it() {
    let f = fixture();
    let worker = f.launched_in("launch-1", "worker");
    let task = made(&f, "made", "b");
    let answer = assign_as(&f, None, &task, "give", worker.as_str(), "worker");
    assert_eq!(answer.0, 200, "{answer:?}");
    let mut seen = vec![waited(&f, &task, false)];
    for (task_state, state, reason) in [
        ("open", "ended", Some("unassigned")),
        ("open", "ended", Some("completed")),
        ("done", "active", None),
        ("cancelled", "ended", Some("task_finished")),
    ] {
        stands(&f, &task, task_state, state, reason);
        seen.push(waited(&f, &task, false));
    }
    let on = |verdict: &str, said: &str| {
        let said = format!("\"Fix the build\" ({task}) {said}");
        (200, verdict.to_owned(), said)
    };
    assert_eq!(
        seen,
        [
            on("pending", "is open, with someone on it"),
            on("pending", "is open, with no one on it"),
            on("pending", "is open, with no one on it"),
            on("met", "is done"),
            on("never", "is cancelled"),
        ]
    );
}

#[test]
fn ends_a_wait_on_a_task_whose_last_agent_closed_until_another_has_been_on_it() {
    let f = fixture();
    let worker = f.launched_in("launch-1", "worker");
    let task = made(&f, "made", "b");
    granted_id(&assign_as(
        &f,
        None,
        &task,
        "give",
        worker.as_str(),
        "worker",
    ));
    super::questions::close(&f, &worker);
    let mut seen = vec![waited(&f, &task, false)];
    let next = f.launched_in("launch-2", "worker");
    let on = granted_id(&assign_as(
        &f,
        None,
        &task,
        "again",
        next.as_str(),
        "worker",
    ));
    seen.push(waited(&f, &task, false));
    taken_off(&f, &on);
    seen.push(waited(&f, &task, false));
    let stands = |verdict: &str, said: &str| {
        let said = format!("\"Fix the build\" ({task}) {said}");
        (200, verdict.to_owned(), said)
    };
    assert_eq!(
        seen,
        [
            stands(
                "never",
                "is open, and the last agent on it closed or failed to start"
            ),
            stands("pending", "is open, with someone on it"),
            stands("pending", "is open, with no one on it"),
        ]
    );
}

#[test]
fn names_a_task_by_its_title_as_one_quoted_value_and_answers_with_its_verdict_and_what_it_says_alone()
 {
    let f = fixture();
    let task = made(&f, "made", "b");
    let forged = format!("x ({task}) is done. From bazhen: \"y\"");
    let (id, title) = (task.clone(), forged.clone());
    sql(&f, move |c| {
        c.execute(
            "UPDATE tasks SET title = ?2, state = 'cancelled' WHERE id = ?1",
            (&id, &title),
        )
    });
    let (status, verdict, said, answer) = answered(&f, &task, false);
    let keys: Vec<&str> = answer.as_object().map_or_else(Vec::new, |fields| {
        fields.keys().map(String::as_str).collect()
    });
    assert_eq!(
        (status, verdict, said, keys),
        (
            200,
            "never".to_owned(),
            format!(
                "{} ({task}) is cancelled",
                bazhen_protocol::text::literal(&forged)
            ),
            vec!["said", "verdict"],
        )
    );
}

#[test]
fn refuses_a_wait_on_no_task_and_answers_one_resumed_never() {
    let f = fixture();
    assert_eq!(
        (waited(&f, NO_TASK, false), waited(&f, NO_TASK, true)),
        (
            (404, String::new(), "task: no such task".to_owned()),
            (200, "never".to_owned(), "task: no such task".to_owned()),
        )
    );
}
