//! The notices that a paired device changed something, or that something the human set up fails.

use bazhen_protocol::events::NoticeOpened;
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::notices::ASKED_CHANGED;
use bazhen_protocol::time::timestamp_ms;
use rusqlite::OptionalExtension as _;

use crate::{AppendError, NewEvent, Store, Writer};

/// A pairing is told in the notice while it is younger than this: the human would remember one
/// they made.
const NEWLY_PAIRED_MS: i64 = 60 * 60 * 1000;

impl Store {
    /// Opens a notice of `kind` that `who` fails, last as `how` says, unless one of that is open;
    /// whether it opened one.
    pub(crate) fn fails(&mut self, kind: &str, who: &str, how: &str) -> Result<bool, AppendError> {
        self.write(|w| {
            let fails = format!("{who} fails: ");
            let told: bool = w.connection().query_row(
                "SELECT EXISTS (SELECT 1 FROM notices
                 WHERE kind = ? AND state = 'open' AND instr(summary, ?) = 1)",
                (kind, &fails),
                |row| row.get(0),
            )?;
            if told {
                return Ok(false);
            }
            w.append(&NewEvent::NoticeOpened {
                notice: w.mint()?,
                payload: NoticeOpened {
                    kind: kind.to_owned(),
                    summary: fails + how,
                    device: None,
                },
            })?;
            Ok(true)
        })
    }
}

/// A device that is paired now.
pub(crate) struct Paired {
    pub(crate) name: String,
    pub(crate) paired_at: String,
}

pub(crate) fn paired(w: &Writer<'_>, device: &DeviceId) -> rusqlite::Result<Option<Paired>> {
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
pub(crate) fn tell(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewDevice;
    use crate::testing::TempDir;

    /// A key of its own for each name.
    fn key_of(name: &str) -> [u8; 65] {
        std::array::from_fn(|at| name.bytes().cycle().nth(at).unwrap_or_default())
    }

    fn paired(store: &mut Store, name: &str) -> DeviceId {
        store
            .pair_device(&NewDevice {
                name: name.to_owned(),
                public_key: key_of(name),
                origin: "https://h".to_owned(),
            })
            .unwrap()
            .device_id
    }

    /// The notices but those of a pairing: kind, state and summary, oldest first.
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
    fn a_change_of_who_is_asked_opens_a_notice_of_its_device_unless_that_was_revoked() {
        let dir = TempDir::new("notices-asked");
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
}
