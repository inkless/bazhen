//! What the desktop app's own program and package add to its environment, taken out before Bazhen
//! is started from it: whatever `bazhen` runs then, and all that starts in turn, never has it.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path};
use std::process::Command;

/// The app's name to a Mac: `APP_ID` in apps/electron/src/app-id.ts. The packed app's trial there
/// (tests/packed/try-mac.ts) fails where the two differ.
const APP_ID: &str = "dev.bazhen.app";

/// Electron's own.
const ELECTRON: &[u8] = b"ELECTRON_";

/// Set by Electron and by an `AppImage`'s runtime. `NODE_OPTIONS`, `CHROME_BIN` and the like are the
/// person's, so they stay.
const APPS: [&str; 5] = ["CHROME_DESKTOP", "APPDIR", "APPIMAGE", "ARGV0", "OWD"];

/// Set by Electron to these values, `NO_AT_BRIDGE` once it has a window, `EGL_PLATFORM` on Wayland
/// alone and `MallocNanoZone` by the bundle's Info.plist, and by a Mac to the app's id. Another
/// value is the person's, or another app's.
/// The same value of their own can't be told from it: only their login shell or session gives it back.
const APPS_VALUES: [(&str, &str); 6] = [
    ("FC_FONTATIONS", "1"),
    ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
    ("NO_AT_BRIDGE", "1"),
    ("EGL_PLATFORM", "wayland"),
    ("MallocNanoZone", "0"),
    ("__CFBundleIdentifier", APP_ID),
];

/// The lists an `AppImage`'s launcher puts folders of its mount in, which is gone once the app ends.
const LISTS: [&str; 4] = [
    "PATH",
    "XDG_DATA_DIRS",
    "LD_LIBRARY_PATH",
    "GSETTINGS_SCHEMA_DIR",
];

/// Has `command`, the next this process starts, run with none of the app's variables, open files or
/// `AppArmor` profile, as `bazhen start --login-env` has the daemon.
pub(crate) fn runs_apart(command: &mut Command) {
    command
        .env_clear()
        .envs(without_the_apps(std::env::vars_os().collect()));
    bazhen_pid::keeps_only_its_own(command);
    // It goes on where that profile can't be left.
    #[cfg(target_os = "linux")]
    let _: std::io::Result<()> = bazhen_pid::next_leaves_lax_profile();
}

