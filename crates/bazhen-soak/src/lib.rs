//! The holder soak: a real daemon on holders under hours of load and churn, and the verdict on what
//! it recorded (docs/standards/testing.md § The holder soak).

use std::path::{Path, PathBuf};

mod driver;
pub mod event;
pub mod judge;
pub mod profile;
pub mod run;
pub mod sample;
pub mod screen;
mod smoke;
pub mod worker;

/// Refuses off a disposable host, before a run makes anything: its holders signal every process
/// in their sessions as they close.
fn on_a_disposable_host() -> Result<(), String> {
    if bazhen_rails::sandboxed() {
        Ok(())
    } else {
        Err(
            "a soak runs only on a disposable host: its holders signal every process in their \
             sessions as they close; make soak-vm runs one on a VM"
                .to_owned(),
        )
    }
}

/// `bazhen-soak run …`: a run, refused off a disposable host, into the directory it names, which
/// is then judged; or, with `--judge <dir>`, that directory judged again. The directory to judge,
/// and whether to save the verdict there, as a run does.
///
/// # Errors
///
/// The usage, a refusal off a disposable host, or why the run couldn't start.
pub fn soak(args: &[String]) -> Result<(PathBuf, bool), String> {
    use driver::profile::{Asked, parse};
    let stamp = jiff::Timestamp::now().to_string().replace([':', '.'], "-");
    match parse(args, &stamp)? {
        Asked::Judge(dir) => Ok((dir, false)),
        Asked::Run {
            profile,
            out,
            faults,
            heads,
        } => {
            on_a_disposable_host()?;
            let _ = writeln_out(&format!(
                "soak: {}, {} h measured, into {}",
                profile.name,
                profile.hours,
                out.display()
            ));
            Ok((driver::run(*profile, &out, faults, heads.as_deref())?, true))
        }
    }
}

/// `bazhen-soak smoke [--out dir]`: a clean smoke run, then one with both faults, refused off a
/// disposable host, into the directory it names or one of its own: what either broke of what it
/// promises, or nothing if both held (`smoke`).
///
/// # Errors
///
/// The usage, a refusal off a disposable host, or why a run couldn't start or be judged.
pub fn smoke(args: &[String]) -> Result<Vec<String>, String> {
    const USAGE: &str = "usage: bazhen-soak smoke [--out dir]";
    let runs = match args {
        [] => std::env::temp_dir().join(format!("bz-soak-smoke-{}", std::process::id())),
        [flag, dir] if flag == "--out" => PathBuf::from(dir),
        _ => return Err(USAGE.to_owned()),
    };
    on_a_disposable_host()?;
    smoke::smoke(&runs)
}

/// Judges the run in `dir` by the profile its `profile.json` names, saving the verdict beside it as
/// `verdict.json` and `verdict.txt` if `save`.
///
/// # Errors
///
/// Why the run's records couldn't be read, or the verdict saved.
pub fn judged(dir: &Path, save: bool) -> Result<judge::Verdict, String> {
    let options = run::options(dir).map_err(|e| e.to_string())?;
    let events = run::read(dir).map_err(|e| e.to_string())?;
    let verdict = judge::judge(&events, &options);
    if save {
        let json = serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?;
        let text = judge::report(&verdict);
        for (name, body) in [("verdict.json", json), ("verdict.txt", text)] {
            let path = dir.join(name);
            std::fs::write(&path, format!("{body}\n"))
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
        }
    }
    Ok(verdict)
}

fn writeln_out(line: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    writeln!(std::io::stdout(), "{line}")
}
