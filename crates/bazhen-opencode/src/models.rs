//! The models opencode offers, as its own command lists them.

use std::process::{Command, Stdio};

use crate::server::Server;
use crate::{Model, Plan, StartError};

/// Refuses a model opencode doesn't list: it takes any name for a session, and fails only at the
/// first turn. Its command is asked rather than the server, whose list may still be filling.
///
/// `--standalone` is never left out: without it the command starts the person's own background
/// service, or asks it.
pub(crate) fn check(plan: &Plan, server: &Server) -> Result<(), StartError> {
    let Some(model) = &plan.model else {
        return Ok(());
    };
    let ran = server
        .with_password(Command::new(&plan.program))
        .args(["models", "--standalone"])
        .stdin(Stdio::null())
        .output()
        .map_err(|source| StartError::Program {
            program: plan.program.clone(),
            source,
        })?;
    if !ran.status.success() {
        return Err(StartError::NoModels);
    }
    lists(&String::from_utf8_lossy(&ran.stdout), model)
        .then_some(())
        .ok_or_else(|| StartError::NoModel(model.clone()))
}

/// Whether `printed`, a model a line, has `model`.
fn lists(printed: &str, model: &Model) -> bool {
    let name = model.to_string();
    printed.lines().any(|line| line.trim() == name)
}
