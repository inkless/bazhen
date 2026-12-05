//! A run's directory read back as its records, a line at a time, so a run is held as its records
//! and never also as its text.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::event::{Event, JUDGED_KINDS};
use crate::profile::{self, Options};

/// A run that can't be judged as it was recorded.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("reading {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}:{line} is an attach whose markers aren't runs")]
    NotRuns { path: PathBuf, line: usize },
    #[error("{path}:{line} is an attach that doesn't say when it was last read")]
    NoUntil { path: PathBuf, line: usize },
    #[error(
        "{path}:{line} is a sample that doesn't say when it was listed, as runs recorded before \
         samples did: run the soak again to judge it"
    )]
    NotListed { path: PathBuf, line: usize },
    #[error("{path}:{line} is a {kind} the judge can't read: {why}")]
    Malformed {
        path: PathBuf,
        line: usize,
        kind: String,
        why: serde_json::Error,
    },
    #[error("{0}/profile.json names no profile")]
    NoProfile(PathBuf),
    #[error("{path} is not JSON: {why}")]
    NotJson {
        path: PathBuf,
        why: serde_json::Error,
    },
}

/// The largest integer an `f64` holds with every integer below it: JavaScript's
/// `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn safe_integer(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .filter(|n| n.fract() == 0.0 && n.abs() <= MAX_SAFE_INTEGER)
}

/// Whether `value` is runs of marker numbers: pairs of whole numbers, each first no more than its
/// last.
fn marker_runs(value: Option<&Value>) -> bool {
    value.and_then(Value::as_array).is_some_and(|runs| {
        runs.iter()
            .all(|run| match run.as_array().map(Vec::as_slice) {
                Some([first, last]) => safe_integer(first)
                    .zip(safe_integer(last))
                    .is_some_and(|(first, last)| first <= last),
                _ => false,
            })
    })
}

/// One line as a record, none for one torn or not a record, as a run cut short leaves; or why a
/// record would be judged wrong.
fn record(text: &str, path: &Path, line: usize) -> Result<Option<Event>, Error> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Ok(None);
    };
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    let (Some(kind), Some(t)) = (
        object.get("kind").and_then(Value::as_str),
        object.get("t").and_then(Value::as_f64),
    ) else {
        return Ok(None);
    };
    let at = || (path.to_owned(), line);
    if kind == "attach" {
        if !(marker_runs(object.get("snapshot")) && marker_runs(object.get("stream"))) {
            let (path, line) = at();
            return Err(Error::NotRuns { path, line });
        }
        if !object.get("until").is_some_and(Value::is_number) {
            let (path, line) = at();
            return Err(Error::NoUntil { path, line });
        }
    }
    if kind == "sample" && !object.get("listed").is_some_and(Value::is_number) {
        let (path, line) = at();
        return Err(Error::NotListed { path, line });
    }
    if !JUDGED_KINDS.contains(&kind) {
        return Ok(Some(Event::Other { t }));
    }
    let kind = kind.to_owned();
    serde_json::from_value::<Event>(value)
        .map(Some)
        .map_err(|why| {
            let (path, line) = at();
            Error::Malformed {
                path,
                line,
                kind,
                why,
            }
        })
}

fn read_file(path: &Path, events: &mut Vec<Event>) -> Result<(), Error> {
    let read_error = |source| Error::Read {
        path: path.to_owned(),
        source,
    };
    let mut reader = BufReader::new(File::open(path).map_err(read_error)?);
    let mut bytes = Vec::new();
    let mut line = 0;
    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes).map_err(read_error)? == 0 {
            return Ok(());
        }
        line += 1;
        let text = String::from_utf8_lossy(&bytes);
        if let Some(event) = record(text.trim_end_matches(['\n', '\r']), path, line)? {
            events.push(event);
        }
    }
}

/// Every record of the run in `dir`: the driver's, the echo timer's and each worker's, files in
/// that order and workers by name.
///
/// # Errors
///
/// A file that can't be read, a record of a kind the judge reads that doesn't hold what the judge
/// reads of it, or an attach or sample written before it recorded what the judge needs of it.
pub fn read(dir: &Path) -> Result<Vec<Event>, Error> {
    let mut files = vec![dir.join("events.jsonl"), dir.join("echo.jsonl")];
    let workers = dir.join("workers");
    if workers.exists() {
        let entries = std::fs::read_dir(&workers).map_err(|source| Error::Read {
            path: workers.clone(),
            source,
        })?;
        let mut named: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
            .collect();
        named.sort();
        files.extend(named);
    }
    let mut events = Vec::new();
    for file in files.iter().filter(|f| f.exists()) {
        read_file(file, &mut events)?;
    }
    Ok(events)
}

