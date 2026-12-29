//! `bazhen projects`: list the projects, make one, give one another folder, choose the letters its
//! tasks' ids start with, turn its worktrees on or off and forget one.

use bazhen::bazhen_protocol::views::ViewResponse;
use serde_json::{Value, json};

use crate::support::{KEY, Res, Scene, masked};

const P1: &str = "proj_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const P2: &str = "proj_0190c3b2a1d47a3b8c1d2e3f4a5b6c72";

/// The daemon answering `route` with `events` for the project as it keeps it, whatever was asked.
fn takes(s: &Scene, route: &str, events: &[u64]) -> Res<()> {
    s.daemon.answer::<Value>(
        route,
        json!({ "projectId": P1, "name": "My app", "folder": "/kept", "eventIds": events }),
    )?;
    Ok(())
}

fn showing(s: &Scene, rows: &Value, count: usize) -> Res<()> {
    s.daemon.answer::<ViewResponse>(
        "GET /v1/views/work.projects",
        json!({ "at": 5, "body": { "fields": { "projectCount": count }, "lists": { "projects": rows } } }),
    )?;
    Ok(())
}

#[test]
fn list_shows_each_project_with_its_id_and_folder_and_says_when_there_is_none() -> Res<()> {
    let s = Scene::new()?;
    let rows = json!([{ "id": P1, "name": "Bazhen", "folder": "/w/bazhen" }]);
    showing(&s, &rows, 1)?;
    let listed = s.bazhen(&["projects"])?;
    let listed_json: Value =
        serde_json::from_str(&s.bazhen(&["projects", "list", "--json"])?.stdout)?;
    showing(&s, &json!([]), 0)?;
    let none = s.bazhen(&["projects", "list"])?;
    assert_eq!(
        (listed.stdout, listed_json, none.stdout),
        (
            format!("Bazhen  {P1}  /w/bazhen\n"),
            json!({ "projects": [{ "name": "Bazhen", "folder": "/w/bazhen", "prefix": null }], "projectCount": 1 }),
            "no projects\n".to_owned()
        )
    );
    Ok(())
}

#[test]
fn list_leaves_out_no_project_which_the_view_has_for_its_place() -> Res<()> {
    let s = Scene::new()?;
    let row = json!({ "id": P1, "name": "Bazhen", "folder": "/w/bazhen" });
    let none = json!({ "id": "proj_01900000000070008000000000000000", "name": "", "folder": "" });
    showing(&s, &json!([none, row]), 1)?;
    let listed = s.bazhen(&["projects"])?.stdout;
    let as_json: Value = serde_json::from_str(&s.bazhen(&["projects", "--json"])?.stdout)?;
    showing(&s, &json!([none]), 0)?;
    assert_eq!(
        (listed, as_json, s.bazhen(&["projects"])?.stdout),
        (
            format!("Bazhen  {P1}  /w/bazhen\n"),
            json!({ "projects": [{ "name": "Bazhen", "folder": "/w/bazhen", "prefix": null }], "projectCount": 1 }),
            "no projects\n".to_owned()
        )
    );
    Ok(())
}

#[test]
fn list_says_how_many_projects_there_are_when_the_view_shows_only_the_first() -> Res<()> {
    let s = Scene::new()?;
    let rows = json!([{ "id": P1, "name": "Bazhen", "folder": "/w/bazhen" }]);
    showing(&s, &rows, 501)?;
    let listed = s.bazhen(&["projects"])?;
    let as_json: Value = serde_json::from_str(&s.bazhen(&["projects", "--json"])?.stdout)?;
    assert_eq!(
        (listed.stdout, &as_json["projectCount"]),
        (
            format!("Bazhen  {P1}  /w/bazhen\nthe first 1 of 501 projects\n"),
            &json!(501)
        )
    );
    Ok(())
}

#[test]
fn add_sends_the_name_and_the_folder_made_absolute_or_under_tilde_for_the_daemon() -> Res<()> {
    let s = Scene::new()?;
    takes(&s, "POST /v1/projects", &[5])?;
    let added = s.bazhen(&["projects", "add", " My app", "/w/x/../app"])?;
    s.bazhen(&["projects", "add", "Home", "~/app"])?;
    assert_eq!(
        (added.code, added.stdout),
        (0, format!("added My app as {P1}, starting in /kept\n"))
    );
    assert_eq!(
        [
            masked(&s.daemon.body("POST /v1/projects", 0)?),
            masked(&s.daemon.body("POST /v1/projects", 1)?)
        ],
        [
            json!({ "idempotencyKey": KEY, "name": " My app", "folder": "/w/app" }),
            json!({ "idempotencyKey": KEY, "name": "Home", "folder": "~/app" })
        ]
    );
    Ok(())
}

