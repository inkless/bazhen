//! `/v1/notebook-opened`: the pages of the notebook the human opened last.

use std::os::unix::fs::symlink;

use jiff::{SignedDuration, Timestamp};

use super::folders::notebook;
use super::routes::{router, send};
use super::starts_in::forget;
use super::*;
use crate::store::opened;

const OPENED: &str = "/v1/notebook-opened";

fn write(f: &Fixture, path: &str, text: &str) {
    let file = notebook(f).join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// What the page that shows the file at `address` is answered as it says that it was opened.
fn says_open(f: &Fixture, address: &str) -> (u16, Value) {
    let body = json!({ "idempotencyKey": "k", "address": address });
    send(f, &router(f, true), "POST", OPENED, Some(&body))
}

/// Opens each, the last of them last.
fn open(f: &Fixture, addresses: &[&str]) {
    for address in addresses {
        assert_eq!(
            says_open(f, address),
            (200, json!({ "kept": true })),
            "{address}"
        );
    }
}

fn last(f: &Fixture, query: &str) -> Vec<Value> {
    let (status, answer) = send(
        f,
        &router(f, true),
        "GET",
        &format!("{OPENED}{query}"),
        None,
    );
    assert_eq!(status, 200, "{answer}");
    answer["files"].as_array().unwrap().clone()
}

/// The addresses of the pages opened last, with `query`.
fn addresses(f: &Fixture, query: &str) -> Vec<String> {
    let address = |file: &Value| file["address"].as_str().unwrap().to_owned();
    last(f, query).iter().map(address).collect()
}

/// Opens the page at `path` as at `at`.
fn open_at(f: &Fixture, path: &str, at: Timestamp) {
    let path = path.to_owned();
    let core = acting(f, None);
    let wrote = core.write(move |tx| opened::open(tx, &path, at));
    f.runtime.block_on(wrote).unwrap().unwrap();
}

/// The paths of the pages kept, the one opened last first, each with its time.
fn kept(f: &Fixture) -> Vec<(String, String)> {
    let core = acting(f, None);
    let read = f.runtime.block_on(core.read(opened::all)).unwrap().unwrap();
    read.into_iter().map(|it| (it.path, it.at)).collect()
}

#[test]
fn shows_the_five_pages_opened_last_each_once_and_none_before_any_was() {
    let f = fixture();
    assert_eq!(last(&f, ""), [] as [Value; 0]);
    let pages = ["a.md", "b.md", "c.md", "d.md", "e.md", "f.md"].map(|name| format!("mine/{name}"));
    for page in &pages {
        write(&f, page, "x");
    }
    open(&f, &pages.each_ref().map(String::as_str));
    open(&f, &["mine/c.md"]);
    assert_eq!(
        addresses(&f, ""),
        [
            "mine/c.md",
            "mine/f.md",
            "mine/e.md",
            "mine/d.md",
            "mine/b.md"
        ]
    );
}

#[test]
fn says_of_each_page_what_it_calls_itself_and_the_task_or_project_it_is_of() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    with_project(&f, "Ann's blog", "/nowhere");
    let own = "projects/Ann-s-blog-20a2e3ab";
    write(
        &f,
        "tasks/T-1/pages/a b.html",
        "<title>Four ways to wait</title>",
    );
    write(&f, "tasks/T-1/plan.md", "# T-1: Fix the build\n");
    write(
        &f,
        &format!("{own}/research/how.md"),
        "# How long it takes\n",
    );
    let (how, page) = (
        format!("{own}/research/how.md"),
        "tasks/T-1/pages/a%20b.html",
    );
    open(&f, &[&how, "tasks/T-1/plan.md", page]);
    let mut shown = last(&f, "");
    let times: Vec<_> = shown
        .iter_mut()
        .map(|file| file["openedAt"].take())
        .collect();
    assert!(times.is_sorted_by_key(|at| std::cmp::Reverse(at.as_str().unwrap().to_owned())));
    let task = json!({ "id": task, "shortId": "T-1", "title": "Fix the build" });
    let file = |address: &str, path: &str, says: Value, project: Value, task: &Value| {
        json!({
            "address": address, "path": path, "says": says, "project": project, "task": task,
            "openedAt": null,
        })
    };
    assert_eq!(
        shown,
        [
            file(
                page,
                "pages/a b.html",
                json!("Four ways to wait"),
                Value::Null,
                &task
            ),
            file(
                "tasks/T-1/plan.md",
                "plan.md",
                Value::Null,
                Value::Null,
                &task
            ),
            file(
                &how,
                "research/how.md",
                json!("How long it takes"),
                json!("Ann's blog"),
                &Value::Null
            ),
        ]
    );
}

