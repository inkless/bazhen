//! `GET /v1/search`: the tasks and folders that have some words, in their names or their files.

use std::time::{Duration, SystemTime};

use super::folders::notebook;
use super::routes::{router, send};
use super::set::set_as;
use super::task_list::encoded;
use super::*;
use crate::search::{SEARCH_FILES_SHOWN, SEARCH_FIND_MAX_CHARS, SEARCH_PAGE};

/// Writes `text` as a file of the notebook, last changed `hours` ago.
fn put(f: &Fixture, file: &str, text: &str, hours: u64) {
    let at = notebook(f).join(file);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, text).unwrap();
    let written = SystemTime::now() - Duration::from_hours(hours);
    let file = std::fs::File::options().write(true).open(at).unwrap();
    file.set_modified(written).unwrap();
}

/// What `GET /v1/search` answers the human asking with `query`.
fn asked(f: &Fixture, query: &[(&str, &str)]) -> (u16, Value) {
    let query: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect();
    let path = format!("/v1/search?{}", query.join("&"));
    send(f, &router(f, true), "GET", &path, None)
}

fn page(f: &Fixture, query: &[(&str, &str)]) -> Value {
    let (status, page) = asked(f, query);
    assert_eq!(status, 200, "{page}");
    page
}

/// Each result of a page, in order: its task's short id, or its folder's path in its project.
fn listed(page: &Value) -> Vec<String> {
    let results = page["results"].as_array().unwrap().iter();
    let names = results.map(|it| it["task"]["shortId"].as_str().or(it["below"].as_str()));
    names.map(|name| name.unwrap().to_owned()).collect()
}

fn found(f: &Fixture, words: &str) -> Vec<String> {
    listed(&page(f, &[("find", words)]))
}

/// Tasks of these titles, `T-1` the first.
fn titled<const N: usize>(f: &Fixture, titles: [&str; N]) -> [String; N] {
    titles.map(|title| made_titled(f, title, title, "b"))
}

fn in_project(f: &Fixture, task: &str, project: &str) {
    let (task, project) = (task.to_owned(), project.to_owned());
    sql(f, move |db| {
        db.execute(
            "UPDATE tasks SET project = ?2 WHERE id = ?1",
            (task, project),
        )
    });
}

#[test]
fn finds_a_number_then_names_headings_lines_pages_and_file_names_each_the_newest_first() {
    let f = fixture();
    titled(
        &f,
        [
            "The reload button",
            "Two",
            "Three",
            "Four",
            "Five",
            "Six",
            "Seven",
            "Button",
        ],
    );
    put(
        &f,
        "tasks/T-2/plan.md",
        "# Plan\n\nA button that may reload.",
        1,
    );
    put(&f, "tasks/T-3/plan.md", "# Plan\n\nThe reload button.", 9);
    put(&f, "tasks/T-4/plan.md", "# A button to reload", 9);
    put(
        &f,
        "tasks/T-5/plan.md",
        "Reload it.\n\nThe button is blue.",
        0,
    );
    put(&f, "tasks/T-6/reload/button.png", "", 0);
    put(&f, "tasks/T-7/plan.md", "A button; to reload.", 2);
    put(&f, "tasks/T-8/reload.png", "", 5);
    put(&f, "tasks/notes/plan.md", "A preloaded button.", 0);
    let all = page(&f, &[("find", "reload button")]);
    assert_eq!(
        listed(&all),
        ["T-1", "T-8", "T-4", "T-3", "T-2", "T-7", "T-5", "T-6"]
    );
    assert_eq!(
        all["counts"],
        json!({ "number": 0, "name": 2, "heading": 1, "text": 3, "apart": 1, "fileName": 1 })
    );
    for number in ["T-5", "t-5", "5"] {
        assert_eq!(found(&f, number).first().unwrap(), "T-5", "{number}");
    }
    assert_eq!(
        page(&f, &[("find", "5")])["results"][0]["part"],
        json!("number")
    );
}

