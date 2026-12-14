//! The roles in force and the prompts agents are told, as the one layer that gives them reads them
//! from the config folder. The core reads no role file and words no prompt: it takes the book and
//! the text as they are given, until the work layer launches agents and runs the task commands
//! itself.

use std::collections::HashMap;
use std::sync::Arc;

use bazhen_core::roles::RoleBook;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::{RoleDefinition, RoleProblem, RolesResponse};

/// What reads the roles in force now: answering the same until a file changes.
pub type ReadNow = Arc<dyn Fn() -> Arc<RolesNow> + Send + Sync>;

/// What words the message an agent is sent when given a role it wasn't launched in, by the id of
/// the task it holds the role on.
pub type Mailer = Box<dyn Fn(&str, &RoleDefinition) -> String + Send + Sync>;

/// The roles in force at a read, the files skipped, and the prompts an agent is told: what a
/// layer gives the core through [`crate::layer::Layer::roles`], already composed, so the core
/// reads no role file and words no prompt of its own.
pub struct RolesNow {
    pub book: RoleBook,
    pub problems: Vec<RoleProblem>,
    /// Each file taken as written that a human may not have meant to write so.
    pub notices: Vec<RoleProblem>,
    /// What an agent launched in no role is told, or in a role no file defines now.
    pub alone: String,
    /// What an agent launched in each role the book has is told.
    pub launch: HashMap<Role, String>,
    /// What an agent given a role it wasn't launched in is sent first, as a message of its own.
    pub mail: Mailer,
}

/// Its prompts are what agents are told: it shows the roles and the problems, and only how long
/// each prompt is.
impl std::fmt::Debug for RolesNow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RolesNow")
            .field("book", &self.book)
            .field("problems", &self.problems)
            .field("notices", &self.notices)
            .field("alone", &self.alone.len())
            .field("launch", &self.launch.len())
            .finish_non_exhaustive()
    }
}

impl RolesNow {
    pub(crate) fn response(&self) -> RolesResponse {
        RolesResponse {
            roles: self.book.roles().to_vec(),
            problems: self.problems.clone(),
            notices: self.notices.clone(),
        }
    }

    /// The prompt an agent launched in `role` starts with now.
    pub(crate) fn launch_prompt(&self, role: Option<&Role>) -> &str {
        role.and_then(|role| self.launch.get(role))
            .unwrap_or(&self.alone)
    }
}

/// Where the core reads the roles in force from: the layer's reader, or none.
pub(crate) struct Roles {
    read: ReadNow,
    /// The thread each read ran on.
    #[cfg(test)]
    pub(crate) read_on: std::sync::Mutex<Vec<std::thread::ThreadId>>,
}

impl std::fmt::Debug for Roles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Roles").finish_non_exhaustive()
    }
}

impl Roles {
    /// The roles `read` answers.
    pub(crate) fn read_by(read: ReadNow) -> Self {
        Self {
            read,
            #[cfg(test)]
            read_on: std::sync::Mutex::default(),
        }
    }

    /// No roles, and nothing an agent is told, for a daemon no layer gives them to.
    pub(crate) fn none() -> Self {
        let none = Arc::new(RolesNow {
            book: RoleBook::new(Vec::new()),
            problems: Vec::new(),
            notices: Vec::new(),
            alone: String::new(),
            launch: HashMap::new(),
            mail: Box::new(|_, _| String::new()),
        });
        Self::read_by(Arc::new(move || Arc::clone(&none)))
    }

    /// The roles in force now.
    pub(crate) fn current(&self) -> Arc<RolesNow> {
        #[cfg(test)]
        self.read_on
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(std::thread::current().id());
        (self.read)()
    }
}
