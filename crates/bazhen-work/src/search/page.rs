//! What a page says to its reader, line by line: a web page without its tags, scripts, styles and the
//! pictures written into it, and notes without their marks, a paragraph on one line.

use std::path::Path;

/// A page's words.
#[derive(Default)]
pub(crate) struct Page {
    /// Its lines, none empty.
    pub text: String,
    /// Which of them are headings, from 0, in order.
    pub headings: Vec<usize>,
    /// What it calls itself: its first heading of the top rank, or else its title.
    pub title: Option<String>,
}

/// What a file is, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Web,
    Notes,
    /// Text without marks.
    Plain,
    Picture,
    /// Anything else, as a script or data. One of those can hold the words of a hundred pages, which
    /// it would then be found for in their place.
    Other,
}

impl Form {
    pub(crate) fn of(path: &str) -> Self {
        let end = Path::new(path)
            .extension()
            .and_then(|end| end.to_str())
            .map(str::to_ascii_lowercase);
        match end.as_deref() {
            Some("html" | "htm") => Self::Web,
            Some("md" | "markdown") => Self::Notes,
            Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "svg" | "bmp" | "ico") => {
                Self::Picture
            }
            Some("txt" | "text") => Self::Plain,
            _ => Self::Other,
        }
    }

    /// Whether a person reads it for what it says, so that the words are looked for in it.
    pub(crate) const fn is_read(self) -> bool {
        matches!(self, Self::Web | Self::Notes | Self::Plain)
    }

    /// Whether `text`, a file of this form, folded, can have the words `asked` for in its page. A web
    /// page may spell them out otherwise, so it isn't known of one before its page is made. Notes that
    /// set a mark within a word aren't found by that word.
    pub(crate) fn may_have(self, text: &str, asked: &super::words::Asked) -> bool {
        self == Self::Web || asked.may_be_in(&super::words::folded(text))
    }

    /// What `text`, a file of this form, says.
    pub(crate) fn page(self, text: &str) -> Page {
        match self {
            Self::Web => web(text),
            Self::Notes => notes(text),
            Self::Plain | Self::Picture | Self::Other => plain(text),
        }
    }
}

/// A page as it is written.
#[derive(Default)]
struct Writing {
    page: Page,
    lines: usize,
    /// Where the line being written starts.
    start: usize,
}

impl Writing {
    fn is_empty(&self) -> bool {
        self.page.text.len() == self.start
    }

    /// Ends the line being written, a heading where `heading` says so, and answers whether it held
    /// anything.
    fn end(&mut self, heading: bool) -> bool {
        let line = self.page.text.trim_end().len().max(self.start);
        self.page.text.truncate(line);
        if self.is_empty() {
            return false;
        }
        if heading {
            self.page.headings.push(self.lines);
        }
        self.page.text.push('\n');
        self.start = self.page.text.len();
        self.lines += 1;
        true
    }

    fn line(&self) -> &str {
        self.page.text.get(self.start..).unwrap_or_default()
    }

    /// Writes `words`, each run of spaces as one, and none at the start of a line.
    fn words(&mut self, words: &str) {
        for part in words.split_inclusive(char::is_whitespace) {
            let word = part.trim_end();
            self.page.text.push_str(word);
            if word.len() < part.len() && !self.is_empty() && !self.line().ends_with(' ') {
                self.page.text.push(' ');
            }
        }
    }
}

fn plain(text: &str) -> Page {
    let mut to = Writing::default();
    for line in text.lines() {
        to.words(line);
        to.end(false);
    }
    to.page
}

fn notes(text: &str) -> Page {
    let mut to = Writing::default();
    let (mut code, mut heading) = (false, false);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            to.end(heading);
            (code, heading) = (!code, false);
            continue;
        }
        let rank = line.bytes().take_while(|byte| *byte == b'#').count();
        let is_heading = !code
            && (1..=6).contains(&rank)
            && line
                .get(rank..)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace));
        // A paragraph goes on until what starts a line of its own.
        if code || heading || line.is_empty() || is_heading || starts_a_line(line) {
            to.end(heading);
        } else if !to.is_empty() {
            to.words(" ");
        }
        heading = is_heading;
        if is_heading {
            unmarked(line.get(rank..).unwrap_or_default().trim_start(), &mut to);
            if rank == 1 && to.page.title.is_none() && !to.is_empty() {
                to.page.title = Some(to.line().trim_end().to_owned());
            }
        } else if code {
            to.words(line);
        } else {
            unmarked(line, &mut to);
        }
    }
    to.end(heading);
    to.page
}

