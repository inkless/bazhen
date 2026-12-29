//! The marks an agent writes in a web page to have a person decide something: `data-decision` on an
//! element, with the question, then `data-option` on one for each answer. They are found as a browser
//! finds them, in the order its document has them. What they may say is the caller's to check.

mod tree;

use std::time::{Duration, Instant};

use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tokenizer::TokenizerOpts;
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ParseOpts, parse_document};

use crate::tree::Tree;

/// The marks of one page, in the document's order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks {
    /// The first of them, as many as were asked for.
    pub decisions: Vec<Marked>,
    /// How many there are in all.
    pub many: usize,
    /// How many answers stand before the first question, so belong to none.
    pub strays: usize,
}

/// One `data-decision`, with each `data-option` up to the next one, as they are written.
#[derive(Clone, PartialEq, Eq)]
pub struct Marked {
    pub question: String,
    /// The first of them, as many as were asked for.
    pub options: Vec<String>,
    /// How many there are in all.
    pub offers: usize,
}

/// How many of a page's marks are given with their words: the others are only counted.
#[derive(Debug, Clone, Copy)]
pub struct Most {
    pub decisions: usize,
    /// Of each decision.
    pub options: usize,
}

/// How long the words are, never what they say.
impl std::fmt::Debug for Marked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let options: Vec<usize> = self.options.iter().map(String::len).collect();
        f.debug_struct("Marked")
            .field("question", &self.question.len())
            .field("options", &options)
            .field("offers", &self.offers)
            .finish()
    }
}

/// Why a page wasn't read to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unread {
    #[error("the page nests its elements more than {DEEPEST} deep")]
    TooDeep,
    #[error("the page has more than {MOST_ELEMENTS} elements")]
    TooMany,
    #[error("a data-decision or data-option of the page is over {LONGEST} bytes")]
    TooLong,
    #[error("the page takes too long to read")]
    TooSlow,
}

/// How deep elements may be nested: past this, browsers no longer nest them.
pub const DEEPEST: usize = 512;
pub const MOST_ELEMENTS: usize = 200_000;
/// The most bytes one mark may have: far more than anybody reads as one question.
pub const LONGEST: usize = 4096;

/// The time a page has to be read in.
#[derive(Debug, Clone, Copy)]
struct Time {
    began: Instant,
    within: Duration,
}

impl Time {
    fn is_up(self) -> bool {
        self.began.elapsed() > self.within
    }
}

/// How much of a page is read between two looks at the time and at what it has made so far: little
/// enough that what one piece can make, however it is written, is soon done.
const PIECE: usize = 1024;

/// The marks of the page `html`, read for no longer than `within`, the first `most` with their words.
///
/// # Errors
///
/// Why it was given up: a page may be built to take a reader's time or memory.
pub fn marks(html: &str, within: Duration, most: Most) -> Result<Marks, Unread> {
    let time = Time {
        began: Instant::now(),
        within,
    };
    // As the app shows a page: it runs no script, so what a `<noscript>` holds is part of it.
    let tree_builder = TreeBuilderOpts {
        scripting_enabled: false,
        ..TreeBuilderOpts::default()
    };
    // The parser would take a byte-order mark off the start of each piece, not of the page alone.
    let tokenizer = TokenizerOpts {
        discard_bom: false,
        ..TokenizerOpts::default()
    };
    let opts = ParseOpts {
        tokenizer,
        tree_builder,
    };
    let mut parser = parse_document(Tree::new(most, time), opts);
    let mut rest = html.strip_prefix('\u{feff}').unwrap_or(html);
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(rest.floor_char_boundary(PIECE));
        parser.process(StrTendril::from(piece));
        if let Some(unread) = parser.tokenizer.sink.sink.unread() {
            return Err(unread);
        }
        if time.is_up() {
            return Err(Unread::TooSlow);
        }
        rest = after;
    }
    parser.finish()
}
