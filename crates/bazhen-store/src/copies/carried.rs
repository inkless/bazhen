//! Going back to a copy of the database by a person's wish: what of the database it doesn't hold, and
//! what they took away since it was made, which stays taken away. That is written into a second copy,
//! which can be tried before anything is stopped; the untouched one is kept until all is well.

use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use super::{Copies, beside, flushed, held_by, in_its_place, is_as_made, stamp};

/// How what was taken away stays so: a table, and the SQL that takes from its rows in `main`, the second
/// copy, what `newer`, the database, no longer allows. The copy itself is `untouched`. What was given since
/// is never written. No test can ask for two that a later version has to see to: a table it drops, which the
/// copy still has with all it allows, and a new column of one that has its answer.
pub type Carry = (&'static str, &'static str);

/// The core's.
pub const CARRIED: &[Carry] = &[
    // A device that is gone, or has another key by now, may no longer get in either.
    (
        "devices",
        "UPDATE main.devices SET revoked_at = had.at FROM (
           SELECT u.id, coalesce(u.revoked_at, iif(n.id IS NULL, u.last_seen_at, n.revoked_at)) AS at
           FROM untouched.devices u LEFT JOIN newer.devices n
             ON n.id = u.id AND n.public_key IS u.public_key AND n.app_id_hash IS u.app_id_hash) had
         WHERE had.id = devices.id AND devices.revoked_at IS NOT had.at;",
    ),
    // The newest row holds.
    (
        "approver_switch",
        "INSERT INTO main.approver_switch (is_on, at)
         SELECT 0, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE (SELECT is_on FROM untouched.approver_switch ORDER BY id DESC LIMIT 1) = 1
           AND coalesce((SELECT is_on FROM newer.approver_switch ORDER BY id DESC LIMIT 1), 0) = 0;",
    ),
    // The newest row of a name holds. One confirmed since with other files took the place of these, which
    // may have been stopped before that.
    (
        "plugin_confirmations",
        "INSERT INTO main.plugin_confirmations (name, fingerprint, folder, leads_to, pages, stopped, at,
           device_id, device_name, device_paired_at, created_event_id)
         SELECT name, fingerprint, folder, leads_to, pages, 1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
           device_id, device_name, device_paired_at, created_event_id
         FROM untouched.plugin_confirmations u
         WHERE NOT stopped
           AND id = (SELECT max(id) FROM untouched.plugin_confirmations WHERE name = u.name)
           AND NOT EXISTS (SELECT 1 FROM newer.plugin_confirmations n
             WHERE n.id = (SELECT max(id) FROM newer.plugin_confirmations WHERE name = u.name)
               AND NOT n.stopped AND n.fingerprint = u.fingerprint AND n.folder = u.folder
               AND n.leads_to IS u.leads_to AND n.pages = u.pages);",
    ),
    (
        "computer_links",
        "DELETE FROM main.computer_links WHERE id NOT IN (SELECT id FROM newer.computer_links);",
    ),
    (
        "computers",
        "UPDATE main.computers SET forgotten_at = had.at FROM (
           SELECT u.id, coalesce(u.forgotten_at, iif(n.id IS NULL, u.greeted_at, n.forgotten_at)) AS at
           FROM untouched.computers u LEFT JOIN newer.computers n ON n.id = u.id) had
         WHERE had.id = computers.id AND computers.forgotten_at IS NOT had.at;",
    ),
    (
        "updates",
        "INSERT INTO main.updates (id, look)
         SELECT 1, min(coalesce((SELECT look FROM untouched.updates), 1),
           coalesce((SELECT look FROM newer.updates), 0)) WHERE true
         ON CONFLICT (id) DO UPDATE SET look = excluded.look;",
    ),
];

/// Why what was taken away can't be carried into a copy. The database and the copy are as they were.
#[derive(Debug, thiserror::Error)]
#[error("What was taken away since can't be carried into {}: {why}", copy.display())]
pub struct NotCarried {
    copy: PathBuf,
    why: String,
}

/// Writes what was taken away since `copy` was made of the database at `path`, by the core's and `more` of
/// [`Carry`], into a second copy, and gives where that is. Nothing takes that one for a copy to go back to.
/// A Bazhen may have the database open. The file is this try's own: another one, and a [`carry`] that runs
/// meanwhile, write theirs.
///
/// # Errors
///
/// [`NotCarried`]; no second copy is left then.
pub fn try_carry(path: &Path, copy: &Path, more: &[Carry]) -> Result<PathBuf, NotCarried> {
    let tried = || {
        let copies = Copies::of(path)?;
        let second = copies.tried();
        carried(&copies, path, copy, &second, more)
            .and_then(|()| looked_over(&second))
            .and_then(|()| takes_a_place(&second).map_err(|err| err.to_string()))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&second);
            })?;
        Ok(second)
    };
    tried().map_err(|why| not_carried(copy, why))
}

