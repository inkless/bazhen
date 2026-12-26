//! The human's projects as the socket serves them: made, moved, forgotten and shown.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::routes::{router, send};
use super::*;
use crate::projects::{PROJECT_FOLDER_MAX_BYTES, ProjectId};

mod set;

fn post(f: &Fixture, path: &str, body: &Value) -> (u16, Value) {
    send(f, &router(f, true), "POST", path, Some(body))
}

/// A folder named `name` in the daemon user's home, as its path.
fn folder(f: &Fixture, name: &str) -> String {
    let (_, view) = post(
        f,
        "/v1/projects",
        &json!({ "idempotencyKey": format!("home-{name}"), "name": "home of", "folder": "~" }),
    );
    let id = view["projectId"].as_str().unwrap().to_owned();
    let home = shown(f)[0]["folder"].as_str().unwrap().to_owned();
    let forgotten = post(
        f,
        &format!("/v1/projects/{id}/forget"),
        &json!({ "idempotencyKey": format!("gone-{name}") }),
    );
    assert_eq!(forgotten.0, 200, "{}", forgotten.1);
    let path = format!("{home}/{name}");
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn make(f: &Fixture, key: &str, name: &str, folder: &str) -> (u16, Value) {
    post(
        f,
        "/v1/projects",
        &json!({ "idempotencyKey": key, "name": name, "folder": folder }),
    )
}

/// The rows of `work.projects`, as `GET /v1/views/work.projects` answers them.
fn shown(f: &Fixture) -> Vec<Value> {
    let view = view(f, "work.projects");
    view["lists"]["projects"].as_array().unwrap().clone()
}

fn view(f: &Fixture, name: &str) -> Value {
    let (status, view) = send(
        f,
        &router(f, true),
        "GET",
        &format!("/v1/views/{name}"),
        None,
    );
    assert_eq!(status, 200, "{view}");
    view["body"].clone()
}

/// Each project shown, by its name and folder.
fn named(f: &Fixture) -> Vec<(String, String)> {
    let text = |row: &Value, field: &str| row[field].as_str().unwrap().to_owned();
    shown(f)
        .iter()
        .map(|row| (text(row, "name"), text(row, "folder")))
        .collect()
}

fn pair(name: &str, folder: &str) -> (String, String) {
    (name.to_owned(), folder.to_owned())
}

#[test]
fn makes_a_project_with_its_name_trimmed_and_its_folder_found_as_a_launch_finds_one() {
    let f = with_no_project();
    let repo = folder(&f, "repo");
    let (status, made) = make(&f, "a", "  Bazhen ", "~/repo/");
    let rows = shown(&f);
    let id = made["projectId"].as_str().unwrap_or_default();
    assert_eq!(
        (
            status,
            ProjectId::parse(id).is_some(),
            made["eventIds"].as_array().map(Vec::len),
            rows.len(),
            &rows[0]["id"],
            &rows[0]["name"],
            &rows[0]["folder"],
        ),
        (
            200,
            true,
            Some(1),
            1,
            &json!(id),
            &json!("Bazhen"),
            &json!(repo)
        ),
        "{made}"
    );
}

#[test]
fn refuses_a_name_another_project_has_in_any_case() {
    let f = with_no_project();
    let repo = folder(&f, "repo");
    assert_eq!(make(&f, "a", "Žluť", &repo).0, 200);
    let taken = make(&f, "b", "žLUŤ", &repo);
    assert_eq!(
        (taken.0, &taken.1["message"], named(&f)),
        (
            409,
            &json!("there is a project named Žluť already"),
            vec![pair("Žluť", &repo)]
        )
    );
}

#[test]
fn refuses_a_name_a_row_cant_show_whole_or_that_reads_as_an_id() {
    let f = with_no_project();
    let id = "proj_01a29b14fb667dcc9ca4bfa06814e42d";
    let answers: Vec<u16> = ["", "  ", "a\nb", "a\u{202e}b", &"é".repeat(61), id]
        .iter()
        .enumerate()
        .map(|(n, name)| make(&f, &format!("k-{n}"), name, "~/repo").0)
        .collect();
    let longest = make(&f, "k", &"é".repeat(60), "~/repo");
    assert_eq!((answers, longest.0), (vec![400; 6], 200), "{}", longest.1);
}

#[test]
fn refuses_a_name_that_is_another_projects_id_in_capitals() {
    let f = with_no_project();
    let made = make(&f, "a", "p", "~/repo");
    let id = made.1["projectId"].as_str().unwrap().to_uppercase();
    let shadow = make(&f, "b", &id, "~/repo");
    assert_eq!((made.0, shadow.0), (200, 400), "{}", shadow.1);
}

#[test]
fn refuses_a_folder_a_launch_would_and_one_too_long_for_a_row() {
    let f = with_no_project();
    let repo = folder(&f, "repo");
    std::fs::write(format!("{repo}/file"), "").unwrap();
    let mut long = repo.clone();
    while long.len() <= PROJECT_FOLDER_MAX_BYTES {
        // macOS takes no path over 1,023 bytes, so this one is only just too long.
        let room = PROJECT_FOLDER_MAX_BYTES - long.len();
        long = format!("{long}/{}", "d".repeat(room.clamp(1, 200)));
    }
    std::fs::create_dir_all(&long).unwrap();
    let file = format!("{repo}/file");
    let refused: Vec<(u16, Value)> = ["repo", "", "/no/such/folder", &file, &long]
        .iter()
        .enumerate()
        .map(|(n, at)| make(&f, &format!("k-{n}"), "p", at))
        .collect();
    let statuses: Vec<u16> = refused.iter().map(|(status, _)| *status).collect();
    assert_eq!(statuses, vec![400; 5], "{refused:?}");
    assert_eq!(
        (&refused[0].1["message"], &refused[4].1["message"]),
        (
            &json!("folder: \"repo\" is not a full path: start it with / or ~/"),
            &json!(format!(
                "folder: a project's is at most 1000 bytes; this one is {}",
                long.len()
            ))
        )
    );
    assert_eq!(named(&f), vec![]);
}

#[test]
fn answers_a_repeated_key_as_first_though_its_folder_has_gone_and_refuses_it_for_another() {
    let f = with_no_project();
    let gone = folder(&f, "gone");
    let first = make(&f, "a", "p", &gone);
    std::fs::remove_dir(&gone).unwrap();
    let again = make(&f, "a", "p", &gone);
    let other = make(&f, "a", "q", "~/repo");
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(again, first);
    assert_eq!(
        (other.0, &other.1["message"], named(&f)),
        (
            409,
            &json!("idempotency key a was first used for a different request"),
            vec![pair("p", &gone)]
        )
    );
}

#[test]
fn gives_a_project_another_folder_by_its_id_or_name_recording_only_a_change() {
    let f = with_no_project();
    let (one, two) = (folder(&f, "one"), folder(&f, "two"));
    let made = make(&f, "a", "A b/c", &one);
    let id = made.1["projectId"].as_str().unwrap();
    let to = |key: &str, project: &str, folder: &str| {
        let (status, answer) = post(
            &f,
            &format!("/v1/projects/{project}/folder"),
            &json!({ "idempotencyKey": key, "folder": folder }),
        );
        let events = answer["eventIds"].as_array().map(Vec::len);
        let kept = answer["projectId"] == id && answer["name"] == "A b/c";
        (status, kept, events)
    };
    let by_name = to("b", "a%20B%2Fc", &two);
    let moved = named(&f);
    let same = to("c", id, &two);
    let by_id = to("d", id, &one);
    assert_eq!(
        (by_name, moved, same, by_id, named(&f)),
        (
            (200, true, Some(1)),
            vec![pair("A b/c", &two)],
            (200, true, Some(0)),
            (200, true, Some(1)),
            vec![pair("A b/c", &one)],
        )
    );
}

#[test]
fn answers_404_for_a_project_there_isnt() {
    let f = with_no_project();
    let folder = post(
        &f,
        "/v1/projects/p/folder",
        &json!({ "idempotencyKey": "a", "folder": "~/repo" }),
    );
    let forget = post(
        &f,
        "/v1/projects/p/forget",
        &json!({ "idempotencyKey": "b" }),
    );
    let none = json!({ "error": "not_found", "message": "no project p" });
    assert_eq!((folder, forget), ((404, none.clone()), (404, none)));
}

#[test]
fn forgets_a_project_leaving_its_agents_as_they_were_and_its_name_free() {
    let f = with_no_project();
    labelled(&f);
    let repo = folder(&f, "repo");
    let before = view(&f, "agents");
    let label = before["lists"]["groups"][0]["project"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(make(&f, "a", &label, &repo).0, 200);
    let forgotten = post(
        &f,
        &format!("/v1/projects/{label}/forget"),
        &json!({ "idempotencyKey": "b" }),
    );
    assert_eq!(
        (forgotten.0, named(&f), view(&f, "agents")),
        (200, vec![], before),
        "{}",
        forgotten.1
    );
    assert_eq!(make(&f, "c", &label, &repo).0, 200);
}

/// The names of the projects shown, in their order.
fn order(f: &Fixture) -> Vec<String> {
    named(f).into_iter().map(|(name, _)| name).collect()
}

/// Makes a project of each of `names`, in their order.
fn make_all(f: &Fixture, names: &[&str]) {
    for name in names {
        let made = make(f, &format!("make-{name}"), name, "~/repo");
        assert_eq!(made.0, 200, "{}", made.1);
    }
}

/// The id of the project named `name`.
fn id_of(f: &Fixture, name: &str) -> String {
    let rows = shown(f);
    let row = rows.iter().find(|row| row["name"] == name).unwrap();
    row["id"].as_str().unwrap().to_owned()
}

/// Moves `project` before the one named `before`, or to the end, under `key`.
fn move_to(f: &Fixture, key: &str, project: &str, before: Option<&str>) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key });
    if let Some(before) = before {
        body["before"] = json!(id_of(f, before));
    }
    post(f, &format!("/v1/projects/{project}/move"), &body)
}

