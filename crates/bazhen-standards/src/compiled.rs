//! No crate's product code reaches `bazhen_harness::compiled`. `compiled` holds every adapter the
//! build has, served or not, so its tests and fuzz targets can drive one; the daemon serves what
//! `production` gives it, so no user reaches an adapter before it is served. Every crate's `src` is
//! read but `bazhen-harness`'s own, since what the daemon is built of are crates too; their tests
//! may call it. Reached by its path, a `use` that names it, or a bare `compiled(…)` in a file that
//! glob-imports the crate. An accepted gap: the crate imported by another name
//! (`use bazhen_harness as h;`, then `h::compiled`).

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::finding::Finding;
use crate::rust_source::{Sources, flat, group, is, is_punct, line};
use crate::test_code::product;

/// The crate that defines `compiled`, whose own code builds and calls it.
const ADAPTERS: &str = "bazhen-harness";

pub fn failures(sources: &Sources, test_only: &BTreeSet<String>) -> Vec<Finding> {
    let mut out = Vec::new();
    for (file, source) in &sources.parsed {
        if !ships(file) || test_only.contains(file) {
            continue;
        }
        let code = product(source.lexed.tokens.clone());
        let mut reach = Reach::default();
        reach.paths(code.clone());
        if reach.globbed {
            reach.calls(code);
        }
        reach.lines.sort_unstable();
        reach.lines.dedup();
        out.extend(reach.lines.into_iter().map(|at| {
            Finding::new(
                "compiled.called-outside-tests",
                file,
                "the daemon serves the harnesses bazhen_harness::production gives it; compiled \
                 holds adapters it doesn't serve yet, so only its tests may call it.",
            )
            .at_line(at)
        }));
    }
    out
}

/// Whether `file` is of a crate's `src`, and not the adapters' own.
fn ships(file: &str) -> bool {
    let mut parts = file.split('/');
    parts.next() == Some("crates")
        && parts.next().is_some_and(|name| name != ADAPTERS)
        && parts.next() == Some("src")
}

#[derive(Default)]
struct Reach {
    lines: Vec<usize>,
    globbed: bool,
}

