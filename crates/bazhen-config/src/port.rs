//! The port the daemon serves on, taken under the start-up lock and before anything else is made:
//! the one the environment or `config.toml` names, else the one kept in the state folder, else
//! 6226. A browser's storage and its pairing hang on the address, so only a first start, which finds
//! no database and so no browser paired, takes another port where 6226 is in use, and keeps it for
//! every later start.

use std::io::{ErrorKind, Write as _};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bazhen_client::{Unread, read_regular};
use tokio::net::TcpListener;

use crate::config::DEFAULT_PORT;

/// The daemon's own loopback name; it never listens anywhere else.
pub const LOOPBACK: &str = "127.0.0.1";

/// The file in the state folder that holds the port a first start chose. `scripts/vite-plugins.ts`
/// reads it too.
const KEPT: &str = "port";
/// More than a port and a newline take.
const KEPT_MAX: u64 = 64;

/// What a first start chooses from. The system gives outgoing connections ports from 32768 up on
/// Linux and 49152 up on macOS, so a port kept from there would now and then be in use when the
/// daemon starts. 6227 and 6228 are the dev server's and the gallery's, and IANA gives 6241 to others.
const CHOICES: RangeInclusive<u16> = 6229..=6240;

/// How long a port may stay in use before the start believes it. The lock and the port of a daemon
/// that was killed are let go one after the other, so the next start may have the one before the
/// other is free.
const LET_GO: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_millis(50);

/// Why the daemon has no port to serve on.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NoPort {
    #[error("bazhen can't listen on http://{LOOPBACK}:{port}: {why}")]
    Untaken { port: u16, why: String },
    #[error(
        "bazhen can't listen on http://{LOOPBACK}:{port}: {why}. Bazhen uses this port unless another \
         is named: stop what uses it, or set daemon.port in config.toml. Each browser pairs again at a \
         new address."
    )]
    UsualUntaken { port: u16, why: String },
    #[error(
        "bazhen can't listen on http://{LOOPBACK}:{port}: {why}. Bazhen keeps this port, in {}, as \
         browsers are paired at its address: stop what uses it, or set daemon.port in config.toml to \
         another, where each browser must pair again",
        .file.display()
    )]
    KeptUntaken {
        port: u16,
        why: String,
        file: PathBuf,
    },
    #[error(
        "bazhen won't start: {} should hold the port Bazhen keeps, and {why}. Write the port into it \
         that your browsers open Bazhen at, or set daemon.port in config.toml",
        .file.display()
    )]
    Damaged { file: PathBuf, why: String },
    #[error(
        "bazhen won't start: port {DEFAULT_PORT} is in use, and it can't keep another in {}: {why}",
        .file.display()
    )]
    Unkept { file: PathBuf, why: String },
}

/// The port kept in `state`, or `None` where none is.
///
/// # Errors
///
/// [`NoPort::Damaged`] for a file that can't be read or holds no port.
pub(crate) fn kept(state: &Path) -> Result<Option<u16>, NoPort> {
    let file = state.join(KEPT);
    let bytes = match read_regular(&file, KEPT_MAX) {
        Ok(bytes) => bytes,
        Err(Unread::Io(err)) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            let why = format!("can't be read: {err}");
            return Err(NoPort::Damaged { file, why });
        }
    };
    match String::from_utf8_lossy(&bytes).trim().parse() {
        Ok(port @ 1..) => Ok(Some(port)),
        _ => Err(NoPort::Damaged {
            file,
            why: "holds none".to_owned(),
        }),
    }
}

