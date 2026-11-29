//! The desktop notifier this daemon shows notifications through, found once at start
//! (`hostNotifier` in `notify/desktop.ts`): notify-send on Linux, and on macOS Bazhen.app where
//! `make build-notify` builds it in the checkout this build came from. One installed or built
//! later is picked up by a restart.

use std::future::Future;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use bazhen_fs_trust::{Writers, ancestry_refusal};
use bazhen_host_guard::notify::{Notification, Notifier, find_notify_send};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::notify::{Desktop, Show, Shown, watch};
use crate::presence::Presence;
use crate::writer::Writer;

/// The desktop, shown through `notifier`, told of what opens after the store's newest event now,
/// on `tracker` until `stop`. The watch on commits is taken, then the cursor read, so nothing
/// committed between is missed; and both before anything the start writes, so what it opens is
/// told. A cursor that can't be read is said, and the desktop told nothing.
pub(crate) async fn start(
    notifier: Notifier,
    store: &Writer,
    presence: Arc<Presence>,
    tracker: &TaskTracker,
    stop: CancellationToken,
) {
    let mut committed = store.committed();
    committed.mark_unchanged();
    let reader = store.clone();
    let cursor = tokio::task::spawn_blocking(move || {
        reader
            .reader()
            .and_then(|reader| reader.reads().latest_event_id())
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())
    .and_then(|read| read);
    let cursor = match cursor {
        Ok(cursor) => cursor,
        Err(err) => {
            tracing::warn!("bazhen: desktop notifications are off: the log can't be read: {err}");
            return;
        }
    };
    let desktop = Desktop::start(Arc::new(notifier), tracker, stop.clone());
    tracker.spawn(watch(
        store.clone(),
        committed,
        cursor,
        presence,
        desktop,
        stop,
    ));
}

/// host-guard's outcome, as the desktop reads it.
impl Show for Notifier {
    fn show<'a>(
        &'a self,
        title: &'a str,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Shown> + Send + 'a>> {
        Box::pin(async move {
            match Notifier::show(self, Notification { title, body }).await {
                bazhen_host_guard::notify::Shown::Ok => Shown::Ok,
                bazhen_host_guard::notify::Shown::Missing => Shown::Missing,
                bazhen_host_guard::notify::Shown::Failed(why) => Shown::Failed(why),
            }
        })
    }
}

/// Where `make build-notify` builds Bazhen.app, in the checkout.
const MAC_APP: &str = "apps/notify-mac/dist/Bazhen.app";

/// What in the bundle runs, and names what runs: each must be a file its user's alone, as the
/// bundle is, or a change one level down would choose what the daemon runs.
const BUNDLE_FILES: [&str; 2] = ["Contents/MacOS/bazhen-notify", "Contents/Info.plist"];

/// The mode bit that lets only a file's owner remove or rename what is in a directory others may
/// write, as `/tmp`'s.
const STICKY: u32 = 0o1000;

/// The notifier for `os` (as `std::env::consts::OS` names it), for the daemon at `exe`, run as
/// `uid`, whose inbox a click on macOS opens on `port`; none where Bazhen has none.
pub(crate) fn found(os: &str, exe: &Path, uid: u32, port: u16) -> Option<Notifier> {
    match os {
        "linux" => {
            find_notify_send(Path::is_file).and_then(|binary| Notifier::notify_send(binary).ok())
        }
        "macos" => Notifier::mac(mac_app(exe, uid)?, NonZeroU16::new(port)?).ok(),
        _ => None,
    }
}

/// Bazhen.app in the checkout `exe` was built in, when no one but `uid` could change what it
/// runs: whoever else could would choose what the daemon runs. So the bundle must be a directory
/// there, and it, each directory from the checkout down to it, and the files that run and name
/// what runs in it, `uid`'s alone; and each directory above the checkout, up to `/`, its own or
/// root's, writable by no one else unless sticky, so no one else can put another tree in the
/// checkout's place after this check. A daemon run as root (uid 0) trusts only root's. Only mode
/// bits are read, not ACLs, as `bazhen-fs-trust` reads them.
///
/// The checkout is three up from the daemon, as `target/<profile>/bazhen-daemon` puts it; a
/// daemon built elsewhere, as under `CARGO_TARGET_DIR` or a target triple, finds none, and doctor
/// names no notifier.
fn mac_app(exe: &Path, uid: u32) -> Option<PathBuf> {
    let exe = std::fs::canonicalize(exe).ok()?;
    let checkout = exe.ancestors().nth(3)?;
    let app = checkout.join(MAC_APP);
    let is_dir = std::fs::symlink_metadata(&app).is_ok_and(|meta| meta.is_dir());
    let files_trusted = BUNDLE_FILES.iter().all(|file| {
        let file = app.join(file);
        std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file())
            && ancestry_refusal(&file, checkout, uid, Writers::Owner).is_none()
    });
    let trusted = is_dir
        && ancestry_refusal(&app, checkout, uid, Writers::Owner).is_none()
        && files_trusted
        && above_trusted(checkout, uid);
    trusted.then_some(app)
}

