//! The repository's standards, checked over its files (docs/standards/code.md): each family of
//! rules reads the tree and the allow-lists under `standards/`, and says what breaks a rule.

pub mod appended;
pub mod attributes;
pub mod capped;
pub mod children;
pub mod compiled;
pub mod configs;
pub mod content_debug;
pub mod context;
pub mod crate_deps;
pub mod crate_lines;
pub mod crate_names;
pub mod decoder_fns;
pub mod decoder_macros;
pub mod decoder_types;
pub mod decoders;
pub mod finding;
pub mod flags;
pub mod fn_length;
pub mod frozen;
pub mod harness_names;
pub mod heavy;
pub mod history;
pub mod includes;
pub mod joined;
pub mod layers;
pub mod lists;
pub mod macros;
pub mod make;
pub mod manifests;
pub mod metadata;
pub mod migrations;
pub mod names;
pub mod one_names;
pub mod panic_hooks;
mod pattern;
pub mod product;
pub mod protocol_objects;
pub mod resolver;
pub mod rust_code;
pub mod rust_source;
pub mod shell;
pub mod signalling;
pub mod signals;
pub mod socket_flags;
pub mod test_code;
pub mod tree;
pub mod unsafe_modules;
pub mod web_tools;
pub mod workflows;

use finding::Finding;
use lists::{Crates, Lists};
use metadata::Metadata;
use rust_source::Sources;
use tree::Tree;

/// Each `WORKFLOW_FREE` key `tree` lists that `base`, the tree at the merge base with main,
/// doesn't, as `crate key`: none when the lists can't be read, which `check` reports.
#[must_use]
pub fn free_added(tree: &dyn Tree, base: &dyn Tree) -> Vec<String> {
    Lists::read(tree).map_or_else(
        |_| Vec::new(),
        |lists| layers::free_added(base, &lists.crates),
    )
}

/// Each `WORKFLOW_RENAMED` entry `tree` lists whose rename has landed at `base`, the tree at the
/// merge base with main, as `crate new`, while the table is main's: none when the lists can't
/// be read, which `check` reports, or when the table differs, which `check` fails.
#[must_use]
pub fn renames_landed(tree: &dyn Tree, base: &dyn Tree) -> Vec<String> {
    Lists::read(tree).map_or_else(
        |_| Vec::new(),
        |lists| layers::renames_landed(base, &lists.crates),
    )
}

/// Every rule broken in `tree`, with `metadata` as `cargo metadata` reports the workspace or why
/// it couldn't, and `base` the tree at the branch's merge base with main or why there is none, in
/// file order. Lists that can't be read are the one finding: no rule that reads them can be
/// judged.
pub fn check(
    tree: &dyn Tree,
    metadata: Result<&Metadata, &str>,
    base: Result<&dyn Tree, &str>,
) -> Vec<Finding> {
    let lists = match Lists::read(tree) {
        Ok(lists) => lists,
        Err(finding) => return vec![finding],
    };
    let mut out = configs::failures(tree);
    out.extend(flags::failures(tree, &lists.crates.rust_flag_exempt));
    let (makefile, made) = make::failures(tree, &lists.tests.counted_kills_targets);
    out.extend(made);
    out.extend(names::failures(tree, &makefile.menu()));
    out.extend(workflows::failures(tree, &makefile.targets));
    out.extend(context::failures(tree));
    out.extend(web_tools::failures(tree));
    out.extend(manifests::failures(tree));
    let sources = Sources::read(tree);
    out.extend(sources.failures.iter().cloned());
    out.extend(attributes::failures(&sources, &lists.crates));
    out.extend(fn_length::failures(tree, &sources));
    out.extend(crate_lines::failures(
        &sources,
        lists.crates.crate_lines_default,
        &lists.crates.crate_lines_max,
    ));
    out.extend(socket_flags::failures(&sources));
    out.extend(macros::failures(
        tree,
        &sources,
        &lists.crates.macro_modules,
    ));
    out.extend(unsafe_modules::failures(
        tree,
        &sources,
        &lists.crates.unsafe_modules,
    ));
    out.extend(panic_hooks::failures(
        tree,
        &sources,
        &lists.crates.panic_hook_exempt,
    ));
    let test_only = test_code::test_only_files(&sources);
    out.extend(harness_names::failures(
        tree,
        &sources,
        &test_only,
        &lists.crates,
    ));
    out.extend(one_names::failures(
        tree,
        &sources,
        &test_only,
        &lists.crates.named_by_one,
    ));
    out.extend(layers::failures(
        tree,
        &sources,
        &test_only,
        &lists.crates,
        metadata.ok(),
        base,
    ));
    out.extend(compiled::failures(&sources, &test_only));
    out.extend(protocol_objects::failures(&sources, &test_only));
    let product = product::Product::read(&sources, &test_only);
    out.extend(decoders::rule(tree, &product, &lists.decoders));
    out.extend(content_debug::failures(&product, &lists.content));
    out.extend(migrations::unhomed(&product));
    out.extend(signals::failures(
        tree,
        &sources,
        &test_only,
        &lists.signals,
    ));
    out.extend(children::failures(&sources, &test_only, metadata.ok()));
    // With no report from Cargo, or one that can't say which crates reach the holder, every
    // crate is taken to reach it.
    let reaching = match metadata.map(signalling::holder_reaching) {
        Ok(Ok(crates)) => Some(crates),
        Ok(Err(finding)) => {
            out.push(finding);
            None
        }
        Err(_) => None,
    };
    out.extend(signalling::failures(
        &sources,
        &test_only,
        &lists.signals.non_signalling_closes,
        reaching.as_ref(),
    ));
    out.extend(migrations::failures(tree, &sources, base));
    out.extend(frozen::failures(&sources, base, tree));
    out.extend(appended::failures(&lists.tests.appended, base, tree));
    match metadata {
        Ok(meta) => out.extend(workspace_failures(meta, tree, &lists.crates)),
        Err(error) => out.push(Finding::new(
            "metadata.unreadable",
            "Cargo.toml",
            format!("`cargo metadata` failed, so the workspace can't be read:\n{error}"),
        )),
    }
    out.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
    out
}

/// Every rule broken in what Cargo reports of the workspace.
fn workspace_failures(meta: &Metadata, tree: &dyn Tree, crates: &Crates) -> Vec<Finding> {
    let heavy = &crates.heavy_crates;
    let mut out = metadata::failures(meta, tree);
    out.extend(metadata::rusqlite_feature_failures(meta));
    out.extend(heavy::failures(meta, tree, heavy, &crates.heavy_allowed));
    out.extend(crate_deps::failures(meta, heavy, &crates.crate_deps));
    out
}
