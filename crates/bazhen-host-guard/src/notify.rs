//! Desktop notifications (`notify.ts`): with holders and the commands they bound, the only
//! processes this crate starts. Each argv is built here, with an absolute binary and a fixed shape,
//! so no caller can choose the program run or the options it takes: a caller gives only a
//! [`Notification`]'s title and body, each passed where the program reads it as text. Each runs on
//! [`run_bounded`], whose group it kills if the run outlives its time.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::num::NonZeroU16;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Whether macOS lets Bazhen.app show notifications, as its `authorizationStatus` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Allowed, quietly (provisional) included.
    Allowed,
    Denied,
    /// Never asked: the first notification asks.
    NotDetermined,
}

/// What a notification macOS refused fails with.
const NOT_ALLOWED: &str =
    "macOS doesn't allow Bazhen's notifications: System Settings → Notifications → Bazhen";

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

/// How long `open` may take to have Bazhen.app read its permission, which it does and then quits.
/// Well under the CLI's 5 s for a call: an app built before `--status` stays its whole timeout,
/// and doctor must still answer in time to say so.
const STATUS_LIMIT: Duration = Duration::from_secs(2);

/// The most of what Bazhen.app says that is read: one word, or a failure's message.
const TOLD_MAX: u64 = 1024;

/// A notifier this crate will run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notifier(Kind);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    NotifySend(&'static str),
    /// `told` is the directory of the files Bazhen.app says what came of each run in.
    Mac {
        app: PathBuf,
        port: NonZeroU16,
        told: PathBuf,
    },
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

    /// Bazhen.app at `app`, which a click opens the daemon's Needs you page from, on `port`, and
    /// which says what came of each run in a file in `told`, a directory only this user can reach.
    /// The app is checked to be where it was built by whoever finds it, and `told` to be private by
    /// whoever makes it; here, only their shape.
    ///
    /// # Errors
    ///
    /// An `app` or `told` that isn't absolute or holds a `..`, or an `app` that names a bundle
    /// other than `Bazhen.app`.
    pub fn mac(app: PathBuf, port: NonZeroU16, told: PathBuf) -> Result<Self, Refused> {
        let plain = |path: &Path| {
            path.is_absolute()
                && path
                    .components()
                    .all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
        };
        if !plain(&told) {
            return Err(Refused(told.display().to_string()));
        }
        if plain(&app) && app.file_name().is_some_and(|name| name == "Bazhen.app") {
            Ok(Self(Kind::Mac { app, port, told }))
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

    /// The program and arguments that show `n`, and how long they may take. Bazhen.app says what
    /// came of it in `told`, where `open` puts its stdout; notify-send says by its exit.
    fn argv(&self, n: Notification<'_>, told: &Path) -> (PathBuf, Vec<OsString>, Duration) {
        let (title, body) = (carried(n.title), carried(n.body));
        match &self.0 {
            // "--" ends its options, so a title or body that starts with "-" stays text.
            Kind::NotifySend(binary) => (
                PathBuf::from(binary),
                vec!["--app-name=Bazhen".into(), "--".into(), title, body],
                NOTIFY_SEND_LIMIT,
            ),
            Kind::Mac { app, port, .. } => (
                PathBuf::from(OPEN),
                opening(
                    app,
                    told,
                    [
                        "--title".into(),
                        title,
                        "--body".into(),
                        body,
                        "--port".into(),
                        port.to_string().into(),
                        "--timeout".into(),
                        MAC_STAYS_S.to_string().into(),
                    ],
                ),
                MAC_LIMIT,
            ),
        }
    }

    /// The program and arguments that have Bazhen.app say its permission in `told`, and how long
    /// they may take; none for notify-send, which has no permission to read.
    fn status_argv(&self, told: &Path) -> Option<(PathBuf, Vec<OsString>, Duration)> {
        match &self.0 {
            Kind::NotifySend(_) => None,
            Kind::Mac { app, .. } => Some((
                PathBuf::from(OPEN),
                opening(app, told, ["--status".into()]),
                STATUS_LIMIT,
            )),
        }
    }

    /// Shows `n`, in the daemon's own environment, which notify-send needs for its session bus.
    pub async fn show(&self, n: Notification<'_>) -> Shown {
        match &self.0 {
            Kind::NotifySend(_) => {
                let (program, args, limit) = self.argv(n, Path::new(""));
                shown(run_bounded(command(program, args), limit).await)
            }
            Kind::Mac { told, .. } => {
                let told = match Told::new(told) {
                    Ok(told) => told,
                    Err(err) => {
                        return Shown::Failed(format!(
                            "no file could be made for Bazhen.app to answer in: {err}"
                        ));
                    }
                };
                let (program, args, limit) = self.argv(n, &told.0);
                let ran = run_bounded(command(program, args), limit).await;
                said(&told.read(), ran)
            }
        }
    }

    /// Whether macOS lets Bazhen.app show notifications; none for notify-send, and none where
    /// Bazhen.app couldn't be run or didn't say.
    pub async fn permission(&self) -> Option<Permission> {
        let Kind::Mac { told, .. } = &self.0 else {
            return None;
        };
        let told = Told::new(told).ok()?;
        let (program, args, limit) = self.status_argv(&told.0)?;
        // What it said decides, not how `open` ended: `open -W` fails when the app has quit before
        // it waits, as one that only reads its permission may have.
        let _ = run_bounded(command(program, args), limit).await;
        permitted(&told.read())
    }
}

/// `open`'s arguments that run a fresh Bazhen.app at `app` with `args`, its stdout to `told`.
/// `-W` waits for the instance to exit, so one at a time is one instance at a time; `-n` starts a
/// fresh one, which is the only kind that reads `--args`.
fn opening(app: &Path, told: &Path, args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut opened: Vec<OsString> = vec![
        "-nW".into(),
        "--stdout".into(),
        told.into(),
        app.into(),
        "--args".into(),
    ];
    opened.extend(args);
    opened
}

fn command(program: PathBuf, args: Vec<OsString>) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    command
}

