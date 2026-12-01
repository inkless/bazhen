//! capped builds no runtime. scripts/check-standards.ts allows it in `HEAVY_ALLOWED` only because
//! Cargo.lock, which that check reads, lists host-guard's optional tokio whatever features a crate
//! asks for. This holds the allowance to what cargo resolves for capped alone, so a dependency that
//! really brings a heavy crate fails here.

use std::error::Error;
use std::path::Path;
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// `HEAVY_CRATES`, read from scripts/check-standards.ts, which holds the one list.
fn heavy_crates() -> Result<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-standards.ts");
    let script = std::fs::read_to_string(path)?;
    let (_, after) = script
        .split_once("export const HEAVY_CRATES = [\n")
        .ok_or("check-standards.ts has no HEAVY_CRATES")?;
    let (list, _) = after.split_once("];").ok_or("HEAVY_CRATES has no end")?;
    let names: Vec<String> = list
        .lines()
        .map(|line| {
            line.trim()
                .trim_end_matches(',')
                .trim_matches('"')
                .to_owned()
        })
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return Err("HEAVY_CRATES lists nothing".into());
    }
    Ok(names)
}

/// The names of the packages cargo resolves for capped's normal dependencies on this host. CI runs
/// this on Linux and on macOS, the platforms capped ships for, so a heavy crate either brings fails
/// there; resolving every target at once would need crates for platforms whose runner hasn't
/// fetched them, which `--offline` can't.
fn resolved() -> Result<Vec<String>> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let tree = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "--package",
            "bazhen-capped",
        ])
        .args(["--edges", "normal", "--prefix", "none"])
        .args(["--format", "{p}", "--manifest-path"])
        .arg(manifest)
        .output()?;
    if !tree.status.success() {
        return Err(String::from_utf8_lossy(&tree.stderr).into_owned().into());
    }
    let names = String::from_utf8(tree.stdout)?
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    Ok(names)
}

#[test]
fn resolves_no_heavy_crate_for_capped_alone() {
    let names = resolved().unwrap();
    let heavy_crates = heavy_crates().unwrap();
    assert!(
        heavy_crates.iter().any(|n| n == "tokio"),
        "{heavy_crates:?}"
    );
    let heavy: Vec<&String> = names.iter().filter(|n| heavy_crates.contains(n)).collect();
    assert_eq!(
        (names.iter().any(|n| n == "bazhen-host-guard"), heavy),
        (true, Vec::<&String>::new())
    );
}
