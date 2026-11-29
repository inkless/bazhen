//! Desktop notifications (`notify.ts`): with holders and the commands they bound, the only
//! processes this crate starts. Each argv is built here, with an absolute binary and a fixed shape,
//! so no caller can choose the program run or the options it takes: a caller gives only a
//! [`Notification`]'s title and body, each passed where the program reads it as text. Each runs on
//! [`run_bounded`], whose group it kills if the run outlives its time.

use std::ffi::OsString;
use std::io;
use std::num::NonZeroU16;
use std::path::{Component, Path, PathBuf};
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

const OPEN: &str = "/usr/bin/open";

/// How long the macOS notifier stays after posting; a click after it exits relaunches it.
const MAC_STAYS_S: u64 = 5;

/// How long `open` may take. Past it, `open` is killed but the app it started isn't: the app's
/// own `--timeout` is what bounds that.
const MAC_LIMIT: Duration = Duration::from_secs(MAC_STAYS_S + 10);

/// A notifier this crate will run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifier(Kind);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    NotifySend(&'static str),
    Mac { app: PathBuf, port: NonZeroU16 },
}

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
            .map(|known| Self(Kind::NotifySend(known)))
            .ok_or_else(|| Refused(binary.to_owned()))
    }

    /// Bazhen.app at `app`, which a click opens the daemon's inbox from, on `port`. The app is
    /// checked to be where it was built by whoever finds it; here, only its shape.
    ///
    /// # Errors
    ///
    /// A path that isn't absolute, holds a `..`, or names a bundle other than `Bazhen.app`.
    pub fn mac(app: PathBuf, port: NonZeroU16) -> Result<Self, Refused> {
        let plain = app
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)));
        if app.is_absolute() && plain && app.file_name().is_some_and(|name| name == "Bazhen.app") {
            Ok(Self(Kind::Mac { app, port }))
        } else {
            Err(Refused(app.display().to_string()))
        }
    }

    /// What doctor names as the notifier.
    pub fn path(&self) -> &Path {
        match &self.0 {
            Kind::NotifySend(binary) => Path::new(binary),
            Kind::Mac { app, .. } => app,
        }
    }

    /// The program and arguments that show `n`, and how long they may take.
    pub fn argv(&self, n: Notification<'_>) -> (PathBuf, Vec<OsString>, Duration) {
        let (title, body) = (carried(n.title), carried(n.body));
        match &self.0 {
            // "--" ends its options, so a title or body that starts with "-" stays text.
            Kind::NotifySend(binary) => (
                PathBuf::from(binary),
                vec!["--app-name=Bazhen".into(), "--".into(), title, body],
                NOTIFY_SEND_LIMIT,
            ),
            // `-W` waits for the instance to exit, so one at a time is one instance at a time;
            // `-n` starts a fresh one, which is the only kind that reads `--args`.
            Kind::Mac { app, port } => (
                PathBuf::from(OPEN),
                vec![
                    "-nW".into(),
                    app.into(),
                    "--args".into(),
                    "--title".into(),
                    title,
                    "--body".into(),
                    body,
                    "--port".into(),
                    port.to_string().into(),
                    "--timeout".into(),
                    MAC_STAYS_S.to_string().into(),
                ],
                MAC_LIMIT,
            ),
        }
    }

    /// Shows `n`, in the daemon's own environment, which notify-send needs for its session bus.
    pub async fn show(&self, n: Notification<'_>) -> Shown {
        let (program, args, limit) = self.argv(n);
        let mut command = Command::new(program);
        command.args(args);
        shown(run_bounded(command, limit).await)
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
