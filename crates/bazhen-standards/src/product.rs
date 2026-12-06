//! The workspace's product Rust as the decoder rule reads it: each file under a crate's `src/`
//! that tests don't alone compile, less what only tests compile in it.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::TokenStream;

use crate::finding::Finding;
use crate::rust_source::{Sources, line};
use crate::test_code::product;

/// Each product file's tokens, and the items syn parses from them.
pub struct Product {
    pub tokens: BTreeMap<String, TokenStream>,
    pub files: BTreeMap<String, syn::File>,
    /// Each product file's text, which its tokens' byte ranges index.
    pub code: BTreeMap<String, String>,
    /// Each crate a product file is in, as its directory (`crates/<name>`).
    pub crates: Vec<String>,
    pub failures: Vec<Finding>,
}

// syn's own Debug comes only with a feature nothing else needs.
impl std::fmt::Debug for Product {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Product")
            .field("files", &self.files.keys().collect::<Vec<_>>())
            .field("failures", &self.failures)
            .finish_non_exhaustive()
    }
}

impl Product {
    pub fn read(sources: &Sources, test_only: &BTreeSet<String>) -> Self {
        let mut out = Self {
            tokens: BTreeMap::new(),
            files: BTreeMap::new(),
            code: BTreeMap::new(),
            crates: Vec::new(),
            failures: Vec::new(),
        };
        for (path, source) in &sources.parsed {
            let Some(dir) = crate_of(path) else {
                continue;
            };
            if test_only.contains(path) {
                continue;
            }
            let tokens = product(source.lexed.tokens.clone());
            match syn::parse2::<syn::File>(tokens.clone()) {
                Ok(file) => {
                    out.files.insert(path.clone(), file);
                    out.tokens.insert(path.clone(), tokens);
                    out.code
                        .insert(path.clone(), source.lexed.source().to_owned());
                    if !out.crates.iter().any(|c| c == dir) {
                        out.crates.push(dir.to_owned());
                    }
                }
                Err(error) => out.failures.push(
                    Finding::new(
                        "decoders.unparsed",
                        path,
                        format!(
                            "less what only tests compile, doesn't parse ({error}), so the \
                             decoder rule can't read it: keep `#[cfg(test)]` on whole items and \
                             fields."
                        ),
                    )
                    .at_line(line(error.span())),
                ),
            }
        }
        out.crates.sort();
        out
    }
}

/// The crate directory of a file under its `src/`: `crates/<name>`.
fn crate_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("crates/")?;
    let (name, inner) = rest.split_once('/')?;
    let file = inner.strip_prefix("src/")?;
    if file.is_empty() {
        return None;
    }
    path.get(.."crates/".len() + name.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::Source;

    #[test]
    fn reads_each_src_file_less_its_tests_and_no_test_only_file() {
        let mut sources = Sources::default();
        for (path, text) in [
            (
                "crates/a/src/lib.rs",
                "pub fn f() {}\n#[cfg(test)]\nmod tests { fn t() {} }\n",
            ),
            ("crates/a/src/only.rs", "fn g() {}\n"),
            ("crates/a/tests/it.rs", "fn h() {}\n"),
            ("crates/b/src/bin/x.rs", "fn main() {}\n"),
            ("crates/c/fuzz/src/lib.rs", ""),
        ] {
            let source = Source::parse(text).unwrap_or_else(|e| panic!("{e:?}"));
            sources.parsed.insert(path.to_owned(), source);
        }
        let only = BTreeSet::from(["crates/a/src/only.rs".to_owned()]);
        let product = Product::read(&sources, &only);
        assert_eq!(
            product.files.keys().collect::<Vec<_>>(),
            ["crates/a/src/lib.rs", "crates/b/src/bin/x.rs"]
        );
        assert_eq!(product.crates, ["crates/a", "crates/b"]);
        let items = product
            .files
            .get("crates/a/src/lib.rs")
            .map(|f| f.items.len());
        assert_eq!(items, Some(1), "the test module is left out");
        assert_eq!(product.failures, Vec::<Finding>::new());
    }
}