#[test]
fn a_result_says_where_the_words_are_and_in_how_many_lines_and_files() {
    let f = fixture();
    let [task] = titled(&f, ["Sync"]);
    let text = "<h1>T-1 How sync goes</h1><h2>The bar</h2>\
        <p>Its <b>reload</b> button.</p><p>A button, a reload.</p>";
    put(&f, "tasks/T-1/files/bar.html", text, 1);
    put(&f, "tasks/T-1/plan.md", "The reload\nbutton.", 5);
    put(&f, "tasks/T-1/run.js", "reload(button)", 0);
    let all = page(&f, &[("find", "Reload button")]);
    let mut result = all["results"][0].clone();
    let file = result["hit"]["file"].take();
    let at = result["at"].take();
    assert_eq!(
        result,
        json!({
            "task": { "id": task, "shortId": "T-1", "title": "Sync", "stands": "available" },
            "project": null, "below": "T-1", "at": null, "part": "text",
            "hit": { "file": null, "under": "The bar", "line": "Its reload button." },
            "places": 3, "pages": 2, "named": 0, "files": [], "fileCount": 3,
        })
    );
    assert_eq!(
        file,
        json!({
            "path": "files/bar.html", "address": file["address"], "modifiedAt": at, "kept": false,
            "says": "How sync goes",
        })
    );
}

#[test]
fn finds_a_task_by_its_brief_and_once_for_all_its_folders() {
    let f = fixture();
    let task = made_titled(&f, "k", "Sync", "Move the reload button.");
    assert_eq!(
        page(&f, &[("find", "reload button")])["results"][0]["hit"],
        json!({ "file": null, "under": null, "line": "Move the reload button." })
    );
    put(&f, "tasks/T-1/a.md", "The reload button.", 1);
    put(&f, &format!("tasks/{task}/b.md"), "The reload button.", 2);
    let all = page(&f, &[("find", "reload button")]);
    assert_eq!(listed(&all), ["T-1"]);
    let result = &all["results"][0];
    assert_eq!(
        (&result["pages"], &result["places"]),
        (&json!(2), &json!(3))
    );
}

#[test]
fn keeps_to_the_project_asked_for_and_counts_what_the_others_have() {
    let f = fixture();
    let [one, two, ..] = titled(&f, ["Reload one", "Reload two", "Reload three"]);
    in_project(&f, &one, "repo");
    in_project(&f, &two, "gone");
    with_project(&f, "atlas", "/nowhere/atlas");
    put(&f, "projects/atlas/a.md", "reload", 0);
    put(&f, "projects/atlas/research/a.md", "reload", 0);
    put(&f, "projects/atlas/notes/reload.png", "", 0);
    let of = |project| page(&f, &[("find", "reload"), ("project", project)]);
    let repo = of("REPO");
    assert_eq!(listed(&repo), ["T-1"]);
    assert_eq!(repo["counts"]["name"], json!(1));
    assert_eq!(
        repo["elsewhere"],
        json!([{ "project": null, "count": 2 }, { "project": "atlas", "count": 2 }])
    );
    let mut none = listed(&of(""));
    none.sort();
    assert_eq!(none, ["T-2", "T-3"]);
    let all = page(&f, &[("find", "reload")]);
    assert_eq!((listed(&all).len(), &all["elsewhere"]), (6, &json!([])));
}

#[test]
fn asked_for_nothing_in_one_project_counts_what_each_other_has_past_the_page_too() {
    let f = fixture();
    for n in 0..=SEARCH_PAGE {
        put(&f, &format!("projects/repo/{n}/a.md"), "", 1);
    }
    put(&f, "projects/atlas/a.md", "", 60);
    put(&f, "projects/atlas/research/a.md", "", 60);
    let repo = page(&f, &[("find", ""), ("project", "repo")]);
    assert_eq!(
        (listed(&repo).len(), &repo["counts"]["text"]),
        (SEARCH_PAGE, &json!(SEARCH_PAGE + 1))
    );
    assert_eq!(
        repo["elsewhere"],
        json!([{ "project": "atlas", "count": 2 }])
    );
}

