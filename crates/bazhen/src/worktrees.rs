//! The worktrees agents work in: list them, make a task one more, and take one away.

use std::sync::Arc;
use std::time::Duration;

use bazhen_protocol::short_ids::called;
use bazhen_protocol::tasks::TaskDetail;
use bazhen_protocol::worktrees::{
    ListedWorktree, RemoveWorktreeRequest, RemoveWorktreeResponse, WorktreesResponse, WorktreesRoot,
};
use bazhen_worktrees::{Git, Plain, to_its_end};
use serde_json::json;

use crate::args::Parsed;
use crate::call::{CALL, Daemon, Failed};
use crate::fmt::{encode_uri_component, printable};
use crate::lifecycle::{answer, pretty};
use crate::out::Out;
use crate::tasks::{Step, Stop, need, own_task, usage};
use crate::{Exit, WORKTREES_USAGE};

/// How long the daemon may take, whose git asks each repository's origin and takes folders away.
const GIT: Duration = Duration::from_mins(11);

/// Runs the worktrees verb the command line names, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let removed = match p.word(1).unwrap_or("list") {
        "remove" => remove(p, daemon, out),
        "create" => return answer(create(p, daemon), WORKTREES_USAGE, out),
        _ => {
            let listed = list(p, daemon, out);
            return answer(listed, WORKTREES_USAGE, out);
        }
    };
    let removed = match removed {
        Ok(removed) => removed,
        Err(stop) => return answer(Err(stop), WORKTREES_USAGE, out),
    };
    if p.has("json") {
        answer(pretty(&removed), WORKTREES_USAGE, out)?;
    } else {
        removed
            .removed
            .iter()
            .for_each(|said| out.line(&printable(said)));
        removed
            .kept
            .iter()
            .for_each(|said| out.err(&printable(said)));
    }
    Ok(if removed.kept.is_empty() {
        Exit::Done
    } else {
        Exit::Failed
    })
}

/// Refuses what the verb `sub` takes neither as an option in `own` nor as one of `words` words.
fn takes(p: &Parsed, sub: &str, own: &[&str], words: usize) -> Step<()> {
    let mut given = p.given();
    if let Some(other) = given.find(|o| !own.contains(o) && !["json", "home", "port"].contains(o)) {
        return usage(format!("worktrees {sub} takes no --{other}"));
    }
    match p.word(words) {
        Some(extra) => usage(format!("worktrees {sub} takes no {extra}")),
        None => Ok(()),
    }
}

fn list(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<String> {
    takes(p, "list", &[], 2)?;
    // It may take seconds, for as long as an origin takes to answer.
    out.err("Looking at each worktree, and asking its origin what main has…");
    let listed: WorktreesResponse = daemon.get("/v1/worktrees", GIT)?;
    if p.has("json") {
        return pretty(&listed);
    }
    if listed.worktrees.is_empty() {
        return Ok("no worktrees".to_owned());
    }
    let lines: Vec<_> = listed.worktrees.iter().map(line).collect();
    Ok(lines.join("\n"))
}

fn line(worktree: &ListedWorktree) -> String {
    let branch = worktree.branch.as_ref().filter(|on| **on != worktree.name);
    let branch = branch.map_or_else(String::new, |on| format!("  on {}", printable(on)));
    let stays = match worktree.keeps.as_slice() {
        [] => "can go".to_owned(),
        keeps => format!("stays: {}", printable(&keeps.join("; "))),
    };
    let [name, folder] = [&worktree.name, &worktree.folder].map(|text| printable(text));
    format!("{name}  {folder}{branch}  {stays}")
}

/// Makes the worktree in this process, not the daemon: the repository's own config can name programs
/// git runs, and those are then its caller's to run.
fn create(p: &Parsed, daemon: &Daemon) -> Step<String> {
    takes(p, "create", &["task"], 3)?;
    let folder = need(p.word(2), "the repository's folder")?;
    let task = match p.value("task") {
        Some(task) => {
            let path = format!("/v1/tasks/{}", encode_uri_component(task));
            let task: TaskDetail = daemon.get(&path, CALL)?;
            called(task.short_id.as_ref(), &task.id)
        }
        None => own_task(p, daemon)?,
    };
    let WorktreesRoot { folder: root } = daemon.get("/v1/worktrees/root", CALL)?;
    let git = Git::new(Arc::new(Plain::new(std::env::vars_os())), |work| {
        work();
        Box::pin(std::future::ready(()))
    });
    let at =
        std::fs::canonicalize(folder).map_err(|err| Stop::Refused(format!("{folder}: {err}")))?;
    let made = to_its_end(git.beside(&root, &task, &at.to_string_lossy()));
    let (folder, notice) = made.map_err(|err| Stop::Refused(err.to_string()))?;
    if p.has("json") {
        return pretty(&json!({ "folder": folder, "notice": notice }));
    }
    Ok(printable(&notice))
}

fn remove(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Step<RemoveWorktreeResponse> {
    takes(p, "remove", &["force"], 3)?;
    let task = need(p.word(2), "the task")?;
    let path = format!("/v1/worktrees/{}/remove", encode_uri_component(task));
    let force = p.has("force").then_some(true);
    out.err(&format!(
        "Looking at the worktrees of {}, and asking their origin what main has…",
        printable(task)
    ));
    Ok(daemon.post(&path, &RemoveWorktreeRequest { force }, GIT)?)
}
