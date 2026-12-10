//! Every `make <target>` the docs, scripts and workflows name is a target on `make help`'s menu,
//! so no doc sends a person to a command that isn't there.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex_automata::meta::Regex;

use crate::finding::Finding;
use crate::pattern::{groups, matches, regex, split, unbuilt};
use crate::tree::Tree;

/// Files that name targets that aren't, to check they are refused.
const PLANTED: [&str; 3] = [
    "scripts/check-standards.ts",
    "scripts/check-standards.test.ts",
    "crates/bazhen-standards/src/names.rs",
];

/// make's options that take a value as the next word; every other option is a bare word.
const MAKE_VALUE_FLAGS: [&str; 5] = ["-C", "-f", "-I", "-o", "-W"];

struct Patterns {
    argv: Regex,
    separator: Regex,
    prefix: Regex,
    command: Regex,
    clause: Regex,
    word: Regex,
}

static PATTERNS: LazyLock<Result<Patterns, String>> = LazyLock::new(|| {
    Ok(Patterns {
        // An argv's `"make", "<target>"`, or `["<target>"`.
        argv: regex(r#"["']make["'], +\[?["']([a-z][a-z0-9-]*)["']"#)?,
        // Where a shell line starts another command, and the words that run the one after them.
        separator: regex(r"&&|\|\||[;|&!({]|\$\(|\b(?:then|do|else)\b")?,
        prefix: regex(
            r"^\s*(?:-\s+)?(?:run:\s*|RUN(?:\s+--\S+)*\s+)?(?:(?:nohup|setsid|exec|if|time)\s+)*",
        )?,
        command: regex(r"^\s*(?:[A-Za-z_]\w*=\S*\s+)*make\b(.*)$")?,
        // Up to a shell operator, or a comment, which is no part of the command.
        clause: regex(r"&&|\|\||[;|&)]|(?:^|\s)#")?,
        word: regex(r#"(?:[^\s'"]+|'[^']*'|"[^"]*")+"#)?,
    })
});

fn names_commands(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    base == "Dockerfile"
        || [".md", ".ts", ".tsx", ".rs", ".sh", ".yml", ".yaml", ".toml"]
            .iter()
            .any(|ext| base.ends_with(ext))
}

fn shell_text(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path);
    base == "Dockerfile"
        || [".sh", ".yml", ".yaml"]
            .iter()
            .any(|ext| base.ends_with(ext))
}

/// Whether `line` opens or closes a fenced block: spaces, then three backticks.
fn is_fence(line: &str) -> bool {
    line.trim_start_matches(' ').starts_with("```")
}

/// The text of every inline code span, and every line and whitespace-separated word in fenced
/// blocks.
pub(crate) fn code_spans(text: &str) -> Vec<String> {
    marked_code_spans(text)
        .into_iter()
        .map(|(span, _)| span)
        .collect()
}

/// `code_spans`, each with whether it is prose: an inline span is, a fenced line and its words
/// are commands.
fn marked_code_spans(text: &str) -> Vec<(String, bool)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut spans = Vec::new();
    let mut prose = Vec::new();
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        let close = is_fence(line)
            .then(|| (i + 1..lines.len()).find(|j| lines.get(*j).is_some_and(|l| is_fence(l))))
            .flatten();
        if let Some(close) = close {
            for body in lines.get(i + 1..close).unwrap_or_default() {
                spans.push(((*body).to_owned(), false));
                spans.extend(
                    body.split_ascii_whitespace()
                        .map(|word| (word.to_owned(), false)),
                );
            }
            i = close + 1;
        } else {
            prose.push(*line);
            i += 1;
        }
    }
    let prose = prose.join("\n");
    let mut rest = prose.as_str();
    while let Some(open) = rest.find('`') {
        let after = rest.get(open + 1..).unwrap_or_default();
        let end = after.find(['`', '\n']);
        match end {
            Some(end) if end > 0 && after.get(end..).is_some_and(|t| t.starts_with('`')) => {
                spans.push((after.get(..end).unwrap_or_default().to_owned(), true));
                rest = after.get(end + 1..).unwrap_or_default();
            }
            _ => rest = after,
        }
    }
    spans
}