#[test]
fn keeps_to_the_state_kind_and_time_asked_for() {
    let f = fixture();
    let [_, held, later, done, _] = titled(&f, ["Free", "Held", "Later", "Done", "Dropped"]);
    let dropped = "T-5";
    assert_eq!(
        assign_as(&f, None, &held, "g", f.to.as_str(), "lead").0,
        200
    );
    assert_eq!(
        set_as(&f, None, &later, "s", json!({ "putOff": true })).0,
        200
    );
    for (task, outcome) in [(done.as_str(), "done"), (dropped, "cancelled")] {
        assert_eq!(
            finish_as(&f, None, task, &finishing(task, outcome, None, false)).0,
            200
        );
    }
    for (n, file) in ["a.md", "a.html", "a.png", "a.js", "a.txt"]
        .iter()
        .enumerate()
    {
        put(
            &f,
            &format!("tasks/T-{}/{file}", n + 1),
            "reload",
            24 * u64::try_from(n).unwrap(),
        );
    }
    put(&f, "tasks/notes/b.md", "reload", 0);
    for (state, task) in [
        ("held", "T-2"),
        ("available", "T-1"),
        ("put_off", "T-3"),
        ("done", "T-4"),
        ("cancelled", dropped),
    ] {
        let all = page(&f, &[("state", state)]);
        assert_eq!(listed(&all), [task], "{state}");
        assert_eq!(all["results"][0]["task"]["stands"], json!(state));
    }
    let kinds = ["web", "picture", "text"].map(|kind| listed(&page(&f, &[("kind", kind)])));
    let [web, picture, mut text] = kinds;
    text.sort();
    assert_eq!(
        (web, picture),
        (vec!["T-2".to_owned()], vec!["T-3".to_owned()])
    );
    assert_eq!(text, ["T-1", "T-4", "T-5", "notes"]);
    let ago =
        |hours: i64| (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours)).to_string();
    let (since, before) = (ago(60), ago(12));
    let time = [("since", since.as_str()), ("before", before.as_str())];
    assert_eq!(listed(&page(&f, &time)), ["T-2", "T-3"]);
    assert_eq!(
        listed(&page(&f, &[&time[..], &[("find", "reload")]].concat())),
        ["T-2"]
    );
    // The tasks alone go by their own time, which is now for all of these.
    assert_eq!(
        listed(&page(&f, &[&time[..], &[("of", "tasks")]].concat())),
        Vec::<String>::new()
    );
    assert_eq!(listed(&page(&f, &[time[0], ("of", "tasks")])).len(), 5);
}

#[test]
fn asked_for_tasks_dates_each_by_when_it_was_made_taken_or_finished() {
    let f = fixture();
    let [_, held, done] = titled(&f, ["Reload a", "Reload b", "Reload c"]);
    assert_eq!(
        assign_as(&f, None, &held, "g", f.to.as_str(), "lead").0,
        200
    );
    assert_eq!(
        finish_as(&f, None, &done, &finishing("d", "done", None, false)).0,
        200
    );
    sql(&f, |db| {
        db.execute_batch(
            "UPDATE tasks SET finished_at = '2026-02-03T04:05:06.789Z' WHERE short_number = 3;
             UPDATE assignments SET id = 'asg_019b45d24da87000a000000000000001'",
        )
    });
    put(&f, "tasks/T-3/a.md", "reload", 0);
    let all = page(&f, &[("find", "reload"), ("of", "tasks")]);
    let times: Vec<Value> = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["at"].clone())
        .collect();
    assert_eq!(listed(&all), ["T-1", "T-3", "T-2"]);
    assert_eq!(
        times[1..],
        [
            json!("2026-02-03T04:05:06.789Z"),
            json!("2025-12-22T11:29:29.000Z")
        ]
    );
}

#[test]
fn a_folder_of_no_task_found_by_its_name_alone_has_its_newest_file_to_open() {
    let f = fixture();
    titled(&f, ["Research the bar"]);
    put(&f, "tasks/T-1/plan.md", "a", 0);
    put(&f, "projects/repo/research/old.md", "a", 9);
    put(&f, "projects/repo/research/new.md", "# What was read", 1);
    let all = page(&f, &[("find", "research")]);
    assert_eq!(listed(&all), ["T-1", "research"]);
    let [task, folder] = [0, 1].map(|n| &all["results"][n]);
    assert_eq!((&task["files"], &task["hit"]), (&json!([]), &Value::Null));
    assert_eq!(folder["hit"], Value::Null);
    let files = folder["files"].as_array().unwrap();
    let named = files.iter().map(|file| (&file["path"], &file["says"]));
    assert_eq!(
        named.collect::<Vec<_>>(),
        [(&json!("new.md"), &json!("What was read"))]
    );
}

