//! The `bazhen` a new terminal of the person's would run, for the desktop app, whose own environment
//! doesn't say. It is only looked for: nothing of it is run.

use std::ffi::OsStr;
use std::io::Write;
use std::process::ExitCode;

use bazhen_client::layout;
use bazhen_host_guard::Kept;
use bazhen_protocol::daemon::AppFind;

use crate::env::login::Whence;
use crate::env::{Answered, Asks, Env, Here, rules_on_login};
use crate::search::Search;

/// What the daemon's program is given to look for it: the words `bazhen` is, too.
pub const ARGS: [&str; 2] = ["find", "--login-env"];
const PROGRAM: &str = "bazhen";

/// Prints what the login shell says of it in one line of JSON; or, where it couldn't be asked at all,
/// why, on stderr.
pub fn run() -> ExitCode {
    let line = asked().and_then(|found| serde_json::to_string(&found).map_err(|e| e.to_string()));
    let printed = match line {
        Ok(line) => writeln!(std::io::stdout(), "{line}").is_ok(),
        Err(why) => {
            // Output that can't be written has no one to tell.
            let _ = writeln!(std::io::stderr(), "{why}");
            false
        }
    };
    ExitCode::from(u8::from(!printed))
}

/// Asks this computer's login shell, away from the terminal this was run in, if any: a shell with job
/// control would stop itself in that one's background.
fn asked() -> Result<AppFind, String> {
    // Before the shell is started: it is ended by its group, which only an unreaped child holds.
    let _: Kept = bazhen_host_guard::keep_exited_children()
        .map_err(|e| format!("bazhen can't keep its exited children: {e}"))?;
    let printer = layout::program().map_err(|e| format!("bazhen can't find itself: {e}"))?;
    if rustix::process::setsid().is_err() && std::fs::File::open("/dev/tty").is_ok() {
        return Err("bazhen can't leave the terminal it was run in".to_owned());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("bazhen can't start its runtime: {e}"))?;
    Ok(runtime.block_on(find(&std::env::vars_os().collect(), &Here::new(printer))))
}

/// What the login shell says of it, started from `starter` as `bazhen start --login-env` starts it.
async fn find(starter: &Env, asks: &dyn Asks) -> AppFind {
    let rules = rules_on_login();
    let Answered { shell, env, .. } = asks.ask(starter, Whence::of(starter), &rules).await;
    let (env, failed) = match env {
        Ok(answered) => (answered.filtered.env, None),
        Err(why) => (Env::new(), Some(why.why().to_owned())),
    };
    let text = |value: std::ffi::OsString| value.into_string().ok();
    AppFind {
        shell,
        path: env.get(OsStr::new("PATH")).cloned().and_then(text),
        bazhen: Search::of(&env)
            .find_as_named(PROGRAM)
            .and_then(|bazhen| text(bazhen.into())),
        failed,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;
    use crate::testing::{Echo, TempDir, runtime};

    /// What is said where the login shell has `env`, each value with the folder of the test's own in
    /// place of `<dir>`, and in what is said the other way round.
    fn said(dir: &TempDir, env: &[(&str, &str)]) -> AppFind {
        let folder = dir.path().to_str().unwrap();
        let env = env
            .iter()
            .map(|(name, value)| (name.into(), value.replace("<dir>", folder).into()))
            .collect();
        let hidden = |said: Option<String>| said.map(|said| said.replace(folder, "<dir>"));
        let found = runtime().block_on(find(&env, &Echo));
        AppFind {
            path: hidden(found.path),
            bazhen: hidden(found.bazhen),
            ..found
        }
    }

    fn found(path: Option<&str>, bazhen: Option<&str>, failed: Option<&str>) -> AppFind {
        AppFind {
            shell: Echo::SHELL.to_owned(),
            path: path.map(str::to_owned),
            bazhen: bazhen.map(str::to_owned),
            failed: failed.map(str::to_owned),
        }
    }

    /// Puts a program at `path` in `dir`, one that can be run where `runs`.
    fn put(dir: &TempDir, path: &str, runs: bool) {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "").unwrap();
        fs::set_permissions(
            &file,
            fs::Permissions::from_mode(if runs { 0o755 } else { 0o644 }),
        )
        .unwrap();
    }

    #[test]
    fn names_the_first_bazhen_on_the_shells_path_that_can_be_run() {
        let dir = TempDir::new("find");
        put(&dir, "notes/bazhen", false);
        put(&dir, "brew/bin/bazhen", true);
        put(&dir, "later/bazhen", true);
        let path = "<dir>/none:<dir>/notes:<dir>/brew/bin:<dir>/later";
        assert_eq!(
            said(&dir, &[("PATH", path)]),
            found(Some(path), Some("<dir>/brew/bin/bazhen"), None)
        );
    }

    #[test]
    fn names_a_link_by_its_own_name_and_never_what_it_leads_to() {
        let dir = TempDir::new("find-link");
        put(&dir, "manager/shim", true);
        fs::create_dir(dir.path().join("bin")).unwrap();
        symlink("../manager/shim", dir.path().join("bin/bazhen")).unwrap();
        assert_eq!(
            said(&dir, &[("PATH", "<dir>/bin")]).bazhen.as_deref(),
            Some("<dir>/bin/bazhen")
        );
    }

    #[test]
    fn says_the_path_alone_where_nothing_on_it_is_a_bazhen() {
        let dir = TempDir::new("find-none");
        fs::create_dir(dir.path().join("bin")).unwrap();
        symlink("gone", dir.path().join("bin/bazhen")).unwrap();
        assert_eq!(
            [said(&dir, &[("PATH", "<dir>/bin")]), said(&dir, &[])],
            [
                found(Some("<dir>/bin"), None, None),
                found(None, None, None)
            ]
        );
    }

    #[test]
    fn says_why_the_shell_gave_no_answer_and_nothing_of_the_starters_own_path() {
        let dir = TempDir::new("find-hangs");
        put(&dir, "bin/bazhen", true);
        assert_eq!(
            said(&dir, &[("PATH", "<dir>/bin"), ("HANGS", "1")]),
            found(None, None, Some("it didn't answer within 10 s"))
        );
    }
}
