//! The strings a file's code builds out of strings, for the kill scan (`shell`) to read as it
//! reads one string, each where its first string is: `concat!` of strings, a `+` chain that
//! starts with one, an array of strings joined, and `format!` with a string argument put in its
//! place, a binding to one string, by name or captured, standing for it. A part that isn't a
//! string stands as `{}`, which reads as no target of the shell's own.
//! Only these forms are read, never an expression in general. And the bindings a `let`, `const`
//! or `static` gives a value, with where that value is in the code text.

use std::collections::HashMap;
use std::ops::Range;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::rust_code::{Code, doc_comment};
use crate::rust_source::{group, is, is_punct};
use crate::shell::Literal;

/// What stands for a part that isn't a string.
const UNREAD: &str = "{}";

/// The methods that turn a string into a `String` with the same text.
const OWNED: &[&str] = &["to_owned", "to_string", "into"];

/// The macros whose first argument is a format string.
const FORMATS: &[&str] = &["format", "format_args"];

/// The string `token` is, but a doc comment's: where its `"` is in the code text, and its value,
/// a byte or C string's read as UTF-8.
pub fn string_at(token: &TokenTree, code: &Code) -> Option<Literal> {
    let TokenTree::Literal(literal) = token else {
        return None;
    };
    let value = match syn::Lit::new(literal.clone()) {
        syn::Lit::Str(s) => s.value(),
        syn::Lit::ByteStr(b) => String::from_utf8_lossy(&b.value()).into_owned(),
        syn::Lit::CStr(c) => c.value().to_string_lossy().into_owned(),
        _ => return None,
    };
    let range = code.range(literal.span())?;
    let quote = code
        .text
        .get(range.clone())
        .and_then(|t| t.find('"'))
        .unwrap_or_default();
    Some(Literal {
        at: range.start + quote,
        value,
    })
}

/// The value of each `let`, `const` or `static` in a file bound to one string alone, by its name:
/// the first, where a name is bound more than once.
type Strings = HashMap<String, String>;

/// Each string `stream` builds out of strings, in order.
pub fn joined(stream: TokenStream, code: &Code, out: &mut Vec<Literal>) {
    let mut strings = Strings::new();
    bound_strings(stream.clone(), code, &mut strings);
    joined_with(stream, code, &strings, out);
}

fn joined_with(stream: TokenStream, code: &Code, strings: &Strings, out: &mut Vec<Literal>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if let Some((_, next)) = doc_comment(&tokens, i) {
            i = next;
            continue;
        }
        if let TokenTree::Group(g) = token {
            joined_with(g.stream(), code, strings, out);
        }
        let chained = || {
            let head = !is_punct(i.checked_sub(1).and_then(|b| tokens.get(b)), '+');
            head.then(|| chain(&tokens, i, code)).flatten()
        };
        out.extend(
            macro_joined(&tokens, i, code, strings)
                .or_else(|| array_joined(&tokens, i, code))
                .or_else(chained),
        );
        i += 1;
    }
}

/// Each binding a `let`, `const` or `static` in `stream` names, with the range of its value.
pub fn bindings(stream: TokenStream, code: &Code, out: &mut Vec<(String, Range<usize>)>) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(g) => bindings(g.stream(), code, out),
            TokenTree::Ident(word)
                if ["let", "const", "static"].iter().any(|w| is(word, w))
                    && !is_punct(i.checked_sub(1).and_then(|b| tokens.get(b)), '\'') =>
            {
                out.extend(binding(&tokens, i, code));
            }
            _ => {}
        }
    }
}

/// Each binding in `stream` to one string alone, as `Strings` holds it.
fn bound_strings(stream: TokenStream, code: &Code, out: &mut Strings) {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(g) => bound_strings(g.stream(), code, out),
            TokenTree::Ident(word) if ["let", "const", "static"].iter().any(|w| is(word, w)) => {
                let Some((name, equals, end)) = binding_at(&tokens, i) else {
                    continue;
                };
                let value = tokens
                    .get(equals + 1..end)
                    .and_then(|v| only_string(v, code));
                if let Some(value) = value {
                    out.entry(name).or_insert(value.value);
                }
            }
            _ => {}
        }
    }
}

