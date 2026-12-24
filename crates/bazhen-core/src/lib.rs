//! What Bazhen decides about agents, their mail, tasks and roles without touching the world: the
//! lifecycle machines, the commands an agent is offered, how mail is labelled, which role files
//! resolve, and what a role file's text defines. It does no I/O, so the daemon and its tests share
//! one answer.

pub mod agent;
pub mod attention;
pub mod cost;
pub mod machine;
pub mod mail;
pub mod roles;
pub mod server;
pub mod task;
