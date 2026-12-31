//! The person's skills, read from the config folder by bazhen-work-config: given the core for each
//! agent it starts, and served on `GET /v1/skills` and, one whole, on `GET /v1/skills/{name}`, for
//! whoever asks which there are.

use std::path::Path;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bazhen_daemon::layer::{PathId, RouteCore, SkillsNow, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::skills::{ListedSkill, SkillResponse, SkillsResponse};
use bazhen_work_config::skills::{SKILLS, Skill, Skills, skills};

/// The skills an agent started now is given, from the config folder `config`.
pub(crate) fn given(config: &Path) -> SkillsNow {
    let config = config.to_owned();
    Arc::new(move || {
        let found = skills(&config);
        let each = found.skills.into_iter();
        (!found.unlisted).then(|| each.map(|skill| (skill.name, skill.folder)).collect())
    })
}

/// `GET /v1/skills`: the skills there are, read again for each answer.
pub(crate) async fn list(State(core): State<RouteCore>) -> Response {
    let config = core.config().to_owned();
    let folder = config.join(SKILLS).display().to_string();
    let found = match core.blocking(move || skills(&config)).await {
        Ok(found) => found,
        Err(err) => return internal(&err),
    };
    let (refused, in_the_way) = core.skills_refused();
    let listed = |skill: Skill| ListedSkill {
        name: skill.name,
        description: skill.description,
        folder: skill.folder.display().to_string(),
    };
    axum::Json(SkillsResponse {
        skills: found.skills.into_iter().map(listed).collect(),
        problems: found.problems.into_iter().chain(in_the_way).collect(),
        refused,
        folder,
    })
    .into_response()
}

/// `GET /v1/skills/{name}`: the skill of that name, whole, or why there is none.
pub(crate) async fn show(State(core): State<RouteCore>, PathId(name): PathId) -> Response {
    let config = core.config().to_owned();
    let found = match core.blocking(move || skills(&config)).await {
        Ok(found) => found,
        Err(err) => return internal(&err),
    };
    match one(found, &name) {
        Ok(skill) => axum::Json(SkillResponse {
            name: skill.name,
            description: skill.description,
            folder: skill.folder.display().to_string(),
            text: skill.text,
        })
        .into_response(),
        Err(why) => fail(StatusCode::NOT_FOUND, ErrorCode::NotFound, &why),
    }
}

/// The skill `name` of `found`, or why there is none: what is wrong with it, where it is there.
fn one(found: Skills, name: &str) -> Result<Skill, String> {
    if let Some(skill) = found.skills.into_iter().find(|skill| skill.name == name) {
        return Ok(skill);
    }
    let its = format!("{SKILLS}/{name}");
    let wrong = |file: &str| file == its || file.strip_suffix("/SKILL.md") == Some(&its);
    let problem = found.problems.into_iter().find(|p| wrong(&p.file));
    Err(problem.map_or_else(
        || "there is no skill of that name: bazhen skills lists them".to_owned(),
        |p| format!("{} is no skill: {}", p.file, p.problem),
    ))
}
