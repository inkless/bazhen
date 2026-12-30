//! A release on GitHub: where its files are, and how the system's own `curl` is asked for one. TLS and
//! certificates are the system's, which keeps them up to date. Whoever asks runs curl their own way,
//! with [`Asking::argv`], and has [`Asking::answer`] say what came of it. What an answer holds is a
//! stranger's: its size and its time are bounded, and what is said of a failure is in our own words.

use std::time::Duration;

use bazhen_protocol::latest::{LATEST_MAX_BYTES, Released, Unusable};

/// Where the releases are. No address is ever taken from what GitHub answers but where it sends a
/// request on to, which [`is_githubs`] holds to its own hosts.
const RELEASES: &str = "https://github.com/inkless/bazhen/releases";
/// How often a request may be sent on to another address. GitHub does it three times: to the newest
/// release, to its file, and to where that is stored.
const SENT_ON: usize = 3;
/// The most bytes of an address it is sent on to. Of what curl prints more is kept, so one that was cut
/// is longer.
const ADDRESS_MAX: usize = 8 * 1024;
/// What curl prints last, on stderr so that stdout is the file alone.
const SAYS: &str = "%{stderr}\n%{http_code} %{redirect_url}";
/// What of the person's environment curl isn't given, for it would write to a file: the keys of its
/// connections, and a log of them. The rest it gets, for their proxy and certificates. `-q` keeps it
/// from their `.curlrc`, and nothing else in an environment adds to a request or to what it prints.
pub const NOT_GIVEN: [&str; 2] = ["SSLKEYLOGFILE", "QLOGDIR"];
/// The file of a release that has the SHA-256 of its archives.
pub const SUMS: &str = "SHA256SUMS";
/// The most bytes [`SUMS`] has.
pub const SUMS_MAX: u64 = 16 * 1024;
/// The most bytes an archive has, six times what one has today.
pub const ARCHIVE_MAX: u64 = 200 * 1024 * 1024;

/// Why curl brought no file, in words for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unheard {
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

/// Where releases are asked for, by which protocol, and where a request may be sent on to. There is
/// only [`Source::github`]; a test makes another, for a server of its own.
#[derive(Debug, Clone)]
pub struct Source {
    pub(crate) releases: String,
    /// The program that asks, found on the `PATH`.
    pub(crate) curl: String,
    /// As curl's `--proto` takes it.
    pub(crate) protocol: &'static str,
    pub(crate) may_follow: fn(&str) -> bool,
    /// How long curl may take for one of the small files.
    pub(crate) within: Duration,
}

impl Source {
    /// GitHub, over https alone.
    pub fn github() -> Self {
        Self {
            releases: RELEASES.to_owned(),
            curl: "curl".to_owned(),
            protocol: "=https",
            may_follow: is_githubs,
            within: Duration::from_secs(15),
        }
    }

    /// A server of a test's own on this computer, at `port`, which may send a request on to itself.
    #[cfg(any(test, feature = "testing"))]
    pub fn here(port: u16, within: Duration) -> Self {
        Self {
            releases: format!("http://127.0.0.1:{port}"),
            protocol: "=http",
            may_follow: |to| to.starts_with("http://127.0.0.1:"),
            within,
            ..Self::github()
        }
    }

    /// To ask for `latest.json`, the file of the newest release that isn't a beta, once there is one.
    pub fn latest(&self) -> Asking {
        let most = u64::try_from(LATEST_MAX_BYTES).unwrap_or(u64::MAX);
        self.asking("latest/download/latest.json", most, Pace::Small)
    }

    /// To ask for the [`SUMS`] of the release `version`.
    pub fn sums(&self, version: Released) -> Asking {
        self.asking(
            &format!("download/v{version}/{SUMS}"),
            SUMS_MAX,
            Pace::Small,
        )
    }

    /// To ask for the archive of the release `version` for `system`.
    pub fn archive(&self, version: Released, system: &str) -> Asking {
        let file = archive_name(version, system);
        self.asking(
            &format!("download/v{version}/{file}"),
            ARCHIVE_MAX,
            Pace::Big,
        )
    }

    fn asking(&self, path: &str, most: u64, pace: Pace) -> Asking {
        Asking {
            curl: self.curl.clone(),
            address: format!("{}/{path}", self.releases),
            protocol: self.protocol,
            may_follow: self.may_follow,
            most,
            pace,
            within: match pace {
                Pace::Small => self.within,
                Pace::Big => Duration::from_mins(15),
            },
            sent_on: 0,
        }
    }
}

/// How long curl may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pace {
    /// A few kilobytes. A rate bounds an endless answer where curl is too old to stop one by its size.
    Small,
    /// An archive: over a slow line too, as long as something comes.
    Big,
}

