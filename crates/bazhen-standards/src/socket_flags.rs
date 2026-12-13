//! Every call of `socket_with` asks for `SocketFlags::CLOEXEC` in the call itself, so no socket it
//! opens is inherited by a child (docs/standards/rust.md § Lints). std's sockets set the flag
//! themselves, but std opens no netlink socket, so clippy.toml lets rustix's `socket_with` be
//! called, and this rule holds each call to the flag in clippy's place.
//!
//! The flags argument is named `SocketFlags` constants joined by `|`, one of them `CLOEXEC`: no
//! variable, call or operator can stand in for it or take the flag back out. The name is matched,
//! not the path, so a `socket_with` of any crate is held to it, and the name can't hide: a `use`
//! that renames it and a mention that doesn't call it, as a function passed by value, are each
//! refused.

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::ext::IdentExt as _;

use crate::finding::Finding;
use crate::rust_source::{Lexed, Sources, group, is_punct, line};

const NAME: &str = "socket_with";
/// Where the flags are among `socket_with`'s arguments: domain, type, flags, protocol.
const FLAGS_AT: usize = 2;

pub fn failures(sources: &Sources) -> Vec<Finding> {
    sources
        .parsed
        .iter()
        .flat_map(|(path, source)| file_failures(path, &source.lexed))
        .collect()
}

/// Each `socket_with` in `lexed` that isn't called with `SocketFlags::CLOEXEC` as written, or is
/// renamed or taken by value.
pub fn file_failures(file: &str, lexed: &Lexed) -> Vec<Finding> {
    let mut out = Vec::new();
    walk(file, lexed.tokens.clone(), false, &mut out);
    out
}

/// The tokens of `stream`, a macro's body's included; `in_use` while they are in a `use` item.
fn walk(file: &str, stream: TokenStream, in_use: bool, out: &mut Vec<Finding>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut using = in_use;
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(word) if *word == "use" => using = true,
            TokenTree::Punct(p) if p.as_char() == ';' => using = in_use,
            TokenTree::Group(g) => walk(file, g.stream(), using, out),
            TokenTree::Ident(word) if word.unraw() == NAME => {
                let why = if using {
                    renamed(tokens.get(i + 1))
                } else {
                    unflagged(group(tokens.get(i + 1), Delimiter::Parenthesis))
                };
                if let Some(why) = why {
                    out.push(
                        Finding::new(
                            "rust.socket-cloexec",
                            file,
                            format!(
                                "`{NAME}` {why}. Call it with `SocketFlags::CLOEXEC` among \
                                 `SocketFlags` constants joined by `|` as its flags, so no child \
                                 inherits the socket (docs/standards/rust.md § Lints)."
                            ),
                        )
                        .at_line(line(word.span())),
                    );
                }
            }
            _ => {}
        }
    }
}

/// Why a `socket_with` a `use` names, followed by `next`, is refused: a rename would call it by a
/// name this rule doesn't read.
fn renamed(next: Option<&TokenTree>) -> Option<&'static str> {
    matches!(next, Some(TokenTree::Ident(word)) if *word == "as")
        .then_some("is renamed by a `use`, and called by a name this rule doesn't read")
}

/// Why a `socket_with` followed by `arguments` is refused: it isn't called, or its flags aren't
/// `CLOEXEC` as written.
fn unflagged(arguments: Option<&proc_macro2::Group>) -> Option<&'static str> {
    let Some(arguments) = arguments else {
        return Some("is named without being called, as a function passed by value would be");
    };
    let flags = split_arguments(arguments.stream())
        .into_iter()
        .nth(FLAGS_AT);
    if flags.as_deref().is_some_and(asks_cloexec) {
        None
    } else {
        Some("is called with flags that don't ask for `SocketFlags::CLOEXEC` as written")
    }
}

/// A call's arguments, each its tokens, split at the commas outside any group.
fn split_arguments(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut out = vec![Vec::new()];
    for token in stream {
        if is_punct(Some(&token), ',') {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(token);
        }
    }
    out
}

