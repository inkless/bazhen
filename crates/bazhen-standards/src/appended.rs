//! Files only ever appended to, as `APPENDED` in standards/tests.toml lists them: each is held to
//! what it was at the branch's merge base with main, which it must start with, byte for byte. One
//! main lacks is taken as empty there, so it may be added, and then only appended to. The list
//! only gains entries, so a file can't leave it, or move, to be held to nothing.

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::tree::Tree;

/// Where `APPENDED` is.
const LIST: &str = "standards/tests.toml";

/// An append-only file, and why it is.
struct Appended<'a> {
    path: &'a str,
    why: &'a str,
}

/// Every file `appended` lists that `now` doesn't start with as `base`, the branch's merge base
/// with main, had it: edited, cut short or removed, missing from the tree, or a link either side;
/// and each file main's list holds that `appended` no longer does. With no base, or a file or list
/// there that can't be read, it fails rather than holds nothing.
pub fn failures(appended: &Reasons, base: Result<&dyn Tree, &str>, now: &dyn Tree) -> Vec<Finding> {
    let base = match base {
        Ok(base) => base,
        Err(why) => {
            return appended
                .keys()
                .map(|path| {
                    Finding::new(
                        "appended.no-base",
                        path,
                        format!(
                            "no merge base with main to hold this append-only file to (a shallow \
                             clone needs fetch-depth: 0): {why}"
                        ),
                    )
                })
                .collect();
        }
    };
    let mut out = unlisted(appended, base);
    out.extend(
        appended
            .iter()
            .filter_map(|(path, why)| failure(&Appended { path, why }, base, now)),
    );
    out
}

/// Each file main's `APPENDED`, at `base`, lists that `appended` doesn't. Main's list file
/// without the table lists nothing, as before the table was added; a list file main lacks, or one
/// it has that can't be read, fails.
fn unlisted(appended: &Reasons, base: &dyn Tree) -> Vec<Finding> {
    let unreadable = |what: String| {
        vec![Finding::new(
            "appended.unreadable",
            LIST,
            format!("APPENDED can't be read at the merge base with main: {what}"),
        )]
    };
    if !base.paths().contains(LIST) {
        return unreadable("main has no such file".to_owned());
    }
    let text = match base.read(LIST).map(String::from_utf8) {
        Ok(Ok(text)) => text,
        Ok(Err(error)) => return unreadable(error.to_string()),
        Err(error) => return unreadable(error.to_string()),
    };
    let lists: toml::Table = match text.parse() {
        Ok(lists) => lists,
        Err(error) => return unreadable(error.to_string()),
    };
    let listed = match lists.get("APPENDED") {
        None => return Vec::new(),
        Some(toml::Value::Table(listed)) => listed,
        Some(_) => return unreadable("not a table".to_owned()),
    };
    listed
        .keys()
        .filter(|path| !appended.contains_key(*path))
        .map(|path| {
            Finding::new(
                "appended.unlisted",
                LIST,
                format!(
                    "APPENDED no longer lists {path}, which main's does: the list only gains \
                     entries, so a file it holds append-only stays held, where it is."
                ),
            )
        })
        .collect()
}

