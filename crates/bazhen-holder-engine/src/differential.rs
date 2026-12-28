//! The engine against a bare alacritty terminal that keeps all of its history itself, the
//! reference. Fed the same output in the same pieces, the two hold the same screen, cursor and
//! history, row for row, until a resize (see [`Engine::resize`]):
//! - With the primary screen up, the engine reflows history it gave back to alacritty rewrapped,
//!   where the reference reflows its rows as they were. From then on the two hold the same cells
//!   that draw something, in the same order, with blank cells and line breaks free. Where
//!   alacritty's own reflow may lose cells, in either, only what it can't touch is compared: a
//!   widening drops rows below the cursor when history runs short, so the cells down to the
//!   cursor's row must agree as far as both go.
//! - With the alternate screen up, the engine reflows the primary screen without its history,
//!   so the primary may differ on return: the alternate screen and cursor are compared until it
//!   ends, and nothing after.
//!
//! The reference resizes as the engine does, a narrowing in steps (see [`Engine::resize`]), so
//! the two part only where the engine's history does; that the steps keep every cell one
//! reflow keeps is a property of its own.
//!
//! Neither ever holds half a wide char without the other (see [`Capped`]).
//!
//! alacritty keeps the primary grid private while the alternate screen is up, so history is
//! compared only while the primary screen is up.

use alacritty_terminal::grid::{Dimensions, Row};
use alacritty_terminal::index::Line;
use alacritty_terminal::term::cell::Cell;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{ClearMode, Handler, Processor};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use proptest::prelude::*;

use super::*;
use crate::replies::VERSION;

mod restored;
mod tracked;

const ALL_OF_IT: usize = 1_000_000;

const VERSION_QUERY: &str = "\x1b[>q";

/// What a program that asks is told its colours are, on both sides.
const COLOURS: Colours = Colours {
    text: Rgb { r: 1, g: 2, b: 3 },
    background: Rgb { r: 4, g: 5, b: 6 },
    ansi: None,
};
/// More rows than a case makes, so the engine drops none.
const ENGINE_ROWS: usize = 20_000;

#[derive(Debug, Clone)]
enum Action {
    Text(String),
    Lines(u8),
    Sgr(u8, u8, bool),
    CrLf,
    Lf,
    Cr,
    Index,
    NextLine,
    ScrollUp(u8),
    DeleteLines(u8),
    InsertLines(u8),
    EraseDisplay(u8),
    EraseLine,
    /// `CSI Ps K`: from the cursor, to it, or the whole row.
    EraseLineIn(u8),
    EraseChars(u8),
    InsertChars(u8),
    DeleteChars(u8),
    MoveTo(u8, u8),
    Region(u8, u8),
    Reset,
    AltOn,
    AltOff,
    SyncOn,
    SyncOff,
    Query,
    /// XTVERSION, `CSI > q`.
    Version,
    /// OSC 10, 11, 4;1 or 12 asked, by `% 4`.
    ColourQuery(u8),
    /// OSC 11 or 4;1 set, by the first `% 2`, to a red of the second.
    SetColour(u8, u8),
    Repeat(u16),
    SaveCursor,
    RestoreCursor,
    TabForward(u8),
    Substitute,
    Resize(u16, u16),
    WriteHistory,
    /// HTS wherever the cursor is.
    TabStopHere,
    /// HTS at a column, from 1.
    TabStopAt(u8),
    /// TBC 0 wherever the cursor is.
    TabClearHere,
    TabClearAt(u8),
    TabClearAll,
    ShiftOut,
    ShiftIn,
    /// G0 to G3, and whether to DEC line drawing.
    Designate(u8, bool),
    /// A DEC private mode set or reset.
    Private(u16, bool),
    Keypad(bool),
    /// SM or RM: 4 is insert, 20 is new line.
    Ansi(u8, bool),
    /// DECSCUSR's parameter.
    CursorStyle(u8),
    /// OSC 50's shape.
    CursorShape(u8),
    KittyPush(u8),
    KittyPop(u8),
    /// The flags, and 1 to set, 2 to add, 3 to clear.
    KittySet(u8, u8),
    /// `CSI > Pp ; Pv m`.
    ModifyOtherKeys(u8, u8),
    SoftReset,
}

impl Action {
    fn bytes(&self) -> Option<String> {
        Some(match self {
            Self::Text(text) => text.clone(),
            Self::Lines(n) => (0..*n)
                .map(|i| "line ".to_owned() + &i.to_string() + "\r\n")
                .collect(),
            Self::Sgr(fg, bg, bold) => format!("\x1b[{};38;5;{fg};48;5;{bg}m", u8::from(*bold)),
            Self::CrLf => "\r\n".into(),
            Self::Lf => "\n".into(),
            Self::Cr => "\r".into(),
            Self::Index => "\x1bD".into(),
            Self::NextLine => "\x1bE".into(),
            Self::ScrollUp(n) => format!("\x1b[{n}S"),
            Self::DeleteLines(n) => format!("\x1b[{n}M"),
            Self::InsertLines(n) => format!("\x1b[{n}L"),
            Self::EraseDisplay(n) => format!("\x1b[{n}J"),
            Self::EraseLine => "\x1b[K".into(),
            Self::EraseLineIn(n) => format!("\x1b[{n}K"),
            Self::EraseChars(n) => format!("\x1b[{n}X"),
            Self::InsertChars(n) => format!("\x1b[{n}@"),
            Self::DeleteChars(n) => format!("\x1b[{n}P"),
            Self::MoveTo(row, col) => format!("\x1b[{row};{col}H"),
            Self::Region(top, bottom) => format!("\x1b[{top};{bottom}r"),
            Self::Reset => "\x1bc".into(),
            Self::AltOn => "\x1b[?1049h".into(),
            Self::AltOff => "\x1b[?1049l".into(),
            Self::SyncOn => "\x1b[?2026h".into(),
            Self::SyncOff => "\x1b[?2026l".into(),
            Self::Query => "\x1b[6n".into(),
            Self::Version => VERSION_QUERY.into(),
            Self::ColourQuery(which) => [
                "\x1b]10;?\x07",
                "\x1b]11;?\x1b\\",
                "\x1b]4;1;?\x07",
                "\x1b]12;?\x07",
            ][usize::from(*which % 4)]
            .into(),
            Self::SetColour(which, red) => {
                let slot = if which % 2 == 0 { "11" } else { "4;1" };
                format!("\x1b]{slot};#{red:02x}0000\x07")
            }
            Self::Repeat(n) => format!("\x1b[{n}b"),
            Self::SaveCursor => "\x1b7".into(),
            Self::RestoreCursor => "\x1b8".into(),
            Self::TabForward(n) => format!("\x1b[{n}I"),
            Self::Substitute => "\x1a".into(),
            Self::TabStopHere => "\x1bH".into(),
            Self::TabStopAt(column) => format!("\x1b[{column}G\x1bH"),
            Self::TabClearHere => "\x1b[g".into(),
            Self::TabClearAt(column) => format!("\x1b[{column}G\x1b[0g"),
            Self::TabClearAll => "\x1b[3g".into(),
            Self::ShiftOut => "\x0e".into(),
            Self::ShiftIn => "\x0f".into(),
            Self::Designate(slot, drawing) => {
                let slot = ['(', ')', '*', '+'][usize::from(*slot % 4)];
                format!("\x1b{slot}{}", if *drawing { '0' } else { 'B' })
            }
            Self::Private(mode, on) => format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' }),
            Self::Keypad(on) => (if *on { "\x1b=" } else { "\x1b>" }).into(),
            Self::Ansi(mode, on) => format!("\x1b[{mode}{}", if *on { 'h' } else { 'l' }),
            Self::CursorStyle(style) => format!("\x1b[{style} q"),
            Self::CursorShape(shape) => format!("\x1b]50;CursorShape={shape}\x07"),
            Self::KittyPush(flags) => format!("\x1b[>{flags}u"),
            Self::KittyPop(count) => format!("\x1b[<{count}u"),
            Self::KittySet(flags, how) => format!("\x1b[={flags};{how}u"),
            Self::ModifyOtherKeys(resource, value) => format!("\x1b[>{resource};{value}m"),
            Self::SoftReset => "\x1b[!p".into(),
            Self::Resize(..) | Self::WriteHistory => return None,
        })
    }
}

/// Text with no wide chars and no tabs, as typed at a prompt.
fn narrow_text() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec!["a", "bc", "def ", " ", "e\u{301}", "xyzzy"]);
    prop::collection::vec(pieces, 1..20).prop_map(|p| p.concat())
}

fn text() -> impl Strategy<Value = String> {
    let pieces = prop::sample::select(vec![
        "a", "bc", "def ", " ", "  ", "\t", "中", "文字", "😀", "e\u{301}", "xyzzy",
    ]);
    prop::collection::vec(pieces, 0..40).prop_map(|p| p.concat())
}

/// One of every action but a resize.
fn output() -> impl Strategy<Value = Action> {
    prop_oneof![
        8 => text().prop_map(Action::Text),
        3 => (0u8..40).prop_map(Action::Lines),
        2 => (any::<u8>(), any::<u8>(), any::<bool>()).prop_map(|(f, b, x)| Action::Sgr(f, b, x)),
        4 => Just(Action::CrLf),
        1 => Just(Action::Lf),
        1 => Just(Action::Cr),
        1 => Just(Action::Index),
        1 => Just(Action::NextLine),
        2 => (0u8..30).prop_map(Action::ScrollUp),
        1 => (0u8..12).prop_map(Action::DeleteLines),
        1 => (0u8..12).prop_map(Action::InsertLines),
        2 => (0u8..4).prop_map(Action::EraseDisplay),
        1 => Just(Action::EraseLine),
        1 => (0u8..3).prop_map(Action::EraseLineIn),
        1 => (0u8..8).prop_map(Action::EraseChars),
        1 => (0u8..8).prop_map(Action::InsertChars),
        1 => (0u8..8).prop_map(Action::DeleteChars),
        1 => any::<bool>().prop_map(|on| Action::Ansi(4, on)),
        2 => (0u8..14, 0u8..30).prop_map(|(r, c)| Action::MoveTo(r, c)),
        1 => (0u8..10, 0u8..14).prop_map(|(t, b)| Action::Region(t, b)),
        1 => Just(Action::Reset),
        1 => Just(Action::AltOn),
        1 => Just(Action::AltOff),
        1 => Just(Action::SyncOn),
        1 => Just(Action::SyncOff),
        1 => Just(Action::Query),
        1 => Just(Action::Version),
        1 => (0u8..4).prop_map(Action::ColourQuery),
        1 => (0u8..2, any::<u8>()).prop_map(|(which, red)| Action::SetColour(which, red)),
        1 => (0u16..200).prop_map(Action::Repeat),
        1 => Just(Action::SaveCursor),
        1 => Just(Action::RestoreCursor),
        1 => (0u8..4).prop_map(Action::TabForward),
        1 => Just(Action::Substitute),
        1 => Just(Action::WriteHistory),
    ]
}

