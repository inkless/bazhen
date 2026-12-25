//! The programs paired devices confirmed: what runs under each name until a device confirms
//! another or stops it. A row is never changed, so each confirmation stays for the human to see,
//! and each opens a notice in the same transaction. A program that keeps failing opens one too. The
//! list of who is asked is kept as they are, under its file's name, which can't be a program's.

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::ids::{DeviceId, NoticeId};
use bazhen_protocol::notices::{ASKED_CHANGED, PROGRAM_CONFIRMED, PROGRAM_FAILED, PROGRAM_STOPPED};
use bazhen_protocol::programs::is_program_name;
use bazhen_protocol::time::timestamp_ms;
use rusqlite::{OptionalExtension, Row};

use crate::events::Reads;
use crate::{AppendError, NewEvent, Store, Writer};

/// A pairing is told in the notice while it is younger than this: the human would remember one
/// they made.
const NEWLY_PAIRED_MS: i64 = 60 * 60 * 1000;

/// What a device confirms: `sha256` is `text`'s, in hex.
#[derive(Clone, PartialEq, Eq)]
pub struct Confirmation {
    pub name: String,
    /// As `config.toml` names it.
    pub file: String,
    pub time_limit_seconds: u32,
    pub sha256: String,
    pub text: String,
}

/// By everything but its text, which is a file of the user's.
impl std::fmt::Debug for Confirmation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Confirmation")
            .field("name", &self.name)
            .field("file", &self.file)
            .field("time_limit_seconds", &self.time_limit_seconds)
            .field("sha256", &self.sha256)
            .field("text", &self.text.len())
            .finish()
    }
}

/// A confirmation or a stop, as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramChange {
    pub id: i64,
    pub name: String,
    pub file: String,
    pub time_limit_seconds: u32,
    pub sha256: String,
    /// Whether it stopped the program.
    pub stopped: bool,
    pub at: String,
    pub device_id: String,
    pub device_name: String,
    pub device_paired_at: String,
}

