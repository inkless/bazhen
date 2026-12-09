//! The functions of the workspace's product Rust as the decoder rule reads them: each one's
//! signature, its body as flat tokens with its brackets kept, and the impl block it is in; and
//! what a body does with bytes: a read, a call through `self`, a pattern binding a byte variant.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, Group, LineColumn, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::ext::IdentExt as _;
use syn::visit::{self, Visit};

use crate::decoder_types::{Fields, Scope, bytes_in};
use crate::resolver::Named;

/// The reads of `std::io`, the socket and fd calls, and the reads of a file.
const READS: [&str; 22] = [
    "read",
    "read_exact",
    "read_to_end",
    "read_to_string",
    "read_line",
    "read_until",
    "read_vectored",
    "read_buf",
    "read_buf_exact",
    "read_at",
    "read_exact_at",
    "recv",
    "recv_from",
    "recv_vectored",
    "recvfrom",
    "recvmsg",
    "recvmmsg",
    "peek",
    "peek_from",
    "pread",
    "readv",
    "preadv",
];

/// One token of a body: a bracket opening or closing, or any other token.
#[derive(Debug, Clone)]
pub enum Tok {
    Open(Delimiter, LineColumn),
    Close,
    Leaf(TokenTree),
}

/// Tokens with their brackets kept as tokens, each open one with its close and each close with its
/// open, and each token with the bracket open around it.
#[derive(Debug, Clone, Default)]
pub struct Flat {
    toks: Vec<Tok>,
    /// An open's close, a close's open, any other token's own place.
    pair: Vec<usize>,
    parent: Vec<Option<usize>>,
}

impl Flat {
    pub fn new(stream: TokenStream) -> Self {
        let mut out = Self::default();
        out.push(stream, None);
        out
    }

