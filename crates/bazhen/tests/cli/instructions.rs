//! The texts Bazhen gives its agents, against the CLI they tell them to run: a command or flag it
//! refuses costs each agent that reads of it a failed call.

use std::fs;
use std::path::{Path, PathBuf};

use crate::support::{Res, Scene};

/// The words a command line in the texts gives as they stand. Any other word after a verb is the
/// sentence going on, so a line that needs a word this lacks is refused, and the test says so.
const LITERALS: [&str; 6] = ["86400", "TERM", "claude-code", "done", "idle", "worker"];

/// What each placeholder stands for in a run. One in quotes, such as `"<question>"`, is any text.
const PLACEHOLDERS: [(&str, &str); 13] = [
    ("<address>", "https://example.com/12"),
    ("<agent>", "LK-2"),
    ("<brief>", "a brief"),
    ("<folder>", "size"),
    ("<harness or launcher>", "codex"),
    ("<its folder>", "/tmp"),
    ("<project>", "notes"),
    ("<question's id>", "attn_1"),
    ("<task>", "LK-1"),
    ("<text>", "a text"),
    ("<title>", "a title"),
    ("<your id>", "LK-3"),
    ("<your name>", "LK-3"),
];

/// Each text shipped, by its path under `config/`, its line breaks taken for spaces.
fn texts() -> Res<Vec<(String, String)>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bazhen-work-config/config");
    let mut texts = Vec::new();
    for folder in ["presets", "prompts", "reminders"] {
        for entry in fs::read_dir(root.join(folder))? {
            let path: PathBuf = entry?.path();
            let name = path.strip_prefix(&root)?.display().to_string();
            let words: Vec<String> = fs::read_to_string(&path)?
                .split_whitespace()
                .map(str::to_owned)
                .collect();
            texts.push((name, words.join(" ").replace("{{from}}", "<agent>")));
        }
    }
    texts.sort();
    Ok(texts)
}

/// The first word of `text`, a placeholder or a quoted text being one, and what follows it.
fn word(text: &str) -> (&str, &str) {
    let mut close = None;
    let end = text
        .char_indices()
        .find(|&(_, c)| {
            match (close, c) {
                (Some(end), c) if c == end => close = None,
                (None, '"') => close = Some('"'),
                (None, '<') => close = Some('>'),
                (None, ' ') => return true,
                _ => {}
            }
            false
        })
        .map_or(text.len(), |(at, _)| at);
    text.split_at(end)
}

/// The arguments of the command line `text` begins with, up to where its sentence goes on, or to
/// the backtick that closes it.
fn arguments(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut rest = text;
    loop {
        let (raw, after) = word(rest.trim_start());
        let bare = raw.trim_end_matches(['.', ',', ':', ';', ')', '`']);
        let given = args.len() < 2
            || bare.starts_with(['<', '"'])
            || bare.starts_with("--")
            || LITERALS.contains(&bare);
        if bare.is_empty() || !given {
            return args;
        }
        args.push(match bare.strip_prefix('"') {
            Some(quoted) => quoted.trim_end_matches('"').to_owned(),
            None => PLACEHOLDERS
                .iter()
                .fold(bare.to_owned(), |arg, (name, value)| {
                    arg.replace(name, value)
                }),
        });
        if bare != raw {
            return args;
        }
        rest = after;
    }
}

/// Each `--flag` that `text` names, on a command line or on its own.
fn flags(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_lowercase() || c == '-'))
        .filter(|word| {
            word.strip_prefix("--")
                .is_some_and(|name| name.starts_with(|c: char| c.is_ascii_lowercase()))
        })
}

#[test]
fn takes_every_command_line_and_has_every_flag_the_instructions_name() -> Res<()> {
    let s = Scene::new()?;
    let usage = s.bazhen(&[])?.stderr;
    let gone = s.root.join("gone.sock").display().to_string();
    let mut without = Vec::new();
    let mut refused = Vec::new();
    for (name, text) in texts()? {
        let lines: Vec<Vec<String>> = text
            .split("bazhen ")
            .skip(1)
            .filter(|rest| !rest.starts_with("command:"))
            .map(arguments)
            .collect();
        if lines.is_empty() {
            without.push(name.clone());
        }
        for line in lines {
            let argv: Vec<&str> = line.iter().map(String::as_str).collect();
            let ran = s.bazhen_with(&argv, &[("BAZHEN_SOCKET", &gone)])?;
            // 3 is a line taken, with no daemon to send it to; help and the docs need none.
            let needs_none = line.iter().any(|arg| arg == "--help") || argv == ["docs"];
            let taken = if needs_none { 0 } else { 3 };
            if ran.code != taken {
                let why = ran.stderr.lines().next().unwrap_or_default().to_owned();
                refused.push((name.clone(), line.join(" "), why));
            }
        }
        for flag in flags(&text).filter(|flag| !flags(&usage).any(|known| known == *flag)) {
            refused.push((name.clone(), flag.to_owned(), "in no usage".to_owned()));
        }
    }
    assert_eq!(refused, []);
    assert_eq!(without, ["prompts/preset.md", "reminders/nearly-full.md"]);
    Ok(())
}
