//! `bazhen worktrees`: list them with why each can't go, and take one away, by the daemon's git or
//! by its own where the daemon leaves it to it.

use std::path::Path;
use std::process::Command;

use bazhen::bazhen_protocol::worktrees::{RemoveWorktreeResponse, WorktreesResponse};
use serde_json::{Value, json};

use crate::support::{Res, Scene};

const REMOVE: &str = "POST /v1/worktrees/LK-1/remove";

fn git(at: &Path, args: &[&str]) -> Res<String> {
    let ran = Command::new("git")
        .args(args)
        .current_dir(at)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", at)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_NAME"), "t")))
        .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_EMAIL"), "t@example.invalid")))
        .output()?;
    if !ran.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&ran.stderr)).into());
    }
    Ok(String::from_utf8(ran.stdout)?.trim_end().to_owned())
}

/// A repository in the scene with the worktree LK-1, whose folder it answers.
fn worktree(s: &Scene) -> Res<String> {
    git(&s.dir, &["init", "--quiet", "-b", "trunk"])?;
    git(&s.dir, &["commit", "--quiet", "--allow-empty", "-m", "one"])?;
    let folder = s.root.canonicalize()?.join("trees/LK-1/app");
    let folder = folder.to_str().ok_or("a path that isn't text")?.to_owned();
    git(
        &s.dir,
        &["worktree", "add", "--quiet", "-b", "LK-1", &folder],
    )?;
    Ok(folder)
}

fn answer(of: &str, said: &str) -> Value {
    let mut answer = json!({ "removed": [], "kept": [], "yours": [] });
    if let Some(list) = answer.get_mut(of) {
        *list = json!([said]);
    }
    answer
}

#[test]
fn list_shows_each_with_its_folder_and_all_that_keeps_it() -> Res<()> {
    let s = Scene::new()?;
    let listed = json!({ "worktrees": [
        { "name": "LK-1", "folder": "/w/LK-1/app", "repository": "/app", "branch": "LK-1",
          "keeps": [] },
        { "name": "LK-2", "folder": "/w/LK-2/app", "repository": "/app", "branch": "other",
          "keeps": ["agent lark isn't closed", "1 change in it isn't committed"] },
    ] });
    s.daemon
        .answer::<WorktreesResponse>("GET /v1/worktrees", listed.clone())?;
    assert_eq!(
        s.bazhen(&["worktrees"])?.stdout,
        "LK-1  /w/LK-1/app  can go\n\
         LK-2  /w/LK-2/app  on other  stays: agent lark isn't closed; 1 change in it isn't \
         committed\n"
    );
    let as_json = s.bazhen(&["worktrees", "list", "--json"])?.stdout;
    assert_eq!(serde_json::from_str::<Value>(&as_json)?, listed);
    s.daemon
        .answer::<WorktreesResponse>("GET /v1/worktrees", json!({ "worktrees": [] }))?;
    assert_eq!(s.bazhen(&["worktrees", "list"])?.stdout, "no worktrees\n");
    Ok(())
}

#[test]
fn remove_says_what_went_and_exits_1_with_why_for_what_stays() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer_each::<RemoveWorktreeResponse>(
        REMOVE,
        vec![
            answer("removed", "Removed /w/LK-1/app."),
            answer("kept", "/w/LK-1/app stays: agent lark isn't closed"),
        ],
    )?;
    let removed = s.bazhen(&["worktrees", "remove", "LK-1"])?;
    let kept = s.bazhen(&["worktrees", "remove", "LK-1", "--force"])?;
    assert_eq!(
        [removed, kept].map(|ran| (ran.code, ran.stdout, ran.stderr)),
        [
            (0, "Removed /w/LK-1/app.\n".to_owned(), String::new()),
            (
                1,
                String::new(),
                "/w/LK-1/app stays: agent lark isn't closed\n".to_owned()
            )
        ]
    );
    assert_eq!(
        [s.daemon.body(REMOVE, 0)?, s.daemon.body(REMOVE, 1)?],
        [json!({}), json!({ "force": true })]
    );
    Ok(())
}

#[test]
fn remove_takes_one_the_daemon_leaves_to_it_away_by_its_own_git_once_it_is_told_again() -> Res<()> {
    let s = Scene::new()?;
    let folder = worktree(&s)?;
    let taken = format!("{folder} stays: agent lark isn't closed");
    s.daemon.answer_each::<RemoveWorktreeResponse>(
        REMOVE,
        vec![
            answer("yours", &folder),
            answer("kept", &taken),
            answer("yours", &folder),
        ],
    )?;
    let stays = s.bazhen(&["worktrees", "remove", "LK-1"])?;
    assert_eq!((stays.code, stays.stderr), (1, format!("{taken}\n")));
    assert!(Path::new(&folder).exists());
    let gone = s.bazhen(&["worktrees", "remove", "LK-1"])?;
    assert_eq!(
        (gone.code, gone.stdout),
        (0, format!("Removed {folder} and its branch LK-1.\n"))
    );
    assert!(!Path::new(&folder).exists());
    assert_eq!(
        git(&s.dir, &["branch", "--format=%(refname:short)"])?,
        "trunk"
    );
    Ok(())
}
