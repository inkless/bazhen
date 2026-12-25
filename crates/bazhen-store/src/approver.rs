//! The automatic approver's switch, and who answers while it is on: the program a device confirmed
//! under its name, or Bazhen's own.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::programs::APPROVER;
use rusqlite::OptionalExtension as _;

use crate::events::Reads;
use crate::{ProgramError, Store};

/// The approver as it is at one time: another is not the same one, though it runs the same text,
/// once the switch was touched or its program confirmed anew between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approver {
    /// The row that switched it on.
    switched: i64,
    /// The row that confirmed its script; none for Bazhen's own.
    confirmed: Option<i64>,
}

/// Why the approver answered as it did.
#[derive(Clone, PartialEq, Eq)]
pub struct Because {
    pub words: String,
    /// The rules Bazhen's own answered by, as `AttentionAnswered` names them.
    pub rules: Option<String>,
}

impl std::fmt::Debug for Because {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Because")
            .field("words", &self.words.len())
            .field("rules", &self.rules)
            .finish()
    }
}

impl Approver {
    /// Whether it is a script the human confirmed, and not Bazhen's own.
    #[must_use]
    pub const fn is_script(self) -> bool {
        self.confirmed.is_some()
    }
}

impl Reads<'_> {
    /// Whether the approver is switched on.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn approver_on(self) -> rusqlite::Result<bool> {
        let newest = "SELECT is_on FROM approver_switch ORDER BY id DESC LIMIT 1";
        let on = self.0.query_row(newest, (), |row| row.get(0)).optional()?;
        Ok(on.unwrap_or(false))
    }

    /// The approver, while it is switched on: the script confirmed, or Bazhen's own where there is
    /// none. Once a script was stopped nothing answers until the switch is put on anew: a stop
    /// never sets another to answer.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn approver(self) -> rusqlite::Result<Option<Approver>> {
        self.0
            .query_row(
                "SELECT switch.id, iif(program.text IS NULL, NULL, program.id) FROM
                   (SELECT id, is_on, script FROM approver_switch ORDER BY id DESC LIMIT 1)
                     AS switch
                   LEFT JOIN
                   (SELECT id, text FROM program_confirmations WHERE name = ?
                    ORDER BY id DESC LIMIT 1) AS program
                 WHERE switch.is_on
                   AND (program.id IS NULL OR program.text IS NOT NULL OR program.id = switch.script)",
                [APPROVER],
                |row| {
                    Ok(Approver {
                        switched: row.get(0)?,
                        confirmed: row.get(1)?,
                    })
                },
            )
            .optional()
    }
}

impl Store {
    /// Switches the approver on from `device`, or off from anywhere where there is none, flushed to
    /// disk as it commits: lost to a crash, an off would leave it on. On opens a notice. As it is
    /// already, nothing is recorded.
    ///
    /// # Errors
    ///
    /// [`ProgramError`]; nothing is recorded then.
    pub fn switch_approver(&mut self, on_from: Option<&DeviceId>) -> Result<(), ProgramError> {
        self.write_durable(|w| {
            if w.reads().approver_on()? == on_from.is_some() {
                return Ok(());
            }
            if let Some(device) = on_from {
                w.asked_changed(device, "The automatic approver is asked first, set")?
                    .ok_or_else(|| ProgramError::NotPaired(device.clone()))?;
            }
            w.connection().execute(
                "INSERT INTO approver_switch (is_on, at, script) VALUES
                   (?, ?, (SELECT max(id) FROM program_confirmations WHERE name = ?))",
                (on_from.is_some(), crate::now(), APPROVER),
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{Confirmation, NewDevice};

    fn paired(store: &mut Store) -> DeviceId {
        let phone = NewDevice {
            name: "Phone".to_owned(),
            token_hash: "h".to_owned(),
            secure: true,
            origin: "https://h".to_owned(),
            address: None,
            forwarded: false,
        };
        store.pair_device(&phone).unwrap().device_id
    }

    fn script(name: &str, text: &str) -> Confirmation {
        Confirmation {
            name: name.to_owned(),
            file: "~/bin/x".to_owned(),
            time_limit_seconds: 60,
            sha256: format!("hash of {text}"),
            text: text.to_owned(),
        }
    }

    fn notices(store: &Store) -> Vec<(String, String)> {
        store
            .db
            .prepare("SELECT kind, summary FROM notices WHERE kind = 'asked_changed'")
            .unwrap()
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn is_another_once_it_was_off_or_another_text_was_confirmed() {
        let dir = TempDir::new("approver-another");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        store
            .confirm_program(&script(APPROVER, "x"), &phone)
            .unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        let first = store.reads().approver().unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        let on_again = store.reads().approver().unwrap();
        store
            .confirm_program(&script(APPROVER, "y"), &phone)
            .unwrap();
        let edited = store.reads().approver().unwrap();
        store
            .confirm_program(&script(APPROVER, "x"), &phone)
            .unwrap();
        let anew = store.reads().approver().unwrap();
        store.switch_approver(None).unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        let after_off = store.reads().approver().unwrap();
        assert_eq!(
            [
                first.is_some(),
                on_again == first,
                edited == first,
                anew == first,
                after_off == anew
            ],
            [true, true, false, false, false]
        );
    }

    #[test]
    fn opens_a_notice_as_it_is_switched_on_and_never_from_a_revoked_device() {
        let dir = TempDir::new("approver-notice");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        store.switch_approver(Some(&phone)).unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        store.switch_approver(None).unwrap();
        let told = notices(&store);
        store.revoke_device(phone.as_str()).unwrap();
        let revoked = store.switch_approver(Some(&phone));
        assert!(
            matches!(&revoked, Err(ProgramError::NotPaired(device)) if *device == phone),
            "{revoked:?}"
        );
        assert_eq!(
            told,
            [(
                "asked_changed".to_owned(),
                "The automatic approver is asked first, set on a device paired less than a \
                 minute ago: Phone"
                    .to_owned()
            )]
        );
        assert_eq!(
            (notices(&store), store.reads().approver_on().unwrap()),
            (told, false)
        );
    }

    #[test]
    fn is_nobody_after_a_stop_though_the_clock_went_back_since_the_switch() {
        let dir = TempDir::new("approver-clock");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        let one = script(APPROVER, "one");
        store.confirm_program(&one, &phone).unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        let ahead = "UPDATE approver_switch SET at = '9999-01-01T00:00:00.000Z'";
        let ahead = store.write_durable(|w| w.connection().execute(ahead, ()));
        assert_eq!(ahead.unwrap(), 1);
        store.stop_program(APPROVER, &phone).unwrap();
        assert_eq!(store.reads().approver().unwrap(), None);
    }

    #[test]
    fn is_bazhen_s_own_with_no_script_and_after_a_stop_only_once_switched_on_again() {
        let dir = TempDir::new("approver-own");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        let by = |store: &Store| store.reads().approver().unwrap().map(Approver::is_script);
        store
            .confirm_program(&script("other", "x"), &phone)
            .unwrap();
        let off = by(&store);
        store.switch_approver(Some(&phone)).unwrap();
        let own = by(&store);
        store
            .confirm_program(&script(APPROVER, "one"), &phone)
            .unwrap();
        let confirmed = by(&store);
        store.stop_program(APPROVER, &phone).unwrap();
        let stopped = by(&store);
        store.switch_approver(None).unwrap();
        let off_again = by(&store);
        store.switch_approver(Some(&phone)).unwrap();
        assert_eq!(
            [off, own, confirmed, stopped, off_again, by(&store)],
            [None, Some(false), Some(true), None, None, Some(false)]
        );
    }
}
