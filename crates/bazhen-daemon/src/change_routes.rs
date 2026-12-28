//! What changed in the code where an agent works (`/v1/agents/:id/changes`).

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::changes::{AgentChangesResponse, ChangedFile, FileChange, RepositoryChanges};
use bazhen_worktrees::{Changed, How};

use crate::agent_routes::{agents_of, refusal};
use crate::agents::AgentError;
use crate::routes::{PathId, Shared};
use crate::worktree_routes::{all, is_its};
use crate::worktrees::Worktrees;

/// `GET /v1/agents/:id/changes`.
pub(crate) async fn changes(State(shared): State<Shared>, PathId(id): PathId) -> Response {
    match read(&shared, id).await {
        Ok(changes) => axum::Json(changes).into_response(),
        Err(err) => refusal(&err),
    }
}

async fn read(shared: &Shared, id: String) -> Result<AgentChangesResponse, AgentError> {
    let worktrees = agents_of(shared)?.worktrees();
    let agent = id.clone();
    let place = shared
        .store
        .run(move |store| {
            let reads = store.reads();
            let elsewhere = reads.works_elsewhere(&agent)?;
            let place = reads.agent_place(&agent)?;
            Ok::<_, rusqlite::Error>(place.map(|place| (place, elsewhere)))
        })
        .await??;
    let Some(((folder, name), elsewhere)) = place else {
        return Err(AgentError::Unknown(id));
    };
    if elsewhere {
        return Err(AgentError::Unsupported(format!(
            "agent {id} works on another computer, whose changes Bazhen doesn't see"
        )));
    }
    let mut places = all(worktrees.root()).await;
    places.retain(|place| is_its(place, &folder, name.as_deref()));
    let mut looked = Vec::new();
    let mut repositories = Vec::new();
    let in_repository = look(worktrees, &folder, &mut looked, &mut repositories).await;
    for place in places {
        look(worktrees, &place.checkout(), &mut looked, &mut repositories).await;
    }
    Ok(AgentChangesResponse {
        folder,
        in_repository,
        repositories,
    })
}

/// Adds what changed in the checkout `at` is in to `told`, if anything did and it isn't one of
/// those `looked` at before. It answers whether there is one.
async fn look(
    worktrees: &Worktrees,
    at: &str,
    looked: &mut Vec<String>,
    told: &mut Vec<RepositoryChanges>,
) -> bool {
    let git = worktrees.git();
    let checkout = match git.checkout(at).await {
        Ok(Some(checkout)) => checkout,
        Ok(None) => return false,
        Err(err) => {
            told.push(unread(at, at, &err));
            return true;
        }
    };
    if looked.contains(&checkout.folder) {
        return true;
    }
    looked.push(checkout.folder.clone());
    match git.diff(&checkout, worktrees.looks()).await {
        Ok(files) if files.is_empty() => {}
        Ok(files) => told.push(RepositoryChanges {
            name: checkout.name,
            folder: checkout.folder,
            files: files.into_iter().map(file).collect(),
            failed: None,
        }),
        Err(err) => told.push(unread(&checkout.name, &checkout.folder, &err)),
    }
    true
}

fn unread(name: &str, folder: &str, err: &bazhen_worktrees::Error) -> RepositoryChanges {
    RepositoryChanges {
        name: name.to_owned(),
        folder: folder.to_owned(),
        files: Vec::new(),
        failed: Some(crate::failure::detail(err)),
    }
}

