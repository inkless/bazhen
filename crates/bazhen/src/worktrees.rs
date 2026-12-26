//! The worktrees agents work in: list them, and take one away.

use std::time::Duration;

use bazhen_protocol::worktrees::{
    ListedWorktree, RemoveWorktreeRequest, RemoveWorktreeResponse, WorktreesResponse,
};

use crate::args::Parsed;
use crate::call::{Daemon, Failed};
use crate::fmt::{encode_uri_component, printable};
use crate::lifecycle::{answer, pretty};
use crate::out::Out;
use crate::tasks::{Step, need, usage};
use crate::{Exit, WORKTREES_USAGE};

/// How long the daemon may take, whose git asks each repository's origin and takes folders away.
const GIT: Duration = Duration::from_mins(11);

/// Runs the worktrees verb the command line names, and says how it went.
pub(crate) fn run(p: &Parsed, daemon: &Daemon, out: &mut Out) -> Result<Exit, Failed> {
    let removed = match p.word(1).unwrap_or("list") {
        "remove" => remove(p, daemon),
        _ => return answer(list(p, daemon), WORKTREES_USAGE, out),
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

fn list(p: &Parsed, daemon: &Daemon) -> Step<String> {
    takes(p, "list", &[], 2)?;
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

fn remove(p: &Parsed, daemon: &Daemon) -> Step<RemoveWorktreeResponse> {
    takes(p, "remove", &["force"], 3)?;
    let task = need(p.word(2), "the task")?;
    let path = format!("/v1/worktrees/{}/remove", encode_uri_component(task));
    let forced = p.has("force");
    let ask = || -> Result<RemoveWorktreeResponse, Failed> {
        let force = forced.then_some(true);
        daemon.post(&path, &RemoveWorktreeRequest { force }, GIT)
    };
    let mut answer = ask()?;
    for folder in std::mem::take(&mut answer.yours) {
        // Asked again once nothing can start in there any more.
        let free = || {
            let now = ask().unwrap_or_default();
            if now.yours.contains(&folder) {
                return Ok(());
            }
            let stays = format!("{folder} stays: ");
            let why = now.kept.iter().find_map(|said| said.strip_prefix(&stays));
            Err(why
                .unwrap_or("the daemon didn't say again that it may go")
                .to_owned())
        };
        match bazhen_worktrees::remove_here(std::env::vars_os(), &folder, forced, free) {
            Ok(said) => answer.removed.push(said),
            Err(err) => answer.kept.push(err.to_string()),
        }
    }
    Ok(answer)
}
