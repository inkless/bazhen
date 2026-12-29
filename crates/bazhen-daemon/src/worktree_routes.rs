//! The agents' git worktrees, listed and taken away (`/v1/worktrees`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use bazhen_protocol::edge::{OBJECT_RULE, edge, is_object};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::worktrees::{
    ListedWorktree, RemoveWorktreeRequest, RemoveWorktreeResponse, WorktreesResponse, WorktreesRoot,
};
use bazhen_store::InFolder;
use bazhen_worktrees::{Error, Git, Main, Owner, Place, by_hand};
use futures_util::{StreamExt as _, stream};

use crate::agent_routes::{agents_of, refusal};
use crate::agents::AgentError;
use crate::callers::{Caller, caller_of};
use crate::layer::OnCloses;
use crate::routes::{PathId, Shared};
use crate::worktrees::Worktrees;
use crate::writer::Writer;

/// How many worktrees the list has git look at at once.
const AT_ONCE: usize = 4;

/// `GET /v1/worktrees/root`.
pub(crate) async fn root(State(shared): State<Shared>) -> Response {
    match agents_of(&shared) {
        Ok(agents) => {
            let folder = agents.worktrees().root();
            axum::Json(WorktreesRoot { folder }).into_response()
        }
        Err(err) => refusal(&err),
    }
}

/// `GET /v1/worktrees`.
pub(crate) async fn list(State(shared): State<Shared>) -> Response {
    let agents = match agents_of(&shared) {
        Ok(agents) => agents,
        Err(err) => return refusal(&err),
    };
    let worktrees = agents.worktrees();
    let git = worktrees.git();
    let mut mains = HashMap::new();
    let mut asked = Vec::new();
    for place in all(worktrees.root()).await {
        let there = match who_is_in(&shared.store, &place).await {
            Ok(there) => there,
            Err(err) => return refusal(&err),
        };
        let of = whose(git, &place, &mut mains).await;
        asked.push((place, held_by(&there), of));
    }
    let worktrees = looked_at(git, asked).await;
    axum::Json(WorktreesResponse { worktrees }).into_response()
}

/// `POST /v1/worktrees/:name/remove`.
pub(crate) async fn remove(
    State(shared): State<Shared>,
    PathId(name): PathId,
    caller: Option<axum::Extension<Caller>>,
    body: Bytes,
) -> Response {
    let by = caller_of(caller);
    let asked = forced(by.as_ref(), &body).and_then(|forced| Ok((forced, agents_of(&shared)?)));
    let (forced, agents) = match asked {
        Ok((forced, agents)) => (forced, Arc::clone(agents)),
        Err(err) => return refusal(&err),
    };
    // To its end though its caller goes, as between the folder and its branch.
    let removed = agents.completing(|agents| async move {
        removed(&shared.store, agents.worktrees(), &name, forced).await
    });
    match removed.await {
        Ok(removed) => axum::Json(removed).into_response(),
        Err(err) => refusal(&err),
    }
}

/// Whether `body` asks for a forced removal, which only the human may.
fn forced(by: Option<&AgentId>, body: &[u8]) -> Result<bool, AgentError> {
    if !is_object(body) {
        return Err(AgentError::Invalid(OBJECT_RULE.to_owned()));
    }
    let req: RemoveWorktreeRequest = edge(body).map_err(|err| {
        AgentError::Invalid(format!("the body is not a worktree's removal: {err}"))
    })?;
    let forced = req.force == Some(true);
    if forced && by.is_some() {
        return Err(AgentError::Forbidden(
            "only the human can force a worktree's removal, as what is in it is lost".to_owned(),
        ));
    }
    Ok(forced)
}

async fn removed(
    store: &Writer,
    worktrees: &Worktrees,
    name: &str,
    forced: bool,
) -> Result<RemoveWorktreeResponse, AgentError> {
    let mut places = all(worktrees.root()).await;
    places.retain(|place| place.name.eq_ignore_ascii_case(name));
    if places.is_empty() {
        return Err(AgentError::NoWorktree(name.to_owned()));
    }
    let mut answer = RemoveWorktreeResponse::default();
    for place in places {
        match gone(store, worktrees, &place, forced).await {
            Ok(said) => answer.removed.push(said),
            Err(err) => answer.kept.push(err.to_string()),
        }
    }
    Ok(answer)
}