/// The binding whose `let`, `const` or `static` is `tokens[i]`: its name, and its value's range,
/// from its `=` to its `;`.
fn binding(tokens: &[TokenTree], i: usize, code: &Code) -> Option<(String, Range<usize>)> {
    let (name, equals, end) = binding_at(tokens, i)?;
    let from = place(tokens.get(equals)?, code)?;
    let to = tokens
        .get(end)
        .and_then(|t| place(t, code))
        .unwrap_or(code.text.len());
    Some((name, from..to))
}

/// The name of the binding whose `let`, `const` or `static` is `tokens[i]`, and the places of its
/// `=` and of its `;`, or the end.
fn binding_at(tokens: &[TokenTree], i: usize) -> Option<(String, usize, usize)> {
    let mut k = i + 1;
    while matches!(tokens.get(k), Some(TokenTree::Ident(w)) if is(w, "mut") || is(w, "ref")) {
        k += 1;
    }
    let Some(TokenTree::Ident(name)) = tokens.get(k) else {
        return None;
    };
    let end = (k..tokens.len())
        .find(|&e| is_punct(tokens.get(e), ';'))
        .unwrap_or(tokens.len());
    let equals = (k..end).find(|&e| is_punct(tokens.get(e), '='))?;
    Some((syn::ext::IdentExt::unraw(name).to_string(), equals, end))
}

/// Where `token` starts in the code text.
fn place(token: &TokenTree, code: &Code) -> Option<usize> {
    let span = match token {
        TokenTree::Group(g) => g.span_open(),
        other => other.span(),
    };
    code.range(span).map(|r| r.start)
}

/// A string at `tokens[k]`, as itself, made a `String` with the same text, or as `String::from`'s
/// argument, and the token past it.
fn piece(tokens: &[TokenTree], k: usize, code: &Code) -> Option<(Literal, usize)> {
    if let Some(literal) = tokens.get(k).and_then(|t| string_at(t, code)) {
        let owned = is_punct(tokens.get(k + 1), '.')
            && matches!(tokens.get(k + 2), Some(TokenTree::Ident(m)) if OWNED.iter().any(|o| is(m, o)))
            && group(tokens.get(k + 3), Delimiter::Parenthesis)
                .is_some_and(|g| g.stream().is_empty());
        return Some((literal, if owned { k + 4 } else { k + 1 }));
    }
    let from = matches!(tokens.get(k), Some(TokenTree::Ident(s)) if is(s, "String"))
        && is_punct(tokens.get(k + 1), ':')
        && is_punct(tokens.get(k + 2), ':')
        && matches!(tokens.get(k + 3), Some(TokenTree::Ident(f)) if is(f, "from"));
    let argument = group(tokens.get(k + 4), Delimiter::Parenthesis).filter(|_| from)?;
    let parts: Vec<TokenTree> = argument.stream().into_iter().collect();
    Some((only_string(&parts, code)?, k + 5))
}

/// The `+` chain that starts with a string at `tokens[i]`.
fn chain(tokens: &[TokenTree], i: usize, code: &Code) -> Option<Literal> {
    let (first, mut k) = piece(tokens, i, code)?;
    let mut value = first.value;
    let mut joined = false;
    while is_punct(tokens.get(k), '+') {
        joined = true;
        k += 1;
        if let Some((next, past)) = piece(tokens, k, code) {
            value.push_str(&next.value);
            k = past;
        } else {
            value.push_str(UNREAD);
            while tokens.get(k).is_some_and(
                |t| !matches!(t, TokenTree::Punct(p) if matches!(p.as_char(), '+' | ',' | ';')),
            ) {
                k += 1;
            }
        }
    }
    joined.then_some(Literal {
        at: first.at,
        value,
    })
}

