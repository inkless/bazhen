//! The `AppArmor` profile of the desktop app is for the app alone, so what is started next can be
//! made to leave it. It is one that limits nothing, and only such a one is left: a profile that
//! limits its program is the person's, or a container's, and holds for Bazhen as well.

use std::path::Path;
use std::{fs, io};

/// What `AppArmor` holds of this thread. Not there, or not to be read, where it doesn't run.
const OWN: &str = "/proc/thread-self/attr/apparmor";
/// What it calls a program in no profile, and what it says after the name of one that limits nothing.
const NONE: &str = "unconfined";

/// The profile that limits nothing which this thread is in; none where it is in none or another.
#[must_use]
pub fn lax_profile() -> Option<String> {
    lax_profile_in(Path::new(OWN))
}

/// Has the program this thread starts next be in no profile, where this thread is in one that limits
/// nothing. In no profile or another, there is nothing to do.
///
/// # Errors
///
/// When `AppArmor` refuses. What is started then is in the profile as well.
pub fn next_leaves_lax_profile() -> io::Result<()> {
    leave(Path::new(OWN))
}

fn lax_profile_in(own: &Path) -> Option<String> {
    let said = fs::read_to_string(own.join("current")).ok()?;
    let (name, mode) = said.trim_end().rsplit_once(" (")?;
    (mode.strip_suffix(')') == Some(NONE)).then(|| name.to_owned())
}

fn leave(own: &Path) -> io::Result<()> {
    if lax_profile_in(own).is_none() {
        return Ok(());
    }
    // In one write, as the kernel takes it.
    fs::write(own.join("exec"), format!("exec {NONE}"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A folder like the kernel's for a thread that is in `current`, with nothing asked for yet.
    fn thread_in(name: &str, current: &str) -> PathBuf {
        let own = std::env::temp_dir().join(format!("bz-profile-{name}-{}", std::process::id()));
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("current"), current).unwrap();
        fs::write(own.join("exec"), "").unwrap();
        own
    }

    /// What a thread in `current` asks for, for what it starts next.
    fn asks(name: &str, current: &str) -> String {
        let own = thread_in(name, current);
        leave(&own).unwrap();
        let asked = fs::read_to_string(own.join("exec")).unwrap();
        fs::remove_dir_all(own).unwrap();
        asked
    }

    #[test]
    fn asks_for_no_profile_out_of_one_that_limits_nothing() {
        assert_eq!(
            asks("lax", "io.github.bazhen.app (unconfined)\n"),
            "exec unconfined"
        );
    }

    #[test]
    fn asks_for_nothing_in_no_profile_or_one_that_limits_its_program() {
        assert_eq!(asks("none", "unconfined\n"), "");
        assert_eq!(asks("strict", "containers-default (enforce)\n"), "");
        assert_eq!(asks("told", "mine (complain)\n"), "");
    }

    #[test]
    fn names_only_a_profile_that_limits_nothing() {
        for (said, name) in [
            ("a b (unconfined)\n", Some("a b")),
            ("mine (enforce)\n", None),
            ("unconfined\n", None),
            ("", None),
        ] {
            let own = thread_in("named", said);
            assert_eq!(lax_profile_in(&own).as_deref(), name, "{said:?}");
            fs::remove_dir_all(own).unwrap();
        }
    }

    #[test]
    fn has_nothing_to_do_where_apparmor_doesnt_run() {
        let nowhere = Path::new("/nonexistent/apparmor");
        assert_eq!(lax_profile_in(nowhere), None);
        leave(nowhere).unwrap();
    }
}