#[test]
fn shows_the_pages_of_one_project_or_of_none_or_of_all() {
    let f = fixture();
    with_project(&f, "larkspur", "/nowhere");
    let mine = ["1", "2", "3", "4", "5", "6"].map(|name| format!("mine/{name}.md"));
    for page in mine
        .iter()
        .map(String::as_str)
        .chain(["projects/larkspur/playbook.md"])
    {
        write(&f, page, "x");
    }
    open(&f, &["projects/larkspur/playbook.md"]);
    open(&f, &mine.each_ref().map(String::as_str));
    let playbook = ["projects/larkspur/playbook.md"];
    let newest = [
        "mine/6.md",
        "mine/5.md",
        "mine/4.md",
        "mine/3.md",
        "mine/2.md",
    ];
    assert_eq!(addresses(&f, "?project=Larkspur"), playbook);
    assert_eq!(addresses(&f, "?project="), newest);
    assert_eq!(addresses(&f, ""), newest);
    assert_eq!(addresses(&f, "?project=other"), [] as [&str; 0]);
    forget(&f, "larkspur");
    assert_eq!(addresses(&f, "?project=larkspur"), playbook);
}

#[test]
fn leaves_out_a_page_that_is_gone_for_the_next_and_shows_it_again_once_it_is_back() {
    let f = fixture();
    let pages = ["1", "2", "3", "4", "5", "6"].map(|name| format!("mine/{name}.md"));
    for page in &pages {
        write(&f, page, "x");
    }
    open(&f, &pages.each_ref().map(String::as_str));
    std::fs::remove_file(notebook(&f).join("mine/5.md")).unwrap();
    assert_eq!(
        addresses(&f, ""),
        [
            "mine/6.md",
            "mine/4.md",
            "mine/3.md",
            "mine/2.md",
            "mine/1.md"
        ]
    );
    write(&f, "mine/5.md", "written anew");
    assert_eq!(
        addresses(&f, ""),
        [
            "mine/6.md",
            "mine/5.md",
            "mine/4.md",
            "mine/3.md",
            "mine/2.md"
        ]
    );
}

