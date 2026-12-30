//! `bazhen docs` against the repository's own files: a page or a text for agents that is added there
//! and not to the list fails here, on a pull request that changes the docs alone too. So does a command
//! that no page names.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

/// The pages for whoever builds Bazhen, and the index GitHub shows.
const NOT_FOR_USERS: [&str; 5] = [
    "CONTRIBUTING",
    "README",
    "app-architecture",
    "holder",
    "releasing",
];

/// The commands no page names, each with why.
const NOT_IN_A_PAGE: [(&str, &str); 6] = [
    ("mcp", "Bazhen starts it for each Codex thread"),
    ("opencode", "Bazhen starts it for each opencode agent"),
    ("opencode models", "Bazhen runs it to offer the models"),
    ("opencode join", "Bazhen runs it in an agent's terminal"),
    ("opencode look", "Bazhen runs it to list what is elsewhere"),
    ("opencode connect", "Bazhen runs it for agents connect"),
];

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
        all.push((name.to_owned(), path));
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

/// The words a usage gives in one place, as `<start|stop>` or `[list | revoke <id>]`: none for a
/// placeholder or an option. What follows them is left out.
fn choices(usage: &str) -> Vec<&str> {
    let inside = |open: char, close: char| Some(usage.strip_prefix(open)?.split_once(close)?.0);
    let group = inside('<', '>').filter(|group| group.contains('|'));
    let words = match group.or_else(|| inside('[', ']')) {
        Some(option) if option.starts_with("--") => Vec::new(),
        Some(group) => group.split('|').map(str::trim).collect(),
        None => vec![usage.split(' ').next().unwrap_or_default()],
    };
    words
        .into_iter()
        .map(|word| word.split(" <").next().unwrap_or_default())
        .filter(|word| word.starts_with(|c: char| c.is_ascii_lowercase()))
        .collect()
}

/// Each command `bazhen --help` lists, less `bazhen`: `status`, `tasks create`.
fn commands(help: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for line in help.lines() {
        let line = line.strip_prefix("usage: ").unwrap_or(line).trim_start();
        let Some(usage) = line.strip_prefix("bazhen ") else {
            continue;
        };
        let firsts = choices(usage);
        let rest = match firsts.as_slice() {
            [first] => usage.strip_prefix(first).unwrap_or_default().trim_start(),
            _ => "",
        };
        // A third place is an argument, `claude-code|codex`, never a word of the command's.
        let seconds = choices(rest);
        for first in firsts {
            if seconds.is_empty() {
                all.insert(first.to_owned());
            }
            all.extend(seconds.iter().map(|second| format!("{first} {second}")));
        }
    }
    all
}

/// Whether `text`, its line breaks taken for spaces, names `bazhen <command>`. A list's `list` may be
/// left out, as `bazhen presets`.
fn names(text: &str, command: &str) -> bool {
    let named = |command: &str, ends: fn(&str) -> bool| {
        text.split(&format!("bazhen {command}")).skip(1).any(ends)
    };
    named(command, |rest| !begins_word(rest))
        || command.strip_suffix(" list").is_some_and(|of| {
            named(of, |rest| {
                !begins_word(rest) && !rest.strip_prefix(' ').is_some_and(begins_word)
            })
        })
}

fn begins_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
}

#[test]
fn names_every_command_in_a_page_it_holds() -> Result<()> {
    let (_, help, _) = bazhen(&["--help"])?;
    let mut pages = String::new();
    for (name, _) in shipped()?
        .iter()
        .filter(|(_, path)| path.starts_with("docs/"))
    {
        let (_, text, _) = bazhen(&["docs", name])?;
        pages.extend(text.split_whitespace().flat_map(|word| [word, " "]));
    }
    let commands = commands(&help);
    let unnamed: BTreeSet<&str> = commands
        .iter()
        .map(String::as_str)
        .filter(|command| !names(&pages, command))
        .collect();
    let excepted = NOT_IN_A_PAGE.iter().map(|(command, _)| *command).collect();
    let lacking: Vec<&&str> = unnamed.difference(&excepted).collect();
    assert_eq!(
        lacking,
        [] as [&&str; 0],
        "no page that `bazhen docs` prints names these: name each in the page on its subject, or \
         give it a place in NOT_IN_A_PAGE with why"
    );
    let named: Vec<&&str> = excepted.difference(&unnamed).collect();
    assert_eq!(named, [] as [&&str; 0], "in NOT_IN_A_PAGE for nothing");
    assert!(commands.len() > 60, "{commands:?}");
    Ok(())
}