/// Why a program was neither confirmed nor stopped.
#[derive(Debug, thiserror::Error)]
pub enum ProgramError {
    #[error("device {0} isn't paired")]
    NotPaired(DeviceId),
    #[error("no program {0} is confirmed")]
    NotConfirmed(String),
    #[error("can't mint an id: {0}")]
    Random(#[from] std::io::Error),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

const CHANGE: &str = "SELECT id, name, file, time_limit_seconds, sha256, text IS NULL, at,
    device_id, device_name, device_paired_at FROM program_confirmations";

fn change(row: &Row<'_>) -> rusqlite::Result<ProgramChange> {
    Ok(ProgramChange {
        id: row.get(0)?,
        name: row.get(1)?,
        file: row.get(2)?,
        time_limit_seconds: row.get(3)?,
        sha256: row.get(4)?,
        stopped: row.get(5)?,
        at: row.get(6)?,
        device_id: row.get(7)?,
        device_name: row.get(8)?,
        device_paired_at: row.get(9)?,
    })
}

impl Store {
    /// Records that `device` confirmed a program, flushed to disk as it commits, with its notice.
    /// What is in force already is confirmed again without a row or a notice.
    ///
    /// # Errors
    ///
    /// [`ProgramError`]; nothing is recorded then.
    pub fn confirm_program(
        &mut self,
        confirmed: &Confirmation,
        device: &DeviceId,
    ) -> Result<(), ProgramError> {
        self.write_durable(|w| {
            let in_force = Reads(w.connection()).program_in_force(&confirmed.name)?;
            if in_force.as_ref() == Some(confirmed) {
                return Ok(());
            }
            record(w, confirmed, Some(&confirmed.text), device)
        })
    }

    /// Records that `device` stopped the program `name`, flushed to disk as it commits: lost to a
    /// crash, a stop would start the program again.
    ///
    /// # Errors
    ///
    /// [`ProgramError::NotConfirmed`] when none is in force; nothing is recorded then.
    pub fn stop_program(&mut self, name: &str, device: &DeviceId) -> Result<(), ProgramError> {
        self.write_durable(|w| {
            let stopped = Reads(w.connection())
                .program_in_force(name)?
                .ok_or_else(|| ProgramError::NotConfirmed(name.to_owned()))?;
            record(w, &stopped, None, device)
        })
    }

    /// Opens a notice that what the program `name` is run for wasn't done, as it last ended as
    /// `how` says, unless the human has one of its failures open already; whether it opened one.
    ///
    /// # Errors
    ///
    /// [`ProgramError`]; no notice is opened then.
    pub fn program_failed(&mut self, name: &str, how: &str) -> Result<bool, ProgramError> {
        self.fails(&format!("The program {name}"), how)
    }

    /// The same of the automatic approver: a request came to the human for it.
    ///
    /// # Errors
    ///
    /// [`ProgramError`]; no notice is opened then.
    pub fn approver_failed(&mut self, how: &str) -> Result<bool, ProgramError> {
        self.fails("The automatic approver", how)
    }

    fn fails(&mut self, who: &str, how: &str) -> Result<bool, ProgramError> {
        self.write(|w| {
            let fails = format!("{who} fails: ");
            let told: bool = w.connection().query_row(
                "SELECT EXISTS (SELECT 1 FROM notices
                 WHERE kind = ? AND state = 'open' AND instr(summary, ?) = 1)",
                (PROGRAM_FAILED, &fails),
                |row| row.get(0),
            )?;
            if told {
                return Ok(false);
            }
            w.append(&NewEvent::NoticeOpened {
                notice: NoticeId::mint(crate::now_ms(), crate::urandom()?),
                payload: NoticeOpened {
                    kind: PROGRAM_FAILED.to_owned(),
                    summary: fails + how,
                    device: None,
                },
            })?;
            Ok(true)
        })
    }
}

/// The row of a change `device` made to `of`, with its notice, which carries no device id: a
/// revocation closes the device's notices, and this one must outlast it.
fn record(
    w: &Writer<'_>,
    of: &Confirmation,
    text: Option<&str>,
    device: &DeviceId,
) -> Result<(), ProgramError> {
    let now = crate::now();
    let by = paired(w, device)?.ok_or_else(|| ProgramError::NotPaired(device.clone()))?;
    w.connection().execute(
        "INSERT INTO program_confirmations (name, file, time_limit_seconds, sha256, text, at,
           device_id, device_name, device_paired_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            &of.name,
            &of.file,
            of.time_limit_seconds,
            &of.sha256,
            text,
            &now,
            device.as_str(),
            &by.name,
            &by.paired_at,
        ),
    )?;
    let (kind, done) = match text {
        Some(_) => (PROGRAM_CONFIRMED, "confirmed"),
        None => (PROGRAM_STOPPED, "stopped"),
    };
    // What `answers.toml` changes, the default takes back: "stopped" could read as asking no more.
    let (kind, change) = match text {
        _ if is_program_name(&of.name) => (kind, format!("The program {} was {done}", of.name)),
        Some(_) => (ASKED_CHANGED, format!("{} was confirmed", of.name)),
        None => (ASKED_CHANGED, "The default was set again".to_owned()),
    };
    tell(w, kind, &change, &by, &now)?;
    Ok(())
}

/// A device that is paired now.
struct Paired {
    name: String,
    paired_at: String,
}

fn paired(w: &Writer<'_>, device: &DeviceId) -> rusqlite::Result<Option<Paired>> {
    w.connection()
        .query_row(
            "SELECT name, paired_at FROM devices WHERE id = ? AND revoked_at IS NULL",
            [device.as_str()],
            |row| {
                Ok(Paired {
                    name: row.get(0)?,
                    paired_at: row.get(1)?,
                })
            },
        )
        .optional()
}

/// Opens the notice of `kind` that `by` made `change`; its event's id.
fn tell(
    w: &Writer<'_>,
    kind: &str,
    change: &str,
    by: &Paired,
    now: &str,
) -> Result<u64, AppendError> {
    // The device's name comes last: whoever paired it chose the words.
    let new = newly_paired(&by.paired_at, now);
    w.append(&NewEvent::NoticeOpened {
        notice: w.mint()?,
        payload: NoticeOpened {
            kind: kind.to_owned(),
            summary: format!("{change} on {new}: {}", by.name),
            device: None,
        },
    })
}

