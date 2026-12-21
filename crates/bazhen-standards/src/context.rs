//! Agent context is read on every session, so it stays short, and every path and command it names
//! must exist: stale context misleads every agent that reads it. Skills live once in
//! `.agents/skills`, and each one's frontmatter is YAML that every harness reads the same way.

use std::collections::BTreeSet;

use crate::finding::Finding;
use crate::make::package_scripts;
use crate::names::code_spans;
use crate::tree::Tree;

/// The most lines AGENTS.md may hold.
pub const AGENTS_MAX_LINES: usize = 60;

/// The docs every agent is pointed at, whose paths and commands must exist.
pub const CONTEXT_DOCS: [&str; 6] = [
    "AGENTS.md",
    "docs/standards/code.md",
    "docs/standards/testing.md",
    "docs/standards/review.md",
    "docs/standards/ui.md",
    "docs/standards/rust.md",
];

/// pnpm's own commands, which no package.json lists.
const PNPM_BUILTINS: [&str; 5] = ["install", "exec", "add", "remove", "update"];

/// pnpm's options that take a value as the next word; every other option is a bare flag.
const PNPM_VALUE_FLAGS: [&str; 6] = ["--filter", "-F", "--dir", "-C", "--reporter", "--loglevel"];

/// The prefixes of lint rule names, which look like paths and aren't.
const LINT_RULES: [&str; 8] = [
    "import",
    "vitest",
    "typescript",
    "unicorn",
    "react",
    "react-hooks",
    "eslint",
    "bazhen",
];

/// Where skills live, for every harness; `.claude/skills` links here.
pub const SKILLS_DIR: &str = ".agents/skills";
const SKILLS_LINK: (&str, &str) = (".claude/skills", "../.agents/skills");

/// The longest description a skill may have, in UTF-16 units as harnesses count it.
const DESCRIPTION_MAX: usize = 1024;

/// What every skill's description says, so it doesn't compete with the product's skills.
const DESCRIPTION_SCOPE: &str = "changing Bazhen's source in this repository";

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Script names run by the `pnpm ...` commands in a code span, skipping options and values.
pub fn pnpm_scripts(span: &str) -> Vec<String> {
    let mut scripts = Vec::new();
    for (at, _) in span.match_indices("pnpm") {
        let starts_word = span
            .get(..at)
            .and_then(|before| before.chars().next_back())
            .is_none_or(|c| !is_word(c));
        let rest = span.get(at + 4..).unwrap_or_default();
        if !starts_word || !(rest.is_empty() || rest.starts_with(' ')) {
            continue;
        }
        let words: Vec<&str> = rest.split(' ').filter(|w| !w.is_empty()).collect();
        let mut i = 0;
        while let Some(flag) = words.get(i).filter(|w| w.starts_with('-')) {
            i += if PNPM_VALUE_FLAGS.contains(flag) {
                2
            } else {
                1
            };
        }
        if words.get(i) == Some(&"run") {
            i += 1;
        }
        while words.get(i).is_some_and(|w| w.starts_with('-')) {
            i += 1;
        }
        if let Some(script) = words
            .get(i)
            .filter(|w| w.chars().all(|c| is_word(c) || c == ':' || c == '-'))
        {
            scripts.push((*script).to_owned());
        }
    }
    scripts
}

/// Whether `span` reads as a path: folders and a file, or a bare file of a kind the docs name.
fn path_like(span: &str) -> bool {
    let name_char = |c: char| is_word(c) || c == '@' || c == '-';
    let segment = |s: &str| {
        let s = s.strip_prefix('.').unwrap_or(s);
        !s.is_empty() && s.chars().all(name_char)
    };
    if let Some((folders, file)) = span.rsplit_once('/') {
        return folders.split('/').all(segment) && file.chars().all(|c| name_char(c) || c == '.');
    }
    let bare = span.strip_prefix('.').unwrap_or(span);
    bare.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && stem.chars().all(|c| is_word(c) || c == '-')
            && matches!(ext, "ts" | "tsx" | "md" | "json")
    })
}

/// Paths named in the code spans and fenced blocks of a Markdown document.
pub fn path_candidates(text: &str) -> BTreeSet<String> {
    code_spans(text)
        .iter()
        .map(|span| match span.rsplit_once(':') {
            Some((path, line)) if !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()) => {
                path
            }
            _ => span.as_str(),
        })
        .filter(|candidate| {
            path_like(candidate)
                && !candidate.starts_with('@')
                && !LINT_RULES.iter().any(|rule| {
                    candidate
                        .strip_prefix(rule)
                        .is_some_and(|r| r.starts_with('/'))
                })
        })
        .map(str::to_owned)
        .collect()
}

