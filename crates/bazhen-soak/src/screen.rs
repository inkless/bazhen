//! A snapshot as a viewer draws it, on the holder's own engine: the marker numbers an attach saw,
//! and the screen a seam compares.

use bazhen_holder_engine::{Engine, HistoryRows, Size};
use bazhen_protocol::stream::HISTORY_LINES;

use crate::event::{MarkerRun, number};
use crate::worker::markers_in;

/// Every view's size, and so every terminal's: the first driving view sizes a shell.
pub const SIZE: Size = Size {
    cols: 120,
    rows: 40,
};

/// What the cursor is drawn as: a char no worker prints, inserted where the cursor stands, so a
/// row's text shows where it was without losing the cell it was on.
const CURSOR: char = '\u{e000}';

/// The most text a snapshot is read as: far past `HISTORY_LINES` rows at any width a view has.
const MOST_TEXT: usize = 256 << 20;

/// The rows `bytes` draw, the newest `history` rows of history first, with the cursor drawn as
/// `CURSOR`, a line each.
fn drawn(bytes: &[u8], size: Size, history: usize) -> String {
    let rows = usize::try_from(HISTORY_LINES).unwrap_or(usize::MAX);
    let mut engine = Engine::new(size, HistoryRows(rows));
    engine.advance(bytes);
    let mut cursor = [0; 4];
    let cursor = CURSOR.encode_utf8(&mut cursor);
    // IRM: the cursor's char goes in where it stands, and what was there moves right.
    engine.advance(format!("\x1b[4h{cursor}\x1b[4l").as_bytes());
    let mut text = String::new();
    // Past the most a snapshot draws, so it never is too large.
    let _ = engine.text(history, MOST_TEXT, &mut text);
    text
}

/// A snapshot's text split at its cursor's line: the whole lines above it, each ending in a
/// newline, and what the cursor's line holds up to the later of the cursor and its last cell
/// written. That line's end is the stream's to write: a marker the snapshot cut short there is
/// finished by the stream, and one the snapshot cut between its CR and its LF, the cursor back at
/// the line's start, is ended by it. So the line goes before the stream, whole, where the cursor
/// stands.
#[must_use]
pub fn split_at_cursor(bytes: &[u8], size: Size) -> (String, String) {
    let text = drawn(bytes, size, usize::MAX);
    let at = text.find(CURSOR).unwrap_or(text.len());
    let (before, after) = text.split_at(at);
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let (above, head) = before.split_at(start);
    let tail = after.get(CURSOR.len_utf8()..).unwrap_or_default();
    let tail = tail.split('\n').next().unwrap_or_default();
    (above.to_owned(), format!("{head}{tail}"))
}

/// The visible screen and cursor `bytes` draw, to compare cell by cell.
#[must_use]
pub fn screen_of(bytes: &[u8], size: Size) -> String {
    drawn(bytes, size, 0)
}

/// `numbers` as runs of consecutive numbers, in the order seen: expanded, the runs are `numbers`
/// again. A flood's attach sees millions of markers, which as runs are one or two.
#[must_use]
pub fn marker_runs(numbers: &[u64]) -> Vec<MarkerRun> {
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for &n in numbers {
        match runs.last_mut() {
            Some((_, last)) if last.checked_add(1) == Some(n) => *last = n,
            _ => runs.push((n, n)),
        }
    }
    runs.into_iter()
        .map(|(first, last)| [number(first), number(last)])
        .collect()
}

/// What an attach saw: the markers of `name` in its snapshot, then in the stream after it.
#[must_use]
pub fn attach_markers(
    name: &str,
    snapshot: &[u8],
    stream: &[u8],
    size: Size,
) -> (Vec<MarkerRun>, Vec<MarkerRun>) {
    let (above, line) = split_at_cursor(snapshot, size);
    let streamed = format!("{line}{}", String::from_utf8_lossy(stream));
    (
        marker_runs(&markers_in(&above, name)),
        marker_runs(&markers_in(&streamed, name)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::marker;

    const SMALL: Size = Size { cols: 40, rows: 8 };

    /// As a PTY's output processing writes it: every newline after a CR.
    fn pty(text: &str) -> Vec<u8> {
        text.replace('\n', "\r\n").into_bytes()
    }

    fn split(text: &str) -> (String, String) {
        split_at_cursor(text.as_bytes(), SMALL)
    }

    #[test]
    fn splits_at_the_cursors_line_keeping_a_space_it_stands_after_and_reaching_into_history() {
        assert_eq!(
            split("one\r\ntwo\r\n#soak r1 4"),
            ("one\ntwo\n".to_owned(), "#soak r1 4".to_owned())
        );
        let lines: String = (0..12)
            .map(|i| "l".to_owned() + &i.to_string() + "\r\n")
            .collect();
        let (above, line) = split(&format!("{lines}#soak r1 "));
        assert!(above.starts_with("l0\nl1\n"), "{above:?}");
        assert_eq!(line, "#soak r1 ");
        // Cut between its CR and LF: the cursor at the line's start, its text right of it.
        assert_eq!(
            split("one\r\n#soak f2 8\r"),
            ("one\n".to_owned(), "#soak f2 8".to_owned())
        );
    }

    #[test]
    fn reads_a_marker_the_snapshot_cut_as_the_streams_once() {
        let runs =
            |snapshot: &[u8], stream: &[u8], name| attach_markers(name, snapshot, stream, SMALL);
        let cut_short = pty(&format!(
            "{}{}#soak r1 4",
            marker("r1", 40),
            marker("r1", 41)
        ));
        let rest = pty(&format!("2\r\n{}", marker("r1", 43)));
        assert_eq!(
            runs(&cut_short, &rest, "r1"),
            (vec![[40.0, 41.0]], vec![[42.0, 43.0]])
        );
        let mut cut_at_cr = pty(&format!("{}{}", marker("f2", 7), marker("f2", 8)));
        cut_at_cr.truncate(cut_at_cr.len() - 2);
        let rest = [b"\r\n".as_slice(), &pty(&marker("f2", 9))].concat();
        assert_eq!(
            runs(&cut_at_cr, &rest, "f2"),
            (vec![[7.0, 7.0]], vec![[8.0, 9.0]])
        );
        let past_screen: String = (1..=9).map(|i| marker("f1", i)).collect();
        assert_eq!(
            runs(&pty(&past_screen), b"", "f1"),
            (vec![[1.0, 9.0]], vec![])
        );
    }

    #[test]
    fn draws_the_same_screen_the_same_and_tells_a_cell_or_the_cursor_apart() {
        let screen = |text: &str| screen_of(text.as_bytes(), SMALL);
        let drawn = screen("ab\r\ncd");
        assert_eq!(screen("xb\r\ncd\x1b[1;1Ha\x1b[2;3H"), drawn);
        assert_ne!(screen("ab\r\nce"), drawn);
        assert_ne!(screen("ab\r\ncd\x1b[1;1H"), drawn);
    }

    #[test]
    fn runs_markers_as_consecutive_numbers_in_the_order_seen() {
        assert_eq!(
            marker_runs(&[3, 4, 5, 9, 2, 3]),
            [[3.0, 5.0], [9.0, 9.0], [2.0, 3.0]]
        );
        assert_eq!(marker_runs(&[]), Vec::<MarkerRun>::new());
    }
}
