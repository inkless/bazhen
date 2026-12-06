//! A base whose Rust tests don't list, as when main itself doesn't compile: the tests are listed at
//! the newest of its first-parent ancestors that lists instead, within [`BASE_WALK`], and only the
//! tests the branch adds are judged. Without it, every pull request would be refused until main
//! compiled again, the one that fixes it included.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{Branch, Runner, Unjudged, counted, git, say};
use crate::build_scope::Scope;
use crate::nextest::RustTest;
use crate::port::{added_fn_names, test_name};

/// The most ancestors of the base whose tests falsify lists, each one test build of the workspace.
/// main gathers commits it can't list only through merges falsify didn't pass, as every other
/// pull request's HEAD carries the break and is refused there.
pub(super) const BASE_WALK: usize = 3;

/// The ancestor of the base the Rust tests were listed at, as the base's don't list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallback {
    /// The ancestor's commit.
    pub at: String,
    /// How many first-parent commits before the base it is.
    pub back: usize,
    /// The tests new since the ancestor that the base's own commits add, which aren't judged.
    pub mains: Vec<RustTest>,
}

/// An ancestor of the base whose tests list.
pub(super) struct Ancestor {
    at: String,
    back: usize,
}

/// The list report new tests are told from: the base's, `at_base`, where it listed; else that of
/// the newest of the base's first-parent ancestors, at most [`BASE_WALK`] back, whose tests list,
/// each checked out in the runner's worktree in turn, and HEAD checked out again after.
///
/// # Errors
///
/// No ancestor tried lists either, or git couldn't check one out.
pub(super) fn base_listing(
    runner: &Runner,
    branch: &Branch,
    at_base: Option<Value>,
) -> Result<(Value, Option<Ancestor>), Unjudged> {
    if let Some(report) = at_base {
        return Ok((report, None));
    }
    let walk = git(
        &[
            "rev-list",
            "--first-parent",
            &format!("--max-count={}", BASE_WALK + 1),
            &branch.base,
        ],
        &branch.top,
        &branch.env,
    )?;
    let checkout = |commit: &str| {
        git(
            &["checkout", "--quiet", "--detach", commit],
            &runner.dir,
            &branch.env,
        )
    };
    let mut tried = Vec::new();
    for (back, commit) in walk.lines().skip(1).enumerate() {
        checkout(commit)?;
        if let Some(report) = runner.list_tests(&Scope::Workspace)? {
            checkout(&branch.head)?;
            let at = commit.to_owned();
            return Ok((report, Some(Ancestor { at, back: back + 1 })));
        }
        tried.push(commit.to_owned());
    }
    Err(Unjudged::Refused(unlisted(&branch.base, &tried)))
}

/// Takes out of `added`, the tests new since `ancestor`, those the base's own commits add, and
/// counts them among the base's tests, `at_base`; says so, and gives what it did. Nothing when the
/// base's tests listed.
///
/// # Errors
///
/// git couldn't diff the Rust.
pub(super) fn leave_out_bases(
    branch: &Branch,
    ancestor: Option<Ancestor>,
    added: &mut Vec<RustTest>,
    at_base: &mut BTreeSet<String>,
) -> Result<Option<Fallback>, Unjudged> {
    let Some(Ancestor { at, back }) = ancestor else {
        return Ok(None);
    };
    let rust_diff =
        |from: &str, to: &str| git(&["diff", from, to, "--", "*.rs"], &branch.top, &branch.env);
    let (mains, branchs) = split_by_adder(
        std::mem::take(added),
        &rust_diff(&at, &branch.base)?,
        &rust_diff(&branch.base, &branch.head)?,
    );
    *added = branchs;
    at_base.extend(mains.iter().map(RustTest::key));
    let fallback = Fallback { at, back, mains };
    for line in fallback_lines(&branch.base, &fallback) {
        say(&line);
    }
    Ok(Some(fallback))
}