/// `path` joined to the folder `doc` is in, less each `.` segment.
fn beside(doc: &str, path: &str) -> String {
    let folder = doc.rsplit_once('/').map_or("", |(folder, _)| folder);
    folder
        .split('/')
        .chain(path.split('/'))
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Why a context doc names a pnpm script the root package.json lacks, or a path git doesn't track.
fn context_file_failures(
    tree: &dyn Tree,
    doc: &str,
    text: &str,
    scripts: Option<&BTreeSet<String>>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let named: BTreeSet<String> = code_spans(text)
        .iter()
        .flat_map(|s| pnpm_scripts(s))
        .collect();
    for script in named {
        let listed = |scripts: &BTreeSet<String>| scripts.contains(&script);
        if !PNPM_BUILTINS.contains(&script.as_str()) && !scripts.is_none_or(listed) {
            out.push(Finding::new(
                "context.pnpm-script",
                doc,
                format!("names `pnpm {script}`, which is not a package.json script."),
            ));
        }
    }
    for candidate in path_candidates(text) {
        let at_root = candidate.trim_start_matches("./");
        if !tree.exists(at_root) && !tree.exists(&beside(doc, &candidate)) {
            out.push(Finding::new(
                "context.missing-path",
                doc,
                format!(
                    "names `{candidate}`, which git doesn't track: if you just created it, `git \
                     add` it. A build's output can't be named as a path (docs/standards/code.md, \
                     Paths in agent context)."
                ),
            ));
        }
    }
    out
}

fn text_of(tree: &dyn Tree, path: &str) -> Option<String> {
    if !tree.paths().contains(path) {
        return None;
    }
    tree.read(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// A frontmatter value as YAML reads it, or why it can't be read the same way by every parser.
fn scalar(raw: &str) -> Result<String, String> {
    let quote = "wrap the value in \"double quotes\"";
    if raw.is_empty() {
        return Err("has no value on its line".into());
    }
    if raw.starts_with('"') {
        let mut chars = raw.chars().skip(1);
        let mut closed = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => {
                    closed = true;
                    break;
                }
                _ => {}
            }
        }
        if !closed || chars.next().is_some() {
            return Err("has a double-quoted value with text after its closing quote".into());
        }
        return serde_json::from_str::<String>(raw).map_err(|_| {
            "has an escape or control character in its \"...\" value that JSON lacks".into()
        });
    }
    if let Some(body) = raw.strip_prefix('\'') {
        let inner = body.strip_suffix('\'').filter(|_| raw.len() >= 2);
        return match inner.filter(|i| i.replace("''", "").find('\'').is_none()) {
            Some(inner) => Ok(inner.replace("''", "'")),
            None => {
                Err("has a single-quoted value with an unpaired ' inside; write it as ''".into())
            }
        };
    }
    if let Some(first) = raw
        .chars()
        .next()
        .filter(|c| "-?:,[]{}#&*!|>'\"%@`".contains(*c))
    {
        return Err(format!(
            "starts with \"{first}\", which YAML reads as syntax; {quote}"
        ));
    }
    let after = |at: usize| raw.get(at + 1..).and_then(|r| r.chars().next());
    if raw
        .match_indices(':')
        .any(|(at, _)| after(at).is_some_and(char::is_whitespace))
    {
        return Err(format!(
            "holds \": \", which strict YAML parsers reject; {quote} or reword it"
        ));
    }
    if raw.ends_with(':') {
        return Err(format!(
            "ends in \":\", which strict YAML parsers reject; {quote} or reword it"
        ));
    }
    if raw.match_indices('#').any(|(at, _)| {
        raw.get(..at)
            .and_then(|b| b.chars().next_back())
            .is_some_and(char::is_whitespace)
    }) {
        return Err(format!(
            "holds \" #\", which YAML reads as a comment; {quote} or reword it"
        ));
    }
    Ok(raw.to_owned())
}

/// Why a skill's frontmatter isn't one-line `key: value` entries every parser reads alike, or its
/// name and description break the rules for a skill of this repository's.
pub fn skill_failures(doc: &str, dir: &str, text: &str) -> Vec<Finding> {
    let front = text
        .strip_prefix("---\n")
        .and_then(|rest| {
            rest.find("\n---\n")
                .map(|end| rest.get(..end).unwrap_or_default())
        })
        .unwrap_or_default();
    let mut values = std::collections::BTreeMap::new();
    let mut invalid = BTreeSet::new();
    let mut out = Vec::new();
    let problem =
        |what: String| Finding::new("skills.frontmatter", doc, format!("frontmatter {what}."));
    for line in front.split('\n') {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let entry = line.split_once(':').filter(|(key, rest)| {
            !key.is_empty()
                && key.chars().all(|c| is_word(c) || c == '-')
                && (rest.is_empty() || rest.starts_with(' '))
        });
        let Some((key, rest)) = entry else {
            out.push(problem(format!(
                "\"{line}\" is not a one-line key: value entry; put each value on its key's line"
            )));
            continue;
        };
        match scalar(rest.trim_start_matches(' ').trim_end()) {
            Ok(value) => {
                if values.insert(key.to_owned(), value).is_some() {
                    out.push(problem(format!("{key} appears twice")));
                }
            }
            Err(why) => {
                invalid.insert(key);
                out.push(problem(format!("{key} {why}")));
            }
        }
    }
    let name = values.get("name");
    if !invalid.contains("name")
        && (name.map(String::as_str) != Some(dir) || !dir.starts_with("bz-"))
    {
        out.push(Finding::new(
            "skills.name",
            doc,
            format!(
                "name must equal its directory and start with \"bz-\" (got \"{}\").",
                name.map_or("undefined", String::as_str)
            ),
        ));
    }
    if invalid.contains("description") {
        return out;
    }
    let description = values.get("description").map_or("", String::as_str);
    let length = description.encode_utf16().count();
    if length == 0 || length > DESCRIPTION_MAX {
        out.push(Finding::new(
            "skills.description-length",
            doc,
            format!("description must be 1-{DESCRIPTION_MAX} characters."),
        ));
    }
    if !description.contains(DESCRIPTION_SCOPE) {
        out.push(Finding::new(
            "skills.description-scope",
            doc,
            format!(
                "description must say it applies \"when {DESCRIPTION_SCOPE}\", so it doesn't \
                 compete with the product's bazhen-* skills."
            ),
        ));
    }
    out
}

/// Why the agent context or a skill is too long, stale or read differently by some harness.
pub fn failures(tree: &dyn Tree) -> Vec<Finding> {
    let mut out = Vec::new();
    // A package.json that isn't JSON is make.rs's finding; its scripts then go unchecked here.
    let scripts: Option<BTreeSet<String>> = match text_of(tree, "package.json") {
        Some(text) => package_scripts("package.json", &text)
            .ok()
            .map(|scripts| scripts.into_keys().collect()),
        None => Some(BTreeSet::new()),
    };
    match text_of(tree, "AGENTS.md") {
        None => out.push(Finding::new(
            "context.agents-missing",
            "AGENTS.md",
            "is missing.",
        )),
        Some(text) => {
            let lines = text.trim_end().split('\n').count();
            if lines > AGENTS_MAX_LINES {
                out.push(Finding::new(
                    "context.agents-long",
                    "AGENTS.md",
                    format!(
                        "is {lines} lines (budget {AGENTS_MAX_LINES}). Keep only what an agent \
                         cannot discover or would otherwise get wrong; move rationale to \
                         docs/standards/."
                    ),
                ));
            }
        }
    }
    if text_of(tree, "CLAUDE.md").is_none_or(|text| text.trim() != "@AGENTS.md") {
        out.push(Finding::new(
            "context.agents-import",
            "CLAUDE.md",
            "must contain only `@AGENTS.md`: Claude Code skips AGENTS.md otherwise.",
        ));
    }
    for doc in CONTEXT_DOCS {
        match text_of(tree, doc) {
            Some(text) => out.extend(context_file_failures(tree, doc, &text, scripts.as_ref())),
            None => out.push(Finding::new("context.doc-missing", doc, "is missing.")),
        }
    }
    let (link, target) = SKILLS_LINK;
    if tree.link(link).as_deref() != Some(target) {
        out.push(Finding::new(
            "skills.link",
            link,
            format!("must be a symlink to {target} (one source for every harness)."),
        ));
    }
    // A linked skill, or a link to one's folder, would be read here as missing or not at all.
    for linked in tree.links().iter().filter(|p| {
        p.strip_prefix(SKILLS_DIR)
            .is_some_and(|rest| rest.starts_with('/'))
    }) {
        out.push(Finding::new(
            "skills.linked",
            linked.as_str(),
            format!("is a link; a skill lives in {SKILLS_DIR} itself, where every check reads it."),
        ));
    }
    let dirs: BTreeSet<&str> = tree
        .paths()
        .iter()
        .filter_map(|p| {
            p.strip_prefix(SKILLS_DIR)?
                .strip_prefix('/')?
                .split_once('/')
        })
        .map(|(dir, _)| dir)
        .collect();
    for dir in dirs {
        let doc = format!("{SKILLS_DIR}/{dir}/SKILL.md");
        let Some(text) = text_of(tree, &doc) else {
            out.push(Finding::new(
                "skills.no-skill-md",
                format!("{SKILLS_DIR}/{dir}"),
                "has no SKILL.md.",
            ));
            continue;
        };
        out.extend(skill_failures(&doc, dir, &text));
        out.extend(context_file_failures(tree, &doc, &text, scripts.as_ref()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    const SKILL_DOC: &str = ".agents/skills/bz-x/SKILL.md";
    const VALID: &str = "Does X. Use when changing Bazhen's source in this repository.";

    fn skill(front: &str) -> String {
        format!("---\nname: bz-x\n{front}\n---\n\n# X\n")
    }

    /// A tree whose agent context and one skill pass every rule.
    fn standard() -> MemTree {
        let mut tree: MemTree = [
            (
                "package.json",
                r#"{"scripts": {"test": "x", "lint:ts": "y"}}"#,
            ),
            (
                "AGENTS.md",
                "# Bazhen\n\nRun `pnpm test`; see `docs/standards/code.md`.\n",
            ),
            ("CLAUDE.md", "@AGENTS.md\n"),
            (
                "docs/standards/code.md",
                "Beside it: `testing.md`, and `scripts/x.ts:12`.\n",
            ),
            (
                "docs/standards/testing.md",
                "```sh\npnpm --filter @bazhen/web run lint:ts\n```\n",
            ),
            (
                "docs/standards/review.md",
                "`pnpm install`, `vitest/no-identical-title`\n",
            ),
            ("docs/standards/ui.md", "`@bazhen/web`\n"),
            ("docs/standards/rust.md", "`crates/`\n"),
            ("scripts/x.ts", ""),
            ("crates/a/Cargo.toml", ""),
            (SKILL_DOC, &skill(&format!("description: {VALID}"))),
        ]
        .into_iter()
        .collect();
        tree.link_to(".claude/skills", "../.agents/skills");
        tree
    }

    fn rules(tree: &MemTree) -> Vec<String> {
        failures(tree)
            .iter()
            .map(|f| format!("{} {}", f.rule, f.file))
            .collect()
    }

    #[test]
    fn passes_the_standard_tree() {
        assert_eq!(rules(&standard()), Vec::<String>::new());
    }

    #[test]
    fn holds_agents_md_to_its_budget() {
        let mut tree = standard();
        tree.insert("AGENTS.md", "x\n".repeat(AGENTS_MAX_LINES) + "\n\n");
        assert_eq!(rules(&tree), Vec::<String>::new());
        tree.insert("AGENTS.md", "x\n".repeat(AGENTS_MAX_LINES + 1));
        assert_eq!(rules(&tree), ["context.agents-long AGENTS.md"]);
        tree.remove("AGENTS.md");
        assert_eq!(
            rules(&tree),
            [
                "context.agents-missing AGENTS.md",
                "context.doc-missing AGENTS.md"
            ]
        );
    }

    #[test]
    fn requires_claude_md_to_hold_only_the_import() {
        let mut tree = standard();
        tree.insert("CLAUDE.md", "@AGENTS.md\nAlso this.\n");
        assert_eq!(rules(&tree), ["context.agents-import CLAUDE.md"]);
        tree.remove("CLAUDE.md");
        assert_eq!(rules(&tree), ["context.agents-import CLAUDE.md"]);
    }

    fn untracked(path: &str) -> String {
        format!(
            "docs/standards/rust.md: names `{path}`, which git doesn't track: if you just created \
             it, `git add` it. A build's output can't be named as a path (docs/standards/code.md, \
             Paths in agent context)."
        )
    }

    #[test]
    fn flags_a_doc_that_is_missing_or_names_what_is_not_there() {
        let mut tree = standard();
        tree.remove("docs/standards/ui.md");
        tree.insert(
            "docs/standards/rust.md",
            "`pnpm tset`, `scripts/gone.ts:3`, `gone.md`\n",
        );
        let found: Vec<String> = failures(&tree).iter().map(ToString::to_string).collect();
        assert_eq!(
            found,
            [
                "docs/standards/ui.md: is missing.",
                "docs/standards/rust.md: names `pnpm tset`, which is not a package.json script.",
                &untracked("gone.md"),
                &untracked("scripts/gone.ts"),
            ]
        );
    }

    #[test]
    fn leaves_the_scripts_to_make_when_package_json_is_not_json() {
        let mut tree = standard();
        tree.insert("package.json", "{");
        tree.insert("AGENTS.md", "`pnpm tset`, `gone.md`\n");
        assert_eq!(rules(&tree), ["context.missing-path AGENTS.md"]);
        tree.remove("package.json");
        assert_eq!(
            rules(&tree),
            [
                "context.pnpm-script AGENTS.md",
                "context.missing-path AGENTS.md",
                "context.pnpm-script docs/standards/testing.md",
            ]
        );
    }

    #[test]
    fn reads_the_script_a_pnpm_command_runs_past_its_options() {
        for (span, scripts) in [
            ("pnpm test", &["test"][..]),
            ("pnpm run lint", &["lint"]),
            ("pnpm --filter @bazhen/web test", &["test"]),
            ("pnpm -r build", &["build"]),
            ("pnpm run --silent lint:ts", &["lint:ts"]),
            ("pnpm test && pnpm lint", &["test", "lint"]),
            ("pnpm", &[]),
            ("pnpm $(x)", &[]),
            ("pnpm:x", &[]),
            ("xpnpm test", &[]),
        ] {
            assert_eq!(pnpm_scripts(span), scripts, "{span}");
        }
    }

    #[test]
    fn reads_paths_from_code_alone_and_not_lint_rules_or_packages() {
        let doc = "See `scripts/falsify.ts:12`, `AGENTS.md`, `.github/workflows/`, `.nvmrc.json` \
                   and `vitest/no-identical-title`.\nPlain scripts/prose.ts is not code; nor are \
                   `@bazhen/web`, `a.test.ts`, `x.rs` or `../up.md`.\n```sh\nnode scripts/check.ts\n```\n";
        assert_eq!(
            path_candidates(doc).into_iter().collect::<Vec<_>>(),
            [
                ".github/workflows/",
                ".nvmrc.json",
                "AGENTS.md",
                "scripts/check.ts",
                "scripts/falsify.ts"
            ]
        );
    }

    #[test]
    fn requires_skills_to_live_once_behind_the_link() {
        let mut tree = standard();
        tree.link_to(".claude/skills", ".agents/skills");
        tree.insert(".agents/skills/bz-y/notes.md", "");
        tree.insert(".agents/skills/README.md", "");
        tree.link_to(".agents/skills/bz-z", "../../elsewhere/bz-z");
        tree.link_to(".agents/skills-old", "elsewhere");
        assert_eq!(
            rules(&tree),
            [
                "skills.link .claude/skills",
                "skills.linked .agents/skills/bz-z",
                "skills.no-skill-md .agents/skills/bz-y"
            ]
        );
        tree.remove(".claude/skills");
        assert!(rules(&tree).contains(&"skills.link .claude/skills".to_owned()));
    }

    #[test]
    fn checks_a_skills_paths_and_scripts_as_its_context() {
        let mut tree = standard();
        tree.insert(
            SKILL_DOC,
            skill(&format!("description: {VALID}")) + "`pnpm tset`, `gone.md`\n",
        );
        assert_eq!(
            rules(&tree),
            [
                format!("context.pnpm-script {SKILL_DOC}"),
                format!("context.missing-path {SKILL_DOC}"),
            ]
        );
    }

    fn problems(front: &str) -> Vec<String> {
        skill_failures(SKILL_DOC, "bz-x", &skill(front))
            .iter()
            .map(|f| f.message.clone())
            .collect()
    }

    #[test]
    fn accepts_frontmatter_every_yaml_parser_reads_alike() {
        for front in [
            format!("description: \"Does X (run: 2). {VALID}\""),
            format!(
                "description: 'Does X (run: 2). {}'",
                VALID.replace('\'', "''")
            ),
            format!("description: \"Does \\\"X\\\". {VALID}\""),
            "description: \"Does X. Use when changing Bazhen\\u0027s source in this repository.\""
                .to_owned(),
            format!("description: Runs pnpm test:real. {VALID}"),
            format!("description: Issue#3. {VALID}"),
            format!("description:  \"a: b. {VALID}\""),
            format!("# a comment\ndescription: {VALID}"),
        ] {
            assert_eq!(problems(&front), Vec::<String>::new(), "{front}");
        }
    }

    #[test]
    fn rejects_frontmatter_some_parser_reads_otherwise() {
        for (front, problem) in [
            (
                format!("description: Does X (\"Refusing to run: 2 PTYs\"). {VALID}"),
                "holds \": \"",
            ),
            (format!("description: {VALID} Covers:"), "ends in \":\""),
            (format!("description: {VALID} #2"), "holds \" #\""),
            (format!("description: `pnpm` {VALID}"), "starts with \"`\""),
            (format!("description: - {VALID}"), "starts with \"-\""),
            (
                format!("description: \"Refusing\" to run: 2. {VALID}"),
                "after its closing quote",
            ),
            (
                format!("description: \"Does\\x41 {VALID}\""),
                "that JSON lacks",
            ),
            (
                format!("description: \"Unclosed {VALID}"),
                "after its closing quote",
            ),
            (format!("description: '{VALID}'"), "unpaired '"),
            ("description: '".to_owned(), "unpaired '"),
            (
                format!("description: {VALID}\n  more: text"),
                "\"  more: text\" is not a one-line",
            ),
            (format!("description:{VALID}"), "is not a one-line"),
            (format!("description: |\n  {VALID}"), "starts with \"|\""),
            ("description:".to_owned(), "description has no value"),
            (
                format!("description: {VALID}\ndescription: {VALID}"),
                "description appears twice",
            ),
        ] {
            let found = problems(&front);
            assert!(
                found.iter().any(|p| p.contains(problem)),
                "{front}: {found:?}"
            );
        }
    }

    #[test]
    fn reports_only_the_parse_problem_of_a_key_that_fails_to_parse() {
        let name = skill_failures(
            SKILL_DOC,
            "bz-x",
            &format!("---\nname: *bz-x\ndescription: {VALID}\n---\n"),
        );
        let description =
            skill_failures(SKILL_DOC, "bz-x", "---\nname: bz-x\ndescription: *X\n---\n");
        for found in [name, description] {
            assert_eq!(
                found.iter().map(|f| f.rule).collect::<Vec<_>>(),
                ["skills.frontmatter"]
            );
        }
    }

    #[test]
    fn holds_a_skill_to_its_name_and_scope() {
        let named = |dir: &str, text: &str| -> Vec<&'static str> {
            skill_failures(&format!(".agents/skills/{dir}/SKILL.md"), dir, text)
                .iter()
                .map(|f| f.rule)
                .collect()
        };
        let valid = skill(&format!("description: {VALID}"));
        assert_eq!(named("bz-y", &valid), ["skills.name"]);
        let unprefixed = valid.replace("bz-x", "x");
        assert_eq!(named("x", &unprefixed), ["skills.name"]);
        assert_eq!(
            named("bz-x", &format!("---\ndescription: {VALID}\n---\n")),
            ["skills.name"]
        );
        assert_eq!(
            named("bz-x", "no frontmatter"),
            [
                "skills.name",
                "skills.description-length",
                "skills.description-scope"
            ]
        );
        assert_eq!(
            named("bz-x", &skill("description: Does X.")),
            ["skills.description-scope"]
        );
        // Its length is counted in UTF-16 units, as harnesses count it: é is one, 𝄞 is two.
        let pad = |unit: &str, n: usize| unit.repeat(n);
        let room = DESCRIPTION_MAX - VALID.encode_utf16().count();
        assert_eq!(
            named(
                "bz-x",
                &skill(&format!("description: {VALID}{}", pad("é", room)))
            ),
            Vec::<&str>::new()
        );
        assert_eq!(
            named(
                "bz-x",
                &skill(&format!("description: {VALID}{}", pad("𝄞", room / 2 + 1)))
            ),
            ["skills.description-length"]
        );
    }
}