    fn push(&mut self, stream: TokenStream, parent: Option<usize>) {
        for token in stream {
            match token {
                TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                    self.push(g.stream(), parent);
                }
                TokenTree::Group(g) => {
                    let open = self.toks.len();
                    self.toks
                        .push(Tok::Open(g.delimiter(), g.span_open().start()));
                    self.pair.push(open);
                    self.parent.push(parent);
                    self.push(g.stream(), Some(open));
                    let close = self.toks.len();
                    self.toks.push(Tok::Close);
                    self.pair.push(open);
                    self.parent.push(parent);
                    if let Some(c) = self.pair.get_mut(open) {
                        *c = close;
                    }
                }
                other => {
                    self.pair.push(self.toks.len());
                    self.toks.push(Tok::Leaf(other));
                    self.parent.push(parent);
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.toks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.toks.is_empty()
    }

    /// The identifier at `i` as rustc reads it: `r#type` is `type`.
    pub fn ident(&self, i: usize) -> Option<String> {
        match self.toks.get(i) {
            Some(Tok::Leaf(TokenTree::Ident(w))) => Some(w.unraw().to_string()),
            _ => None,
        }
    }

    /// The field the token at `i` names after a `.`: a name, or a tuple field's place (`self.0`).
    /// `self.0.1` lexes its two places as one token, `0.1`: the second value says there is more.
    pub fn member(&self, i: usize) -> Option<(String, bool)> {
        if let Some(name) = self.ident(i) {
            return Some((name, false));
        }
        let Some(Tok::Leaf(TokenTree::Literal(l))) = self.toks.get(i) else {
            return None;
        };
        let text = l.to_string();
        let (first, more) = text
            .split_once('.')
            .map_or((text.as_str(), false), |(f, _)| (f, true));
        (!first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()))
            .then(|| (first.to_owned(), more))
    }

    /// Whether the token at `i` is the word `word`, not raw.
    pub fn word(&self, i: usize, word: &str) -> bool {
        matches!(self.toks.get(i), Some(Tok::Leaf(TokenTree::Ident(w))) if *w == word)
    }

    /// The word at `i`, not raw, if it is one of `words`.
    fn word_in<'w>(&self, i: usize, words: &[&'w str]) -> Option<&'w str> {
        words.iter().copied().find(|w| self.word(i, w))
    }

    pub fn punct(&self, i: usize, c: char) -> bool {
        matches!(self.toks.get(i), Some(Tok::Leaf(TokenTree::Punct(p))) if p.as_char() == c)
    }

    /// Whether `i` starts a `::`.
    fn colons(&self, i: usize) -> bool {
        self.punct(i, ':') && self.punct(i + 1, ':')
    }

    pub fn open(&self, i: usize) -> Option<Delimiter> {
        match self.toks.get(i) {
            Some(Tok::Open(d, _)) => Some(*d),
            _ => None,
        }
    }

    fn is_close(&self, i: usize) -> bool {
        matches!(self.toks.get(i), Some(Tok::Close))
    }

    /// The close of the bracket open at `open`, or the end.
    pub fn close_of(&self, open: usize) -> usize {
        self.pair.get(open).copied().unwrap_or(self.toks.len())
    }

    /// The delimiter of the bracket a close at `close` closes.
    fn closes(&self, close: usize) -> Option<Delimiter> {
        if !self.is_close(close) {
            return None;
        }
        self.open(self.pair.get(close).copied()?)
    }

    /// The bracket open around `i`.
    pub fn enclosing(&self, i: usize) -> Option<usize> {
        self.parent.get(i).copied().flatten()
    }

    /// Where the token at `i` starts.
    pub fn at(&self, i: usize) -> Option<LineColumn> {
        match self.toks.get(i)? {
            Tok::Open(_, at) => Some(*at),
            Tok::Leaf(t) => Some(t.span().start()),
            Tok::Close => None,
        }
    }

    /// Whether a closure literal starts at `i`, `|..|` or `move |..|`, whose parameters name no
    /// byte type: a closure is no buffer to read into, but one that takes bytes may be handed them.
    fn closure_at(&self, i: usize) -> bool {
        let open = if self.word(i, "move") { i + 1 } else { i };
        if !self.punct(open, '|') {
            return false;
        }
        let close = (open + 1..self.len()).find(|j| self.punct(*j, '|'));
        !close.is_some_and(|close| bytes_in(self.stream(open + 1, close)))
    }

    /// The tokens from `from` to `to`, brackets and all.
    fn stream(&self, from: usize, to: usize) -> TokenStream {
        let mut out = Vec::new();
        let mut i = from;
        while i < to {
            match self.toks.get(i) {
                Some(Tok::Leaf(t)) => out.push(t.clone()),
                Some(Tok::Open(d, _)) => {
                    let close = self.close_of(i).min(to);
                    let mut group = Group::new(*d, self.stream(i + 1, close));
                    group.set_span(Span::call_site());
                    out.push(TokenTree::Group(group));
                    i = close;
                }
                _ => {}
            }
            i += 1;
        }
        out.into_iter().collect()
    }

    /// The first `;` at `from`'s own depth, or the end of its bracket.
    fn statement_end(&self, from: usize) -> Option<usize> {
        let mut i = from;
        while i < self.len() {
            if self.punct(i, ';') {
                return Some(i);
            }
            if self.is_close(i) {
                return None;
            }
            i = if self.open(i).is_some() {
                self.close_of(i) + 1
            } else {
                i + 1
            };
        }
        None
    }

    /// What the latest `let` of the name at `at` that has ended, and whose bracket is around `at`,
    /// binds it to: `Some(true)` for a closure literal. One whose `;` comes after `at` (the call is
    /// in its own initialiser, or in an `if let`'s block) binds nothing there.
    fn closure_binding(&self, at: usize) -> Option<bool> {
        let name = self.ident(at)?;
        (0..at)
            .rev()
            .filter(|j| self.word(*j, "let"))
            .find_map(|j| {
                let named = if self.word(j + 1, "mut") {
                    j + 2
                } else {
                    j + 1
                };
                if self.ident(named).as_deref() != Some(name.as_str()) {
                    return None;
                }
                let end = self.statement_end(named + 1)?;
                if end >= at || !self.encloses(self.enclosing(j), at) {
                    return None;
                }
                let mut eq = named + 1;
                while eq < end && !self.punct(eq, '=') {
                    eq = if self.open(eq).is_some() {
                        self.close_of(eq) + 1
                    } else {
                        eq + 1
                    };
                }
                Some(eq < end && self.closure_at(eq + 1))
            })
    }

    /// Whether the bracket open at `open`, or the whole body when `None`, is around `at`.
    fn encloses(&self, open: Option<usize>, at: usize) -> bool {
        let Some(open) = open else { return true };
        let mut around = self.enclosing(at);
        while let Some(o) = around {
            if o == open {
                return true;
            }
            around = self.enclosing(o);
        }
        false
    }

    /// Whether the token at `i` is a lowercase name, as a binding is.
    fn lower_name(&self, i: usize) -> bool {
        self.ident(i).is_some_and(|w| {
            w.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                && !matches!(w.as_str(), "_")
        })
    }

    /// Where a turbofish, `::<…>`, starting at `i` ends; `i` when none does.
    fn turbofish(&self, i: usize) -> usize {
        if !self.colons(i) {
            return i;
        }
        let end = self.angles(i + 2);
        if end == i + 2 { i } else { end }
    }

    /// Where the `<…>` starting at `i` ends, past its `>`; `i` when none does.
    fn angles(&self, i: usize) -> usize {
        if !self.punct(i, '<') {
            return i;
        }
        let mut depth = 0usize;
        let mut j = i;
        while j < self.toks.len() {
            if self.punct(j, '<') {
                depth += 1;
            } else if self.punct(j, '>') && !self.punct(j.wrapping_sub(1), '-') {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j + 1;
                }
            } else if self.open(j).is_some() {
                j = self.close_of(j);
            }
            j += 1;
        }
        i
    }

    /// Whether a call's `(` comes at `i`, past any turbofish.
    pub fn call_after(&self, i: usize) -> bool {
        self.open(self.turbofish(i)) == Some(Delimiter::Parenthesis)
    }

    /// The path ending at the name at `i`, `""` first for one from the root; `None` past a `>`.
    pub fn path_before(&self, i: usize) -> Option<Vec<String>> {
        let mut segments = vec![self.ident(i)?];
        let mut at = i;
        loop {
            let Some(sep) = at.checked_sub(2).filter(|s| self.colons(*s)) else {
                return Some(segments);
            };
            let before = sep.checked_sub(1);
            if let Some(name) = before.and_then(|k| self.ident(k)) {
                segments.insert(0, name);
                at = sep - 1;
            } else if before.is_some_and(|k| self.punct(k, '>')) {
                return None;
            } else {
                segments.insert(0, String::new());
                return Some(segments);
            }
        }
    }
}

