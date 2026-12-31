//! The views' builders: each reads what one screen draws from the store, its rows worked out,
//! for the caller to read in one transaction so its lists agree.

use unicode_segmentation::UnicodeSegmentation as _;

pub(crate) mod agent;
pub(crate) mod agent_list;
pub(crate) mod agent_names;
pub(crate) mod needs_you;
pub(crate) mod recent_folders;
pub(crate) mod shell;
pub(crate) mod shell_list;

/// Who a view is built for, which decides what of it they are shown. A view is for the human
/// only: no agent is served one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewerClass {
    /// The owner, on this machine.
    Owner,
    /// A paired device: it is shown what the owner is, but a notice is the owner's to dismiss.
    Device,
}

/// `text` cut to at most `max` bytes as JSON writes it, at a grapheme's edge, each control
/// character a space: a quote or a backslash counts the two bytes it is written as, and no
/// character is left to be written as a six-byte escape. For text one row of a view shows, which may
/// be anything a person or an agent wrote.
#[must_use]
pub fn cut(text: &str, max: usize) -> String {
    let mut cut = String::new();
    let mut written = 0;
    for grapheme in text.graphemes(true) {
        let grapheme: String = grapheme
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        written += grapheme.len() + grapheme.matches(['"', '\\']).count();
        if written > max {
            break;
        }
        cut.push_str(&grapheme);
    }
    cut
}

/// `text` cut to at most `max` bytes as JSON writes it, at a grapheme's edge, and otherwise as it
/// is, its lines and control characters kept: what a person decides on must not read as something
/// else. None when it fits whole.
#[must_use]
pub fn cut_exact(text: &str, max: usize) -> Option<&str> {
    let mut written = 0;
    for (at, grapheme) in text.grapheme_indices(true) {
        written += grapheme.chars().map(json_bytes).sum::<usize>();
        if written > max {
            return text.get(..at);
        }
    }
    None
}

/// How many bytes JSON writes `c` as, inside a string.
fn json_bytes(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        '\0'..='\u{1f}' => 6,
        _ => c.len_utf8(),
    }
}

impl crate::Reads<'_> {
    /// `read`, in one transaction, given the id of the latest event as of it: every view `read`
    /// builds is as of that event, and their lists agree.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, beginning or ending the transaction or reading the latest event.
    pub fn as_of<T>(self, read: impl FnOnce(u64, crate::Reads<'_>) -> T) -> rusqlite::Result<T> {
        let tx = self.0.unchecked_transaction()?;
        let reads = crate::Reads(&tx);
        let read = read(reads.latest_event_id()?, reads);
        tx.finish()?;
        Ok(read)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    #[error("a stored row doesn't read as the protocol's: {0}")]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Snapshot(#[from] crate::SnapshotError),
}

impl From<serde_json::Error> for ViewError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{cut_exact, json_bytes};

    #[test]
    fn counts_each_character_as_json_writes_it() {
        let wrong: Vec<char> = ('\0'..='\u{ff}')
            .chain(['\u{2028}', '\u{fffd}', '\u{1f600}'])
            .filter(|c| serde_json::to_string(c).unwrap().len() - 2 != json_bytes(*c))
            .collect();
        assert_eq!(wrong, [] as [char; 0]);
    }

    #[test]
    fn cuts_at_a_graphemes_edge_and_keeps_lines_and_control_characters() {
        assert_eq!(cut_exact("a\n\u{1}b", 10), None);
        assert_eq!(cut_exact("a\n\u{1}b", 9), Some("a\n\u{1}"));
        assert_eq!(cut_exact("ae\u{301}", 3), Some("a"));
        assert_eq!(cut_exact("\u{1f600}", 3), Some(""));
    }
}
