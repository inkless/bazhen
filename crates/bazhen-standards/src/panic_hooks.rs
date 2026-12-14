//! The panic hook rule: each binary's `main` sets bazhen-panic's hook before anything else, so
//! the default hook never prints a panic's whole message, which can hold whatever the process held,
//! to a stderr a log or an agent reads. A binary that may keep the default hook is listed in
//! `PANIC_HOOK_EXEMPT` with why.

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::rust_source::{Sources, line};
use crate::tree::Tree;

const LIST: &str = "standards/crates.toml";

/// The path the first statement of a binary's `main` calls.
const HOOK: [&str; 2] = ["bazhen_panic", "log_panics"];

/// The crates whose binaries run beside a person's terminals: the CLI, the daemon, the holder,
/// the hook and bazhen-peer. None of their binaries may be exempt, whatever reason is given.
const PRODUCTS: [&str; 5] = [
    "bazhen",
    "bazhen-daemon-bin",
    "bazhen-holder",
    "bazhen-hook",
    "bazhen-peer",
];

pub fn failures(tree: &dyn Tree, sources: &Sources, exempt: &Reasons) -> Vec<Finding> {
    let mut out = Vec::new();
    for (file, source) in &sources.parsed {
        if is_binary_root(file) && !exempt.contains_key(file) {
            out.extend(file_failure(file, &source.file));
        }
    }
    for file in exempt.keys() {
        if !is_binary_root(file) || !sources.holds(file, tree) {
            out.push(Finding::new(
                "panic-hooks.listed-missing",
                LIST,
                format!("PANIC_HOOK_EXEMPT lists {file}, which is no binary's root."),
            ));
        } else if PRODUCTS.contains(&crate_of(file)) {
            out.push(Finding::new(
                "panic-hooks.product-exempt",
                LIST,
                format!(
                    "PANIC_HOOK_EXEMPT lists {file}, a binary of a product crate, which runs \
                     beside a person's terminals and must set the hook (docs/standards/rust.md \
                     § Panics)."
                ),
            ));
        }
    }
    out
}

/// The name of the crate under `crates/` that `path` lies in.
fn crate_of(path: &str) -> &str {
    path.strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .map_or("", |(name, _)| name)
}

/// Whether `path` is a binary's root: a crate's `src/main.rs`, or a file or a directory's
/// `main.rs` under its `src/bin/`.
fn is_binary_root(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("crates/") else {
        return false;
    };
    let Some((name, within)) = rest.split_once('/') else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    within == "src/main.rs"
        || within
            .strip_prefix("src/bin/")
            .is_some_and(|bin| match bin.split_once('/') {
                Some((dir, file)) => !dir.is_empty() && file == "main.rs",
                None => bin.strip_suffix(".rs").is_some_and(|stem| !stem.is_empty()),
            })
}

/// Why the binary root `file`'s `main` doesn't start by setting the hook, if it doesn't.
pub fn file_failure(file: &str, parsed: &syn::File) -> Option<Finding> {
    let main = parsed.items.iter().find_map(|item| match item {
        syn::Item::Fn(f) if f.sig.ident == "main" => Some(f),
        _ => None,
    });
    let Some(main) = main else {
        return Some(Finding::new(
            "panic-hooks.no-main",
            file,
            "is a binary's root with no `fn main` the panic hook rule can read. Write its main \
             here, or list it in PANIC_HOOK_EXEMPT in standards/crates.toml with why \
             (docs/standards/rust.md § Panics).",
        ));
    };
    if let Some(attribute) = main.attrs.first() {
        return Some(
            Finding::new(
                "panic-hooks.attributed",
                file,
                "main carries an attribute, and an attribute macro such as `#[tokio::main]` runs \
                 code before main's first written statement, so before the hook is set. Write \
                 main without one; a doc comment belongs on the module (docs/standards/rust.md \
                 § Panics).",
            )
            .at_line(line(attribute.pound_token.spans[0])),
        );
    }
    if main.block.stmts.first().is_some_and(sets_hook) {
        return None;
    }
    Some(
        Finding::new(
            "panic-hooks.unset",
            file,
            "main doesn't start with `bazhen_panic::log_panics(…)`, so a panic before it, or \
             anywhere if it never comes, prints its whole message to stderr, where it can carry \
             whatever the process held. Set the hook first, or list the binary in \
             PANIC_HOOK_EXEMPT in standards/crates.toml with why (docs/standards/rust.md § Panics).",
        )
        .at_line(line(main.sig.ident.span())),
    )
}