/// How a function takes self: `&mut self`, `&self` or `self`; `None` for a typed self
/// (`self: Box<Self>`) or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receiver {
    Mut,
    Ref,
    Value,
}

/// A function: free, in an impl block, a trait's, or declared in an `extern` block.
#[derive(Debug)]
pub struct Func {
    pub name: String,
    /// The impl block it is in, the outermost when impls nest.
    pub block: Option<usize>,
    /// Declared inside another function's body.
    pub nested: bool,
    /// Its generics, parameters and `where` clause: what it takes, its return type left out.
    pub takes: TokenStream,
    /// The names its parameters bind whole (`name: Type`, `mut name: Type`), not those a pattern
    /// takes apart.
    pub bound: BTreeSet<String>,
    /// Its whole signature.
    pub sig: TokenStream,
    /// Whether its generics declare a type or const parameter.
    pub generic: bool,
    /// The type parameters it declares.
    pub params: BTreeSet<String>,
    pub receiver: Option<Receiver>,
    /// How what it takes names itself.
    pub selves: Selves,
    pub body: Flat,
    /// Where its name is.
    pub at: LineColumn,
    /// Whether a `cfg` may leave it out.
    pub cfg: bool,
}

/// How a function's parameters, generics and `where` clause name the type it is a method of.
#[derive(Debug, Clone, Copy, Default)]
pub struct Selves {
    /// It takes `self` in any form.
    pub value: bool,
    /// It names `Self`, a typed self's type left out.
    pub ty: bool,
}

/// An impl block.
#[derive(Debug)]
pub struct Block {
    /// The last name of the type it is for, behind any reference.
    pub type_name: String,
    /// That type's path.
    pub named: Named,
    /// Where its `impl` is.
    pub at: LineColumn,
    /// Whether its head (generics, trait, type and `where`) names a byte type, as a bound on a
    /// parameter (`impl<R: Read> Reader<R>`) or the trait it implements (`impl Read for X`) does.
    pub byte_bound: bool,
    /// The last name of the trait it implements.
    pub trait_name: Option<String>,
    /// The type parameters it declares.
    pub params: BTreeSet<String>,
    /// Whether a type parameter carries a bound, or it has a `where` clause.
    pub bounded: bool,
    /// The type it is for.
    pub self_ty: TokenStream,
    /// Whether each argument of its type's last name is one of its type parameters.
    pub args_are_params: bool,
    /// The parameter its type is, behind at most a reference and an `Arc`, `Rc`, `Box` or `Pin`
    /// (`impl<T> Tr for Box<T>`): a type parameter makes it an impl for every type.
    pub blanket: Option<String>,
    /// Whether a `cfg` may leave it out.
    pub cfg: bool,
}

/// The impl blocks and functions of a file's product code.
#[derive(Debug, Default)]
pub struct Functions {
    pub blocks: Vec<Block>,
    pub funcs: Vec<Func>,
}

