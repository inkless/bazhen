//! `bazhen worktrees`: list them with why each can't go, make a task one more, and take one away.

use std::fs;

use bazhen::bazhen_protocol::agents::StateSnapshot;
use bazhen::bazhen_protocol::tasks::TaskDetail;
use bazhen::bazhen_protocol::worktrees::{
    RemoveWorktreeResponse, WorktreesResponse, WorktreesRoot,
};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, TASK, assigned, detail, snapshot, task};
use crate::support::{Res, Scene};

const REMOVE: &str = "POST /v1/worktrees/LK-1/remove";

/// What `remove` says before it has an answer.
const LOOKS: &str = "Looking at the worktrees of LK-1, and asking their origin what main has…\n";

fn answer(of: &str, said: &str) -> Value {
    let mut answer = json!({ "removed": [], "kept": [] });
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
    ], "others": 0 });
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
    s.daemon.answer::<WorktreesResponse>(
        "GET /v1/worktrees",
        json!({ "worktrees": [], "others": 0 }),
    )?;
    assert_eq!(s.bazhen(&["worktrees", "list"])?.stdout, "no worktrees\n");
    Ok(())
}

#[test]
fn list_says_what_it_does_on_stderr_alone() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.answer::<WorktreesResponse>(
        "GET /v1/worktrees",
        json!({ "worktrees": [], "others": 0 }),
    )?;
    let listed = s.bazhen(&["worktrees"])?;
    assert_eq!(
        [listed.stdout, listed.stderr],
        [
            "no worktrees\n",
            "Looking at each worktree, and asking its origin what main has…\n"
        ]
    );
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
            (0, "Removed /w/LK-1/app.\n".to_owned(), LOOKS.to_owned()),
            (
                1,
                String::new(),
                format!("{LOOKS}/w/LK-1/app stays: agent lark isn't closed\n")
            )
        ]
    );
    assert_eq!(
        [s.daemon.body(REMOVE, 0)?, s.daemon.body(REMOVE, 1)?],
        [json!({}), json!({ "force": true })]
    );
    Ok(())
}

/// Makes `folder`, in the scene's work folder, a repository with one commit.
fn repository(s: &Scene, folder: &str) -> Res<()> {
    let at = s.dir.join(folder);
    fs::create_dir(&at)?;
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    let commit = ["commit", "--quiet", "--allow-empty", "-m", "one"];
    for args in [
        &["init", "--quiet", "-b", "trunk"][..],
        &[&who[..], &commit].concat(),
    ] {
        let ran = std::process::Command::new("git")
            .arg("-C")
            .arg(&at)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()?;
        if !ran.status.success() {
            return Err(String::from_utf8_lossy(&ran.stderr).into_owned().into());
        }
    }
    Ok(())
}

/// The list of the worktrees of the repository whose git folder is `shared`.
fn list_of(shared: &std::path::Path) -> String {
    let shared = shared.display().to_string().replace('/', "%2F");
    format!("GET /v1/worktrees?repository={shared}")
}

#[test]
fn list_asks_for_the_repository_it_runs_in_alone_unless_all_are_asked_for() -> Res<()> {
    let mut s = Scene::new()?;
    repository(&s, "app")?;
    let app = s.dir.join("app");
    fs::create_dir(app.join("within"))?;
    let tree = s.root.join("tree").display().to_string();
    let add = ["worktree", "add", "--quiet", &tree];
    let ran = std::process::Command::new("git")
        .arg("-C")
        .arg(&app)
        .args(add)
        .output()?;
    assert!(ran.status.success(), "{ran:?}");
    std::os::unix::fs::symlink(&app, s.root.join("link"))?;
    let (every, its) = ("GET /v1/worktrees", list_of(&app.join(".git")));
    for route in [every, &its] {
        let none = json!({ "worktrees": [], "others": 0 });
        s.daemon.answer::<WorktreesResponse>(route, none)?;
    }
    let mut asks = |at: std::path::PathBuf, args: &[&str]| -> Res<String> {
        s.dir = at;
        let ran = s.bazhen(args)?;
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        Ok(s.daemon.routes().pop().unwrap_or_default())
    };
    let root = app.join("../..");
    for at in ["work/app", "work/app/within", "tree", "link/within"] {
        assert_eq!(asks(root.join(at), &["worktrees"])?, its, "{at}");
        assert_eq!(asks(root.join(at), &["worktrees", "--all"])?, every, "{at}");
    }
    assert_eq!(asks(root, &["worktrees"])?, every);
    Ok(())
}

