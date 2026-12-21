//! The text `include_str!` and `include_bytes!` bring into a file's product code, for the kill
//! scan (`shell`) to read as a string written where the macro is. Its path is read as rustc
//! reads it, from a string relative to the file or from `concat!` of strings, opening with
//! `env!("CARGO_MANIFEST_DIR")` or not, that being the folder of the nearest `Cargo.toml` above
//! the file; one the scan can't be sure of, or a file the tree doesn't hold, is text it can't
//! read. An include in a test brings in data for the test's own assertions, and
//! the test routing covers what tests run, so tests aren't read.

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::joined::arguments;
use crate::rust_code::{Code, doc_comment};
use crate::rust_source::{group, is, is_punct, string};
use crate::shell::Literal;
use crate::tree::Tree;

/// The macros that bring a file's text into the code.
const INCLUDES: &[&str] = &["include_str", "include_bytes"];

/// What an include brings in.
#[derive(Debug)]
pub enum Included {
    /// The text of the file at `path`, as a string at the macro.
    Text { path: String, text: Literal },
    /// Text the scan can't read, at `at`, and why.
    Unread { at: usize, why: String },
}

/// Each include in `stream`, the product code of `file`, with what it brings in from `tree`.
pub fn included(file: &str, stream: TokenStream, code: &Code, tree: &dyn Tree) -> Vec<Included> {
    let mut out = Vec::new();
    walk(file, stream, code, tree, &mut out);
    out
}

fn walk(file: &str, stream: TokenStream, code: &Code, tree: &dyn Tree, out: &mut Vec<Included>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some((_, next)) = doc_comment(&tokens, i) {
            i = next;
            continue;
        }
        match token {
            TokenTree::Group(g) => walk(file, g.stream(), code, tree, out),
            TokenTree::Ident(name)
                if INCLUDES.iter().any(|m| is(name, m)) && is_punct(tokens.get(i + 1), '!') =>
            {
                let at = code.range(name.span()).map_or(0, |r| r.start);
                let args = [Delimiter::Parenthesis, Delimiter::Brace, Delimiter::Bracket]
                    .into_iter()
                    .find_map(|d| group(tokens.get(i + 2), d));
                let path = args.map_or_else(
                    || Err("it is handed no arguments".to_owned()),
                    |g| path_of(file, g.stream(), tree),
                );
                out.push(
                    match path.and_then(|path| read(tree, &path).map(|t| (path, t))) {
                        Ok((path, value)) => Included::Text {
                            path,
                            text: Literal { at, value },
                        },
                        Err(why) => Included::Unread { at, why },
                    },
                );
            }
            _ => {}
        }
        i += 1;
    }
}

/// The text at `path`, a byte file's read as UTF-8.
fn read(tree: &dyn Tree, path: &str) -> Result<String, String> {
    tree.read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|_| format!("the tree holds no {path}"))
}

/// The path, from the repository's root, that an include in `file` handed `args` reads: a string
/// relative to `file`, or `concat!` of strings, which may open with `env!("CARGO_MANIFEST_DIR")`,
/// the folder of the nearest `Cargo.toml` above `file` in `tree`. Any other path, an absolute one
/// included, is one the scan can't be sure of.
fn path_of(file: &str, args: TokenStream, tree: &dyn Tree) -> Result<String, String> {
    let args: Vec<TokenTree> = args.into_iter().collect();
    let parts = match args.as_slice() {
        [TokenTree::Ident(concat), bang, TokenTree::Group(parts)]
            if is(concat, "concat") && is_punct(Some(bang), '!') =>
        {
            arguments(parts.stream())
        }
        _ => vec![args],
    };
    let mut base = None;
    let mut written = String::new();
    for (n, part) in parts.iter().enumerate() {
        if let [one] = part.as_slice()
            && let Some(value) = string(Some(one))
        {
            written.push_str(&value);
        } else if n == 0 && manifest_dir(part) {
            base = Some(manifest_folder(file, tree)?);
        } else {
            return Err("its path is built from more than strings".to_owned());
        }
    }
    let mut folder: Vec<&str> = match &base {
        Some(base) => {
            written = written
                .strip_prefix('/')
                .ok_or("its path doesn't go on from CARGO_MANIFEST_DIR with a `/`")?
                .to_owned();
            base.split('/').collect()
        }
        None if written.starts_with('/') => return Err("its path is absolute".to_owned()),
        None => {
            let mut parts: Vec<&str> = file.split('/').collect();
            parts.pop();
            parts
        }
    };
    for part in written.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                folder.pop().ok_or("its path leaves the repository")?;
            }
            name => folder.push(name),
        }
    }
    Ok(folder.join("/"))
}

/// Whether `part` is `env!("CARGO_MANIFEST_DIR")`.
fn manifest_dir(part: &[TokenTree]) -> bool {
    match part {
        [TokenTree::Ident(env), bang, TokenTree::Group(name)] => {
            let named: Vec<TokenTree> = name.stream().into_iter().collect();
            is(env, "env")
                && is_punct(Some(bang), '!')
                && matches!(named.as_slice(), [one] if string(Some(one)).as_deref() == Some("CARGO_MANIFEST_DIR"))
        }
        _ => false,
    }
}

/// The folder of the nearest `Cargo.toml` above `file` in `tree`, its package's.
fn manifest_folder(file: &str, tree: &dyn Tree) -> Result<String, String> {
    let mut folder: Vec<&str> = file.split('/').collect();
    while folder.pop().is_some() {
        let dir = folder.join("/");
        let manifest = if dir.is_empty() {
            "Cargo.toml".to_owned()
        } else {
            format!("{dir}/Cargo.toml")
        };
        if tree.paths().contains(&manifest) {
            return Ok(dir);
        }
    }
    Err("no Cargo.toml above it says what CARGO_MANIFEST_DIR is".to_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::tree::RepoTree;
    use crate::tree::tests::{Scratch, git};

    #[test]
    fn finds_the_manifest_of_a_crate_not_yet_added() {
        let scratch = Scratch::new();
        let dir = &scratch.0;
        git(dir, &["init", "--quiet"]);
        fs::create_dir_all(dir.join("new/src")).unwrap();
        fs::write(dir.join("new/Cargo.toml"), "").unwrap();

        let tree = RepoTree::list(dir).unwrap();

        assert_eq!(
            manifest_folder("new/src/lib.rs", &tree),
            Ok("new".to_owned())
        );
    }
}
