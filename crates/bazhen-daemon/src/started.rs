//! What this daemon was started with, for `bazhen restart`, which starts it again with the same home and
//! settings, whatever the terminal has.

use std::path::Path;

use axum::extract::State;
use bazhen_install::lasting::lasting;
use bazhen_protocol::daemon::{DaemonStarted, STARTED_WITH};
use bazhen_protocol::record::Record;

use crate::routes::Shared;

/// What the daemon whose program is `program` was started with, its variables read by `variable`. Read
/// at its start, as only then is the path sure to lead to this very program.
pub(crate) fn started(
    program: Option<&Path>,
    variable: impl Fn(&str) -> Option<String>,
) -> DaemonStarted {
    let settings = STARTED_WITH
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), variable(name)?)));
    DaemonStarted {
        program: program.map(|program| lasting(program).to_string_lossy().into_owned()),
        names: STARTED_WITH.map(str::to_owned).to_vec(),
        settings: Record::new(settings.collect()),
    }
}

pub(crate) async fn told(State(shared): State<Shared>) -> axum::Json<DaemonStarted> {
    axum::Json(shared.started.as_ref().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_of_twelve_variables_and_asks_for_no_other() {
        let asked = std::cell::RefCell::new(Vec::new());
        let said = started(None, |name| {
            asked.borrow_mut().push(name.to_owned());
            (name != "BAZHEN_PORT").then(|| format!("its {name}"))
        });
        let twelve = [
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
            "HOME",
        ];
        assert_eq!(
            (asked.into_inner(), &*said.names),
            (
                twelve.map(str::to_owned).to_vec(),
                &twelve.map(str::to_owned)[..]
            )
        );
        let has = twelve.iter().filter(|name| **name != "BAZHEN_PORT");
        let has: Vec<_> = has
            .map(|name| ((*name).to_owned(), format!("its {name}")))
            .collect();
        assert_eq!((said.program, said.settings.entries()), (None, &*has));
    }
}
