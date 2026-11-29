//! The desktop notifier this daemon shows notifications through, found once at start
//! (`hostNotifier` in `notify/desktop.ts`): notify-send on Linux, and on macOS Bazhen.app where
//! `make build-notify` builds it in the checkout this build came from. One installed or built
//! later is picked up by a restart.

use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use bazhen_fs_trust::{Writers, ancestry_refusal};
use bazhen_host_guard::notify::{Notifier, find_notify_send};

/// Where `make build-notify` builds Bazhen.app, in the checkout.
const MAC_APP: &str = "apps/notify-mac/dist/Bazhen.app";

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

/// Bazhen.app in the checkout `exe` was built in, when it is a directory there and it, and each
/// directory from the checkout down to it, is `uid`'s alone to change: whoever else could change
/// it would choose what the daemon runs.
fn mac_app(exe: &Path, uid: u32) -> Option<PathBuf> {
    let exe = std::fs::canonicalize(exe).ok()?;
    let checkout = exe.ancestors().nth(3)?;
    let app = checkout.join(MAC_APP);
    let is_dir = std::fs::symlink_metadata(&app).is_ok_and(|meta| meta.is_dir());
    (is_dir && ancestry_refusal(&app, checkout, uid, Writers::Owner).is_none()).then_some(app)
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::testing::TempDir;

    /// A checkout under `dir` with a daemon built in it, and Bazhen.app built beside it when
    /// `built`; the daemon's path.
    fn checkout(dir: &Path, built: bool) -> PathBuf {
        let exe = dir.join("target/release/bazhen-daemon");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        if built {
            std::fs::create_dir_all(dir.join(MAC_APP)).unwrap();
        }
        // Each directory its user's alone, whatever the umask made it.
        for at in walkdir(dir) {
            std::fs::set_permissions(at, Permissions::from_mode(0o755)).unwrap();
        }
        exe
    }

    /// `dir` and every directory under it.
    fn walkdir(dir: &Path) -> Vec<PathBuf> {
        let mut found = vec![dir.to_path_buf()];
        let mut at = 0;
        while let Some(next) = found.get(at).cloned() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    found.push(path);
                }
            }
            at += 1;
        }
        found
    }

    fn uid() -> u32 {
        rustix::process::getuid().as_raw()
    }

    #[test]
    fn takes_bazhen_app_built_in_the_checkout_only_while_only_its_user_can_change_it() {
        let home = TempDir::new("notifier");
        let dir = std::fs::canonicalize(home.path()).unwrap();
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
        for at in walkdir(&dir.join("file")) {
            std::fs::set_permissions(at, Permissions::from_mode(0o755)).unwrap();
        }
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
    fn finds_bazhen_app_only_on_macos_with_a_port_to_open_its_inbox_on() {
        let home = TempDir::new("notifier-os");
        let dir = std::fs::canonicalize(home.path()).unwrap();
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