impl Functions {
    pub fn of(file: &syn::File) -> Self {
        let mut collect = Collect::default();
        collect.visit_file(file);
        collect.out
    }

    /// A function's name as the rule keys it: a method with its type (`Reader::next_frame`).
    pub fn key(&self, f: &Func) -> String {
        match f.block.and_then(|b| self.blocks.get(b)) {
            Some(b) => format!("{}::{}", b.type_name, f.name),
            None => f.name.clone(),
        }
    }

    pub fn block(&self, f: &Func) -> Option<&Block> {
        f.block.and_then(|b| self.blocks.get(b))
    }
}

#[derive(Default)]
struct Collect {
    out: Functions,
    block: Option<usize>,
    depth: usize,
}

fn tokens(node: &impl ToTokens) -> TokenStream {
    node.to_token_stream()
}

fn cfg_in(attrs: &[syn::Attribute]) -> bool {
    attrs
        .iter()
        .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"))
}

impl Collect {
    fn func(&mut self, attrs: &[syn::Attribute], sig: &syn::Signature, body: Option<&syn::Block>) {
        let mut takes = tokens(&sig.generics);
        let mut without_typed_self = tokens(&sig.generics);
        let mut receiver = None;
        for (i, input) in sig.inputs.iter().enumerate() {
            takes.extend(tokens(input));
            match input {
                syn::FnArg::Receiver(r) => {
                    let kind = match &r.kind {
                        syn::ReceiverKind::Reference(_, _, Some(_)) => Some(Receiver::Mut),
                        syn::ReceiverKind::Reference(_, _, None) => Some(Receiver::Ref),
                        syn::ReceiverKind::Value => Some(Receiver::Value),
                        _ => None,
                    };
                    if kind.is_some() {
                        without_typed_self.extend(tokens(input));
                    }
                    if i == 0 {
                        receiver = kind;
                    }
                }
                syn::FnArg::Typed(_) => without_typed_self.extend(tokens(input)),
            }
        }
        takes.extend(tokens(&sig.generics.where_clause));
        without_typed_self.extend(tokens(&sig.generics.where_clause));
        let bound = sig
            .inputs
            .iter()
            .filter_map(|input| match input {
                syn::FnArg::Typed(typed) => match &*typed.pat {
                    syn::Pat::Ident(name) => Some(name.ident.unraw().to_string()),
                    _ => None,
                },
                syn::FnArg::Receiver(_) => None,
            })
            .collect();
        let flat_takes = Flat::new(takes.clone());
        let named_self = Flat::new(without_typed_self);
        self.out.funcs.push(Func {
            name: sig.ident.unraw().to_string(),
            block: self.block,
            nested: self.depth > 0,
            takes,
            bound,
            sig: tokens(sig),
            generic: sig.generics.type_params().next().is_some()
                || sig.generics.const_params().next().is_some(),
            params: sig
                .generics
                .type_params()
                .map(|p| p.ident.unraw().to_string())
                .collect(),
            receiver,
            selves: Selves {
                value: (0..flat_takes.len()).any(|i| flat_takes.word(i, "self")),
                ty: (0..named_self.len()).any(|i| named_self.word(i, "Self")),
            },
            body: body.map_or_else(Flat::default, |b| Flat::new(tokens(b))),
            at: sig.ident.span().start(),
            cfg: cfg_in(attrs),
        });
        if let Some(b) = body {
            self.depth += 1;
            self.visit_block(b);
            self.depth -= 1;
        }
    }

    fn block(i: &syn::ItemImpl) -> Block {
        let blanket = blanket_of(&i.self_ty);
        let mut ty = &*i.self_ty;
        while let syn::Type::Reference(r) = ty {
            ty = &r.elem;
        }
        let (type_name, path, args) = match ty {
            syn::Type::Path(p) if p.qself.is_none() => {
                let mut path: Vec<String> = Vec::new();
                if p.path.leading_colon.is_some() {
                    path.push(String::new());
                }
                path.extend(p.path.segments.iter().map(|s| s.ident.unraw().to_string()));
                let args = p.path.segments.last().map(|s| &s.arguments);
                (path.last().cloned().unwrap_or_default(), path, args)
            }
            _ => (String::new(), Vec::new(), None),
        };
        let params: BTreeSet<String> = i
            .generics
            .type_params()
            .map(|p| p.ident.unraw().to_string())
            .collect();
        let args_are_params = match args {
            Some(syn::PathArguments::AngleBracketed(a)) => a.args.iter().all(|arg| {
                matches!(arg, syn::GenericArgument::Type(syn::Type::Path(p))
                    if p.qself.is_none()
                        && p.path.get_ident().is_some_and(|i| params.contains(&i.unraw().to_string())))
            }),
            _ => true,
        };
        let mut head = tokens(&i.generics);
        if let Some((path, _)) = &i.trait_ {
            head.extend(tokens(path));
        }
        head.extend(tokens(&i.self_ty));
        head.extend(tokens(&i.generics.where_clause));
        Block {
            named: Named {
                name: type_name.clone(),
                path: Some(if path.is_empty() {
                    vec![type_name.clone()]
                } else {
                    path
                }),
            },
            type_name,
            at: i.impl_token.span.start(),
            byte_bound: bytes_in(head),
            trait_name: i
                .trait_
                .as_ref()
                .and_then(|(p, _)| p.segments.last().map(|s| s.ident.unraw().to_string())),
            bounded: i.generics.type_params().any(|p| p.colon_token.is_some())
                || i.generics.where_clause.is_some(),
            params,
            self_ty: tokens(&i.self_ty),
            args_are_params,
            blanket,
            cfg: cfg_in(&i.attrs),
        }
    }
}