#[test]
fn puts_a_new_project_after_the_others_whatever_its_name_even_once_one_is_forgotten() {
    let f = with_no_project();
    make_all(&f, &["zeta", "mid", "alpha"]);
    let made = order(&f);
    let forget = post(
        &f,
        "/v1/projects/mid/forget",
        &json!({ "idempotencyKey": "x" }),
    );
    make_all(&f, &["able"]);
    assert_eq!(
        (made, forget.0, order(&f)),
        (
            vec!["zeta".to_owned(), "mid".to_owned(), "alpha".to_owned()],
            200,
            vec!["zeta".to_owned(), "alpha".to_owned(), "able".to_owned()],
        )
    );
}

#[test]
fn moves_a_project_before_another_or_to_the_end_by_name_or_id_and_answers_it() {
    let f = with_no_project();
    make_all(&f, &["a", "b", "c", "d"]);
    let id = shown(&f)[3]["id"].as_str().unwrap().to_owned();
    let up = move_to(&f, "1", &id, Some("b"));
    let after_up = order(&f).concat();
    let down = move_to(&f, "2", "A", Some("c"));
    let after_down = order(&f).concat();
    let last = move_to(&f, "3", "d", None);
    assert_eq!(
        (up.0, after_up.as_str(), down.0, after_down.as_str()),
        (200, "adbc", 200, "dbac")
    );
    assert_eq!((last.0, order(&f).concat().as_str()), (200, "bacd"));
    assert_eq!(
        (&up.1["projectId"], &up.1["name"], &up.1["folder"]),
        (&json!(id), &json!("d"), &shown(&f)[3]["folder"])
    );
}