fn output_and_resizes() -> impl Strategy<Value = Action> {
    prop_oneof![
        12 => output(),
        1 => (1u16..30, 1u16..12).prop_map(|(c, r)| Action::Resize(c, r)),
    ]
}

/// The reference: alacritty alone, with room for all the history a case makes, and the engine's
/// workarounds for alacritty's and vte's bugs and its cap on marks a cell holds, which aren't
/// what the test compares.
struct FullHistory {
    term: Term<Sink>,
    parser: Processor,
    utf8: Utf8Seam,
    replies: Sink,
    /// Not compared: [`Capped`] needs one.
    tracker: Tracker,
    /// How much of [`VERSION_QUERY`] the bytes so far end in: the reference answers XTVERSION by
    /// matching the one form the cases write, not by the engine's read-ahead.
    version_matched: usize,
    /// Its history as it was when the alternate screen came up, which alacritty then keeps
    /// private, and how wide the screen was: a resize under the alternate screen doesn't touch
    /// what either terminal serves, but text that draws the same at one width can differ in its
    /// blanks at another.
    under_alt: (String, u16),
}

impl FullHistory {
    fn new(size: Size) -> Self {
        let replies = Sink::default();
        Self {
            term: Term::new(config(ALL_OF_IT), &size, replies.clone()),
            parser: Processor::new(),
            utf8: Utf8Seam::default(),
            replies,
            tracker: Tracker::new(size.usable().cols(), size.usable().rows()),
            version_matched: 0,
            under_alt: (String::new(), size.cols),
        }
    }

    /// Feeds `bytes`, answering each XTVERSION as it ends.
    fn advance(&mut self, bytes: &[u8]) {
        let query = VERSION_QUERY.as_bytes();
        let mut rest = bytes;
        while !rest.is_empty() {
            let mut end = None;
            for (at, &byte) in rest.iter().enumerate() {
                self.version_matched = match self.version_matched {
                    matched if query.get(matched) == Some(&byte) => matched + 1,
                    _ => usize::from(byte == 0x1b),
                };
                if self.version_matched == query.len() {
                    self.version_matched = 0;
                    end = Some(at + 1);
                    break;
                }
            }
            let (piece, after) = rest.split_at(end.unwrap_or(rest.len()));
            self.advance_noting_alt(piece);
            if end.is_some() {
                self.replies.push(VERSION);
            }
            rest = after;
        }
    }

    /// Feeds `bytes`, noting history just before each `h` that may bring up the alternate
    /// screen: no other byte does.
    fn advance_noting_alt(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        while let Some(at) = rest.iter().position(|&byte| byte == b'h') {
            let (before, after) = rest.split_at(at);
            self.feed(before);
            if !self.alternate() {
                let cols = u16::try_from(self.term.grid().columns()).unwrap();
                self.under_alt = (self.history(), cols);
            }
            let (switch, after) = after.split_at(1);
            self.feed(switch);
            rest = after;
        }
        self.feed(rest);
    }

    /// Feeds `bytes`, working around vte's split chars as the engine does.
    fn feed(&mut self, bytes: &[u8]) {
        let (finish, rest) = self.utf8.finish(bytes);
        self.parser.advance(
            &mut Capped(&mut self.term, &mut self.tracker, &self.replies),
            finish,
        );
        self.parser.advance(
            &mut Capped(&mut self.term, &mut self.tracker, &self.replies),
            rest,
        );
        if !rest.is_empty() {
            self.utf8.note(rest);
        }
        self.parser.stop_sync(&mut Capped(
            &mut self.term,
            &mut self.tracker,
            &self.replies,
        ));
    }

    fn resize(&mut self, size: Size) {
        let from = self.size();
        reflow(&mut self.term, from, size.usable(), ALL_OF_IT);
        mark_widened_rows(&mut self.term);
        clear_wide_chars_cut_off(&mut self.term);
    }

    /// [`FullHistory::resize`] in one reflow, as alacritty resizes.
    fn resize_in_one(&mut self, size: Size) {
        self.term.resize(size.usable());
        mark_widened_rows(&mut self.term);
        clear_wide_chars_cut_off(&mut self.term);
    }

    fn size(&self) -> Size {
        let grid = self.term.grid();
        Size {
            cols: u16::try_from(grid.columns()).unwrap(),
            rows: u16::try_from(grid.screen_lines()).unwrap(),
        }
    }

    fn history(&self) -> String {
        let mut out = String::new();
        write_scrollback(self.term.grid(), &mut Lines::new(&mut out));
        out
    }

    /// Every row, history and screen, as wide as the grid.
    fn rows(&self) -> Vec<Cells> {
        let grid = self.term.grid();
        let scrolled = grid.history_size();
        (0..scrolled + grid.screen_lines())
            .map(|n| cells(&grid[scrollback_line(scrolled, n)], grid.columns()))
            .collect()
    }

    fn alternate(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }
}

/// A row's cells, as wide as the grid: alacritty can leave a row short after a reflow, and
/// `Row` has no equality. A cell reads as the encoder writes it: the mark alacritty leaves where a
/// tab started as a space, and a space drawn in nothing but a foreground colour as a blank.
type Cells = Vec<Cell>;

fn cells(row: &Row<Cell>, cols: usize) -> Cells {
    let mut cells: Cells = row
        .into_iter()
        .map(|cell| {
            let mut cell = cell.clone();
            if cell.c == '\t' {
                cell.c = ' ';
            }
            if cell.c == ' ' && cell.flags.is_empty() && cell.bg == Cell::default().bg {
                cell.fg = Cell::default().fg;
            }
            cell
        })
        .collect();
    cells.resize_with(cols.max(cells.len()), Cell::default);
    cells
}

fn screen(term: &Term<Sink>) -> Vec<Cells> {
    let grid = term.grid();
    (0..grid.screen_lines())
        .map(|n| cells(&grid[scrollback_line(0, n)], grid.columns()))
        .collect()
}

/// Every row a terminal `cols` wide draws `text` in: equal for two texts that draw the same
/// rows. Text the encoder wrote is drawn by the same terminal on both sides, so the few cells it
/// writes differently from how they were drawn (a tab's mark, a space's foreground) don't count.
/// The terminal is tall enough never to scroll: a row a scroll brings in is filled with the
/// background colour of the moment, which the row it stands for may not have been.
fn drawn(text: &str, cols: u16) -> Vec<Cells> {
    let rows = u16::try_from(text.len() + 1).unwrap();
    let mut term = FullHistory::new(Size { cols, rows });
    term.advance(text.as_bytes());
    let grid = term.term.grid();
    (0..=grid.cursor.point.line.0)
        .map(|n| cells(&grid[Line(n)], grid.columns()))
        .collect()
}

/// Rows as text, for a failure to show: `|` ends a row that wraps, `.` marks a spacer, and a
/// cell drawn in anything but the default colours is followed by `'`.
fn shown(rows: &[Cells]) -> String {
    let mut out = String::new();
    for row in rows {
        for cell in row {
            out.push(if cell.flags.intersects(SPACERS) {
                '.'
            } else {
                cell.c
            });
            if cell.fg != Color::Named(NamedColor::Foreground)
                || cell.bg != Color::Named(NamedColor::Background)
            {
                out.push('\'');
            }
        }
        out.push_str(if wraps(row) { "|\n" } else { "\n" });
    }
    out
}

const SPACERS: Flags = Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER);

fn wraps(row: &Cells) -> bool {
    row.last()
        .is_some_and(|c| c.flags.contains(Flags::WRAPLINE))
}

/// History and then the screen down to row `last`, as one text.
fn history_and_screen(history: String, term: &Term<Sink>, last: usize) -> String {
    let mut out = history;
    let grid = term.grid();
    let mut lines = Lines::new(&mut out);
    for n in 0..grid.screen_lines().min(last + 1) {
        lines.grid_row(&grid[scrollback_line(0, n)]);
    }
    lines.finish();
    out
}

/// What differs between the two, if anything: screen, cursor, or, with the primary screen up,
/// history.
fn difference(engine: &Engine, full: &FullHistory) -> Option<String> {
    let (ours, theirs) = (screen(&engine.term), screen(&full.term));
    if ours != theirs {
        return Some(format!(
            "screen\nengine:\n{}reference:\n{}",
            shown(&ours),
            shown(&theirs)
        ));
    }
    let (cursor, other) = (&engine.term.grid().cursor, &full.term.grid().cursor);
    if (cursor.point, cursor.input_needs_wrap) != (other.point, other.input_needs_wrap) {
        return Some(format!(
            "cursor: {:?} against {:?}",
            cursor.point, other.point
        ));
    }
    // A reflow moves the saved cursor too, which DECRC shows.
    let (saved, other) = (
        engine.term.grid().saved_cursor.point,
        full.term.grid().saved_cursor.point,
    );
    if saved != other {
        return Some(format!("saved cursor: {saved:?} against {other:?}"));
    }
    // The one cell of history that output can still change: writing over either cell of the wide
    // char that starts the screen unmarks the spacer ending the row above, which then draws as the
    // blank it holds, in whatever pen it was given. History is compared as text, and text carries
    // no spacer, so it is compared here.
    let (ours, theirs) = (newest_spacer(&engine.term), newest_spacer(&full.term));
    if ours != theirs {
        return Some(format!(
            "newest history row's spacer: {ours:?} against {theirs:?}"
        ));
    }
    let mut history = String::new();
    engine.write_history(&mut history);
    // Under the alternate screen alacritty keeps the primary's history private, and the engine
    // serves what it was when the screen came up.
    let (theirs, cols) = if full.alternate() {
        (&full.under_alt.0, full.under_alt.1)
    } else {
        (&full.history(), engine.size.cols)
    };
    let (ours, theirs) = (drawn(&history, cols), drawn(theirs, cols));
    (ours != theirs).then(|| {
        format!(
            "history\nengine:\n{}reference:\n{}",
            shown(&ours),
            shown(&theirs)
        )
    })
}

