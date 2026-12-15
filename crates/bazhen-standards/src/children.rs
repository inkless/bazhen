//! A `Child`'s own kill needs no chokepoint while its child is unreaped and reaped only through
//! that `Child` (docs/standards/rust.md § Signals). A process inherits an ignored SIGCHLD across
//! `exec`, and on Linux that has the kernel reap each child as it exits, behind its `Child`, whose
//! kill then reaches whatever takes the pid; `SA_NOCLDWAIT` does the same once a process sets it.
//! macOS reaps so only for what the process set itself, but the rule holds there too. So every
//! binary that can run a `Child`'s kill from its product code calls `keep_exited_children` in its
//! `main`. A binary, or an example, runs its own files, the rest of its crate's `src`, and the
//! crates it depends on. Cargo's own targets are at its default places (`metadata`); a fuzz
//! target, built only by cargo-fuzz in a workspace of its own, isn't read.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::finding::Finding;
use crate::metadata::Metadata;
use crate::rust_source::{Sources, group, is, is_punct, line};
use crate::test_code::product;

/// A `Child`'s methods that send its child a signal.
const KILLS: &[&str] = &["kill", "start_kill"];

/// The start's method that has a `Child` kill its child when it is dropped, unless handed `false`.
const ON_DROP: &str = "kill_on_drop";

/// What makes the kernel keep an exited child until it is waited for.
const KEEP: &str = "keep_exited_children";

/// Each place product code kills a `Child` that a binary not calling `keep_exited_children` in
/// its main file runs. With no `meta`, every binary in the workspace is taken to run it.
pub fn failures(
    sources: &Sources,
    test_only: &BTreeSet<String>,
    meta: Option<&Metadata>,
) -> Vec<Finding> {
    let unkept: Vec<&str> = sources
        .parsed
        .iter()
        .filter(|(file, source)| is_main(file) && !main_keeps(product(source.lexed.tokens.clone())))
        .map(|(file, _)| file.as_str())
        .collect();
    let mut out = Vec::new();
    for (file, source) in &sources.parsed {
        let Some((krate, within)) = crate_of(file) else {
            continue;
        };
        if test_only.contains(file)
            || !(within.starts_with("src/") || within.starts_with("examples/"))
        {
            continue;
        }
        let mut kills = Vec::new();
        child_kills(product(source.lexed.tokens.clone()), &mut kills);
        if kills.is_empty() {
            continue;
        }
        let running = meta.map(|m| dependents(m, krate));
        for main in &unkept {
            let Some((main_crate, main_within)) = crate_of(main) else {
                continue;
            };
            let runs = match own_target(within) {
                Some(own) => main_crate == krate && own_target(main_within) == Some(own),
                None => running.as_ref().is_none_or(|r| r.contains(main_crate)),
            };
            if !runs {
                continue;
            }
            out.extend(kills.iter().map(|(at, call)| {
                Finding::new(
                    "signal-chokepoints.child-unkept",
                    file,
                    format!(
                        "kills a `Child` ({call}), which {main} runs without calling {KEEP}: on \
                         Linux an ignored SIGCHLD it inherits reaps the child behind the \
                         `Child`, whose kill then reaches whatever takes the pid. Call {KEEP} \
                         first in main \
                         (docs/standards/rust.md § Signals)."
                    ),
                )
                .at_line(*at)
            }));
        }
    }
    out
}

/// A file's crate directory and its path within it.
fn crate_of(file: &str) -> Option<(&str, &str)> {
    let rest = file.strip_prefix("crates/")?;
    let (name, within) = rest.split_once('/')?;
    Some((file.get(..("crates/".len() + name.len()))?, within))
}

/// The folders a crate's binaries and examples are in, each its own target's.
const TARGET_FOLDERS: &[&str] = &["src/bin/", "examples/"];

/// Whether a path within a crate is a binary's or an example's main file, at Cargo's default
/// place.
fn is_main(file: &str) -> bool {
    let Some((_, within)) = crate_of(file) else {
        return false;
    };
    within == "src/main.rs"
        || TARGET_FOLDERS.iter().any(|folder| {
            within.strip_prefix(folder).is_some_and(|target| {
                target
                    .split_once('/')
                    .is_none_or(|(_, rest)| rest == "main.rs")
            })
        })
}

