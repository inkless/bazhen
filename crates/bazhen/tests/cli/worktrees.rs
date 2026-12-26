//! `bazhen worktrees`: list them with why each can't go, and take one away.

use bazhen::bazhen_protocol::worktrees::{RemoveWorktreeResponse, WorktreesResponse};
use serde_json::{Value, json};

use crate::support::{Res, Scene};

const REMOVE: &str = "POST /v1/worktrees/LK-1/remove";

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
