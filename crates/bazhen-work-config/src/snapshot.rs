//! The configuration in force at one read: the roles, the prompts, and what was wrong with the
//! files, and the text each prompt composes.

use bazhen_core::roles::RoleBook;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::{RoleDefinition, RoleProblem};

use crate::template::Template;

pub struct Snapshot {
    pub(crate) book: RoleBook,
    pub(crate) problems: Vec<RoleProblem>,
    pub(crate) notices: Vec<RoleProblem>,
    pub(crate) fleet: Template,
    pub(crate) role: Template,
    pub(crate) role_mail: Template,
}

/// Its prompts are what agents are told: it shows the roles and the files' problems, and only how
/// long each prompt is.
impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("book", &self.book)
            .field("problems", &self.problems)
            .field("notices", &self.notices)
            .field("fleet", &self.fleet)
            .field("role", &self.role)
            .field("role_mail", &self.role_mail)
            .finish()
    }
}

impl Snapshot {
    /// The roles in force.
    #[must_use]
    pub const fn book(&self) -> &RoleBook {
        &self.book
    }

    /// Each file whose text wasn't taken, and why.
    #[must_use]
    pub fn problems(&self) -> &[RoleProblem] {
        &self.problems
    }

    /// Each file taken as written that a human may not have meant to write so.
    #[must_use]
    pub fn notices(&self) -> &[RoleProblem] {
        &self.notices
    }

    /// The prompt an agent launched in `role` starts with: the fleet's alone for none, or for a
    /// role no file defines now.
    #[must_use]
    pub fn launch_prompt(&self, role: Option<&Role>) -> String {
        let fleet = self.fleet.render(&[]);
        match role.and_then(|role| self.book.get(role)) {
            None => fleet,
            Some(definition) => self.role.render(&[
                ("fleet", &fleet),
                ("title", &definition.title),
                ("prompt", &definition.prompt),
            ]),
        }
    }

    /// What an agent given `role` on the task `task` names, a role it wasn't launched in, is sent
    /// first, as a message of its own.
    #[must_use]
    pub fn role_mail(&self, task: &str, role: &RoleDefinition) -> String {
        self.role_mail.render(&[
            ("task", task),
            ("title", &role.title),
            ("prompt", &role.prompt),
        ])
    }
}
