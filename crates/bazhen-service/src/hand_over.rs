//! What the unit runs: `bazhen service run`, which becomes the daemon as `bazhen start` would have
//! started it, in the environment systemd gives it.

use std::fs::OpenOptions;
use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Command;

use bazhen_client::paths::Paths;
use serde_json::json;

/// The variable the daemon reads the record in (`bazhen-config`'s `HANDOFF`).
pub const RECORD: &str = "BAZHEN_CAPTURE";
/// What the daemon's line in its log begins with where its login shell gave it no environment, and
/// where it chose a port. `bazhen-config` writes both, and its tests hold these to it.
pub const FELL_BACK: &str = "bazhen: the login shell gave no environment: ";
pub const CHOSE_PORT: &str = "bazhen: chose a port: ";

/// The daemon's log in the state folder.
pub const LOG: &str = "daemon.log";
/// The daemon as the leader of a session of its own, as systemd starts each service's process.
const SESSION: &str = "--session";
/// What Bazhen sets for each agent. The manager's environment may have been given them.
const PER_AGENT: [&str; 3] = ["BAZHEN_AGENT_ID", "BAZHEN_AGENT_AUTH_FILE", "BAZHEN_SOCKET"];

/// The record of a start at `at` that removed nothing and was over no ssh login. With it the daemon
/// asks the person's login shell what agents get, as after `bazhen start`.
pub fn record(at: jiff::Timestamp) -> String {
    json!({ "at": format!("{at:.3}"), "removed": {}, "whence": { "ssh": false } }).to_string()
}

/// Becomes the daemon `program` of the home at `paths`, its output added to the log there. Returns
/// only where that failed, with why.
pub fn become_daemon(program: &Path, paths: &Paths) -> io::Error {
    let state = Path::new(&paths.state);
    let log = std::fs::create_dir_all(state).and_then(|()| {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state.join(LOG))?;
        Ok((log.try_clone()?, log))
    });
    let (out, err) = match log {
        Ok(both) => both,
        Err(why) => {
            return io::Error::new(why.kind(), format!("{}: {why}", state.join(LOG).display()));
        }
    };
    let mut daemon = Command::new(program);
    for name in PER_AGENT {
        daemon.env_remove(name);
    }
    daemon
        .arg(SESSION)
        .env(RECORD, record(jiff::Timestamp::now()))
        .current_dir("/")
        .stdout(out)
        .stderr(err)
        .exec()
}