/// Whether `line` of some notes starts a list's item, a quote or a table's row.
fn starts_a_line(line: &str) -> bool {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with(['|', '>'])
        || ["- ", "* ", "+ "].iter().any(|item| line.starts_with(item))
        || (rest.len() < line.len() && [". ", ") "].iter().any(|item| rest.starts_with(item)))
}

/// Writes `line` of some notes without the marks of bold words, code and links.
fn unmarked(line: &str, to: &mut Writing) {
    // Found once, or a long line of brackets would be gone through anew for each.
    let from_end = |mark: &str| line.rfind(mark).map_or(0, |at| line.len() - at);
    let (last_link, last_close) = (from_end("]("), from_end(")"));
    let mut rest = line;
    while let Some(at) = rest.find(['*', '`', '[', ']']) {
        let (before, from) = rest.split_at(at);
        to.words(before);
        let past_address = || {
            let address = from.strip_prefix("](")?;
            (last_close > 0 && address.len() >= last_close).then(|| after(address, ")"))
        };
        rest = if let Some(after) = past_address() {
            after
        } else if let Some(after) = from.strip_prefix("**").or_else(|| from.strip_prefix('`')) {
            after
        } else if from.starts_with('[') && from.len() > last_link && last_link > 0 {
            from.get(1..).unwrap_or_default()
        } else {
            let (mark, after) = from.split_at(1);
            to.words(mark);
            after
        };
    }
    to.words(rest);
}

/// The elements whose words are none of the page's.
const UNSAID: [&str; 4] = ["script", "style", "svg", "template"];

/// The elements that lie within a line. Any other ends the one before it.
const WITHIN: [&str; 29] = [
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font", "i", "img",
    "ins", "kbd", "label", "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup",
    "time", "u", "var",
];

fn web(text: &str) -> Page {
    let mut to = Writing::default();
    let mut rest = text;
    // Whether a heading's words come next, and of which rank.
    let mut heading: Option<u8> = None;
    let mut quotes_close = true;
    let mut preformatted = false;
    let mut called = None;
    while let Some(at) = rest.find('<') {
        let (before, from) = rest.split_at(at);
        said(before, preformatted, heading.is_some(), &mut to);
        if let Some(note) = from.strip_prefix("<!--") {
            rest = after(note, "-->");
            continue;
        }
        let tag = from.get(1..).unwrap_or_default();
        let (closes, named) = tag
            .strip_prefix('/')
            .map_or((false, tag), |named| (true, named));
        if !named.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?') {
            to.words("<");
            rest = tag;
            continue;
        }
        let name = named
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        rest = tag_end(named, &mut quotes_close);
        if UNSAID.contains(&name.as_str()) && !closes {
            rest = past_element(rest, &name).1;
            continue;
        }
        if name == "title" && !closes {
            let (words, past) = past_element(rest, &name);
            rest = past;
            let mut title = Writing::default();
            said(words, false, false, &mut title);
            called = called.or_else(|| Some(title.line().trim_end().to_owned()));
            continue;
        }
        if WITHIN.contains(&name.as_str()) {
            continue;
        }
        if matches!(name.as_str(), "td" | "th") {
            if !closes && !to.is_empty() {
                to.words(" · ");
            }
            continue;
        }
        let line = heading.is_some().then(|| to.line().trim_end().to_owned());
        if to.end(heading.is_some()) {
            if heading == Some(1) && to.page.title.is_none() {
                to.page.title = line;
            }
            heading = None;
        }
        match name.as_bytes() {
            [b'h', rank @ b'1'..=b'6'] => heading = (!closes).then_some(rank - b'0'),
            b"pre" => preformatted = !closes,
            _ => {}
        }
    }
    said(rest, preformatted, heading.is_some(), &mut to);
    to.end(heading.is_some());
    to.page.title = to.page.title.or(called).filter(|title| !title.is_empty());
    to.page
}

/// What follows `end` in `text`; nothing where it isn't there.
fn after<'a>(text: &'a str, end: &str) -> &'a str {
    text.split_once(end).map_or("", |(_, rest)| rest)
}