/// The same once no Bazhen runs, then has the second copy take the name `copy`. Gives where the untouched
/// one is from then on: what was taken away is still allowed in there, so nothing takes that for a copy to
/// go back to either. The caller holds the locks of a start, which keep out another one of these.
///
/// Where the way back was cut short after it, the next one begins with what this one wrote: what was taken
/// away by then stays so, also what was allowed again in between.
///
/// # Errors
///
/// [`NotCarried`]; `copy` is the untouched one then, and no second is left.
pub fn carry(path: &Path, copy: &Path, more: &[Carry]) -> Result<PathBuf, NotCarried> {
    carry_by(path, copy, more, |path, aside| {
        std::fs::hard_link(path, aside)
    })
}

/// [`carry`], where `link` gives the untouched copy its second name.
fn carry_by(
    path: &Path,
    copy: &Path,
    more: &[Carry],
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Result<PathBuf, NotCarried> {
    let done = || {
        let copies = Copies::of(path)?;
        let (second, aside) = (copies.carrying(), copies.untouched());
        carried(&copies, path, copy, &second, more)
            .and_then(|()| {
                in_its_place(copy, &second, &aside, link, || flushed(copies.folder))
                    .map_err(|err| err.to_string())
            })
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&second);
            })?;
        Ok(aside)
    };
    done().map_err(|why| not_carried(copy, why))
}

fn not_carried(copy: &Path, why: String) -> NotCarried {
    NotCarried {
        copy: copy.to_owned(),
        why,
    }
}

/// Tries on empty files beside `second` what [`carry`] does last: a file system may give a file no second
/// name and have no two change theirs.
fn takes_a_place(second: &Path) -> std::io::Result<()> {
    let [name, new, aside] = ["name", "new", "aside"].map(|end| second.with_extension(end));
    let link = |path: &Path, aside: &Path| std::fs::hard_link(path, aside);
    let taken = File::create_new(&name)
        .and_then(|_| File::create_new(&new))
        .and_then(|_| in_its_place(&name, &new, &aside, link, || Ok(())));
    for left in [name, new, aside] {
        let _ = std::fs::remove_file(left);
    }
    taken
}

/// Has `second` be `copy` but for what was taken away since, on the disk.
fn carried(
    copies: &Copies<'_>,
    path: &Path,
    copy: &Path,
    second: &Path,
    more: &[Carry],
) -> Result<(), String> {
    is_of(copies, path, copy)?;
    made_anew(second, copy).map_err(|err| err.to_string())?;
    let written = || {
        let mut db = beside_each_other(
            second,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
            &[(path, "newer"), (copy, "untouched")],
        )?;
        let tx = db.transaction()?;
        for (table, sql) in CARRIED.iter().chain(more) {
            // One that the older version didn't have yet holds nothing for it.
            let had = "SELECT EXISTS (SELECT 1 FROM untouched.sqlite_schema WHERE name = ?)";
            if tx.query_row(had, [table], |row| row.get(0))? {
                tx.execute_batch(sql)?;
            }
        }
        tx.commit()?;
        db.close().map_err(|(_, err)| err)
    };
    written().map_err(|err: rusqlite::Error| err.to_string())?;
    let flushed = File::open(second).and_then(|second| second.sync_all());
    flushed.map_err(|err| err.to_string())
}

/// Has `second` be the file `copy`. One that is there already may be half of a copy, or one of another.
fn made_anew(second: &Path, copy: &Path) -> std::io::Result<u64> {
    match std::fs::remove_file(second) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    // SQLite would play what was left of it into the new file.
    while let Some(left) = beside(second)? {
        std::fs::remove_file(left)?;
    }
    let mut anew = OpenOptions::new();
    let mut into = anew.write(true).create_new(true).mode(0o600).open(second)?;
    std::io::copy(&mut File::open(copy)?, &mut into)
}

/// Whether `copy` is an untouched copy of the database at `path`, which has run what it had and more.
fn is_of(copies: &Copies<'_>, path: &Path, copy: &Path) -> Result<(), String> {
    let made = copies.made().map_err(|err| err.to_string())?;
    let is_whole = made.iter().any(|own| own == copy) && is_as_made(copy).unwrap_or(false);
    let (own, had) = held_by(copy).map_err(|err| err.to_string())?;
    let (host, has) = held_by(path).map_err(|err| err.to_string())?;
    if is_whole && own == host && had.is_subset(&has) {
        return Ok(());
    }
    Err("it isn't an untouched copy of this database".to_owned())
}