/// The text in a file that may be a command: a Markdown file's code spans and fenced lines; any
/// other file's `quoted` spans and argvs' `"make", "<target>"`; and, in a shell script, workflow
/// or Dockerfile, each command of each line that isn't a comment. Each comes with whether it is
/// prose, in which a connective joins targets: only a Markdown inline span is. Everything else is
/// a command, a quoted span of code that runs one included.
fn command_spans(p: &Patterns, file: &str, text: &str) -> Vec<(String, bool)> {
    if std::path::Path::new(file)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return marked_code_spans(text);
    }
    let mut spans = Vec::new();
    for line in text.split('\n') {
        let mut rest = line;
        while let Some(open) = rest.find('`') {
            let after = rest.get(open + 1..).unwrap_or_default();
            match after.find('`') {
                Some(end) if end > 0 => {
                    spans.push((after.get(..end).unwrap_or_default().to_owned(), false));
                    rest = after.get(end + 1..).unwrap_or_default();
                }
                _ => rest = after,
            }
        }
        let mut from = line;
        while let Some(caps) = groups(&p.argv, from) {
            let (Some(whole), Some(target)) = (
                caps.first().copied().flatten(),
                caps.get(1).copied().flatten(),
            ) else {
                break;
            };
            spans.push((format!("make {target}"), false));
            let end = from.find(whole).map_or(from.len(), |i| i + whole.len());
            from = from.get(end..).unwrap_or_default();
        }
        if shell_text(file) && !line.trim_start().starts_with('#') {
            for part in split(&p.separator, line) {
                let skip = p.prefix.find(part.as_bytes()).map_or(0, |m| m.end());
                spans.push((part.get(skip..).unwrap_or_default().to_owned(), false));
            }
        }
    }
    spans
}

/// The targets a span names when it is a `make` command, as a person would type it: past any
/// variables set for it, its words up to a shell operator or a word that ends a clause, less
/// options and variables. `make check tset-real.` names check and tset-real, and `make check and
/// tset-real` the same: in prose, a connective is skipped, not read as a target. A span whose words
/// after `make` hold one that is no option, variable or target name reads on as prose, and names
/// the first target alone.
fn make_targets(p: &Patterns, span: &str, prose: bool) -> Vec<String> {
    let Some(rest) = groups(&p.command, span).and_then(|c| c.get(1).copied().flatten()) else {
        return Vec::new();
    };
    let line = split(&p.clause, rest).first().copied().unwrap_or_default();
    let words = matches(&p.word, line);
    let mut targets = Vec::new();
    let mut i = 0;
    while let Some(word) = words.get(i) {
        let bare = word.trim_end_matches(['.', ',', ':', ';', '!', '?', ')', '…']);
        if MAKE_VALUE_FLAGS.contains(word) {
            i += 1;
        } else if prose && CONNECTIVES.contains(&bare) {
            if bare != *word {
                return targets;
            }
        } else if is_target_name(bare) {
            targets.push(bare.to_owned());
            if bare != *word {
                return targets;
            }
        } else if !word.starts_with('-') && !is_assignment(word) {
            targets.truncate(1);
            return targets;
        }
        i += 1;
    }
    targets
}

/// Words that join two targets in prose: no target is named so.
const CONNECTIVES: [&str; 4] = ["and", "or", "then", "plus"];