impl Pace {
    const fn argv(self) -> &'static [&'static str] {
        match self {
            Self::Small => &["--connect-timeout", "5", "--limit-rate", "64K"],
            Self::Big => &[
                "--connect-timeout",
                "15",
                "--speed-limit",
                "1",
                "--speed-time",
                "60",
            ],
        }
    }
}

/// A file that is asked for, one request after another as long as it is sent on.
#[derive(Debug, Clone)]
pub struct Asking {
    curl: String,
    address: String,
    protocol: &'static str,
    may_follow: fn(&str) -> bool,
    most: u64,
    pace: Pace,
    within: Duration,
    sent_on: usize,
}

/// What came of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Got {
    /// The file, on stdout.
    File,
    /// Another address, where [`Asking`] asks next. Stdout counts for nothing.
    SentOn,
}

impl Asking {
    /// The most bytes the file may have. Whoever reads stdout sees to it, as an old curl can't.
    pub const fn most(&self) -> u64 {
        self.most
    }

    /// How long curl may take for one request.
    pub const fn within(&self) -> Duration {
        self.within
    }

    /// The command line that asks, curl's program first. It is run without [`NOT_GIVEN`].
    pub fn argv(&self) -> Vec<String> {
        let (most, within) = (self.most.to_string(), self.within.as_secs().to_string());
        // `-q` comes first, or it counts for nothing: no `.curlrc`, which could add to the request.
        let mut argv = vec![
            self.curl.as_str(),
            "-q",
            "--silent",
            "--globoff",
            "--proto",
            self.protocol,
            "--max-time",
            &within,
            "--max-filesize",
            &most,
            // Not even curl's own version.
            "--user-agent",
            "Bazhen",
            "--header",
            "Accept:",
            "--write-out",
            SAYS,
        ];
        argv.extend(self.pace.argv());
        argv.extend(["--url", &self.address]);
        argv.into_iter().map(str::to_owned).collect()
    }

    /// What curl's exit `code` and what it `said` on stderr mean; no code where a signal ended it. The
    /// status goes before the code: an error's page may be longer than the file may be.
    ///
    /// # Errors
    ///
    /// Why there is no file, an address that isn't GitHub's among it.
    pub fn answer(&mut self, code: Option<i32>, said: &str) -> Result<Got, Unheard> {
        let code = code.ok_or(Unheard::NotRun)?;
        let (status, to) = said
            .rsplit('\n')
            .next()
            .and_then(|last| last.split_once(' '))
            .unwrap_or_default();
        match (status.parse().unwrap_or(0), code) {
            (200, 0) => Ok(Got::File),
            (300..=399, _) if !to.is_empty() => self.sent_on(to),
            (404 | 410, _) => Err(Unheard::Gone),
            (0 | 200, 28) => Err(Unheard::TooSlow),
            (200, 63) => Err(Unheard::Unusable(Unusable::TooBig)),
            (0 | 200, code) => Err(Unheard::NotReached(code)),
            (status, _) => Err(Unheard::Status(status)),
        }
    }