impl Reach {
    /// Each `bazhen_harness::compiled`, or `bazhen_harness::{…}` naming it, in `stream`, and
    /// whether it glob-imports the crate.
    fn paths(&mut self, stream: TokenStream) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Ident(krate)
                    if is(krate, "bazhen_harness")
                        && is_punct(tokens.get(i + 1), ':')
                        && is_punct(tokens.get(i + 2), ':') =>
                {
                    let next = tokens.get(i + 3);
                    let listed = group(next, Delimiter::Brace).map(|g| flat(g.stream()));
                    let names =
                        |t: &TokenTree| matches!(t, TokenTree::Ident(c) if is(c, "compiled"));
                    if next.is_some_and(names)
                        || listed.as_ref().is_some_and(|l| l.iter().any(names))
                    {
                        self.lines.push(line(krate.span()));
                    }
                    if is_punct(next, '*')
                        || listed.is_some_and(|l| l.iter().any(|t| is_punct(Some(t), '*')))
                    {
                        self.globbed = true;
                    }
                }
                TokenTree::Group(g) => self.paths(g.stream()),
                _ => {}
            }
        }
    }

    /// Each call of a bare `compiled(…)` in `stream`: not a method, a path's last part or a
    /// function's name.
    fn calls(&mut self, stream: TokenStream) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Ident(name)
                    if is(name, "compiled")
                        && group(tokens.get(i + 1), Delimiter::Parenthesis).is_some() =>
                {
                    let before = i.checked_sub(1).and_then(|b| tokens.get(b));
                    let fn_name = matches!(before, Some(TokenTree::Ident(f)) if f == "fn");
                    if !fn_name && !is_punct(before, '.') && !is_punct(before, ':') {
                        self.lines.push(line(name.span()));
                    }
                }
                TokenTree::Group(g) => self.calls(g.stream()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_code::test_only_files;
    use crate::tree::MemTree;

    fn found(files: &[(&str, &str)]) -> Vec<String> {
        let tree: MemTree = files.iter().copied().collect();
        let sources = Sources::read(&tree);
        failures(&sources, &test_only_files(&sources))
            .iter()
            .map(|f| format!("{}:{}", f.file, f.line.unwrap_or(0)))
            .collect()
    }

    #[test]
    fn refuses_the_daemons_product_code_reaching_compiled_by_a_path_a_use_or_a_glob() {
        assert_eq!(
            found(&[
                (
                    "crates/bazhen-daemon/src/a.rs",
                    "fn a(d: HarnessDeps) {\n  bazhen_harness::compiled(d);\n}\n"
                ),
                (
                    "crates/bazhen-daemon/src/b.rs",
                    "use bazhen_harness::compiled;\n"
                ),
                (
                    "crates/bazhen-daemon/src/c.rs",
                    "use bazhen_harness::{\n  production,\n  compiled as all,\n};\n"
                ),
                (
                    "crates/bazhen-daemon/src/e.rs",
                    "use bazhen_harness::*;\nfn e(d: HarnessDeps) {\n  compiled (d);\n  return compiled(d);\n}\n"
                ),
                (
                    "crates/bazhen-daemon/src/h.rs",
                    "use bazhen_harness::{production, x::*};\nfn h() { r#compiled(1) }\n"
                ),
            ]),
            [
                "crates/bazhen-daemon/src/a.rs:2",
                "crates/bazhen-daemon/src/b.rs:1",
                "crates/bazhen-daemon/src/c.rs:1",
                "crates/bazhen-daemon/src/e.rs:3",
                "crates/bazhen-daemon/src/e.rs:4",
                "crates/bazhen-daemon/src/h.rs:2",
            ]
        );
    }

    #[test]
    fn refuses_it_in_every_crate_but_the_adapters_own() {
        let reaches = "use bazhen_harness::compiled;\n";
        assert_eq!(
            found(&[
                ("crates/bazhen-config/src/launchers.rs", reaches),
                ("crates/bazhen-harness/src/x.rs", reaches),
                ("crates/bazhen-harness/fuzz/fuzz_targets/x.rs", reaches),
                ("crates/bazhen-harness-more/src/x.rs", reaches),
                ("crates/bazhen-work/src/main.rs", reaches),
                ("crates/bazhen-work/benches/x.rs", reaches),
            ]),
            [
                "crates/bazhen-config/src/launchers.rs:1",
                "crates/bazhen-harness-more/src/x.rs:1",
                "crates/bazhen-work/src/main.rs:1",
            ]
        );
    }

    #[test]
    fn lets_tests_and_other_names_called_compiled_be() {
        assert_eq!(
            found(&[
                (
                    "crates/bazhen-daemon/src/lib.rs",
                    "#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod t {\n  use bazhen_harness::compiled;\n}\n"
                ),
                (
                    "crates/bazhen-daemon/src/tests.rs",
                    "use bazhen_harness::compiled;\n"
                ),
                (
                    "crates/bazhen-daemon/tests/api.rs",
                    "use bazhen_harness::compiled;\n"
                ),
                (
                    "crates/bazhen-daemon/src/d.rs",
                    "// bazhen_harness::compiled\nconst S: &str = \"bazhen_harness::compiled\";\nuse bazhen_harness::production;\nfn compiled() {}\nuse regex::compiled;\n"
                ),
                (
                    "crates/bazhen-daemon/src/f.rs",
                    "use bazhen_harness::*;\nfn compiled() {}\nfn f(r: R) {\n  r.compiled();\n  regex::compiled(1);\n}\n"
                ),
                (
                    "crates/bazhen-daemon/src/g.rs",
                    "use other::*;\nfn g() {\n  compiled();\n}\n"
                ),
            ]),
            Vec::<String>::new()
        );
    }
}