/// Splits `added`, the tests new since an ancestor of the base, into those the base's own commits
/// add and those the branch does, by the patches of the Rust from the ancestor to the base
/// (`base_adds`) and from the base to HEAD (`branch_adds`). A test is the base's when a line of
/// `base_adds` declares a `fn` of its name and no line of `branch_adds` does. A test whose name no
/// `fn` line declares, as a macro's case, is the branch's, so it is judged.
#[must_use]
pub(super) fn split_by_adder(
    added: Vec<RustTest>,
    base_adds: &str,
    branch_adds: &str,
) -> (Vec<RustTest>, Vec<RustTest>) {
    let by_base = added_fn_names(base_adds);
    let by_branch = added_fn_names(branch_adds);
    added.into_iter().partition(|t| {
        let name = test_name(&t.path);
        by_base.contains(name) && !by_branch.contains(name)
    })
}

/// What falsify says of a fallback as it takes it, the tests it leaves out included.
#[must_use]
pub(super) fn fallback_lines(base: &str, fallback: &Fallback) -> Vec<String> {
    let mut lines = vec![format!(
        "falsify: `cargo-nextest nextest list` failed at the base, {}, so the Rust tests are \
         listed at {}, the newest of its ancestors whose tests list, {} back. Only the tests new \
         since the base are judged: the base's own commits were judged on their pull requests.",
        short(base),
        short(&fallback.at),
        counted(fallback.back, "commit")
    )];
    lines.extend(
        fallback
            .mains
            .iter()
            .map(|t| format!("  not judged, as the base adds it: {} {}", t.target, t.path)),
    );
    lines
}

/// The refusal when neither the base nor any ancestor [`listed_ancestor`] tried lists.
#[must_use]
pub(super) fn unlisted(base: &str, tried: &[String]) -> String {
    let ancestors = tried.last().map_or_else(String::new, |oldest| {
        format!(
            ", nor at the {} before it, back to {}",
            counted(tried.len(), "commit"),
            short(oldest)
        )
    });
    format!(
        "falsify: `cargo-nextest nextest list` failed at the base, {}{ancestors}, so the tests the \
         branch adds can't be told from those it keeps. Run `make test-rust` there to see why",
        short(base)
    )
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(target: &str, path: &str) -> RustTest {
        RustTest {
            target: target.to_owned(),
            path: path.to_owned(),
        }
    }

    #[test]
    fn leaves_out_a_test_the_bases_commits_declare_and_the_branch_doesnt() {
        let base_adds = "+++ b/crates/a/tests/census.rs\n+#[test]\n+fn counts_six() {}\n\
                         +fn shared() {}\n";
        let branch_adds = "+++ b/crates/a/src/lib.rs\n+fn shared() {}\n+fn fixes_it() {}\n \
                           fn counts_six() {}\n";
        let added = vec![
            test("a::census", "counts_six"),
            test("a", "tests::shared"),
            test("a", "tests::fixes_it"),
            test("a", "cases::case_1"),
        ];
        assert_eq!(
            split_by_adder(added, base_adds, branch_adds),
            (
                vec![test("a::census", "counts_six")],
                vec![
                    test("a", "tests::shared"),
                    test("a", "tests::fixes_it"),
                    test("a", "cases::case_1"),
                ]
            )
        );
    }

    #[test]
    fn says_where_it_listed_and_each_test_it_leaves_out() {
        let fallback = Fallback {
            at: "fedcba9876543210".to_owned(),
            back: 1,
            mains: vec![test("a::census", "counts_six")],
        };
        assert_eq!(
            fallback_lines("0123456789abcdef", &fallback),
            [
                "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, so the \
                 Rust tests are listed at fedcba987654, the newest of its ancestors whose tests \
                 list, 1 commit back. Only the tests new since the base are judged: the base's \
                 own commits were judged on their pull requests.",
                "  not judged, as the base adds it: a::census counts_six",
            ]
        );
    }

    #[test]
    fn names_how_far_back_it_tried_when_no_ancestor_lists() {
        let tried = ["1111111111119".to_owned(), "2222222222229".to_owned()];
        assert_eq!(
            [
                unlisted("0123456789abcdef", &tried),
                unlisted("0123456789abcdef", &[])
            ],
            [
                "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, nor at \
                 the 2 commits before it, back to 222222222222, so the tests the branch adds \
                 can't be told from those it keeps. Run `make test-rust` there to see why",
                "falsify: `cargo-nextest nextest list` failed at the base, 0123456789ab, so the \
                 tests the branch adds can't be told from those it keeps. Run `make test-rust` \
                 there to see why",
            ]
        );
    }
}
