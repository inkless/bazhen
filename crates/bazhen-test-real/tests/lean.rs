//! test-real builds no runtime. standards/crates.toml allows it in `HEAVY_ALLOWED` only because
//! Cargo.lock, which the standards check reads, lists host-guard's optional tokio whatever features
//! a crate asks for. This holds the allowance to what cargo resolves for test-real alone, so a
//! dependency that really brings a heavy crate fails here.

use std::error::Error;
use std::path::Path;
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// `HEAVY_CRATES`, read from standards/crates.toml, which holds the one list.
fn heavy_crates() -> Result<Vec<String>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../standards/crates.toml");
    let lists: toml::Table = std::fs::read_to_string(path)?.parse()?;
    let list = lists
        .get("HEAVY_CRATES")
        .ok_or("standards/crates.toml has no HEAVY_CRATES")?
        .as_array()
        .ok_or("HEAVY_CRATES isn't a list")?;
    let names = list
        .iter()
        .map(|name| name.as_str().map(str::to_owned))
        .collect::<Option<Vec<String>>>()
        .ok_or("HEAVY_CRATES holds something other than a name")?;
    if names.is_empty() {
        return Err("HEAVY_CRATES lists nothing".into());
    }
    Ok(names)
}

/// The names of the packages cargo resolves for test-real's normal dependencies on this host. CI runs
/// this on Linux and on macOS, the platforms the rail runs on, so a heavy crate either brings fails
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
            "bazhen-test-real",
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
fn resolves_no_heavy_crate_for_test_real_alone() {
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
