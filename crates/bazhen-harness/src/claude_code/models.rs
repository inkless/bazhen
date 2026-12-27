//! The models Claude Code offers, as its CLI answers a client's first request.

use crate::js::Js;
use crate::models::{ASKED_WITHIN, Offered, listed};
use crate::{LaunchError, Model, RunPort};

/// Claude Code with no terminal, taking requests on its stdin. It is sent no message, so it starts
/// no turn, and it exits once its stdin ends. The user's own settings can narrow the models, so
/// they are read, and no project's; hooks among them would run, so they are switched off. It
/// starts no MCP server and saves no session.
const ASK: [&str; 13] = [
    "claude",
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--safe-mode",
    "--no-session-persistence",
    "--setting-sources",
    "user",
    "--settings",
    r#"{"disableAllHooks":true}"#,
];

const INITIALIZE: &str = concat!(
    r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#,
    "\n"
);

/// The most it may print: its answer lists the user's commands and agents too, about 50 KB for
/// 15 models and a few plugins.
const ANSWER_MAX: usize = 1024 * 1024;

/// The entry that means naming no model, which a launch says by naming none.
const DEFAULT: &str = "default";

pub(super) async fn list(run: &dyn RunPort) -> Result<Vec<Model>, LaunchError> {
    let failed =
        |why: &str| LaunchError::Unavailable(format!("Claude Code didn't list its models: {why}"));
    let ran = run
        .run_fed(
            &ASK.map(str::to_owned),
            INITIALIZE,
            ANSWER_MAX,
            ASKED_WITHIN,
        )
        .await
        .map_err(|err| failed(&err.message))?;
    // What a run that failed printed may be only part of its answer.
    match ran.code {
        Some(0) => {}
        Some(code) => return Err(failed(&format!("it exited with {code}"))),
        None => return Err(failed("a signal ended it")),
    }
    read(&ran.stdout).ok_or_else(|| failed("its answer can't be read"))
}

/// The models of the answer among the lines it printed; none without one.
fn read(printed: &str) -> Option<Vec<Model>> {
    printed.lines().find_map(|line| {
        let line = Js::parse(line.as_bytes())?;
        if line.field("type")?.as_str() != Some("control_response") {
            return None;
        }
        let Js::Array(models) = line.field("response")?.field("response")?.field("models")? else {
            return None;
        };
        Some(listed(models.iter().filter_map(|model| {
            let id = model.field("value")?.as_str()?;
            (id != DEFAULT).then(|| Offered {
                id,
                name: model.field("displayName").and_then(Js::as_str),
                description: model.field("description").and_then(Js::as_str),
                efforts: match model.field("supportedEffortLevels") {
                    Some(Js::Array(levels)) => levels.iter().filter_map(Js::as_str).collect(),
                    _ => Vec::new(),
                },
            })
        })))
    })
}