/// `env` without what the app added.
pub(crate) fn without_the_apps(env: Vec<(OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let mount = env
        .iter()
        .find(|(name, _)| name == "APPDIR")
        .map(|(_, value)| value.clone())
        .filter(|dir| is_mount(Path::new(dir)));
    env.into_iter()
        .filter(|(name, value)| !is_apps(name, value))
        .filter_map(|(name, value)| match &mount {
            Some(mount) if LISTS.iter().any(|list| name == *list) => {
                Some((name, outside(&value, Path::new(mount))?))
            }
            _ => Some((name, value)),
        })
        .collect()
}

fn is_apps(name: &OsStr, value: &OsStr) -> bool {
    name.as_bytes().starts_with(ELECTRON)
        || APPS.iter().any(|apps| name == *apps)
        || APPS_VALUES
            .iter()
            .any(|(apps, set)| name == *apps && value == *set)
        || name == "XPC_SERVICE_NAME" && is_apps_service(value)
}

/// Whether launchd calls our app so: `application.<its id>.<numbers>`.
fn is_apps_service(service: &OsStr) -> bool {
    let id = service.as_bytes().strip_prefix(b"application.");
    id.and_then(|id| id.strip_prefix(APP_ID.as_bytes()))
        .is_some_and(|numbers| numbers.starts_with(b"."))
}

/// Whether `APPDIR` can be a package's folder: people set it for reasons of their own too.
fn is_mount(dir: &Path) -> bool {
    dir.is_absolute() && dir.components().any(|c| matches!(c, Component::Normal(_)))
}

/// The entries of `list` that are not in `mount`; none where nothing is left. The launcher also
/// leaves entries that are empty or relative, which would name whatever folder a program runs in.
fn outside(list: &OsStr, mount: &Path) -> Option<OsString> {
    let kept: Vec<_> = std::env::split_paths(list)
        .filter(|entry| entry.is_absolute() && !entry.starts_with(mount))
        .collect();
    if kept.is_empty() {
        return None;
    }
    std::env::join_paths(kept).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(env: &[(&str, &str)]) -> Vec<(String, String)> {
        let given = env.iter().map(|(n, v)| (n.into(), v.into())).collect();
        without_the_apps(given)
            .into_iter()
            .map(|(n, v)| (n.into_string().unwrap(), v.into_string().unwrap()))
            .collect()
    }

    fn owned(env: &[(&str, &str)]) -> Vec<(String, String)> {
        env.iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn takes_out_what_electron_and_an_appimage_set_and_leaves_the_persons_own_beside_it() {
        let persons = [
            ("HOME", "/home/u"),
            ("NODE_OPTIONS", "--max-old-space-size=4096"),
            ("CHROME_BIN", "/usr/bin/chromium"),
            ("ELECTRONICS", "1"),
            ("BAZHEN_HOME", "/b"),
        ];
        let apps = [
            ("ELECTRON_RUN_AS_NODE", "1"),
            ("CHROME_DESKTOP", "bazhen.desktop"),
            ("APPDIR", "/tmp/.mount_Bazhen"),
            ("APPIMAGE", "/home/u/Bazhen.AppImage"),
            ("ARGV0", "./Bazhen.AppImage"),
            ("OWD", "/home/u"),
        ];
        assert_eq!(cleaned(&[&persons[..], &apps].concat()), owned(&persons));
    }

    #[test]
    fn takes_out_what_electron_sets_only_where_it_has_the_value_electron_gives_it() {
        let electrons = [
            ("FC_FONTATIONS", "1"),
            ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
            ("NO_AT_BRIDGE", "1"),
            ("EGL_PLATFORM", "wayland"),
        ];
        let persons = [
            ("FC_FONTATIONS", "0"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("NO_AT_BRIDGE", "0"),
            ("EGL_PLATFORM", "x11"),
        ];
        assert_eq!(cleaned(&electrons), owned(&[]));
        assert_eq!(cleaned(&persons), owned(&persons));
    }

    #[test]
    fn takes_out_what_a_mac_says_of_our_app_and_leaves_what_it_says_of_another() {
        let ours = [
            ("__CFBundleIdentifier", "dev.bazhen.app"),
            (
                "XPC_SERVICE_NAME",
                "application.dev.bazhen.app.3252274.3252813",
            ),
            ("MallocNanoZone", "0"),
        ];
        let others = [
            ("__CFBundleIdentifier", "com.apple.Terminal"),
            ("XPC_SERVICE_NAME", "application.dev.bazhen.apprentice.1.2"),
            ("MallocNanoZone", "1"),
            ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0"),
        ];
        assert_eq!(cleaned(&ours), owned(&[]));
        assert_eq!(cleaned(&others), owned(&others));
    }

    /// As electron-builder's launcher leaves them, in an older version and in today's.
    #[test]
    fn takes_an_appimages_folders_out_of_each_list_and_a_list_with_nothing_else_whole() {
        let mount = "/tmp/.mount_Bazhen";
        let given = [
            ("APPDIR", mount),
            (
                "PATH",
                "/tmp/.mount_Bazhen:/tmp/.mount_Bazhen/usr/sbin:/home/u/bin:/usr/bin",
            ),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_Bazhen/usr/share/:./share/:/usr/share/gnome:/usr/share/::/usr/share/gnome/",
            ),
            ("LD_LIBRARY_PATH", "/tmp/.mount_Bazhen/usr/lib:"),
            (
                "GSETTINGS_SCHEMA_DIR",
                "/tmp/.mount_Bazhen/usr/share/glib-2.0/schemas:/opt/schemas",
            ),
        ];
        assert_eq!(
            cleaned(&given),
            owned(&[
                ("PATH", "/home/u/bin:/usr/bin"),
                (
                    "XDG_DATA_DIRS",
                    "/usr/share/gnome:/usr/share/:/usr/share/gnome/"
                ),
                ("GSETTINGS_SCHEMA_DIR", "/opt/schemas"),
            ])
        );
    }

    #[test]
    fn leaves_the_lists_as_they_are_where_no_appdir_or_one_that_is_no_packages_folder_is_set() {
        let lists = [
            ("PATH", "bin::/srv/app/bin:/usr/bin"),
            ("LD_LIBRARY_PATH", ""),
        ];
        for dir in [None, Some(""), Some("/"), Some("//"), Some("srv/app")] {
            let appdir = dir.map(|dir| ("APPDIR", dir));
            let given: Vec<_> = appdir.into_iter().chain(lists).collect();
            assert_eq!(cleaned(&given), owned(&lists), "{dir:?}");
        }
    }

    #[test]
    fn takes_a_folder_for_the_packages_by_its_whole_name() {
        let given = [
            ("APPDIR", "/tmp/.mount_ab/"),
            ("PATH", "/tmp/.mount_abc/bin:/tmp/.mount_ab/bin:/usr/bin"),
        ];
        assert_eq!(
            cleaned(&given),
            owned(&[("PATH", "/tmp/.mount_abc/bin:/usr/bin")])
        );
    }
}
