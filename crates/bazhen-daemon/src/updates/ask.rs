//! Asking GitHub for `latest.json`, by the system's own `curl`: one small file a day needs no TLS of
//! ours, and the system keeps its curl and its certificates up to date. What it answers is a
//! stranger's: a few kilobytes at most are read, within seconds, and what is said of a failure is in
//! our own words.

use std::io;
use std::time::Duration;

use bazhen_host_guard::{Ended, Ran, run_fed};
use bazhen_protocol::latest::{LATEST_MAX_BYTES, Latest, Unusable};

use crate::commands::Commands;

/// The file of the newest release that isn't a beta, once there is one.
const LATEST: &str = "https://github.com/inkless/bazhen/releases/latest/download/latest.json";
/// How often a request may be sent on to another address. GitHub does it three times: to the newest
/// release, to its file, and to where that is stored.
const SENT_ON: usize = 3;
/// How long curl may take for one request, and, in seconds, for its connection.
const WITHIN: Duration = Duration::from_secs(15);
const CONNECTED_WITHIN: &str = "5";
/// How much later a curl that doesn't keep to that is ended.
const LATE: Duration = Duration::from_secs(5);
/// What bounds an endless answer where curl is too old to stop one by its size.
const RATE: &str = "64K";
/// What curl prints last, on stderr so that stdout is the file alone.
const SAYS: &str = "%{stderr}\n%{http_code} %{redirect_url}";
/// What of the person's environment curl isn't given, for it would write to a file: the keys of its
/// connections, and a log of them. The rest it gets, for their proxy and certificates. `-q` keeps it
/// from their `.curlrc`, and nothing else in an environment adds to a request or to what it prints.
const NOT_GIVEN: [&str; 2] = ["SSLKEYLOGFILE", "QLOGDIR"];

/// Where the file is asked for, by which protocol, and where the request may be sent on to. A daemon
/// has the one of [`Source::github`]; only a test makes another, for a server of its own.
#[derive(Debug, Clone)]
pub(crate) struct Source {
    address: String,
    /// As curl's `--proto` takes it.
    protocol: &'static str,
    may_follow: fn(&str) -> bool,
    within: Duration,
}

/// Why a look heard nothing, as doctor says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(super) enum Failed {
    #[error("Bazhen asks with curl, which isn't there")]
    NoCurl,
    #[error("curl can't be run")]
    NotRun,
    #[error("GitHub couldn't be reached (curl's error {0})")]
    NotReached(i32),
    #[error("it took too long")]
    TooSlow,
    #[error("GitHub doesn't have the file")]
    Gone,
    #[error("GitHub answered with the status {0}")]
    Status(u16),
    #[error("it was sent on to an address that isn't GitHub's")]
    SentAway,
    #[error("it was sent on too often")]
    SentOnTooOften,
    #[error("the file {}", .0.as_str())]
    Unusable(Unusable),
}

/// What came of one request.
#[derive(Debug, PartialEq, Eq)]
enum Got {
    File(Vec<u8>),
    SentOn(String),
}

impl Source {
    /// GitHub, over https alone.
    pub(super) fn github() -> Self {
        Self {
            address: LATEST.to_owned(),
            protocol: "=https",
            may_follow: is_githubs,
            within: WITHIN,
        }
    }

    /// Asks for the file, by the `curl` that `commands` finds, and reads it.
    pub(super) async fn ask(&self, commands: &Commands) -> Result<Latest, Failed> {
        let mut address = self.address.clone();
        for _ in 0..=SENT_ON {
            match self.request(&address, commands).await? {
                Got::File(file) => return Latest::read(&file).map_err(Failed::Unusable),
                Got::SentOn(to) if (self.may_follow)(&to) => address = to,
                Got::SentOn(_) => return Err(Failed::SentAway),
            }
        }
        Err(Failed::SentOnTooOften)
    }

    async fn request(&self, address: &str, commands: &Commands) -> Result<Got, Failed> {
        let most = LATEST_MAX_BYTES.to_string();
        let within = self.within.as_secs().to_string();
        let argv = [
            // First, or it counts for nothing: no `.curlrc`, which could add to the request.
            "curl",
            "-q",
            "--silent",
            "--globoff",
            "--proto",
            self.protocol,
            "--connect-timeout",
            CONNECTED_WITHIN,
            "--max-time",
            &within,
            "--max-filesize",
            &most,
            "--limit-rate",
            RATE,
            // Not even curl's own version.
            "--user-agent",
            "Bazhen",
            "--header",
            "Accept:",
            "--write-out",
            SAYS,
            "--url",
            address,
        ]
        .map(str::to_owned);
        let mut command = commands.command(&argv).map_err(|_| Failed::NotRun)?;
        for name in NOT_GIVEN {
            command.env_remove(name);
        }
        // One byte more than the most, so that a longer file shows.
        let ran = run_fed(command, &[], LATEST_MAX_BYTES + 1, self.within + LATE).await;
        answer(ran.map_err(|_| Failed::NotRun)?)
    }
}

/// What `ran`, curl's run, says. The status goes before how curl ended: an error's page may be longer
/// than the file may be.
fn answer(ran: Ran) -> Result<Got, Failed> {
    let code = match ran.ended {
        Ended::Exited(status) => status.code().ok_or(Failed::NotRun)?,
        Ended::TimedOut => return Err(Failed::TooSlow),
        Ended::Unstarted(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(Failed::NoCurl);
        }
        Ended::Unstarted(_) | Ended::Unwaited(_) => return Err(Failed::NotRun),
    };
    let said = ran.text().1;
    let (status, to) = said
        .rsplit('\n')
        .next()
        .and_then(|last| last.split_once(' '))
        .unwrap_or_default();
    match (status.parse().unwrap_or(0), code) {
        (200, 0) => Ok(Got::File(ran.stdout().to_vec())),
        (300..=399, _) if !to.is_empty() => Ok(Got::SentOn(to.to_owned())),
        (404 | 410, _) => Err(Failed::Gone),
        (0 | 200, 28) => Err(Failed::TooSlow),
        (200, 63) => Err(Failed::Unusable(Unusable::TooBig)),
        (0 | 200, code) => Err(Failed::NotReached(code)),
        (status, _) => Err(Failed::Status(status)),
    }
}

/// Whether `address` is GitHub's own, over https: `github.com`, or a host right under
/// `githubusercontent.com`, where it stores the files of releases.
fn is_githubs(address: &str) -> bool {
    let host = address
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .map(|(host, _)| host);
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    address.bytes().all(|b| b.is_ascii_graphic())
        && host.is_some_and(|host| {
            host == "github.com"
                || host
                    .strip_suffix(".githubusercontent.com")
                    .is_some_and(is_name)
        })
}

#[cfg(test)]
pub(crate) mod tests;
