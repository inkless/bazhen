//! The one theme: what the human chose for every page and terminal, and what terminals look like.

use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::theme::Theme;
use rusqlite::types::Type;

use crate::Writer;
use crate::events::Reads;

/// The theme as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Themed {
    pub chosen: Theme,
    /// What terminals are drawn in and new ones start in.
    pub look: TuiTheme,
}

impl Reads<'_> {
    /// The theme as it stands.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, and for a row that names no theme.
    pub fn themed(self) -> rusqlite::Result<Themed> {
        self.0
            .query_row("SELECT chosen, look FROM theme", (), |row| {
                let unread = |at: usize| {
                    let why = "it names no theme".into();
                    rusqlite::Error::FromSqlConversionFailure(at, Type::Text, why)
                };
                Ok(Themed {
                    chosen: Theme::parse(&row.get::<_, String>(0)?).ok_or_else(|| unread(0))?,
                    look: TuiTheme::parse(&row.get::<_, String>(1)?).ok_or_else(|| unread(1))?,
                })
            })
    }
}

impl Writer<'_> {
    /// Records that the human chose `theme`: terminals take its look, or under `System` keep the one
    /// they have until a page says otherwise.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn choose_theme(&self, theme: Theme) -> rusqlite::Result<Themed> {
        self.connection().execute(
            "UPDATE theme SET chosen = ?, look = coalesce(?, look)",
            (theme.as_str(), theme.look().map(TuiTheme::as_str)),
        )?;
        self.reads().themed()
    }

    /// Records that the page the human is using looks as `look`, which only `System` has terminals
    /// take.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn use_page_look(&self, look: TuiTheme) -> rusqlite::Result<Themed> {
        self.connection().execute(
            "UPDATE theme SET look = ? WHERE chosen = ?",
            (look.as_str(), Theme::System.as_str()),
        )?;
        self.reads().themed()
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::shells::TuiTheme::{Dark, Light};

    use super::*;
    use crate::testing::TempDir;
    use crate::{AppendError, Store};

    enum Said {
        Chose(Theme),
        Uses(TuiTheme),
    }

    #[test]
    fn has_terminals_take_the_page_in_use_under_system_alone() {
        let dir = TempDir::new("theme-look");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let mut look_after = |said: Said| {
            let write = store.write(|w| {
                Ok::<_, AppendError>(match said {
                    Said::Chose(theme) => w.choose_theme(theme)?,
                    Said::Uses(look) => w.use_page_look(look)?,
                })
            });
            let written = write.unwrap();
            assert_eq!(store.reads().themed().unwrap(), written);
            (written.chosen, written.look)
        };
        let steps = [
            (Said::Uses(Light), (Theme::System, Light)),
            (Said::Chose(Theme::Dark), (Theme::Dark, Dark)),
            (Said::Uses(Light), (Theme::Dark, Dark)),
            (Said::Chose(Theme::System), (Theme::System, Dark)),
            (Said::Uses(Light), (Theme::System, Light)),
            (Said::Chose(Theme::Light), (Theme::Light, Light)),
        ];
        for (at, (said, then)) in steps.into_iter().enumerate() {
            assert_eq!(look_after(said), then, "step {at}");
        }
    }
}