/// Whether each directory above `checkout`, up to `/`, is root's or `uid`'s, and writable by no
/// one else unless sticky. `checkout` is read from a canonical path, so none of them is a link.
fn above_trusted(checkout: &Path, uid: u32) -> bool {
    checkout.ancestors().skip(1).all(|dir| {
        std::fs::symlink_metadata(dir).is_ok_and(|meta| {
            use std::os::unix::fs::MetadataExt as _;
            (meta.uid() == 0 || meta.uid() == uid)
                && (meta.mode() & 0o022 == 0 || meta.mode() & STICKY != 0)
        })
    })
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::testing::TempDir;

    /// `dir` and every directory under it.
    fn walkdir(dir: &Path) -> Vec<PathBuf> {
        let mut found = vec![dir.to_path_buf()];
        let mut at = 0;
        while let Some(next) = found.get(at).cloned() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                    found.push(path);
                }
            }
            at += 1;
        }
        found
    }

    /// Each directory under `dir`, `dir` included, its user's alone, whatever the umask made it.
    fn owned(dir: &Path) {
        for at in walkdir(dir) {
            std::fs::set_permissions(at, Permissions::from_mode(0o755)).unwrap();
        }
    }

    /// A checkout at `dir` with a daemon built in it, and Bazhen.app built beside it when
    /// `built`; the daemon's path.
    fn checkout(dir: &Path, built: bool) -> PathBuf {
        let exe = dir.join("target/release/bazhen-daemon");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        if built {
            let app = dir.join(MAC_APP);
            std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            for file in BUNDLE_FILES {
                std::fs::write(app.join(file), "").unwrap();
                std::fs::set_permissions(app.join(file), Permissions::from_mode(0o644)).unwrap();
            }
        }
        owned(dir);
        exe
    }

    fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    /// The temp directory the test's checkouts go in, its user's alone, by its canonical path.
    fn root(home: &TempDir) -> PathBuf {
        let dir = std::fs::canonicalize(home.path()).unwrap();
        std::fs::set_permissions(&dir, Permissions::from_mode(0o755)).unwrap();
        assert!(
            above_trusted(&dir, uid()),
            "{dir:?}: a directory above the temp dir may be written by others; set TMPDIR to one \
             that isn't"
        );
        dir
    }

    #[test]
    fn takes_bazhen_app_built_in_the_checkout_only_while_only_its_user_can_change_it() {
        let home = TempDir::new("notifier");
        let dir = root(&home);
        let built = checkout(&dir.join("built"), true);
        let unbuilt = checkout(&dir.join("unbuilt"), false);
        let open = checkout(&dir.join("open"), true);
        std::fs::set_permissions(dir.join("open/apps"), Permissions::from_mode(0o777)).unwrap();
        let file = checkout(&dir.join("file"), false);
        std::fs::create_dir_all(dir.join("file/apps/notify-mac/dist")).unwrap();
        std::fs::write(dir.join("file").join(MAC_APP), "").unwrap();
        std::fs::set_permissions(
            dir.join("file").join(MAC_APP),
            Permissions::from_mode(0o644),
        )
        .unwrap();
        owned(&dir.join("file"));
        // A link to the daemon reads as the daemon it leads to, in its checkout.
        let linked = dir.join("bazhen-daemon");
        std::os::unix::fs::symlink(&built, &linked).unwrap();
        assert_eq!(
            [&built, &unbuilt, &open, &file, &linked].map(|exe| mac_app(exe, uid())),
            [
                Some(dir.join("built").join(MAC_APP)),
                None,
                None,
                None,
                Some(dir.join("built").join(MAC_APP)),
            ]
        );
        assert_eq!(mac_app(&built, uid() + 1), None);
    }

    #[test]
    fn takes_no_bazhen_app_whose_contents_or_place_another_could_change() {
        let home = TempDir::new("notifier-bundle");
        let dir = root(&home);
        // What runs, under a directory anyone may write.
        let macos_open = checkout(&dir.join("macos-open"), true);
        let macos = dir.join("macos-open").join(MAC_APP).join("Contents/MacOS");
        std::fs::set_permissions(&macos, Permissions::from_mode(0o777)).unwrap();
        // What runs, a link to elsewhere.
        let linked_binary = checkout(&dir.join("linked-binary"), true);
        let binary = dir
            .join("linked-binary")
            .join(MAC_APP)
            .join(BUNDLE_FILES[0]);
        std::fs::remove_file(&binary).unwrap();
        std::os::unix::fs::symlink("/bin/sh", &binary).unwrap();
        // What names what runs, missing.
        let no_plist = checkout(&dir.join("no-plist"), true);
        std::fs::remove_file(dir.join("no-plist").join(MAC_APP).join(BUNDLE_FILES[1])).unwrap();
        // The bundle, and the directory it is in, links into a trusted checkout.
        let elsewhere = checkout(&dir.join("elsewhere"), true);
        let linked_app = checkout(&dir.join("linked-app"), false);
        std::fs::create_dir_all(dir.join("linked-app/apps/notify-mac/dist")).unwrap();
        std::os::unix::fs::symlink(
            dir.join("elsewhere").join(MAC_APP),
            dir.join("linked-app").join(MAC_APP),
        )
        .unwrap();
        owned(&dir.join("linked-app"));
        let linked_dist = checkout(&dir.join("linked-dist"), false);
        std::fs::create_dir_all(dir.join("linked-dist/apps/notify-mac")).unwrap();
        std::os::unix::fs::symlink(
            dir.join("elsewhere/apps/notify-mac/dist"),
            dir.join("linked-dist/apps/notify-mac/dist"),
        )
        .unwrap();
        owned(&dir.join("linked-dist"));
        // A checkout in a directory others of its group may write, not sticky.
        let shared = dir.join("shared");
        let in_shared = checkout(&shared.join("checkout"), true);
        std::fs::set_permissions(&shared, Permissions::from_mode(0o775)).unwrap();
        // The same, sticky, as /tmp is.
        let sticky = dir.join("sticky");
        let in_sticky = checkout(&sticky.join("checkout"), true);
        std::fs::set_permissions(&sticky, Permissions::from_mode(0o1777)).unwrap();
        assert_eq!(
            [
                &macos_open,
                &linked_binary,
                &no_plist,
                &linked_app,
                &linked_dist,
                &in_shared,
                &elsewhere,
                &in_sticky
            ]
            .map(|exe| mac_app(exe, uid()).is_some()),
            [false, false, false, false, false, false, true, true]
        );
    }

    #[test]
    fn finds_bazhen_app_only_on_macos_with_a_port_to_open_its_inbox_on() {
        let home = TempDir::new("notifier-os");
        let dir = root(&home);
        let exe = checkout(&dir, true);
        let app = |port| found("macos", &exe, uid(), port).map(|n| n.path().to_path_buf());
        assert_eq!(
            [
                app(7900),
                app(0),
                found("freebsd", &exe, uid(), 7900).map(|_| PathBuf::new())
            ],
            [Some(dir.join(MAC_APP)), None, None]
        );
    }
}
