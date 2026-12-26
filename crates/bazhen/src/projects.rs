//! The projects: list them, make one, give one another folder, choose the letters its tasks' ids
//! start with, turn its worktrees on or off and forget one. Each is one call to the daemon. The
//! messages are the work layer's, which this client can't build, so each is written here as it goes
//! on the wire.

use bazhen_protocol::views::ViewResponse;
use serde::{Deserialize, Serialize};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::{encode_uri_component, printable};
use crate::lifecycle::{answer, pretty};
use crate::out::Out;
use crate::tasks::{Step, key, need, start_dir, usage};
use crate::{Exit, PROJECTS_USAGE};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prefix: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    worktrees: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    project_id: String,
    name: String,
    folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktrees: Option<bool>,
    event_ids: Vec<u64>,
}

/// Runs the projects verb the command line names, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    answer(verb(p, daemon), PROJECTS_USAGE, out)
}

fn verb(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let sub = p.word(1).unwrap_or("list");
    let own: &[&str] = if sub == "add" { &["no-worktrees"] } else { &[] };
    let mut given = p.given();
    if let Some(other) = given.find(|o| !own.contains(o) && !["json", "home", "port"].contains(o)) {
        return usage(format!("projects {sub} takes no --{other}"));
    }
    let words = match sub {
        "add" | "folder" | "prefix" | "worktrees" => 4,
        "forget" => 3,
        _ => 2,
    };
    if let Some(extra) = p.word(words) {
        return usage(format!("projects {sub} takes no {extra}"));
    }
    match sub {
        "list" => list(p, daemon),
        "add" => add(p, daemon),
        "folder" => folder(p, daemon),
        "prefix" => prefix(p, daemon),
        "worktrees" => worktrees(p, daemon),
        _ => forget(p, daemon),
    }
}

fn list(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let view: ViewResponse = daemon.get("/v1/views/work.projects", CALL)?;
    let rows = view
        .body
        .lists()
        .get("projects")
        .cloned()
        .unwrap_or_default();
    // No project has a row for its place in the app's lists, and an empty name.
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|row| row.get("name").and_then(|name| name.as_str()) != Some(""))
        .collect();
    let count = view
        .body
        .fields()
        .get("projectCount")
        .and_then(serde_json::Value::as_u64);
    if p.has("json") {
        return pretty(&serde_json::json!({ "projects": rows, "projectCount": count }));
    }
    if rows.is_empty() {
        return Ok("no projects".to_owned());
    }
    let mut lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let text = |field| row.get(field).and_then(|v| v.as_str()).map(printable);
            let tasks = text("prefix").map(|prefix| format!("tasks {prefix}-"));
            let worktrees = row.get("worktrees").and_then(serde_json::Value::as_bool);
            let worktrees = worktrees.map(|on| format!("worktrees {}", on_or_off(on)));
            ["name", "id", "folder"]
                .map(|field| text(field).unwrap_or_default())
                .into_iter()
                .chain(tasks)
                .chain(worktrees)
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect();
    let shown = u64::try_from(rows.len()).unwrap_or(u64::MAX);
    if let Some(count) = count.filter(|count| *count > shown) {
        lines.push(format!("the first {shown} of {count} projects"));
    }
    Ok(lines.join("\n"))
}

fn add(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let name = need(p.word(2), "the project's name")?;
    let folder = start_dir(need(p.word(3), "the project's folder")?);
    let r: Response = daemon.post(
        "/v1/projects",
        &Request {
            idempotency_key: key()?,
            name: Some(name),
            folder: Some(folder),
            worktrees: p.has("no-worktrees").then_some(false),
            ..Request::default()
        },
        CALL,
    )?;
    said(
        p,
        &r,
        format!(
            "added {} as {}, starting in {}",
            printable(&r.name),
            r.project_id,
            printable(&r.folder)
        ),
    )
}

fn folder(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let project = need(p.word(2), "the project")?;
    let folder = start_dir(need(p.word(3), "the project's folder")?);
    let r: Response = daemon.post(
        &format!("/v1/projects/{}/folder", encode_uri_component(project)),
        &Request {
            idempotency_key: key()?,
            folder: Some(folder),
            ..Request::default()
        },
        CALL,
    )?;
    let (project, folder) = (printable(&r.name), printable(&r.folder));
    let line = if r.event_ids.is_empty() {
        format!("{project} starts in {folder} already")
    } else {
        format!("{project} now starts in {folder}")
    };
    said(p, &r, line)
}

fn prefix(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let project = need(p.word(2), "the project")?;
    let letters = need(p.word(3), "the letters")?;
    let r: Response = daemon.post(
        &format!("/v1/projects/{}/prefix", encode_uri_component(project)),
        &Request {
            idempotency_key: key()?,
            prefix: Some(letters),
            ..Request::default()
        },
        CALL,
    )?;
    let given = r.prefix.as_deref().unwrap_or(letters);
    let line = format!(
        "new tasks of {} are {given}-<number>; those there are keep their ids",
        printable(&r.name),
        given = printable(given)
    );
    said(p, &r, line)
}

const fn on_or_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn worktrees(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let project = need(p.word(2), "the project")?;
    let on = match need(p.word(3), "on or off")? {
        "on" => true,
        "off" => false,
        other => return usage(format!("projects worktrees takes on or off, not {other}")),
    };
    let r: Response = daemon.post(
        &format!("/v1/projects/{}/worktrees", encode_uri_component(project)),
        &Request {
            idempotency_key: key()?,
            worktrees: Some(on),
            ..Request::default()
        },
        CALL,
    )?;
    let (name, state) = (printable(&r.name), on_or_off(on));
    let line = if r.event_ids.is_empty() {
        format!("worktrees are {state} for {name} already")
    } else {
        format!("worktrees are now {state} for {name}; those there are stay")
    };
    said(p, &r, line)
}

fn forget(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let project = need(p.word(2), "the project")?;
    let r: Response = daemon.post(
        &format!("/v1/projects/{}/forget", encode_uri_component(project)),
        &Request {
            idempotency_key: key()?,
            ..Request::default()
        },
        CALL,
    )?;
    said(p, &r, format!("forgot {}", printable(&r.name)))
}

fn said(p: &Parsed, r: &Response, line: String) -> Step<String> {
    if p.has("json") { pretty(r) } else { Ok(line) }
}