fn is_target_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `word` starts as `NAME=`.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Why each file names `make <x>` where x is no target on `menu`.
pub fn failures(tree: &dyn Tree, menu: &BTreeSet<String>) -> Vec<Finding> {
    let p = match &*PATTERNS {
        Ok(p) => p,
        Err(why) => return vec![unbuilt("names", why)],
    };
    let mut out = Vec::new();
    for file in tree
        .paths()
        .iter()
        .filter(|f| names_commands(f) && !PLANTED.contains(&f.as_str()))
    {
        let Ok(Ok(text)) = tree.read(file).map(String::from_utf8) else {
            out.push(Finding::new(
                "make-names.unreadable",
                file,
                "can't be read as UTF-8 text, so the make targets it names can't be seen.",
            ));
            continue;
        };
        let named: BTreeSet<String> = command_spans(p, file, &text)
            .iter()
            .flat_map(|(span, prose)| make_targets(p, span, *prose))
            .collect();
        out.extend(
            named
                .into_iter()
                .filter(|t| !menu.contains(t))
                .map(|target| {
                    Finding::new(
                        "make-names.not-on-menu",
                        file,
                        format!(
                            "names `make {target}`, which is not a target on `make help`'s menu."
                        ),
                    )
                }),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    /// The targets `text`, as `file`, names that aren't `check`, `test-real` or `help`.
    fn off_menu(file: &str, text: &str) -> Vec<String> {
        let tree: MemTree = [(file, text)].into_iter().collect();
        let menu = ["check", "test-real", "help"].map(str::to_owned).into();
        failures(&tree, &menu)
            .iter()
            .map(|f| {
                assert_eq!(f.rule, "make-names.not-on-menu");
                f.message
                    .split('`')
                    .nth(1)
                    .unwrap_or_default()
                    .trim_start_matches("make ")
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn reads_a_markdown_files_code_spans_and_fenced_lines_alone() {
        let doc = "Run make gone in prose.\n`make check tset-real.` then `make  lost`\n\n```sh\nmake fenced\n```\n";
        assert_eq!(off_menu("docs/a.md", doc), ["fenced", "lost", "tset-real"]);
        assert_eq!(
            off_menu(
                "docs/a.md",
                "```sh\nmake check and\n```\n`make check and lost`\n"
            ),
            ["and", "lost"]
        );
        assert_eq!(
            off_menu("docs/a.md", "`make check` reads `make help`, and so on"),
            Vec::<String>::new()
        );
        assert_eq!(
            off_menu("docs/a.md", "an unclosed `make gone\nspan`"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn reads_targets_as_a_person_types_them_past_options_and_variables() {
        for (span, named) in [
            ("make -C dir -j4 X=1 gone", &["gone"][..]),
            ("CI=1 make gone ARGS='a b'", &["gone"]),
            ("make check gone && make lost", &["gone"]),
            ("make gone # make lost", &["gone"]),
            ("make gone lost Then more", &["gone"]),
            ("make gone, then lost", &["gone"]),
            ("make gone. Then make lost", &["gone"]),
            ("make check lost.", &["lost"]),
            ("make check lost…", &["lost"]),
            ("make check and lost", &["lost"]),
            ("make check and… lost", &[]),
            ("make check or then plus lost", &["lost"]),
            ("run make gone", &[]),
            ("make $TASK gone", &[]),
            ("remake gone", &[]),
            ("make", &[]),
        ] {
            assert_eq!(off_menu("a.md", &format!("`{span}`")), named, "{span}");
        }
    }

    #[test]
    fn reads_each_command_of_a_shell_line_and_argvs_and_quoted_spans_elsewhere() {
        let script = "set -e\nnohup make gone &\nif make lost; then exec make stray; fi\n# make commented\necho $(make nested)\n";
        assert_eq!(
            off_menu("scripts/a.sh", script),
            ["gone", "lost", "nested", "stray"]
        );
        assert_eq!(
            off_menu(".github/workflows/ci.yml", "      - run: make gone\n"),
            ["gone"]
        );
        assert_eq!(
            off_menu("Dockerfile", "RUN --mount=x make gone\n"),
            ["gone"]
        );
        let code = "spawn(\"make\", [\"gone\"]);\nrun('make', 'lost');\n// see `make stray`\nconst s = \"make prose\";\n";
        assert_eq!(off_menu("scripts/a.ts", code), ["gone", "lost", "stray"]);
        assert_eq!(off_menu("notes.txt", "`make gone`"), Vec::<String>::new());
        assert_eq!(
            off_menu("scripts/a.ts", "execSync(`make check and`);\n"),
            ["and"]
        );
        assert_eq!(off_menu("scripts/a.sh", "make check and\n"), ["and"]);
        assert_eq!(
            off_menu("scripts/a.ts", "spawn(\"make\", [\"and\"]);\n"),
            ["and"]
        );
    }

    #[test]
    fn skips_the_files_that_plant_unknown_targets_and_fails_on_unreadable_ones() {
        assert_eq!(
            off_menu("crates/bazhen-standards/src/names.rs", "`make gone`"),
            Vec::<String>::new()
        );
        let tree: MemTree = [("a.md", &b"\xff"[..])].into_iter().collect();
        let found = failures(&tree, &BTreeSet::new());
        assert_eq!(
            found.iter().map(|f| f.rule).collect::<Vec<_>>(),
            ["make-names.unreadable"]
        );
    }
}
