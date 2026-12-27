//! The models opencode offers, as its own command lists them.

use std::path::Path;

use crate::models::{ASKED_WITHIN, Offered, listed};
use crate::{LaunchError, Model, RunPort};

/// Never without `--standalone`: the command would then start the person's own background service,
/// or ask it.
const ASK: [&str; 3] = ["opencode", "models", "--standalone"];

/// The list, asked for under the lock at `lock` that opencode's servers start under: on a new home
/// this makes its database too.
pub(super) async fn list(run: &dyn RunPort, lock: &str) -> Result<Vec<Model>, LaunchError> {
    let failed =
        |why: &str| LaunchError::Unavailable(format!("opencode didn't list its models: {why}"));
    let held = bazhen_opencode::claim(Path::new(lock))
        .map_err(|err| failed(&format!("cannot lock {lock}: {err}")))?
        .ok_or_else(|| failed("another opencode is starting; ask again in a moment"))?;
    let ran = run
        .run_holding(&ASK.map(str::to_owned), held, ASKED_WITHIN)
        .await
        .map_err(|err| failed(&err.message))?;
    match ran.code {
        Some(0) => Ok(read(&ran.stdout)),
        Some(code) => Err(failed(&format!("it exited with {code}"))),
        None => Err(failed("a signal ended it")),
    }
}

/// The models `printed` names, one `<provider>/<id>` a line.
fn read(printed: &str) -> Vec<Model> {
    listed(
        printed
            .lines()
            .map(str::trim)
            .filter(|line| bazhen_opencode::Model::parse(line).is_some())
            .map(|id| Offered {
                id,
                name: None,
                description: None,
            }),
    )
}