/// The cell a wide char didn't fit in, when it ends the newest row of history.
fn newest_spacer(term: &Term<Sink>) -> Option<&Cell> {
    let grid = term.grid();
    (grid.history_size() > 0)
        .then(|| grid[Line(-1)].last())
        .flatten()
        .filter(|cell| cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER))
}

/// The cells that draw something, in order: what a resize must not lose or reorder.
fn visible(rows: &[Cells]) -> Vec<Cell> {
    drawing(rows, |cell| cell.c != ' ')
}

/// The cells that draw something, a background, or an attribute a blank shows, in order.
fn coloured(rows: &[Cells]) -> Vec<Cell> {
    drawing(rows, |cell| {
        cell.c != ' '
            || cell.bg != Cell::default().bg
            || cell.flags.intersects(encode::VISIBLE_ON_A_SPACE)
    })
}

fn drawing(rows: &[Cells], draws: fn(&Cell) -> bool) -> Vec<Cell> {
    rows.iter()
        .flatten()
        .filter(|cell| draws(cell) && !cell.flags.intersects(SPACERS))
        .map(|cell| {
            let mut cell = cell.clone();
            cell.flags.remove(Flags::WRAPLINE);
            cell
        })
        .collect()
}

/// How many cells come before the cursor in its line, across the rows it wraps over and into
/// history: `history` writes the history.
fn cursor_offset(term: &Term<Sink>, history: impl FnOnce(&mut Lines<'_>)) -> usize {
    let grid = term.grid();
    let cursor = &grid.cursor;
    let mut text = String::new();
    let mut lines = Lines::new(&mut text);
    history(&mut lines);
    for n in 0..cursor.point.line.0 {
        lines.grid_row(&grid[Line(n)]);
    }
    let line = text.rsplit("\r\n").next().unwrap_or_default();
    encode::cells(line) + cursor.point.column.0 + usize::from(cursor.input_needs_wrap)
}

fn assert_same_cursor_offset(engine: &Engine, full: &FullHistory) {
    let ours = cursor_offset(&engine.term, |lines| engine.write_lines(lines));
    let theirs = cursor_offset(&full.term, |lines| {
        write_scrollback(full.term.grid(), lines);
    });
    assert_eq!(ours, theirs, "the cursor's cells into its line");
}

/// Feeds both terminals `stream`, in pieces of the sizes `cuts` gives in turn.
fn feed(engine: &mut Engine, full: &mut FullHistory, stream: &str, cuts: &[usize]) {
    let mut rest = stream.as_bytes();
    for &cut in cuts.iter().cycle() {
        if rest.is_empty() {
            break;
        }
        let (piece, after) = rest.split_at(cut.min(rest.len()));
        engine.advance(piece);
        full.advance(piece);
        rest = after;
    }
}

/// Plays `actions` to both, checking they hold the same after each that isn't output, and
/// returns them.
fn run(size: Size, actions: &[Action], cuts: &[usize]) -> (Engine, FullHistory) {
    let mut engine = Engine::new(size, HistoryRows(ENGINE_ROWS));
    let mut full = FullHistory::new(size);
    engine.set_colours(Some(COLOURS));
    full.replies.set_colours(Some(COLOURS));
    let mut pending = String::new();
    // A resize under the alternate screen leaves the primary screen free to differ, and with it
    // everything after the alternate screen ends: the case ends there.
    let mut primary_may_differ = false;
    for action in actions {
        if primary_may_differ && matches!(action, Action::AltOff | Action::Reset) {
            return (engine, full);
        }
        if let Some(bytes) = action.bytes() {
            pending.push_str(&bytes);
            continue;
        }
        feed(&mut engine, &mut full, &pending, cuts);
        pending.clear();
        assert_same(&engine, &full);
        assert_whole_wide_chars(&engine, &full);
        match *action {
            Action::Resize(cols, rows) => {
                let size = Size { cols, rows };
                if full.alternate() {
                    engine.resize(size);
                    full.resize(size);
                    assert_whole_wide_chars(&engine, &full);
                    primary_may_differ = true;
                    continue;
                }
                let drop_below = may_drop_rows_below_the_cursor(&full.term, size);
                engine.resize(size);
                full.resize(size);
                assert_whole_wide_chars(&engine, &full);
                if difference(&engine, &full).is_some() {
                    let cursors = (&engine.term, &full.term);
                    let last = if drop_below {
                        let line = |term: &Term<Sink>| term.grid().cursor.point.line.0;
                        line(cursors.0).min(line(cursors.1))
                    } else {
                        i32::MAX
                    };
                    assert_same_visible_cells(&engine, &full, last, drop_below, visible);
                    return (engine, full);
                }
            }
            Action::WriteHistory => engine.write_history(&mut String::new()),
            _ => {}
        }
    }
    feed(&mut engine, &mut full, &pending, cuts);
    assert_same(&engine, &full);
    assert_whole_wide_chars(&engine, &full);
    assert_eq!(engine.take_replies(), full.replies.take());
    (engine, full)
}

fn assert_same(engine: &Engine, full: &FullHistory) {
    assert_eq!(engine.stats().overflows, 0, "{engine:?}");
    if let Some(difference) = difference(engine, full) {
        panic!("the engine and the reference differ in their {difference}");
    }
}

/// Holds both to keeping every wide char whole, history included.
fn assert_whole_wide_chars(engine: &Engine, full: &FullHistory) {
    assert_whole("engine", &engine.term);
    assert_whole("reference", &full.term);
}

fn assert_whole(side: &str, term: &Term<Sink>) {
    if let Some((row, column)) = half_a_wide_char(term) {
        panic!("the {side} holds half a wide char, row {row} from the oldest, column {column}");
    }
}

/// Where `term` holds a wide char without its spacer or a spacer without its char: the row, from
/// the oldest, and the column.
fn half_a_wide_char(term: &Term<Sink>) -> Option<(usize, usize)> {
    let grid = term.grid();
    let scrolled = grid.history_size();
    (0..scrolled + grid.screen_lines()).find_map(|n| {
        let cells: Vec<&Cell> = grid[scrollback_line(scrolled, n)].into_iter().collect();
        let half = |column: usize| {
            let cell = cells[column];
            if cell.flags.contains(Flags::WIDE_CHAR) {
                cells
                    .get(column + 1)
                    .is_none_or(|next| !next.flags.contains(Flags::WIDE_CHAR_SPACER))
            } else {
                cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                    && (column == 0 || !cells[column - 1].flags.contains(Flags::WIDE_CHAR))
            }
        };
        (0..cells.len())
            .find(|&column| half(column))
            .map(|column| (n, column))
    })
}

/// The bound on how far a resize may part the two: every cell that draws something, in history
/// and on the screen down to row `last`, the same and in the same order. When rows below the
/// cursor may have been dropped, `last` is the cursor's row and one side may hold more above it
/// than the other, so one side's cells need only start the other's. What follows would differ,
/// so a case ends there.
fn assert_same_visible_cells(
    engine: &Engine,
    full: &FullHistory,
    last: i32,
    cut: bool,
    kept: fn(&[Cells]) -> Vec<Cell>,
) {
    let mut history = String::new();
    engine.write_history(&mut history);
    let cols = engine.size.cols;
    let last = usize::try_from(last).unwrap_or(0);
    let ours = kept(&drawn(
        &history_and_screen(history, &engine.term, last),
        cols,
    ));
    let theirs = kept(&drawn(
        &history_and_screen(full.history(), &full.term, last),
        cols,
    ));
    let same = if cut {
        ours.starts_with(&theirs) || theirs.starts_with(&ours)
    } else {
        ours == theirs
    };
    assert!(
        same,
        "visible cells differ after a resize\nengine: {}\nreference: {}",
        text_of(&ours),
        text_of(&theirs)
    );
}

/// Each line, its rows joined where they wrap, as the cells that draw something, a background or
/// an attribute a blank shows, history first: a reflow may move blanks within a line, but not
/// where one line ends and the next starts.
fn lines(rows: &[Cells]) -> Vec<Vec<Cell>> {
    let mut lines = Vec::new();
    let mut line = Vec::new();
    for row in rows {
        line.push(row.clone());
        if !wraps(row) {
            lines.push(coloured(&line));
            line.clear();
        }
    }
    if !line.is_empty() {
        lines.push(coloured(&line));
    }
    lines
}

fn text_of_lines(lines: &[Vec<Cell>]) -> String {
    lines.iter().map(|line| text_of(line) + "\n").collect()
}

fn text_of(cells: &[Cell]) -> String {
    cells.iter().map(|cell| cell.c).collect()
}

/// Whether `term` holds a row marked as wrapping in a cell but its last. alacritty leaves one when
/// it widens a line the cursor ends, or wraps from a cursor waiting in the first column, and the
/// next reflow reads it again; no text carries it, so the engine, which reflows history from
/// text, can't.
fn has_a_wrap_inside_a_row(term: &Term<Sink>) -> bool {
    let grid = term.grid();
    let scrolled = grid.history_size();
    (0..scrolled + grid.screen_lines()).any(|n| {
        let row = &grid[scrollback_line(scrolled, n)];
        let cells: Vec<&Cell> = row.into_iter().collect();
        cells
            .split_last()
            .is_some_and(|(_, inside)| inside.iter().any(|c| c.flags.contains(Flags::WRAPLINE)))
    })
}

/// Whether a resize to `size` widens the screen while something below the cursor draws.
/// alacritty's reflow then keeps the cursor's row where it was by pulling rows down from history
/// and, short of history, drops rows below the cursor as if they were blank. The reference and
/// the engine hold that history in rows split differently, so either may drop rows the other
/// keeps.
fn may_drop_rows_below_the_cursor(term: &Term<Sink>, size: Size) -> bool {
    let grid = term.grid();
    let below = (grid.cursor.point.line.0 + 1)..i32::try_from(grid.screen_lines()).unwrap();
    usize::from(size.usable().cols) > grid.columns()
        && below
            .into_iter()
            .any(|line| grid[Line(line)].into_iter().any(|c| c.c != ' '))
}

fn size() -> impl Strategy<Value = Size> {
    (2u16..30, 1u16..12).prop_map(|(cols, rows)| Size { cols, rows })
}

fn cuts() -> impl Strategy<Value = Vec<usize>> {
    prop::collection::vec(1usize..400, 1..8)
}

/// A shell's prompt, left with the cursor in its line, then resizes, and text typed after some:
/// the cursor must stay as many cells into the line, and the text land where it did, until
/// alacritty leaves a mark the engine can't follow (see `has_a_wrap_inside_a_row`).
fn cursor_stays_as_far_into_its_line(
    size: Size,
    lines: &[String],
    prompt: &str,
    resizes: &[((u16, u16), Option<String>)],
    cuts: &[usize],
) {
    let mut engine = Engine::new(size, HistoryRows(ENGINE_ROWS));
    let mut full = FullHistory::new(size);
    let stream: String = lines.iter().map(|line| line.clone() + "\r\n").collect();
    feed(&mut engine, &mut full, &(stream + prompt), cuts);
    for ((cols, rows), typed) in resizes {
        if has_a_wrap_inside_a_row(&full.term) {
            return;
        }
        let size = Size {
            cols: *cols,
            rows: *rows,
        };
        engine.resize(size);
        full.resize(size);
        assert_same_cursor_offset(&engine, &full);
        if let Some(typed) = typed {
            feed(&mut engine, &mut full, typed, cuts);
            assert_same_cursor_offset(&engine, &full);
            assert_same_visible_cells(&engine, &full, i32::MAX, false, visible);
        }
    }
}

#[test]
fn narrowed_onto_more_rows_then_fewer_a_prompt_of_wide_chars_keeps_the_cells_alacritty_keeps() {
    // The shrunk case CI found. alacritty adds rows before it reflows the columns, so the rows
    // a heightening pulls from history are counted at the old width, not the new: an engine
    // that gave back too few pads the screen with a blank row the reference doesn't have, and
    // the row-shrink after drops a different row below the cursor on each side.
    cursor_stays_as_far_into_its_line(
        Size { cols: 10, rows: 1 },
        &[String::new(), "\taaa\t字a\taaa\ta中".to_owned()],
        "中中中中",
        &[((3, 7), None), ((2, 6), Some("a".to_owned()))],
        &[1],
    );
}

#[test]
fn a_spacer_a_resize_leaves_in_another_colour_parts_the_two_at_the_resize() {
    // The shrunk case CI found. Narrowed, the reference's reflow puts a spacer in default colours
    // before 字; the engine's refill redraws the line at that width, in the pen. Widened, both
    // keep their spacer ending the newest history row, and the "a" written over 字 unmarks it.
    let lines = "\tabcaabcxyzzy\tbcxyzzybca\t文字def def \tbcdef def 中bc def axyzzy文字";
    let (engine, full) = run(
        Size { cols: 26, rows: 2 },
        &[
            Action::Index,
            Action::Sgr(0, 0, false),
            Action::Text(lines.to_owned()),
            Action::CrLf,
            Action::CrLf,
            Action::Resize(3, 7),
            Action::CrLf,
            Action::Resize(11, 7),
            Action::Region(0, 2),
            Action::Text("a".to_owned()),
        ],
        &[1],
    );
    assert!(
        difference(&engine, &full).is_some_and(|d| d.starts_with("newest history row's spacer")),
        "{:?}",
        difference(&engine, &full)
    );
}

/// The cursor's place in the reference as the encoder writes it: the lines before its line,
/// and the cells into that line before it.
fn cursor_place(full: &FullHistory) -> (usize, usize) {
    let grid = full.term.grid();
    let mut text = String::new();
    let mut lines = Lines::new(&mut text);
    write_scrollback(grid, &mut lines);
    for n in 0..grid.cursor.point.line.0 {
        lines.grid_row(&grid[Line(n)]);
    }
    (
        text.matches("\r\n").count(),
        cursor_offset(&full.term, |lines| write_scrollback(grid, lines)),
    )
}

/// The last row, history's oldest first, that starts before `place` as the encoder writes the
/// rows: the row that holds it.
fn row_starting_before(full: &FullHistory, place: (usize, usize)) -> usize {
    let grid = full.term.grid();
    let scrolled = grid.history_size();
    let mut text = String::new();
    let mut lines = Lines::new(&mut text);
    let mut start = (0, 0);
    let mut holder = 0;
    for n in 0..scrolled + grid.screen_lines() {
        if start > place {
            break;
        }
        holder = n;
        let seen = lines.text().len();
        lines.grid_row(&grid[scrollback_line(scrolled, n)]);
        let row = lines.text().get(seen..).unwrap_or_default();
        start = match row.rsplit_once("\r\n") {
            Some((_, last)) => (start.0 + row.matches("\r\n").count(), encode::cells(last)),
            None => (start.0, start.1 + encode::cells(row)),
        };
    }
    holder
}

/// A char no action writes, to find a cell by.
const MARK: char = '\u{e000}';

/// A wide char no action writes, to find a wide char's cell by.
const WIDE_MARK: char = '龘';

/// A char no action writes, to find the cell before the cursor's by.
const ANCHOR: char = '\u{e001}';

/// A wide char no action writes, to find the wide char before the cursor's cell by.
const WIDE_ANCHOR: char = '龖';

/// A char no action writes, to find the cell after the cursor's by.
const AFTER: char = '\u{e002}';

/// A wide char no action writes, to find the wide char after the cursor's cell by.
const WIDE_AFTER: char = '齉';

/// A cell of [`FullHistory::rows`]: its row, history's oldest first, and its column.
type Place = (usize, usize);

/// Where [`mark_the_cursor_s_cell`] put its marks, and where the cursor was.
#[derive(Debug, Clone, Copy)]
struct Marked {
    /// The cursor's cell, marked with [`MARK`] or [`WIDE_MARK`] at its char, and whether the
    /// cursor was on the char's right half.
    cell: Option<(Place, bool)>,
    /// The char before the cursor's in its line, marked with [`ANCHOR`] or [`WIDE_ANCHOR`],
    /// where the cursor's cell is on a row below the cursor's or there is none to mark.
    ///
    /// The anchor turns that cell into a char even where it was a blank, so where the cursor is
    /// past its row the stray branch never sees the blank before it held through the cut (see
    /// `narrow_keeping_cursor`). The non-stray branch of
    /// `one_narrowing_keeps_the_cursor_on_its_cell_unless_that_goes_into_history` and
    /// `a_narrowing_keeps_the_cursor_past_the_blanks_that_end_its_line_beside_a_wide_char` are
    /// what keep that held blank tested.
    ///
    /// With it, the cells between it and the cursor's place: one where the cell before the
    /// cursor is a spacer, which has no char to mark, so the char before that is marked.
    anchor: Option<(Place, usize)>,
    /// The char after the cursor's cell, marked with [`AFTER`] or [`WIDE_AFTER`], where neither
    /// that cell nor the char before it can be marked: the cursor is on a spacer a wide char
    /// left inside a row, at its line's start.
    after: Option<Place>,
    cursor_row: usize,
    history: usize,
}

/// Marks the cell under `full`'s cursor with [`MARK`], or the wide char it is on, or the right
/// half of, with [`WIDE_MARK`]; and where that cell is on a row below the cursor's, or is none
/// that can be marked, the char before the cursor with [`ANCHOR`] or [`WIDE_ANCHOR`]; where
/// neither can be, the char after the cursor's cell with [`AFTER`] or [`WIDE_AFTER`].
fn mark_the_cursor_s_cell(full: &mut FullHistory) -> Marked {
    let grid = full.term.grid();
    let history = grid.history_size();
    let cursor_row = history + usize::try_from(grid.cursor.point.line.0).unwrap_or(0);
    let cell = the_cursor_s_cell(full).and_then(|place| mark(full, place, MARK, WIDE_MARK));
    let anchor = match cell {
        Some(((row, _), _)) if row == cursor_row => None,
        _ => the_cell_before_the_cursor(full).and_then(|place| {
            if let Some((place, _)) = mark(full, place, ANCHOR, WIDE_ANCHOR) {
                return Some((place, 0));
            }
            let back = the_cell_before(&full.rows(), place)?;
            mark(full, back, ANCHOR, WIDE_ANCHOR).map(|(place, _)| (place, 1))
        }),
    };
    let after = match (cell, anchor) {
        (None, None) => the_cell_after_the_cursor(full)
            .and_then(|place| mark(full, place, AFTER, WIDE_AFTER))
            .map(|(place, _)| place),
        _ => None,
    };
    Marked {
        cell,
        anchor,
        after,
        cursor_row,
        history,
    }
}

/// Puts `narrow` on the char at `place`, or `wide` on the wide char it is, or is the right half
/// of. Returns where the char is, and whether `place` was its right half; nothing on the cell a
/// wide char didn't fit in, which draws nothing to mark.
fn mark(
    full: &mut FullHistory,
    (row, column): Place,
    narrow: char,
    wide: char,
) -> Option<(Place, bool)> {
    let grid = full.term.grid_mut();
    let line = scrollback_line(grid.history_size(), row);
    let flags = grid[line][Column(column)].flags;
    let (column, c, right) = if flags.contains(Flags::WIDE_CHAR_SPACER) {
        (column.checked_sub(1)?, wide, true)
    } else if flags.contains(Flags::WIDE_CHAR) {
        (column, wide, false)
    } else if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
        return None;
    } else {
        (column, narrow, false)
    };
    grid[line][Column(column)].c = c;
    Some(((row, column), right))
}

