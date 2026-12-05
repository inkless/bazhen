//! `Port: <path>` trailers: a commit that deletes a TypeScript test file and adds the Rust tests
//! that replace it names the file. The tests of the integration test files it adds, unchanged at
//! HEAD, that pass unmutated are taken as ported, without a mutant or a control. A trailer naming
//! anything but a `*.test.ts` file its own commit deletes, and HEAD doesn't have, refuses the run.

use std::collections::BTreeSet;
use std::path::Path;

/// The paths a commit message's `Port: <path>` lines name, in order.
#[must_use]
pub fn port_paths(message: &str) -> Vec<String> {
    message
        .lines()
        .filter_map(|line| line.strip_prefix("Port: "))
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The name of each `fn` a patch's added lines declare.
#[must_use]
pub fn added_fn_names(patch: &str) -> BTreeSet<String> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    patch
        .lines()
        .filter(|line| !line.starts_with("+++"))
        .filter_map(|line| line.strip_prefix('+'))
        .flat_map(|line| {
            let words: Vec<&str> = line
                .split(|c| !ident(c))
                .filter(|w| !w.is_empty())
                .collect();
            words
                .iter()
                .zip(words.iter().skip(1))
                .filter(|(word, _)| **word == "fn")
                .map(|(_, name)| (*name).to_owned())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Each file a commit changes, with its status letter, from `git diff-tree --name-status`.
#[must_use]
pub fn changed_files(name_status: &str) -> Vec<(char, String)> {
    name_status
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(status, path)| Some((status.chars().next()?, path.to_owned())))
        .collect()
}

/// Why a commit's `Port:` lines `paths` refuse the run, given the files it `changes` and which
/// paths HEAD has, if they do.
pub fn port_refusal(
    commit: &str,
    paths: &[String],
    changes: &[(char, String)],
    at_head: impl Fn(&str) -> bool,
) -> Option<String> {
    let says = |path: &str, why: &str| {
        format!(
            "falsify: commit {commit} says `Port: {path}`, but {why}. A Port: line names a \
             TypeScript test file (*.test.ts) its own commit deletes, one line each."
        )
    };
    paths.iter().find_map(|path| {
        if !path.ends_with(".test.ts") {
            Some(says(path, "it isn't a TypeScript test file"))
        } else if !changes.iter().any(|(s, p)| *s == 'D' && p == path) {
            Some(says(path, &format!("it doesn't delete {path}")))
        } else if at_head(path) {
            Some(says(path, &format!("{path} is back at HEAD")))
        } else {
            None
        }
    })
}

/// Whether `path` names a Rust file: `.rs`, as cargo compiles it, in that case.
fn is_rust(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|e| e == "rs")
}

/// Whether `path` is a crate's own Rust source, which a commit that ports tests may not change.
#[must_use]
pub fn is_product_rust(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next() == Some("crates")
        && parts.next().is_some()
        && parts.next() == Some("src")
        && is_rust(path)
}

/// The crate folder and integration test binary of a file under a crate's `tests/`:
/// `crates/<c>/tests/<bin>.rs`, or any `.rs` file under `crates/<c>/tests/<bin>/`.
#[must_use]
pub fn test_binary_of(path: &str) -> Option<(String, &str)> {
    let rest = path.strip_prefix("crates/")?;
    let (krate, rest) = rest.split_once('/')?;
    let rest = rest.strip_prefix("tests/")?;
    if !is_rust(rest) || krate.is_empty() {
        return None;
    }
    let bin = match rest.split_once('/') {
        Some((dir, _)) => dir,
        None => rest.strip_suffix(".rs")?,
    };
    (!bin.is_empty()).then(|| (format!("crates/{krate}"), bin))
}

/// The package name a `Cargo.toml` gives in its `[package]` table.
#[must_use]
pub fn package_name(manifest: &str) -> Option<&str> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            let Some(value) = line
                .strip_prefix("name")
                .map(str::trim_start)
                .and_then(|v| v.strip_prefix('='))
            else {
                continue;
            };
            return value.trim().strip_prefix('"')?.strip_suffix('"');
        }
    }
    None
}

