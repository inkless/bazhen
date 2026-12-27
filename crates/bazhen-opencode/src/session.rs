//! The agent's session on its server.

use std::path::Path;

use serde_json::{Value, json};

use crate::api::{Api, ApiError};
use crate::{Plan, StartError};

/// The name Bazhen's own entry among a session's instructions goes by.
const ENTRY: &str = "bazhen";

/// Makes the plan's session, or finds the one it goes on with, and gives it the plan's rules and
/// instructions. It must be in the folder this runs in and hold those rules, or none where the plan
/// has none.
pub(crate) fn open(api: &Api, plan: &Plan) -> Result<(), StartError> {
    let cwd = std::env::current_dir().map_err(|e| ApiError::Failed(e.to_string()))?;
    let path = format!("/api/session/{}", plan.session);
    if !plan.resume {
        // Making one whose id is taken gives the old one back as it was, and says nothing of it.
        match api.get(&path) {
            Err(ApiError::Status { status: 404, .. }) => {}
            Ok(_) => return Err(StartError::Taken(plan.session.clone())),
            Err(error) => return Err(error.into()),
        }
        let mut session = json!({
            "id": plan.session,
            "title": plan.title,
            "location": { "directory": cwd },
        });
        if let (Some(rules), Some(fields)) = (&plan.rules, session.as_object_mut()) {
            fields.insert("permissions".to_owned(), json!(rules));
        }
        if let (Some(model), Some(fields)) = (&plan.model, session.as_object_mut()) {
            let model = json!({ "providerID": model.provider, "id": model.id });
            fields.insert("model".to_owned(), model);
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
    let folder = session
        .pointer("/data/location/directory")
        .and_then(Value::as_str);
    if !folder.is_some_and(|folder| same(Path::new(folder), &cwd)) {
        return Err(StartError::Folder {
            session: folder.unwrap_or("no folder").to_owned(),
            here: cwd.display().to_string(),
        });
    }
    if let (true, Some(rules)) = (plan.resume, &plan.rules) {
        // They may have changed since the session was made.
        api.patch(&path, &json!({ "permissions": rules }))?;
        session = read()?;
    }
    let held = session.pointer("/data/permissions");
    match &plan.rules {
        Some(rules) if held != Some(&json!(rules)) => return Err(StartError::Rules),
        None if !unruled(held) => return Err(StartError::Unasked),
        _ => {}
    }
    if let Some(instructions) = &plan.instructions {
        let entry = format!(
            "/api/experimental/session/{}/instructions/entries/{ENTRY}",
            plan.session
        );
        api.put(&entry, &json!({ "value": instructions }))?;
    }
    Ok(())
}

/// Whether both name one folder, by whatever links.
fn same(one: &Path, other: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    one == other || real(one) == real(other)
}

/// Whether a session's rules, as the server gives them, are none.
fn unruled(held: Option<&Value>) -> bool {
    held.is_none_or(|rules| rules.is_null() || rules.as_array().is_some_and(Vec::is_empty))
}