/// The folder and name of the binary under `src/bin`, or the example, whose own file a path
/// within a crate is.
fn own_target(within: &str) -> Option<(&str, &str)> {
    TARGET_FOLDERS.iter().find_map(|folder| {
        let target = within.strip_prefix(folder)?;
        Some((
            *folder,
            target
                .split_once('/')
                .map_or(target.trim_end_matches(".rs"), |(dir, _)| dir),
        ))
    })
}

/// Whether the `fn main` of `stream`, a main file's, calls `keep_exited_children`.
fn main_keeps(stream: TokenStream) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens.iter().enumerate().any(|(i, token)| {
        let named = matches!(token, TokenTree::Ident(f) if is(f, "fn"))
            && matches!(tokens.get(i + 1), Some(TokenTree::Ident(m)) if is(m, "main"));
        named
            && tokens
                .iter()
                .skip(i + 2)
                .find_map(|t| group(Some(t), Delimiter::Brace))
                .is_some_and(|body| calls(body.stream(), KEEP))
    })
}

/// The directories of `krate` and of each member that depends on it at run time, however many
/// members deep.
fn dependents(meta: &Metadata, krate: &str) -> BTreeSet<String> {
    let root = format!("{}/", meta.workspace_root.trim_end_matches('/'));
    let dir = |manifest: &str| {
        manifest
            .strip_prefix(&root)
            .map(|path| path.trim_end_matches("/Cargo.toml").to_owned())
    };
    let mut names: BTreeSet<&str> = meta
        .packages
        .iter()
        .filter(|p| dir(&p.manifest_path).as_deref() == Some(krate))
        .map(|p| p.name.as_str())
        .collect();
    let mut grew = true;
    while grew {
        grew = false;
        for package in &meta.packages {
            if !names.contains(package.name.as_str())
                && package
                    .dependencies
                    .iter()
                    .any(|d| d.kind.is_none() && names.contains(d.name.as_str()))
            {
                names.insert(&package.name);
                grew = true;
            }
        }
    }
    let mut dirs: BTreeSet<String> = meta
        .packages
        .iter()
        .filter(|p| names.contains(p.name.as_str()))
        .filter_map(|p| dir(&p.manifest_path))
        .collect();
    dirs.insert(krate.to_owned());
    dirs
}

/// Each `.kill()` or `.start_kill()` with nothing in its parentheses, a `Child`'s, each
/// `Child::kill(…)` or `Child::start_kill(…)`, and each `.kill_on_drop(…)` not handed `false`,
/// in `stream`: its line, and how it is written.
fn child_kills(stream: TokenStream, out: &mut Vec<(usize, String)>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        if let TokenTree::Group(g) = token {
            child_kills(g.stream(), out);
        }
        let Some(TokenTree::Ident(name)) = tokens.get(i + 1) else {
            continue;
        };
        let args = group(tokens.get(i + 2), Delimiter::Parenthesis);
        if let Some(handed) = args.map(|a| a.stream().to_string())
            && is_punct(Some(token), '.')
            && is(name, ON_DROP)
            && handed != "false"
        {
            out.push((line(name.span()), format!(".{ON_DROP}({handed})")));
            continue;
        }
        let Some(kill) = KILLS.iter().find(|k| is(name, k)) else {
            continue;
        };
        let method = is_punct(Some(token), '.') && args.is_some_and(|a| a.stream().is_empty());
        let by_path = i >= 2
            && matches!(tokens.get(i - 2), Some(TokenTree::Ident(c)) if is(c, "Child"))
            && is_punct(tokens.get(i - 1), ':')
            && is_punct(Some(token), ':')
            && args.is_some();
        if method {
            out.push((line(name.span()), format!(".{kill}()")));
        } else if by_path {
            out.push((line(name.span()), format!("Child::{kill}")));
        }
    }
}