/// Of the first result: its name, its part, the path of the file it leads to, and how many files fit.
fn first(f: &Fixture, find: &str) -> (String, Value, Value, Value) {
    let all = page(f, &[("find", find)]);
    let result = &all["results"][0];
    let name = listed(&all).first().cloned().unwrap_or_default();
    (
        name,
        result["part"].clone(),
        result["hit"]["file"]["path"].clone(),
        result["named"].clone(),
    )
}

#[test]
fn a_file_s_place_finds_it_before_all_else_however_much_of_the_way_is_written() {
    let f = fixture();
    let [task, _, _] = titled(&f, ["Links", "Quotes", "Bar"]);
    in_project(&f, &task, "repo");
    put(&f, "projects/repo/tasks/T-1/pictures/index.html", "a", 9);
    put(
        &f,
        "projects/repo/tasks/T-1/pictures/index.html.txt",
        "a",
        0,
    );
    put(&f, "tasks/T-3/pictures/index.html", "a", 0);
    let root = notebook(&f).to_string_lossy().into_owned();
    let whole = format!("{root}/projects/repo/tasks/T-1/pictures/index.html");
    let quoted = format!("# {whole}\n\nt-1/pictures/index.html");
    put(&f, "tasks/T-2/notes.md", &quoted, 0);
    put(&f, "projects/repo/tasks/T-1/plan.md", &quoted, 0);
    for find in [
        "T-1/pictures/index.html",
        "t-1/Pictures/index.html",
        "/T-1/pictures/index.html",
        "tasks/T-1/pictures/index.html",
        "projects/repo/tasks/T-1/pictures/index.html",
        "~/.local/share/bazhen/notebook/projects/repo/tasks/T-1/pictures/index.html",
        &whole,
    ] {
        assert_eq!(
            first(&f, find),
            (
                "T-1".to_owned(),
                json!("number"),
                json!("pictures/index.html"),
                json!(1)
            ),
            "{find}"
        );
    }
}

#[test]
fn a_task_s_number_and_the_end_of_a_file_s_path_lead_to_that_file_and_not_to_a_quote_of_it() {
    let f = fixture();
    titled(&f, ["Links"]);
    put(&f, "tasks/T-1/pictures/index.html", "a", 9);
    put(&f, "tasks/T-1/plan.md", "See T-1 pictures/index.html.", 0);
    assert_eq!(
        first(&f, "T-1 pictures/index.html"),
        (
            "T-1".to_owned(),
            json!("name"),
            json!("pictures/index.html"),
            json!(1)
        )
    );
    let (_, _, file, named) = first(&f, "T-1 pictures");
    assert_eq!((file, named), (json!("plan.md"), json!(0)));
}

#[test]
fn a_folder_s_place_leads_to_its_newest_file_and_says_how_many_fit() {
    let f = fixture();
    titled(&f, ["Links"]);
    for (file, hours) in [("a.png", 3), ("b.png", 1), ("c.png", 2)] {
        put(&f, &format!("tasks/T-1/pictures/{file}"), "", hours);
    }
    put(&f, "tasks/T-1/plan.md", "a", 0);
    for (find, part) in [
        ("T-1/pictures", "number"),
        ("tasks/T-1/pictures/", "number"),
        ("T-1/pic", "number"),
        ("T-1 pictures", "name"),
        ("pictures", "fileName"),
    ] {
        let found = first(&f, find);
        let hit = (
            "T-1".to_owned(),
            json!(part),
            json!("pictures/b.png"),
            json!(3),
        );
        assert_eq!(found, hit, "{find}");
    }
    let (task, part, file, named) = first(&f, "tasks/T-1");
    assert_eq!(
        (task.as_str(), part, file, named),
        ("T-1", json!("number"), Value::Null, json!(0))
    );
}

