//! What is kept of the daily look for a newer Bazhen, in one row: the human's switch, the last look
//! and what it heard, and the version whose line they closed.

use bazhen_protocol::latest::{Latest, Released};
use bazhen_protocol::text::title_safe;
use jiff::Timestamp;
use rusqlite::OptionalExtension as _;

use crate::Writer;
use crate::events::Reads;

/// Why a look failed, until it is over: one that a stop or a crash cut short says so.
const UNFINISHED: &str = "it didn't finish";

/// What is kept. Each part is held to its form again as it is read: one that an older build or a hand
/// left in another is as if it wasn't there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updates {
    /// Whether the human wants the look.
    pub look: bool,
    /// When the last look began.
    pub looked_at: Option<Timestamp>,
    /// Why that look failed, in words of the daemon's own.
    pub failed: Option<String>,
    /// What the last look that didn't fail heard, and the version it names.
    pub heard: Option<(Released, Latest)>,
    /// The version whose line the human closed.
    pub closed: Option<Released>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            look: true,
            looked_at: None,
            failed: None,
            heard: None,
            closed: None,
        }
    }
}

impl Reads<'_> {
    /// What is kept of the looks.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn updates(self) -> rusqlite::Result<Updates> {
        let row = self.0.query_row(
            "SELECT look, looked_at, failed, heard, closed FROM updates",
            (),
            |row| {
                let text = |at: usize| row.get::<_, Option<String>>(at);
                Ok(Updates {
                    look: row.get(0)?,
                    looked_at: text(1)?.and_then(|at| at.parse().ok()),
                    failed: text(2)?.filter(|why| title_safe(why)),
                    heard: text(3)?.and_then(|heard| {
                        let latest = Latest::read(heard.as_bytes()).ok()?;
                        Some((latest.checked().ok()?, latest))
                    }),
                    closed: text(4)?.and_then(|version| Released::parse(&version)),
                })
            },
        );
        Ok(row.optional()?.unwrap_or_default())
    }
}

