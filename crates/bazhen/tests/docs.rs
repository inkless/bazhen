//! `bazhen docs` against the repository's own files: a page or a text for agents that is added there
//! and not to the list fails here, on a pull request that changes the docs alone too.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// The pages for whoever builds Bazhen, and the index GitHub shows.
const NOT_FOR_USERS: [&str; 4] = ["CONTRIBUTING", "README", "app-architecture", "holder"];

/// A text for agents that no page says how to replace.
const UNDOCUMENTED: [&str; 1] = ["prompts/agent-mail.md"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files git tracks that `pattern` matches, a `*` never a `/`.
fn tracked(pattern: &str) -> Result<Vec<String>> {
    let out = Command::new("git")
        .args(["ls-files", "-z", "--", &format!(":(glob){pattern}")])
        .current_dir(root())
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into());
    }
    let listed = String::from_utf8(out.stdout)?;
    Ok(listed
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Each page for users and each text for agents: the name it should have, and its file.
fn shipped() -> Result<Vec<(String, String)>> {
    let mut all = Vec::new();
    for path in tracked("docs/*.md")? {
        let name = path.trim_start_matches("docs/").trim_end_matches(".md");
        if !NOT_FOR_USERS.contains(&name) {
            all.push((name.to_owned(), path));
        }
    }
    for path in tracked("crates/*/config/*/*.md")? {
        let (_, name) = path.split_once("/config/").ok_or("no config folder")?;
        if !UNDOCUMENTED.contains(&name) {
            all.push((name.to_owned(), path));
        }
    }
    Ok(all)
}

/// What `bazhen <args>` prints and how it exits, with a home that isn't there.
fn bazhen(args: &[&str]) -> Result<(Option<i32>, String, String)> {
    let out = Command::new(env!("CARGO_BIN_EXE_bazhen"))
        .args(args)
        .env_clear()
        .env("HOME", "/nonexistent")
        .output()?;
    Ok((
        out.status.code(),
        String::from_utf8(out.stdout)?,
        String::from_utf8(out.stderr)?,
    ))
}

#[test]
fn lists_every_page_for_users_and_every_text_for_agents_the_repository_has() -> Result<()> {
    let (code, list, err) = bazhen(&["docs"])?;
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let words: BTreeSet<&str> = list.split_whitespace().collect();
    let shipped = shipped()?;
    let missing: Vec<&String> = shipped
        .iter()
        .map(|(name, _)| name)
        .filter(|name| !words.contains(name.as_str()))
        .collect();
    assert_eq!(missing, Vec::<&String>::new(), "not in the list:\n{list}");
    assert!(shipped.len() > 25, "{shipped:?}");
    Ok(())
}

#[test]
fn prints_each_as_its_file_is_or_says_where_it_is_when_the_list_marks_it() -> Result<()> {
    let (_, list, _) = bazhen(&["docs"])?;
    let mut elsewhere = Vec::new();
    for (name, path) in shipped()? {
        let (code, text, err) = bazhen(&["docs", &name])?;
        assert_eq!((code, err.as_str()), (Some(0), ""), "{name}");
        if text == fs::read_to_string(root().join(&path))? {
            continue;
        }
        let address = text.split_whitespace().last().unwrap_or_default();
        assert!(
            address.starts_with("https://github.com/inkless/bazhen/blob/"),
            "{name}: {text}"
        );
        assert!(address.ends_with(&format!("/{path}")), "{name}: {text}");
        assert!(
            list.contains(&format!("{name} (on GitHub)")),
            "{name}: {list}"
        );
        elsewhere.push(name);
    }
    assert_eq!(elsewhere, ["service", "terminals", "upgrades"]);
    assert_eq!(list.matches("(on GitHub)").count(), 3);
    Ok(())
}
