//! What a terminal's bytes show, read by the holder's own engine as a browser reads a view's.

use bazhen_holder_engine::{Engine, HistoryRows};
use bazhen_protocol::stream::HISTORY_LINES;

use super::Res;
use super::view::Size;

/// Past any screen and history a test's terminal holds, as text.
const MOST_TEXT: usize = 64 << 20;

/// What bytes show on a terminal of a size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    /// The history's rows, oldest first, then the screen's, with the blanks a row ends in and the
    /// empty rows the screen ends in left out.
    pub(crate) lines: Vec<String>,
    /// How many of `lines` are history.
    pub(crate) history: usize,
    /// Where the cursor is: column and row on the screen, from zero.
    pub(crate) cursor: (u16, u16),
}

impl Shown {
    pub(crate) fn screen(&self) -> &[String] {
        self.lines.get(self.history..).unwrap_or_default()
    }
}

/// What `bytes` show on a terminal of `size` that keeps as much history as a view does.
pub(crate) fn replay(bytes: &[u8], size: Size) -> Res<Shown> {
    replay_resized(bytes, size, &[])
}

/// As [`replay`], with the terminal taking each of `resizes` once it has read that many of
/// `bytes`, as a browser does.
pub(crate) fn replay_resized(bytes: &[u8], size: Size, resizes: &[(usize, Size)]) -> Res<Shown> {
    let mut engine = Engine::new(
        bazhen_holder_engine::Size {
            cols: size.cols,
            rows: size.rows,
        },
        HistoryRows(usize::try_from(HISTORY_LINES)?),
    );
    let mut read = 0;
    for &(at, to) in resizes {
        engine.advance(
            bytes
                .get(read..at)
                .ok_or("a resize out of the output's order")?,
        );
        engine.resize(bazhen_holder_engine::Size {
            cols: to.cols,
            rows: to.rows,
        });
        read = at;
    }
    engine.advance(bytes.get(read..).unwrap_or_default());
    drop(engine.take_replies());
    engine.advance(b"\x1b[6n");
    let report = String::from_utf8(engine.take_replies())?;
    let cursor = report
        .strip_prefix("\x1b[")
        .and_then(|r| r.strip_suffix('R'))
        .and_then(|r| r.split_once(';'))
        .and_then(|(row, col)| {
            Some((
                col.parse::<u16>().ok()?.checked_sub(1)?,
                row.parse::<u16>().ok()?.checked_sub(1)?,
            ))
        })
        .ok_or_else(|| format!("the engine reported its cursor as {report:?}"))?;
    let mut text = String::new();
    let history = engine
        .text(usize::MAX, MOST_TEXT, &mut text)
        .map_err(|_| "the screen alone is past the text's bound")?;
    Ok(Shown {
        lines: text.lines().map(str::to_owned).collect(),
        history,
        cursor,
    })
}