    fn sent_on(&mut self, to: &str) -> Result<Got, Unheard> {
        if to.len() > ADDRESS_MAX || !(self.may_follow)(to) {
            return Err(Unheard::SentAway);
        }
        if self.sent_on == SENT_ON {
            return Err(Unheard::SentOnTooOften);
        }
        self.sent_on += 1;
        to.clone_into(&mut self.address);
        Ok(Got::SentOn)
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

/// The name of the folder in the archive of `version` for `system`, as scripts/release-archive.ts
/// makes it.
pub fn folder_name(version: Released, system: &str) -> String {
    format!("bazhen-{version}-{system}")
}

/// The name of that archive.
pub fn archive_name(version: Released, system: &str) -> String {
    format!("{}.tar.gz", folder_name(version, system))
}

/// This computer's kind of system, as an archive's name has it; none where no release is made for it.
pub fn this_system() -> Option<&'static str> {
    system(std::env::consts::OS, std::env::consts::ARCH)
}

fn system(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Released {
        Released::parse(text).unwrap()
    }

    fn address(asking: &Asking) -> String {
        asking.argv().last().unwrap().clone()
    }

    #[test]
    fn asks_github_for_each_file_at_an_address_made_from_the_version() {
        let github = Source::github();
        let beta = version("0.1.0-beta.1");
        assert_eq!(
            [
                github.latest(),
                github.sums(beta),
                github.archive(version("0.2.0"), "aarch64-apple-darwin")
            ]
            .map(|asking| address(&asking)),
            [
                "https://github.com/inkless/bazhen/releases/latest/download/latest.json",
                "https://github.com/inkless/bazhen/releases/download/v0.1.0-beta.1/SHA256SUMS",
                "https://github.com/inkless/bazhen/releases/download/v0.2.0/bazhen-0.2.0-aarch64-apple-darwin.tar.gz",
            ]
        );
    }

    #[test]
    fn has_curl_ask_over_https_alone_and_bounds_its_size_and_its_time() {
        let github = Source::github();
        let given = |asking: Asking, option: &str| {
            let argv = asking.argv();
            let at = argv.iter().position(|arg| arg == option)?;
            argv.get(at + 1).cloned()
        };
        let archive = || github.archive(version("0.2.0"), "x86_64-unknown-linux-gnu");
        for (option, small, big) in [
            ("--proto", "=https", "=https"),
            ("--max-time", "15", "900"),
            ("--max-filesize", "16384", "209715200"),
        ] {
            assert_eq!(
                [given(github.latest(), option), given(archive(), option)],
                [Some(small.to_owned()), Some(big.to_owned())],
                "{option}"
            );
        }
        // It ends once nothing came for a minute, however slow the line is.
        assert_eq!(given(archive(), "--speed-limit").as_deref(), Some("1"));
        assert_eq!(given(archive(), "--speed-time").as_deref(), Some("60"));
        assert_eq!(archive().argv()[..2], ["curl", "-q"]);
        // An address is one address, whatever brackets are in it.
        assert!(archive().argv().iter().any(|arg| arg == "--globoff"));
    }

    #[test]
    fn follows_three_times_and_to_githubs_own_addresses_alone() {
        let mut asking = Source::github().latest();
        let to = "https://release-assets.githubusercontent.com/github-production/1?sp=r&sig=a%2Fb";
        let said = format!("\n302 {to}");
        for _ in 0..3 {
            assert_eq!(asking.answer(Some(0), &said), Ok(Got::SentOn));
            assert_eq!(address(&asking), to);
        }
        assert_eq!(asking.answer(Some(0), &said), Err(Unheard::SentOnTooOften));
        let mut asking = Source::github().latest();
        let before = address(&asking);
        let start = "https://github.com/";
        let long = |length: usize| format!("\n302 {start}{}", "x".repeat(length - start.len()));
        for away in [
            "\n302 https://evil.example/github.com/x",
            &long(ADDRESS_MAX + 1),
        ] {
            assert_eq!(asking.answer(Some(0), away), Err(Unheard::SentAway));
            assert_eq!(address(&asking), before);
        }
        assert_eq!(asking.answer(Some(0), &long(ADDRESS_MAX)), Ok(Got::SentOn));
    }

    #[test]
    fn takes_only_githubs_own_hosts_for_githubs() {
        for own in [
            "https://github.com/inkless/bazhen/releases/download/v0.3.0/latest.json",
            "https://objects.githubusercontent.com/x",
        ] {
            assert!(is_githubs(own), "{own:?}");
        }
        for other in [
            "http://github.com/x",
            "https://github.com",
            "https://github.com.evil.example/x",
            "https://evil.example/github.com/x",
            "https://github.com@evil.example/x",
            "https://github.com:8443/x",
            "https://github.com?.evil.example/x",
            "https://gist.github.com/x",
            "https://githubusercontent.com/x",
            "https://.githubusercontent.com/x",
            "https://a.b.githubusercontent.com/x",
            "https://evil.example#.githubusercontent.com/x",
            "https://evilgithubusercontent.com/x",
            "https://github.com/a b",
            "https://github.com/a\nb",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!is_githubs(other), "{other:?}");
        }
    }

    #[test]
    fn reads_the_status_before_how_curl_ended() {
        let answer = |code, said: &str| Source::github().latest().answer(code, said);
        let too_big = Unheard::Unusable(Unusable::TooBig);
        for (code, said, means) in [
            (Some(0), "\n200 ", Ok(Got::File)),
            (Some(63), "\n404 ", Err(Unheard::Gone)),
            (Some(63), "\n503 ", Err(Unheard::Status(503))),
            (Some(63), "\n200 ", Err(too_big)),
            (Some(28), "\n200 ", Err(Unheard::TooSlow)),
            (Some(28), "\n000 ", Err(Unheard::TooSlow)),
            (Some(6), "\n000 ", Err(Unheard::NotReached(6))),
            (Some(0), "\n302 ", Err(Unheard::Status(302))),
            (Some(2), "", Err(Unheard::NotReached(2))),
            (None, "\n200 ", Err(Unheard::NotRun)),
        ] {
            assert_eq!(answer(code, said), means, "{code:?} {said:?}");
        }
    }

    #[test]
    fn has_an_archive_for_the_systems_a_release_is_made_for() {
        assert_eq!(
            [
                system("linux", "x86_64"),
                system("linux", "aarch64"),
                system("macos", "aarch64"),
                system("macos", "x86_64"),
                system("freebsd", "x86_64"),
            ],
            [
                Some("x86_64-unknown-linux-gnu"),
                Some("aarch64-unknown-linux-gnu"),
                Some("aarch64-apple-darwin"),
                None,
                None,
            ]
        );
    }
}
