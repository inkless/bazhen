//! `bazhen-daemon since <copy>`, `try-carry <copy>` and `carry <copy>`: what `bazhen rollback` asks of the
//! version it leaves, before the older one takes the database back from that copy. Each prints a line of
//! JSON, and starts nothing.

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use bazhen_client::paths::{Inputs, Paths, resolve};
use serde_json::{Value, json};

/// How long another that starts is waited for.
const WAIT: Duration = Duration::from_mins(1);

/// Does what `verb` says with `copy`; nothing where it is none of these.
pub(crate) fn run(verb: &OsStr, copy: &OsStr) -> Option<ExitCode> {
    let does = match verb.to_str()? {
        "since" => since,
        "try-carry" => try_carry,
        "carry" => carry,
        _ => return None,
    };
    let uid = rustix::process::getuid().as_raw();
    let done = resolve(&Inputs::current(None, uid))
        .map_err(|why| why.to_string())
        .and_then(|paths| does(&paths, Path::new(copy)));
    Some(match done {
        Ok(said) => ExitCode::from(u8::from(writeln!(std::io::stdout(), "{said}").is_err())),
        Err(why) => {
            let _ = writeln!(std::io::stderr(), "{why}");
            ExitCode::FAILURE
        }
    })
}

fn database(paths: &Paths) -> PathBuf {
    Path::new(&paths.data).join("bazhen.db")
}

fn since(paths: &Paths, copy: &Path) -> Result<Value, String> {
    let read = bazhen_store::since(&database(paths), copy, bazhen_work::tasks_since);
    let (core, tasks) = read.map_err(|why| why.to_string())?;
    Ok(json!({ "tasks": tasks, "core": core }))
}

fn try_carry(paths: &Paths, copy: &Path) -> Result<Value, String> {
    let second = bazhen_store::try_carry(&database(paths), copy, bazhen_work::CARRIED);
    Ok(json!({ "second": second.map_err(|why| why.to_string())? }))
}

fn carry(paths: &Paths, copy: &Path) -> Result<Value, String> {
    let uid = rustix::process::getuid().as_raw();
    let _locks = bazhen_daemon::hold_as_a_start(paths, uid, WAIT)?;
    let untouched = bazhen_store::carry(&database(paths), copy, bazhen_work::CARRIED);
    Ok(json!({ "untouched": untouched.map_err(|why| why.to_string())? }))
}
