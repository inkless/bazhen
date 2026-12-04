//! What port-cover takes from LLVM's coverage on trust: a binary built with
//! `-C instrument-coverage`, its profile in continuous mode (`%c`, the counters relocated at run
//! time, as Linux needs), leaves the lines it ran even when a `SIGKILL` ends it, so a run that
//! ends its processes hard still counts each line they ran.
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bazhen_test_signal::{Signal, signal};

use crate::fixture::Result;

/// A program that says `RAN` from one function, and never calls another, then waits to be
/// killed; it ends itself after a minute, so a failed case leaves nothing running.
const PROGRAM: &str = r#"fn ran() {
    println!("RAN");
}

fn never() {
    println!("NEVER");
}

fn main() {
    if std::env::args().count() > 9 {
        never();
    }
    ran();
    std::thread::sleep(std::time::Duration::from_secs(60));
}
"#;

/// The lines of `PROGRAM` that `ran` and `never` print on.
const RAN_LINE: u32 = 2;
const NEVER_LINE: u32 = 6;

/// `rustc` of the toolchain the repository pins, with `args`, its output as text.
fn rustc(args: &[&str]) -> Result<String> {
    let out = Command::new("rustc")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

/// The pinned toolchain's copy of an LLVM tool, which `rustup component add llvm-tools` installs.
fn llvm_tool(name: &str) -> Result<PathBuf> {
    let sysroot = rustc(&["--print", "sysroot"])?;
    let host = rustc(&["-vV"])?
        .lines()
        .find_map(|l| l.strip_prefix("host: ").map(str::to_owned))
        .ok_or("rustc -vV names no host")?;
    let tool = Path::new(sysroot.trim())
        .join("lib/rustlib")
        .join(host)
        .join("bin")
        .join(name);
    if !tool.is_file() {
        return Err(format!("no {}: run rustup component add llvm-tools", tool.display()).into());
    }
    Ok(tool)
}

fn run(tool: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new(tool).args(args).output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

/// The execution count of each line of `source` an lcov export gives, by line.
fn counts(lcov: &str, source: &str) -> Vec<(u32, u64)> {
    let mut in_source = false;
    let mut found = Vec::new();
    for line in lcov.lines() {
        if let Some(file) = line.strip_prefix("SF:") {
            in_source = file.ends_with(source);
        } else if let Some(da) = line.strip_prefix("DA:").filter(|_| in_source) {
            let mut parts = da.split(',');
            if let (Some(Ok(n)), Some(Ok(count))) =
                (parts.next().map(str::parse), parts.next().map(str::parse))
            {
                found.push((n, count));
            }
        }
    }
    found
}

/// The lcov export of the coverage `written`, the profiles of a run of `binary`.
fn exported(dir: &Path, binary: &Path, written: &[PathBuf]) -> Result<String> {
    let merged = dir.join("merged.profdata").to_string_lossy().into_owned();
    let mut merge: Vec<String> = ["merge", "-sparse", "-o", &merged]
        .map(str::to_owned)
        .to_vec();
    merge.extend(written.iter().map(|p| p.to_string_lossy().into_owned()));
    let merge: Vec<&str> = merge.iter().map(String::as_str).collect();
    run(&llvm_tool("llvm-profdata")?, &merge)?;
    run(
        &llvm_tool("llvm-cov")?,
        &[
            "export",
            "-format=lcov",
            "-instr-profile",
            &merged,
            &binary.to_string_lossy(),
        ],
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_sigkilled_binary_built_for_coverage_still_leaves_the_lines_it_ran() -> Result<()> {
    bazhen_test_signal::require_sandbox().unwrap();
    let dir = std::env::temp_dir().join(format!("bz-falsify-coverage-{}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let source = dir.join("cover_probe.rs");
    fs::write(&source, PROGRAM)?;
    let binary = dir.join("cover-probe");
    rustc(&[
        "--edition",
        "2024",
        "-C",
        "instrument-coverage",
        "-C",
        "llvm-args=-runtime-counter-relocation",
        "-o",
        &binary.to_string_lossy(),
        &source.to_string_lossy(),
    ])?;
    let profiles = dir.join("profiles");
    fs::create_dir_all(&profiles)?;
    let mut child = Command::new(&binary)
        .env("LLVM_PROFILE_FILE", profiles.join("%c%p.profraw"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut said = String::new();
    BufReader::new(child.stdout.take().ok_or("no stdout")?).read_line(&mut said)?;
    signal(child.id(), Signal::KILL)?;
    let status = child.wait()?;
    let written: Vec<PathBuf> = fs::read_dir(&profiles)?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    let lcov = if written.is_empty() {
        String::new()
    } else {
        exported(&dir, &binary, &written)?
    };
    let lines = counts(&lcov, "cover_probe.rs");
    let count_of = |n: u32| lines.iter().find(|(l, _)| *l == n).map(|(_, c)| *c);
    let seen = (
        said.trim().to_owned(),
        status.signal(),
        written.len(),
        count_of(RAN_LINE).map(|c| c > 0),
        count_of(NEVER_LINE),
    );
    fs::remove_dir_all(&dir)?;
    assert_eq!(seen, ("RAN".to_owned(), Some(9), 1, Some(true), Some(0)));
    Ok(())
}
