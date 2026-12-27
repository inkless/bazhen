//! The agent's session on its server.

use serde_json::{Value, json};

use crate::api::{Api, ApiError};
use crate::{Plan, StartError};

/// The name Bazhen's own entry among a session's instructions goes by.
const ENTRY: &str = "bazhen";

/// Makes the plan's session, or finds the one it goes on with, and gives it the plan's rules and
/// instructions. It must hold those rules, or none where the plan has none. It may be in another
/// folder than it was made in: opencode's agents move theirs, into a worktree for one.
pub(crate) fn open(api: &Api, plan: &Plan) -> Result<(), StartError> {
    let path = format!("/api/session/{}", plan.session);
    if !plan.resume {
        // Making one whose id is taken gives the old one back as it was, and says nothing of it.
        match api.get(&path) {
            Err(ApiError::Status { status: 404, .. }) => {}
            Ok(_) => return Err(StartError::Taken(plan.session.clone())),
            Err(error) => return Err(error.into()),
        }
        let cwd = std::env::current_dir().map_err(|e| ApiError::Failed(e.to_string()))?;
        let mut session = json!({
            "id": plan.session,
            "title": plan.title,
            "location": { "directory": cwd },
        });
        if let (Some(rules), Some(fields)) = (&plan.rules, session.as_object_mut()) {
            fields.insert("permissions".to_owned(), json!(rules));
        }
        if let (Some(model), Some(fields)) = (&plan.model, session.as_object_mut()) {
            let mut on = json!({ "providerID": model.provider, "id": model.id });
            if let (Some(effort), Some(on)) = (&plan.effort, on.as_object_mut()) {
                on.insert("variant".to_owned(), json!(effort));
            }
            fields.insert("model".to_owned(), on);
        }
        if let (Some(agent), Some(fields)) = (&plan.agent, session.as_object_mut()) {
            fields.insert("agent".to_owned(), json!(agent));
        }
        api.post("/api/session", &session)?;
    }
    let read = || {
        api.get(&path).map_err(|error| match error {
            ApiError::Status { status: 404, .. } => StartError::NoSession(plan.session.clone()),
            other => other.into(),
        })
    };
    let mut session = read()?;
    if plan.resume {
        // They may have changed since the session was made.
        give_rules(api, plan, &plan.session)?;
        session = read()?;
    }
    let held = session.pointer("/data/permissions");
    match &plan.rules {
        Some(rules) if held != Some(&json!(rules)) => return Err(StartError::Rules),
        None if !unruled(held) => return Err(StartError::Unasked),
        _ => {}
    }
    give_instructions(api, plan, &plan.session)?;
    Ok(())
}

/// Gives `session`, which a person began or went over to on the screen, what a restart on it would:
/// the plan's rules and instructions.
pub(crate) fn give(api: &Api, plan: &Plan, session: &str) -> Result<(), ApiError> {
    give_rules(api, plan, session)?;
    give_instructions(api, plan, session)
}

fn give_rules(api: &Api, plan: &Plan, session: &str) -> Result<(), ApiError> {
    let Some(rules) = &plan.rules else {
        return Ok(());
    };
    let path = format!("/api/session/{session}");
    api.patch(&path, &json!({ "permissions": rules })).map(drop)
}

fn give_instructions(api: &Api, plan: &Plan, session: &str) -> Result<(), ApiError> {
    let Some(instructions) = &plan.instructions else {
        return Ok(());
    };
    let entry = format!("/api/experimental/session/{session}/instructions/entries/{ENTRY}");
    api.put(&entry, &json!({ "value": instructions })).map(drop)
}

/// Whether a session's rules, as the server gives them, are none.
fn unruled(held: Option<&Value>) -> bool {
    held.is_none_or(|rules| rules.is_null() || rules.as_array().is_some_and(Vec::is_empty))
}