/// The cell under `full`'s cursor. A cursor waiting to wrap is on the cell that starts the next
/// row of its line, and on none where its line ends there. One on the cell a wide char didn't
/// fit in at a row's end is on the cell that starts the next row, whether its row wraps or
/// not: a narrowing drops that cell and runs its row on into the next.
fn the_cursor_s_cell(full: &FullHistory) -> Option<Place> {
    let grid = full.term.grid();
    let point = grid.cursor.point;
    let at = grid.history_size() + usize::try_from(point.line.0).unwrap_or(0);
    let on_spacer = point.column.0 + 1 == grid.columns()
        && grid[point.line][point.column]
            .flags
            .contains(Flags::LEADING_WIDE_CHAR_SPACER);
    if !grid.cursor.input_needs_wrap && !on_spacer {
        return Some((at, point.column.0));
    }
    let rows = full.rows();
    ((on_spacer || wraps(&rows[at])) && at + 1 < rows.len()).then_some((at + 1, 0))
}

/// The char that ends just before `full`'s cursor in its line, at its left half: the one under
/// a cursor waiting to wrap, else the one to its left, else, at a row's start, the last of the
/// row before where that row wraps, past the cell a wide char didn't fit in. None for a cursor
/// on a wide char's right half, which no char ends just before.
fn the_cell_before_the_cursor(full: &FullHistory) -> Option<Place> {
    let grid = full.term.grid();
    let point = grid.cursor.point;
    let at = grid.history_size() + usize::try_from(point.line.0).unwrap_or(0);
    let rows = full.rows();
    let char_at = |(row, column): Place| {
        let right = rows[row][column].flags.contains(Flags::WIDE_CHAR_SPACER);
        Some((row, column.checked_sub(usize::from(right))?))
    };
    let column = point.column.0;
    if grid.cursor.input_needs_wrap {
        return char_at((at, column));
    }
    if rows[at][column].flags.contains(Flags::WIDE_CHAR_SPACER) {
        return None;
    }
    if let Some(left) = column.checked_sub(1) {
        return char_at((at, left));
    }
    let above = at.checked_sub(1).filter(|&above| wraps(&rows[above]))?;
    let last = rows[above].len().checked_sub(1)?;
    let spacer = rows[above][last]
        .flags
        .contains(Flags::LEADING_WIDE_CHAR_SPACER);
    char_at((above, last.checked_sub(usize::from(spacer))?))
}