/// Whether `stream` calls `name`.
fn calls(stream: TokenStream, name: &str) -> bool {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    tokens.iter().enumerate().any(|(i, token)| match token {
        TokenTree::Group(g) => calls(g.stream(), name),
        TokenTree::Ident(called) => {
            is(called, name) && group(tokens.get(i + 1), Delimiter::Parenthesis).is_some()
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::tests::{dep, meta, pkg};
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    /// Each finding in `files` as `file:line call main`.
    fn found(files: &[(&str, &str)], meta: Option<&Metadata>) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        let sources = Sources::read(&tree);
        assert_eq!(sources.failures, [], "every file parses");
        let mut out = failures(&sources, &test_only_files(&sources), meta);
        out.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
        out.iter()
            .map(|f| {
                let m = &f.message;
                let between = |from: &str, to: &str| {
                    m.split_once(from)
                        .and_then(|(_, rest)| rest.split_once(to))
                        .map_or("", |(part, _)| part)
                };
                format!(
                    "{}:{} {} {}",
                    f.file,
                    f.line.unwrap_or(0),
                    between("(", "), which"),
                    between("which ", " runs")
                )
            })
            .collect()
    }

    const FILES: &[(&str, &str)] = &[
        (
            "crates/tools/src/bin/hook/main.rs",
            "mod run;\nfn main() { run::go(); }\n",
        ),
        (
            "crates/tools/src/bin/hook/run.rs",
            "pub fn go(mut c: Child) {\n    let _ = c.kill();\n    Command::new(\"x\").kill_on_drop(true).kill_on_drop(false);\n}\n#[cfg(test)]\nmod tests {\n    fn t(mut c: Child) { c.kill().unwrap(); }\n}\n",
        ),
        (
            "crates/tools/src/bin/kept.rs",
            "fn main() {\n    bazhen_host_guard::keep_exited_children().unwrap();\n    let _ = child.start_kill();\n}\n",
        ),
        (
            "crates/tools/src/bin/other.rs",
            "fn main() {}\nfn setup() { bazhen_pid::keep_exited_children().unwrap(); }\n",
        ),
        (
            "crates/tools/examples/demo/main.rs",
            "mod go;\nfn main() { go::run(); }\n",
        ),
        (
            "crates/tools/examples/demo/go.rs",
            "pub fn run(mut c: Child) {\n    c.start_kill().ok();\n}\n",
        ),
        (
            "crates/lib/src/lib.rs",
            "pub fn stop(c: &mut Child) {\n    let _ = Child::kill(c);\n    tree.kill(pid);\n    let k = c.kill;\n    let _ = Child::kill;\n}\n",
        ),
        ("crates/app/src/main.rs", "fn main() { lib::stop(c); }\n"),
        (
            "crates/tools/tests/t.rs",
            "fn t(mut c: Child) { c.kill().unwrap(); }\n",
        ),
    ];

    #[test]
    fn holds_each_binary_that_can_run_a_childs_kill_to_keeping_exited_children() {
        assert_eq!(
            found(FILES, None),
            [
                "crates/lib/src/lib.rs:2 Child::kill crates/app/src/main.rs",
                "crates/lib/src/lib.rs:2 Child::kill crates/tools/examples/demo/main.rs",
                "crates/lib/src/lib.rs:2 Child::kill crates/tools/src/bin/hook/main.rs",
                "crates/lib/src/lib.rs:2 Child::kill crates/tools/src/bin/other.rs",
                "crates/tools/examples/demo/go.rs:2 .start_kill() crates/tools/examples/demo/main.rs",
                "crates/tools/src/bin/hook/run.rs:2 .kill() crates/tools/src/bin/hook/main.rs",
                "crates/tools/src/bin/hook/run.rs:3 .kill_on_drop(true) crates/tools/src/bin/hook/main.rs",
            ]
        );
    }

    #[test]
    fn takes_a_librarys_kill_to_the_binaries_of_the_members_that_depend_on_it_to_run() {
        let workspace = meta(vec![
            pkg("lib", vec![], vec![]),
            pkg("app", vec![], vec![dep("lib", None)]),
            pkg("tools", vec![], vec![dep("lib", Some("dev"))]),
        ]);
        assert_eq!(
            found(FILES, Some(&workspace)),
            [
                "crates/lib/src/lib.rs:2 Child::kill crates/app/src/main.rs",
                "crates/tools/examples/demo/go.rs:2 .start_kill() crates/tools/examples/demo/main.rs",
                "crates/tools/src/bin/hook/run.rs:2 .kill() crates/tools/src/bin/hook/main.rs",
                "crates/tools/src/bin/hook/run.rs:3 .kill_on_drop(true) crates/tools/src/bin/hook/main.rs",
            ]
        );
    }
}
