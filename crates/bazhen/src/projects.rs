//! The projects: list them, make one, give one another folder and forget one. Each is one call to
//! the daemon. The messages are the work layer's, which this client can't build, so each is written
//! here as it goes on the wire.

use bazhen_protocol::views::ViewResponse;
use serde::{Deserialize, Serialize};

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::{encode_uri_component, printable};
use crate::lifecycle::{answer, pretty};
use crate::out::Out;
use crate::tasks::{Step, key, need, start_dir, usage};
use crate::{Exit, PROJECTS_USAGE};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    idempotency_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    project_id: String,
    name: String,
    folder: String,
    event_ids: Vec<u64>,
}

/// Runs the projects verb the command line names, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    answer(verb(p, daemon), PROJECTS_USAGE, out)
}

fn verb(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let sub = p.word(1).unwrap_or("list");
    if let Some(other) = p.given().find(|o| !["json", "home", "port"].contains(o)) {
        return usage(format!("projects {sub} takes no --{other}"));
    }
    let words = match sub {
        "add" | "folder" => 4,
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
            ["name", "id", "folder"]
                .map(|field| {
                    row.get(field)
                        .and_then(|v| v.as_str())
                        .map_or_else(String::new, printable)
                })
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
            name: None,
            folder: Some(folder),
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

fn forget(p: &Parsed, daemon: &Daemon) -> Step<String> {
    let project = need(p.word(2), "the project")?;
    let r: Response = daemon.post(
        &format!("/v1/projects/{}/forget", encode_uri_component(project)),
        &Request {
            idempotency_key: key()?,
            name: None,
            folder: None,
        },
        CALL,
    )?;
    said(p, &r, format!("forgot {}", printable(&r.name)))
}

fn said(p: &Parsed, r: &Response, line: String) -> Step<String> {
    if p.has("json") { pretty(r) } else { Ok(line) }
}
