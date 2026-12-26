//! The roles in force and the words agents are told, read from the config folder by
//! bazhen-work-config: served on `GET /v1/roles`, given the core as what an agent launched with no
//! prompt of its own is told, and composed for a launch in a role, which is the work layer's.

use std::collections::BTreeMap;
use std::path::Path;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_core::roles::RoleBook;
use bazhen_daemon::layer::{
    Caller, LabelWord, Launch, LaunchError, LayerTx, PathId, RouteCore, Told, Worktree, fail,
    internal, names_role,
};
use bazhen_protocol::agents::LaunchAgentRequest;
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RolesResponse;
use bazhen_store::Gated;
use bazhen_work_config::role_file::PROJECT;

use crate::store::projects::labelled;
use crate::task_verbs::{Granting, granting};

/// The label key of the role an agent was launched in.
const ROLE_LABEL: &str = "role";

/// The labels of an agent launched in `role`.
pub(crate) fn role_labels(role: &Role) -> Result<BTreeMap<LabelWord, LabelWord>, &'static str> {
    let key = LabelWord::parse(ROLE_LABEL).ok_or("the role's label key isn't a label word")?;
    let value = LabelWord::parse(role.as_str()).ok_or("the role isn't a label word")?;
    Ok(BTreeMap::from([(key, value)]))
}

/// The role an agent labelled `labels` was launched in, if it was launched in one.
pub(crate) fn role_of(labels: &BTreeMap<LabelWord, LabelWord>) -> Option<Role> {
    labels
        .get(&LabelWord::parse(ROLE_LABEL)?)
        .and_then(|role| Role::parse(role.as_str()))
}

/// Why `role` can't be given: nothing defines it, though `now` may have taken its place.
pub(crate) fn undefined(role: &str, now: Option<&Role>) -> String {
    now.map_or_else(
        || format!("no role is defined as {role}: bazhen roles lists them"),
        |now| format!("the role {role} is now {now}: name {now} instead"),
    )
}

/// A role refused to an agent that lacks what it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NeedUnmet {
    pub(crate) role: Role,
    pub(crate) need: String,
}

/// Refuses `role` to `agent` when the agent, as its launch was recorded, lacks what the role needs.
/// A need this build doesn't know is one no agent meets.
pub(crate) fn check_needs(
    gated: &Gated<'_>,
    book: &RoleBook,
    role: &Role,
    agent: &AgentId,
) -> Result<Result<(), NeedUnmet>, rusqlite::Error> {
    let launched = gated.reads().launched_with(agent.as_str())?;
    let project = labelled(gated, launched.map(|launched| launched.project))?;
    let in_a_project = project.is_some();
    let unmet = book.unmet(role, |need| need == PROJECT && in_a_project);
    Ok(unmet.map_or(Ok(()), |need| {
        Err(NeedUnmet {
            role: role.clone(),
            need: need.to_owned(),
        })
    }))
}

/// What an agent launched with no prompt of its own is told, from the config folder `config`:
/// the fleet's words, then its role's, if its labels name one, read again as its files change.
/// Only an agent launched in a role before the core kept what it was told names one here.
pub(crate) fn told(config: &Path) -> Told {
    let config = crate::config::at(config);
    Told::new(move |labels| config.current().launch_prompt(role_of(labels).as_ref()))
}

/// `GET /v1/roles`: the roles in force, each user file read again if it changed since the last
/// answer.
pub(crate) async fn roles(State(core): State<RouteCore>) -> Response {
    let config = crate::config::at(core.config());
    match core.blocking(move || config.current()).await {
        Ok(now) => axum::Json(RolesResponse {
            roles: now.book().roles().to_vec(),
            problems: now.problems().to_vec(),
            notices: now.notices().to_vec(),
        })
        .into_response(),
        Err(err) => internal(&err),
    }
}

