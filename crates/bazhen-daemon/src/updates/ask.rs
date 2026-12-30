//! The daemon's way to ask GitHub for `latest.json`: `bazhen-install` says what curl is asked and what
//! its answer means, and here it is run as the daemon runs a program, without holding anything up.

use std::io;
use std::time::Duration;

use bazhen_host_guard::{Ended, Ran, run_fed};
use bazhen_install::release::{Asking, Got, NOT_GIVEN, Source, Unheard};
use bazhen_protocol::latest::Latest;

use crate::commands::Commands;

/// How much later a curl that doesn't keep to its time is ended.
const LATE: Duration = Duration::from_secs(5);

/// Asks `source` for the file, by the `curl` that `commands` finds, and reads it.
pub(super) async fn ask(source: &Source, commands: &Commands) -> Result<Latest, Unheard> {
    let mut asking = source.latest();
    loop {
        let ran = request(&asking, commands).await?;
        let code = code(&ran)?;
        match asking.answer(code, &ran.text().1)? {
            Got::File => return Latest::read(ran.stdout()).map_err(Unheard::Unusable),
            Got::SentOn => {}
        }
    }
}

async fn request(asking: &Asking, commands: &Commands) -> Result<Ran, Unheard> {
    let command = commands.command(&asking.argv());
    let mut command = command.map_err(|_| Unheard::NotRun)?;
    for name in NOT_GIVEN {
        command.env_remove(name);
    }
    // One byte more than the most, so that a longer file shows.
    let most = usize::try_from(asking.most()).unwrap_or(usize::MAX);
    let ran = run_fed(command, &[], most.saturating_add(1), asking.within() + LATE).await;
    ran.map_err(|_| Unheard::NotRun)
}

/// The code that `ran`, curl's run, ended with; none where a signal ended it.
fn code(ran: &Ran) -> Result<Option<i32>, Unheard> {
    match &ran.ended {
        Ended::Exited(status) => Ok(status.code()),
        Ended::TimedOut => Err(Unheard::TooSlow),
        Ended::Unstarted(err) if err.kind() == io::ErrorKind::NotFound => Err(Unheard::NoCurl),
        Ended::Unstarted(_) | Ended::Unwaited(_) => Err(Unheard::NotRun),
    }
}

#[cfg(test)]
pub(crate) mod tests;
