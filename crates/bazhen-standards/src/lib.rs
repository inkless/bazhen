//! The repository's standards, checked over its files (docs/standards/code.md): each family of
//! rules reads the tree and the allow-lists under `standards/`, and says what breaks a rule.

pub mod configs;
pub mod finding;
pub mod flags;
pub mod lists;
pub mod tree;

use finding::Finding;
use lists::Lists;
use tree::Tree;

/// Every rule broken in `tree`, in file order. Lists that can't be read are the one finding:
/// no rule that reads them can be judged.
pub fn check(tree: &dyn Tree) -> Vec<Finding> {
    let lists = match Lists::read(tree) {
        Ok(lists) => lists,
        Err(finding) => return vec![finding],
    };
    let mut out = configs::failures(tree);
    out.extend(flags::failures(tree, &lists.crates.rust_flag_exempt));
    out.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
    out
}
