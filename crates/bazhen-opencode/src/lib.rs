//! The first process of an opencode agent's terminal: it runs an opencode server for that agent
//! alone, opens the agent's session on it, and shows opencode's screen. The server ends with it,
//! as its input closes; nothing is sent a signal.
//!
//! Or it opens a session on a server elsewhere ([`join`]), which a launcher's own command finds. That
//! server is others' too: only the agent's own session is made, read and shown there, and it goes on
//! when this ends.
//!
//! It is a crate of its own so the program that runs it for each agent builds no async runtime or
//! HTTP stack, and so its reading of what opencode answers can be fuzzed.

mod afar;
mod answers;
mod api;
mod children;
mod door;
mod events;
mod find;
mod gate;
mod joined;
mod kin;
mod look;
mod mail;
mod models;
mod plain;
mod plan;
mod report;
mod screen;
mod server;
mod session;
mod skills;
mod state;
mod usage;
mod version;

use std::fmt;
use std::io;
use std::process::{Command, ExitStatus};
use std::sync::Arc;

pub use afar::{has, instruct, lending_path, started_by, takes_folder, uninstruct};
pub use answers::TAKES_ANSWERS;
pub use api::{ApiError, answer};
pub use door::{CHANGES, Folders, goes_straight, makes_terminal, passed_on};
pub use events::{is_id, session_in};
pub use find::{Found, connect, found_in};
pub use joined::{Join, JoinError, join};
pub use look::{Ask, Looked, REACHED, Seen, look, why_not};
pub use models::{Offered, models};
pub use plan::{Effect, Model, Plan, Rule};
use report::Hook;
use server::Server;
pub use server::address_in;
pub use version::fits;

/// Why an agent's opencode didn't start.
#[derive(Debug)]
pub enum StartError {
    /// The lock that keeps two servers from making one database at once couldn't be taken.
    Lock { path: String, source: io::Error },
    /// Another start held the lock for as long as this one may wait.
    Busy,
    /// No password could be made.
    Password(io::Error),
    /// The program couldn't be run.
    Program { program: String, source: io::Error },
    /// The server ended, or said nothing in time, before it said where it listens; with the last
    /// of what it wrote.
    NoServer { said: String },
    /// The server's version isn't one this works with.
    Version(String),
    /// The server didn't answer as asked.
    Api(ApiError),
    /// The session to go on with isn't in this home's opencode.
    NoSession(String),
    /// There is a session of the id a new one was to have.
    Taken(String),
    /// The session holds rules where none were asked for, so it isn't the person's own settings
    /// that stand.
    Unasked,
    /// The server's plugins, which bring its models, never loaded, or it gave no list of them.
    NoModels,
    /// opencode doesn't list the model it was to start on.
    NoModel(Model),
    /// The model it was to start on doesn't take the effort.
    NoEffort { model: Model, effort: String },
    /// The session doesn't hold the rules it was given, so what it may do unasked isn't known.
    Rules,
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lock { path, source } => write!(f, "cannot lock {path}: {source}"),
            Self::Busy => f.write_str(
                "another opencode has been starting for a minute, so this one was not started; \
                 try again",
            ),
            Self::Password(source) => write!(f, "cannot make a password: {source}"),
            Self::Program { program, source } => write!(f, "cannot run {program}: {source}"),
            Self::NoServer { said } if said.is_empty() => {
                f.write_str("opencode's server did not start")
            }
            Self::NoServer { said } => write!(f, "opencode's server did not start:\n{said}"),
            Self::Version(found) => write!(
                f,
                "this is opencode {found}; Bazhen works with opencode 2 from 2.6 on"
            ),
            Self::Api(error) => error.fmt(f),
            Self::NoSession(id) => write!(f, "opencode has no session {id}"),
            Self::Taken(id) => write!(f, "opencode has a session {id} already"),
            Self::Unasked => f.write_str(
                "this opencode session has permission rules it was not given here, so it was not \
                 started",
            ),
            Self::NoModels => f.write_str("opencode did not list its models"),
            Self::NoModel(model) => write!(
                f,
                "opencode has no model {model}; `opencode models` lists those it has"
            ),
            Self::NoEffort { model, effort } => {
                write!(f, "opencode's {model} takes no effort {effort}")
            }
            Self::Rules => f.write_str(
                "opencode did not keep the permission rules it was given, so it was not started",
            ),
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Lock { source, .. } | Self::Password(source) | Self::Program { source, .. } => {
                Some(source)
            }
            Self::Api(error) => Some(error),
            Self::Busy
            | Self::NoServer { .. }
            | Self::Version(_)
            | Self::NoSession(_)
            | Self::Taken(_)
            | Self::Unasked
            | Self::NoModels
            | Self::NoModel(_)
            | Self::NoEffort { .. }
            | Self::Rules => None,
        }
    }
}

impl From<ApiError> for StartError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

/// Runs the agent's opencode until its screen ends, and says how that ended. `tell` is given a
/// line for the person when the start takes a while.
///
/// # Errors
///
/// [`StartError`] when the screen was never shown.
pub fn run(plan: &Plan, tell: &mut dyn FnMut(&str)) -> Result<ExitStatus, StartError> {
    let settings = plan.skills.as_deref().and_then(skills::settings);
    let server = Server::start(&plan.program, &plan.lock, settings.as_deref(), tell)?;
    let api = Arc::new(server.api());
    version::check(&api)?;
    models::check(plan, &api)?;
    session::open(&api, plan)?;
    let hook = plan.hook.as_deref().map(Hook::new);
    let lack = hook.map(|hook| {
        report::opened(hook.clone(), &plan.session);
        state::follow(&api, &hook, &plan.session)
    });
    screen::follow(&api, plan, move |sessions| {
        if let Some(lack) = &lack {
            lack(sessions);
        }
    });
    let mut screen = server.with_password(Command::new(&plan.program));
    screen.args(["--server", server.address(), "--session", &plan.session]);
    children::start(&mut screen)
        .and_then(|mut screen| screen.wait())
        .map_err(|source| StartError::Program {
            program: plan.program.clone(),
            source,
        })
}