/// What follows a tag, `tag` being what follows its `<`. A `>` in a quoted attribute doesn't end it,
/// unless a quote before was never closed, as then none can be told to be.
fn tag_end<'a>(tag: &'a str, quotes_close: &mut bool) -> &'a str {
    let mut rest = tag;
    while *quotes_close {
        let Some(at) = rest.find(['>', '"', '\'']) else {
            break;
        };
        let (_, from) = rest.split_at(at);
        let past = from.get(1..).unwrap_or_default();
        if from.starts_with('>') {
            return past;
        }
        let quote = if from.starts_with('"') { '"' } else { '\'' };
        match past.split_once(quote) {
            Some((_, closed)) => rest = closed,
            None => *quotes_close = false,
        }
    }
    after(tag, ">")
}

/// What is in the element `name`, whose tag `text` follows, and what follows it.
fn past_element<'a>(text: &'a str, name: &str) -> (&'a str, &'a str) {
    let mut from = 0;
    while let Some(at) = text.get(from..).and_then(|rest| rest.find("</")) {
        let end = from + at;
        let named = end + 2..end + 2 + name.len();
        if text
            .get(named.clone())
            .is_some_and(|other| other.eq_ignore_ascii_case(name))
        {
            let past = text.get(named.end..).unwrap_or_default();
            return (text.get(..end).unwrap_or_default(), after(past, ">"));
        }
        from = end + 2;
    }
    (text, "")
}

/// Writes `text`, what lies between two tags, with the characters it spells out.
fn said(text: &str, preformatted: bool, heading: bool, to: &mut Writing) {
    if preformatted && let Some((first, rest)) = text.split_once('\n') {
        spelled(first, to);
        to.end(heading);
        for line in rest.split_inclusive('\n') {
            spelled(line, to);
            if line.ends_with('\n') {
                to.end(heading);
            }
        }
        return;
    }
    spelled(text, to);
}

/// The characters web pages most often spell out by name.
const NAMED: [(&str, &str); 19] = [
    ("amp", "&"),
    ("apos", "'"),
    ("copy", "©"),
    ("gt", ">"),
    ("hellip", "…"),
    ("larr", "←"),
    ("ldquo", "“"),
    ("lsquo", "‘"),
    ("lt", "<"),
    ("mdash", "—"),
    ("middot", "·"),
    ("minus", "−"),
    ("nbsp", " "),
    ("ndash", "–"),
    ("quot", "\""),
    ("rarr", "→"),
    ("rdquo", "”"),
    ("rsquo", "’"),
    ("times", "×"),
];

fn spelled(text: &str, to: &mut Writing) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        let (before, from) = rest.split_at(at);
        to.words(before);
        let name = from
            .get(1..)
            .unwrap_or_default()
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '#')
            .next()
            .unwrap_or_default();
        let past = from.get(1 + name.len()..).unwrap_or_default();
        if let (Some(character), Some(past)) = (character(name), past.strip_prefix(';')) {
            to.words(&character);
            rest = past;
        } else {
            to.words("&");
            rest = from.get(1..).unwrap_or_default();
        }
    }
    to.words(rest);
}