#[test]
fn follows_a_page_whose_task_was_given_a_project_and_shows_it_once_when_it_is_opened_there_too() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    write(&f, "tasks/T-1/plan.md", "x");
    write(&f, "tasks/T-1/notes.md", "x");
    open(&f, &["tasks/T-1/plan.md", "tasks/T-1/notes.md"]);
    assert_eq!(
        assign_as(&f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    let now = [
        "projects/repo/tasks/T-1/notes.md",
        "projects/repo/tasks/T-1/plan.md",
    ];
    assert!(notebook(&f).join(now[1]).is_file());
    assert_eq!(addresses(&f, "?project=repo"), now);
    // By the address it had, as a page left open says it.
    open(&f, &["tasks/T-1/plan.md"]);
    assert_eq!(addresses(&f, ""), [now[1], now[0]]);
    open(&f, &[now[0]]);
    assert_eq!(addresses(&f, ""), now);
}

#[test]
fn a_task_s_page_is_of_the_task_s_project_also_where_its_folder_hasn_t_moved_there() {
    let f = fixture();
    let task = made(&f, "c1", "b");
    assert_eq!(
        assign_as(&f, None, &task, "a1", f.to.as_str(), "worker").0,
        200
    );
    write(&f, "tasks/T-1/plan.md", "x");
    open(&f, &["tasks/T-1/plan.md"]);
    assert_eq!(addresses(&f, "?project=repo"), ["tasks/T-1/plan.md"]);
    assert_eq!(addresses(&f, "?project="), [] as [&str; 0]);
}

#[test]
fn keeps_no_page_of_a_folder_that_tools_fill_and_says_so() {
    let f = fixture();
    write(&f, "mine/node_modules/react/README.md", "x");
    assert_eq!(
        says_open(&f, "mine/node_modules/react/README.md"),
        (200, json!({ "kept": false }))
    );
    assert_eq!(last(&f, ""), [] as [Value; 0]);
}

#[test]
fn takes_no_page_that_isn_t_a_file_of_the_notebook() {
    let f = fixture();
    write(&f, "mine/.hidden.md", "x");
    write(&f, "mine/a.md", "x");
    symlink("a.md", notebook(&f).join("mine/link.md")).unwrap();
    std::fs::write(notebook(&f).join("../outside.md"), "x").unwrap();
    let none = (
        404,
        json!({ "error": "not_found", "message": "no such file" }),
    );
    for address in [
        "mine/gone.md",
        "mine/.hidden.md",
        "mine/link.md",
        "mine",
        "../outside.md",
        "mine/%2e%2e/../../outside.md",
        "/mine/a.md",
        "mine/a.md/",
        "mine/%ff.md",
    ] {
        assert_eq!(says_open(&f, address), none, "{address}");
    }
    assert_eq!(kept(&f), []);
}

#[test]
fn refuses_a_body_or_a_query_it_can_t_read() {
    let f = fixture();
    let long = "a".repeat(crate::NOTEBOOK_ADDRESS_MAX_CHARS + 1);
    for body in [
        json!({}),
        json!({ "address": "mine/a.md" }),
        json!({ "idempotencyKey": "k" }),
        json!({ "idempotencyKey": "k", "address": "" }),
        json!({ "idempotencyKey": "k", "address": long }),
    ] {
        let (status, answer) = send(&f, &router(&f, true), "POST", OPENED, Some(&body));
        assert_eq!(
            (status, &answer["error"]),
            (400, &json!("invalid_request")),
            "{body}"
        );
    }
    for query in ["?projet=a", "?project=a&project=b"] {
        let (status, _) = send(
            &f,
            &router(&f, true),
            "GET",
            &format!("{OPENED}{query}"),
            None,
        );
        assert_eq!(status, 400, "{query}");
    }
}

#[test]
fn keeps_the_two_hundred_pages_opened_last_however_long_ago() {
    let f = fixture();
    let long_ago: Timestamp = "2020-01-01T00:00:00Z".parse().unwrap();
    for n in 1..=201 {
        open_at(&f, &format!("{n}.md"), long_ago);
    }
    let paths: Vec<String> = kept(&f).into_iter().map(|(path, _)| path).collect();
    let newest: Vec<String> = (2..=201).rev().map(|n| format!("{n}.md")).collect();
    assert_eq!(paths, newest);
}

#[test]
fn a_page_opened_again_at_once_is_opened_once_and_later_again() {
    let f = fixture();
    let first: Timestamp = "2026-12-27T10:00:00Z".parse().unwrap();
    let after = |ms| first + SignedDuration::from_millis(ms);
    let at = |ms| vec![("a.md".to_owned(), format!("{:.3}", after(ms)))];
    open_at(&f, "a.md", first);
    open_at(&f, "a.md", after(1_999));
    assert_eq!(kept(&f), at(0));
    open_at(&f, "a.md", after(2_000));
    assert_eq!(kept(&f), at(2_000));
}

#[test]
fn the_page_opened_last_is_first_even_where_the_clock_was_set_back() {
    let f = fixture();
    let noon: Timestamp = "2026-12-27T12:00:00Z".parse().unwrap();
    open_at(&f, "a.md", noon);
    open_at(&f, "b.md", noon - SignedDuration::from_hours(1));
    let paths: Vec<String> = kept(&f).into_iter().map(|(path, _)| path).collect();
    assert_eq!(paths, ["b.md", "a.md"]);
}

#[test]
fn clears_the_pages_of_every_project_at_once() {
    let f = fixture();
    write(&f, "mine/a.md", "x");
    write(&f, "projects/larkspur/playbook.md", "x");
    open(&f, &["mine/a.md", "projects/larkspur/playbook.md"]);
    let clear = format!("{OPENED}/clear");
    let body = json!({ "idempotencyKey": "k" });
    assert_eq!(
        send(&f, &router(&f, true), "POST", &clear, Some(&body)),
        (200, json!({ "files": [] }))
    );
    assert_eq!(kept(&f), []);
}

#[test]
fn what_the_human_opened_is_theirs_alone_to_read_and_to_say() {
    let open: Vec<_> = AGENT_OPEN
        .iter()
        .filter(|(_, path)| path.starts_with("/notebook"))
        .collect();
    assert_eq!(open, [] as [&(&str, &str); 0]);
}