/// Takes the worktree at `place` away, where no one is in it, answering what is gone.
async fn gone(
    store: &Writer,
    worktrees: &Worktrees,
    place: &Place,
    forced: bool,
) -> Result<String, Error> {
    let owner = owner_of(place).await?;
    let free = async {
        let there = who_is_in(store, place).await;
        let held = held_by(&there.map_err(|err| err.to_string())?);
        if !held.is_empty() {
            return Err(held.join("; "));
        }
        let unknown = worktrees.git().unknown_setting(&owner).await;
        match unknown.map_err(|err| err.to_string())? {
            Some(setting) => Err(by_hand(place, &owner, &setting)),
            None => Ok(()),
        }
    };
    worktrees.git().remove(place, &owner, forced, free).await
}

/// Takes each worktree away that the closed `agent` worked in, where what it was made for is
/// finished and nothing would be lost. One that stays is for the list to tell of.
pub(crate) async fn go_with(store: Writer, worktrees: Worktrees, closes: OnCloses, agent: AgentId) {
    let places = all(worktrees.root()).await;
    if places.is_empty() {
        return;
    }
    let reads = store.clone();
    let its = tokio::task::spawn_blocking(move || its_finished(&reads, &closes, &agent, places));
    let places = match its.await {
        Ok(Ok(places)) => places,
        Ok(Err(err)) => {
            return tracing::warn!("bazhen: a closed agent's worktrees aren't looked at: {err}");
        }
        Err(err) => {
            let ended = crate::joined::ended(&err);
            return tracing::warn!("bazhen: the look at a closed agent's worktrees {ended}");
        }
    };
    for place in places {
        match gone(&store, &worktrees, &place, false).await {
            Ok(said) => tracing::info!("bazhen: {said}"),
            Err(why) => tracing::info!("bazhen: {why}"),
        }
    }
}

/// Whether the worktree at `place` is one of those of the agent `name` launched in `cwd`.
pub(crate) fn is_its(place: &Place, cwd: &str, name: Option<&str>) -> bool {
    name == Some(&place.name) || Path::new(cwd).starts_with(place.all_of_its_name())
}

/// Those of `places` made for something finished that `agent` was named for or launched in one of.
fn its_finished(
    store: &Writer,
    closes: &OnCloses,
    agent: &AgentId,
    mut places: Vec<Place>,
) -> rusqlite::Result<Vec<Place>> {
    let Some((cwd, name)) = store.reader()?.reads().agent_place(agent.as_str())? else {
        return Ok(Vec::new());
    };
    places.retain(|place| is_its(place, &cwd, name.as_deref()));
    let mut finished = HashMap::new();
    for place in &places {
        if !finished.contains_key(&place.name) {
            let done = closes.finished(store, &place.name)?;
            finished.insert(place.name.clone(), done);
        }
    }
    places.retain(|place| finished.get(&place.name) == Some(&true));
    Ok(places)
}

/// A worktree's repository with its main branch, or why git can't be asked of it.
type Whose = Result<(Owner, Main), String>;

/// Whose the worktree at `place` is; `mains` has the main branch of each repository asked already,
/// so each origin is asked once.
async fn whose(
    git: &Git,
    place: &Place,
    mains: &mut HashMap<String, Result<Main, String>>,
) -> Whose {
    let owner = owner_of(place).await.map_err(|err| err.to_string())?;
    let unknown = git.unknown_setting(&owner).await;
    if let Some(setting) = unknown.map_err(|err| err.to_string())? {
        return Err(by_hand(place, &owner, &setting));
    }
    let main = if let Some(main) = mains.get(&owner.shared) {
        main.clone()
    } else {
        let main = git.main_branch(&owner).await;
        let main = main.map_err(|err| err.to_string());
        mains.insert(owner.shared.clone(), main.clone());
        main
    };
    Ok((owner, main?))
}

/// What git says of each worktree in `asked`, after what holds it already, in their order.
async fn looked_at(git: &Git, asked: Vec<(Place, Vec<String>, Whose)>) -> Vec<ListedWorktree> {
    let looks = asked.into_iter().map(|(place, held, whose)| async move {
        let mut listed = ListedWorktree {
            name: place.name.clone(),
            folder: place.checkout(),
            repository: None,
            branch: None,
            keeps: held,
        };
        let standing = match whose {
            Ok((owner, main)) => git.standing(&place, &owner, &main).await,
            Err(why) => {
                listed.keeps.push(why);
                return listed;
            }
        };
        match standing {
            Ok(standing) => {
                listed.repository = Some(standing.main);
                listed.branch = standing.branch;
                listed.keeps.extend(standing.keeps);
            }
            Err(why) => listed.keeps.push(why.to_string()),
        }
        listed
    });
    stream::iter(looks).buffered(AT_ONCE).collect().await
}

