//! The work layer's configuration: the files in Bazhen's config folder that say which presets there
//! are and what agents are told, with Bazhen's own shipped as the same files. Each is checked when
//! read, and nothing in one runs: a prompt is text with placeholders, and a preset is settings and a
//! prompt. It reads files and nothing else, so the work layer and its tests share one answer.

mod builtin;
pub mod preset_file;
pub mod presets;
mod reader;
pub mod reminders;
pub mod skills;
mod snapshot;
mod template;
mod yaml;

pub use reader::Config;
pub use snapshot::{AgentMail, MailPlace, Snapshot};
pub use template::{Kind, Refused, Template};

#[cfg(test)]
mod test_log;
#[cfg(test)]
mod tests;
