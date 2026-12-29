//! A crate stays small enough for one compiler: each `CRATE_LINES_MAX` lists has no more lines of
//! Rust under its `src/`, tests and all, than its entry says. `rustc` takes them at once, and its
//! memory grows with them (docs/standards/rust.md § Crates). The lines are counted, not the memory,
//! as a count is the same on every machine and fails the change that adds them.

use std::collections::BTreeMap;

use crate::finding::Finding;
use crate::rust_source::Sources;

const LIST: &str = "standards/crates.toml";

pub fn failures(sources: &Sources, listed: &BTreeMap<String, usize>) -> Vec<Finding> {
    let mut out = Vec::new();
    for (name, &max) in listed {
        let src = format!("crates/{name}/src/");
        let lines: usize = sources
            .parsed
            .iter()
            .filter(|(path, _)| path.starts_with(&src))
            .map(|(_, source)| source.lexed.source().lines().count())
            .sum();
        if lines == 0 {
            out.push(Finding::new(
                "crate-lines.missing",
                LIST,
                format!("CRATE_LINES_MAX lists {name}, which has no Rust in {src}. Drop it."),
            ));
        }
        if lines > max {
            out.push(Finding::new(
                "crate-lines.over",
                format!("crates/{name}"),
                format!(
                    "{name} has {lines} lines of Rust in src/, {} past the {max} its \
                     CRATE_LINES_MAX entry allows. One rustc compiles them all, tests too, and its \
                     memory grows with them. Put the new code in the crate whose subject it is, or \
                     in one of its own. Don't raise the number in {LIST} by yourself: ask the \
                     project's lead first (docs/standards/rust.md § Crates).",
                    lines - max
                ),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn found(max: usize) -> Vec<String> {
        let tree: MemTree = [
            ("crates/big/src/lib.rs", "mod a;\n\n// why\n"),
            ("crates/big/src/a/tests.rs", "fn t() {\n}\n"),
            // None of these is in the crate's own rustc.
            ("crates/big/src/page.html", "1\n2\n3\n"),
            ("crates/big/tests/api.rs", "mod a;\nmod b;\nmod c;\n"),
            (
                "crates/big/fuzz/fuzz_targets/a.rs",
                "mod a;\nmod b;\nmod c;\n",
            ),
            ("crates/bigger/src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ]
        .into_iter()
        .collect();
        failures(&Sources::read(&tree), &[("big".to_owned(), max)].into())
            .into_iter()
            .map(|f| f.message)
            .collect()
    }

    #[test]
    fn takes_a_crate_with_as_many_lines_as_its_entry_allows() {
        assert_eq!(found(5), Vec::<String>::new());
    }

    #[test]
    fn refuses_one_line_more_and_says_how_many_and_what_to_do() {
        let [message] = found(4).try_into().unwrap();
        assert!(
            message.starts_with("big has 5 lines of Rust in src/, 1 past the 4 "),
            "{message}"
        );
        assert!(
            message.contains("the crate whose subject it is"),
            "{message}"
        );
    }

    #[test]
    fn refuses_an_entry_for_a_crate_with_no_source() {
        let gone = [("gone".to_owned(), 9)].into();
        let messages: Vec<_> = failures(&Sources::read(&MemTree::default()), &gone)
            .into_iter()
            .map(|f| f.message)
            .collect();
        assert_eq!(
            messages,
            ["CRATE_LINES_MAX lists gone, which has no Rust in crates/gone/src/. Drop it."]
        );
    }
}