/// Whether `stmt` is a call of the hook's setter, by its path as written.
fn sets_hook(stmt: &syn::Stmt) -> bool {
    let syn::Stmt::Expr(syn::Expr::Call(call), _) = stmt else {
        return false;
    };
    let syn::Expr::Path(called) = call.func.as_ref() else {
        return false;
    };
    called.qself.is_none()
        && called.path.leading_colon.is_none()
        && called.path.segments.len() == HOOK.len()
        && called
            .path
            .segments
            .iter()
            .zip(HOOK)
            .all(|(segment, name)| segment.ident == name && segment.arguments.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn rules(file: &str, text: &str) -> Option<String> {
        file_failure(file, &syn::parse_file(text).unwrap())
            .map(|f| format!("{} {}", f.rule, f.line.unwrap_or(0)))
    }

    #[test]
    fn refuses_a_main_that_doesnt_set_the_hook_before_anything_else() {
        let root = "crates/a/src/main.rs";
        assert_eq!(
            rules(
                root,
                "fn main() {\n    bazhen_panic::log_panics(Also::Stderr);\n    run();\n}\n"
            ),
            None
        );
        for (text, at) in [
            ("fn main() {\n    run();\n}\n", 1),
            (
                "\nfn main() {\n    run();\n    bazhen_panic::log_panics(Also::Stderr);\n}\n",
                2,
            ),
            ("fn main() {}\n", 1),
            ("fn main() {\n    let _ = bazhen_panic::log_panics;\n}\n", 1),
            ("fn main() {\n    other::log_panics(Also::Stderr);\n}\n", 1),
            (
                "fn main() {\n    ::bazhen_panic::log_panics(Also::Stderr);\n}\n",
                1,
            ),
        ] {
            assert_eq!(
                rules(root, text),
                Some(format!("panic-hooks.unset {at}")),
                "{text}"
            );
        }
        assert_eq!(
            rules(root, "fn run() {}\n"),
            Some("panic-hooks.no-main 0".to_owned())
        );
    }

    #[test]
    fn refuses_an_attribute_on_main_whatever_main_starts_with() {
        let root = "crates/a/src/main.rs";
        for (text, at) in [
            (
                "#[tokio::main]\nasync fn main() {\n    bazhen_panic::log_panics(Also::Stderr);\n}\n",
                1,
            ),
            (
                "\n/// Runs.\nfn main() {\n    bazhen_panic::log_panics(Also::Stderr);\n}\n",
                2,
            ),
            ("#[inline]\nfn main() {\n    run();\n}\n", 1),
        ] {
            assert_eq!(
                rules(root, text),
                Some(format!("panic-hooks.attributed {at}")),
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_to_exempt_a_product_binary_whatever_the_reason() {
        let unset = "fn main() {\n    run();\n}\n";
        let products = [
            "crates/bazhen/src/main.rs",
            "crates/bazhen-daemon-bin/src/main.rs",
            "crates/bazhen-holder/src/main.rs",
            "crates/bazhen-hook/src/main.rs",
            "crates/bazhen-peer/src/bin/peer.rs",
        ];
        let tree: MemTree = products
            .iter()
            .copied()
            .chain(["crates/bazhen-tools/src/main.rs"])
            .map(|file| (file, unset))
            .collect();
        let exempt: Reasons = products
            .iter()
            .copied()
            .chain(["crates/bazhen-tools/src/main.rs"])
            .map(|k| (k.to_owned(), "tooling: why".to_owned()))
            .collect();
        let found = failures(&tree, &Sources::read(&tree), &exempt);
        let told: Vec<_> = found
            .iter()
            .map(|f| {
                let named = products.iter().find(|file| f.message.contains(**file));
                (f.rule, named.copied())
            })
            .collect();
        assert_eq!(
            told,
            [
                "crates/bazhen-daemon-bin/src/main.rs",
                "crates/bazhen-holder/src/main.rs",
                "crates/bazhen-hook/src/main.rs",
                "crates/bazhen-peer/src/bin/peer.rs",
                "crates/bazhen/src/main.rs",
            ]
            .map(|file| ("panic-hooks.product-exempt", Some(file)))
        );
    }

    #[test]
    fn reads_every_binary_root_but_no_other_file_and_names_an_exemption_that_is_none() {
        let unset = "fn main() {\n    run();\n}\n";
        let tree: MemTree = [
            ("crates/a/src/main.rs", unset),
            ("crates/a/src/bin/b.rs", unset),
            ("crates/a/src/bin/c/main.rs", unset),
            ("crates/a/src/bin/c/other.rs", unset),
            ("crates/a/src/lib.rs", unset),
            ("crates/a/fuzz/fuzz_targets/t.rs", unset),
            ("crates/d/src/main.rs", unset),
        ]
        .into_iter()
        .collect();
        let exempt: Reasons = [
            "crates/d/src/main.rs",
            "crates/a/src/lib.rs",
            "crates/e/src/main.rs",
        ]
        .map(|k| (k.to_owned(), "why".to_owned()))
        .into();
        let found = failures(&tree, &Sources::read(&tree), &exempt);
        assert_eq!(
            found
                .iter()
                .map(|f| format!("{} {} {}", f.rule, f.file, f.line.unwrap_or(0)))
                .collect::<Vec<_>>(),
            [
                "panic-hooks.unset crates/a/src/bin/b.rs 1",
                "panic-hooks.unset crates/a/src/bin/c/main.rs 1",
                "panic-hooks.unset crates/a/src/main.rs 1",
                "panic-hooks.listed-missing standards/crates.toml 0",
                "panic-hooks.listed-missing standards/crates.toml 0",
            ]
        );
    }
}
