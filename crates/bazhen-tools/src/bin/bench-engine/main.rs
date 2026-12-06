//! `scripts/xtask.sh bench-engine`: what the holder's terminal engine costs. Resident memory with
//! 10,000 rows of history at 160x50, for one engine and for 25, and how fast it takes a flood. It
//! replays generated streams through `target/release/bazhen-holder-replay`, which
//! `make bench-engine` builds first, and reads each run's resident set from `ps`.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use bazhen_rails::{Env, remove_own_link, root_of};

const COLS: usize = 160;
const ROWS: usize = 50;
const HISTORY_ROWS: usize = 10_000;
const MEGABYTE: usize = 1_048_576;

/// About `megabytes` of `line`, repeated, and no less.
fn flood(line: &str, megabytes: usize) -> String {
    line.repeat((megabytes * MEGABYTE).div_ceil(line.len().max(1)))
}

/// Writes about `megabytes` of `line` to `file` a megabyte at a time, never holding it all.
fn write_flood(file: &Path, line: &str, megabytes: usize) -> io::Result<()> {
    let piece = flood(line, 1);
    let mut out = File::create(file)?;
    for _ in 0..megabytes {
        out.write_all(piece.as_bytes())?;
    }
    out.flush()
}

/// The replay bin's report line.
#[derive(Debug, PartialEq)]
struct Report {
    engine_bytes: f64,
    history_bytes: f64,
    history_rows: f64,
    overflows: f64,
    mb_per_second: f64,
}

/// The report `line` holds, or why it isn't one, naming the field it lacks.
fn replay_report(line: &str) -> Result<Report, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(line).map_err(|e| format!("replay report isn't JSON: {e}"))?;
    let number = |field: &str| {
        parsed
            .get(field)
            .and_then(serde_json::Value::as_f64)
            .ok_or_else(|| format!("replay report lacks a number for {field}"))
    };
    Ok(Report {
        engine_bytes: number("engineBytes")?,
        history_bytes: number("historyBytes")?,
        history_rows: number("historyRows")?,
        overflows: number("overflows")?,
        mb_per_second: number("mbPerSecond")?,
    })
}

/// `bytes` in megabytes, to a tenth.
fn mb(bytes: f64) -> f64 {
    (bytes / 1_048_576.0 * 10.0).round() / 10.0
}

#[derive(Debug)]
struct Run {
    stream: &'static str,
    engines: u32,
    rss_mb: f64,
    report: Report,
}

/// What one engine of a stream costs, from a run of `engines` of them and the process floor: the
/// resident set over the floor, shared out, to a tenth of a megabyte.
fn per_engine(run: &Run, floor: &Run) -> String {
    let each = ((run.rss_mb - floor.rss_mb) / f64::from(run.engines) * 10.0).round() / 10.0;
    format!(
        "{}: {each} MB per engine = ({} MB for {} engines - {} MB process floor) / {}",
        run.stream, run.rss_mb, run.engines, floor.rss_mb, run.engines
    )
}

fn table(runs: &[Run]) -> String {
    let mut out = format!(
        "{:<22} {:>7} {:>8} {:>11} {:>10} {:>9} {:>9} {:>11}\n",
        "stream",
        "engines",
        "rss MB",
        "history rows",
        "history MB",
        "engine MB",
        "overflows",
        "MB/s"
    );
    for run in runs {
        let r = &run.report;
        writeln!(
            out,
            "{:<22} {:>7} {:>8} {:>11} {:>10} {:>9} {:>9} {:>11}",
            run.stream,
            run.engines,
            run.rss_mb,
            r.history_rows,
            mb(r.history_bytes),
            mb(r.engine_bytes),
            r.overflows,
            r.mb_per_second
        )
        .ok();
    }
    out
}

fn replay(binary: &Path, stream: &'static str, file: &Path, engines: u32) -> Result<Run, String> {
    let shown = binary.display();
    let mut child = Command::new(binary)
        .args([COLS, ROWS, HISTORY_ROWS].map(|n| n.to_string()))
        .arg(engines.to_string())
        .arg(file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("{shown}: {e}"))?;
    let mut line = String::new();
    let read = child
        .stdout
        .take()
        .map(|out| BufReader::new(out).read_line(&mut line));
    // The replay holds its engines until its stdin closes, so the resident set is read first.
    let rss = Command::new("ps")
        .args(["-o", "rss=", "-p", &child.id().to_string()])
        .stdin(Stdio::null())
        .output();
    drop(child.stdin.take());
    let status = child.wait().map_err(|e| format!("{shown}: {e}"))?;
    match read {
        Some(Ok(n)) if n > 0 => {}
        _ => return Err(format!("{shown} wrote no report and {status}")),
    }
    let rss = rss.map_err(|e| format!("ps: {e}"))?;
    let kilobytes: f64 = String::from_utf8_lossy(&rss.stdout)
        .trim()
        .parse()
        .map_err(|e| format!("ps -o rss=: {e}"))?;
    Ok(Run {
        stream,
        engines,
        rss_mb: mb(kilobytes * 1024.0),
        report: replay_report(line.trim())?,
    })
}