/// The name a type is, behind at most one reference and one `Arc`, `Rc`, `Box` or `Pin`, when it
/// is a bare name.
fn blanket_of(ty: &syn::Type) -> Option<String> {
    let ty = match ty {
        syn::Type::Reference(r) => &*r.elem,
        other => other,
    };
    let syn::Type::Path(p) = ty else { return None };
    if p.qself.is_some() {
        return None;
    }
    if let Some(name) = p.path.get_ident() {
        return Some(name.unraw().to_string());
    }
    let last = p.path.segments.last()?;
    let wrapper = ["Arc", "Rc", "Box", "Pin"].contains(&last.ident.unraw().to_string().as_str());
    let count = p.path.segments.len();
    let plain = p
        .path
        .segments
        .iter()
        .take(count - 1)
        .all(|s| s.arguments.is_none());
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match args.args.first() {
        Some(syn::GenericArgument::Type(syn::Type::Path(inner)))
            if wrapper && plain && args.args.len() == 1 && inner.qself.is_none() =>
        {
            inner.path.get_ident().map(|i| i.unraw().to_string())
        }
        _ => None,
    }
}

impl<'a> Visit<'a> for Collect {
    fn visit_item_fn(&mut self, f: &'a syn::ItemFn) {
        self.func(&f.attrs, &f.sig, Some(&f.block));
    }

    fn visit_impl_item_fn(&mut self, f: &'a syn::ImplItemFn) {
        self.func(&f.attrs, &f.sig, Some(&f.block));
    }

    fn visit_trait_item_fn(&mut self, f: &'a syn::TraitItemFn) {
        self.func(&f.attrs, &f.sig, f.default.as_ref());
    }

    fn visit_foreign_item_fn(&mut self, f: &'a syn::ForeignItemFn) {
        self.func(&f.attrs, &f.sig, None);
    }

    fn visit_item_impl(&mut self, i: &'a syn::ItemImpl) {
        let block = Self::block(i);
        let id = self.out.blocks.len();
        self.out.blocks.push(block);
        let outer = self.block;
        self.block = outer.or(Some(id));
        visit::visit_item_impl(self, i);
        self.block = outer;
    }
}

/// Whether `body` reads bytes from outside, the calls at `skip` left out: a read of `std::io`, a
/// socket or an fd called as a method given something to read into or by a path, a `fill_buf`,
/// `io::copy`, a `from_reader`, a `BufReader`, or stdin read from or kept. A channel's `recv()`,
/// an iterator's `peek()` and `OpenOptions::read(true)` aren't reads.
pub fn body_reads(body: &Flat, skip: &BTreeSet<usize>) -> bool {
    (0..body.len()).any(|i| {
        let name = |at: usize| (!skip.contains(&at)).then(|| body.ident(at)).flatten();
        let call = |at: usize| body.open(at) == Some(Delimiter::Parenthesis);
        if body.punct(i, '.') {
            let read = body.word_in(i + 1, &READS).is_some() && !skip.contains(&(i + 1));
            if read && call(i + 2) {
                let close = body.close_of(i + 2);
                let empty = close == i + 3;
                let flag = close == i + 4 && body.word_in(i + 3, &["true", "false"]).is_some();
                let closure_given = body.word(i + 1, "read") && body.closure_at(i + 3);
                return !empty && !flag && !closure_given;
            }
            return body.word(i + 1, "fill_buf") && call(i + 2);
        }
        if body.colons(i) {
            let read = body.word_in(i + 2, &READS).is_some() || body.word(i + 2, "fill_buf");
            // A read named and not called (`let read = libc::read;`, `run(fd, fs::read)`) is
            // called wherever it is handed to, a place the rule can't follow.
            let called = body.call_after(i + 3);
            let value = !called
                && !body.punct(i + 3, '!')
                && !body.colons(i + 3)
                && !i
                    .checked_sub(1)
                    .is_some_and(|b| body.word(b, "Self") || body.word(b, "self"));
            return read && !skip.contains(&(i + 2)) && (called || value);
        }
        match name(i).as_deref() {
            Some("io") => body.colons(i + 1) && body.word(i + 3, "copy") && call(i + 4),
            Some("from_reader") => body.word(i, "from_reader") && call(i + 1),
            Some("BufReader") => true,
            Some("stdin") if body.word(i, "stdin") && call(i + 1) => {
                let close = body.close_of(i + 1);
                close == i + 2
                    && ((body.punct(close + 1, '.')
                        && body
                            .word_in(close + 2, &["lock", "lines", "bytes"])
                            .is_some())
                        || body.punct(close + 1, ';'))
            }
            _ => false,
        }
    })
}