#[test]
fn a_file_in_a_folder_named_by_its_task_s_long_id_or_in_one_of_no_task_is_found_by_its_place() {
    let f = fixture();
    let [task] = titled(&f, ["Links"]);
    put(&f, &format!("tasks/{task}/plan.md"), "a", 0);
    put(&f, "tasks/notes/log.md", "a", 0);
    put(&f, "projects/repo/tasks/notes/log.md", "a", 9);
    put(&f, "projects/repo/playbook.md", "a", 0);
    let long = format!("tasks/{task}/plan.md");
    for find in ["T-1/plan.md", "tasks/T-1/plan.md", &long] {
        assert_eq!(first(&f, find).0, "T-1", "{find}");
        assert_eq!(first(&f, find).1, json!("number"), "{find}");
    }
    let of = |find| page(&f, &[("find", find)])["results"].clone();
    let own = of("repo/playbook.md");
    assert_eq!(own[0]["hit"]["file"]["path"], json!("playbook.md"));
    // On the disk, the one in the project alone is there.
    let disk = of("/n/projects/repo/tasks/notes/log.md");
    assert_eq!(disk.as_array().unwrap().len(), 1, "{disk}");
    assert_eq!(disk[0]["project"], json!("repo"));
}

#[test]
fn a_place_is_found_by_the_starts_of_its_names_after_those_written_whole() {
    let f = fixture();
    let titles: [String; 12] = std::array::from_fn(|n| format!("Task {n}"));
    titled(&f, titles.each_ref().map(String::as_str));
    for (task, file, hours) in [
        ("T-1", "pic/a.png", 9),
        ("T-2", "pictures/a.png", 0),
        ("T-10", "pic/a.png", 1),
        ("T-11", "pictures/a.png", 0),
    ] {
        put(&f, &format!("tasks/{task}/{file}"), "", hours);
    }
    assert_eq!(found(&f, "T1/pic/a.png"), ["T-1", "T-11", "T-10"]);
    assert_eq!(found(&f, "ta/T2/p/a"), ["T-2"]);
    assert_eq!(found(&f, "T2/a.png"), Vec::<String>::new());
}

#[test]
fn a_task_s_number_is_found_without_its_dash_alone_and_beside_a_file_s_name() {
    let f = fixture();
    titled(&f, ["Links", "About t1"]);
    put(&f, "tasks/T-1/plan.md", "a", 0);
    let all = page(&f, &[("find", "t1")]);
    assert_eq!(listed(&all), ["T-1", "T-2"]);
    assert_eq!(all["results"][0]["part"], json!("number"));
    assert_eq!(first(&f, "T1 plan.md").2, json!("plan.md"));
}

#[test]
fn a_path_inside_a_folder_leads_to_its_files_the_newest_first_before_the_pages_that_quote_it() {
    let f = fixture();
    titled(&f, ["Links", "Quotes", "Bar"]);
    put(&f, "tasks/T-1/pictures/index.html", "a", 3);
    put(
        &f,
        "tasks/T-1/plan.md",
        "They go to pictures/index.html.",
        0,
    );
    put(&f, "tasks/T-3/pictures/index.html", "a", 4);
    put(&f, "tasks/T-2/notes.md", "See pictures/index.html.", 1);
    for find in ["pictures/index.html", "/index.html"] {
        let all = page(&f, &[("find", find)]);
        assert_eq!(listed(&all), ["T-1", "T-3", "T-2"], "{find}");
        let file = &all["results"][0]["hit"]["file"];
        assert_eq!(file["path"], "pictures/index.html", "{find}");
        assert_eq!(all["counts"]["number"], json!(2), "{find}");
        assert_eq!(all["counts"]["text"], json!(1), "{find}");
    }
    for find in ["pic/ind", "Pictures/index_html", "/pictures/"] {
        let all = page(&f, &[("find", find)]);
        assert_eq!(listed(&all)[..2], ["T-1", "T-3"], "{find}");
    }
    // Without a slash it is words, which a page has before a file's name does.
    let words = page(&f, &[("find", "index.html")]);
    assert_eq!(listed(&words), ["T-1", "T-2", "T-3"]);
    assert_eq!(words["results"][0]["hit"]["file"]["path"], "plan.md");
}

