//! Flags that can switch the Rust lints off: `RUSTFLAGS` in any of its spellings, a rustc
//! wrapper, a cargo alias set through the environment, `--cap-lints`. The gates run in an
//! environment that removes them, so any file that names one is refused, but those
//! `RUST_FLAG_EXEMPT` lists with why. Prose (`.md`) may name them.

use std::ffi::OsStr;
use std::path::Path;

use regex_automata::meta::Regex;
use regex_automata::util::syntax;

use crate::finding::Finding;
use crate::lists::Reasons;
use crate::tree::Tree;

const LINT_FLAG: &str =
    r"(?:\b|_)rust(?:doc)?flags\b|rustc[-_](?:workspace[-_])?wrapper|\bcargo_alias_|cap-lints";

/// Why a file names a lint-loosening flag it isn't exempt to, or an exemption names no file.
pub fn failures(tree: &dyn Tree, exempt: &Reasons) -> Vec<Finding> {
    let flag = match Regex::builder()
        .syntax(
            syntax::Config::new()
                .case_insensitive(true)
                .unicode(false)
                .utf8(false),
        )
        .build(LINT_FLAG)
    {
        Ok(flag) => flag,
        Err(error) => {
            return vec![Finding::new(
                "flags.lint-flag",
                "crates/bazhen-standards/src/flags.rs",
                format!("LINT_FLAG isn't a pattern: {error}"),
            )];
        }
    };
    let mut out = Vec::new();
    for path in tree.paths() {
        if Path::new(path).extension() == Some(OsStr::new("md")) || exempt.contains_key(path) {
            continue;
        }
        let bytes = match tree.read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                out.push(Finding::new(
                    "flags.unreadable",
                    path,
                    format!("can't be read, so no flag in it can be seen: {error}"),
                ));
                continue;
            }
        };
        if let Some(found) = flag.find(&bytes) {
            let named = String::from_utf8_lossy(bytes.get(found.range()).unwrap_or_default());
            let line = bytes
                .get(..found.start())
                .unwrap_or_default()
                .split(|b| *b == b'\n')
                .count();
            out.push(
                Finding::new(
                    "flags.lint-flag",
                    path,
                    format!(
                        "names `{named}`, which can switch the Rust lints off. The gates run \
                         through `cargo xtask gate`, which removes it; a file that must set it \
                         goes in RUST_FLAG_EXEMPT in standards/crates.toml, with why."
                    ),
                )
                .at_line(line),
            );
        }
    }
    for file in exempt.keys().filter(|file| !tree.paths().contains(*file)) {
        out.push(Finding::new(
            "flags.exempt-missing",
            "standards/crates.toml",
            format!("RUST_FLAG_EXEMPT lists missing {file}."),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn exempt(files: &[&str]) -> Reasons {
        files
            .iter()
            .map(|f| ((*f).to_owned(), "why".to_owned()))
            .collect()
    }

    fn named(files: &[(&str, &str)]) -> Vec<(String, Option<usize>)> {
        let tree: MemTree = files.iter().copied().collect();
        failures(&tree, &Reasons::new())
            .into_iter()
            .map(|f| (f.file, f.line))
            .collect()
    }

    #[test]
    fn refuses_a_lint_loosening_flag_however_it_is_spelled() {
        let files = [
            (
                ".github/workflows/ci.yml",
                "env:\n  RUSTFLAGS: -A warnings\n",
            ),
            (
                "tests/real/Dockerfile",
                "FROM x\nENV CARGO_ENCODED_RUSTFLAGS=--cap-lints=allow\n",
            ),
            (
                "scripts/build.ts",
                "env: { CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS: \"\" }",
            ),
            (
                "crates/a/run.sh",
                "cargo --config 'build.rustc-wrapper=\"x\"' build\n",
            ),
            ("Cargo.toml.bak", "[alias]\n# CARGO_ALIAS_CLIPPY\n"),
            ("scripts/a.sh", "cargo clippy -- --cap-lints allow\n"),
            ("scripts/b.sh", "RUSTDOCFLAGS=-Awarnings cargo doc\n"),
            (
                "crates/a/x.toml",
                "[build]\n\nrustflags = [\"-A\", \"warnings\"]\n",
            ),
            ("scripts/c.sh", "RUSTC_WORKSPACE_WRAPPER=x cargo check\n"),
            (
                "crates/a/src/lib.rs",
                "const F: &str = \"rust\\x00flags\";\nfn f() { env(\"RustFlags\") }\n",
            ),
        ];
        let mut want: Vec<_> = [
            ("Cargo.toml.bak", 2),
            ("crates/a/run.sh", 1),
            ("crates/a/src/lib.rs", 2),
            ("crates/a/x.toml", 3),
            ("scripts/a.sh", 1),
            ("scripts/b.sh", 1),
            ("scripts/build.ts", 1),
            ("scripts/c.sh", 1),
            ("tests/real/Dockerfile", 2),
            (".github/workflows/ci.yml", 2),
        ]
        .map(|(file, line)| (file.to_owned(), Some(line)))
        .to_vec();
        want.sort();
        assert_eq!(named(&files), want);
    }

    #[test]
    fn passes_prose_words_that_only_contain_a_flag_and_bytes_that_arent_text() {
        assert_eq!(
            named(&[
                (
                    "docs/standards/rust.md",
                    "`RUSTFLAGS` and `--cap-lints` are removed by the gate.\n"
                ),
                (
                    "crates/a/src/lib.rs",
                    "let trustflags = rustflagsx + my_rustflags_set;\n"
                ),
                (
                    "apps/web/font.woff2",
                    b"\xff\xfe rust flags \x00"
                        .escape_ascii()
                        .to_string()
                        .as_str()
                ),
                (
                    "crates/a/src/wrap.rs",
                    "fn rustc_wrapped() {}\nlet caplints = 1;\n"
                ),
            ]),
            vec![]
        );
    }

    #[test]
    fn passes_a_file_listed_exempt_and_names_a_listed_file_that_is_gone() {
        let tree: MemTree = [("scripts/xtask.sh", "RUSTFLAGS=\n")].into_iter().collect();
        assert_eq!(
            failures(
                &tree,
                &exempt(&["scripts/xtask.sh", "scripts/rust-gate.ts"])
            )
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
            ["standards/crates.toml: RUST_FLAG_EXEMPT lists missing scripts/rust-gate.ts."]
        );
    }

    #[test]
    fn reads_a_file_as_bytes_so_one_that_isnt_utf8_hides_nothing() {
        let mut tree = MemTree::default();
        tree.insert("bin/tool", b"\xff\xfe\nRUSTFLAGS=x\n".to_vec());
        assert_eq!(
            failures(&tree, &Reasons::new())
                .iter()
                .map(|f| (f.file.as_str(), f.line))
                .collect::<Vec<_>>(),
            [("bin/tool", Some(2))]
        );
    }
}