/// Whether `flags` is `SocketFlags` constants joined by single `|`, `CLOEXEC` among them.
fn asks_cloexec(flags: &[TokenTree]) -> bool {
    let mut cloexec = false;
    for operand in flags.split(|t| is_punct(Some(t), '|')) {
        match constant(operand) {
            Some(name) => cloexec |= name == "CLOEXEC",
            None => return false,
        }
    }
    cloexec
}

/// The constant `operand` names, when it is a path ending `SocketFlags::NAME`.
fn constant(operand: &[TokenTree]) -> Option<String> {
    let mut segments = Vec::new();
    let mut rest = operand;
    if is_path_sep(rest) {
        rest = rest.get(2..)?;
    }
    loop {
        let (TokenTree::Ident(segment), after) = rest.split_first()? else {
            return None;
        };
        segments.push(segment.unraw().to_string());
        if after.is_empty() {
            break;
        }
        if !is_path_sep(after) {
            return None;
        }
        rest = after.get(2..)?;
    }
    match segments.as_slice() {
        [.., owner, name] if owner == "SocketFlags" => Some(name.clone()),
        _ => None,
    }
}

/// Whether `tokens` start with `::`, its two colons joined.
fn is_path_sep(tokens: &[TokenTree]) -> bool {
    matches!(
        tokens,
        [TokenTree::Punct(a), TokenTree::Punct(b), ..]
            if a.as_char() == ':' && a.spacing() == Spacing::Joint && b.as_char() == ':'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust_source::tests::lexed;

    fn refused(text: &str) -> Vec<usize> {
        file_failures("crates/a/src/net.rs", &lexed(text))
            .iter()
            .map(|f| f.line.unwrap_or(0))
            .collect()
    }

    #[test]
    fn passes_a_call_that_asks_for_cloexec_as_written() {
        let text = "\
use rustix::net::{socket_with, AddressFamily, SocketFlags};
pub use rustix::net::socket_with;
// socket_with(a, b, flags, None) in a comment
const S: &str = \"socket_with(a, b, flags, None)\";
fn f() {
    let s = socket_with(AddressFamily::NETLINK, SocketType::DGRAM, SocketFlags::CLOEXEC, None);
    let t = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        rustix::net::SocketFlags::NONBLOCK | ::rustix::net::SocketFlags::CLOEXEC,
        None,
    );
    assert!(r#socket_with(a, b, SocketFlags::CLOEXEC, Some(p)).is_ok());
}
";
        assert_eq!(refused(text), Vec::<usize>::new());
    }

    /// The control: each spelling that would open a socket a child could inherit is refused.
    #[test]
    fn refuses_a_call_without_cloexec_however_it_hides() {
        let text = "\
fn f(flags: SocketFlags) {
    socket_with(a, b, SocketFlags::NONBLOCK, None);
    socket_with(a, b, SocketFlags::empty(), None);
    socket_with(a, b, flags, None);
    socket_with(a, b, flags | SocketFlags::CLOEXEC, None);
    socket_with(a, b, SocketFlags::CLOEXEC & flags, None);
    socket_with(a, b, !SocketFlags::CLOEXEC, None);
    socket_with(a, b, SocketFlags::CLOEXEC.difference(SocketFlags::CLOEXEC), None);
    socket_with(a, b, Other::CLOEXEC, None);
    socket_with(a, b, SocketFlags::CLOEXEC || SocketFlags::NONBLOCK, None);
    socket_with(a, b);
    let open = socket_with;
    m!(socket_with(a, b, SocketFlags::NONBLOCK, None));
}
use rustix::net::{socket_with as open, SocketFlags};
";
        assert_eq!(refused(text), [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15]);
    }

    #[test]
    fn reads_flags_only_in_the_third_argument() {
        let text = "\
fn f() {
    socket_with(SocketFlags::CLOEXEC, b, SocketFlags::NONBLOCK, None);
    socket_with(a, b, SocketFlags::CLOEXEC, (x, SocketFlags::NONBLOCK));
}
";
        assert_eq!(refused(text), [2]);
    }
}
