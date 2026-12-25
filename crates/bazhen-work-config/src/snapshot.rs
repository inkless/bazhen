//! The configuration in force at one read: the roles, the prompts, and what was wrong with the
//! files, and the text each prompt composes.

use bazhen_core::roles::RoleBook;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::{RoleDefinition, RoleProblem};
use bazhen_protocol::text::{literal, quote_note};

use crate::template::Template;

/// What a launch's text holds where its agent's folder goes, for the daemon to put it there.
const FOLDER: &str = "{{folder}}";

pub struct Snapshot {
    pub(crate) book: RoleBook,
    pub(crate) problems: Vec<RoleProblem>,
    pub(crate) notices: Vec<RoleProblem>,
    pub(crate) fleet: Template,
    pub(crate) role: Template,
    pub(crate) role_mail: Template,
    pub(crate) agent_mail: Template,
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
            .field("agent_mail", &self.agent_mail)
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
    /// role no file defines now and that wasn't renamed. It holds [`FOLDER`] where the agent's folder
    /// goes, which only its launch knows.
    #[must_use]
    pub fn launch_prompt(&self, role: Option<&Role>) -> String {
        let fleet = self.fleet.render(&[("folder", FOLDER)]);
        match role.and_then(|role| self.book.held(role)) {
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

    /// What an agent is sent when another sends it `mail`. Each line of the sender's words is
    /// quoted, and its folder is one quoted value, before a template places them, so no template
    /// lets what an agent wrote pass for Bazhen's own words.
    #[must_use]
    pub fn agent_mail(&self, mail: &AgentMail<'_>) -> String {
        let AgentMail {
            from,
            name,
            harness,
            cwd,
            to,
            body,
        } = *mail;
        let cwd = literal(cwd);
        let sender = if name.is_empty() {
            format!("agent {from} ({harness}, {cwd})")
        } else {
            format!("{name} ({from}, {harness}, {cwd})")
        };
        let to = to.map_or_else(String::new, |to| format!(" {to}"));
        self.agent_mail.render(&[
            ("sender", &sender),
            ("from", from),
            ("to", &to),
            ("message", &quote_note(body)),
        ])
    }
}

/// One agent's message to another: who sent it, whom else it was said to, and its words.
#[derive(Clone, Copy)]
pub struct AgentMail<'a> {
    /// The sender's id.
    pub from: &'a str,
    /// The sender's name; empty for an agent from before agents had names.
    pub name: &'a str,
    pub harness: &'a str,
    /// The folder the sender was started in.
    pub cwd: &'a str,
    /// Whom else it was said to, as Bazhen names them, for a message said to several.
    pub to: Option<&'a str>,
    pub body: &'a str,
}

/// Its words are the sender's, and its folder may name what a person typed: it shows the sender
/// and how long the words are.
impl std::fmt::Debug for AgentMail<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentMail")
            .field("from", &self.from)
            .field("harness", &self.harness)
            .field("to", &self.to.is_some())
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}