/// Whether `body` calls a read by a bare name, as a `use libc::read;` lets it, that isn't a
/// function of the file's own (`own`), which is read where it is defined, or a closure the
/// function binds: a parameter of its (`params`), or the latest `let` of the name before the
/// call, in a bracket the call is within and ended by its `;`, when it is given a closure literal.
pub fn bare_reads(
    body: &Flat,
    skip: &BTreeSet<usize>,
    own: &BTreeSet<String>,
    params: &BTreeSet<String>,
) -> bool {
    (0..body.len()).any(|i| {
        let named =
            body.word_in(i, &READS).is_some() || body.word(i, "fill_buf") || body.word(i, "copy");
        let before = i.checked_sub(1);
        named
            && !skip.contains(&i)
            && body.open(i + 1) == Some(Delimiter::Parenthesis)
            && !before
                .is_some_and(|b| body.punct(b, '.') || body.punct(b, ':') || body.word(b, "fn"))
            && body.ident(i).is_some_and(|n| {
                !own.contains(&n)
                    && !body
                        .closure_binding(i)
                        .unwrap_or_else(|| params.contains(&n))
            })
    })
}

/// Each call through `self.` or `Self::` to a method named as a read: where its name is, whether
/// it is by `Self::`, and the name.
pub fn self_reads(body: &Flat) -> Vec<(usize, bool, String)> {
    (0..body.len())
        .filter_map(|i| {
            let (by_type, name_at) = if body.word(i, "self") && body.punct(i + 1, '.') {
                (false, i + 2)
            } else if body.word(i, "Self") && body.colons(i + 1) {
                (true, i + 3)
            } else {
                return None;
            };
            let name = body.word_in(name_at, &READS)?;
            (body.open(name_at + 1) == Some(Delimiter::Parenthesis))
                .then(|| (name_at, by_type, name.to_owned()))
        })
        .collect()
}

/// Whether a method body reaches the bytes of `self`, whose type holds them in `fields`
/// (`None`: in any use of `self`). It does by `self` itself handed on or matched, by calling a
/// method of its own that does (`calls`) or one it doesn't know, or by a use of one of those
/// fields, from the `self` to just past its name, that `field` says may reach them.
pub fn reaches_bytes(
    body: &Flat,
    fields: &Fields,
    calls: &mut dyn FnMut(&str) -> bool,
    field: &mut dyn FnMut(&str, usize, usize) -> bool,
) -> bool {
    let Some(fields) = fields else {
        return true;
    };
    let selves: Vec<usize> = (0..body.len()).filter(|i| body.word(*i, "self")).collect();
    if selves
        .iter()
        .any(|i| !body.punct(i + 1, '.') && !body.colons(i + 1))
    {
        return true;
    }
    for i in &selves {
        if let Some((name, more)) = body.member(i + 2).filter(|(n, _)| fields.contains(n))
            && body.punct(i + 1, '.')
            && (more || field(&name, *i, i + 3))
        {
            return true;
        }
    }
    selves.iter().any(|i| {
        let Some(name) = body.ident(i + 2).filter(|_| body.punct(i + 1, '.')) else {
            return false;
        };
        let after = body.turbofish(i + 3);
        body.open(after) == Some(Delimiter::Parenthesis) && calls(&name)
    })
}

