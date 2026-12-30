//! `bazhen-daemon put-back [<copy>]`: this build takes the database back that a newer one changed, from the
//! copy made before, which `bazhen update` asks of the older version where the newer one doesn't start.
//! Where this build can open the database, nothing moves. It starts nothing.

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

use bazhen_client::paths::{Inputs, resolve};
use bazhen_daemon::layer::Layer;
use bazhen_store::{Fit, NotPutBack};

/// How long another that starts, or has the database open, is waited for.
const WAIT: Duration = Duration::from_mins(1);
/// How often a database that another has open is tried again.
const RETRY: Duration = Duration::from_millis(500);
/// How it exits where a Bazhen kept the locks: whether that one stays has to be seen first. sysexits'
/// `EX_TEMPFAIL`, as a daemon's own start.
const HELD: u8 = 75;

/// Why nothing moved.
enum Not {
    Held(String),
    Put(String),
}

/// Prints, in a line of JSON, where the newer one's database is from then on, if this build couldn't open
/// it; or why nothing moved.
pub(crate) fn run(copy: Option<&OsStr>) -> ExitCode {
    let (why, code) = match done(copy.map(Path::new), WAIT) {
        Ok(aside) => {
            let said = serde_json::json!({ "aside": aside });
            let printed = writeln!(std::io::stdout(), "{said}");
            return ExitCode::from(u8::from(printed.is_err()));
        }
        Err(Not::Held(why)) => (why, HELD),
        Err(Not::Put(why)) => (why, 1),
    };
    let _ = writeln!(std::io::stderr(), "{why}");
    ExitCode::from(code)
}

fn done(copy: Option<&Path>, wait: Duration) -> Result<Option<PathBuf>, Not> {
    let uid = rustix::process::getuid().as_raw();
    let paths = resolve(&Inputs::current(None, uid)).map_err(|why| Not::Put(why.to_string()))?;
    let database = Path::new(&paths.data).join("bazhen.db");
    let unread = |why: &dyn std::fmt::Display| {
        Not::Put(format!("{} can't be read: {why}", database.display()))
    };
    // Before the locks, which make the folders they are in.
    if !database.try_exists().map_err(|why| unread(&why))? {
        return Ok(None);
    }
    let begun = Instant::now();
    let _locks = bazhen_daemon::hold_as_a_start(&paths, uid, wait).map_err(Not::Held)?;
    let layers: Vec<_> = bazhen_daemon_bin::LAYERS
        .iter()
        .map(Layer::segment)
        .collect();
    let fit = loop {
        match bazhen_store::fit(&database, &layers).map_err(NotPutBack::from) {
            Err(NotPutBack::InUse) if begun.elapsed() < wait => sleep(RETRY),
            fit => break fit.map_err(|why| unread(&why))?,
        }
    };
    if fit != Fit::TooNew {
        return Ok(None);
    }
    let copy = copy.ok_or_else(|| {
        let data = &paths.data;
        Not::Put(format!("There is no new copy of the database in {data}."))
    })?;
    loop {
        match bazhen_store::put_back(&database, copy, &layers) {
            Err(NotPutBack::InUse) if begun.elapsed() < wait => sleep(RETRY),
            put => return put.map(Some).map_err(|why| Not::Put(why.to_string())),
        }
    }
}