#[test]
fn asked_for_nothing_lists_what_was_written_the_newest_first_with_its_newest_files() {
    let f = fixture();
    titled(&f, ["Old", "None", "New"]);
    put(&f, "tasks/T-1/a.md", "a", 30);
    for n in 0..=SEARCH_FILES_SHOWN {
        put(
            &f,
            &format!("tasks/T-3/{n}.md"),
            "# A page of its own",
            2 + u64::try_from(n).unwrap(),
        );
    }
    put(&f, "projects/repo/research/b.md", "b", 1);
    let all = page(&f, &[]);
    assert_eq!(listed(&all), ["research", "T-3", "T-1"]);
    let new = &all["results"][1];
    let files = new["files"].as_array().unwrap();
    assert_eq!(
        (files.len(), &new["fileCount"]),
        (SEARCH_FILES_SHOWN, &json!(SEARCH_FILES_SHOWN + 1))
    );
    assert_eq!(
        (&files[0]["path"], &files[1]["path"]),
        (&json!("0.md"), &json!("1.md"))
    );
    assert_eq!(files[0]["says"], json!("A page of its own"));
    assert_eq!(
        (&new["at"], &new["hit"]),
        (&files[0]["modifiedAt"], &Value::Null)
    );
    assert_eq!(listed(&page(&f, &[("of", "tasks")])).len(), 3);
}

#[test]
fn goes_on_from_the_last_result_of_a_page() {
    let f = fixture();
    let many = SEARCH_PAGE + 5;
    for n in 0..many {
        put(
            &f,
            &format!("projects/repo/r{n}/a.md"),
            "reload",
            u64::try_from(n / 2).unwrap(),
        );
    }
    let first = page(&f, &[("find", "reload")]);
    let next = first["next"].as_str().unwrap();
    // Newer than all of the first page, so it moves none of the second.
    put(&f, "projects/repo/late/a.md", "reload", 0);
    let second = page(&f, &[("find", "reload"), ("after", next)]);
    assert_eq!(second["next"], Value::Null);
    assert_eq!(second["counts"]["text"], json!(many + 1));
    let mut both = [listed(&first), listed(&second)].concat();
    assert_eq!((listed(&first).len(), both.len()), (SEARCH_PAGE, many));
    both.sort();
    both.dedup();
    assert_eq!(both.len(), many);
}

#[test]
fn reads_nothing_through_a_link_and_counts_what_is_closed_to_it() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

    let f = fixture();
    let beside = f.config().join("beside");
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(beside.join("a.md"), "reload").unwrap();
    put(&f, "projects/repo/research/open.md", "reload", 0);
    let research = notebook(&f).join("projects/repo/research");
    symlink(beside.join("a.md"), research.join("link.md")).unwrap();
    symlink(&beside, notebook(&f).join("projects/repo/out")).unwrap();
    let all = page(&f, &[("find", "reload")]);
    assert_eq!(
        (listed(&all), &all["results"][0]["pages"]),
        (vec!["research".to_owned()], &json!(1))
    );
    if std::fs::metadata(&beside).unwrap().uid() == 0 {
        return;
    }
    let shut = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(research.join("open.md"), shut).unwrap();
    let all = page(&f, &[("find", "reload")]);
    assert_eq!((listed(&all), &all["leftOut"]), (vec![], &json!(1)));
    assert_eq!(
        (&all["more"], &all["outOfTime"]),
        (&json!(false), &json!(false))
    );
}

#[test]
fn refuses_what_it_can_t_read_of_a_query() {
    let f = fixture();
    let most = "é".repeat(SEARCH_FIND_MAX_CHARS);
    let long = format!("{most}é");
    for query in [
        [("find", long.as_str())],
        [("of", "files")],
        [("state", "open")],
        [("kind", "folder")],
        [("since", "yesterday")],
        [("before", "2026")],
        [("after", "3")],
        [("words", "reload")],
    ] {
        assert_eq!(asked(&f, &query).0, 400, "{query:?}");
    }
    assert_eq!(asked(&f, &[("find", &most)]).0, 200);
}

#[test]
fn searches_for_the_human_alone() {
    assert!(!AGENT_OPEN.iter().any(|(_, path)| *path == "/search"));
}
