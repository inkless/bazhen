//! Desktop notifications (`notify.ts`): with holders and the commands they bound, the only
//! processes this crate starts. Each argv is built here, with an absolute binary and a fixed shape,
//! so no caller can choose the program run or the options it takes: a caller gives only a
//! [`Notification`]'s title and body, each passed where the program reads it as text. Each runs on
//! [`run_bounded`], whose group it kills if the run outlives its time.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::time::Duration;

use tokio::process::Command;

use crate::{Ended, run_bounded};

/// What a notification says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notification<'a> {
    pub title: &'a str,
    /// Text the daemon chose, never text a client or an agent gave: a notification server may
    /// render the body as markup, links included.
    pub body: &'a str,
}

/// How showing one ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Ok,
    /// The notifier isn't there, or can't be run: no later one would show either.
    Missing,
    /// This one didn't show; the next may.
    Failed(String),
}

/// Where distributions install notify-send; it is looked for here, never on `PATH`.
pub const NOTIFY_SEND_PATHS: [&str; 2] = ["/usr/bin/notify-send", "/usr/local/bin/notify-send"];

/// notify-send, if it is a file in one of [`NOTIFY_SEND_PATHS`], as `is_file` says.
pub fn find_notify_send(is_file: impl Fn(&Path) -> bool) -> Option<&'static str> {
    NOTIFY_SEND_PATHS
        .into_iter()
        .find(|path| is_file(Path::new(path)))
}

/// How long notify-send may take.
const NOTIFY_SEND_LIMIT: Duration = Duration::from_secs(5);

/// A notifier this crate will run: notify-send, at one of [`NOTIFY_SEND_PATHS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifier(&'static str);

/// Why a notifier was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to run {0} as Bazhen's notifier")]
pub struct Refused(String);

/// `text` with no NUL, which no argument can carry: a title from an agent's project could hold
/// one, and an argument that can't be passed would fail every notification after it.
fn carried(text: &str) -> OsString {
    text.replace('\0', "").into()
}

impl Notifier {
    /// notify-send at `binary`, one of [`NOTIFY_SEND_PATHS`].
    ///
    /// # Errors
    ///
    /// Any other path.
    pub fn notify_send(binary: &str) -> Result<Self, Refused> {
        NOTIFY_SEND_PATHS
            .into_iter()
            .find(|known| *known == binary)
            .map(Self)
            .ok_or_else(|| Refused(binary.to_owned()))
    }

    /// The arguments that show `n`.
    fn args(n: Notification<'_>) -> [OsString; 4] {
        // "--" ends its options, so a title or body that starts with "-" stays text.
        [
            "--app-name=Bazhen".into(),
            "--".into(),
            carried(n.title),
            carried(n.body),
        ]
    }

    /// Shows `n`, in the daemon's own environment, which notify-send needs for its session bus.
    pub async fn show(&self, n: Notification<'_>) -> Shown {
        let mut command = Command::new(self.0);
        command.args(Self::args(n));
        shown(run_bounded(command, NOTIFY_SEND_LIMIT).await)
    }
}

/// How a run that showed a notification ended, as [`Shown`] says. Only a notifier that isn't
/// there, or can't be run, is missing: any other failure to start, as a resource short for a
/// moment, fails only this one.
pub fn shown(ran: Result<Ended, crate::Error>) -> Shown {
    match ran {
        Ok(Ended::Exited(status)) if status.success() => Shown::Ok,
        Ok(Ended::Exited(status)) => Shown::Failed(format!("it {status}")),
        // PermissionDenied is also the EPERM of a setpgid that fails as the child starts in its
        // own group (`process_group(0)`), which no later run would get past either.
        Ok(Ended::Unstarted(err))
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            Shown::Missing
        }
        Ok(Ended::Unstarted(err)) => Shown::Failed(format!("it couldn't start: {err}")),
        Ok(Ended::Unwaited(err)) => Shown::Failed(format!("it couldn't be waited for: {err}")),
        Ok(Ended::TimedOut) => Shown::Failed("it didn't end in time".to_owned()),
        Err(err) => Shown::Failed(format!("it outlived its time: {err}")),
    }
}

#[cfg(test)]
mod tests;