/// Keeps `port` in `file`, whole or not at all.
fn keep(file: &Path, port: u16) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let partial = file.with_extension("tmp");
    let mut to = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&partial)?;
    writeln!(to, "{port}")?;
    to.sync_all()?;
    std::fs::rename(&partial, file)?;
    if let Some(folder) = file.parent() {
        // Not every file system syncs a folder.
        let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

/// The port a first start chose as 6226 was in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chosen(u16);

/// What begins the daemon's line in its log about a port it chose.
const CHOSE: &str = "bazhen: chose a port: ";

impl Chosen {
    /// All of what `bazhen start` and the log say of it.
    pub fn text(self) -> String {
        let Self(port) = self;
        format!(
            "port {DEFAULT_PORT} is in use by something else, so Bazhen took {port}, and keeps it \
             for every later start"
        )
    }

    /// The daemon's line of it in its log.
    fn logged(self) -> String {
        format!("{CHOSE}{}", self.text())
    }

    /// The one `log` tells of, if any: only a whole line it could have written counts.
    pub fn last_in(log: &str) -> Option<Self> {
        log.lines().rev().find_map(|line| {
            let said = line.strip_prefix(CHOSE)?;
            CHOICES.map(Self).find(|chosen| chosen.text() == said)
        })
    }
}

/// What a start takes its port by.
#[derive(Debug)]
pub struct Wanted<'a> {
    /// The one named, which nothing replaces.
    pub named: Option<u16>,
    pub state: &'a Path,
    /// Whose absence makes a start a first one.
    pub database: &'a Path,
    /// The dev server's, which is no choice.
    pub web: Option<u16>,
}

/// The port a start took.
#[derive(Debug)]
pub struct Taken {
    pub http: TcpListener,
    pub port: u16,
    /// The port where none is named: the kept one or 6226.
    pub unnamed: u16,
}

/// Takes the port `wanted` says. The caller holds the start-up lock, so no other start on this home
/// chooses meanwhile.
///
/// # Errors
///
/// [`NoPort`], with nothing taken.
pub async fn take(wanted: &Wanted<'_>) -> Result<Taken, NoPort> {
    take_from(wanted, DEFAULT_PORT, CHOICES).await
}

/// [`take`], with `usual` in place of 6226 and `choices` as what a first start chooses from.
async fn take_from(
    wanted: &Wanted<'_>,
    usual: u16,
    choices: RangeInclusive<u16>,
) -> Result<Taken, NoPort> {
    let untaken = |port, err: &std::io::Error| NoPort::Untaken {
        port,
        why: err.to_string(),
    };
    if let Some(port) = wanted.named {
        let http = listen(port).await.map_err(|err| untaken(port, &err))?;
        let unnamed = kept(wanted.state).ok().flatten().unwrap_or(usual);
        return Ok(Taken {
            http,
            port,
            unnamed,
        });
    }
    let file = wanted.state.join(KEPT);
    if let Some(port) = kept(wanted.state)? {
        let http = listen(port).await.map_err(|err| NoPort::KeptUntaken {
            port,
            why: err.to_string(),
            file,
        })?;
        return Ok(Taken {
            http,
            port,
            unnamed: port,
        });
    }
    let usual_untaken = |err: &std::io::Error| NoPort::UsualUntaken {
        port: usual,
        why: err.to_string(),
    };
    let in_use = match listen(usual).await {
        Ok(http) => {
            return Ok(Taken {
                http,
                port: usual,
                unnamed: usual,
            });
        }
        Err(err) if err.kind() == ErrorKind::AddrInUse && is_first(wanted.database) => err,
        Err(err) => return Err(usual_untaken(&err)),
    };
    for port in choices.filter(|port| Some(*port) != wanted.web) {
        // Taken, not looked at: another home's first start may be choosing too.
        let http = match TcpListener::bind((LOOPBACK, port)).await {
            Ok(http) => http,
            Err(err) if err.kind() == ErrorKind::AddrInUse => continue,
            Err(err) => return Err(untaken(port, &err)),
        };
        keep(&file, port).map_err(|err| NoPort::Unkept {
            file,
            why: err.to_string(),
        })?;
        tracing::info!("{}", Chosen(port).logged());
        return Ok(Taken {
            http,
            port,
            unnamed: port,
        });
    }
    Err(usual_untaken(&in_use))
}

/// Whether nothing is at `database`: no Bazhen has served from it, so no browser is paired. One that
/// can't be looked for may be there.
fn is_first(database: &Path) -> bool {
    std::fs::symlink_metadata(database).is_err_and(|err| err.kind() == ErrorKind::NotFound)
}

/// The listener on `port`, tried for as long as [`LET_GO`] while it is in use.
async fn listen(port: u16) -> std::io::Result<TcpListener> {
    let begun = Instant::now();
    loop {
        match TcpListener::bind((LOOPBACK, port)).await {
            Err(err) if err.kind() == ErrorKind::AddrInUse && begun.elapsed() < LET_GO => {
                tokio::time::sleep(RETRY).await;
            }
            bound => return bound,
        }
    }
}

#[cfg(test)]
mod tests;
