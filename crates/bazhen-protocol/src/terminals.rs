//! A terminal's screen, read as text.

use serde::{Deserialize, Serialize};

/// The most rows of history a screen read may ask for (`SCREEN_HISTORY_MAX`).
pub const SCREEN_HISTORY_MAX: u32 = 10_000;

/// `GET /v1/terminals/:id/screen`: the newest rows of history asked for, then the screen shown,
/// a line a row, each ended by `\n`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "TerminalScreen")]
pub struct TerminalScreen {
    /// No control but the newline ending each row, as the daemon sends it.
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::ScreenText"))]
    pub text: String,
    /// How many of its rows are history.
    pub history: u64,
}

/// The text by its length alone: a screen shows what a human typed, and may hold a secret.
impl std::fmt::Debug for TerminalScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalScreen")
            .field("text", &self.text.len())
            .field("history", &self.history)
            .finish()
    }
}

crate::object::objects!(TerminalScreen,);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_shows_how_long_its_text_is_but_never_the_text() {
        let screen = TerminalScreen {
            text: "$ export TOKEN=s3cret\n".to_owned(),
            history: 4,
        };
        for shown in [format!("{screen:?}"), format!("{screen:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            assert!(shown.contains("text: 22"), "{shown}");
            assert!(shown.contains("history: 4"), "{shown}");
        }
    }
}
