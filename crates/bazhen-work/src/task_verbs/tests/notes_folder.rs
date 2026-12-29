//! `/v1/agents/:id/notes-folder`: the folder an agent keeps its own notes in.

use std::os::unix::fs::symlink;
use std::path::Path;

use bazhen_protocol::edge::EdgeCheck;

use super::folders::{launched_as, notebook, write};
use super::routes::{router, send};
use super::*;
use crate::{NOTES_FOLDER_MAX_CHARS, SetAgentNotesFolderRequest};

const SCRIBE: &str = "---\ntitle: Scribe\nnotesFolder: notes/{{name}}\n---\nWrite it.\n";

/// Asks, as `by`, that `agent` have `folder`, over the key `key`.
fn set_as(
    f: &Fixture,
    by: Option<&AgentId>,
    agent: &str,
    key: &str,
    folder: Option<&str>,
) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "folder": folder });
    f.answer(crate::notes_folder::set(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(agent.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// Has the human set `folder` on `agent`.
fn set(f: &Fixture, agent: &str, folder: Option<&str>) -> Value {
    let key = format!("n-{agent}-{folder:?}");
    let (status, now) = set_as(f, None, agent, &key, folder);
    assert_eq!(status, 200, "{now}");
    now
}

fn shown(f: &Fixture, agent: &str) -> Value {
    let path = format!("/v1/agents/{agent}/notes-folder");
    let (status, now) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{now}");
    now
}

/// The addresses of the files Details list for `agent`.
fn files(f: &Fixture, agent: &str) -> Vec<String> {
    let path = format!("/v1/agents/{agent}/files");
    let (status, listed) = send(f, &router(f, true), "GET", &path, None);
    assert_eq!(status, 200, "{listed}");
    let files = listed["files"].as_array().unwrap().iter();
    let address = |file: &Value| file["address"].as_str().unwrap().to_owned();
    files.map(address).collect()
}

fn full(f: &Fixture, at: &str) -> String {
    notebook(f).join(at).display().to_string()
}

/// What an agent is told after what it is told of its own folder.
const APART: &str = "\n\nIf you are on a task, what belongs to it, plan.md and handoff.md among it, \
     stays in the task's folder; this one is for notes of your own.";

/// What `agent` is told besides as it is started again, by the hook the daemon asks.
fn also_told(f: &Fixture, agent: &str) -> Option<String> {
    let (folders, agent) = (f.core.folders(), agent.to_owned());
    let read = f
        .core
        .read(move |gated| crate::layer().also_told.unwrap()(gated, &folders, &agent));
    f.runtime.block_on(read).unwrap().unwrap()
}

#[test]
fn has_the_folder_set_on_it_in_place_of_none_and_lists_what_was_there_before() {
    let f = fixture();
    let agent = f.to.to_string();
    write(&f, "projects/repo/notes/tide-tables", "size.html");
    let before = (shown(&f, &agent), files(&f, &agent));
    let now = set(&f, &agent, Some("Repo/notes/tide-tables/"));
    let none = json!({ "folder": null, "path": null, "set": false, "presetFolder": null });
    assert_eq!(before, (none, Vec::new()));
    assert_eq!(
        now,
        json!({
            "folder": "repo/notes/tide-tables",
            "path": full(&f, "projects/repo/notes/tide-tables"),
            "set": true,
            "presetFolder": null,
        })
    );
    assert_eq!(
        (shown(&f, &agent), files(&f, &agent)),
        (
            now,
            vec!["projects/repo/notes/tide-tables/size.html".to_owned()]
        )
    );
}

#[test]
fn is_given_a_topic_of_another_project_where_it_is_in_none_and_no_folder_is_made() {
    let f = fixture();
    with_project(&f, "notes", "/nowhere/notes");
    let agent = f.launched_alone("alone").to_string();
    let now = set(&f, &agent, Some("notes/printer-setup"));
    let at = "projects/notes/printer-setup";
    assert_eq!(
        (&now["folder"], &now["path"]),
        (&json!("notes/printer-setup"), &json!(full(&f, at)))
    );
    assert!(!notebook(&f).join("projects/notes").exists());
}

#[test]
fn has_the_folder_its_preset_names_until_one_is_set_and_again_once_none_is() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    write(&f, "projects/repo/notes/ada", "plan.md");
    write(&f, "projects/repo/research", "size.md");
    let by_preset = json!({
        "folder": "repo/notes/ada",
        "path": full(&f, "projects/repo/notes/ada"),
        "set": false,
        "presetFolder": "repo/notes/ada",
    });
    let before = (shown(&f, &agent), files(&f, &agent));
    let set_on = set(&f, &agent, Some("repo/research"));
    let its = files(&f, &agent);
    let after = (set(&f, &agent, None), files(&f, &agent));
    let its_own = vec!["projects/repo/notes/ada/plan.md".to_owned()];
    assert_eq!(before, (by_preset.clone(), its_own.clone()));
    assert_eq!(
        (&set_on["folder"], &set_on["presetFolder"], its),
        (
            &json!("repo/research"),
            &json!("repo/notes/ada"),
            vec!["projects/repo/research/size.md".to_owned()]
        )
    );
    assert_eq!(after, (by_preset, its_own));
}

#[test]
fn names_a_project_whose_name_can_t_be_a_folder_s_by_that_name_or_its_folder_s() {
    let f = fixture();
    with_project(&f, "a/b c", "/nowhere/abc");
    let agent = f.to.to_string();
    let now = set(&f, &agent, Some("A/B c/deep/notes"));
    let path = now["path"].as_str().unwrap();
    let at = Path::new(path).strip_prefix(notebook(&f)).unwrap();
    let folder = at.iter().nth(1).unwrap().to_str().unwrap();
    assert_eq!(
        (&now["folder"], at.ends_with("deep/notes")),
        (&json!("a/b c/deep/notes"), true)
    );
    assert_ne!(folder, "a");
    let by_folder = set(&f, &agent, Some(&format!("{folder}/deep/notes")));
    assert_eq!(by_folder, now);
}

#[test]
fn refuses_what_can_t_be_an_agent_s_own_folder_and_says_why() {
    let f = fixture();
    let agent = f.to.to_string();
    let projects = notebook(&f).join("projects/repo");
    std::fs::create_dir_all(&projects).unwrap();
    symlink("/tmp", projects.join("out")).unwrap();
    std::fs::write(projects.join("playbook.md"), "x").unwrap();
    let link = "a part of that folder's path is a link or a file: name another";
    for (folder, why) in [
        (
            "nowhere/notes",
            "no project is called \"nowhere\": name one that bazhen projects lists, then a folder \
             in it, as notes/printer-setup",
        ),
        (
            "/etc",
            "no project is called \"\": name one that bazhen projects lists, then a folder in it, \
             as notes/printer-setup",
        ),
        (
            "repo",
            "name a folder in repo, as repo/notes: its own folder is every agent's of it",
        ),
        (
            "repo/tasks",
            "repo/tasks holds the tasks' own folders: name another",
        ),
        (
            "repo/Tasks/T-1",
            "repo/tasks holds the tasks' own folders: name another",
        ),
        (
            "repo/../notes",
            "\"repo/../notes\" can't be a folder of notes: no name in it may be empty or start \
             with a dot",
        ),
        (
            "repo/a//b",
            "\"repo/a//b\" can't be a folder of notes: no name in it may be empty or start with a \
             dot",
        ),
        (
            "repo/a/.hidden",
            "\"repo/a/.hidden\" can't be a folder of notes: no name in it may be empty or start \
             with a dot",
        ),
        (
            "repo/a/node_modules/b",
            "\"repo/a/node_modules/b\" is in a folder that tools fill, which no list shows: name \
             another",
        ),
        ("repo/out", link),
        ("repo/out/deep", link),
        ("repo/playbook.md", link),
    ] {
        let answer = set_as(&f, None, &agent, folder, Some(folder));
        assert_eq!(refused(&answer), (400, why.to_owned()), "{folder}");
    }
    assert_eq!(shown(&f, &agent)["set"], json!(false));
    assert_eq!(bodies(&f), Vec::<String>::new());
}

#[test]
fn takes_a_folder_of_plain_text_or_null_and_no_other_body() {
    let body = |folder: &str| SetAgentNotesFolderRequest {
        idempotency_key: "k".to_owned(),
        folder: Some(folder.to_owned()),
    };
    let most = "é".repeat(NOTES_FOLDER_MAX_CHARS);
    assert!(body(&most).checked().is_ok());
    for folder in [
        "",
        " a/b",
        "a/b ",
        "a/b\nc",
        "a/\u{202e}b",
        &format!("{most}a"),
    ] {
        assert!(body(folder).checked().is_err(), "{folder:?}");
    }
    let left_out = br#"{"idempotencyKey":"k"}"#;
    let null = br#"{"idempotencyKey":"k","folder":null}"#;
    let read = bazhen_protocol::edge::edge::<SetAgentNotesFolderRequest>;
    assert!(read(left_out).is_err());
    assert_eq!(read(null).unwrap().folder, None);
}

#[test]
fn says_there_is_no_such_agent_where_one_s_folder_is_asked_for_or_set() {
    let f = fixture();
    let no = "agent_01900000000070008000000000000009";
    let why = (404, format!("no agent {no}"));
    let path = format!("/v1/agents/{no}/notes-folder");
    let asked = send(&f, &router(&f, true), "GET", &path, None);
    let set = set_as(&f, None, no, "k", Some("repo/notes"));
    assert_eq!([refused(&asked), refused(&set)], [why.clone(), why]);
}

#[test]
fn tells_an_agent_each_change_another_makes_to_its_folder_and_who_made_it() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    let other = f.launched_alone("other");
    let name = agent_named(&f, &other);
    set(&f, &agent, Some("repo/research"));
    // What it has already is no change.
    assert_eq!(
        set_as(&f, None, &agent, "again", Some("repo/research")).0,
        200
    );
    assert_eq!(
        set_as(&f, Some(&other), &agent, "k", Some("repo/size")).0,
        200
    );
    assert_eq!(set_as(&f, Some(&other), &agent, "l", None).0, 200);
    let [research, size, own] =
        ["research", "size", "notes/ada"].map(|below| full(&f, &format!("projects/repo/{below}")));
    let start = "Your own folder, where you keep your own notes, is";
    let end = "No file was moved, and the folder may have to be made.";
    assert_eq!(
        bodies(&f),
        [
            format!("{start} now \"{research}\", as the human set it. {end}{APART}"),
            format!("{start} now \"{size}\", as {name} ({other}) set it. {end}{APART}"),
            format!(
                "{start} \"{own}\" again, the one your preset names, as {name} ({other}) set it. \
                 No file was moved.{APART}"
            ),
        ]
    );
}

#[test]
fn tells_an_agent_with_no_preset_s_folder_that_it_has_none_any_more() {
    let f = fixture();
    let agent = f.to.to_string();
    set(&f, &agent, Some("repo/research"));
    set(&f, &agent, None);
    assert_eq!(
        bodies(&f).last().unwrap(),
        "You have no folder of your own for notes any more, as the human set it. No file was moved."
    );
}

#[test]
fn tells_an_agent_nothing_of_a_folder_it_set_itself() {
    let f = fixture();
    let (status, now) = set_as(&f, Some(&f.to), f.to.as_str(), "k", Some("repo/research"));
    assert_eq!((status, &now["set"]), (200, &json!(true)), "{now}");
    assert_eq!(bodies(&f), Vec::<String>::new());
}

#[test]
fn sets_a_folder_once_for_its_key_and_refuses_the_key_for_another() {
    let f = fixture();
    let agent = f.to.to_string();
    let first = set_as(&f, None, &agent, "k", Some("repo/research"));
    set(&f, &agent, Some("repo/size"));
    let again = set_as(&f, None, &agent, "k", Some("repo/research"));
    let other = set_as(&f, None, &agent, "k", Some("repo/other"));
    assert_eq!((first.0, &again), (200, &first));
    assert_eq!(shown(&f, &agent)["folder"], json!("repo/size"));
    assert_eq!(
        refused(&other),
        (
            409,
            "idempotency key k was first used for a different request".to_owned()
        )
    );
}

#[test]
fn keeps_the_folder_of_an_agent_that_closed_and_tells_it_nothing() {
    let f = fixture();
    let agent = f.to.to_string();
    set(&f, &agent, Some("repo/research"));
    f.set_state(&f.to, "closed");
    write(&f, "projects/repo/research", "size.md");
    write(&f, "projects/repo/size", "all.md");
    let before = (files(&f, &agent), bodies(&f).len());
    set(&f, &agent, Some("repo/size"));
    assert_eq!(
        before,
        (vec!["projects/repo/research/size.md".to_owned()], 1)
    );
    assert_eq!(
        (files(&f, &agent), bodies(&f).len()),
        (vec!["projects/repo/size/all.md".to_owned()], 1)
    );
}

#[test]
fn says_the_folder_set_on_an_agent_to_it_as_it_is_started_again_and_nothing_with_none_set() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    let before = also_told(&f, &agent);
    set(&f, &agent, Some("repo/research"));
    let with = also_told(&f, &agent);
    set(&f, &agent, None);
    let line = format!(
        "Your own folder, in place of any other named above: \"{}\"{APART}",
        full(&f, "projects/repo/research")
    );
    assert_eq!(
        (before, with, also_told(&f, &agent)),
        (None, Some(line), None)
    );
}

