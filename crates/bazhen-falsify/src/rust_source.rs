//! Rust source as falsify reads it, with comments and literals out of the way: a port of
//! `scripts/rust-source.ts`'s reader, less what only the signal checks use. An identifier is read
//! as a run of alphanumerics and `_`, not by Unicode's XID classes, which only a non-ASCII
//! identifier beside a literal's prefix would tell apart.

use std::collections::{BTreeMap, BTreeSet};

/// Rust's whitespace, `Pattern_White_Space`.
const RUST_WHITESPACE: [char; 11] = [
    '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{85}', '\u{200e}', '\u{200f}', '\u{2028}',
    '\u{2029}',
];

fn is_space(c: Option<char>) -> bool {
    c.is_some_and(|c| RUST_WHITESPACE.contains(&c))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_ascii_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn get(s: &[char], i: usize) -> Option<char> {
    s.get(i).copied()
}

/// Whether `lit` starts at `i`.
fn at(s: &[char], i: usize, lit: &str) -> bool {
    lit.chars()
        .enumerate()
        .all(|(k, c)| get(s, i + k) == Some(c))
}

fn run(s: &[char], i: usize) -> usize {
    s.get(i..)
        .map_or(0, |rest| rest.iter().take_while(|c| is_word(**c)).count())
}

/// How long the word at `i` is: a raw identifier, or a run of word characters.
fn word_at(s: &[char], i: usize) -> usize {
    if at(s, i, "r#") && get(s, i + 2).is_some_and(|c| c.is_alphabetic() || c == '_') {
        return 3 + run(s, i + 3);
    }
    run(s, i)
}

/// `///` and `/**` open doc comments, but `////`, `/***` and `/**/` don't; `//!` and `/*!` do.
fn is_doc_comment(s: &[char], i: usize) -> bool {
    let (second, third, fourth) = (get(s, i + 1), get(s, i + 2), get(s, i + 3));
    third == Some('!')
        || if second == Some('/') {
            third == Some('/') && fourth != Some('/')
        } else {
            third == Some('*') && fourth != Some('*') && fourth != Some('/')
        }
}

/// Just past the block comment, nested ones included, that opens at `start`.
fn block_comment_end(s: &[char], start: usize) -> usize {
    let mut depth = 1;
    let mut i = start + 2;
    while i < s.len() && depth > 0 {
        if at(s, i, "/*") {
            depth += 1;
            i += 2;
        } else if at(s, i, "*/") {
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

fn line_end(s: &[char], from: usize) -> usize {
    s.get(from..)
        .and_then(|rest| rest.iter().position(|c| *c == '\n'))
        .map_or(s.len(), |p| from + p)
}

/// Where rustc starts lexing: past a byte order mark, then past a first line that starts `#!`
/// unless the next token is `[`, which makes it an inner attribute.
fn code_start(s: &[char]) -> usize {
    let bom = usize::from(get(s, 0) == Some('\u{feff}'));
    if !at(s, bom, "#!") {
        return bom;
    }
    let mut i = bom + 2;
    loop {
        if is_space(get(s, i)) {
            i += 1;
        } else if at(s, i, "//") && !is_doc_comment(s, i) {
            i = line_end(s, i);
        } else if at(s, i, "/*") && !is_doc_comment(s, i) {
            i = block_comment_end(s, i);
        } else {
            break;
        }
    }
    if get(s, i) == Some('[') {
        return bom;
    }
    let end = line_end(s, bom);
    if end > 0 && get(s, end - 1) == Some('\r') {
        end - 1
    } else {
        end
    }
}

/// Rust source with its comments removed and every string and char literal emptied: a string
/// becomes `""` and a char `' '`. Newlines are kept, so a line of the result is that line of the
/// source.
#[must_use]
pub fn rust_code(source: &str) -> String {
    let s: Vec<char> = source.chars().collect();
    let len = s.len();
    let mut out = String::new();
    let newlines = |out: &mut String, from: usize, to: usize| {
        let lines = s.get(from..to.min(len)).unwrap_or_default();
        out.extend(lines.iter().filter(|c| **c == '\n'));
    };
    let mut i = code_start(&s);
    while i < len {
        let (c, next, start) = (get(&s, i), get(&s, i + 1), i);
        let word = word_at(&s, i);
        if c == Some('/') && next == Some('/') {
            i = line_end(&s, i);
        } else if c == Some('/') && next == Some('*') {
            i = block_comment_end(&s, i);
            out.push(' ');
            newlines(&mut out, start, i);
        } else if word > 0 {
            i += word;
            let text: String = s.get(start..i).unwrap_or_default().iter().collect();
            let hashes = s
                .get(i..)
                .map_or(0, |r| r.iter().take_while(|c| **c == '#').count());
            if !(matches!(text.as_str(), "r" | "br" | "cr") && get(&s, i + hashes) == Some('"')) {
                out.push_str(&text);
                continue;
            }
            let from = i + hashes + 1;
            let close = (from..len).find(|&k| {
                get(&s, k) == Some('"') && (1..=hashes).all(|h| get(&s, k + h) == Some('#'))
            });
            i = close.map_or(len, |k| k + 1 + hashes);
            out.extend(text.chars().take(text.chars().count() - 1));
            out.push_str("\"\"");
            newlines(&mut out, start, i);
            let suffix = run(&s, i);
            out.extend(s.get(i..i + suffix).unwrap_or_default());
            i += suffix;
        } else if c == Some('"') {
            i += 1;
            while i < len && get(&s, i) != Some('"') {
                i += if get(&s, i) == Some('\\') { 2 } else { 1 };
            }
            i += 1;
            out.push_str("\"\"");
            newlines(&mut out, start, i);
            let suffix = run(&s, i);
            out.extend(s.get(i..i + suffix).unwrap_or_default());
            i += suffix;
        } else if c == Some('\'') && (next == Some('\\') || get(&s, i + 2) == Some('\'')) {
            i += if next == Some('\\') { 3 } else { 1 };
            while i < len && get(&s, i) != Some('\'') {
                i += 1;
            }
            i += 1;
            out.push_str("' '");
            let suffix = run(&s, i);
            out.extend(s.get(i..i + suffix).unwrap_or_default());
            i += suffix;
        } else if c == Some('\'') {
            let name = word_at(&s, i + 1);
            out.extend(s.get(i..=i + name).unwrap_or_default());
            i += 1 + name;
        } else {
            out.extend(c);
            i += 1;
        }
    }
    out
}

/// Just past the item starting at `start` in `code`: past its `{ … }` body, or its `;`. Only `(`
/// and `[` are counted on the way, since a `<` in an item may be a comparison.
#[must_use]
pub fn item_end(code: &[char], start: usize) -> usize {
    let mut depth = 0_i64;
    let mut i = start;
    while i < code.len() {
        match get(code, i) {
            Some('(' | '[') => depth += 1,
            Some(')' | ']') => depth -= 1,
            Some(';') if depth <= 0 => return i + 1,
            Some('{') if depth <= 0 => {
                let mut braces = 0;
                while i < code.len() {
                    match get(code, i) {
                        Some('{') => braces += 1,
                        Some('}') => {
                            braces -= 1;
                            if braces == 0 {
                                return i + 1;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    code.len()
}

/// Whether an outer attribute (`#[…]`, not a file's `#![…]`) ends just before `at` in `code`.
fn outer_attribute_before(code: &[char], at: usize) -> bool {
    let mut i = at;
    while i > 0 && is_space(get(code, i - 1)) {
        i -= 1;
    }
    if i == 0 || get(code, i - 1) != Some(']') {
        return false;
    }
    let mut depth = 0;
    let mut open = None;
    for k in (0..i).rev() {
        match get(code, k) {
            Some(']') => depth += 1,
            Some('[') => {
                depth -= 1;
                if depth == 0 {
                    open = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(mut k) = open else {
        return false;
    };
    while k > 0 && is_space(get(code, k - 1)) {
        k -= 1;
    }
    k > 0 && get(code, k - 1) == Some('#')
}

fn spaces(code: &[char], mut i: usize) -> usize {
    while get(code, i).is_some_and(char::is_whitespace) {
        i += 1;
    }
    i
}

fn ascii_word(code: &[char], i: usize) -> usize {
    code.get(i..).map_or(0, |rest| {
        rest.iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
            .count()
    })
}

/// `lit`, then any spaces: where that leaves off.
fn token(code: &[char], i: usize, lit: &str) -> Option<usize> {
    at(code, i, lit).then(|| spaces(code, i + lit.chars().count()))
}

/// `mod <name>` and the spaces after it, from `i`: the name, and where it leaves off.
fn mod_named(code: &[char], i: usize) -> Option<(String, usize)> {
    let after = i + 3;
    let named = spaces(code, after);
    let name = ascii_word(code, named);
    if !at(code, i, "mod") || named == after || name == 0 {
        return None;
    }
    let text = code.get(named..named + name)?.iter().collect();
    Some((text, spaces(code, named + name)))
}

/// A `#[cfg(test)] [pub[(…)]] mod <name>;` at `i`: its name.
fn declared_at(code: &[char], i: usize) -> Option<(String, usize)> {
    let mut j = token(code, i, "#")?;
    for lit in ["[", "cfg", "(", "test", ")", "]"] {
        j = token(code, j, lit)?;
    }
    let public = || {
        let mut k = i_after(code, j, "pub")?;
        if get(code, k) == Some('(') {
            k += code.get(k..)?.iter().position(|c| *c == ')')? + 1;
        }
        let spaced = spaces(code, k);
        (spaced > k).then_some(spaced)
    };
    let (name, end) = public()
        .and_then(|k| mod_named(code, k))
        .or_else(|| mod_named(code, j))?;
    (get(code, end) == Some(';')).then_some((name, end + 1))
}

fn i_after(code: &[char], i: usize, lit: &str) -> Option<usize> {
    at(code, i, lit).then(|| i + lit.chars().count())
}

/// Each inline `mod <name> {`: its name, where it starts, and where it ends.
fn inline_mods(code: &[char]) -> Vec<(String, usize, usize)> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < code.len() {
        if !is_ascii_word(i.checked_sub(1).and_then(|p| get(code, p)))
            && let Some((name, end)) = mod_named(code, i)
            && get(code, end) == Some('{')
        {
            found.push((name, i, item_end(code, i)));
            i = end + 1;
        } else {
            i += 1;
        }
    }
    found
}

/// The files among `sources`, each Rust file's text by its path, that hold a module compiled only
/// under test: one declared out of line by a bare `#[cfg(test)] mod name;`, directly on the
/// declaration, and every module inside it. A declaration inside an inline `mod outer { … }` names
/// `outer/name.rs`. A declaration with any other outer attribute, such as a `#[path]` that moves
/// its file, is left alone.
#[must_use]
pub fn test_module_files(sources: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (file, source) in sources {
        // A bin, example or fuzz target's root holds its modules beside it, not in a folder named
        // for it, so a test module declared there is read as product code, never the reverse.
        let root = ["lib.rs", "main.rs", "mod.rs"]
            .iter()
            .any(|name| file == name || file.ends_with(&format!("/{name}")));
        let dir = if root {
            file.rfind('/').map_or(String::new(), |slash| {
                file.get(..=slash).unwrap_or_default().to_owned()
            })
        } else {
            format!("{}/", file.strip_suffix(".rs").unwrap_or(file))
        };
        let code: Vec<char> = rust_code(source).chars().collect();
        let inline = inline_mods(&code);
        let mut i = 0;
        while i < code.len() {
            let Some((name, end)) = declared_at(&code, i) else {
                i += 1;
                continue;
            };
            let declared = i;
            i = end;
            if outer_attribute_before(&code, declared) {
                continue;
            }
            let mut held = dir.clone();
            for (outer, ..) in inline
                .iter()
                .filter(|(_, start, end)| *start < declared && declared < *end)
            {
                held.push_str(outer);
                held.push('/');
            }
            held.push_str(&name);
            for path in sources.keys() {
                if *path == format!("{held}.rs") || path.starts_with(&format!("{held}/")) {
                    out.insert(path.clone());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empties_comments_and_literals_and_keeps_each_line_where_it_was() {
        let source = "let a = \"x // y\"; // gone\n/* one\ntwo */ let b = r#\"a \" b\"#;\nlet c = '\"'; let d: &'static str = br\"z\"suffix;\n";
        assert_eq!(
            rust_code(source),
            "let a = \"\"; \n \n let b = \"\";\nlet c = ' '; let d: &'static str = b\"\"suffix;\n"
        );
    }

    #[test]
    fn drops_a_shebang_line_but_reads_an_inner_attribute() {
        assert_eq!(
            [
                rust_code("#!/usr/bin/env x\nfn a() {}"),
                rust_code("#![allow(x)]\nfn a() {}")
            ],
            ["\nfn a() {}", "#![allow(x)]\nfn a() {}"]
        );
    }

    #[test]
    fn empties_a_char_literal_whatever_its_char_so_no_quote_after_it_opens_a_string() {
        let source = [
            r#"let a = vec!{'😀','"', close(1), '"'};"#,
            r#"assert!{['𝔸','"'] != [close(2), '"'], "{}"};"#,
            r#"m!{'😀''"' close(3) '"'};"#,
            r#"let c = ['é', b'x', b'"', b'\'', '"']; close(4);"#,
            r#"let d = ['\'', '\\', '\u{1F600}', '\x41', '\n', '"']; close(5);"#,
            "fn f<'a,'b>(x: &'a str, y: &'static str, z: &'r#a u8) { 'outer: loop { break 'outer; } close(6); }",
            "let e = (\"q\\\"t\", b\"\\\"\", c\"x\", r\"a\\\", r#\"a\"b\"#, br##\"x\"#\"##, cr\"y\"); close(7);",
        ]
        .join("\n");
        assert_eq!(
            rust_code(&source).split('\n').collect::<Vec<_>>(),
            [
                "let a = vec!{' ',' ', close(1), ' '};",
                r#"assert!{[' ',' '] != [close(2), ' '], ""};"#,
                "m!{' '' ' close(3) ' '};",
                "let c = [' ', b' ', b' ', b' ', ' ']; close(4);",
                "let d = [' ', ' ', ' ', ' ', ' ', ' ']; close(5);",
                "fn f<'a,'b>(x: &'a str, y: &'static str, z: &'r#a u8) { 'outer: loop { break 'outer; } close(6); }",
                r#"let e = ("", b"", c"", "", "", b"", c""); close(7);"#,
            ]
        );
    }

    #[test]
    fn starts_a_raw_string_only_where_a_token_starts_never_in_a_lifetime_a_suffix_or_an_identifier()
    {
        let cases = [
            (r#"'r"\" ""#, r#"'r"""#),
            (r#"'br"\" ""#, r#"'br"""#),
            (r#"'cr"\" ""#, r#"'cr"""#),
            (r#"'r#r"\" ""#, r#"'r#r"""#),
            (r#"'ér"\" ""#, r#"'ér"""#),
            (r#"'a'r"\" ""#, r#"' 'r"""#),
            (r#"b'a'r"\" ""#, r#"b' 'r"""#),
            (r#""a"r"\" ""#, r#"""r"""#),
            (r#"b"a"r"\" ""#, r#"b""r"""#),
            (r#"c"a"r"\" ""#, r#"c""r"""#),
            (r#"r"a"r"\" ""#, r#"""r"""#),
            (r##"r#"a"#r"\" ""##, r#"""r"""#),
            (r#""a"ér"\" ""#, r#"""ér"""#),
            (r#"r#r"\" ""#, r#"r#r"""#),
            (r#"1r"\" ""#, r#"1r"""#),
            (r#"0xbr"\" ""#, r#"0xbr"""#),
            ("'r: loop", "'r: loop"),
            ("'r#a", "'r#a"),
            (r##"r#"a"b"#"##, r#""""#),
            ("br##\"x\"#\"##", r#"b"""#),
            (r#"cr"y""#, r#"c"""#),
        ];
        let line = |body: &str, n: usize| format!("m!({body}); close({n});");
        let source: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (form, _))| line(form, n))
            .collect();
        let want: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (_, code))| line(code, n))
            .collect();
        assert_eq!(
            rust_code(&source.join("\n"))
                .split('\n')
                .collect::<Vec<_>>(),
            want
        );
    }

    #[test]
    fn drops_a_first_line_rustc_reads_as_a_shebang_and_keeps_one_it_reads_as_an_inner_attribute() {
        let cases = [
            // Stripped.
            ("#!/** x */[] \"", ""),
            ("#!/usr/bin/env run-cargo-script", ""),
            ("#!", ""),
            ("#! /// d\n[a]", "\n[a]"),
            ("#! //! d\n[a]", "\n[a]"),
            ("#!/*! d */[a]", ""),
            ("#! /* unterminated", ""),
            ("#!\u{a0}[a]", ""),
            ("#!\u{3000}[a]", ""),
            ("#!x\r", "\r"),
            ("\u{feff}#!/** x */[] \"", ""),
            // Kept.
            ("#![a]", "#![a]"),
            ("#! [a]", "#! [a]"),
            ("#!\n[a]", "#!\n[a]"),
            ("#! /* c */ [a]", "#!   [a]"),
            ("#! // c\n[a]", "#! \n[a]"),
            ("#! //// c\n[a]", "#! \n[a]"),
            ("#!/**/[a]", "#! [a]"),
            ("#!/***/[a]", "#! [a]"),
            ("#!/* /** */ */[a]", "#! [a]"),
            ("#!\u{200e}[a]", "#!\u{200e}[a]"),
            ("#!\u{85}[a]", "#!\u{85}[a]"),
            ("\u{feff}#![a]", "#![a]"),
            (" #!/** x */[]", " #! []"),
            ("\n#!/** x */[]", "\n#! []"),
        ];
        let got: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (form, _))| rust_code(&format!("{form}\nclose({n});")))
            .collect();
        let want: Vec<String> = cases
            .iter()
            .enumerate()
            .map(|(n, (_, code))| format!("{code}\nclose({n});"))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn ends_an_item_at_its_body_or_its_semicolon() {
        let code: Vec<char> = "mod a { fn b() { } } mod c; struct D([u8; 2]);"
            .chars()
            .collect();
        assert_eq!(
            [item_end(&code, 0), item_end(&code, 21), item_end(&code, 28)],
            [20, 27, 46]
        );
    }
}