#[test]
fn records_a_move_with_what_it_went_before_and_none_where_it_stays() {
    let f = with_no_project();
    make_all(&f, &["a", "b", "c"]);
    let ids: Vec<Value> = shown(&f).iter().map(|row| row["id"].clone()).collect();
    let events = |answer: &(u16, Value)| answer.1["eventIds"].as_array().map(Vec::len);
    let stays = [
        move_to(&f, "1", "a", Some("b")),
        move_to(&f, "2", "c", None),
        move_to(&f, "3", "b", Some("b")),
    ];
    let moved = move_to(&f, "4", "c", Some("a"));
    let again = move_to(&f, "4", "c", Some("a"));
    let last = move_to(&f, "5", "a", None);
    let recorded = sql(&f, |db| {
        db.prepare(
            "SELECT entity_id, payload FROM events WHERE type = 'project.moved' ORDER BY id",
        )?
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
    });
    let recorded: Vec<(Value, Value)> = recorded
        .into_iter()
        .map(|(id, payload)| (json!(id), serde_json::from_str(&payload).unwrap()))
        .collect();
    assert_eq!(stays.each_ref().map(events), [Some(0); 3]);
    assert_eq!((events(&moved), &again), (Some(1), &moved));
    assert_eq!(
        (events(&last), order(&f).concat().as_str()),
        (Some(1), "cba")
    );
    assert_eq!(
        recorded,
        [
            (ids[2].clone(), json!({ "before": ids[0] })),
            (ids[0].clone(), json!({ "before": null })),
        ]
    );
}

#[test]
fn moves_nothing_for_a_project_there_isnt_on_either_side_or_a_before_that_is_no_id() {
    let f = with_no_project();
    make_all(&f, &["a", "b"]);
    let none = |name: &str| {
        let message = format!("no project {name}");
        (404, json!({ "error": "not_found", "message": message }))
    };
    let gone = "proj_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    let before_gone = json!({ "idempotencyKey": "2", "before": gone });
    let before_name = json!({ "idempotencyKey": "3", "before": "a" });
    assert_eq!(move_to(&f, "1", "x", Some("a")), none("x"));
    assert_eq!(post(&f, "/v1/projects/b/move", &before_gone), none(gone));
    assert_eq!(post(&f, "/v1/projects/b/move", &before_name).0, 400);
    assert_eq!(order(&f).concat(), "ab");
}