impl Writer<'_> {
    /// Opens the notice that `device` changed who is asked, as `change` says; its event's id, or
    /// none, and no notice, where the device isn't paired.
    ///
    /// # Errors
    ///
    /// [`AppendError`].
    pub fn asked_changed(
        &self,
        device: &DeviceId,
        change: &str,
    ) -> Result<Option<u64>, AppendError> {
        paired(self, device)?
            .map(|by| tell(self, ASKED_CHANGED, change, &by, &crate::now()))
            .transpose()
    }
}

/// A paired device, with how long before `now` it was paired while that is news.
fn newly_paired(paired_at: &str, now: &str) -> String {
    let ago = timestamp_ms(now)
        .zip(timestamp_ms(paired_at))
        .map(|(now, paired)| now.saturating_sub(paired));
    match ago {
        Some(ms) if ms < 60_000 => "a device paired less than a minute ago".to_owned(),
        Some(ms) if ms < 120_000 => "a device paired 1 minute ago".to_owned(),
        Some(ms) if ms < NEWLY_PAIRED_MS => {
            format!("a device paired {} minutes ago", ms / 60_000)
        }
        _ => "a paired device".to_owned(),
    }
}

impl Reads<'_> {
    /// The newest change of each name, by name.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn newest_program_changes(self) -> rusqlite::Result<Vec<ProgramChange>> {
        self.0
            .prepare(&format!(
                "{CHANGE} WHERE id IN (SELECT max(id) FROM program_confirmations GROUP BY name)
                 ORDER BY name"
            ))?
            .query_map((), change)?
            .collect()
    }

    /// The latest `limit` changes, the newest first.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn latest_program_changes(self, limit: u32) -> rusqlite::Result<Vec<ProgramChange>> {
        self.0
            .prepare(&format!("{CHANGE} ORDER BY id DESC LIMIT ?"))?
            .query_map([limit], change)?
            .collect()
    }

    /// What runs as `name`: its newest confirmation, unless it was stopped since.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn program_in_force(self, name: &str) -> rusqlite::Result<Option<Confirmation>> {
        let newest = self
            .0
            .query_row(
                "SELECT file, time_limit_seconds, sha256, text FROM program_confirmations
                 WHERE name = ? ORDER BY id DESC LIMIT 1",
                [name],
                |row| {
                    let text: Option<String> = row.get(3)?;
                    Ok(match text {
                        None => None,
                        Some(text) => Some(Confirmation {
                            name: name.to_owned(),
                            file: row.get(0)?,
                            time_limit_seconds: row.get(1)?,
                            sha256: row.get(2)?,
                            text,
                        }),
                    })
                },
            )
            .optional()?;
        Ok(newest.flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;
    use crate::{Dismissal, NewDevice, Viewer};

    fn paired(store: &mut Store, name: &str) -> DeviceId {
        store
            .pair_device(&NewDevice {
                name: name.to_owned(),
                token_hash: name.to_owned(),
                secure: true,
                origin: "https://h".to_owned(),
                address: None,
                forwarded: false,
            })
            .unwrap()
            .device_id
    }

    fn alert(text: &str) -> Confirmation {
        Confirmation {
            name: "notify".to_owned(),
            file: "~/bin/alert".to_owned(),
            time_limit_seconds: 10,
            sha256: format!("hash of {text}"),
            text: text.to_owned(),
        }
    }

    /// The notices about programs: kind, state and summary, oldest first.
    fn notices(store: &Store) -> Vec<(String, String, String)> {
        store
            .db
            .prepare(
                "SELECT kind, state, summary FROM notices WHERE kind != 'device_paired'
                 ORDER BY created_event_id",
            )
            .unwrap()
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn the_newest_confirmation_of_a_name_is_in_force_until_it_is_stopped() {
        let dir = TempDir::new("programs-in-force");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        assert_eq!(store.reads().program_in_force("notify").unwrap(), None);
        for text in ["one", "two"] {
            store.confirm_program(&alert(text), &phone).unwrap();
            assert_eq!(
                store.reads().program_in_force("notify").unwrap(),
                Some(alert(text))
            );
        }
        store.stop_program("notify", &phone).unwrap();
        assert_eq!(store.reads().program_in_force("notify").unwrap(), None);
        let again = store.stop_program("notify", &phone);
        assert!(
            matches!(&again, Err(ProgramError::NotConfirmed(name)) if name == "notify"),
            "{again:?}"
        );
        store.confirm_program(&alert("two"), &phone).unwrap();
        assert_eq!(
            store.reads().program_in_force("notify").unwrap(),
            Some(alert("two"))
        );
        let stops: Vec<bool> = store
            .reads()
            .latest_program_changes(20)
            .unwrap()
            .iter()
            .map(|change| change.stopped)
            .collect();
        assert_eq!(stops, [false, true, false, false]);
    }

    #[test]
    fn records_again_only_what_differs_from_what_is_in_force() {
        let dir = TempDir::new("programs-repeat");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        let kept = |store: &Store| store.reads().latest_program_changes(20).unwrap().len();
        store.confirm_program(&alert("one"), &phone).unwrap();
        store.confirm_program(&alert("one"), &phone).unwrap();
        assert_eq!((kept(&store), notices(&store).len()), (1, 1));
        let changed = [
            Confirmation {
                time_limit_seconds: 11,
                ..alert("one")
            },
            Confirmation {
                file: "/other".to_owned(),
                ..alert("one")
            },
            alert("two"),
            Confirmation {
                name: "other".to_owned(),
                ..alert("two")
            },
        ];
        for (at, confirmed) in changed.iter().enumerate() {
            store.confirm_program(confirmed, &phone).unwrap();
            assert_eq!((kept(&store), notices(&store).len()), (at + 2, at + 2));
        }
    }

    #[test]
    fn a_change_opens_a_notice_naming_its_device_that_outlasts_the_devices_revocation() {
        let dir = TempDir::new("programs-notice");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        let old = paired(&mut store, "Old");
        store
            .db
            .execute(
                "UPDATE devices SET paired_at = '2026-11-01T00:00:00.000Z' WHERE id = ?",
                [old.as_str()],
            )
            .unwrap();
        store.confirm_program(&alert("one"), &phone).unwrap();
        store.stop_program("notify", &old).unwrap();
        store.revoke_device(phone.as_str()).unwrap();
        let notice =
            |kind: &str, summary: &str| (kind.to_owned(), "open".to_owned(), summary.to_owned());
        assert_eq!(
            notices(&store),
            [
                notice(
                    "program_confirmed",
                    "The program notify was confirmed on a device paired less than a minute ago: Phone"
                ),
                notice(
                    "program_stopped",
                    "The program notify was stopped on a paired device: Old"
                ),
            ]
        );
    }

    #[test]
    fn a_change_of_the_list_of_who_is_asked_opens_a_notice_of_its_own_kind() {
        let dir = TempDir::new("programs-list-notice");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        let list = Confirmation {
            name: "answers.toml".to_owned(),
            ..alert("one")
        };
        store.confirm_program(&list, &phone).unwrap();
        store.stop_program("answers.toml", &phone).unwrap();
        let said = ["answers.toml was confirmed", "The default was set again"].map(|change| {
            (
                "asked_changed".to_owned(),
                "open".to_owned(),
                format!("{change} on a device paired less than a minute ago: Phone"),
            )
        });
        assert_eq!(notices(&store), said);
    }

    #[test]
    fn a_change_of_who_is_asked_opens_a_notice_of_its_device_unless_that_was_revoked() {
        let dir = TempDir::new("programs-asked");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let (phone, lost) = (paired(&mut store, "Phone"), paired(&mut store, "Lost"));
        store.revoke_device(lost.as_str()).unwrap();
        let opened = [&phone, &lost].map(|device| {
            let told = store.write(|w| w.asked_changed(device, "You are asked first, set"));
            told.unwrap().is_some()
        });
        assert_eq!(opened, [true, false]);
        assert_eq!(
            notices(&store),
            [(
                "asked_changed".to_owned(),
                "open".to_owned(),
                "You are asked first, set on a device paired less than a minute ago: Phone"
                    .to_owned(),
            )]
        );
    }

    #[test]
    fn a_revoked_device_neither_confirms_nor_stops() {
        let dir = TempDir::new("programs-revoked");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let (phone, lost) = (paired(&mut store, "Phone"), paired(&mut store, "Lost"));
        store.confirm_program(&alert("one"), &phone).unwrap();
        store.revoke_device(lost.as_str()).unwrap();
        for refused in [
            store.confirm_program(&alert("two"), &lost),
            store.stop_program("notify", &lost),
        ] {
            assert!(
                matches!(&refused, Err(ProgramError::NotPaired(id)) if *id == lost),
                "{refused:?}"
            );
        }
        assert_eq!(
            store.reads().program_in_force("notify").unwrap(),
            Some(alert("one"))
        );
        assert_eq!(notices(&store).len(), 1);
    }

    #[test]
    fn a_paired_device_dismisses_a_programs_notice() {
        let dir = TempDir::new("programs-dismiss");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        store.confirm_program(&alert("one"), &phone).unwrap();
        let notice: String = store
            .db
            .query_row(
                "SELECT id FROM notices WHERE kind = 'program_confirmed'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        store
            .dismiss_notice(&Dismissal {
                notice,
                key: "k".to_owned(),
                by: Viewer::Device(phone),
                from_device: None,
            })
            .unwrap();
        let states: Vec<String> = notices(&store).into_iter().map(|n| n.1).collect();
        assert_eq!(states, ["closed"]);
    }

    #[test]
    fn a_failing_program_has_one_notice_open_until_a_paired_device_dismisses_it() {
        let dir = TempDir::new("programs-failed");
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = paired(&mut store, "Phone");
        let first = store.program_failed("notify", "it exited with 7").unwrap();
        let again = store.program_failed("notify", "it exited with 8").unwrap();
        let other = store.approver_failed("it hung").unwrap();
        let notice: String = store
            .db
            .query_row(
                "SELECT id FROM notices WHERE summary LIKE '%notify%'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        store
            .dismiss_notice(&Dismissal {
                notice,
                key: "k".to_owned(),
                by: Viewer::Device(phone),
                from_device: None,
            })
            .unwrap();
        let later = store.program_failed("notify", "it exited with 9").unwrap();
        let notice = |state: &str, how: &str| {
            (
                "program_failed".to_owned(),
                state.to_owned(),
                format!("The program notify fails: {how}"),
            )
        };
        assert_eq!((first, again, other, later), (true, false, true, true));
        assert_eq!(
            notices(&store),
            [
                notice("closed", "it exited with 7"),
                (
                    "program_failed".to_owned(),
                    "open".to_owned(),
                    "The automatic approver fails: it hung".to_owned()
                ),
                notice("open", "it exited with 9"),
            ]
        );
    }

    #[test]
    fn says_how_new_a_pairing_is_only_within_the_hour() {
        let now = "2026-12-24T12:00:00.000Z";
        for (paired, says) in [
            (
                "2026-12-24T11:59:01.000Z",
                "a device paired less than a minute ago",
            ),
            ("2026-12-24T11:58:30.000Z", "a device paired 1 minute ago"),
            ("2026-12-24T11:58:00.000Z", "a device paired 2 minutes ago"),
            ("2026-12-24T11:00:01.000Z", "a device paired 59 minutes ago"),
            ("2026-12-24T11:00:00.000Z", "a paired device"),
        ] {
            assert_eq!(newly_paired(paired, now), says, "{paired}");
        }
    }

    #[test]
    fn a_confirmation_shows_how_long_its_text_is_but_never_the_text() {
        let shown = format!(
            "{:?}",
            Confirmation {
                text: "TOKEN=s3cret".to_owned(),
                ..alert("one")
            }
        );
        assert!(!shown.contains("TOKEN"), "{shown}");
        assert!(shown.contains("text: 12"), "{shown}");
    }
}