/// Whether SQLite finds nothing wrong with the copy at `second`.
fn looked_over(second: &Path) -> Result<(), String> {
    let found = Connection::open_with_flags(second, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| db.query_row("PRAGMA integrity_check", (), |row| row.get::<_, String>(0)))
        .map_err(|err| err.to_string())?;
    if found == "ok" { Ok(()) } else { Err(found) }
}

/// The database at `main`, with each of `others` to read beside it under its name.
fn beside_each_other(
    main: &Path,
    how: OpenFlags,
    others: &[(&Path, &str)],
) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(main, how | OpenFlags::SQLITE_OPEN_URI)?;
    db.busy_timeout(super::IN_USE_WAIT)?;
    for (path, name) in others {
        let path = path
            .to_str()
            .ok_or_else(|| rusqlite::Error::InvalidPath((*path).to_owned()))?;
        // What a URI would take for its own.
        let path = path
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        db.execute(
            &format!("ATTACH ? AS {name}"),
            [format!("file:{path}?mode=ro")],
        )?;
    }
    Ok(db)
}

/// What the database holds and a copy of it doesn't, as far as the core knows.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Since {
    pub agents: i64,
    pub messages: i64,
    /// The devices paired since that may still get in.
    pub devices: i64,
    pub opened: Vec<Opened>,
}

/// A terminal whose process the copy doesn't know: it was opened since, or its agent started again.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Opened {
    pub id: String,
    /// The agent that runs in it; none for a shell.
    pub agent: Option<String>,
    pub name: Option<String>,
    /// Its holder's process, where one is recorded.
    pub pid: Option<String>,
}

/// What the database at `path` holds and `copy` doesn't, then what `more` reads there, the copy's tables
/// being under `untouched`. A Bazhen may have the database open.
///
/// # Errors
///
/// `SQLite`'s.
pub fn since<T>(
    path: &Path,
    copy: &Path,
    more: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> rusqlite::Result<(Since, T)> {
    let only_reads = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let mut db = beside_each_other(path, only_reads, &[(copy, "untouched")])?;
    let tx = db.transaction()?;
    let count = |table: &str, and: &str| {
        let new = format!(
            "SELECT count(*) FROM main.{table} WHERE id NOT IN (SELECT id FROM untouched.{table}) {and}"
        );
        tx.query_row(&new, (), |row| row.get::<_, i64>(0))
    };
    let opened = tx
        .prepare(
            "SELECT t.id, a.id, coalesce(a.name, t.name), t.locator ->> 'holderPid'
             FROM main.terminals t LEFT JOIN main.agent_sessions a ON a.terminal_id = t.id
             WHERE t.state NOT IN ('closed', 'failed', 'lost')
               AND (t.kind = 'shell' OR a.id IS NOT NULL)
               AND NOT EXISTS (SELECT 1 FROM untouched.terminals c WHERE c.id = t.id
                 AND c.locator ->> 'holderPid' = t.locator ->> 'holderPid'
                 AND c.locator ->> 'holderStart' = t.locator ->> 'holderStart'
                 AND c.locator ->> 'generation' IS t.locator ->> 'generation')
             ORDER BY t.created_event_id",
        )?
        .query_map((), |row| {
            Ok(Opened {
                id: row.get(0)?,
                agent: row.get(1)?,
                name: row.get(2)?,
                pid: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let since = Since {
        agents: count("agent_sessions", "")?,
        messages: count("mailbox", "")? + count("away_sent", "")?,
        devices: count("devices", "AND revoked_at IS NULL")?,
        opened,
    };
    let more = more(&tx)?;
    Ok((since, more))
}

impl Copies<'_> {
    /// The second copy of [`carry`], while it is written.
    fn carrying(&self) -> PathBuf {
        self.folder.join(format!("{}-carrying.db", self.stem))
    }

    /// The second copy of one [`try_carry`], by its process too: two may begin at once.
    fn tried(&self) -> PathBuf {
        let (stamp, pid) = (stamp(), std::process::id());
        self.folder
            .join(format!("{}-tried-{stamp}-{pid}.db", self.stem))
    }

    /// Where a copy goes as the second one takes its name.
    fn untouched(&self) -> PathBuf {
        let stamp = stamp();
        self.folder
            .join(format!("{}-untouched-{stamp}.db", self.stem))
    }
}

#[cfg(test)]
mod tests;