fn bench(binary: &Path, dir: &Path) -> Result<String, String> {
    let wrote = |file: &Path, e: io::Error| format!("{}: {e}", file.display());
    let empty = dir.join("empty");
    fs::write(&empty, "").map_err(|e| wrote(&empty, e))?;
    let floor = replay(binary, "none (process floor)", &empty, 1)?;
    let mut runs = Vec::new();
    let mut headlines = Vec::new();
    // Each stream is made when it's replayed, and the floods a megabyte at a time. A PTY turns
    // `yes`'s LF into CRLF (onlcr).
    let hundred = format!("{}\r\n", "x".repeat(98));
    let streams: [(&'static str, &[u32]); 4] = [
        ("agent", &[1, 25]),
        ("sgr160", &[1, 25]),
        ("yes", &[1]),
        ("100-byte lines", &[1]),
    ];
    for (name, counts) in streams {
        let file = dir.join(name);
        match name {
            "agent" => fs::write(
                &file,
                bazhen_tools::stream::agent_stream(HISTORY_ROWS + ROWS),
            ),
            "sgr160" => fs::write(&file, bazhen_tools::stream::sgr_stream(HISTORY_ROWS + ROWS)),
            "yes" => write_flood(&file, "y\r\n", 64),
            _ => write_flood(&file, &hundred, 256),
        }
        .map_err(|e| wrote(&file, e))?;
        for &engines in counts {
            let run = replay(binary, name, &file, engines)?;
            if engines > 1 {
                headlines.push(per_engine(&run, &floor));
            }
            runs.push(run);
        }
        fs::remove_file(&file).map_err(|e| wrote(&file, e))?;
    }
    runs.insert(0, floor);
    Ok(format!("{}{}\n", table(&runs), headlines.join("\n")))
}

fn main() -> ExitCode {
    let env: Env = std::env::vars_os().collect();
    let mut stderr = io::stderr().lock();
    let Some(root) = root_of(&env) else {
        // Nowhere left to report a write to stderr that failed.
        writeln!(stderr, "bench-engine: run it as make bench-engine.").ok();
        return ExitCode::from(2);
    };
    remove_own_link(&env, &root);
    let binary = root
        .join("target")
        .join("release")
        .join("bazhen-holder-replay");
    let dir: PathBuf = std::env::temp_dir().join(format!("engine-replay-{}", std::process::id()));
    if let Err(e) = fs::create_dir(&dir) {
        writeln!(stderr, "bench-engine: {}: {e}", dir.display()).ok();
        return ExitCode::FAILURE;
    }
    let ran = bench(&binary, &dir);
    let removed = fs::remove_dir_all(&dir);
    match ran {
        Ok(report) => {
            if let Err(e) = removed {
                writeln!(stderr, "bench-engine: {}: {e}", dir.display()).ok();
            }
            write!(io::stdout().lock(), "{report}").ok();
            ExitCode::SUCCESS
        }
        Err(why) => {
            writeln!(stderr, "bench-engine: {why}").ok();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_repeats_its_line_to_about_the_size_asked_for_and_no_less() {
        let line = format!("{}\r\n", "x".repeat(98));
        let flood = flood(&line, 2);
        assert!(flood.len() >= 2 * MEGABYTE);
        assert!(flood.len() < 2 * MEGABYTE + line.len());
        assert_eq!(flood.len() % line.len(), 0);
    }

    #[test]
    fn reads_the_replay_bin_s_report() {
        let line = r#"{"engineBytes":2097152,"historyBytes":1048576,"historyRows":10000,"overflows":0,"fedBytes":5,"seconds":0.1,"mbPerSecond":12.5}"#;
        assert_eq!(
            replay_report(line),
            Ok(Report {
                engine_bytes: 2_097_152.0,
                history_bytes: 1_048_576.0,
                history_rows: 10_000.0,
                overflows: 0.0,
                mb_per_second: 12.5,
            })
        );
    }

    #[test]
    fn names_the_field_a_report_lacks_or_got_wrong() {
        let line =
            r#"{"engineBytes":1,"historyBytes":"1","historyRows":1,"overflows":0,"mbPerSecond":1}"#;
        assert_eq!(
            replay_report(line),
            Err("replay report lacks a number for historyBytes".into())
        );
        assert_eq!(
            replay_report(r#"{"engineBytes":1}"#),
            Err("replay report lacks a number for historyBytes".into())
        );
    }

    #[test]
    fn shares_the_resident_set_over_the_process_floor_out_between_the_engines_and_says_so() {
        let report = || Report {
            engine_bytes: 0.0,
            history_bytes: 0.0,
            history_rows: 0.0,
            overflows: 0.0,
            mb_per_second: 0.0,
        };
        let run = |stream, engines, rss_mb| Run {
            stream,
            engines,
            rss_mb,
            report: report(),
        };
        assert_eq!(
            per_engine(&run("agent", 25, 45.5), &run("none", 1, 3.0)),
            "agent: 1.7 MB per engine = (45.5 MB for 25 engines - 3 MB process floor) / 25"
        );
    }
}