/// The bars of the profile the run in `dir` names in its `profile.json`.
///
/// # Errors
///
/// A `profile.json` that can't be read, isn't JSON, or names no profile and its hours.
pub fn options(dir: &Path) -> Result<Options, Error> {
    let path = dir.join("profile.json");
    let text = std::fs::read_to_string(&path).map_err(|source| Error::Read {
        path: path.clone(),
        source,
    })?;
    let saved: Value = serde_json::from_str(&text).map_err(|why| Error::NotJson { path, why })?;
    saved
        .get("name")
        .and_then(Value::as_str)
        .zip(saved.get("hours").and_then(Value::as_f64))
        .and_then(|(name, hours)| profile::options(name, hours))
        .ok_or_else(|| Error::NoProfile(dir.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Result<Option<Event>, Error> {
        record(text, Path::new("events.jsonl"), 7)
    }

    #[test]
    fn reads_the_drivers_records_then_the_echo_timers_then_each_workers_by_name() {
        let dir = std::env::temp_dir().join(format!("bz-soak-read-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("workers")).unwrap();
        for (file, t) in [
            ("workers/r1.jsonl", 4),
            ("echo.jsonl", 2),
            ("workers/f1.jsonl", 3),
            ("events.jsonl", 1),
            ("workers/notes.txt", 5),
        ] {
            let line = format!(r#"{{"kind":"note","t":{t}}}"#);
            std::fs::write(
                dir.join(file),
                format!("{line}\n{{\"kind\":\"probe\",\"t\":"),
            )
            .unwrap();
        }
        let times: Vec<f64> = read(&dir).unwrap().iter().map(Event::t).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(times, [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn skips_a_torn_line_and_one_that_is_no_record() {
        assert!(matches!(at(r#"{"kind":"open","t":1,"na"#), Ok(None)));
        assert!(matches!(at(r#"{"kind":"open"}"#), Ok(None)));
        assert!(matches!(at("[1,2]"), Ok(None)));
    }

    #[test]
    fn keeps_a_record_of_a_kind_it_does_not_judge_for_its_time() {
        assert_eq!(
            at(r#"{"kind":"note","t":5,"text":"x"}"#).ok().flatten(),
            Some(Event::Other { t: 5.0 })
        );
    }

    #[test]
    fn refuses_an_attach_whose_markers_are_not_runs() {
        for runs in ["[[3,2]]", "[[1.5,2]]", "[[1]]", r#"[["1",2]]"#, "{}"] {
            let line = format!(
                r#"{{"kind":"attach","t":1,"until":2,"name":"r1","snapshot":{runs},"stream":[]}}"#
            );
            assert!(
                matches!(at(&line), Err(Error::NotRuns { line: 7, .. })),
                "{runs}"
            );
        }
    }

    #[test]
    fn refuses_an_attach_that_does_not_say_when_it_was_last_read() {
        let line = r#"{"kind":"attach","t":1,"name":"r1","snapshot":[[1,2]],"stream":[]}"#;
        assert!(matches!(at(line), Err(Error::NoUntil { .. })));
    }

    #[test]
    fn refuses_a_record_of_a_kind_it_judges_that_it_cannot_read() {
        let line = r#"{"kind":"seam","t":5,"name":"r1"}"#;
        assert!(matches!(
            at(line),
            Err(Error::Malformed { line: 7, ref kind, .. }) if kind == "seam"
        ));
    }

    #[test]
    fn judges_every_kind_of_record_but_its_own_other() {
        let unknown = serde_json::from_str::<Event>(r#"{"kind":"nonesuch","t":1}"#)
            .err()
            .map_or_else(String::new, |e| e.to_string());
        let named: Vec<&str> = unknown.split('`').skip(3).step_by(2).collect();
        assert_eq!(named, JUDGED_KINDS, "{unknown}");
    }

    #[test]
    fn says_a_torn_profile_is_not_json() {
        let dir = std::env::temp_dir().join(format!("bz-soak-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("profile.json"), r#"{"name":"gate","hou"#).unwrap();
        let read = options(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(read, Err(Error::NotJson { .. })), "{read:?}");
    }

    #[test]
    fn refuses_a_sample_that_does_not_say_when_it_was_listed() {
        let line = r#"{"kind":"sample","t":1,"settled":false,"daemon":null,"holders":[],"terminals":[],"ptys":0}"#;
        let refused = at(line).err().map_or_else(String::new, |e| e.to_string());
        assert!(
            refused.contains("run the soak again to judge it"),
            "{refused}"
        );
    }
}