/// The test's own name: the last segment of its path.
#[must_use]
pub fn test_name(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_each_port_line_s_path_and_nothing_else() {
        assert_eq!(
            port_paths(
                "test(cli): port the tasks tests\n\nPort: tests/cli/tasks.test.ts\nPort:  \
                 tests/cli/b.test.ts \nPort:\nNot Port: x\n  Port: indented\nCo-Authored-By: x"
            ),
            ["tests/cli/tasks.test.ts", "tests/cli/b.test.ts"]
        );
    }

    #[test]
    fn names_each_fn_an_added_line_declares_and_none_a_removed_or_context_line_does() {
        let patch = "+++ b/fn not_this.rs\n+#[test]\n+fn adds_a_task() {\n+    async fn \
                     inner<T>(x: T) {}\n-fn removed() {}\n fn context() {}\n+let defn x = 1;\n\
                     +pub(crate) fn caps() {}\n";
        assert_eq!(
            added_fn_names(patch),
            ["adds_a_task", "caps", "inner"]
                .into_iter()
                .map(str::to_owned)
                .collect()
        );
    }

    #[test]
    fn reads_each_changed_file_with_its_status_letter() {
        assert_eq!(
            changed_files("D\ttests/cli/a.test.ts\nA\tcrates/x/tests/a.rs\nM\tMakefile\nnoise\n"),
            [
                ('D', "tests/cli/a.test.ts".to_owned()),
                ('A', "crates/x/tests/a.rs".to_owned()),
                ('M', "Makefile".to_owned())
            ]
        );
    }

    #[test]
    fn refuses_a_port_line_naming_anything_but_a_test_file_the_commit_deletes_and_head_lacks() {
        let changes = changed_files("D\ttests/a.test.ts\nD\ttests/b.test.ts\nD\tsrc/c.ts\n");
        let refusal = |path: &str, head: &str| {
            port_refusal("abc", &[path.to_owned()], &changes, |p| p == head)
        };
        let why = |r: Option<String>| {
            r.and_then(|r| {
                r.strip_prefix("falsify: commit abc says `Port: ")
                    .and_then(|r| r.split_once("`, but "))
                    .and_then(|(_, why)| why.split_once(". A Port: line"))
                    .map(|(why, _)| why.to_owned())
            })
        };
        assert_eq!(
            [
                why(refusal("tests/a.test.ts", "")),
                why(refusal("src/c.ts", "")),
                why(refusal("tests/d.test.ts", "")),
                why(refusal("tests/b.test.ts", "tests/b.test.ts")),
            ],
            [
                None,
                Some("it isn't a TypeScript test file".to_owned()),
                Some("it doesn't delete tests/d.test.ts".to_owned()),
                Some("tests/b.test.ts is back at HEAD".to_owned()),
            ]
        );
    }

    #[test]
    fn takes_only_a_crate_s_src_rust_for_product_code() {
        assert_eq!(
            [
                "crates/x/src/lib.rs",
                "crates/x/src/a/b.rs",
                "crates/x/tests/a.rs",
                "crates/x/src/README.md",
                "src/lib.rs",
                "crates/x/fuzz/src/a.rs",
            ]
            .map(is_product_rust),
            [true, true, false, false, false, false]
        );
    }

    #[test]
    fn finds_the_crate_and_test_binary_of_a_file_under_its_tests() {
        assert_eq!(
            [
                "crates/x/tests/port.rs",
                "crates/x/tests/rail/main.rs",
                "crates/x/tests/rail/a/b.rs",
                "crates/x/tests/data.json",
                "crates/x/src/port.rs",
                "crates/x/tests/.rs",
            ]
            .map(test_binary_of),
            [
                Some(("crates/x".to_owned(), "port")),
                Some(("crates/x".to_owned(), "rail")),
                Some(("crates/x".to_owned(), "rail")),
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn reads_the_package_name_of_the_package_table_alone() {
        assert_eq!(
            [
                "[workspace]\nname = \"w\"\n[package]\nversion = \"1\"\nname = \"bazhen-x\"\n",
                "[package]\nname=\"y\"\n",
                "[dependencies]\nname = \"z\"\n",
            ]
            .map(package_name),
            [Some("bazhen-x"), Some("y"), None]
        );
    }

    #[test]
    fn takes_the_last_segment_of_a_test_s_path_for_its_name() {
        assert_eq!(test_name("tasks::adds_a_task"), "adds_a_task");
        assert_eq!(test_name("adds_a_task"), "adds_a_task");
    }
}