#[test]
fn folder_and_forget_name_the_project_in_the_path_and_say_what_changed() -> Res<()> {
    let s = Scene::new()?;
    let (folder, forget) = (
        "POST /v1/projects/my%20APP/folder",
        "POST /v1/projects/my%20APP/forget",
    );
    takes(&s, folder, &[6])?;
    takes(&s, forget, &[7])?;
    let moved = s.bazhen(&["projects", "folder", "my APP", "/w/b"])?;
    takes(&s, folder, &[])?;
    let same = s.bazhen(&["projects", "folder", "my APP", "/w/b"])?;
    let after_forget = s.bazhen(&["projects", "forget", "my APP"])?;
    assert_eq!(
        [moved.stdout, same.stdout, after_forget.stdout],
        [
            "My app now starts in /kept\n",
            "My app starts in /kept already\n",
            "forgot My app\n"
        ]
    );
    assert_eq!(
        [
            masked(&s.daemon.body(folder, 0)?),
            masked(&s.daemon.body(forget, 0)?)
        ],
        [
            json!({ "idempotencyKey": KEY, "folder": "/w/b" }),
            json!({ "idempotencyKey": KEY })
        ]
    );
    Ok(())
}

#[test]
fn prefix_sends_the_letters_and_says_those_the_daemon_kept_and_list_shows_them() -> Res<()> {
    let s = Scene::new()?;
    let route = "POST /v1/projects/my%20APP/prefix";
    s.daemon.answer::<Value>(
        route,
        json!({ "projectId": P1, "name": "My app", "folder": "/kept", "prefix": "LK", "eventIds": [8] }),
    )?;
    showing(
        &s,
        &json!([{ "id": P1, "name": "My app", "folder": "/kept", "prefix": "LK" }]),
        1,
    )?;
    let chosen = s.bazhen(&["projects", "prefix", "my APP", "lk"])?;
    let listed = s.bazhen(&["projects", "list"])?;
    assert_eq!(
        (chosen.stdout.as_str(), listed.stdout.contains("tasks LK-")),
        (
            "new tasks of My app are LK-<number>; those there are keep their ids\n",
            true
        )
    );
    assert_eq!(
        masked(&s.daemon.body(route, 0)?),
        json!({ "idempotencyKey": KEY, "prefix": "lk" })
    );
    Ok(())
}

#[test]
fn worktrees_turns_them_on_or_off_and_says_what_changed_and_list_shows_which() -> Res<()> {
    let s = Scene::new()?;
    let route = "POST /v1/projects/my%20APP/worktrees";
    let row =
        |id: &str, on: bool| json!({ "id": id, "name": "n", "folder": "/w", "worktrees": on });
    showing(&s, &json!([row(P1, true), row(P2, false)]), 2)?;
    takes(&s, route, &[9])?;
    let off = s.bazhen(&["projects", "worktrees", "my APP", "off"])?;
    let on = s.bazhen(&["projects", "worktrees", "my APP", "on"])?;
    takes(&s, route, &[])?;
    let same = s.bazhen(&["projects", "worktrees", "my APP", "off"])?;
    let listed = s.bazhen(&["projects"])?;
    assert_eq!(
        [off.stdout, on.stdout, same.stdout, listed.stdout],
        [
            "worktrees are now off for My app; those there are stay\n".to_owned(),
            "worktrees are now on for My app; those there are stay\n".to_owned(),
            "worktrees are off for My app already\n".to_owned(),
            format!("n  {P1}  /w  worktrees on\nn  {P2}  /w  worktrees off\n"),
        ]
    );
    assert_eq!(
        [
            masked(&s.daemon.body(route, 0)?),
            masked(&s.daemon.body(route, 1)?)
        ],
        [false, true].map(|on| json!({ "idempotencyKey": KEY, "worktrees": on }))
    );
    Ok(())
}

#[test]
fn add_says_a_project_is_to_have_no_worktrees_only_when_told() -> Res<()> {
    let s = Scene::new()?;
    takes(&s, "POST /v1/projects", &[5])?;
    let added = s.bazhen(&["projects", "add", "Home", "~/app", "--no-worktrees"])?;
    assert_eq!(added.code, 0, "{}", added.stderr);
    assert_eq!(
        masked(&s.daemon.body("POST /v1/projects", 0)?),
        json!({ "idempotencyKey": KEY, "name": "Home", "folder": "~/app", "worktrees": false })
    );
    Ok(())
}

#[test]
fn refuses_a_missing_folder_a_word_too_many_and_an_option_it_hasnt_sending_nothing() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["projects", "add", "a"], "missing the project's folder"),
        (&["projects", "folder"], "missing the project"),
        (&["projects", "prefix", "a"], "missing the letters"),
        (&["projects", "worktrees", "a"], "missing on or off"),
        (
            &["projects", "worktrees", "a", "yes"],
            "projects worktrees takes on or off, not yes",
        ),
        (
            &["projects", "folder", "a", "/w", "--no-worktrees"],
            "projects folder takes no --no-worktrees",
        ),
        (
            &["projects", "add", "a", "/w", "b"],
            "projects add takes no b",
        ),
        (
            &["projects", "forget", "a", "b"],
            "projects forget takes no b",
        ),
        (
            &["projects", "forget", "a", "--force"],
            "projects forget takes no --force",
        ),
    ];
    for (argv, why) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (2, Some(*why)),
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