fn file(changed: Changed) -> ChangedFile {
    let (change, from) = match changed.how {
        How::Added => (FileChange::Added, None),
        How::Deleted => (FileChange::Deleted, None),
        How::Modified => (FileChange::Modified, None),
        How::Renamed(from) => (FileChange::Renamed, Some(from)),
    };
    let (added, removed) = changed.lines.unzip();
    ChangedFile {
        path: changed.path,
        from,
        change,
        added,
        removed,
        text: changed.text,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::worktree_routes::tests::{There, answered};

    fn told(there: &There, id: &str) -> (u16, serde_json::Value) {
        let shared = there.shared.clone();
        answered(changes(State(shared), PathId(id.to_owned())))
    }

    fn its(there: &There) -> AgentChangesResponse {
        let (status, body) = told(there, there.agent.as_str());
        assert_eq!(status, 200, "{body}");
        serde_json::from_value(body).unwrap()
    }

    fn write(folder: &str, name: &str, text: &str) {
        std::fs::write(Path::new(folder).join(name), text).unwrap();
    }

    #[test]
    fn says_the_changes_of_an_agent_on_another_computer_arent_seen() {
        let there = There::new();
        let agent = there.agent.as_str().to_owned();
        let elsewhere = there.shared.store.run(move |store| {
            store.write(|w| {
                let sql = r#"UPDATE agent_sessions SET remote = '{"folder":"/w"}' WHERE id = ?"#;
                w.connection().execute(sql, [agent])?;
                Ok::<_, bazhen_store::AppendError>(())
            })
        });
        crate::testing::runtime()
            .block_on(elsewhere)
            .unwrap()
            .unwrap();
        let (status, body) = told(&there, there.agent.as_str());
        let words = format!(
            "agent {} works on another computer, whose changes Bazhen doesn't see",
            there.agent
        );
        assert_eq!((status, &body["message"]), (422, &words.into()));
    }

    #[test]
    fn tells_what_changed_in_each_repository_of_an_agents_task_and_leaves_out_one_where_nothing_did()
     {
        let there = There::new();
        let folder = there.folder();
        let nothing = AgentChangesResponse {
            folder: folder.clone(),
            in_repository: true,
            repositories: Vec::new(),
        };
        assert_eq!(its(&there), nothing);
        let second = there.second();
        assert_eq!(its(&there), nothing);
        write(&second, "new", "a\nb\n");
        write(&second, "picture", "\0");
        let text = "diff --git a/new b/new\nnew file mode 100644\nindex 0000000..422c2b7\n--- \
                    /dev/null\n+++ b/new\n@@ -0,0 +1,2 @@\n+a\n+b\n";
        let new = |path: &str, lines: Option<u64>, text: Option<&str>| ChangedFile {
            path: path.to_owned(),
            from: None,
            change: FileChange::Added,
            added: lines,
            removed: lines.map(|_| 0),
            text: text.map(str::to_owned),
        };
        let shop = RepositoryChanges {
            name: "shop".to_owned(),
            folder: second,
            files: vec![new("new", Some(2), Some(text)), new("picture", None, None)],
            failed: None,
        };
        assert_eq!(its(&there).repositories, std::slice::from_ref(&shop));
        write(&folder, "mine", "m\n");
        let both = its(&there).repositories;
        let names: Vec<_> = both.iter().map(|told| told.name.as_str()).collect();
        assert_eq!(names, ["repo", "shop"]);
        assert_eq!(both[0].folder, folder);
    }

    #[test]
    fn says_that_an_agents_folder_is_in_no_repository_and_why_one_cant_be_read() {
        let there = There::new();
        let plain = format!("{}/plain", there.home());
        std::fs::create_dir(&plain).unwrap();
        there.set("name", "somebody");
        there.set("cwd", &plain);
        let nowhere = AgentChangesResponse {
            folder: plain.clone(),
            in_repository: false,
            repositories: Vec::new(),
        };
        assert_eq!(its(&there), nowhere);
        std::fs::remove_dir(&plain).unwrap();
        let gone = its(&there).repositories.remove(0);
        assert_eq!((gone.name, gone.files), (plain, Vec::new()));
        let failed = gone.failed.unwrap();
        assert!(failed.contains("No such file or directory"), "{failed}");
    }

    #[test]
    fn answers_not_found_for_no_agent() {
        let (status, body) = told(&There::new(), "agent_none");
        assert_eq!(status, 404, "{body}");
    }
}
