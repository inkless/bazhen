//! The human's projects as the socket serves them: made, moved, forgotten and shown.

use bazhen_daemon::layer::VIEW_BUDGET_BYTES;

use super::routes::{router, send};
use super::*;
use crate::projects::{PROJECT_FOLDER_MAX_BYTES, ProjectId};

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
    let f = fixture();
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
    let f = fixture();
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
    let f = fixture();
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
    let f = fixture();
    let made = make(&f, "a", "p", "~/repo");
    let id = made.1["projectId"].as_str().unwrap().to_uppercase();
    let shadow = make(&f, "b", &id, "~/repo");
    assert_eq!((made.0, shadow.0), (200, 400), "{}", shadow.1);
}

#[test]
fn refuses_a_folder_a_launch_would_and_one_too_long_for_a_row() {
    let f = fixture();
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
    let f = fixture();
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
    let f = fixture();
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
    let f = fixture();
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
    let f = fixture();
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

#[test]
fn shows_the_projects_by_name_each_with_the_id_of_its_agents_group() {
    let f = fixture();
    let groups = view(&f, "agents")["lists"]["groups"].clone();
    let label = groups[0]["project"].as_str().unwrap();
    for (key, name) in [("a", "zeta"), ("b", label), ("c", "Alpha")] {
        assert_eq!(make(&f, key, name, "~/repo").0, 200);
    }
    let rows = shown(&f);
    let mut names = ["zeta", label, "Alpha"];
    names.sort_by_key(|name| name.to_lowercase());
    let order: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
    let of = |name: &str| rows.iter().find(|r| r["name"] == name).unwrap()["groupId"].clone();
    assert_eq!(order, names);
    assert_eq!(of(label), groups[0]["id"]);
    assert_ne!(of("zeta"), of("Alpha"));
}

#[test]
fn shows_as_many_projects_as_fit_a_layer_views_budget_each_whole_and_counts_all() {
    let f = fixture();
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
    assert_eq!(body["fields"], json!({ "projectCount": 300 }));
    assert!(rows.iter().all(whole));
    assert!(
        bytes <= VIEW_BUDGET_BYTES && bytes + 1500 > VIEW_BUDGET_BYTES,
        "{} rows, {bytes} bytes",
        rows.len()
    );
}

#[test]
fn refuses_a_project_with_no_terminals_to_find_its_folder_through() {
    let f = fixture();
    let (status, answer) = send(
        &f,
        &router(&f, false),
        "POST",
        "/v1/projects",
        Some(&json!({ "idempotencyKey": "a", "name": "p", "folder": "~/repo" })),
    );
    assert_eq!((status, &answer["error"]), (503, &json!("unavailable")));
}
