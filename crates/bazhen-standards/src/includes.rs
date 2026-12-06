//! The text `include_str!` and `include_bytes!` bring into a file's product code, for the kill
//! scan (`shell`) to read as a string written where the macro is. Its path is read as rustc
//! reads it, from a string relative to the file or from `concat!` of strings and
//! `env!("CARGO_MANIFEST_DIR")`; one the scan can't read, or a file the tree doesn't hold, is
//! text it can't read. An include in a test brings in data for the test's own assertions, and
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
                    |g| path_of(file, g.stream()),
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

/// The path, from the repository's root, that an include in `file` handed `args` reads.
fn path_of(file: &str, args: TokenStream) -> Result<String, String> {
    let args: Vec<TokenTree> = args.into_iter().collect();
    let crate_dir = file
        .strip_prefix("crates/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(name, _)| format!("crates/{name}"));
    let written = match args.as_slice() {
        [one] => string(Some(one)).ok_or_else(|| "its path isn't a string".to_owned())?,
        [TokenTree::Ident(concat), bang, TokenTree::Group(parts)]
            if is(concat, "concat") && is_punct(Some(bang), '!') =>
        {
            let mut joined = String::new();
            for part in arguments(parts.stream()) {
                if let [one] = part.as_slice()
                    && let Some(value) = string(Some(one))
                {
                    joined.push_str(&value);
                    continue;
                }
                match part.as_slice() {
                    [TokenTree::Ident(env), bang, TokenTree::Group(name)]
                        if is(env, "env")
                            && is_punct(Some(bang), '!')
                            && string(name.stream().into_iter().next().as_ref()).as_deref()
                                == Some("CARGO_MANIFEST_DIR") =>
                    {
                        let dir = crate_dir
                            .as_deref()
                            .ok_or("its crate isn't under crates/")?;
                        joined.push('/');
                        joined.push_str(dir);
                    }
                    _ => return Err("its path is built from more than strings".to_owned()),
                }
            }
            joined
        }
        _ => return Err("its path isn't a string".to_owned()),
    };
    let mut parts: Vec<&str> = if written.starts_with('/') {
        Vec::new()
    } else {
        file.split('/').collect()
    };
    if !written.starts_with('/') {
        parts.pop();
    }
    for part in written.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or("its path leaves the repository")?;
            }
            name => parts.push(name),
        }
    }
    Ok(parts.join("/"))
}
