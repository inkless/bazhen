//! The automatic approver's switch, and whether it answers now: while it is on and a device has
//! confirmed a program under its name.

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
    /// The row that confirmed its program.
    confirmed: i64,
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

    /// The approver, while it is switched on and its program is confirmed.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn approver(self) -> rusqlite::Result<Option<Approver>> {
        self.0
            .query_row(
                "SELECT switch.id, program.id FROM
                   (SELECT id, is_on FROM approver_switch ORDER BY id DESC LIMIT 1) AS switch,
                   (SELECT id, text FROM program_confirmations WHERE name = ?
                    ORDER BY id DESC LIMIT 1) AS program
                 WHERE switch.is_on AND program.text IS NOT NULL",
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
                "INSERT INTO approver_switch (is_on, at) VALUES (?, ?)",
                (on_from.is_some(), crate::now()),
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
    fn answers_only_while_it_is_on_and_a_program_of_its_name_is_confirmed() {
        let dir = TempDir::new("approver-in-force");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        let answers = |store: &Store| {
            let reads = store.reads();
            (
                reads.approver_on().unwrap(),
                reads.approver().unwrap().is_some(),
            )
        };
        let mut seen = vec![answers(&store)];
        store
            .confirm_program(&script("other", "x"), &phone)
            .unwrap();
        store.switch_approver(Some(&phone)).unwrap();
        seen.push(answers(&store));
        store
            .confirm_program(&script(APPROVER, "x"), &phone)
            .unwrap();
        seen.push(answers(&store));
        store.switch_approver(None).unwrap();
        seen.push(answers(&store));
        store.switch_approver(Some(&phone)).unwrap();
        store.stop_program(APPROVER, &phone).unwrap();
        seen.push(answers(&store));
        assert_eq!(
            seen,
            [
                (false, false),
                (true, false),
                (true, true),
                (false, false),
                (true, false)
            ]
        );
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
}