#[test]
fn shows_a_folder_set_on_an_agent_apart_from_what_is_beside_it_in_the_notebook() {
    let f = fixture();
    for (folder, file) in [
        ("projects/repo/notes/size", "a.md"),
        ("projects/repo/notes/size/deep", "b.md"),
        ("projects/repo/notes/other", "c.md"),
        ("projects/repo/notes", "d.md"),
    ] {
        write(&f, folder, file);
    }
    let size = notebook(&f).join("projects/repo/notes/size/a.md");
    std::fs::write(size, "How it is measured.").unwrap();
    let folders = || {
        let (status, all) = send(&f, &router(&f, true), "GET", "/v1/notebook", None);
        assert_eq!(status, 200, "{all}");
        let folders = all["folders"].as_array().unwrap().iter();
        let mut paths: Vec<_> = folders
            .map(|folder| folder["path"].as_str().unwrap().to_owned())
            .collect();
        paths.sort();
        paths
    };
    let beside = || {
        let path = "/v1/notebook/projects/repo/notes/size/deep/b.md";
        let (status, file) = send(&f, &router(&f, true), "GET", path, None);
        assert_eq!(status, 200, "{file}");
        file["folder"]["path"].as_str().unwrap().to_owned()
    };
    let searched = || {
        let (status, page) = send(
            &f,
            &router(&f, true),
            "GET",
            "/v1/search?find=measured",
            None,
        );
        assert_eq!(status, 200, "{page}");
        let results = page["results"].as_array().unwrap().iter();
        let below = |it: &Value| it["below"].as_str().unwrap().to_owned();
        results.map(below).collect::<Vec<_>>()
    };
    let (before, found) = ((folders(), beside()), searched());
    set(&f, f.to.as_str(), Some("repo/notes/size"));
    assert_eq!(
        (found, searched()),
        (vec!["notes".to_owned()], vec!["notes/size".to_owned()])
    );
    let notes = "projects/repo/notes";
    assert_eq!(before, (vec![notes.to_owned()], notes.to_owned()));
    assert_eq!(
        (folders(), beside()),
        (
            ["", "/other", "/size"]
                .map(|below| format!("{notes}{below}"))
                .to_vec(),
            format!("{notes}/size")
        )
    );
}