/// `concat!` of strings, or `format!` with a string argument, at `tokens[i]`: a string, or a
/// binding to one by its name, captured or handed.
fn macro_joined(tokens: &[TokenTree], i: usize, code: &Code, strings: &Strings) -> Option<Literal> {
    let Some(TokenTree::Ident(name)) = tokens.get(i) else {
        return None;
    };
    if !is_punct(tokens.get(i + 1), '!') {
        return None;
    }
    let args = arguments(group(tokens.get(i + 2), Delimiter::Parenthesis)?.stream());
    if is(name, "concat") {
        let strings: Vec<Option<Literal>> = args.iter().map(|a| only_string(a, code)).collect();
        let at = strings.iter().flatten().next()?.at;
        let value = strings
            .iter()
            .map(|s| s.as_ref().map_or(UNREAD, |l| l.value.as_str()))
            .collect();
        return (args.len() > 1).then_some(Literal { at, value });
    }
    if !FORMATS.iter().any(|f| is(name, f)) {
        return None;
    }
    let format = only_string(args.first()?, code)?;
    let value_of = |value: &[TokenTree]| match value {
        [TokenTree::Ident(n)] => strings.get(&n.to_string()).cloned(),
        _ => only_string(value, code).map(|l| l.value),
    };
    let mut positional = Vec::new();
    let mut named = Vec::new();
    for arg in args.iter().skip(1) {
        match arg.as_slice() {
            [TokenTree::Ident(n), TokenTree::Punct(p), value @ ..] if p.as_char() == '=' => {
                named.push((n.to_string(), value_of(value)));
            }
            value => positional.push(value_of(value)),
        }
    }
    let value = formatted(&format.value, |key, next| {
        if key.is_empty() {
            positional.get(next).cloned().flatten()
        } else if let Ok(n) = key.parse::<usize>() {
            positional.get(n).cloned().flatten()
        } else if let Some((_, given)) = named.iter().find(|(n, _)| n == key) {
            given.clone()
        } else {
            strings.get(key).cloned()
        }
    })?;
    Some(Literal {
        at: format.at,
        value,
    })
}

/// `format`, each `{…}` that `argument` gives a string for, by its key and how many `{}` came
/// before, put in its place; `None` when it gives none.
fn formatted(format: &str, argument: impl Fn(&str, usize) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut put = false;
    let mut next = 0;
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if (c == '{' || c == '}') && chars.peek() == Some(&c) {
            chars.next();
            out.push(c);
        } else if c == '{' {
            let spec: String = chars.by_ref().take_while(|&s| s != '}').collect();
            let key = spec.split(':').next().unwrap_or_default().trim();
            let given = argument(key, next);
            next += usize::from(key.is_empty());
            if let Some(value) = given {
                out.push_str(&value);
                put = true;
            } else {
                out.push('{');
                out.push_str(&spec);
                out.push('}');
            }
        } else {
            out.push(c);
        }
    }
    put.then_some(out)
}

/// An array of strings at `tokens[i]` joined by `.concat()` or `.join(…)` with a string.
fn array_joined(tokens: &[TokenTree], i: usize, code: &Code) -> Option<Literal> {
    let array = group(tokens.get(i), Delimiter::Bracket)?;
    if !is_punct(tokens.get(i + 1), '.') {
        return None;
    }
    let Some(TokenTree::Ident(method)) = tokens.get(i + 2) else {
        return None;
    };
    let args: Vec<TokenTree> = group(tokens.get(i + 3), Delimiter::Parenthesis)?
        .stream()
        .into_iter()
        .collect();
    let separator = if is(method, "concat") && args.is_empty() {
        String::new()
    } else if is(method, "join") {
        only_string(&args, code)?.value
    } else {
        return None;
    };
    let items = arguments(array.stream());
    let strings: Vec<Option<Literal>> = items.iter().map(|a| only_string(a, code)).collect();
    let at = strings.iter().flatten().next()?.at;
    let value = strings
        .iter()
        .map(|s| s.as_ref().map_or(UNREAD, |l| l.value.as_str()))
        .collect::<Vec<_>>()
        .join(&separator);
    (items.len() > 1).then_some(Literal { at, value })
}

/// The string `tokens` are, when they are one alone.
fn only_string(tokens: &[TokenTree], code: &Code) -> Option<Literal> {
    match tokens {
        [one] => string_at(one, code),
        _ => None,
    }
}

/// A call's or an array's arguments, split at its commas, a trailing one aside.
pub fn arguments(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut out = vec![Vec::new()];
    for token in stream {
        if is_punct(Some(&token), ',') {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(token);
        }
    }
    out.retain(|a| !a.is_empty());
    out
}