/// Whether the token at `at` in `body` is inside a macro's brackets, whose tokens it may
/// rearrange.
pub fn in_macro(body: &Flat, at: usize) -> bool {
    let mut open = body.enclosing(at);
    while let Some(o) = open {
        if o.checked_sub(1).is_some_and(|b| body.punct(b, '!')) {
            return true;
        }
        open = body.enclosing(o);
    }
    false
}

/// The use of a field whose `self` is at `from` and whose name ends at `to`, as the rule checks it
/// against a view: the name after it, and whether it is called.
pub fn next_use(body: &Flat, to: usize) -> Option<(String, bool)> {
    if !body.punct(to, '.') {
        return None;
    }
    let (name, more) = body.member(to + 1)?;
    if more {
        return None;
    }
    let after = body.turbofish(to + 2);
    Some((name, body.open(after) == Some(Delimiter::Parenthesis)))
}

/// The tokens from `at` back to the start of its arm or statement: past the nearest `,`, `;` or
/// `}` outside brackets, or the bracket open around it.
fn head_before(body: &Flat, at: usize) -> std::ops::Range<usize> {
    let mut i = at;
    let mut depth = 0usize;
    while let Some(j) = i.checked_sub(1) {
        let brace = body.closes(j) == Some(Delimiter::Brace);
        if depth == 0 && (body.punct(j, ',') || body.punct(j, ';') || brace) {
            break;
        }
        if body.is_close(j) {
            depth += 1;
        } else if body.open(j).is_some() {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        i = j;
    }
    i..at
}

const NOT_INDEXED: [&str; 11] = [
    "let", "in", "match", "if", "while", "for", "return", "break", "else", "move", "yield",
];

/// Whether what is just before the `[` at `open` is a value it indexes: a name that isn't a
/// keyword, or a bracket's close.
fn indexed(body: &Flat, open: usize) -> bool {
    let Some(before) = open.checked_sub(1) else {
        return false;
    };
    if body.is_close(before) {
        return matches!(
            body.closes(before),
            Some(Delimiter::Parenthesis | Delimiter::Bracket)
        );
    }
    body.ident(before).is_some() && body.word_in(before, &NOT_INDEXED).is_none()
}

/// Whether the value from `start` to `end` in `body` is (part of) a pattern: what follows it, once
/// out of the brackets around it, is a match arm's `=>` with no guard before it, an or-pattern's
/// `|`, a guard's `if`, a `for`'s `in`, the `:` before a type, or an `=`. A value built rather
/// than matched is followed by none of those, and one in an index is an expression.
pub fn in_pattern(body: &Flat, start: usize, end: usize) -> bool {
    let (mut from, mut to) = (start, end);
    loop {
        if body.punct(to, '=') && body.punct(to + 1, '>') {
            let head = head_before(body, from);
            return !head.into_iter().any(|i| body.word(i, "if"));
        }
        if (body.punct(to, '=') && !body.punct(to + 1, '='))
            || (body.punct(to, ':') && !body.punct(to + 1, ':'))
            || (body.punct(to, '|') && !body.punct(to + 1, '|'))
            || body.word(to, "if")
            || body.word(to, "in")
        {
            return true;
        }
        let Some(open) = body.enclosing(from) else {
            return false;
        };
        if body.open(open) == Some(Delimiter::Bracket) && indexed(body, open) {
            return false;
        }
        from = open;
        to = body.close_of(open) + 1;
    }
}

/// The parts of the bracket open at `open`, split at its top-level commas.
fn parts(body: &Flat, open: usize) -> Vec<std::ops::Range<usize>> {
    let close = body.close_of(open);
    let mut out = Vec::new();
    let mut start = open + 1;
    let mut i = start;
    while i < close {
        if body.open(i).is_some() {
            i = body.close_of(i) + 1;
            continue;
        }
        if body.punct(i, ',') {
            out.push(start..i);
            start = i + 1;
        }
        i += 1;
    }
    out.push(start..close);
    out.into_iter().filter(|r| !r.is_empty()).collect()
}

fn is_rest(body: &Flat, part: &std::ops::Range<usize>) -> bool {
    part.len() == 2 && body.punct(part.start, '.') && body.punct(part.start + 1, '.')
}

/// Whether a pattern binds a name: a lowercase name that isn't a path, a field's name, `_` or a
/// literal. (`ref` and `mut` count, but only ever before a name that binds.)
fn binds_name(body: &Flat, part: std::ops::Range<usize>) -> bool {
    part.clone().any(|i| {
        let before = i.checked_sub(1).filter(|b| *b >= part.start);
        body.lower_name(i)
            && body.word_in(i, &["true", "false"]).is_none()
            && !before
                .is_some_and(|b| body.punct(b, '.') || body.punct(b, ':') || body.punct(b, '\''))
            && !body.punct(i + 1, ':')
            && !body.punct(i + 1, '!')
            && !matches!(
                body.open(i + 1),
                Some(Delimiter::Parenthesis | Delimiter::Brace)
            )
    })
}

/// Whether a variant's pattern, in the bracket open at `open`, binds a field of `fields` (`None`:
/// any field). A tuple variant's fields count from the front before a `..` and from the back
/// after it, as `-1` for the last.
fn binds_field(body: &Flat, open: usize, fields: &Fields) -> bool {
    let parts = parts(body, open);
    let has = |name: &str| fields.as_ref().is_none_or(|f| f.contains(name));
    if body.open(open) != Some(Delimiter::Brace) {
        let rest = parts.iter().position(|p| is_rest(body, p));
        let count = parts.len();
        return parts.iter().enumerate().any(|(i, p)| {
            let place = match rest {
                Some(r) if i > r => format!("-{}", count - i),
                _ => i.to_string(),
            };
            !is_rest(body, p) && binds_name(body, p.clone()) && has(&place)
        });
    }
    parts.iter().any(|p| {
        let named = body
            .ident(p.start)
            .filter(|_| body.punct(p.start + 1, ':') && !body.punct(p.start + 2, ':'));
        let (name, bound) = if let Some(name) = named {
            (name, binds_name(body, p.start + 2..p.end))
        } else {
            let last = (p.start..p.end).rev().find_map(|i| body.ident(i));
            (last.unwrap_or_default(), !is_rest(body, p))
        };
        bound && has(&name)
    })
}

/// Where each `name @ subpattern` in `body` puts its subpattern: from just past the `@` through
/// its path and the bracket after it (`m @ Some(…)`, `m @ &Msg::Raw(…)`).
fn at_bindings(body: &Flat) -> Vec<std::ops::Range<usize>> {
    (1..body.len())
        .filter(|i| body.punct(*i, '@') && body.lower_name(i - 1))
        .map(|i| {
            let from = i + 1;
            let mut at = from;
            loop {
                let literal = matches!(body.toks.get(at), Some(Tok::Leaf(TokenTree::Literal(_))));
                if body.punct(at, '&') || body.ident(at).is_some() || literal {
                    at += 1;
                } else if body.colons(at) {
                    at += 2;
                } else if body.angles(at) > at {
                    at = body.angles(at);
                } else {
                    break;
                }
            }
            let end = if body.open(at).is_some() {
                body.close_of(at) + 1
            } else {
                at
            };
            from..end
        })
        .collect()
}

/// Whether `body` has a pattern naming a variant of an enum with one carrying bytes that binds a
/// field holding them, or binds a value holding the variant whole (`r @ Reply::Data { .. }`).
/// `own`, the type an impl is for and where, is what `Self::` names there.
pub fn binds_byte_variant(
    body: &Flat,
    scope: &Scope<'_, '_>,
    own: Option<(&Named, LineColumn)>,
) -> bool {
    let own_variants = own.and_then(|(named, at)| scope.variants(named, at));
    if scope.carriers.variants_by_name.is_empty() && own_variants.is_none() {
        return false;
    }
    let bound = at_bindings(body);
    for i in 0..body.len() {
        let Some(name) = body.ident(i) else { continue };
        let by_self = name == "Self" && body.word(i, "Self");
        if !by_self && !scope.carriers.variants_by_name.contains_key(&name) {
            continue;
        }
        let sep = body.turbofish(i + 1);
        if !body.colons(sep) {
            continue;
        }
        let Some(variant) = body.ident(sep + 2) else {
            continue;
        };
        let after = body.turbofish(sep + 3);
        if body.colons(after) {
            continue;
        }
        let by_variant = if by_self {
            own_variants.clone()
        } else {
            let named = Named {
                name: name.clone(),
                path: body.path_before(i),
            };
            body.at(i).and_then(|at| scope.variants(&named, at))
        };
        let Some(fields) = by_variant.as_ref().and_then(|v| v.get(&variant)) else {
            continue;
        };
        if bound.iter().any(|r| r.contains(&i)) {
            return true;
        }
        let bracket = matches!(
            body.open(after),
            Some(Delimiter::Parenthesis | Delimiter::Brace)
        );
        let close = if bracket {
            body.close_of(after)
        } else {
            after - 1
        };
        if !in_pattern(body, i, close + 1) {
            continue;
        }
        if bracket && binds_field(body, after, fields) {
            return true;
        }
    }
    false
}