/// Puts a link in the place of the folder `at` of the notebook.
fn linked(f: &Fixture, at: &str) {
    let at = notebook(f).join(at);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink("/tmp", at).unwrap();
}

const UNUSABLE: &str =
    "can't be used now: a part of its path is a link or a file, or can't be read.";

#[test]
fn tells_an_agent_given_its_preset_s_folder_again_that_it_can_t_be_used_where_it_is_a_link() {
    let f = fixture();
    f.preset_file("scribe", SCRIBE);
    let agent = launched_as(&f, "ada", "scribe", Some("repo"));
    linked(&f, "projects/repo/notes/ada");
    set(&f, &agent, Some("repo/research"));
    let now = set(&f, &agent, None);
    assert_eq!(
        (&now["folder"], &now["path"]),
        (&json!("repo/notes/ada"), &Value::Null)
    );
    assert_eq!(
        *bodies(&f).last().unwrap(),
        format!(
            "Your own folder, where you keep your own notes, is \"repo/notes/ada\" again, the one \
             your preset names, as the human set it. No file was moved. That folder {UNUSABLE}"
        )
    );
}

#[test]
fn says_the_folder_set_on_an_agent_can_t_be_used_as_it_is_started_again_where_it_became_a_link() {
    let f = fixture();
    let agent = f.to.to_string();
    set(&f, &agent, Some("repo/research"));
    linked(&f, "projects/repo/research");
    assert_eq!(
        also_told(&f, &agent).unwrap(),
        format!(
            "Your own folder, in place of any other named above, \"repo/research\", {UNUSABLE}"
        )
    );
}

#[test]
fn refuses_a_folder_for_an_agent_on_another_computer_and_says_why() {
    let f = fixture();
    let agent = f.to.to_string();
    let there = agent.clone();
    let changed = sql(&f, move |db| {
        let sql = r#"UPDATE agent_sessions SET remote = '{"folder":"/w"}' WHERE id = ?"#;
        db.execute(sql, [there])
    });
    let answer = set_as(&f, None, &agent, "k", Some("repo/research"));
    let why = "this agent works on another computer, where nothing of this notebook is: a folder can \
               be set only on an agent of this computer";
    assert_eq!((changed, refused(&answer)), (1, (400, why.to_owned())));
    assert_eq!(shown(&f, &agent)["set"], json!(false));
}
