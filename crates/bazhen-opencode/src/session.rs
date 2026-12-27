//! The agent's session on its server.

use serde_json::{Value, json};

use crate::api::{Api, ApiError};
use crate::{Plan, StartError};

/// Makes the plan's session, or finds the one it goes on with, and checks that it holds the
/// plan's rules.
pub(crate) fn open(api: &Api, plan: &Plan) -> Result<(), StartError> {
    if !plan.resume {
        let cwd = std::env::current_dir().map_err(|e| ApiError::Failed(e.to_string()))?;
        let mut session = json!({
            "id": plan.session,
            "title": plan.title,
            "location": { "directory": cwd },
        });
        if let (Some(rules), Some(fields)) = (&plan.rules, session.as_object_mut()) {
            fields.insert("permissions".to_owned(), json!(rules));
        }
        api.post("/api/session", &session)?;
    }
    let read = api
        .get(&format!("/api/session/{}", plan.session))
        .map_err(|error| match error {
            ApiError::Status { status: 404, .. } => StartError::NoSession(plan.session.clone()),
            other => other.into(),
        })?;
    match &plan.rules {
        Some(rules) if !holds(&read, &json!(rules)) => Err(StartError::Rules),
        _ => Ok(()),
    }
}

/// Whether the session the server answered with holds exactly `rules`.
fn holds(answer: &Value, rules: &Value) -> bool {
    answer.pointer("/data/permissions") == Some(rules)
}
