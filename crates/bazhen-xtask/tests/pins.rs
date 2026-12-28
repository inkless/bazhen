//! The cargo tools `rust-tools.json` pins, wherever a tracked file names one with a version: CI,
//! the test container and the docs install each at its pin, docs/CONTRIBUTING.md names every one,
//! and CI every one but those only a run on demand uses.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const TOOLS: [&str; 4] = [
    "cargo-nextest",
    "cargo-deny",
    "cargo-mutants",
    "cargo-llvm-cov",
];

/// The web client, its design system, the design and the scripts that write its tokens, by the
/// prefixes of their paths: none installs a tool, and a change to them doesn't run this test. A
/// test of `affected.rs` holds this list to its `WEB_PATHS`.
const SKIPPED: [&str; 6] = [
    "apps/web/",
    "design/",
    "packages/web-ui/",
    "scripts/token-source.",
    "scripts/tokens.",
    "scripts/tokens-web.",
];

/// The pinned tools no CI job runs, so CI installs none of them: `make coverage-rust` uses
/// cargo-llvm-cov, on demand.
const ON_DEMAND: [&str; 1] = ["cargo-llvm-cov"];

fn root() -> Result<PathBuf> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or("the crate is two levels below the repository")?
        .to_path_buf())
}

fn pins(root: &Path) -> Result<BTreeMap<String, String>> {
    let text = fs::read_to_string(root.join("crates/bazhen-xtask/rust-tools.json"))?;
    Ok(serde_json::from_str(&text)?)
}

const fn in_version(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')
}

/// Each tool `text` names with a version, as `<tool>@<version>` or `<tool> <version>`, a `v`
/// before the version allowed.
fn named(text: &str) -> Vec<(&'static str, &str)> {
    let mut found = Vec::new();
    for tool in TOOLS {
        for (at, _) in text.match_indices(tool) {
            let before = text.get(..at).and_then(|t| t.chars().next_back());
            if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let after = text.get(at + tool.len()..).unwrap_or_default();
            let Some(rest) = after.strip_prefix(['@', ' ']) else {
                continue;
            };
            let rest = rest.strip_prefix('v').unwrap_or(rest);
            let end = rest.find(|c| !in_version(c)).unwrap_or(rest.len());
            let version = rest.get(..end).unwrap_or_default();
            if version.starts_with(|c: char| c.is_ascii_digit()) {
                found.push((tool, version));
            }
        }
    }
    found
}

/// Each tracked file but the lockfile, with each tool it names and the version it names it at.
fn named_in_tracked_files(root: &Path) -> Result<Vec<(String, &'static str, String)>> {
    let listed = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root)
        .output()?;
    if !listed.status.success() {
        return Err(format!("git ls-files failed: {}", listed.status).into());
    }
    let mut found = Vec::new();
    for file in String::from_utf8(listed.stdout)?.split('\0') {
        let path = root.join(file);
        let skipped = SKIPPED.iter().any(|p| file.starts_with(p));
        if file.is_empty() || file == "pnpm-lock.yaml" || skipped || !path.is_file() {
            continue;
        }
        let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        for (tool, version) in named(&text) {
            found.push((file.to_owned(), tool, version.to_owned()));
        }
    }
    Ok(found)
}

// The text is put together from TOOLS, so this file names no tool at a version itself, and the
// scan of every tracked file, this one included, finds none here.
#[test]
fn reads_a_tool_named_at_a_version_and_nothing_else() {
    let [nextest, deny, mutants, _] = TOOLS;
    let text = format!(
        "cargo install --locked {nextest}@0.9.1 {deny} v0.2.3-x.\n\
         x{mutants}@1 {mutants}@latest {deny} version 2 {mutants} 27"
    );
    assert_eq!(
        named(&text),
        [
            ("cargo-nextest", "0.9.1"),
            ("cargo-deny", "0.2.3-x."),
            ("cargo-mutants", "27"),
        ]
    );
}

#[test]
fn every_tool_a_tracked_file_names_at_a_version_is_at_its_pin() -> Result<()> {
    let root = root()?;
    let pins = pins(&root)?;
    let off: Vec<_> = named_in_tracked_files(&root)?
        .into_iter()
        .filter(|(_, tool, version)| pins.get(*tool) != Some(version))
        .collect();
    assert_eq!(off, []);
    Ok(())
}

#[test]
fn contributing_names_every_pinned_tool_and_ci_every_one_it_runs() -> Result<()> {
    let root = root()?;
    let pins = pins(&root)?;
    let pinned: BTreeSet<&str> = pins.keys().map(String::as_str).collect();
    let run_by_ci: BTreeSet<&str> = pinned
        .iter()
        .copied()
        .filter(|tool| !ON_DEMAND.contains(tool))
        .collect();
    let named = named_in_tracked_files(&root)?;
    let tools_in = |file: &str| -> BTreeSet<&str> {
        named
            .iter()
            .filter(|(f, _, _)| f == file)
            .map(|(_, tool, _)| *tool)
            .collect()
    };
    assert_eq!(
        [
            tools_in(".github/workflows/ci.yml"),
            tools_in("docs/CONTRIBUTING.md")
        ],
        [run_by_ci, pinned]
    );
    Ok(())
}
