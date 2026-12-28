//! What Bazhen decides about agents, their mail, tasks and presets without touching the world: the
//! lifecycle machines, the commands an agent is offered, how mail is labelled, which preset files
//! resolve, what a preset file's text defines, and what of a text shows. It does no I/O, so the
//! daemon and its tests share one answer.

pub mod agent;
pub mod attention;
pub mod cost;
pub mod machine;
pub mod mail;
pub mod presets;
pub mod server;
pub mod task;
pub mod text;