impl Writer<'_> {
    /// Records whether the human wants the look.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn switch_look(&self, on: bool) -> rusqlite::Result<()> {
        self.keep("look", on)
    }

    /// Records that a look begins at `now`, before it asks anything, so that one cut short counts as
    /// one.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn look_began(&self, now: Timestamp) -> rusqlite::Result<()> {
        self.keep("looked_at", format!("{now:.3}"))?;
        self.keep("failed", UNFINISHED)
    }

    /// Records what the look heard.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn look_heard(&self, latest: &Latest) -> rusqlite::Result<()> {
        let written = serde_json::to_string(latest)
            .map_err(|err| rusqlite::Error::ToSqlConversionFailure(err.into()))?;
        self.keep("heard", written)?;
        self.keep("failed", None::<String>)
    }

    /// Records that the look failed, and `why`. What was heard before stays.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn look_failed(&self, why: &str) -> rusqlite::Result<()> {
        self.keep("failed", why)
    }

    /// Records that the human closed the line that says `version` is here, if that is the one last heard
    /// of: a page may show an older line a moment longer.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn close_update(&self, version: Released) -> rusqlite::Result<()> {
        let kept = Reads(self.connection()).updates()?;
        if kept.heard.is_some_and(|(heard, _)| heard == version) {
            self.keep("closed", version.to_string())?;
        }
        Ok(())
    }

    /// Keeps `value` as `column`, also where the row itself was taken away.
    fn keep(&self, column: &'static str, value: impl rusqlite::ToSql) -> rusqlite::Result<()> {
        let kept = format!(
            "INSERT INTO updates (id, {column}) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET {column} = ?1"
        );
        self.connection().execute(&kept, [value])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{AppendError, Store};

    fn latest(version: &str) -> Latest {
        Latest {
            version: version.to_owned(),
            date: "2027-02-14".to_owned(),
            news: vec!["One press.".to_owned()],
            holder: "1.0".to_owned(),
        }
    }

    fn version(text: &str) -> Released {
        Released::parse(text).unwrap()
    }

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn write(store: &mut Store, write: impl FnOnce(&Writer<'_>) -> rusqlite::Result<()>) {
        let written = store.write(|w| Ok::<_, AppendError>(write(w)?));
        written.unwrap();
    }

    #[test]
    fn keeps_each_part_of_a_look_over_a_restart() {
        let dir = TempDir::new("updates-kept");
        let path = dir.db("a.db");
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.reads().updates(), Ok(Updates::default()));
        write(&mut store, |w| {
            w.look_began(at("2027-02-15T09:12:00Z"))?;
            w.look_heard(&latest("0.3.0"))?;
            w.close_update(version("0.3.0"))?;
            w.switch_look(false)
        });
        drop(store);
        let kept = Store::open(&path).unwrap().reads().updates().unwrap();
        assert_eq!(
            kept,
            Updates {
                look: false,
                looked_at: Some(at("2027-02-15T09:12:00Z")),
                failed: None,
                heard: Some((version("0.3.0"), latest("0.3.0"))),
                closed: Some(version("0.3.0")),
            }
        );
    }

    #[test]
    fn keeps_what_was_heard_before_through_a_look_that_fails_or_never_ends() {
        let dir = TempDir::new("updates-failed");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        write(&mut store, |w| w.look_heard(&latest("0.3.0")));
        let mut after = |step: &dyn Fn(&Writer<'_>) -> rusqlite::Result<()>| {
            write(&mut store, step);
            let kept = store.reads().updates().unwrap();
            (kept.failed, kept.heard.map(|(version, _)| version))
        };
        let heard = Some(version("0.3.0"));
        assert_eq!(
            [
                after(&|w| w.look_began(at("2027-02-15T09:12:00Z"))),
                after(&|w| w.look_failed("it took too long")),
                after(&|w| w.look_heard(&latest("0.4.0"))),
            ],
            [
                (Some(UNFINISHED.to_owned()), heard),
                (Some("it took too long".to_owned()), heard),
                (None, Some(version("0.4.0"))),
            ]
        );
    }

    #[test]
    fn reads_what_isnt_of_its_form_as_if_it_wasnt_there() {
        let dir = TempDir::new("updates-by-hand");
        let store = Store::open(&dir.db("a.db")).unwrap();
        let by_hand = |heard: &str| {
            store
                .db
                .execute(
                    "UPDATE updates SET looked_at = 'today', failed = ?, heard = ?, closed = 'v1'",
                    ["a\u{202e}b", heard],
                )
                .unwrap();
            store.reads().updates()
        };
        let hidden = serde_json::to_string(&Latest {
            news: vec!["a\u{202e}b".to_owned()],
            ..latest("0.3.0")
        });
        for heard in ["", "{}", &hidden.unwrap(), r#"{"version":"0.3.0"}"#] {
            assert_eq!(by_hand(heard), Ok(Updates::default()), "{heard}");
        }
    }

    #[test]
    fn closes_the_line_of_the_version_last_heard_of_and_no_other() {
        let dir = TempDir::new("updates-closed");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let mut closed_after = |step: &dyn Fn(&Writer<'_>) -> rusqlite::Result<()>| {
            write(&mut store, step);
            store.reads().updates().unwrap().closed
        };
        let old = Some(version("0.3.0"));
        assert_eq!(
            [
                closed_after(&|w| w.close_update(version("0.3.0"))),
                closed_after(&|w| w.look_heard(&latest("0.3.0"))),
                closed_after(&|w| w.close_update(version("0.3.0"))),
                closed_after(&|w| w.look_heard(&latest("0.4.0"))),
                closed_after(&|w| w.close_update(version("0.3.0"))),
                closed_after(&|w| w.close_update(version("0.4.0"))),
                closed_after(&|w| w.close_update(version("0.3.0"))),
            ],
            [
                None,
                None,
                old,
                old,
                old,
                Some(version("0.4.0")),
                Some(version("0.4.0"))
            ]
        );
    }

    #[test]
    fn goes_on_where_the_row_was_taken_away() {
        let dir = TempDir::new("updates-no-row");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        store.db.execute("DELETE FROM updates", ()).unwrap();
        assert_eq!(store.reads().updates(), Ok(Updates::default()));
        write(&mut store, |w| w.look_began(at("2027-02-15T09:12:00Z")));
        let kept = store.reads().updates().unwrap();
        assert_eq!(
            (kept.look, kept.looked_at),
            (true, Some(at("2027-02-15T09:12:00Z")))
        );
    }
}
