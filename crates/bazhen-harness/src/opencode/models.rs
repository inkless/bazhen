//! The models opencode offers, as `bazhen opencode models` lists them.

use std::time::Duration;

use crate::models::{Offered, listed};
use crate::{LaunchError, Model, RunPort};

/// How long the list may take: twice the longest it took beside seven other opencodes on two
/// processors. It starts a whole opencode server, which is a second of work on a computer at rest.
pub(super) const ASKED_WITHIN: Duration = Duration::from_secs(30);

/// The list, asked through `cli`, the `bazhen` that is the starter, of a server of `program` that
/// starts under the lock at `lock`, as the agents' do: on a new home it makes the database too.
pub(super) async fn list(
    run: &dyn RunPort,
    cli: String,
    program: &str,
    lock: &str,
) -> Result<Vec<Model>, LaunchError> {
    let failed =
        |why: &str| LaunchError::Unavailable(format!("opencode didn't list its models: {why}"));
    let words = ["opencode", "models", program, lock].map(str::to_owned);
    let argv: Vec<String> = std::iter::once(cli).chain(words).collect();
    let ran = run
        .run(&argv, ASKED_WITHIN)
        .await
        .map_err(|err| failed(&err.message))?;
    match (ran.code, ran.stderr.trim()) {
        (Some(0), _) => Ok(read(&ran.stdout)),
        (Some(code), "") => Err(failed(&format!("it exited with {code}"))),
        (Some(_), why) => Err(failed(why)),
        (None, _) => Err(failed("a signal ended it")),
    }
}

/// The models `printed` names, one `<provider>/<id>` a line, each effort it takes after a tab.
fn read(printed: &str) -> Vec<Model> {
    listed(printed.lines().filter_map(|line| {
        let mut words = line.trim().split('\t');
        let id = words.next()?;
        bazhen_opencode::Model::parse(id)?;
        Some(Offered {
            id,
            name: None,
            description: None,
            efforts: words.collect(),
        })
    }))
}
