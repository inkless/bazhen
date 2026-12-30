//! The automatic approver's switch.

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::notices::PROGRAM_FAILED;
use rusqlite::OptionalExtension as _;

use crate::events::Reads;
use crate::{AppendError, Store};

/// The approver as it was switched on: once the switch was touched, on again is another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approver {
    /// The row that switched it on.
    switched: i64,
}

/// Why the approver answered as it did.
#[derive(Clone, PartialEq, Eq)]
pub struct Because {
    pub words: String,
    /// The rules it answered by, as `AttentionAnswered` names them.
    pub rules: String,
}

impl std::fmt::Debug for Because {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Because")
            .field("words", &self.words.len())
            .field("rules", &self.rules)
            .finish()
    }
}

/// Why the approver wasn't switched.
#[derive(Debug, thiserror::Error)]
pub enum SwitchError {
    #[error("device {0} isn't paired")]
    NotPaired(DeviceId),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl Reads<'_> {
    /// Whether the approver is switched on.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn approver_on(self) -> rusqlite::Result<bool> {
        Ok(self.approver()?.is_some())
    }

    /// The approver, while it is switched on.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn approver(self) -> rusqlite::Result<Option<Approver>> {
        let newest = "SELECT id, is_on FROM approver_switch ORDER BY id DESC LIMIT 1";
        let row = self
            .0
            .query_row(newest, (), |row| Ok((row.get(0)?, row.get::<_, bool>(1)?)));
        let newest = row.optional()?;
        Ok(newest.and_then(|(switched, on)| on.then_some(Approver { switched })))
    }
}

impl Store {
    /// Switches the approver on from `device`, or off from anywhere where there is none, flushed to
    /// disk as it commits: lost to a crash, an off would leave it on. On opens a notice. As it is
    /// already, nothing is recorded.
    ///
    /// # Errors
    ///
    /// [`SwitchError`]; nothing is recorded then.
    pub fn switch_approver(&mut self, on_from: Option<&DeviceId>) -> Result<(), SwitchError> {
        self.write_durable(|w| {
            if w.reads().approver_on()? == on_from.is_some() {
                return Ok(());
            }
            if let Some(device) = on_from {
                w.asked_changed(device, "The automatic approver is asked first, set")?
                    .ok_or_else(|| SwitchError::NotPaired(device.clone()))?;
            }
            w.connection().execute(
                "INSERT INTO approver_switch (is_on, at) VALUES (?, ?)",
                (on_from.is_some(), crate::now()),
            )?;
            Ok(())
        })
    }

    /// Opens a notice that the automatic approver fails, last as `how` says, so a request came to the
    /// human, unless one of that is open; whether it opened one.
    ///
    /// # Errors
    ///
    /// [`AppendError`]; no notice is opened then.
    pub fn approver_failed(&mut self, how: &str) -> Result<bool, AppendError> {
        self.fails(PROGRAM_FAILED, "The automatic approver", how)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewDevice;
    use crate::testing::TempDir;

    fn paired(store: &mut Store) -> DeviceId {
        let phone = NewDevice {
            name: "Phone".to_owned(),
            public_key: [7; 65],
            origin: "https://h".to_owned(),
        };
        store.pair_device(&phone).unwrap().device_id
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
    fn is_another_once_it_was_off_between() {
        let dir = TempDir::new("approver-another");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store);
        let mut switched = |on: bool| {
            store.switch_approver(on.then_some(&phone)).unwrap();
            store.reads().approver().unwrap()
        };
        let (first, pressed_again) = (switched(true), switched(true));
        let (off, anew) = (switched(false), switched(true));
        assert!(first.is_some() && anew.is_some());
        assert_eq!((pressed_again, off), (first, None));
        assert_ne!(anew, first);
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
            matches!(&revoked, Err(SwitchError::NotPaired(device)) if *device == phone),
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
            (notices(&store), store.reads().approver().unwrap()),
            (told, None)
        );
    }
}