fn failure(file: &Appended<'_>, base: &dyn Tree, now: &dyn Tree) -> Option<Finding> {
    let found = |rule, what: String| Some(Finding::new(rule, file.path, what));
    if base.link(file.path).is_some() || now.link(file.path).is_some() {
        return found(
            "appended.link",
            format!(
                "a link, so this check can't read it as a file. {}",
                file.why
            ),
        );
    }
    let shipped = base.paths().contains(file.path);
    let was = if shipped {
        match base.read(file.path) {
            Ok(was) => was,
            Err(error) => {
                return found(
                    "appended.unreadable",
                    format!("can't be read at the merge base with main: {error}"),
                );
            }
        }
    } else {
        Vec::new()
    };
    if !now.paths().contains(file.path) {
        return if shipped {
            found(
                "appended.changed",
                format!("removed after it was on main. {}", file.why),
            )
        } else {
            found(
                "appended.missing",
                "not in the tree, so this check holds nothing there.".to_owned(),
            )
        };
    }
    match now.read(file.path) {
        Ok(is) if is.starts_with(&was) => None,
        Ok(_) => found(
            "appended.changed",
            format!(
                "changed after it was on main, not appended to: it no longer starts with main's \
                 copy. {}",
                file.why
            ),
        ),
        Err(error) => found("appended.unreadable", format!("can't be read: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io;

    use super::*;
    use crate::tree::MemTree;

    const FILE: Appended<'static> = Appended {
        path: "a/shipped.jsonl",
        why: "Why.",
    };

    fn listed(paths: &[&str]) -> Reasons {
        paths
            .iter()
            .map(|path| ((*path).to_owned(), "Why.".to_owned()))
            .collect()
    }

    fn found(base: Result<&dyn Tree, &str>, now: &MemTree) -> Vec<String> {
        failures(&listed(&[FILE.path]), base, now)
            .iter()
            .map(ToString::to_string)
            .filter(|finding| finding.starts_with(FILE.path))
            .collect()
    }

    fn tree(text: &str) -> MemTree {
        [(FILE.path, text)].into_iter().collect()
    }

    #[test]
    fn passes_an_append_and_a_file_main_lacks() {
        let base = tree("one\n");
        assert_eq!(found(Ok(&base), &tree("one\n")), Vec::<String>::new());
        assert_eq!(found(Ok(&base), &tree("one\ntwo\n")), Vec::<String>::new());
        let empty = MemTree::default();
        assert_eq!(found(Ok(&empty), &tree("one\n")), Vec::<String>::new());
    }

    #[test]
    fn names_a_file_edited_cut_short_written_before_or_removed() {
        let base = tree("one\ntwo\n");
        let changed = format!(
            "{}: changed after it was on main, not appended to: it no longer starts with main's \
             copy. Why.",
            FILE.path
        );
        for now in ["one\ntwO\n", "one\n", "zero\none\ntwo\n"] {
            assert_eq!(
                found(Ok(&base), &tree(now)),
                std::slice::from_ref(&changed),
                "{now:?}"
            );
        }
        assert_eq!(
            found(Ok(&base), &MemTree::default()),
            [format!("{}: removed after it was on main. Why.", FILE.path)]
        );
        let empty = MemTree::default();
        assert_eq!(
            found(Ok(&empty), &empty),
            [format!(
                "{}: not in the tree, so this check holds nothing there.",
                FILE.path
            )]
        );
    }

    /// A tree that lists the file but can't read it.
    struct Unreadable(BTreeSet<String>);

    impl Tree for Unreadable {
        fn paths(&self) -> &BTreeSet<String> {
            &self.0
        }
        fn read(&self, _: &str) -> io::Result<Vec<u8>> {
            Err(io::Error::other("bad object"))
        }
        fn link(&self, _: &str) -> Option<String> {
            None
        }
        fn exists(&self, path: &str) -> bool {
            self.0.contains(path)
        }
        fn links(&self) -> BTreeSet<String> {
            BTreeSet::new()
        }
    }

    #[test]
    fn fails_with_no_base_or_a_base_or_file_it_cant_read() {
        let now = tree("one\n");
        assert_eq!(
            found(Err("no main"), &now),
            [format!(
                "{}: no merge base with main to hold this append-only file to (a shallow clone \
                 needs fetch-depth: 0): no main",
                FILE.path
            )]
        );
        let unreadable = Unreadable([FILE.path.to_owned()].into());
        assert_eq!(
            found(Ok(&unreadable), &now),
            [format!(
                "{}: can't be read at the merge base with main: bad object",
                FILE.path
            )]
        );
        let mut linked = tree("one\n");
        linked.link_to(FILE.path, "elsewhere");
        assert_eq!(
            found(Ok(&linked), &now),
            [format!(
                "{}: a link, so this check can't read it as a file. Why.",
                FILE.path
            )]
        );
    }

    #[test]
    fn names_a_file_main_lists_that_the_list_no_longer_does() {
        let base: MemTree = [(
            LIST,
            "[APPENDED]\n\"a/shipped.jsonl\" = \"Why.\"\n\"b/kept.jsonl\" = \"Why.\"\n",
        )]
        .into_iter()
        .collect();
        let now = MemTree::default();
        let named = |appended: &[&str]| -> Vec<String> {
            failures(&listed(appended), Ok(&base), &now)
                .iter()
                .filter(|finding| finding.to_string().starts_with(LIST))
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            named(&["b/kept.jsonl", "c/moved.jsonl"]),
            [format!(
                "{LIST}: APPENDED no longer lists a/shipped.jsonl, which main's does: the list only \
                 gains entries, so a file it holds append-only stays held, where it is."
            )]
        );
        assert_eq!(
            named(&["a/shipped.jsonl", "b/kept.jsonl"]),
            Vec::<String>::new()
        );
        let before: MemTree = [(LIST, "COUNTED_KILLS_TARGETS = []\n")]
            .into_iter()
            .collect();
        assert_eq!(
            failures(&listed(&[]), Ok(&before), &now),
            Vec::<Finding>::new()
        );
        let missing = failures(&listed(&[]), Ok(&now), &now);
        assert_eq!(
            missing.iter().map(ToString::to_string).collect::<Vec<_>>(),
            [format!(
                "{LIST}: APPENDED can't be read at the merge base with main: main has no such file"
            )]
        );
        let broken: MemTree = [(LIST, "APPENDED = [")].into_iter().collect();
        let refused = failures(&listed(&[]), Ok(&broken), &now);
        assert!(
            refused.len() == 1
                && refused[0]
                    .to_string()
                    .starts_with(&format!("{LIST}: APPENDED can't be read at the merge base")),
            "{refused:?}"
        );
    }
}