/// The cell before `place` in its line, at its char's left half: the one to its left, or the
/// last of the row above where that row wraps.
fn the_cell_before(rows: &[Cells], (row, column): Place) -> Option<Place> {
    let (row, column) = if let Some(left) = column.checked_sub(1) {
        (row, left)
    } else {
        let above = row.checked_sub(1).filter(|&above| wraps(&rows[above]))?;
        (above, rows[above].len().checked_sub(1)?)
    };
    let right = rows[row][column].flags.contains(Flags::WIDE_CHAR_SPACER);
    Some((row, column.checked_sub(usize::from(right))?))
}

/// The row of the place just past the char at `place`, and `skip` cells further: the next row's
/// where the line runs on into it, and past the cell a wide char didn't fit in at a row's end.
fn the_row_past(rows: &[Cells], (row, column): Place, skip: usize) -> usize {
    let wide = rows[row][column].flags.contains(Flags::WIDE_CHAR);
    let mut place = (row, column + usize::from(wide));
    for _ in 0..=skip {
        let (row, column) = place;
        place = if column + 1 < rows[row].len() {
            (row, column + 1)
        } else if wraps(&rows[row]) && row + 1 < rows.len() {
            (row + 1, 0)
        } else {
            return row;
        };
    }
    let (row, column) = place;
    let spacer = rows[row][column]
        .flags
        .contains(Flags::LEADING_WIDE_CHAR_SPACER);
    if spacer && column + 1 == rows[row].len() && row + 1 < rows.len() {
        row + 1
    } else {
        row
    }
}

/// The cell just after `full`'s cursor's in its row, or the first of the next row where its row
/// wraps.
fn the_cell_after_the_cursor(full: &FullHistory) -> Option<Place> {
    let grid = full.term.grid();
    let point = grid.cursor.point;
    let at = grid.history_size() + usize::try_from(point.line.0).unwrap_or(0);
    if point.column.0 + 1 < grid.columns() {
        return Some((at, point.column.0 + 1));
    }
    let rows = full.rows();
    (wraps(&rows[at]) && at + 1 < rows.len()).then_some((at + 1, 0))
}

/// Whether `full`'s cursor, after a narrowing, kept the cell [`mark_the_cursor_s_cell`] marked
/// before it. The cell may have gone into history, where alacritty holds the cursor on the
/// screen. It may have gone altogether only where it was on a row below the cursor's that the
/// shorter screen has no room for: alacritty's `Grid::resize` shrinks the rows before the
/// columns, dropping every screen row from the new height down. There, and where the cursor
/// was on no cell, the cursor must be just past the char marked before it, or a cell past it
/// where a spacer was between them. Where it had no char
/// before it either, it must be just before the char marked after it, or on that char where it
/// starts a row after a spacer: there the spacer the cursor was on ends a row before a char, as
/// the cell a wide char didn't fit in does, and is no cell of the line.
fn the_cursor_kept_its_cell(full: &FullHistory, marked: Marked) -> Result<(), String> {
    let rows = full.rows();
    let find = |narrow: char, wide: char| {
        rows.iter().enumerate().find_map(|(n, row)| {
            row.iter()
                .position(|cell| cell.c == narrow || cell.c == wide)
                .map(|column| (n, column))
        })
    };
    let grid = full.term.grid();
    let history = grid.history_size();
    if marked.after.is_some() {
        let after = find(AFTER, WIDE_AFTER).ok_or("the char after the cursor's cell is gone")?;
        let cell = the_cursor_s_cell(full);
        let just_before = if after.1 == 0 {
            after.0.checked_sub(1).map(|row| (row, grid.columns() - 1))
        } else {
            Some((after.0, after.1 - 1))
        };
        let past_a_spacer = after.1 == 0
            && after.0.checked_sub(1).is_some_and(|row| {
                rows[row]
                    .last()
                    .is_some_and(|cell| cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER))
            });
        return if just_before.is_some_and(|(row, _)| row < history)
            || cell == just_before
            || (past_a_spacer && cell == Some(after))
        {
            Ok(())
        } else {
            Err(format!(
                "the char after the cursor's cell is at {after:?}, the cursor on {cell:?}"
            ))
        };
    }
    if let Some(((was, _), right)) = marked.cell {
        let dropped = was > marked.cursor_row && was - marked.history >= grid.screen_lines();
        match find(MARK, WIDE_MARK) {
            Some((row, column)) => {
                let mark = (row, column + usize::from(right));
                let cell = the_cursor_s_cell(full);
                return if row < history || Some(mark) == cell {
                    Ok(())
                } else {
                    Err(format!(
                        "the cursor's cell is at {mark:?}, the cursor on {cell:?}"
                    ))
                };
            }
            None if !dropped => return Err(format!("the cursor's cell at {was:?} is gone")),
            None => {}
        }
    }
    let anchor = find(ANCHOR, WIDE_ANCHOR).ok_or_else(|| {
        format!(
            "no char before the cursor's cell, marked at {:?}",
            marked.anchor
        )
    })?;
    let skip = marked.anchor.map_or(0, |(_, skip)| skip);
    let mut before = the_cell_before_the_cursor(full);
    if skip == 1 {
        before = before.and_then(|place| the_cell_before(&rows, place));
    }
    if the_row_past(&rows, anchor, skip) < history || Some(anchor) == before {
        Ok(())
    } else {
        Err(format!(
            "the char before the cursor's cell is at {anchor:?}, the cursor past {before:?}"
        ))
    }
}

