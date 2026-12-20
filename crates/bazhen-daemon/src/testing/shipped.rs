//! What the work layer ships that the daemon's tests stand in for: the core's own tests can't
//! build the work layer.

use std::sync::Arc;

use super::Failed;

/// The roles the work layer ships, by their rules, with short prompts, and `added`, roles of keys
/// it doesn't ship, after them, as a daemon given them by the work layer has them: the core's own
/// tests can't build the work layer.
///
/// # Errors
///
/// A key or grant that isn't a role's name.
pub(crate) fn try_roles_with(
    added: &[bazhen_protocol::roles::RoleDefinition],
) -> Result<crate::roles::Roles, Failed> {
    use bazhen_protocol::names::Role;
    use bazhen_protocol::roles::{RoleDefinition, RoleSource};
    let role = |key: &str,
                title: &str,
                grants: &[&str],
                single: bool,
                max: Option<u64>|
     -> Result<RoleDefinition, Failed> {
        Ok(RoleDefinition {
            key: Role::parse(key).ok_or_else(|| format!("{key} isn't a role's name"))?,
            title: title.to_owned(),
            description: format!("{title}s."),
            grants: grants
                .iter()
                .map(|g| Role::parse(g).ok_or_else(|| format!("{g} isn't a role's name")))
                .collect::<Result<_, _>>()?,
            single_per_task: single,
            max_active_tasks: max,
            prompt: format!("Be a {key}."),
            source: RoleSource::Builtin,
        })
    };
    let shipped = [
        role(
            "coordinator",
            "Coordinator",
            &["lead", "worker", "reviewer"],
            true,
            None,
        )?,
        role("lead", "Lead", &["worker", "reviewer"], true, None)?,
        role("worker", "Worker", &[], false, Some(1))?,
        role("reviewer", "Reviewer", &[], false, None)?,
    ];
    let book =
        bazhen_core::roles::RoleBook::new(shipped.into_iter().chain(added.to_vec()).collect());
    let launch = book
        .roles()
        .iter()
        .map(|r| {
            (
                r.key.clone(),
                format!("fleet\n\n## Your role: {}\n\n{}", r.title, r.prompt),
            )
        })
        .collect();
    let now = Arc::new(crate::roles::RolesNow {
        book,
        problems: Vec::new(),
        notices: Vec::new(),
        alone: "fleet".to_owned(),
        launch,
        mail: Box::new(|task, role| {
            format!(
                "## Your role on task {task}: {}\n\n{}",
                role.title, role.prompt
            )
        }),
    });
    Ok(crate::roles::Roles::read_by(Arc::new(move || {
        Arc::clone(&now)
    })))
}

/// The wording of one agent's message to another that the work layer ships, as a daemon given it
/// by the work layer words it: the core's own tests can't build the work layer.
pub(crate) fn mail() -> crate::layer::WordMail {
    crate::layer::WordMail::new(|| crate::layer::MailWording::new(word))
}

/// The shipped wording of one agent's message to another, as `mail` gives it.
fn word(mail: &crate::layer::PeerMail<'_>) -> String {
    use bazhen_protocol::text::{literal, quote_note};
    let (from, cwd) = (mail.from, literal(mail.cwd));
    let sender = if mail.name.is_empty() {
        format!("agent {from} ({}, {cwd})", mail.harness)
    } else {
        format!("{} ({from}, {}, {cwd})", mail.name, mail.harness)
    };
    let to = mail.to.map_or_else(String::new, |to| format!(" {to}"));
    format!(
        "From {sender}. If it needs an answer: bazhen agents send {from} \"<answer>\"\n\n\
         Its message{to}, each line quoted:\n{}",
        quote_note(mail.body)
    )
}