/// `POST /v1/roles/:role/agents`: an agent launched in the role, told the fleet's words and the
/// role's, labelled with the role, as the core's launch takes the rest of the body.
pub(crate) async fn launch(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    PathId(role): PathId,
    body: Bytes,
) -> Response {
    let invalid = |why: &str| fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, why);
    let req = match edge::<LaunchAgentRequest>(&body) {
        Ok(req) => req,
        Err(refused) => return invalid(&refused.0),
    };
    if names_role(&body) {
        return invalid("the role is the path's: the body names none");
    }
    if req.instructions.is_some() {
        return invalid("a role is its instructions: a launch in one can't go without them");
    }
    let config = crate::config::at(core.config());
    let now = match core.blocking(move || config.current()).await {
        Ok(now) => now,
        Err(err) => return internal(&err),
    };
    let Some(named) = Role::parse(&role) else {
        return invalid(&undefined(&role, None));
    };
    if now.book().get(&named).is_none() {
        let took_over = now.book().renamed(&named).map(|r| &r.key);
        return invalid(&undefined(&role, took_over));
    }
    let role = named;
    let labels = match role_labels(&role) {
        Ok(labels) => labels,
        Err(err) => return internal(&err),
    };
    let given = role.clone();
    let launch = launch_of(req, now.launch_prompt(Some(&role)), labels);
    // In the launch's own write, which reads its project as recorded and undoes it when refused.
    let needs = move |tx: &LayerTx<'_>, agent: &AgentId| {
        check_needs(tx, now.book(), &given, agent)?.map_err(Granting::LaunchNeeds)
    };
    match core.acting_for(&caller).launch(launch, needs).await {
        Ok((response, _)) => axum::Json(response).into_response(),
        Err(LaunchError::Refused(refused)) => refused.response(),
        Err(LaunchError::Unavailable) => fail(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Unavailable,
            "this daemon runs no terminals",
        ),
        Err(LaunchError::Also(err)) => granting(err),
    }
}

/// The person's launch `req` asks for, in the role whose `prompt` and `labels` these are.
fn launch_of(
    req: LaunchAgentRequest,
    prompt: String,
    labels: BTreeMap<LabelWord, LabelWord>,
) -> Launch {
    Launch {
        idempotency_key: req.idempotency_key,
        harness: req.harness,
        cwd: req.cwd,
        project: req.project,
        name: req.name,
        theme: req.theme,
        cols: req.cols,
        rows: req.rows,
        compact_window_tokens: req.compact_window_tokens,
        model: req.model,
        permission_mode: req.permission_mode,
        session: req.session,
        launcher: req.launcher,
        launcher_digest: req.launcher_digest,
        prompt,
        labels,
        by: None,
        worktree: Worktree::Folder,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder of the test's own, removed when it is dropped, whether the test passed or not.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn tells_an_agent_the_fleets_words_then_its_launch_roles_from_the_config_folder() {
        let folder =
            Folder(std::env::temp_dir().join(format!("bz-work-told-{}", std::process::id())));
        let config = &folder.0;
        std::fs::create_dir_all(config.join("prompts")).unwrap();
        std::fs::create_dir_all(config.join("roles")).unwrap();
        std::fs::write(config.join("prompts/fleet.md"), "Our own fleet.\n").unwrap();
        std::fs::write(
            config.join("roles/tester.md"),
            "---\ntitle: Tester\n---\nTest it.\n",
        )
        .unwrap();
        let told = told(config);
        assert_eq!(
            [
                told.now(&BTreeMap::new()),
                told.now(&role_labels(&Role::parse("tester").unwrap()).unwrap())
            ],
            [
                "Our own fleet.".to_owned(),
                "Our own fleet.\n\n## Your role: Tester\n\nTest it.".to_owned()
            ]
        );
    }

    #[test]
    fn a_launch_in_a_role_keeps_the_launcher_it_names_and_what_was_shown_of_it() {
        let req: LaunchAgentRequest = serde_json::from_value(serde_json::json!({
            "idempotencyKey": "k-1", "harness": "claude-code", "cwd": "/",
            "launcher": "gateway", "launcherDigest": "a".repeat(64),
        }))
        .unwrap();
        let launch = launch_of(req, String::new(), BTreeMap::new());
        assert_eq!(
            (launch.launcher.unwrap().as_str(), launch.launcher_digest),
            ("gateway", Some("a".repeat(64)))
        );
    }
}
