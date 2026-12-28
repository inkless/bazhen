//! The one theme: what the human chose for every page and terminal, and what terminals look like.

use bazhen_protocol::shells::TuiTheme;
use bazhen_protocol::theme::{Colours, Theme};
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

/// How terminals are drawn, and new ones start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drawn {
    /// Light or dark.
    pub look: TuiTheme,
    /// Whose light or dark, as pages are drawn in too.
    pub colours: Colours,
}

impl Reads<'_> {
    /// How terminals are drawn. Colours this build doesn't know, as a newer one left them, are read
    /// as the default and stay in the row: no terminal starts without this answer.
    ///
    /// # Errors
    ///
    /// As [`Self::themed`]'s.
    pub fn drawn(self) -> rusqlite::Result<Drawn> {
        let name: String = self
            .0
            .query_row("SELECT colours FROM theme", (), |row| row.get(0))?;
        let colours = Colours::parse(&name).unwrap_or_else(|| {
            let default = Colours::default();
            tracing::warn!(
                "bazhen: the colours chosen, {name:?}, aren't in this build: {} are drawn",
                default.as_str()
            );
            default
        });
        let look = self.themed()?.look;
        Ok(Drawn { look, colours })
    }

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

    /// Records that the human chose `colours`, in which the theme stays light or dark as it is.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn choose_colours(&self, colours: Colours) -> rusqlite::Result<()> {
        self.connection()
            .execute("UPDATE theme SET colours = ?", [colours.as_str()])?;
        Ok(())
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

    #[test]
    fn keeps_the_colours_chosen_apart_from_light_and_dark() {
        let dir = TempDir::new("theme-colours");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let first = store.reads().drawn().unwrap();
        let chosen = store.write(|w| {
            w.choose_theme(Theme::Light)?;
            w.choose_colours(Colours::Gruvbox)?;
            let light = w.reads().drawn()?;
            w.choose_theme(Theme::Dark)?;
            Ok::<_, AppendError>([light, w.reads().drawn()?])
        });
        let gruvbox = |look| Drawn {
            look,
            colours: Colours::Gruvbox,
        };
        assert_eq!(
            (first.colours, chosen.unwrap()),
            (Colours::Bazhen, [gruvbox(Light), gruvbox(Dark)])
        );
    }

    #[test]
    fn draws_colours_this_build_does_not_know_in_bazhens_own_and_keeps_their_name() {
        let dir = TempDir::new("theme-unknown-colours");
        let store = Store::open(&dir.db("a.db")).unwrap();
        let from_a_newer_build =
            "UPDATE theme SET chosen = 'light', look = 'light', colours = 'clay'";
        store.db.execute(from_a_newer_build, ()).unwrap();
        let expected = Drawn {
            look: Light,
            colours: Colours::Bazhen,
        };
        assert_eq!(store.reads().drawn(), Ok(expected));
        let kept = crate::fixture::rows(&store.db, "SELECT colours FROM theme", ());
        assert_eq!(kept, [serde_json::json!({ "colours": "clay" })]);
    }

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