#[test]
fn list_ends_with_how_many_others_there_are_and_how_to_see_them() -> Res<()> {
    let mut s = Scene::new()?;
    repository(&s, "app")?;
    s.dir = s.dir.join("app");
    let its = list_of(&s.dir.join(".git"));
    let one = json!({ "name": "LK-1", "folder": "/w/LK-1/app", "keeps": [] });
    for (worktrees, others, said) in [
        (
            json!([one]),
            33,
            "LK-1  /w/LK-1/app  can go\n33 more in other repositories: bazhen worktrees --all\n",
        ),
        (json!([one]), 0, "LK-1  /w/LK-1/app  can go\n"),
        (
            json!([]),
            1,
            "no worktrees of this repository\n1 in another repository: bazhen worktrees --all\n",
        ),
        (json!([]), 0, "no worktrees\n"),
    ] {
        let listed = json!({ "worktrees": worktrees, "others": others });
        s.daemon.answer::<WorktreesResponse>(&its, listed.clone())?;
        let text = s.bazhen(&["worktrees"])?;
        assert_eq!(text.stdout, said);
        assert_eq!(
            text.stderr,
            "Looking at this repository's worktrees, and asking its origin what main has…\n"
        );
        let as_json = s.bazhen(&["worktrees", "--json"])?.stdout;
        assert_eq!(serde_json::from_str::<Value>(&as_json)?, listed);
    }
    Ok(())
}

#[test]
fn list_says_why_git_cant_tell_the_repository_and_how_to_list_all() -> Res<()> {
    let s = Scene::new()?;
    fs::write(s.dir.join(".git"), "neither a folder nor a link")?;
    let ran = s.bazhen(&["worktrees"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (1, ""));
    assert!(
        ran.stderr.contains("invalid gitfile format"),
        "{}",
        ran.stderr
    );
    assert!(
        ran.stderr.contains("--all lists every worktree"),
        "{}",
        ran.stderr
    );
    assert_eq!(s.daemon.routes(), <Vec<String>>::new());
    Ok(())
}

/// A scene with the repository `other`, whose daemon has the worktrees in `trees`.
fn with_other() -> Res<(Scene, String)> {
    let s = Scene::new()?;
    repository(&s, "other")?;
    let trees = s.root.join("trees").display().to_string();
    let answer = json!({ "folder": trees, "branch": "me/{task}-{slug}" });
    s.daemon
        .answer::<WorktreesRoot>("GET /v1/worktrees/root", answer)?;
    Ok((s, trees))
}

#[test]
fn create_gives_an_agents_own_task_a_worktree_of_the_repository_named() -> Res<()> {
    let (s, trees) = with_other()?;
    s.daemon.takes(Some(AGENT))?.answer::<StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({
            "tasks": [task(TASK, "t", json!({ "shortId": "LK-214" }))],
            "assignments": [assigned(TASK, AGENT, json!({}))],
        })),
    )?;
    let own = detail(json!({ "shortId": "LK-214", "title": "Fix the holder's restart" }));
    s.daemon.answer::<TaskDetail>("GET /v1/tasks/LK-214", own)?;
    let env = [("BAZHEN_AGENT_ID", AGENT)];
    let made = s.bazhen_with(&["worktrees", "create", "other"], &env)?;
    let folder = format!("{trees}/LK-214/other");
    let other = s.dir.join("other").display().to_string();
    let branch = "me/LK-214-fix-the-holders-restart";
    let said =
        format!("The folder {folder} is a git worktree of {other}, on the new branch {branch}, ");
    assert_eq!(made.code, 0, "{}", made.stderr);
    assert!(made.stdout.starts_with(&said), "{}", made.stdout);
    assert_eq!(
        fs::read_to_string(s.dir.join("other/.git/worktrees/other/HEAD"))?,
        format!("ref: refs/heads/{branch}\n")
    );
    Ok(())
}

#[test]
fn create_takes_any_task_by_name_and_says_why_it_makes_none() -> Res<()> {
    let (s, trees) = with_other()?;
    fs::create_dir(s.dir.join("plain"))?;
    let named = detail(json!({ "shortId": "LK-9" }));
    s.daemon.answer::<TaskDetail>("GET /v1/tasks/lk-9", named)?;
    let create =
        |folder: &str| s.bazhen(&["worktrees", "create", folder, "--task", "lk-9", "--json"]);
    let made: Value = serde_json::from_str(&create("other")?.stdout)?;
    let folder = format!("{trees}/LK-9/other");
    assert_eq!(made.get("folder"), Some(&json!(folder)));
    for (at, why) in [
        ("nowhere", "nowhere: "),
        ("plain", "is in no commit of a git repository"),
    ] {
        let none = create(at)?;
        assert_eq!((none.code, none.stdout.as_str()), (1, ""), "{at}");
        assert!(none.stderr.contains(why), "{}", none.stderr);
    }
    Ok(())
}
