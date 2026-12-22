//! Prints how many cells the engine gives each character, as `{ "<file>": "<text>" }`, for
//! `cargo xtask schema` to write into `packages/protocol/widths/`. `cells.json` holds the ranges
//! that take no cell and those that take two, any other character taking one: the web client
//! measures with it. `sequences.json` holds the cursor each of a few streams leaves, which a
//! width a character can't say.
//!
//! Each is measured by asking the engine where its cursor is, not read from `unicode-width`: the
//! engine places a character that crate calls three cells wide in two.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::ExitCode;

use bazhen_holder_engine::{Engine, HistoryRows, Size};
use serde::Serialize;

const COLS: u16 = 80;
const SIZE: Size = Size {
    cols: COLS,
    rows: 24,
};

const SEQUENCES: &[(&str, &str)] = &[
    ("an emoji newer than Unicode 11", "🫠"),
    (
        "a heart with an emoji variation selector",
        "\u{2764}\u{fe0f}",
    ),
    (
        "a family joined by zero-width joiners",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    ),
    ("a thumb with a skin tone", "\u{1f44d}\u{1f3ff}"),
    ("a flag", "\u{1f1eb}\u{1f1f7}"),
    ("a keycap", "1\u{fe0f}\u{20e3}"),
    ("a syllable of Hangul jamo", "\u{1112}\u{1161}\u{11ab}"),
    ("a syllable of extended jamo", "\u{1100}\u{d7b0}\u{d7cb}"),
    ("a soft hyphen", "a\u{ad}b"),
    ("two combining marks", "e\u{301}\u{323}x"),
    ("a combining mark on a wide character", "你\u{301}x"),
    ("a combining mark after a colour", "e\x1b[31m\u{301}x"),
    (
        "a combining mark after a colour, on a wide character",
        "你\x1b[31m\u{301}x",
    ),
    (
        "a variation selector after a colour",
        "\u{2764}\x1b[31m\u{fe0f}x",
    ),
    (
        "two combining marks, a colour between",
        "e\u{301}\x1b[31m\u{323}x",
    ),
    (
        "a combining mark after a cursor move",
        "ab\x1b[1;2H\u{301}x",
    ),
    ("a combining mark at column 0", "\u{301}"),
    ("a repeat after a combining mark", "e\u{301}\x1b[3b"),
    (
        "a repeat after a combining mark after a cursor move",
        "ab\x1b[1;2H\u{301}\x1b[3b",
    ),
    ("a repeat after a wide character", "你\x1b[3b"),
];

/// Two streams whose last character is at the row's end: a wide one with one cell left, and a
/// combining mark with the cursor waiting to wrap.
fn at_the_edge() -> [(&'static str, String); 2] {
    let short = "x".repeat(usize::from(COLS) - 1);
    [
        ("a wide character with one cell left", format!("{short}🫠")),
        (
            "a combining mark on a full row",
            format!("{short}e\x1b[31m\u{301}x"),
        ),
    ]
}

#[derive(Serialize)]
struct Cells {
    zero: Vec<[u32; 2]>,
    two: Vec<[u32; 2]>,
}

/// The cursor after a stream, from 0, on a screen of 80 columns.
#[derive(Serialize)]
struct Sequence<'a> {
    name: &'a str,
    text: &'a str,
    column: u32,
    row: u32,
}

/// The cursor's column and row, from 0, as the engine answers a program that asks.
fn cursor(engine: &mut Engine) -> Result<(u32, u32), String> {
    engine.take_replies();
    engine.advance(b"\x1b[6n");
    let reply = engine.take_replies();
    std::str::from_utf8(&reply)
        .ok()
        .and_then(|reply| {
            reply
                .strip_prefix("\x1b[")?
                .strip_suffix('R')?
                .split_once(';')
        })
        .and_then(|(row, column)| {
            Some((
                column.parse::<u32>().ok()?.checked_sub(1)?,
                row.parse::<u32>().ok()?.checked_sub(1)?,
            ))
        })
        .ok_or_else(|| format!("the engine answered a cursor query with {reply:?}"))
}

/// Adds `code` to `ranges`, given in order.
fn add(ranges: &mut Vec<[u32; 2]>, code: u32) {
    match ranges.last_mut() {
        Some([_, last]) if *last + 1 == code => *last = code,
        _ => ranges.push([code, code]),
    }
}

/// Every character but the controls, which a terminal acts on and never measures, each after a
/// letter, so that one with no cell of its own has a cell to go on.
fn cells() -> Result<Cells, String> {
    let mut engine = Engine::new(SIZE, HistoryRows(0));
    let mut cells = Cells {
        zero: Vec::new(),
        two: Vec::new(),
    };
    for c in ('\0'..=char::MAX).filter(|c| !c.is_control()) {
        engine.advance(format!("\r\x1b[Ka{c}").as_bytes());
        let code = u32::from(c);
        match cursor(&mut engine)? {
            (1, 0) => add(&mut cells.zero, code),
            (2, 0) => {}
            (3, 0) => add(&mut cells.two, code),
            at => return Err(format!("U+{code:04X} left the cursor at {at:?}")),
        }
    }
    Ok(cells)
}

fn sequence<'a>(name: &'a str, text: &'a str) -> Result<Sequence<'a>, String> {
    let mut engine = Engine::new(SIZE, HistoryRows(0));
    engine.advance(text.as_bytes());
    let (column, row) = cursor(&mut engine)?;
    Ok(Sequence {
        name,
        text,
        column,
        row,
    })
}

fn files() -> Result<String, String> {
    let edge = at_the_edge();
    let sequences = SEQUENCES
        .iter()
        .copied()
        .chain(edge.iter().map(|(name, text)| (*name, text.as_str())))
        .map(|(name, text)| sequence(name, text))
        .collect::<Result<Vec<_>, _>>()?;
    let compact = serde_json::to_string(&cells()?).map_err(|e| e.to_string())?;
    let pretty = serde_json::to_string_pretty(&sequences).map_err(|e| e.to_string())?;
    let files = BTreeMap::from([
        ("cells.json", compact + "\n"),
        ("sequences.json", pretty + "\n"),
    ]);
    serde_json::to_string(&files).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let written = files().and_then(|text| {
        std::io::stdout()
            .lock()
            .write_all((text + "\n").as_bytes())
            .map_err(|e| e.to_string())
    });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "emit_widths: {error}");
            ExitCode::FAILURE
        }
    }
}