/// Each char of the primary grid, history's oldest first, that holds zero-width chars, with them.
fn marks_of_the_primary(term: &mut Term<Sink>) -> Vec<(char, Vec<char>)> {
    with_primary(term, |grid| {
        let scrolled = grid.history_size();
        (0..scrolled + grid.screen_lines())
            .flat_map(|n| {
                grid[scrollback_line(scrolled, n)]
                    .into_iter()
                    .filter_map(|cell| {
                        let marks = cell.zerowidth().filter(|marks| !marks.is_empty())?;
                        Some((cell.c, marks.to_vec()))
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    })
}

fn cells_into_its_line(engine: &Engine) -> usize {
    cursor_offset(&engine.term, |lines| engine.write_lines(lines))
}

fn under_the_cursor(engine: &Engine) -> char {
    let point = engine.term.grid().cursor.point;
    engine.term.grid()[point.line][point.column].c
}

#[test]
fn a_narrowing_keeps_the_cursor_on_a_cell_its_wrapped_row_moves_to_the_next() {
    // Narrowed to 6, the row loses ghij, fewer cells than the new width, to the front of the
    // row after it.
    let mut engine = Engine::new(Size { cols: 10, rows: 2 }, HistoryRows(ENGINE_ROWS));
    engine.advance(b"abcdefghijkl\x1b[1;9H");
    assert_eq!(under_the_cursor(&engine), 'i');
    engine.resize(Size { cols: 6, rows: 2 });
    assert_eq!(
        (cells_into_its_line(&engine), under_the_cursor(&engine)),
        (8, 'i')
    );
}

#[test]
fn a_narrowing_in_steps_keeps_the_cursor_on_a_blank_its_wrapped_row_moves_to_the_next() {
    // The shrunk case CI found. On one row a region of rows 2 to 3 is empty, so the text
    // overwrites its row, leaving `f  de` marked as wrapping, with the cursor on its second
    // blank. The step from 3 columns to 2 moves that blank to the front of the next row.
    let mut engine = Engine::new(Size { cols: 5, rows: 1 }, HistoryRows(ENGINE_ROWS));
    engine.advance(b"\x1b[2;3rdef def def ");
    assert_eq!(cells_into_its_line(&engine), 2);
    engine.resize(Size { cols: 1, rows: 2 });
    assert_eq!(cells_into_its_line(&engine), 2);
}

#[test]
fn a_narrowing_keeps_the_cursor_on_its_cell_beside_a_wide_char_it_moves_to_the_next_row() {
    // At 6 columns 中 would straddle the edge, so it moves to the next row behind a spacer that
    // draws nothing: on the char, on its second cell, and past it.
    for (column, cells, under) in [(6, 5, '中'), (7, 6, ' '), (9, 8, 'g')] {
        let mut engine = Engine::new(Size { cols: 10, rows: 2 }, HistoryRows(ENGINE_ROWS));
        engine.advance(format!("abcde中fghkl\x1b[1;{column}H").as_bytes());
        assert_eq!(cells_into_its_line(&engine), cells, "column {column}");
        engine.resize(Size { cols: 6, rows: 2 });
        assert_eq!(
            (cells_into_its_line(&engine), under_the_cursor(&engine)),
            (cells, under),
            "column {column}"
        );
    }
}

/// A line ending in two blanks, the cursor waiting past them, whose last row narrowed to 3
/// columns moves both wide chars to the next row.
const BLANKS_PAST_WIDE_CHARS: &str = "  e\u{301}def xyzzyxyzzy文字  ";

#[test]
fn a_narrowing_keeps_the_cursor_past_the_blanks_that_end_its_line_beside_a_wide_char() {
    let mut engine = Engine::new(Size { cols: 6, rows: 1 }, HistoryRows(ENGINE_ROWS));
    engine.advance(BLANKS_PAST_WIDE_CHARS.as_bytes());
    assert_eq!(cells_into_its_line(&engine), 23);
    engine.resize(Size { cols: 3, rows: 1 });
    assert_eq!(cells_into_its_line(&engine), 23);
    engine.advance(b"x");
    assert_eq!(cells_into_its_line(&engine), 24);
}

/// What makes the held blank's mark the engine's alone: alacritty puts it in a cell of its own.
#[test]
fn a_program_can_t_put_the_held_mark_on_a_cell_as_zero_width() {
    let mut engine = Engine::new(Size { cols: 6, rows: 1 }, HistoryRows(ENGINE_ROWS));
    engine.advance(format!("a{HELD}").as_bytes());
    let row = &engine.term.grid()[Line(0)];
    assert_eq!(row[Column(0)].zerowidth(), None);
    assert_eq!(row[Column(1)].c, HELD);
}

#[test]
fn a_narrowing_keeps_the_cursor_on_its_cell_in_a_line_it_joins_to_the_one_before() {
    // 中 leaves `abcde` ending in the cell it didn't fit in, and erasing 中's row ends the line
    // there. alacritty narrows a row ending in that cell as one that wraps, joining `xyz` to
    // `abcde`, so `last` below is the second line after it, not the third.
    let mut engine = Engine::new(Size { cols: 6, rows: 3 }, HistoryRows(ENGINE_ROWS));
    engine.advance("abcde中\x1b[2K\rxyz\r\nlast\x1b[2;2H".as_bytes());
    let grid = engine.term.grid();
    assert_eq!(
        (grid[Line(0)][Column(5)].flags, under_the_cursor(&engine)),
        (Flags::LEADING_WIDE_CHAR_SPACER, 'y')
    );
    engine.resize(Size { cols: 5, rows: 3 });
    assert_eq!(under_the_cursor(&engine), 'y');
}

#[test]
fn a_narrowing_keeps_the_cursor_on_its_cell_in_a_line_joined_at_a_spacer_inside_a_row() {
    // As above, then a widening leaves the cell 中 didn't fit in inside its row, where the
    // narrowing to 4 cuts it off with the `e` before it: alacritty still joins the lines there.
    let mut engine = Engine::new(Size { cols: 6, rows: 3 }, HistoryRows(ENGINE_ROWS));
    engine.advance("abcde中\x1b[2K\rxyz\r\nlast\x1b[2;2H".as_bytes());
    engine.resize(Size { cols: 8, rows: 3 });
    let grid = engine.term.grid();
    assert_eq!(
        (grid[Line(0)][Column(5)].flags, under_the_cursor(&engine)),
        (Flags::LEADING_WIDE_CHAR_SPACER, 'y')
    );
    engine.resize(Size { cols: 4, rows: 3 });
    assert_eq!(under_the_cursor(&engine), 'y');
}

#[test]
fn a_narrowing_keeps_the_cursor_on_its_cell_past_a_spacer_it_leaves_at_a_row_s_end() {
    // The widening leaves the cell 中 didn't fit in inside a row, then `PQ` wraps the row. At 2
    // wide that cell ends a row with no wide char after it, and is still a cell of the line.
    let mut engine = Engine::new(Size { cols: 6, rows: 4 }, HistoryRows(ENGINE_ROWS));
    engine.advance("abcde中\x1b[2K\rxy".as_bytes());
    engine.resize(Size { cols: 8, rows: 4 });
    engine.advance(b"\x1b[1;8HPQ");
    assert_eq!(
        (cells_into_its_line(&engine), under_the_cursor(&engine)),
        (9, 'y')
    );
    engine.resize(Size { cols: 2, rows: 4 });
    assert_eq!(
        (cells_into_its_line(&engine), under_the_cursor(&engine)),
        (9, 'y')
    );
}

/// The output of a shrunk case CI found: 5×5, the cursor on the spacer that ends a wrapped row,
/// before the `中` that starts the next.
const PAST_A_ROW_ABOVE_A_WIDE_CHAR: &str = " a 中\x1b[1Ka\t中\x1b[0m\x1b[2;5H";

/// Two lines, each of a row ending in the spacer of a wide char an erase took, run on into the
/// row after, then three lines of two rows each once narrowed to 3: the cursor is on the second
/// spacer.
const ON_A_STRAY_SPACER: &str =
    "abcd中\x1b[2K\rxyz\r\nefgh中\x1b[2K\rpqr\r\nlongg\r\nlongg\r\nlongg\x1b[3;5H";

/// `full` fed `output` at `size`, its cursor's cell marked, narrowed to `to`.
fn narrowed_with_marks(size: Size, output: &str, to: Size) -> (FullHistory, Marked) {
    let mut full = FullHistory::new(size);
    full.advance(output.as_bytes());
    let marked = mark_the_cursor_s_cell(&mut full);
    full.resize(to);
    (full, marked)
}

/// `full`'s cursor: its row, history's oldest first, its column, and whether it waits to wrap.
fn cursor_of(full: &FullHistory) -> (Option<usize>, usize, bool) {
    let grid = full.term.grid();
    let line = isize::try_from(grid.cursor.point.line.0).unwrap_or(isize::MIN);
    (
        grid.history_size().checked_add_signed(line),
        grid.cursor.point.column.0,
        grid.cursor.input_needs_wrap,
    )
}

#[test]
fn a_narrowing_that_drops_the_row_below_the_cursor_leaves_it_where_its_line_says() {
    // Narrowed to one row, alacritty drops the rows below the cursor's, `中`'s with them. The
    // line's nine cells fill three rows, and the cursor, at the tenth, waits past the third.
    let (size, to) = (Size { cols: 5, rows: 5 }, Size { cols: 3, rows: 1 });
    let mut full = FullHistory::new(size);
    full.advance(PAST_A_ROW_ABOVE_A_WIDE_CHAR.as_bytes());
    assert_eq!(cursor_of(&full), (Some(1), 4, false));
    full.resize(to);
    assert_eq!(
        (full.term.grid().history_size(), cursor_of(&full)),
        (2, (Some(2), 2, true))
    );
    let (full, marked) = narrowed_with_marks(size, PAST_A_ROW_ABOVE_A_WIDE_CHAR, to);
    assert!(!full.rows().iter().flatten().any(|cell| cell.c == WIDE_MARK));
    assert_eq!(the_cursor_kept_its_cell(&full, marked), Ok(()));
}

#[test]
fn a_narrowing_that_puts_the_cell_past_a_stray_spacer_into_history_holds_the_cursor_on_screen() {
    // The cursor's cell, `p`, is the fifth of the second line, which starts at the fourth row
    // once narrowed: the fifth row, in history.
    let (size, to) = (Size { cols: 5, rows: 7 }, Size { cols: 3, rows: 7 });
    let mut full = FullHistory::new(size);
    full.advance(ON_A_STRAY_SPACER.as_bytes());
    full.resize(to);
    assert_eq!(
        (full.term.grid().history_size(), cursor_of(&full)),
        (5, (Some(5), 2, false))
    );
    let (full, marked) = narrowed_with_marks(size, ON_A_STRAY_SPACER, to);
    assert_eq!(full.rows()[4][1].c, MARK);
    assert_eq!(the_cursor_kept_its_cell(&full, marked), Ok(()));
}

#[test]
fn the_check_fails_a_cursor_a_cell_off_where_the_narrowing_dropped_its_cell() {
    let (mut full, marked) = narrowed_with_marks(
        Size { cols: 5, rows: 5 },
        PAST_A_ROW_ABOVE_A_WIDE_CHAR,
        Size { cols: 3, rows: 1 },
    );
    assert_eq!(the_cursor_kept_its_cell(&full, marked), Ok(()));
    // On the anchor instead of waiting past it.
    full.term.grid_mut().cursor.input_needs_wrap = false;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
    // A cell before it.
    full.term.grid_mut().cursor.point.column = Column(1);
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_whose_cell_is_gone_from_a_screen_as_tall() {
    // The cursor on the spacer before `中`, which a narrowing to 3 leaves beside the `d` on the
    // next row, with room for the row on the screen.
    let (mut full, marked) = narrowed_with_marks(
        Size { cols: 5, rows: 3 },
        "abcd中\x1b[1;5H",
        Size { cols: 3, rows: 3 },
    );
    assert_eq!(the_cursor_kept_its_cell(&full, marked), Ok(()));
    let grid = full.term.grid_mut();
    grid[Line(1)][Column(1)].c = ' ';
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_moved_off_the_char_it_waited_past() {
    // The cursor waits at the end of a line that doesn't wrap, so it has no cell, only the `f`
    // before it, which a narrowing to 4 moves to the next row, the cursor just past it.
    let (mut full, marked) = narrowed_with_marks(
        Size { cols: 6, rows: 2 },
        "abcdef",
        Size { cols: 4, rows: 2 },
    );
    assert_eq!(
        (cursor_of(&full), the_cursor_kept_its_cell(&full, marked)),
        ((Some(1), 2, false), Ok(()))
    );
    full.term.grid_mut().cursor.point.column -= 1;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_moved_off_its_cell_on_the_screen() {
    let (mut full, marked) = narrowed_with_marks(
        Size { cols: 10, rows: 2 },
        "abcdefghijkl\x1b[1;9H",
        Size { cols: 6, rows: 2 },
    );
    assert_eq!(the_cursor_kept_its_cell(&full, marked), Ok(()));
    full.term.grid_mut().cursor.point.column -= 1;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_moved_off_the_spacer_that_starts_its_line() {
    // A spacer a widening left inside a row, here put by hand at the start of `xbc`, with no
    // char before it to mark: the cursor on it must stay just before the `b` after it.
    let mut full = FullHistory::new(Size { cols: 7, rows: 3 });
    full.advance(b"xbc\x1b[1;1H");
    let spacer = &mut full.term.grid_mut()[Line(0)][Column(0)];
    spacer.c = ' ';
    spacer.flags = Flags::LEADING_WIDE_CHAR_SPACER;
    let marked = mark_the_cursor_s_cell(&mut full);
    full.resize(Size { cols: 4, rows: 3 });
    assert_eq!(
        (cursor_of(&full), the_cursor_kept_its_cell(&full, marked)),
        ((Some(0), 0, false), Ok(()))
    );
    // Waiting past the spacer instead of on it.
    full.term.grid_mut().cursor.input_needs_wrap = true;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
    full.term.grid_mut().cursor.input_needs_wrap = false;
    full.term.grid_mut().cursor.point.column += 1;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_moved_off_the_spacer_it_waited_past() {
    // A shrunk case: the cursor restored to wait past the cell `中` didn't fit in, at the end of
    // the last row, which has no char to mark. The `e` before it is marked, a cell further back.
    let mut full = FullHistory::new(Size { cols: 4, rows: 1 });
    full.advance(
        " a中 e\u{301}e\u{301} \x1b[?1049h\x1b[2;3r\x1b[?1049la 😀 aa 中a中e\u{301}\t\x1b8"
            .as_bytes(),
    );
    let marked = mark_the_cursor_s_cell(&mut full);
    full.resize(Size { cols: 2, rows: 1 });
    assert_eq!(
        (cursor_of(&full), the_cursor_kept_its_cell(&full, marked)),
        ((Some(3), 1, true), Ok(()))
    );
    full.term.grid_mut().cursor.input_needs_wrap = false;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn the_check_fails_a_cursor_off_the_row_after_an_anchor_in_history() {
    // The `c` before the cursor marked as the char before it, and nothing else, as where the
    // cursor's cell was dropped: narrowed to 3, `c` ends a wrapped row in history and the
    // cursor's place starts the screen.
    let mut full = FullHistory::new(Size { cols: 6, rows: 1 });
    full.advance(b"abcdef\x1b[1;4H");
    let anchor = mark(&mut full, (0, 2), ANCHOR, WIDE_ANCHOR).map(|(place, _)| (place, 0));
    let marked = Marked {
        cell: None,
        anchor,
        after: None,
        cursor_row: 0,
        history: 0,
    };
    full.resize(Size { cols: 3, rows: 1 });
    assert_eq!(
        (
            full.term.grid().history_size(),
            cursor_of(&full),
            the_cursor_kept_its_cell(&full, marked)
        ),
        (1, (Some(1), 0, false), Ok(()))
    );
    full.term.grid_mut().cursor.point.column += 1;
    assert!(the_cursor_kept_its_cell(&full, marked).is_err());
}

#[test]
fn a_narrowing_that_fills_the_scrollback_leaves_the_cursor_where_alacritty_puts_it() {
    // Two full rows of history, room for two: narrowed to 3 they split into four, and the
    // oldest two fall off the top, one line with them. Counted from there, the cursor's line
    // would be the next.
    let size = Size { cols: 6, rows: 3 };
    let mut term = Term::new(config(2), &size, Sink::default());
    let mut parser: Processor<StdSyncHandler> = Processor::new();
    parser.advance(&mut term, b"ABCDEF\r\nGHIJKL\r\nx\r\ny\r\nz\x1b[2;1H");
    reflow(&mut term, size, Size { cols: 3, rows: 3 }, 2);
    let grid = term.grid();
    assert_eq!((grid.history_size(), grid[Line(-2)][Column(0)].c), (2, 'G'));
    assert_eq!(
        grid[grid.cursor.point.line][grid.cursor.point.column].c,
        'y'
    );
}

#[test]
fn a_narrowing_under_the_alternate_screen_keeps_the_primary_s_cursor_on_its_cell() {
    let mut engine = Engine::new(Size { cols: 10, rows: 2 }, HistoryRows(ENGINE_ROWS));
    engine.advance(b"abcdefghijkl\x1b[1;9H\x1b[?1049h");
    engine.resize(Size { cols: 6, rows: 2 });
    engine.advance(b"\x1b[?1049l");
    assert_eq!(under_the_cursor(&engine), 'i');
}

#[test]
fn an_erase_from_a_wide_char_s_spacer_leaves_no_half_for_a_reflow_to_lose() {
    // The shrunk case CI found. The erase starts on the spacer of the 中 ending its row, and
    // clears the 中 with it, so the narrowing to 2 columns has no lone half to move into the last
    // cell of a row, where the engine would write it into history as a blank.
    run(
        Size { cols: 7, rows: 7 },
        &[
            Action::Text("\t abc".to_owned()),
            Action::Text(
                " bc中    中 xyzzy\txyzzy 中aaadef aaaa文字def xyzzybcabcdef 中".to_owned(),
            ),
            Action::MoveTo(0, 7),
            Action::EraseLine,
            Action::Resize(1, 2),
            Action::Resize(3, 1),
        ],
        &[1],
    );
}

#[test]
fn a_wide_char_a_narrowing_of_the_alternate_screen_cuts_the_spacer_off_is_cleared() {
    // A widening after moves a lone char into the middle of its row, where text written after
    // it would be lost. Once with the cursor waiting on the char, and once away from it.
    for away in [vec![], vec![Action::CrLf]] {
        let actions = [
            vec![Action::AltOn, Action::Text("abcd中".to_owned())],
            away,
            vec![Action::Resize(5, 2), Action::Resize(6, 2)],
            // Into the cell the widening brought, which would follow the char if it stayed.
            vec![
                Action::MoveTo(1, 6),
                Action::Text("x".to_owned()),
                Action::SyncOn,
            ],
        ]
        .concat();
        let (mut engine, _) = run(Size { cols: 6, rows: 2 }, &actions, &[1]);
        let row = |engine: &Engine| -> String {
            engine.term.grid()[Line(0)]
                .into_iter()
                .map(|cell| cell.c)
                .collect()
        };
        assert_eq!(row(&engine), "abcd x");
        assert_eq!(
            row(&crate::snapshot::tests::restored(&mut engine)),
            "abcd x"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn without_a_resize_the_engine_holds_exactly_what_alacritty_with_all_its_history_does(
        size in size(),
        actions in prop::collection::vec(output(), 0..80),
        cuts in cuts(),
    ) {
        run(size, &actions, &cuts);
    }

    #[test]
    fn a_respawn_keeps_what_alacritty_with_all_its_history_keeps_once_it_clears_the_main_screen(
        size in size(),
        actions in prop::collection::vec(output(), 0..80),
        cuts in cuts(),
    ) {
        let (mut engine, mut full) = run(size, &actions, &cuts);
        engine.respawned();
        full.advance(b"\x1b[?1049l");
        Handler::clear_screen(&mut full.term, ClearMode::All);
        capped::end_the_row_before(full.term.grid_mut(), Line(0));
        let mut history = String::new();
        engine.write_history(&mut history);
        let mut kept = String::new();
        let mut lines = Lines::new(&mut kept);
        write_scrollback(full.term.grid(), &mut lines);
        lines.finish();
        prop_assert_eq!(history, kept);
        prop_assert!(screen(&engine.term).iter().flatten().all(|cell| *cell == Cell::default()));
    }

    #[test]
    fn a_resize_keeps_every_cell_that_draws_something_in_order(
        size in size(),
        actions in prop::collection::vec(output_and_resizes(), 0..80),
        cuts in cuts(),
    ) {
        run(size, &actions, &cuts);
    }

    #[test]
    fn a_resize_in_steps_keeps_the_lines_and_cursor_one_reflow_keeps(
        size in size(),
        actions in prop::collection::vec(output(), 0..80),
        (cols, rows) in (1u16..30, 1u16..12),
    ) {
        let mut stepped = FullHistory::new(size);
        let mut once = FullHistory::new(size);
        for bytes in actions.iter().filter_map(Action::bytes) {
            stepped.advance(bytes.as_bytes());
            once.advance(bytes.as_bytes());
        }
        let wide = once.rows().iter().flatten().any(|cell| cell.flags.contains(Flags::WIDE_CHAR));
        let primary = !once.alternate();
        let before = cursor_place(&once);
        let to = Size { cols, rows }.usable();
        stepped.resize(to);
        once.resize_in_one(to);
        let kept = primary && !wide && cursor_place(&once) == before;
        for side in [&mut stepped, &mut once] {
            // Back to the primary, as the steps left it, so its lines are compared too: putting
            // the primary back sets its saved cursor to its cursor, as `Engine::resize` does, for
            // the return to restore.
            drop(PrimaryShown::new(&mut side.term));
            side.advance(b"\x1b[?1049l");
        }
        let (ours, theirs) = (lines(&stepped.rows()), lines(&once.rows()));
        prop_assert!(
            ours == theirs,
            "in steps:\n{}\nin one:\n{}",
            text_of_lines(&ours),
            text_of_lines(&theirs)
        );
        // alacritty doesn't always keep the cursor on its cell: beside a wide char a step moves
        // to the next row (see `Engine::resize`), and where its line grows taller than the
        // screen, or rows split below it push it into history, it is held on the screen, where
        // each width leaves it. Where one reflow keeps it on its line and cell, without wide
        // chars, the steps must too: on its cell, as many lines and cells in, wherever a row of
        // blanks one keeps and the other doesn't leaves its row.
        if kept {
            let cursor = |side: &FullHistory| {
                (cursor_place(side), side.term.grid().cursor.input_needs_wrap)
            };
            prop_assert_eq!(cursor(&stepped), cursor(&once));
        }
    }

    #[test]
    fn one_narrowing_keeps_the_cursor_on_its_cell_unless_that_goes_into_history(
        // To half the width at the least, which alacritty narrows in one reflow (see `reflow`).
        (size, to) in (3u16..30, 1u16..12).prop_flat_map(|(cols, rows)| {
            let narrower = (cols.div_ceil(2).max(2)..cols, 1u16..12);
            (Just(Size { cols, rows }), narrower.prop_map(|(cols, rows)| Size { cols, rows }))
        }),
        actions in prop::collection::vec(output(), 0..80),
    ) {
        let mut full = FullHistory::new(size);
        for bytes in actions.iter().filter_map(Action::bytes) {
            full.advance(bytes.as_bytes());
        }
        prop_assume!(!full.alternate());
        // The cell a wide char didn't fit in can be left without the char starting the next row:
        // a line inserted between them or an erase that ended the line parts them, and a
        // widening leaves the cell inside its row. The encoder writes that cell as a space, and
        // alacritty narrows its row as one that wraps there, without the cell: the cursor's
        // cell stays, its count of lines or cells doesn't.
        let rows = full.rows();
        let stray = rows.iter().enumerate().any(|(n, row)| {
            let spacer = Flags::LEADING_WIDE_CHAR_SPACER;
            let char_follows = rows
                .get(n + 1)
                .and_then(|next| next.first())
                .is_some_and(|cell| cell.flags.contains(Flags::WIDE_CHAR));
            row.split_last().is_some_and(|(last, inside)| {
                inside.iter().any(|cell| cell.flags.contains(spacer))
                    || (last.flags.contains(spacer) && !(wraps(row) && char_follows))
            })
        });
        if stray {
            // There the counts can differ, so the cursor's cell is marked with a char no action
            // writes, and found after: no narrowing drops a char but a row-shrink's, which drops
            // the rows below the cursor. The branch counts no lines or cells at all: repairing
            // `cursor_place` to count a stray row as joined would give the count a second meaning
            // here, where the encoder and the other properties rely on the one it has.
            let marked = mark_the_cursor_s_cell(&mut full);
            full.resize(to);
            let kept = the_cursor_kept_its_cell(&full, marked);
            prop_assert!(kept.is_ok(), "{}", kept.unwrap_err());
            return Ok(());
        }
        let before = cursor_place(&full);
        full.resize(to);
        // alacritty keeps the screen's last row where it was, so rows a narrowing splits push
        // the rows above them into history, and holds the cursor on the screen.
        let into_history = row_starting_before(&full, before) < full.term.grid().history_size();
        let after = cursor_place(&full);
        prop_assert!(
            after == before || into_history,
            "{:?}, then {:?}",
            before,
            after
        );
    }

    #[test]
    fn a_narrowing_leaves_no_held_mark_and_every_zero_width_mark_on_its_char(
        // As tall as it was half the time, so the marks can be compared.
        (size, to) in size().prop_flat_map(|size| {
            let rows = prop_oneof![Just(size.rows), 1u16..12];
            let narrower = (1..size.cols, rows).prop_map(|(cols, rows)| Size { cols, rows });
            (Just(size), narrower)
        }),
        history in 1usize..40,
        actions in prop::collection::vec(output(), 0..80),
    ) {
        // The engine keeps `history` rows and drains what it reflows to text, and the reference
        // keeps every row, so its marks can be compared before and after.
        let mut engine = Engine::new(size, HistoryRows(history));
        let mut full = FullHistory::new(size);
        for bytes in actions.iter().filter_map(Action::bytes) {
            engine.advance(bytes.as_bytes());
            full.advance(bytes.as_bytes());
        }
        let before = marks_of_the_primary(&mut full.term);
        engine.resize(to);
        full.resize(to);
        // Fewer rows drop those below the cursor, and their marks with them.
        if to.rows == size.rows {
            prop_assert_eq!(marks_of_the_primary(&mut full.term), before);
        }
        let held = |marks: &[(char, Vec<char>)]| marks.iter().any(|(_, marks)| marks.contains(&HELD));
        prop_assert!(!held(&marks_of_the_primary(&mut engine.term)));
        let mut history = String::new();
        engine.write_history(&mut history);
        prop_assert!(!history.contains(HELD));
    }

    #[test]
    fn through_any_resizes_lines_of_text_keep_every_cell_that_draws_something_in_order(
        size in size(),
        actions in prop::collection::vec(prop_oneof![
            4 => text().prop_map(|text| Action::Text(text + "\r\n")),
            1 => (0u8..40).prop_map(Action::Lines),
            2 => (1u16..30, 1u16..12).prop_map(|(c, r)| Action::Resize(c, r)),
        ], 0..60),
        cuts in cuts(),
    ) {
        // Whole lines of text draw nothing below the cursor and leave every wide char its
        // spacer, so no reflow loses a cell, and leave the cursor where a line starts, where
        // what follows lands the same after a reflow that broke lines differently: every resize
        // is compared, not just the first.
        let mut engine = Engine::new(size, HistoryRows(ENGINE_ROWS));
        let mut full = FullHistory::new(size);
        for action in &actions {
            match (action.bytes(), action) {
                (Some(bytes), _) => feed(&mut engine, &mut full, &bytes, &cuts),
                (None, &Action::Resize(cols, rows)) => {
                    engine.resize(Size { cols, rows });
                    full.resize(Size { cols, rows });
                    prop_assert_eq!(engine.stats().overflows, 0);
                    assert_same_visible_cells(&engine, &full, i32::MAX, false, visible);
                }
                (None, _) => {}
            }
        }
    }

    #[test]
    fn through_any_resizes_coloured_lines_keep_every_cell_that_draws_something_or_a_background(
        size in size(),
        lines in prop::collection::vec(
            (any::<u8>(), any::<Option<u8>>(), any::<bool>(), 0usize..5, text(), any::<bool>()),
            0..40,
        ),
        resizes in prop::collection::vec((1u16..30, 1u16..12), 1..8),
        cuts in cuts(),
    ) {
        // Lines in a colour, or on the default background with an attribute a blank shows, their
        // rest erased to the background or not, so that runs of blanks in a colour or inverse or
        // underlined must stay too, as they were drawn. Each ends in the default pen: a line feed
        // in a colour fills the row under the cursor, which a reflow may drop (see
        // `may_drop_rows_below_the_cursor`). The output all comes first: after a reflow the
        // cursor's row may differ, and a wrap in a colour then fills a new row only on one side.
        let mut engine = Engine::new(size, HistoryRows(ENGINE_ROWS));
        let mut full = FullHistory::new(size);
        let mut stream = String::new();
        for (fg, bg, bold, attribute, text, erase) in lines {
            stream += &Action::Sgr(fg, bg.unwrap_or_default(), bold).bytes().unwrap_or_default();
            if bg.is_none() {
                stream += "\x1b[49m";
            }
            stream += ["", "\x1b[7m", "\x1b[4m", "\x1b[4:3m", "\x1b[9m"][attribute];
            stream += &text;
            if erase {
                stream += "\x1b[K";
            }
            stream += "\x1b[0m\r\n";
        }
        feed(&mut engine, &mut full, &stream, &cuts);
        for (cols, rows) in resizes {
            engine.resize(Size { cols, rows });
            full.resize(Size { cols, rows });
            prop_assert_eq!(engine.stats().overflows, 0);
            assert_same_visible_cells(&engine, &full, i32::MAX, false, coloured);
        }
    }

    #[test]
    fn through_any_resizes_the_cursor_stays_as_far_into_its_line(
        size in size(),
        lines in prop::collection::vec(text(), 0..20),
        prompt in text(),
        resizes in prop::collection::vec(
            ((1u16..30, 1u16..12), prop::option::of(narrow_text())), 1..8),
        cuts in cuts(),
    ) {
        cursor_stays_as_far_into_its_line(size, &lines, &prompt, &resizes, &cuts);
    }

    #[test]
    fn past_its_limit_the_store_keeps_the_newest_rows(
        size in size(),
        actions in prop::collection::vec(output(), 0..80),
        cuts in cuts(),
        limit in 0usize..60,
    ) {
        let (_, full) = run(size, &actions, &cuts);
        if full.alternate() {
            return Ok(());
        }
        let mut engine = Engine::new(size, HistoryRows(limit));
        let stream: String = actions.iter().filter_map(Action::bytes).collect();
        let mut rest = stream.as_bytes();
        for &cut in cuts.iter().cycle() {
            if rest.is_empty() {
                break;
            }
            let (piece, after) = rest.split_at(cut.min(rest.len()));
            engine.advance(piece);
            rest = after;
        }
        let encoded = |grid: &alacritty_terminal::Grid<Cell>| -> Vec<(String, Ending)> {
            let scrolled = grid.history_size();
            (0..scrolled)
                .map(|n| {
                    let mut text = String::new();
                    let ending = encode_row(&grid[scrollback_line(scrolled, n)], &mut text);
                    (text, ending)
                })
                .collect()
        };
        // What the engine keeps: the store and the row a drain leaves, unless it keeps none.
        let mut ours = engine.history.rows_for_test();
        if limit > 0 {
            ours.extend(encoded(engine.term.grid()));
        }
        let theirs = encoded(full.term.grid());
        prop_assert_eq!(ours.len(), theirs.len().min(limit));
        prop_assert_eq!(engine.stats().history_rows, ours.len());
        prop_assert_eq!(&ours[..], &theirs[theirs.len() - ours.len()..]);
    }
}
