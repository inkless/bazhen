//! `/v1/notebook-pins`: the files of the notebook the human pinned, which the lists of a task's files
//! and of an agent's own name.

use super::folders::{SCRIBE, launched_as, notebook};
use super::routes::{router, send};
use super::*;

const PINS: &str = "/v1/notebook-pins";

fn write(f: &Fixture, path: &str) {
    let file = notebook(f).join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, "x").unwrap();
}

fn remove(f: &Fixture, path: &str) {
    std::fs::remove_file(notebook(f).join(path)).unwrap();
}

/// What the human is answered as they pin the file at `address`, or unpin it.
fn says(f: &Fixture, address: &str, pinned: bool) -> (u16, Value) {
    let body = json!({ "idempotencyKey": "k", "address": address, "pinned": pinned });
    send(f, &router(f, true), "POST", PINS, Some(&body))
}

fn pin(f: &Fixture, address: &str) {
    let pinned = (200, json!({ "pinned": true }));
    assert_eq!(says(f, address, true), pinned, "{address}");
}

fn unpin(f: &Fixture, address: &str) {
    let unpinned = (200, json!({ "pinned": false }));
    assert_eq!(says(f, address, false), unpinned, "{address}");
}

/// The addresses that the list of `of`, as `tasks/T-1`, says are pinned; null where it names none.
fn pinned(f: &Fixture, of: &str) -> Value {
    let path = format!("/v1/{of}/files");
    let (status, answer) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{answer}");
    answer["pinned"].clone()
}

/// The paths kept, in the order they were pinned.
fn kept(f: &Fixture) -> Vec<String> {
    sql(f, |db| {
        let mut read = db.prepare("SELECT path FROM notebook_pinned ORDER BY nth")?;
        read.query_map((), |row| row.get(0))?.collect()
    })
}

#[test]
fn a_task_s_files_name_those_pinned_in_the_order_they_were_and_none_before_any_was() {
    let f = fixture();
    made(&f, "c1", "b");
    for name in ["a.md", "b.md", "c d.md"] {
        write(&f, &format!("tasks/T-1/{name}"));
    }
    assert_eq!(pinned(&f, "tasks/T-1"), Value::Null);
    for name in ["c%20d.md", "a.md"] {
        pin(&f, &format!("tasks/T-1/{name}"));
    }
    let both = json!(["tasks/T-1/c%20d.md", "tasks/T-1/a.md"]);
    assert_eq!(pinned(&f, "tasks/T-1"), both);
    // As another device does whose list is a while old.
    pin(&f, "tasks/T-1/c%20d.md");
    assert_eq!(pinned(&f, "tasks/T-1"), both);
    unpin(&f, "tasks/T-1/c%20d.md");
    assert_eq!(pinned(&f, "tasks/T-1"), json!(["tasks/T-1/a.md"]));
    pin(&f, "tasks/T-1/c%20d.md");
    assert_eq!(
        pinned(&f, "tasks/T-1"),
        json!(["tasks/T-1/a.md", "tasks/T-1/c%20d.md"])
    );
}

#[test]
fn a_list_names_no_pinned_file_of_another_folder() {
    let f = fixture();
    made(&f, "c1", "b");
    made(&f, "c2", "b");
    let addresses = ["tasks/T-1/a.md", "tasks/T-2/a.md", "mine/a.md"];
    for address in addresses {
        write(&f, address);
        pin(&f, address);
    }
    assert_eq!(pinned(&f, "tasks/T-1"), json!([addresses[0]]));
    assert_eq!(pinned(&f, "tasks/T-2"), json!([addresses[1]]));
}

#[test]
fn an_agent_s_own_files_name_those_pinned() {
    let f = fixture();
    let own = "projects/repo/notes/ada";
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    write(&f, &format!("{own}/status.html"));
    write(&f, &format!("{own}/log.md"));
    pin(&f, &format!("{own}/status.html"));
    assert_eq!(
        pinned(&f, &format!("agents/{agent}")),
        json!([format!("{own}/status.html")])
    );
}

#[test]
fn a_pinned_file_that_is_gone_is_pinned_still_once_it_is_written_again() {
    let f = fixture();
    made(&f, "c1", "b");
    for name in ["a.md", "b.md"] {
        write(&f, &format!("tasks/T-1/{name}"));
        pin(&f, &format!("tasks/T-1/{name}"));
    }
    remove(&f, "tasks/T-1/a.md");
    assert_eq!(pinned(&f, "tasks/T-1"), json!(["tasks/T-1/b.md"]));
    write(&f, "tasks/T-1/a.md");
    assert_eq!(
        pinned(&f, "tasks/T-1"),
        json!(["tasks/T-1/a.md", "tasks/T-1/b.md"])
    );
}

#[test]
fn a_file_that_is_gone_can_be_unpinned() {
    let f = fixture();
    made(&f, "c1", "b");
    write(&f, "tasks/T-1/a.md");
    pin(&f, "tasks/T-1/a.md");
    remove(&f, "tasks/T-1/a.md");
    unpin(&f, "tasks/T-1/a.md");
    write(&f, "tasks/T-1/a.md");
    assert_eq!(pinned(&f, "tasks/T-1"), Value::Null);
}

#[test]
fn a_pin_goes_with_its_task_s_folder_to_the_project_and_is_one_with_a_pin_made_there() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    write(&f, "tasks/T-1/plan.md");
    pin(&f, "tasks/T-1/plan.md");
    let given = assign_as(&f, None, &task, "a1", f.to.as_str(), "worker");
    assert_eq!(given.0, 200);
    let now = "projects/repo/tasks/T-1/plan.md";
    assert!(notebook(&f).join(now).is_file());
    assert_eq!(pinned(&f, "tasks/T-1"), json!([now]));
    pin(&f, now);
    assert_eq!(kept(&f), ["tasks/T-1/plan.md"]);
    unpin(&f, now);
    assert_eq!(pinned(&f, "tasks/T-1"), Value::Null);
    assert_eq!(kept(&f), [] as [&str; 0]);
}

#[test]
fn pins_nothing_that_isn_t_a_file_of_the_notebook() {
    let f = fixture();
    write(&f, "mine/a.md");
    std::fs::write(notebook(&f).join("../outside.md"), "x").unwrap();
    let none = json!({ "error": "not_found", "message": "no such file" });
    for address in ["mine/gone.md", "mine", "../outside.md", "mine/%ff.md"] {
        assert_eq!(says(&f, address, true), (404, none.clone()), "{address}");
    }
    assert_eq!(kept(&f), [] as [&str; 0]);
}

#[test]
fn refuses_to_pin_by_a_body_it_can_t_read() {
    let f = fixture();
    let long = "a".repeat(crate::NOTEBOOK_ADDRESS_MAX_CHARS + 1);
    for body in [
        json!({ "idempotencyKey": "k", "address": "mine/a.md" }),
        json!({ "address": "mine/a.md", "pinned": true }),
        json!({ "idempotencyKey": "k", "address": "", "pinned": true }),
        json!({ "idempotencyKey": "k", "address": long, "pinned": true }),
        json!({ "idempotencyKey": "k", "address": "mine/a.md", "pinned": "yes" }),
    ] {
        let (status, answer) = send(&f, &router(&f, true), "POST", PINS, Some(&body));
        let refused = (status, &answer["error"]);
        assert_eq!(refused, (400, &json!("invalid_request")), "{body}");
    }
}
