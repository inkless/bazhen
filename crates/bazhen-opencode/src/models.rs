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

/// A model opencode offers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Offered {
    /// As `<provider>/<id>`.
    pub name: String,
    /// The efforts it takes, in opencode's own order, which calls them its variants.
    pub efforts: Vec<String>,
}

/// The models `program` offers, by name, asked of a server that is
/// started for this under the lock at `lock`, and ends with it.
///
/// # Errors
///
/// [`StartError`] when the server doesn't start, isn't one this works with, or names no models.
pub fn models(program: &str, lock: &str) -> Result<Vec<Offered>, StartError> {
    let server = Server::start(program, lock, &mut |_| {})?;
    let api = server.api();
    version::check(&api)?;
    offered(&api)
}

/// Refuses a model the agent's server doesn't offer, and for a new session an effort that model
/// doesn't take: opencode takes any name for either, and says nothing before the first turn.
pub(crate) fn check(plan: &Plan, api: &Api) -> Result<(), StartError> {
    let Some(model) = &plan.model else {
        return Ok(());
    };
    let name = model.to_string();
    let Some(found) = offered(api)?.into_iter().find(|it| it.name == name) else {
        return Err(StartError::NoModel(model.clone()));
    };
    match &plan.effort {
        // One that is there already keeps the effort it has.
        Some(effort) if !plan.resume && !found.efforts.contains(effort) => {
            Err(StartError::NoEffort {
                model: model.clone(),
                effort: effort.clone(),
            })
        }
        _ => Ok(()),
    }
}

fn offered(api: &Api) -> Result<Vec<Offered>, StartError> {
    loaded(LOADED, || api.get("/api/plugin"))?;
    let models = api.get("/api/model")?;
    let models = models.get("data").and_then(Value::as_array);
    let mut offered: Vec<Offered> = models
        .ok_or(StartError::NoModels)?
        .iter()
        .filter_map(|model| {
            let part = |name| model.get(name).and_then(Value::as_str);
            let variants = model.get("variants").and_then(Value::as_array);
            let efforts = variants.into_iter().flatten();
            Some(Offered {
                name: format!("{}/{}", part("providerID")?, part("id")?),
                efforts: efforts
                    .filter_map(|effort| effort.get("id")?.as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect();
    offered.sort_unstable();
    Ok(offered)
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
