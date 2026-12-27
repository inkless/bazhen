//! The models opencode offers, as its server names them.
//!
//! opencode's `models` command isn't asked: it gives its server's plugins five seconds to load, and
//! then prints what is there, with no word that it isn't the whole. On a busy computer they take
//! longer, and the person's own models are missing.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::api::{Api, ApiError};
use crate::server::Server;
use crate::{Plan, StartError, version};

/// How long a server's plugins may take to load: several times the 11 seconds they took beside
/// seven other opencodes on two processors.
const LOADED: Duration = Duration::from_secs(60);

const PAUSE: Duration = Duration::from_millis(25);

/// The models `program` offers, each as `<provider>/<id>`, by name, asked of a server that is
/// started for this under the lock at `lock`, and ends with it.
///
/// # Errors
///
/// [`StartError`] when the server doesn't start, isn't one this works with, or names no models.
pub fn models(program: &str, lock: &str) -> Result<Vec<String>, StartError> {
    let server = Server::start(program, lock, &mut |_| {})?;
    let api = server.api();
    version::check(&api)?;
    offered(&api)
}

/// Refuses a model the agent's server doesn't offer: opencode takes any name for a session, and
/// fails only at the first turn.
pub(crate) fn check(plan: &Plan, api: &Api) -> Result<(), StartError> {
    match &plan.model {
        Some(model) if !offered(api)?.contains(&model.to_string()) => {
            Err(StartError::NoModel(model.clone()))
        }
        _ => Ok(()),
    }
}

fn offered(api: &Api) -> Result<Vec<String>, StartError> {
    loaded(LOADED, || api.get("/api/plugin"))?;
    let models = api.get("/api/model")?;
    let models = models.get("data").and_then(Value::as_array);
    let mut names: Vec<String> = models
        .ok_or(StartError::NoModels)?
        .iter()
        .filter_map(|model| {
            let part = |name| model.get(name).and_then(Value::as_str);
            Some(format!("{}/{}", part("providerID")?, part("id")?))
        })
        .collect();
    names.sort_unstable();
    Ok(names)
}

/// Waits until `plugins` answers with some. opencode lists none until all are loaded.
fn loaded(
    within: Duration,
    mut plugins: impl FnMut() -> Result<Value, ApiError>,
) -> Result<(), StartError> {
    let began = Instant::now();
    loop {
        let now = plugins()?;
        let some = now.get("data").and_then(Value::as_array);
        if some.is_some_and(|all| !all.is_empty()) {
            return Ok(());
        }
        if began.elapsed() >= within {
            return Err(StartError::NoModels);
        }
        thread::sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn waits_for_plugins_no_longer_than_it_may() {
        let mut asked = 0;
        let never = loaded(Duration::from_millis(60), || {
            asked += 1;
            Ok(json!({ "data": [] }))
        });
        assert!(matches!(never, Err(StartError::NoModels)), "{never:?}");
        assert!(asked > 1, "it was asked once");
    }
}
