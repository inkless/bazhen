//! What `GET /v1/search` finds by name: tasks, folders at any depth and files, and in what order.

use super::folders::notebook;
use super::search::{asked, in_project, listed, named, page, put, titled};
use super::*;
use crate::search::SEARCH_PAGE;

fn found(f: &Fixture, words: &str) -> Vec<String> {
    named(&page(f, &[("find", words)]))
}

/// What of a page's names is at `key`.
fn each(page: &Value, key: &str) -> Vec<Value> {
    let names = page["names"].as_array().unwrap().iter();
    names.map(|name| name[key].clone()).collect()
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn finds_a_folder_in_another_by_half_its_name_with_what_it_holds_and_when_it_was_written_in() {
    let f = fixture();
    with_project(&f, "atlas", "/nowhere/atlas");
    let old = "projects/atlas/leads/lead-1/old-mailbox";
    put(&f, &format!("{old}/a.md"), "a", 9);
    put(&f, &format!("{old}/deep/er/b.log"), "b", 2);
    put(
        &f,
        "projects/atlas/leads/lead-1/handoff.md",
        "The mailbox is gone.",
        0,
    );
    let all = page(&f, &[("find", "mailbox")]);
    let newest = page(&f, &[("find", "b.log")])["names"][0]["at"].clone();
    assert_eq!(
        all["names"],
        json!([{
            "of": "folder", "name": "old-mailbox", "task": null, "project": "atlas",
            "below": "leads/lead-1", "path": old, "at": newest, "file": null, "fileCount": 2,
            "alike": 0, "like": null,
        }])
    );
    // A name takes nothing from the text.
    assert_eq!((&all["nameCount"], listed(&all).len()), (&json!(1), 1));
}

#[test]
fn a_file_called_exactly_so_comes_before_a_task_with_the_word_in_its_title() {
    let f = fixture();
    let [task, _] = titled(&f, ["Costs", "What spending is for"]);
    put(&f, "tasks/T-1/pages/spending.html", "<h1>a</h1>", 9);
    let all = page(&f, &[("find", "spending")]);
    let first = &all["names"][0];
    assert_eq!(named(&all), ["spending.html", "T-2"]);
    assert_eq!(
        (
            &first["of"],
            &first["task"]["id"],
            &first["below"],
            &first["path"]
        ),
        (&json!("file"), &json!(task), &json!("pages"), &json!(""))
    );
    assert_eq!(first["file"]["path"], json!("pages/spending.html"));
    assert_eq!(each(&all, "of"), ["file", "task"]);
}

#[test]
fn a_name_that_is_it_comes_first_then_one_begun_then_one_within_a_word_then_one_with_its_place() {
    let f = fixture();
    put(&f, "tasks/safe/warden.md", "a", 50);
    put(&f, "tasks/safe/the-warden-s-keys.md", "a", 40);
    put(&f, "tasks/safe/housewarden.md", "a", 1);
    put(&f, "tasks/other/a.md", "a", 0);
    assert_eq!(
        found(&f, "warden"),
        ["warden.md", "the-warden-s-keys.md", "housewarden.md"]
    );
    // From three letters on, and never across two words.
    assert_eq!(found(&f, "wa"), ["the-warden-s-keys.md", "warden.md"]);
    assert_eq!(found(&f, "ens"), Vec::<String>::new());
    put(&f, "tasks/lead-1/handoff.md", "a", 30);
    put(&f, "tasks/lead-1/handoff-notes.md", "a", 2);
    put(&f, "tasks/other/lead-1-handoff.txt", "a", 60);
    put(&f, "tasks/other/handoff.md", "a", 0);
    assert_eq!(
        found(&f, "lead-1 handoff"),
        ["lead-1-handoff.txt", "handoff.md", "handoff-notes.md"]
    );
}

#[test]
fn a_name_s_ending_case_dashes_and_spaces_don_t_count() {
    let f = fixture();
    put(&f, "tasks/lead/Page-Check.html", "a", 9);
    put(&f, "tasks/lead/page-check-2.html", "a", 0);
    for find in ["page check", "pagecheck", "Page_check", "page-check.html"] {
        assert_eq!(
            found(&f, find).first().unwrap(),
            "Page-Check.html",
            "{find}"
        );
    }
    put(&f, "tasks/lead/山水-说明.md", "a", 0);
    assert_eq!(found(&f, "说明"), ["山水-说明.md"]);
}

#[test]
fn the_newest_of_a_kind_comes_first_and_old_versions_last() {
    let f = fixture();
    f.try_keep("**/plan.md", "plans/{date}-plan.md").unwrap();
    put(&f, "tasks/a/plans/2026-12-24-plan.md", "a", 0);
    put(&f, "tasks/b/our-plan.md", "a", 9);
    put(&f, "tasks/c/my-plan.md", "a", 5);
    let all = page(&f, &[("find", "plan md")]);
    assert_eq!(
        named(&all),
        ["my-plan.md", "our-plan.md", "2026-12-24-plan.md"]
    );
    assert_eq!(all["names"][2]["file"]["kept"], json!(true));
}

#[test]
fn a_typing_mistake_is_forgiven_only_where_no_name_and_no_text_has_the_words() {
    let f = fixture();
    let [_, _] = titled(&f, ["Charts by mermaid", "Another"]);
    put(&f, "tasks/T-2/mermaid.html", "a", 9);
    put(&f, "tasks/T-2/brief-mermaid.md", "a", 1);
    let all = page(&f, &[("find", "mermiad")]);
    assert_eq!(named(&all), ["mermaid.html", "T-1", "brief-mermaid.md"]);
    assert_eq!(each(&all, "like"), ["mermaid"; 3]);
    assert_eq!(
        (&all["nameCount"], &all["results"]),
        (&json!(3), &json!([]))
    );
    for find in ["nermaid", "mre", "mxxmxxd", "\"mermiad\"", "mermiad 3"] {
        assert_eq!(found(&f, find), Vec::<String>::new(), "{find}");
    }
    put(&f, "tasks/T-2/notes.md", "We wrote mermiad once.", 0);
    let said = page(&f, &[("find", "mermiad")]);
    assert_eq!((named(&said), listed(&said)), (vec![], names(&["T-2"])));
    put(&f, "tasks/T-2/mermiad.txt", "a", 0);
    let called = page(&f, &[("find", "mermiad")]);
    assert_eq!(
        (named(&called), each(&called, "like")),
        (names(&["mermiad.txt"]), vec![Value::Null])
    );
}

#[test]
fn words_typed_together_find_the_files_folders_and_tasks_that_have_them_apart() {
    let f = fixture();
    let [_, _] = titled(&f, ["Draw the foo bar anew", "Another"]);
    put(&f, "tasks/a/foo-bar-notes.md", "a", 9);
    put(&f, "tasks/b/the-foo-bar/one.md", "a", 5);
    put(&f, "tasks/b/foobar-2.md", "a", 50);
    put(&f, "tasks/b/afoobar.md", "a", 60);
    // As the Notebook's search asks, and as Go to does.
    for of in [&[][..], &[("of", "names")]] {
        let all = page(&f, &[&[("find", "foobar")], of].concat());
        let mut last = named(&all).split_off(2);
        last.sort();
        assert_eq!(named(&all)[..2], ["foobar-2.md", "afoobar.md"]);
        assert_eq!(last, ["T-1", "foo-bar-notes.md", "the-foo-bar"]);
        assert_eq!(
            (&all["nameCount"], each(&all, "like")),
            (&json!(5), vec![Value::Null; 5])
        );
    }
    // What a task's own number starts isn't its title's to go on with.
    assert_eq!(found(&f, "1draw"), Vec::<String>::new());
}

#[test]
fn a_word_that_runs_on_from_a_folder_or_a_task_into_a_name_in_it_finds_that_after_all_others() {
    let f = fixture();
    let [_, _] = titled(&f, ["Draw the foo", "Another"]);
    put(&f, "tasks/T-1/bar-1.md", "a", 5);
    put(&f, "tasks/a/foo/bar-2.md", "a", 3);
    put(&f, "tasks/a/foo/bar-3/one.md", "a", 1);
    put(&f, "tasks/a/foo-bar-4.md", "a", 60);
    put(&f, "tasks/a/foobaz.md", "a", 0);
    let all = page(&f, &[("find", "foobar")]);
    assert_eq!(
        named(&all),
        ["foo-bar-4.md", "bar-3", "bar-2.md", "bar-1.md", "foobaz.md"]
    );
    let mut like = vec![Value::Null; 4];
    like.push(json!("foobaz"));
    assert_eq!(each(&all, "like"), like);
    // A task goes by its number too.
    for find in ["t1bar", "T-1bar", "drawthefoobar"] {
        assert_eq!(found(&f, find), ["bar-1.md"], "{find}");
    }
}

#[test]
fn names_like_what_was_typed_still_follow_those_that_have_it_only_across_words() {
    let f = fixture();
    put(&f, "tasks/a/foo-bar-notes.md", "a", 9);
    put(&f, "tasks/a/foobaz.md", "a", 0);
    // With a mistake too, after one in a word by itself.
    let mistaken = page(&f, &[("find", "fooabr")]);
    assert_eq!(named(&mistaken), ["foo-bar-notes.md"]);
    assert_eq!(each(&mistaken, "like"), ["foo bar"]);
    let all = page(&f, &[("find", "foobar")]);
    assert_eq!(named(&all), ["foo-bar-notes.md", "foobaz.md"]);
    assert_eq!(each(&all, "like"), [Value::Null, json!("foobaz")]);
    assert_eq!(all["nameCount"], json!(2));
    put(&f, "tasks/b/said.md", "A foobar.", 0);
    let said = page(&f, &[("find", "foobar")]);
    assert_eq!(
        (named(&said), listed(&said)),
        (names(&["foo-bar-notes.md"]), names(&["b"]))
    );
    put(&f, "tasks/b/foobar.txt", "a", 0);
    assert_eq!(found(&f, "foobar"), ["foobar.txt", "foo-bar-notes.md"]);
}

#[test]
fn a_name_only_like_the_words_in_another_project_isn_t_said_to_have_them() {
    let f = fixture();
    let [here, there] = titled(&f, ["Another", "Charts by mermaid"]);
    with_project(&f, "atlas", "/nowhere/atlas");
    with_project(&f, "quince", "/nowhere/quince");
    in_project(&f, &here, "atlas");
    in_project(&f, &there, "quince");
    let of = |find| page(&f, &[("find", find), ("project", "atlas")]);
    let like = of("mermiad");
    assert_eq!((named(&like), &like["elsewhere"]), (vec![], &json!([])));
    assert_eq!(
        of("mermaid")["elsewhere"],
        json!([{ "project": "quince", "count": 1 }])
    );
}

#[test]
fn what_one_row_stands_for_has_no_task_of_that_name_which_has_its_own() {
    let f = fixture();
    titled(&f, ["Pictures"]);
    for folder in ["a", "b", "c", "d"] {
        put(&f, &format!("tasks/{folder}/pictures/one.png"), "", 0);
    }
    let all = page(&f, &[("find", "pictures")]);
    let mut of = each(&all, "of");
    of.sort_by_key(ToString::to_string);
    assert_eq!(of, ["folder", "task"]);
    let opened = page(&f, &[("find", "pictures"), ("called", "pictures")]);
    assert_eq!(each(&opened, "of"), ["folder"; 4]);
}

#[test]
fn words_in_quotes_are_found_as_they_stand_and_a_lone_quote_is_a_letter() {
    let f = fixture();
    put(&f, "tasks/a/said.md", "I don't need\nstopgap things.", 0);
    put(
        &f,
        "tasks/b/other.md",
        "Stopgap: what we need. need stopgaps",
        0,
    );
    put(&f, "tasks/c/old-mailbox/a.md", "5\" wide", 0);
    let text = |find| listed(&page(&f, &[("find", find)]));
    assert_eq!(text("\"need stopgap\""), ["a"]);
    assert_eq!(text("“need stopgap”"), ["a"]);
    let mut both = text("need stopgap");
    both.sort();
    assert_eq!(both, ["a", "b"]);
    assert_eq!(found(&f, "\"old mailbox\""), ["old-mailbox"]);
    assert_eq!(found(&f, "\"old mail\""), Vec::<String>::new());
    assert_eq!(text("5\""), ["c"]);
    assert_eq!(text("\"wide"), Vec::<String>::new());
}

#[test]
fn more_than_three_files_or_folders_of_one_name_are_one_row_that_opens_all_of_them() {
    let f = fixture();
    for (n, folder) in ["a", "b", "c", "d"].iter().enumerate() {
        let hours = u64::try_from(n).unwrap();
        put(&f, &format!("tasks/{folder}/plan.md"), "a", hours);
        put(&f, &format!("tasks/{folder}/pictures/{n}.png"), "", hours);
    }
    for folder in ["a", "b", "c"] {
        put(&f, &format!("tasks/{folder}/plan-b.md"), "a", 9);
    }
    let all = page(&f, &[("find", "plan")]);
    assert_eq!(
        named(&all),
        ["plan.md", "plan-b.md", "plan-b.md", "plan-b.md"]
    );
    assert_eq!(each(&all, "alike"), [3, 0, 0, 0]);
    assert_eq!(
        (&all["nameCount"], &all["names"][0]["below"]),
        (&json!(7), &json!("a"))
    );
    let of = |find, called| page(&f, &[("find", find), ("called", called)]);
    let plans = of("plan", "Plan.md");
    assert_eq!(each(&plans, "below"), ["a", "b", "c", "d"]);
    assert_eq!((named(&plans).len(), listed(&plans).len()), (4, 0));
    let pictures = page(&f, &[("find", "pictures")]);
    assert_eq!(
        (named(&pictures), each(&pictures, "alike")),
        (names(&["pictures"]), vec![json!(3)])
    );
    assert_eq!(
        each(&of("pictures", "pictures"), "below"),
        ["a", "b", "c", "d"]
    );
    // It is a name, and no way to a file.
    for called in ["a/plan.md", "../plan.md", "..", "/", "plan"] {
        assert_eq!(named(&of("plan", called)), Vec::<String>::new(), "{called}");
    }
}

#[test]
fn a_task_s_own_folder_is_the_task_and_what_lies_in_it_is_a_name_of_its_own() {
    let f = fixture();
    let [task, _] = titled(&f, ["Links", "About t1"]);
    put(&f, "tasks/T-1/pictures/a.png", "", 0);
    for find in ["T-1", "t-1", "t1", "1", "tasks/T-1", &task] {
        let all = page(&f, &[("find", find)]);
        let first = &all["names"][0];
        assert_eq!(
            (&first["of"], &first["name"]),
            (&json!("task"), &json!("Links")),
            "{find}"
        );
        assert!(!each(&all, "of").contains(&json!("folder")), "{all}");
    }
    let all = page(&f, &[("find", "links pictures")]);
    assert_eq!(each(&all, "path"), ["tasks/T-1/pictures"]);
    assert_eq!(all["names"][0]["task"]["shortId"], json!("T-1"));
}

#[test]
fn the_kind_the_time_and_the_state_asked_for_go_for_names_too() {
    let f = fixture();
    let [_, done] = titled(&f, ["Reload one", "Reload two"]);
    assert_eq!(
        finish_as(&f, None, &done, &finishing("d", "done", None, false)).0,
        200
    );
    put(&f, "tasks/a/reload/reload.png", "", 50);
    put(&f, "tasks/a/reload/reload.html", "", 1);
    put(&f, "tasks/b/reload.js", "reload", 1);
    let of = |narrowed: &[(&str, &str)]| {
        let mut names = named(&page(&f, &[&[("find", "reload")], narrowed].concat()));
        names.sort();
        names
    };
    assert_eq!(
        of(&[]),
        [
            "T-1",
            "T-2",
            "reload",
            "reload.html",
            "reload.js",
            "reload.png"
        ]
    );
    assert_eq!(of(&[("kind", "web")]), ["reload.html"]);
    assert_eq!(of(&[("kind", "picture")]), ["reload.png"]);
    assert_eq!(of(&[("of", "tasks")]), ["T-1", "T-2"]);
    assert_eq!(of(&[("of", "tasks"), ("state", "done")]), ["T-2"]);
    let day = (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(24)).to_string();
    assert_eq!(of(&[("before", &day)]), ["reload", "reload.png"]);
    assert_eq!(
        of(&[("since", &day)]),
        ["T-1", "T-2", "reload", "reload.html", "reload.js"]
    );
}

#[test]
fn a_folder_of_501_files_and_one_nine_folders_down_are_searched_whole() {
    let f = fixture();
    titled(&f, ["Many"]);
    for n in 0..=500 {
        put(&f, &format!("tasks/T-1/many/{n:03}-page.txt"), "", 1);
    }
    let deep = format!("tasks/T-1/{}last-one.md", "d/".repeat(9));
    put(&f, &deep, "The very end.", 0);
    let all = page(&f, &[("find", "page")]);
    assert_eq!(
        (&all["nameCount"], &all["more"]),
        (&json!(501), &json!(false))
    );
    assert_eq!(found(&f, "500 page"), ["500-page.txt"]);
    assert_eq!(found(&f, "last one"), ["last-one.md"]);
    assert_eq!(listed(&page(&f, &[("find", "very end")])), ["T-1"]);
}

#[test]
fn a_page_of_names_goes_on_from_the_last_and_reads_no_text() {
    let f = fixture();
    for n in 0..SEARCH_PAGE + 5 {
        put(&f, &format!("tasks/notes/{n}-reload.md"), "reload", 1);
    }
    let first = page(&f, &[("find", "reload")]);
    let next = first["namesNext"].as_str().unwrap();
    let second = page(&f, &[("find", "reload"), ("after", next)]);
    assert_eq!(
        (named(&first).len(), named(&second).len()),
        (SEARCH_PAGE, 5)
    );
    assert_eq!(
        (
            &second["namesNext"],
            &second["nameCount"],
            &second["results"]
        ),
        (&Value::Null, &json!(SEARCH_PAGE + 5), &json!([]))
    );
    let mut both = [named(&first), named(&second)].concat();
    both.sort();
    both.dedup();
    assert_eq!(both.len(), SEARCH_PAGE + 5);
    assert_eq!(
        asked(&f, &[("find", "reload"), ("after", "{\"name\":1}")]).0,
        400
    );
}

#[test]
fn asked_for_names_alone_reads_no_text_and_has_those_of_tasks_or_of_files_by_themselves() {
    let f = fixture();
    titled(&f, ["Reload one"]);
    put(&f, "tasks/a/reload/reload.md", "To reload.", 1);
    let of = |of| page(&f, &[("find", "reload"), ("of", of)]);
    for (all, want) in [
        ("names", &["reload", "reload.md", "T-1"][..]),
        ("taskNames", &["T-1"]),
        ("fileNames", &["reload", "reload.md"]),
    ] {
        let all = of(all);
        let mut found = named(&all);
        found.sort_by_key(|name| name.to_lowercase());
        assert_eq!((found, listed(&all)), (names(want), vec![]));
        assert_eq!(all["nameCount"], json!(want.len()));
    }
    assert_eq!(listed(&page(&f, &[("find", "reload")])), ["a"]);
}

#[test]
fn asked_for_the_names_of_files_and_nothing_typed_has_the_newest_files_each_by_itself() {
    let f = fixture();
    titled(&f, ["One"]);
    for (n, folder) in ["a", "b", "c", "d"].iter().enumerate() {
        let hours = u64::try_from(n).unwrap();
        put(&f, &format!("tasks/{folder}/plan.md"), "a", hours);
    }
    let all = page(&f, &[("of", "fileNames")]);
    assert_eq!(each(&all, "path"), [""; 4]);
    let files: Vec<_> = each(&all, "file")
        .iter()
        .map(|it| it["address"].clone())
        .collect();
    assert_eq!(
        files,
        ["a", "b", "c", "d"].map(|it| format!("tasks/{it}/plan.md"))
    );
    for of in ["names", "taskNames"] {
        assert_eq!(page(&f, &[("of", of)])["names"], json!([]), "{of}");
    }
}

#[test]
fn asked_for_nothing_has_no_names() {
    let f = fixture();
    titled(&f, ["One"]);
    put(&f, "tasks/T-1/a.md", "a", 0);
    let all = page(&f, &[]);
    assert_eq!((&all["names"], &all["nameCount"]), (&json!([]), &json!(0)));
    assert_eq!(listed(&all), ["T-1"]);
}

#[test]
fn a_project_s_folder_goes_by_its_name_and_is_in_it_and_the_notebook_s_own_folders_are_no_names() {
    let f = fixture();
    with_project(&f, "Atlas maps", "/nowhere/atlas");
    let folder = page(&f, &[("find", "atlas")]);
    assert_eq!(folder["names"], json!([]));
    let shown = crate::notebook::folder_name("Atlas maps").unwrap();
    put(&f, &format!("projects/{shown}/tasks/notes/a.md"), "a", 0);
    let all = page(&f, &[("find", "atlas maps"), ("project", "Atlas maps")]);
    let first = &all["names"][0];
    assert_eq!(
        (
            &first["name"],
            &first["project"],
            &first["path"],
            &first["below"]
        ),
        (
            &json!("Atlas maps"),
            &json!("Atlas maps"),
            &json!(format!("projects/{shown}")),
            &json!("")
        )
    );
    assert_eq!(found(&f, "projects"), Vec::<String>::new());
    assert_eq!(
        each(&page(&f, &[("find", "tasks")]), "path"),
        [format!("projects/{shown}/tasks")]
    );
}

/// Where the first name found is, and what it is.
fn first(f: &Fixture, find: &str) -> (Value, Value, Value) {
    let first = page(f, &[("find", find)])["names"][0].clone();
    let file = first["file"]["path"].clone();
    (first["task"]["shortId"].clone(), first["of"].clone(), file)
}

#[test]
fn a_place_finds_what_is_there_first_however_much_of_the_way_is_written() {
    let f = fixture();
    let [task, _, _] = titled(&f, ["Links", "Quotes", "Bar"]);
    in_project(&f, &task, "repo");
    let own = "projects/repo/tasks/T-1/pictures/index.html";
    put(&f, own, "a", 9);
    put(&f, &format!("{own}5"), "a", 0);
    put(&f, "tasks/T-3/pictures/index.html", "a", 0);
    let root = notebook(&f).to_string_lossy().into_owned();
    let whole = format!("{root}/{own}");
    for find in [
        "T-1/pictures/index.html",
        "t-1/Pictures/index.html",
        "/T-1/pictures/index.html",
        "tasks/T-1/pictures/index.html",
        own,
        "~/.local/share/bazhen/notebook/projects/repo/tasks/T-1/pictures/index.html",
        "T-1 pictures/index.html",
        &whole,
    ] {
        assert_eq!(
            first(&f, find),
            (json!("T-1"), json!("file"), json!("pictures/index.html")),
            "{find}"
        );
    }
    // The folder is what is called so, and not each file in it.
    for find in ["T-1/pictures", "tasks/T-1/pictures/", "T-1/pic"] {
        let all = page(&f, &[("find", find)]);
        assert_eq!(
            each(&all, "path"),
            ["projects/repo/tasks/T-1/pictures"],
            "{find}"
        );
    }
    let both = page(&f, &[("find", "pictures/index.html")]);
    let tasks: Vec<_> = each(&both, "task")
        .iter()
        .map(|it| it["shortId"].clone())
        .collect();
    assert_eq!(tasks, ["T-3", "T-1", "T-1"]);
}

#[test]
fn what_is_in_a_folder_called_by_a_task_s_long_id_or_in_no_task_is_found_by_its_place() {
    let f = fixture();
    let [task] = titled(&f, ["Links"]);
    put(&f, &format!("tasks/{task}/deep/plan.md"), "a", 0);
    put(&f, "tasks/notes/log.md", "a", 0);
    put(&f, "projects/repo/tasks/notes/log.md", "a", 9);
    let long = format!("tasks/{task}/deep/plan.md");
    for find in ["T-1/deep/plan.md", "tasks/T-1/deep/plan.md", &long] {
        assert_eq!(first(&f, find).0, json!("T-1"), "{find}");
    }
    // On the disk, the one in the project alone is there.
    let disk = page(&f, &[("find", "/n/projects/repo/tasks/notes/log.md")]);
    assert_eq!(each(&disk, "project"), ["repo"]);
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
    let tasks = |find| -> Vec<Value> {
        let tasks = each(&page(&f, &[("find", find)]), "task");
        tasks.iter().map(|task| task["shortId"].clone()).collect()
    };
    assert_eq!(tasks("T1/pic/a.png"), ["T-1", "T-11", "T-10"]);
    assert_eq!(tasks("ta/T2/p/a"), ["T-2"]);
    assert_eq!(tasks("T2/a.png"), Vec::<Value>::new());
}
