//! Requests to a daemon over its socket, as the CLI makes them, and its stop.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use bazhen_client::framing::{body, split_head, status};
use bazhen_client::{Caller, Limits, Method};

use crate::{Error, socket_of};

/// Longer than any one request takes a daemon under test.
const CALL_WITHIN: Duration = Duration::from_secs(10);

/// A daemon with agents still running takes a while to stop: past this, it has hung.
const STOP_WITHIN: Duration = Duration::from_secs(15);

const LIMITS: Limits = Limits {
    head: 16 << 10,
    body: 16 << 20,
    chunked: true,
};

/// One request over the socket of the daemon on `home`, as `caller`; answers the response's body.
///
/// # Errors
///
/// When nothing answers, the exchange breaks, or the daemon answers other than with a success.
pub fn call(
    home: &Path,
    method: Method,
    path: &str,
    request: &[u8],
    caller: &Caller,
) -> Result<Vec<u8>, Error> {
    let response = bazhen_client::exchange(
        &socket_of(home),
        method,
        path,
        request,
        caller,
        LIMITS,
        CALL_WITHIN,
    )?;
    let code = split_head(&response).and_then(|(head, _)| status(head));
    let answer = body(&response, LIMITS).unwrap_or_default();
    match code {
        Some(200..=299) => Ok(answer),
        _ => Err(Error::Failed(format!(
            "{path} answered {}: {}",
            code.map_or_else(|| "garbled".to_owned(), |c| c.to_string()),
            String::from_utf8_lossy(&answer)
        ))),
    }
}

/// Whether anything accepts a connection on the daemon's socket under `home`.
pub fn answers(home: &Path) -> bool {
    UnixStream::connect(socket_of(home)).is_ok()
}

/// Stops the daemon on `home` as `bazhen stop` does, over its socket, and returns once it no
/// longer answers; at once if none does.
///
/// # Errors
///
/// When the daemon refuses the stop, or still answers fifteen seconds after taking it.
pub fn stop(home: &Path) -> Result<(), Error> {
    if !answers(home) {
        return Ok(());
    }
    call(
        home,
        Method::Post,
        "/v1/daemon/stop",
        b"",
        &Caller::default(),
    )?;
    let asked = Instant::now();
    while asked.elapsed() < STOP_WITHIN {
        if !answers(home) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(Error::Failed(format!(
        "the daemon on {} still answers {STOP_WITHIN:?} after it was asked to stop",
        home.display()
    )))
}

/// Stops the daemon on each home, each tried whatever an earlier one did; its holders run on.
///
/// # Errors
///
/// Once every daemon has been tried, naming each that is still running.
pub fn stop_each(homes: &[&Path]) -> Result<(), Error> {
    all_of(homes.iter().map(|home| stop(home)), "a daemon still runs")
}

/// Stops the daemon on each home, then closes every holder under each: a daemon left running
/// would go on starting terminals in a home being closed. Every step is tried whatever an earlier
/// one did.
///
/// # Errors
///
/// Once every step has been tried, naming each that left something running.
pub fn teardown(homes: &[&Path]) -> Result<(), Error> {
    let stops = homes.iter().map(|home| stop(home));
    let closes = homes
        .iter()
        .map(|home| crate::holders::close_holders_under(home));
    all_of(stops.chain(closes), "teardown left something running")
}

/// Every step's failure, said once all of them have run, after `what`.
fn all_of(steps: impl IntoIterator<Item = Result<(), Error>>, what: &str) -> Result<(), Error> {
    let failed: Vec<String> = steps
        .into_iter()
        .filter_map(Result::err)
        .map(|e| e.to_string())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(Error::Failed(format!("{what}: {}", failed.join("; "))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_names_every_failure_after_what_failed_and_passes_when_none_did() {
        assert!(all_of([Ok(()), Ok(())], "steps failed").is_ok());
        let said = all_of(
            [
                Err(Error::Failed("one".to_owned())),
                Ok(()),
                Err(Error::Failed("two".to_owned())),
            ],
            "steps failed",
        )
        .unwrap_err()
        .to_string();
        assert_eq!(said, "steps failed: one; two");
    }

    #[test]
    fn stopping_homes_no_daemon_answers_on_is_done_at_once() {
        let nowhere = std::env::temp_dir().join("bazhen-testkit-no-daemon-here");
        let begun = Instant::now();
        stop_each(&[&nowhere, &nowhere.join("nor-here")]).unwrap();
        assert!(begun.elapsed() < STOP_WITHIN);
    }
}