/// Turns the worktrees of `project` on or off, under `key`.
fn turn(f: &Fixture, key: &str, project: &str, on: bool) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "worktrees": on });
    post(f, &format!("/v1/projects/{project}/worktrees"), &body)
}

/// The project and the payload of each `project.worktrees_set`, the oldest first.
fn turned(f: &Fixture) -> Vec<(String, Value)> {
    let recorded = sql(f, |db| {
        db.prepare(
            "SELECT entity_id, payload FROM events WHERE type = 'project.worktrees_set' ORDER BY id",
        )?
        .query_map((), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
    });
    recorded
        .into_iter()
        .map(|(id, payload)| (id, serde_json::from_str(&payload).unwrap()))
        .collect()
}

#[test]
fn a_new_project_has_worktrees_unless_it_is_made_without() {
    let f = with_no_project();
    let made = |key: &str, name: &str, worktrees: Option<bool>| {
        let mut body = json!({ "idempotencyKey": key, "name": name, "folder": "~/repo" });
        if let Some(worktrees) = worktrees {
            body["worktrees"] = json!(worktrees);
        }
        let (status, answer) = post(&f, "/v1/projects", &body);
        (status, answer["worktrees"].clone())
    };
    let answers = [
        made("1", "plain", None),
        made("2", "with", Some(true)),
        made("3", "without", Some(false)),
        made("3", "without", Some(false)),
    ];
    let rows: Vec<Value> = shown(&f)
        .iter()
        .map(|row| row["worktrees"].clone())
        .collect();
    assert_eq!(
        answers,
        [true, true, false, false].map(|on| (200, json!(on)))
    );
    assert_eq!(rows, [json!(true), json!(true), json!(false)]);
    assert_eq!(
        turned(&f),
        [(id_of(&f, "without"), json!({ "worktrees": false }))]
    );
}

#[test]
fn turns_a_projects_worktrees_off_and_on_by_its_id_or_name_recording_only_a_change() {
    let f = with_no_project();
    make_all(&f, &["a", "b"]);
    let id = id_of(&f, "a");
    let events = |answer: (u16, Value)| {
        let worktrees = answer.1["worktrees"].clone();
        (worktrees, answer.1["eventIds"].as_array().map(Vec::len))
    };
    let on = events(turn(&f, "1", "A", true));
    let off = events(turn(&f, "2", "A", false));
    let rows = shown(&f);
    let again = events(turn(&f, "3", &id, false));
    let moved = post(
        &f,
        "/v1/projects/a/folder",
        &json!({ "idempotencyKey": "4", "folder": "/" }),
    );
    let back = events(turn(&f, "5", &id, true));
    assert_eq!(
        [on, off, again, back],
        [
            (json!(true), Some(0)),
            (json!(false), Some(1)),
            (json!(false), Some(0)),
            (json!(true), Some(1)),
        ]
    );
    assert_eq!(
        [&rows[0]["worktrees"], &rows[1]["worktrees"]],
        [&json!(false), &json!(true)]
    );
    assert_eq!(moved.1["worktrees"], json!(false), "{}", moved.1);
    assert_eq!(
        turned(&f),
        [
            (id.clone(), json!({ "worktrees": false })),
            (id, json!({ "worktrees": true })),
        ]
    );
}

#[test]
fn turns_nothing_for_a_project_there_isnt_or_a_body_that_doesnt_say_on_or_off() {
    let f = with_no_project();
    make_all(&f, &["a"]);
    let gone = turn(&f, "1", "x", false);
    let bodies = [
        json!({}),
        json!({ "worktrees": null }),
        json!({ "worktrees": "off" }),
    ];
    let refused = bodies.map(|mut body| {
        body["idempotencyKey"] = json!("2");
        post(&f, "/v1/projects/a/worktrees", &body).0
    });
    assert_eq!(
        gone,
        (
            404,
            json!({ "error": "not_found", "message": "no project x" })
        )
    );
    assert_eq!(refused, [400; 3]);
    assert_eq!(shown(&f)[0]["worktrees"], json!(true));
}

#[test]
fn answers_a_project_made_before_worktrees_were_as_one_that_has_them() {
    let f = with_no_project();
    let first = make(&f, "a", "p", "~/repo");
    let touched = sql(&f, |db| {
        db.execute(
            "UPDATE idempotency_keys SET response = json_remove(response, '$.response.worktrees')
             WHERE json_extract(response, '$.response.worktrees') IS NOT NULL",
            (),
        )
    });
    assert_eq!((touched, make(&f, "a", "p", "~/repo")), (1, first));
}

#[test]
fn shows_as_many_projects_as_fit_a_layer_views_budget_each_whole_and_counts_all() {
    let f = with_no_project();
    sql(&f, |db| {
        for n in 0..300 {
            db.execute(
                "INSERT INTO projects (id, name, name_key, folder, created_at)
                 VALUES (?, ?, ?, ?, '2026-12-22T12:00:00.000Z')",
                (
                    format!("proj_{n:012x}7000a{n:015x}"),
                    format!("{n:03}"),
                    format!("{n:03}"),
                    "d".repeat(PROJECT_FOLDER_MAX_BYTES),
                ),
            )?;
        }
        Ok(())
    });
    let body = view(&f, "work.projects");
    let rows = body["lists"]["projects"].as_array().unwrap();
    let bytes = body.to_string().len();
    let whole = |row: &Value| row["folder"].as_str().unwrap().len() == PROJECT_FOLDER_MAX_BYTES;
    assert_eq!(body["fields"]["projectCount"], json!(300));
    assert!(rows.iter().all(whole));
    assert!(
        bytes <= VIEW_BUDGET_BYTES && bytes + 1500 > VIEW_BUDGET_BYTES,
        "{} rows, {bytes} bytes",
        rows.len()
    );
}

#[test]
fn says_which_folder_is_home() {
    let f = with_no_project();
    let home = std::env::home_dir().unwrap();
    assert_eq!(
        view(&f, "work.projects")["fields"]["home"],
        json!(home.to_str().unwrap())
    );
}

#[test]
fn refuses_a_project_with_no_terminals_to_find_its_folder_through() {
    let f = with_no_project();
    let (status, answer) = send(
        &f,
        &router(&f, false),
        "POST",
        "/v1/projects",
        Some(&json!({ "idempotencyKey": "a", "name": "p", "folder": "~/repo" })),
    );
    assert_eq!((status, &answer["error"]), (503, &json!("unavailable")));
}

/// Each row of the projects and No project, No project's as a dash.
fn places(f: &Fixture) -> String {
    let dash = |name: String| {
        if name.is_empty() {
            "-".to_owned()
        } else {
            name
        }
    };
    order(f).into_iter().map(dash).collect()
}

#[test]
fn keeps_no_project_last_until_the_human_moves_it_and_where_they_put_it_after() {
    let f = with_no_project();
    make_all(&f, &["a"]);
    f.started();
    make_all(&f, &["b"]);
    f.started();
    let last = places(&f);
    let none = id_of(&f, "");
    let moved = move_to(&f, "1", &none, Some("b"));
    make_all(&f, &["c"]);
    f.started();
    let after = places(&f);
    let past = move_to(&f, "2", "a", None);
    assert_eq!((moved.0, past.0), (200, 200), "{} {}", moved.1, past.1);
    assert_eq!([last, after, places(&f)], ["ab-", "a-bc", "-bca"]);
    let to_the_end = move_to(&f, "3", &none, None);
    make_all(&f, &["d"]);
    assert_eq!((to_the_end.0, places(&f).as_str()), (200, "bcad-"));
}

#[test]
fn counts_no_project_as_no_project_and_changes_nothing_of_it_but_its_place() {
    let f = with_no_project();
    f.started();
    make_all(&f, &["a"]);
    let none = id_of(&f, "");
    let shown_before = shown(&f);
    let changes = [
        (
            "folder",
            json!({ "idempotencyKey": "1", "folder": "~/repo" }),
        ),
        ("prefix", json!({ "idempotencyKey": "2", "prefix": "NP" })),
        ("forget", json!({ "idempotencyKey": "3" })),
        (
            "worktrees",
            json!({ "idempotencyKey": "4", "worktrees": false }),
        ),
    ];
    for (verb, body) in changes {
        let answer = post(&f, &format!("/v1/projects/{none}/{verb}"), &body);
        assert_eq!(answer.0, 404, "{verb}: {}", answer.1);
    }
    assert_eq!(
        view(&f, "work.projects")["fields"]["projectCount"],
        json!(1)
    );
    assert_eq!(shown(&f), shown_before);
    assert_eq!(
        (&shown_before[1]["name"], &shown_before[1]["folder"]),
        (&json!(""), &json!(""))
    );
}