/// Every worktree there is.
pub(crate) async fn all(root: String) -> Vec<Place> {
    let read = tokio::task::spawn_blocking(move || Place::all(&root)).await;
    read.unwrap_or_default()
}

async fn owner_of(place: &Place) -> Result<Owner, Error> {
    let checkout = place.checkout();
    let folder = checkout.clone();
    let read = tokio::task::spawn_blocking(move || Owner::of(folder.as_ref())).await;
    let read = read.unwrap_or_else(|err| Err(std::io::Error::other(err)));
    read.map_err(|source| Error::Folder {
        folder: checkout,
        source,
    })
}

/// Who is in any of the worktrees made for what `place` was, as an agent works in all of them
/// wherever it was started.
async fn who_is_in(store: &Writer, place: &Place) -> Result<InFolder, AgentError> {
    let (folder, name) = (place.all_of_its_name(), place.name.clone());
    Ok(store
        .run(move |store| store.reads().who_is_in(&folder, &name))
        .await??)
}

/// Who keeps a worktree from going, each to show.
fn held_by(there: &InFolder) -> Vec<String> {
    let agents = there
        .agents
        .iter()
        .map(|name| format!("agent {name} isn't closed"));
    let shells = there
        .shells
        .iter()
        .map(|name| format!("shell {name} is open in it"));
    agents.chain(shells).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use bazhen_worktrees::real;

    use super::*;
    use crate::agents::tests::{Fixture, Setup, launched_in_worktree, request, setup_with};
    use crate::layer::Layer;
    use crate::testing::runtime;
    use crate::worktrees::held::{Slow, git, repository};

    /// A daemon with an agent the human launched in the worktree LK-1 of `~/repo`.
    pub(crate) struct There {
        f: Fixture,
        pub(crate) shared: Shared,
        pub(crate) agent: AgentId,
        closing: &'static [Layer],
    }

    impl There {
        pub(crate) fn new() -> Self {
            Self::with(Setup::default())
        }

        /// One whose layer says that LK-1 is finished.
        fn finished() -> Self {
            const WORK: Layer = Layer {
                finished: Some(|_, name| Ok(name == "LK-1")),
                ..Layer::named("work")
            };
            Self::with(Setup {
                layers: const { &[WORK.segment()] },
                closing: &[WORK],
                ..Setup::default()
            })
        }

        fn with(setup: Setup) -> Self {
            let closing = setup.closing;
            let f = setup_with(setup);
            repository(&Path::new(&f.home).join("repo"));
            let launched = runtime()
                .block_on(launched_in_worktree(&f.agents, &request("k-1")))
                .unwrap();
            let stop = crate::routes::Stop::default();
            let shared = Shared::new(&"f".repeat(64), stop, f.store.clone())
                .with_agents(Arc::clone(&f.agents));
            Self {
                f,
                shared,
                agent: launched.agent_id,
                closing,
            }
        }

        pub(crate) fn set(&self, column: &'static str, value: &str) {
            self.set_of(&self.agent, column, value);
        }

        fn set_of(&self, agent: &AgentId, column: &'static str, value: &str) {
            let (agent, value) = (agent.clone(), value.to_owned());
            let set = self.f.store.run(move |store| {
                store.write(|w| {
                    let set = format!("UPDATE agent_sessions SET {column} = ? WHERE id = ?");
                    w.connection().execute(&set, (value, agent.as_str()))?;
                    Ok::<_, bazhen_store::AppendError>(())
                })
            });
            runtime().block_on(set).unwrap().unwrap();
        }

        /// Where its home is, as git says it: a Mac's temporary folder is a link.
        pub(crate) fn home(&self) -> String {
            real(&self.f.home)
        }

        pub(crate) fn folder(&self) -> String {
            format!("{}/worktrees/LK-1/repo", self.home())
        }

        /// The folder of LK-1's worktree of a second repository.
        pub(crate) fn second(&self) -> String {
            let folder = format!("{}/worktrees/LK-1/shop", self.home());
            let shop = Path::new(&self.home()).join("shop");
            std::fs::create_dir(&shop).unwrap();
            repository(&shop);
            git(
                &shop,
                &["worktree", "add", "--quiet", "-b", "LK-1", &folder],
            );
            folder
        }

        /// What follows the close of `agent`.
        fn closes(&self, agent: &AgentId) {
            let worktrees = self.f.agents.worktrees().clone();
            let closes = OnCloses::of(&self.f.store, self.closing).unwrap();
            let store = self.f.store.clone();
            runtime().block_on(go_with(store, worktrees, closes, agent.clone()));
        }

        fn listed(&self) -> Vec<ListedWorktree> {
            let (status, body) = answered(list(State(self.shared.clone())));
            assert_eq!(status, 200, "{body}");
            let listed: WorktreesResponse = serde_json::from_value(body).unwrap();
            listed.worktrees
        }

        fn remove(
            &self,
            by: Option<&AgentId>,
            name: &str,
            body: &'static str,
        ) -> (u16, serde_json::Value) {
            answered(remove(
                State(self.shared.clone()),
                PathId(name.to_owned()),
                Some(axum::Extension(Caller(by.cloned()))),
                Bytes::from_static(body.as_bytes()),
            ))
        }
    }

    pub(crate) fn answered(route: impl Future<Output = Response>) -> (u16, serde_json::Value) {
        runtime().block_on(async {
            let response = route.await;
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), 1 << 16).await;
            (status, serde_json::from_slice(&body.unwrap()).unwrap())
        })
    }

    fn one(of: &str, said: &str) -> (u16, serde_json::Value) {
        let mut body = serde_json::json!({ "removed": [], "kept": [] });
        body[of] = serde_json::json!([said]);
        (200, body)
    }

    #[test]
    fn a_worktree_stays_while_its_agent_isnt_closed_and_goes_after_under_its_name_in_any_case() {
        let there = There::new();
        let folder = there.folder();
        let mut listed = ListedWorktree {
            name: "LK-1".to_owned(),
            folder: folder.clone(),
            repository: Some(format!("{}/repo", there.home())),
            branch: Some("LK-1".to_owned()),
            keeps: vec!["agent LK-1 isn't closed".to_owned()],
        };
        assert_eq!(there.listed(), [listed.clone()]);
        let stays = format!("{folder} stays: agent LK-1 isn't closed");
        assert_eq!(
            there.remove(None, "LK-1", r#"{"force":true}"#),
            one("kept", &stays)
        );

        there.set("state", "closed");
        listed.keeps.clear();
        assert_eq!(there.listed(), [listed]);
        let gone = format!("Removed {folder} and its branch LK-1.");
        assert_eq!(there.remove(None, "lk-1", "{}"), one("removed", &gone));
        assert_eq!(there.listed(), []);
        assert_eq!(there.remove(None, "LK-1", "{}").0, 404);
    }

    #[test]
    fn an_agent_removes_any_worktree_but_never_by_force() {
        let there = There::new();
        there.set("state", "closed");
        let by = there.f.launched_by(None, "k-2");
        let refused = |body| {
            let (status, answer) = there.remove(Some(&by), "LK-1", body);
            (status, answer["error"].clone())
        };
        let forbidden = (403, serde_json::json!("forbidden"));
        assert_eq!(refused(r#"{"force":true}"#), forbidden);
        assert!(Path::new(&there.folder()).exists());
        assert_eq!(there.remove(Some(&by), "LK-1", "{}").0, 200);
        assert!(!Path::new(&there.folder()).exists());
    }

    #[test]
    fn a_worktree_no_agent_was_started_in_stays_and_goes_with_the_others_of_its_task() {
        let there = There::new();
        let folders = [there.folder(), there.second()];
        let still = || folders.each_ref().map(|folder| Path::new(folder).exists());

        // An agent works in all of them, wherever it was started.
        for cwd in [&folders[0], &there.f.home] {
            there.set("cwd", cwd);
            let keeps = there.listed().into_iter().map(|one| one.keeps);
            let open = || vec!["agent LK-1 isn't closed".to_owned()];
            assert_eq!(keeps.collect::<Vec<_>>(), [open(), open()]);
            let (_, answer) = there.remove(None, "LK-1", "{}");
            assert_eq!(answer["kept"].as_array().map(Vec::len), Some(2), "{answer}");
        }

        there.set("state", "closed");
        there.set("cwd", &folders[0]);
        let (_, answer) = there.remove(None, "LK-1", "{}");
        assert_eq!(answer["kept"], serde_json::json!([]));
        assert_eq!(still(), [false, false]);
    }

    #[test]
    fn a_finished_tasks_worktrees_go_as_its_agent_closes_but_one_with_something_to_lose() {
        let there = There::finished();
        let folders = [there.folder(), there.second()];
        std::fs::write(Path::new(&folders[1]).join("new"), "new").unwrap();
        there.set("state", "closed");
        there.closes(&there.agent);
        let still = || folders.each_ref().map(|folder| Path::new(folder).exists());
        assert_eq!(still(), [false, true]);

        // One started with no worktree is known by its name alone.
        std::fs::remove_file(Path::new(&folders[1]).join("new")).unwrap();
        there.set("cwd", &there.f.home);
        there.closes(&there.agent);
        assert_eq!(still(), [false, false]);
    }

    #[test]
    fn a_finished_tasks_worktree_goes_with_the_last_agent_in_it() {
        let there = There::finished();
        let reviewer = there.f.launched_by(None, "k-2");
        there.set_of(&reviewer, "cwd", &there.folder());
        there.set("state", "closed");
        there.closes(&there.agent);
        assert!(Path::new(&there.folder()).exists());
        there.set_of(&reviewer, "state", "closed");
        there.closes(&reviewer);
        assert!(!Path::new(&there.folder()).exists());
    }

    #[test]
    fn the_worktree_of_a_task_that_isnt_finished_stays_as_its_agent_closes() {
        let there = There::new();
        there.set("state", "closed");
        there.closes(&there.agent);
        assert!(Path::new(&there.folder()).exists());
    }

    #[test]
    fn says_which_folder_the_worktrees_are_in() {
        let there = There::new();
        let (status, body) = answered(root(State(there.shared.clone())));
        let folder = format!("{}/worktrees", there.home());
        assert_eq!(
            (status, body),
            (200, serde_json::json!({ "folder": folder }))
        );
    }

    #[test]
    fn a_worktree_of_a_repository_with_a_setting_it_doesnt_know_stays_with_what_to_run_for_it() {
        let there = There::new();
        let repo = Path::new(&there.home()).join("repo");
        git(&repo, &["config", "lark.song", "1"]);
        there.set("state", "closed");
        let folder = there.folder();
        let shared = format!("{}/.git", repo.display());
        let why = format!(
            "its repository has the setting lark.song, which Bazhen doesn't know, so it runs no \
             git there, with --force or without. Nothing has checked whether the branch is merged \
             or what would be lost: check that yourself, then run: git -C {shared} worktree remove \
             {folder}"
        );
        let listed = there.listed().remove(0);
        assert_eq!((listed.repository, listed.branch), (None, None));
        assert_eq!(listed.keeps, std::slice::from_ref(&why));
        let stays = format!("{folder} stays: {why}");
        for body in ["{}", r#"{"force":true}"#] {
            assert_eq!(there.remove(None, "LK-1", body), one("kept", &stays));
        }
        git(Path::new(&shared), &["worktree", "remove", &folder]);
        assert_eq!(there.listed(), []);
    }

    #[test]
    fn looks_at_a_few_worktrees_at_once_and_lists_them_by_name_though_the_first_ends_last() {
        let there = There::new();
        let repo = Path::new(&there.home()).join("repo");
        let names = ["LK-1", "LK-2", "LK-3", "LK-4", "LK-5", "LK-6"];
        for name in &names[1..] {
            let folder = format!("{}/worktrees/{name}/repo", there.home());
            git(&repo, &["worktree", "add", "--quiet", "-b", name, &folder]);
        }
        let slow = Slow::new("LK-1/");
        let git = slow.git(&there.home());
        let listed = runtime().block_on(async {
            let mut mains = HashMap::new();
            let mut asked = Vec::new();
            for place in all(format!("{}/worktrees", there.home())).await {
                let whose = whose(&git, &place, &mut mains).await;
                asked.push((place, Vec::new(), whose));
            }
            looked_at(&git, asked).await
        });
        let listed: Vec<_> = listed
            .into_iter()
            .map(|one| (one.name, one.keeps))
            .collect();
        assert_eq!(listed, names.map(|name| (name.to_owned(), vec![])));
        assert_eq!(slow.most(), AT_ONCE);
    }
}
