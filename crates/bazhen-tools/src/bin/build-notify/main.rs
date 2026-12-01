//! `scripts/xtask.sh build-notify [<dir>]`: builds Bazhen.app, the macOS notifier the daemon
//! launches, into `<dir>` (apps/notify-mac/dist by default). Skipped, and still exiting 0, off
//! macOS or without Xcode's command-line tools: notifications are optional, and `bazhen doctor`
//! says when the app is missing. Never committed; it is built on the machine that runs it.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use bazhen_rails::{Env, remove_own_link, root_of};

const APP_NAME: &str = "Bazhen.app";

/// One command of the build: the program and its arguments.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    program: PathBuf,
    args: Vec<OsString>,
}

/// The commands that build the app into `out`, in order: compile, check itself, then sign.
fn build_steps(source: &Path, out: &Path) -> Vec<Step> {
    let app = out.join(APP_NAME);
    let binary = app.join("Contents").join("MacOS").join("bazhen-notify");
    let args = |args: &[&OsStr]| args.iter().map(|a| a.to_os_string()).collect();
    vec![
        Step {
            program: "swiftc".into(),
            args: args(&[
                "-O".as_ref(),
                "-o".as_ref(),
                binary.as_os_str(),
                source.join("main.swift").as_os_str(),
            ]),
        },
        // Its parser and inbox URL checks, run straight from the binary: no LaunchServices, so no
        // notification and no permission prompt.
        Step {
            program: binary.clone(),
            args: args(&["--self-test".as_ref()]),
        },
        // macOS keys the notification permission by bundle id, not by signature: an ad-hoc one
        // has no identity of its own. It seals the bundle, since Apple silicon runs only signed
        // code.
        Step {
            program: "codesign".into(),
            args: args(&[
                "--force".as_ref(),
                "--sign".as_ref(),
                "-".as_ref(),
                app.as_os_str(),
            ]),
        },
    ]
}

/// The files the bundle takes from `source` as they are, each with where it goes in `app`: the
/// plist, and the icon it names (`CFBundleIconFile`), built from `icon.svg`.
fn bundled(source: &Path, app: &Path) -> [(PathBuf, PathBuf); 2] {
    let contents = app.join("Contents");
    [
        (source.join("Info.plist"), contents.join("Info.plist")),
        (
            source.join("AppIcon.icns"),
            contents.join("Resources").join("AppIcon.icns"),
        ),
    ]
}

/// Why the app can't be built on `os`, or `None` when it can.
fn cannot_build(os: &str, has_swiftc: impl FnOnce() -> bool) -> Option<&'static str> {
    if os != "macos" {
        return Some("not macOS");
    }
    (!has_swiftc()).then_some("swiftc not found (xcode-select --install)")
}

/// No compiler is an answer, not an error: the build is skipped.
fn has_swiftc() -> bool {
    Command::new("swiftc")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn build(source: &Path, out: &Path) -> Result<PathBuf, String> {
    let app = out.join(APP_NAME);
    let contents = app.join("Contents");
    let failed = |what: &str, e: io::Error| format!("{what}: {e}");
    fs::create_dir_all(contents.join("MacOS"))
        .map_err(|e| failed(&contents.join("MacOS").display().to_string(), e))?;
    for (from, to) in bundled(source, &app) {
        let shown = from.display().to_string();
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| failed(&parent.display().to_string(), e))?;
        }
        fs::copy(&from, &to).map_err(|e| failed(&shown, e))?;
    }
    for step in build_steps(source, out) {
        let shown = step.program.display().to_string();
        let status = Command::new(&step.program)
            .args(&step.args)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| failed(&shown, e))?;
        if !status.success() {
            return Err(format!("{shown} {status}"));
        }
    }
    Ok(app)
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let Some(root) = root_of(&env) else {
        // Nowhere left to report a write to stderr that failed.
        writeln!(
            stderr,
            "build-notify: run it as scripts/xtask.sh build-notify."
        )
        .ok();
        return ExitCode::from(2);
    };
    remove_own_link(&env, &root);
    let source = root.join("apps").join("notify-mac");
    let out = std::env::args_os()
        .nth(1)
        .map_or_else(|| source.join("dist"), PathBuf::from);
    if let Some(skip) = cannot_build(std::env::consts::OS, has_swiftc) {
        writeln!(
            stdout,
            "build-notify: skipped ({skip}); no desktop notifications on this machine"
        )
        .ok();
        return ExitCode::SUCCESS;
    }
    match build(&source, &out) {
        Ok(app) => {
            writeln!(stdout, "build-notify: built {}", app.display()).ok();
            ExitCode::SUCCESS
        }
        Err(why) => {
            writeln!(stderr, "build-notify: {why}").ok();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_the_app_into_the_output_directory_runs_its_self_test_then_signs_it() {
        let steps: Vec<(PathBuf, Vec<OsString>)> =
            build_steps(Path::new("/src"), Path::new("/out"))
                .into_iter()
                .map(|s| (s.program, s.args))
                .collect();
        let binary = "/out/Bazhen.app/Contents/MacOS/bazhen-notify";
        let os = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(
            steps,
            vec![
                (
                    "swiftc".into(),
                    os(&["-O", "-o", binary, "/src/main.swift"])
                ),
                (binary.into(), os(&["--self-test"])),
                (
                    "codesign".into(),
                    os(&["--force", "--sign", "-", "/out/Bazhen.app"])
                ),
            ]
        );
    }

    /// The `CFBundleIconFile` a plist names, read as plainly as the plist is written.
    fn icon_file(plist: &str) -> Option<&str> {
        let after = plist.split("<key>CFBundleIconFile</key>").nth(1)?;
        let value = after.split("<string>").nth(1)?.split("</string>").next()?;
        Some(value.trim())
    }

    #[test]
    fn bundles_the_plist_and_the_icon_it_names_where_macos_looks_for_them() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notify-mac");
        let [(plist_from, plist_to), (icon_from, icon_to)] =
            bundled(&source, Path::new("/out/Bazhen.app"));
        let plist = fs::read_to_string(&plist_from).unwrap_or_default();
        let named = icon_file(&plist);
        assert!(named.is_some(), "{} names no icon", plist_from.display());
        assert_eq!(plist_to, Path::new("/out/Bazhen.app/Contents/Info.plist"));
        assert_eq!(
            icon_to.parent(),
            Some(Path::new("/out/Bazhen.app/Contents/Resources"))
        );
        assert_eq!(icon_to.file_stem().and_then(OsStr::to_str), named);
        assert_eq!(icon_to.extension(), Some(OsStr::new("icns")));
        assert_eq!(icon_from.file_name(), icon_to.file_name());
        assert!(icon_from.is_file(), "{} is missing", icon_from.display());
    }

    #[test]
    fn skips_the_build_off_macos_and_on_a_mac_without_a_swift_compiler() {
        assert_eq!(
            [
                cannot_build("linux", || true),
                cannot_build("macos", || false),
                cannot_build("macos", || true),
            ],
            [
                Some("not macOS"),
                Some("swiftc not found (xcode-select --install)"),
                None
            ]
        );
    }
}
