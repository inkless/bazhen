//! A crate stays small enough for one compiler: none has more lines of Rust under its `src/`, tests
//! and all, than `CRATE_LINES_DEFAULT`, or than its entry in `CRATE_LINES_MAX`. `rustc` takes them
//! at once, and its memory grows with them (docs/standards/rust.md § Crates). The lines are counted,
//! not the memory, as a count is the same on every machine and fails the change that adds them.

use std::collections::BTreeMap;

use crate::finding::Finding;
use crate::lists::{LinesMax, Max};
use crate::rust_source::Sources;

const LIST: &str = "standards/crates.toml";

pub fn failures(
    sources: &Sources,
    default: usize,
    own: &BTreeMap<String, LinesMax>,
) -> Vec<Finding> {
    let mut counted: BTreeMap<String, usize> = BTreeMap::new();
    for (path, source) in &sources.parsed {
        if let Some((name, _)) = path
            .strip_prefix("crates/")
            .and_then(|rest| rest.split_once("/src/"))
            .filter(|(name, _)| !name.contains('/'))
        {
            *counted.entry(name.to_owned()).or_default() += source.lexed.source().lines().count();
        }
    }
    let entries = own
        .iter()
        .filter_map(|(name, entry)| entry_failure(name, entry, counted.get(name), default));
    let over = counted
        .iter()
        .filter_map(|(name, &lines)| over(name, lines, default, own.get(name)));
    entries.chain(over).collect()
}

/// What is wrong with the entry of a crate that has `lines`, if any: it has no reason, or nothing
/// needs it.
fn entry_failure(
    name: &str,
    entry: &LinesMax,
    lines: Option<&usize>,
    default: usize,
) -> Option<Finding> {
    let raises = match entry.max {
        Max::Lines(max) => max >= default,
        Max::Unlimited(_) => true,
    };
    let (rule, message) = match lines {
        None => (
            "crate-lines.missing",
            format!(
                "CRATE_LINES_MAX lists {name}, which has no Rust in crates/{name}/src/. Drop it."
            ),
        ),
        Some(_) if entry.why.trim().is_empty() => (
            "crate-lines.no_reason",
            format!("CRATE_LINES_MAX lists {name} with an empty `why`. Say why it needs an entry."),
        ),
        // A quarter below, so that a change or two doesn't bring the entry back.
        Some(&lines) if raises && lines < default - default / 4 => (
            "crate-lines.unneeded",
            format!(
                "CRATE_LINES_MAX lists {name}, which has {lines} lines of Rust in src/, well below \
                 the {default} of CRATE_LINES_DEFAULT. Drop it."
            ),
        ),
        Some(_) => return None,
    };
    Some(Finding::new(rule, LIST, message))
}

fn over(name: &str, lines: usize, default: usize, own: Option<&LinesMax>) -> Option<Finding> {
    let (max, whose) = match own.map(|entry| entry.max) {
        None => (default, "CRATE_LINES_DEFAULT"),
        Some(Max::Lines(max)) => (max, "its CRATE_LINES_MAX entry"),
        Some(Max::Unlimited(_)) => return None,
    };
    let past = lines.checked_sub(max).filter(|&past| past > 0)?;
    Some(Finding::new(
        "crate-lines.over",
        format!("crates/{name}"),
        format!(
            "{name} has {lines} lines of Rust in src/, {past} past the {max} {whose} allows. One \
             rustc compiles them all, tests too, and its memory grows with them. Put the new code \
             in the crate whose subject it is, or in one of its own. Where that can't be, ask the \
             project's lead for a higher number or an exception in CRATE_LINES_MAX ({LIST}); don't \
             make one by yourself (docs/standards/rust.md § Crates)."
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists::Unlimited;
    use crate::tree::MemTree;

    const NONE: Max = Max::Unlimited(Unlimited::None);

    /// What the rule says of `big`, with five lines, and `small`, with three.
    fn found_why(default: usize, own: &[(&str, Max)], why: &str) -> Vec<String> {
        let tree: MemTree = [
            ("crates/big/src/lib.rs", "mod a;\n\n// why\n"),
            ("crates/big/src/a/tests.rs", "fn t() {\n}\n"),
            // None of these is in the crate's own rustc.
            ("crates/big/src/page.html", "1\n2\n3\n"),
            ("crates/big/tests/api.rs", "mod a;\nmod b;\nmod c;\n"),
            (
                "crates/big/fuzz/src/lib.rs",
                "mod a;\nmod b;\nmod c;\nmod d;\nmod e;\nmod f;\n",
            ),
            ("crates/small/src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
        ]
        .into_iter()
        .collect();
        let own = own
            .iter()
            .map(|&(name, max)| {
                let why = why.to_owned();
                (name.to_owned(), LinesMax { max, why })
            })
            .collect();
        failures(&Sources::read(&tree), default, &own)
            .into_iter()
            .map(|f| f.message)
            .collect()
    }

    fn found(default: usize, own: &[(&str, Max)]) -> Vec<String> {
        found_why(default, own, "why")
    }

    #[test]
    fn takes_a_crate_with_as_many_lines_as_its_entry_allows() {
        assert_eq!(found(4, &[("big", Max::Lines(5))]), Vec::<String>::new());
    }

    #[test]
    fn takes_a_crate_with_no_entry_and_as_many_lines_as_the_default() {
        assert_eq!(found(5, &[]), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_crate_with_no_entry_and_one_line_more_than_the_default() {
        let [message] = found(4, &[]).try_into().unwrap();
        let start = "big has 5 lines of Rust in src/, 1 past the 4 CRATE_LINES_DEFAULT allows. ";
        assert!(message.starts_with(start), "{message}");
    }

    #[test]
    fn refuses_one_line_more_and_says_how_many_and_what_to_do() {
        let [message] = found(9, &[("big", Max::Lines(4))]).try_into().unwrap();
        for told in [
            "big has 5 lines of Rust in src/, 1 past the 4 its CRATE_LINES_MAX entry allows. ",
            "the crate whose subject it is, or in one of its own",
            "ask the project's lead for a higher number or an exception",
        ] {
            assert!(message.contains(told), "{message}");
        }
    }

    #[test]
    fn takes_a_crate_of_any_size_whose_entry_says_it_has_no_limit() {
        assert_eq!(found(4, &[("big", NONE)]), Vec::<String>::new());
    }

    #[test]
    fn refuses_a_number_and_an_exception_with_an_empty_reason() {
        for max in [Max::Lines(5), NONE] {
            assert_eq!(
                found_why(4, &[("big", max)], " "),
                ["CRATE_LINES_MAX lists big with an empty `why`. Say why it \
                  needs an entry."],
                "{max:?}"
            );
        }
    }

    #[test]
    fn refuses_an_entry_for_a_crate_with_no_source() {
        assert_eq!(
            found(9, &[("gone", Max::Lines(9))]),
            ["CRATE_LINES_MAX lists gone, which has no Rust in crates/gone/src/. Drop it."]
        );
    }

    #[test]
    fn refuses_an_entry_that_raises_the_limit_of_a_crate_well_below_the_default() {
        for max in [Max::Lines(9), NONE] {
            assert_eq!(
                found(8, &[("big", max)]),
                ["CRATE_LINES_MAX lists big, which has 5 lines of Rust in \
                  src/, well below the 8 of CRATE_LINES_DEFAULT. Drop it."],
                "{max:?}"
            );
        }
        assert_eq!(found(8, &[("big", Max::Lines(6))]), Vec::<String>::new());
    }
}
