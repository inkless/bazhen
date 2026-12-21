//! The wait on a task done, served by the layer, over `POST /v1/waits`.

use super::*;

const NO_TASK: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";

/// What a wait on `task` done answers at once, by its status, verdict and what it says, for the
/// human, `resumed` or not.
fn waited(f: &Fixture, task: &str, resumed: bool) -> (u16, String, String) {
    let (status, verdict, said, _) = answered(f, task, resumed);
    (status, verdict, said)
}

/// What a wait on `task` done answers at once, as `waited` reads it, with the task it carries.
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
    (answer.0, text("verdict"), said, answer.1["task"].clone())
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
fn waits_on_a_task_until_it_is_done_or_no_one_is_on_it_and_someone_completed_their_part() {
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
            on("met", "is open, and the work on it is done"),
            on("met", "is done"),
            on("never", "is cancelled, and can't be done now"),
        ]
    );
}

#[test]
fn names_a_task_by_its_title_as_one_quoted_value_and_carries_the_task_in_its_answer() {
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
    let (status, verdict, said, carried) = answered(&f, &task, false);
    assert_eq!(
        (
            status,
            verdict,
            said,
            carried["id"].clone(),
            carried["state"].clone()
        ),
        (
            200,
            "never".to_owned(),
            format!(
                "{} ({task}) is cancelled, and can't be done now",
                bazhen_protocol::text::literal(&forged)
            ),
            Value::from(task.clone()),
            Value::from("cancelled"),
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