/// A file, new and only this user's, that one run of Bazhen.app says what came of it in; removed
/// once dropped.
struct Told(PathBuf);

impl Told {
    fn new(dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("told-{}-{n}", std::process::id()));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self(path))
    }

    /// What was said, up to [`TOLD_MAX`] bytes; nothing where it can't be read.
    fn read(&self) -> String {
        let mut said = Vec::new();
        let _ = File::open(&self.0).and_then(|file| file.take(TOLD_MAX).read_to_end(&mut said));
        String::from_utf8_lossy(&said).into_owned()
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// How showing one through Bazhen.app ended: as it said, in its first line, whatever `open` did.
/// Where it said nothing it knows, as [`shown`] says of `ran`, but a run that went well yet said
/// nothing is a failure: the app is one built before it said anything.
fn said(told: &str, ran: Result<Ended, crate::Error>) -> Shown {
    let line = told.lines().next().unwrap_or_default();
    if let Some(why) = line.strip_prefix("failed ") {
        return Shown::Failed(format!("Bazhen.app couldn't post it: {why}"));
    }
    match line {
        "shown" => Shown::Ok,
        "not-allowed" => Shown::Failed(NOT_ALLOWED.to_owned()),
        _ => match shown(ran) {
            Shown::Ok => Shown::Failed(
                "Bazhen.app didn't say whether it showed; rebuild it with `make build-notify`"
                    .to_owned(),
            ),
            other => other,
        },
    }
}

/// The permission Bazhen.app said, in its first line; none for anything else.
fn permitted(told: &str) -> Option<Permission> {
    match told.lines().next()? {
        "allowed" => Some(Permission::Allowed),
        "denied" => Some(Permission::Denied),
        "not-determined" => Some(Permission::NotDetermined),
        _ => None,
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
