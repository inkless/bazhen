//! Lines of the texts Bazhen ships for its agents, as the crate that holds them gives them: a test that
//! looks for one in what a model was sent goes on holding when the text is worded anew.

use bazhen_protocol::presets::FOLDER;
use bazhen_work_config::{Config, reminders};

/// How `text` begins: its first line, up to what JSON would write otherwise, as a request's body is JSON.
fn start_of(text: &str) -> String {
    let start = text.split(['\n', '"', '\\']).next();
    start.unwrap_or(text).to_owned()
}

/// How what every agent but a Minimal one is told begins.
pub(crate) fn fleet_line() -> String {
    start_of(&Config::new(None).current().shared())
}

/// How what a Minimal agent is told in its place begins.
pub(crate) fn minimal_line() -> String {
    start_of(&Config::new(None).current().minimal())
}

/// How the line that names the agent's shared folder starts, up to the first letter of its path.
pub(crate) fn folder_line() -> String {
    let told = Config::new(None).current().shared();
    let before = told.split(FOLDER).next().unwrap_or(&told);
    format!("{}/", before.rsplit('\n').next().unwrap_or(before))
}

/// How the reminder for a memory that is nearly full begins.
pub(crate) fn nearly_full() -> String {
    start_of(reminders::NEARLY_FULL)
}

/// How the reminder for a memory that was shortened begins.
pub(crate) fn shortened() -> String {
    start_of(reminders::SHORTENED)
}
