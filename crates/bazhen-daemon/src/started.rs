//! What `bazhen restart` asks before it stops anything. Of the daemon that runs: what it was started
//! with, so that it gets the same home and settings again, whatever the terminal has. Of the program
//! that is to take over: whether it can go on with what is here.

use std::path::Path;

use axum::extract::State;
use bazhen_client::paths::Paths;
use bazhen_holder_proto::PROTOCOL_VERSION;
use bazhen_install::lasting::lasting;
use bazhen_protocol::daemon::{DaemonStarted, DatabaseFit, Fits};
use bazhen_protocol::record::Record;

use bazhen_store::Fit;

use crate::layer::Layer;
use crate::routes::Shared;

/// The variables that are told, and no other: where the home is, how Bazhen itself is set, and where
/// its socket and its passing files go. An agent may ask, so none may hold a secret.
const TOLD: [&str; 11] = [
    "BAZHEN_HOME",
    "BAZHEN_NOTEBOOK",
    "BAZHEN_PORT",
    "BAZHEN_EXTERNAL_ORIGINS",
    "BAZHEN_CLAUDE_PERMISSION_MODE",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "TMPDIR",
];

/// What the daemon whose program is `program` was started with, its variables read by `variable`. Read
/// at its start, as only then is the path sure to lead to this very program.
pub(crate) fn started(
    program: Option<&Path>,
    variable: impl Fn(&str) -> Option<String>,
) -> DaemonStarted {
    let settings = TOLD
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), variable(name)?)));
    DaemonStarted {
        program: program.map(|program| lasting(program).to_string_lossy().into_owned()),
        settings: Record::new(settings.collect()),
    }
}

pub(crate) async fn told(State(shared): State<Shared>) -> axum::Json<DaemonStarted> {
    axum::Json(shared.started.as_ref().clone())
}

/// Whether this build, of `version` and with `layers`, can go on with what is at `paths`, in the line
/// that says it.
pub(crate) fn fits(paths: &Paths, version: &str, layers: &[Layer]) -> Result<String, String> {
    let path = crate::serve::database_in(paths);
    let segments: Vec<_> = layers.iter().map(Layer::segment).collect();
    let database = match bazhen_store::fit(&path, &segments) {
        Ok(Fit::New) => DatabaseFit::New,
        Ok(Fit::Opens) => DatabaseFit::Opens,
        Ok(Fit::Changes) => DatabaseFit::Changes,
        Ok(Fit::TooNew) => DatabaseFit::TooNew,
        Err(why) => return Err(format!("{} can't be read: {why}", path.display())),
    };
    let fits = Fits {
        version: version.to_owned(),
        holder: vec![PROTOCOL_VERSION.to_owned()],
        database,
    };
    serde_json::to_string(&fits).map_err(|why| why.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_eleven_variables_it_has_and_asks_for_no_other() {
        let asked = std::cell::RefCell::new(Vec::new());
        let said = started(None, |name| {
            asked.borrow_mut().push(name.to_owned());
            (name != "BAZHEN_PORT").then(|| format!("its {name}"))
        });
        let eleven = [
            "BAZHEN_HOME",
            "BAZHEN_NOTEBOOK",
            "BAZHEN_PORT",
            "BAZHEN_EXTERNAL_ORIGINS",
            "BAZHEN_CLAUDE_PERMISSION_MODE",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
            "XDG_RUNTIME_DIR",
            "TMPDIR",
        ];
        assert_eq!(asked.into_inner(), eleven);
        let has = eleven.iter().filter(|name| **name != "BAZHEN_PORT");
        let has: Vec<_> = has
            .map(|name| ((*name).to_owned(), format!("its {name}")))
            .collect();
        assert_eq!((said.program, said.settings.entries()), (None, &*has));
    }
}