/// The character a web page spells out as `name`.
fn character(name: &str) -> Option<String> {
    let Some(number) = name.strip_prefix('#') else {
        return NAMED
            .iter()
            .find(|(named, _)| *named == name)
            .map(|(_, character)| (*character).to_owned());
    };
    let number = number.strip_prefix(['x', 'X']).map_or_else(
        || number.parse().ok(),
        |hex| u32::from_str_radix(hex, 16).ok(),
    )?;
    char::from_u32(number).map(String::from)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A page's lines, each heading with a `#` before it.
    fn lines(page: &Page) -> Vec<String> {
        let lines = page.text.lines().enumerate();
        lines
            .map(|(at, line)| {
                let mark = if page.headings.contains(&at) {
                    "# "
                } else {
                    ""
                };
                format!("{mark}{line}")
            })
            .collect()
    }

    #[test]
    fn a_web_page_says_its_words_without_tags_scripts_styles_and_pictures() {
        let page = Form::Web.page(
            "<!doctype html><html><head><title>Sync  options</title>
             <style>.reload { color: red }</style><script>if (a < b) reload()</script></head>
             <body><!-- a reload > button --><h1 class='x'>The <em>sync</em>\n options</h1>
             <p>A <b>re</b>load &amp; a but&#116;on&nbsp;&#x2014; done<br>Next</p>
             <img alt=\"a > b\" src='data:image/png;base64,AAAA'>
             <svg><text>drawn</text></svg><h2>Cost</h2><table><tr><td>one</td><td>2 < 3</td></tr>
             </table><pre>let a\n  let b</pre>",
        );
        assert_eq!(
            lines(&page),
            [
                "# The sync options",
                "A reload & a button — done",
                "Next",
                "# Cost",
                "one · 2 < 3",
                "let a",
                "let b",
            ]
        );
        assert_eq!(page.title.as_deref(), Some("The sync options"));
    }

    #[test]
    fn a_web_page_left_open_still_says_what_it_can() {
        for (text, says) in [
            ("<p>one<script>two", &["one"][..]),
            ("<p>one<!-- two", &["one"]),
            ("<p title=\"never closed>one</p><p>two</p>", &["one", "two"]),
            ("one <", &["one <"]),
            ("a &unknown; b &amp c", &["a &unknown; b &amp c"]),
            ("<h2>one<p>two", &["# one", "two"]),
        ] {
            assert_eq!(lines(&Form::Web.page(text)), says, "{text}");
        }
        let titled = Form::Web.page("<title>Only here</title><h2>Second</h2>");
        assert_eq!(titled.title.as_deref(), Some("Only here"));
    }

    #[test]
    fn notes_say_a_paragraph_on_one_line_without_their_marks() {
        let page = Form::Notes.page(
            "# The **plan**\nWe `reload`\nthe [button](https://a.b/c) now.\n\n- one\n  goes on\n- two\n\
             1. three\n> four\n| a | b |\n#not a heading\n```sh\n# a comment\n\nrun [x](y)\n```\n\
             ### Later ###\nend [x] *y*",
        );
        assert_eq!(
            lines(&page),
            [
                "# The plan",
                "We reload the button now.",
                "- one goes on",
                "- two",
                "1. three",
                "> four",
                "| a | b | #not a heading",
                "# a comment",
                "run [x](y)",
                "# Later ###",
                "end [x] *y*",
            ]
        );
        assert_eq!(page.headings, [0, 9]);
        assert_eq!(page.title.as_deref(), Some("The plan"));
        let unsaid = Form::Notes.page("# `\n\n# Said");
        assert_eq!(unsaid.title.as_deref(), Some("Said"));
    }

    #[test]
    fn tells_what_a_file_is_by_its_name_and_reads_what_a_person_does() {
        let forms = ["a.HTML", "b/plan.md", "c.txt", "d.png", "e.js", "f"].map(Form::of);
        assert_eq!(
            forms,
            [
                Form::Web,
                Form::Notes,
                Form::Plain,
                Form::Picture,
                Form::Other,
                Form::Other
            ]
        );
        assert_eq!(
            forms.map(Form::is_read),
            [true, true, true, false, false, false]
        );
    }

    /// Text dense in what the readers look for.
    fn marked() -> impl Strategy<Value = String> {
        let bit = prop_oneof![
            Just("<"),
            Just(">"),
            Just("</"),
            Just("\""),
            Just("'"),
            Just("&"),
            Just(";"),
            Just("#"),
            Just("# "),
            Just("\n"),
            Just("```"),
            Just("`"),
            Just("**"),
            Just("["),
            Just("]("),
            Just(")"),
            Just("<h1>"),
            Just("</h1>"),
            Just("<script>"),
            Just("</script>"),
            Just("<!--"),
            Just("-->"),
            Just("<title>"),
            Just("<pre>"),
            Just("&#x41;"),
            Just("é"),
            Just("搜"),
            Just(" "),
            Just("a"),
        ];
        proptest::collection::vec(bit, 0..60).prop_map(|bits| bits.concat())
    }

    proptest! {
        #[test]
        fn every_page_is_lines_that_say_something_and_its_headings_are_among_them(text in marked()) {
            for form in [Form::Web, Form::Notes, Form::Plain] {
                let page = form.page(&text);
                let lines: Vec<&str> = page.text.split_terminator('\n').collect();
                prop_assert!(lines.iter().all(|line| !line.is_empty() && line.trim_end() == *line));
                prop_assert!(page.headings.iter().all(|at| *at < lines.len()));
                prop_assert!(page.headings.is_sorted());
                prop_assert!(page.title.is_none_or(|title| !title.is_empty()));
            }
        }
    }
}
