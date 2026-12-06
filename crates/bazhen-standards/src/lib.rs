//! The repository's standards, checked over its files (docs/standards/code.md): each family of
//! rules reads the tree and the allow-lists under `standards/`, and says what breaks a rule.

pub mod attributes;
pub mod capped;
pub mod compiled;
pub mod configs;
pub mod context;
pub mod crate_names;
pub mod decoder_macros;
pub mod decoder_types;
pub mod finding;
pub mod flags;
pub mod harness_names;
pub mod heavy;
pub mod lists;
pub mod macros;
pub mod make;
pub mod manifests;
pub mod metadata;
pub mod names;
mod pattern;
pub mod product;
pub mod resolver;
pub mod rust_code;
pub mod rust_source;
pub mod shell;
pub mod signalling;
pub mod signals;
pub mod test_code;
pub mod tree;
pub mod unsafe_modules;
pub mod workflows;

use finding::Finding;
use lists::Lists;
use metadata::Metadata;
use rust_source::Sources;
use tree::Tree;

/// Every rule broken in `tree`, with `metadata` as `cargo metadata` reports the workspace or why
/// it couldn't, in file order. Lists that can't be read are the one finding: no rule that reads
/// them can be judged.
pub fn check(tree: &dyn Tree, metadata: Result<&Metadata, &str>) -> Vec<Finding> {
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
    out.extend(manifests::failures(tree));
    let sources = Sources::read(tree);
    out.extend(sources.failures.iter().cloned());
    out.extend(attributes::failures(&sources, &lists.crates));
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
    let test_only = test_code::test_only_files(&sources);
    out.extend(harness_names::failures(
        tree,
        &sources,
        &test_only,
        &lists.crates,
    ));
    out.extend(compiled::failures(&sources, &test_only));
    let product = product::Product::read(&sources, &test_only);
    out.extend(product.failures.iter().cloned());
    let manifest_names = crate_names::Manifests::read(tree);
    out.extend(manifest_names.failures.iter().cloned());
    let table = resolver::ModuleTable::new(&product.files, &manifest_names.crates(&product.crates));
    let macros = decoder_macros::Macros::read(
        tree,
        &table,
        &product,
        &lists.decoders.foreign_macros,
        &manifest_names,
    );
    out.extend(macros.failures);
    let carriers = decoder_types::Carriers::of(&table);
    out.extend(decoder_types::item_failures(
        &table,
        &carriers,
        &product,
        &lists.decoders.public_byte_fields,
    ));
    out.extend(signals::failures(
        tree,
        &sources,
        &test_only,
        &lists.signals,
    ));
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
    match metadata {
        Ok(meta) => {
            out.extend(metadata::failures(meta, tree));
            let crates = &lists.crates;
            out.extend(heavy::failures(
                meta,
                tree,
                &crates.heavy_crates,
                &crates.heavy_allowed,
            ));
        }
        Err(error) => out.push(Finding::new(
            "metadata.unreadable",
            "Cargo.toml",
            format!("`cargo metadata` failed, so the workspace can't be read:\n{error}"),
        )),
    }
    out.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
    out
}
