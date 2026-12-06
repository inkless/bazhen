//! `bazhen-soak --judge <dir> [--save]`: judges a soak run's directory by the profile its
//! `profile.json` names, prints the verdict, and exits 0 if it passed. `--save` also writes
//! `verdict.json` and `verdict.txt` into the directory, as a run does at its end.
//!
//! `bazhen-soak worker <mode> <name> <jsonl> [options]`: the program each soak terminal runs
//! (`bazhen_soak::worker`).
//!
//! `bazhen-soak run [--profile p] [--hours n] [--out dir] [--fault f]…`: a soak run, on a
//! disposable host only, then its verdict, saved beside it (`bazhen_soak::soak`).

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bazhen_soak::judge::{judge, report};
use bazhen_soak::{run, worker};

const USAGE: &str =
    "usage: bazhen-soak run … | bazhen-soak --judge <dir> [--save] | bazhen-soak worker …";

#[derive(Debug, PartialEq, Eq)]
struct Judging {
    dir: PathBuf,
    save: bool,
}

/// Whether `dir` names a directory rather than being a flag in its place.
fn a_dir(dir: &OsString) -> bool {
    !dir.to_string_lossy().starts_with("--")
}

fn parse(args: &[OsString]) -> Option<Judging> {
    match args {
        [flag, dir] if flag == "--judge" && a_dir(dir) => Some(Judging {
            dir: dir.into(),
            save: false,
        }),
        [flag, dir, save] | [save, flag, dir]
            if flag == "--judge" && save == "--save" && a_dir(dir) =>
        {
            Some(Judging {
                dir: dir.into(),
                save: true,
            })
        }
        _ => None,
    }
}

fn say(line: &str) {
    // Nothing is left to tell of a stderr that can't be written.
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn judged(dir: &Path, save: bool) -> Result<bool, String> {
    let options = run::options(dir).map_err(|e| e.to_string())?;
    let events = run::read(dir).map_err(|e| e.to_string())?;
    let verdict = judge(&events, &options);
    let text = report(&verdict);
    if save {
        let json = serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?;
        for (name, body) in [("verdict.json", json), ("verdict.txt", text.clone())] {
            let path = dir.join(name);
            std::fs::write(&path, format!("{body}\n"))
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
        }
    }
    writeln!(std::io::stdout(), "{text}").map_err(|e| format!("writing the verdict: {e}"))?;
    Ok(verdict.pass)
}

fn work(args: &[OsString]) -> ExitCode {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match worker::parse(&args) {
        Err(why) => {
            say(&why);
            ExitCode::from(2)
        }
        Ok(options) => match worker::run::run(options) {
            Err(why) => {
                say(&format!("bazhen-soak worker: {why}"));
                ExitCode::from(1)
            }
        },
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let judging = match args.split_first() {
        Some((first, rest)) if first == "worker" => return work(rest),
        Some((first, rest)) if first == "run" => {
            let rest: Vec<String> = rest
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            match bazhen_soak::soak(&rest) {
                Ok((dir, save)) => Judging { dir, save },
                Err(why) => {
                    say(&format!("bazhen-soak: {why}"));
                    return ExitCode::from(2);
                }
            }
        }
        _ => {
            let Some(judging) = parse(&args) else {
                say(USAGE);
                return ExitCode::from(2);
            };
            judging
        }
    };
    let Judging { dir, save } = judging;
    match judged(&dir, save) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(why) => {
            say(&format!("bazhen-soak: {why}"));
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn judges_the_directory_it_names_saving_the_verdict_only_when_asked() {
        let judging = |dir: &str, save| {
            Some(Judging {
                dir: dir.into(),
                save,
            })
        };
        assert_eq!(parse(&args(&["--judge", "d"])), judging("d", false));
        assert_eq!(
            parse(&args(&["--judge", "d", "--save"])),
            judging("d", true)
        );
        assert_eq!(
            parse(&args(&["--save", "--judge", "d"])),
            judging("d", true)
        );
        assert_eq!(parse(&args(&["d"])), None);
        assert_eq!(parse(&args(&["--judge"])), None);
        assert_eq!(parse(&args(&["--judge", "--save"])), None);
    }
}
