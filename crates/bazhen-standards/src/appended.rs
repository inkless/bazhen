//! Files only ever appended to: each is held to what it was at the branch's merge base with main,
//! which it must start with, byte for byte. One main lacks is taken as empty there, so it may be
//! added, and then only appended to.

use crate::finding::Finding;
use crate::tree::Tree;

/// An append-only file, and why it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Appended {
    pub path: &'static str,
    pub why: &'static str,
}

/// The files only ever appended to: the record of what the daemon's layers shipped, which its
/// binary's tests hold the layers it runs to.
pub const APPENDED: &[Appended] = &[Appended {
    path: "crates/bazhen-daemon-bin/shipped.jsonl",
    why: "It records each migration and event type a layer shipped, which databases and logs \
          hold by name, so a line once on main stays as it is: add a new migration or event type, \
          and append its line.",
}];

/// Every file of `appended` that `now` doesn't start with as `base`, the branch's merge base with
/// main, had it: edited, cut short or removed, missing from the tree, or a link either side. With no base, or a file there
/// that can't be read, it fails rather than holds nothing.
pub fn failures(
    appended: &[Appended],
    base: Result<&dyn Tree, &str>,
    now: &dyn Tree,
) -> Vec<Finding> {
    let base = match base {
        Ok(base) => base,
        Err(why) => {
            return appended
                .iter()
                .map(|file| {
                    Finding::new(
                        "appended.no-base",
                        file.path,
                        format!(
                            "no merge base with main to hold this append-only file to (a shallow \
                             clone needs fetch-depth: 0): {why}"
                        ),
                    )
                })
                .collect();
        }
    };
    appended
        .iter()
        .filter_map(|file| failure(file, base, now))
        .collect()
}

fn failure(file: &Appended, base: &dyn Tree, now: &dyn Tree) -> Option<Finding> {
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

    const FILE: Appended = Appended {
        path: "a/shipped.jsonl",
        why: "Why.",
    };

    fn found(base: Result<&dyn Tree, &str>, now: &MemTree) -> Vec<String> {
        failures(&[FILE], base, now)
            .iter()
            .map(ToString::to_string)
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
}
