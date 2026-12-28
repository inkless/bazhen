//! Tasks' short ids, as `LK-214`: the prefix each project's tasks take, the numbers given under
//! it, and the task one names. A number is given once, in the write that makes its task, and a
//! task keeps the short id it was given.

use bazhen_daemon::layer::LayerTx;
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::ids::kind;
use bazhen_protocol::short_ids::{Named, ShortId};
use bazhen_store::Gated;
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params_from_iter};

/// The prefix of a task in no project, which no project can have: theirs have two letters or more.
const NO_PROJECT: &str = "T";

/// The letters a name with none of its own is given.
const NO_LETTERS: [char; 2] = ['P', 'X'];

/// Every prefix given to a project, or once given.
pub(crate) const PREFIXES: &str = "SELECT prefix FROM task_prefixes";

/// The prefix the new tasks of the project of a key take.
pub(crate) const CURRENT_PREFIX: &str =
    "SELECT prefix FROM task_prefixes WHERE project_key = ? AND current = 1";

/// A project's name as a prefix is kept under it: in lower case.
pub(crate) fn project_key(name: &str) -> String {
    name.to_lowercase()
}

/// The prefix a project named `name` is given: the first letters of its words, at most four; of
/// one word, its first letter and its next consonant, else its next letter. Where that is `taken`,
/// its first letter with each later one it has, then with each of the alphabet, then with two of
/// those, then three. None once every one of them is taken.
fn prefix_for(name: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    let words: Vec<Vec<char>> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(|word| {
            word.chars()
                .filter(char::is_ascii_alphabetic)
                .map(|c| c.to_ascii_uppercase())
                .collect()
        })
        .filter(|word: &Vec<char>| !word.is_empty())
        .collect();
    let mut letters: Vec<char> = words.concat();
    if letters.is_empty() {
        letters.extend(NO_LETTERS);
    }
    let (first, later) = letters.split_first()?;
    let natural: String = if words.len() > 1 {
        words
            .iter()
            .filter_map(|word| word.first())
            .take(4)
            .collect()
    } else {
        let second = later
            .iter()
            .find(|c| !"AEIOU".contains(**c))
            .or_else(|| later.first())
            .unwrap_or(&'X');
        [first, second].into_iter().collect()
    };
    let alphabet = || 'A'..='Z';
    std::iter::once(natural)
        .chain(later.iter().map(|c| format!("{first}{c}")))
        .chain(alphabet().map(|c| format!("{first}{c}")))
        .chain(alphabet().flat_map(|b| alphabet().map(move |c| format!("{first}{b}{c}"))))
        .chain(alphabet().flat_map(|b| {
            alphabet().flat_map(move |c| alphabet().map(move |d| format!("{first}{b}{c}{d}")))
        }))
        .find(|prefix| !taken(prefix))
}

/// The prefix `project`'s new tasks take; none before it is given one.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn current_prefix(gated: &Gated<'_>, project: &str) -> rusqlite::Result<Option<String>> {
    gated
        .query_row(CURRENT_PREFIX, [project_key(project)], |row| row.get(0))
        .optional()
}

/// Has `project`'s tasks made from now on take `prefix`, in capitals, its numbers going on from any
/// given under it before; or answers the project it belongs to, and changes nothing.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn take_prefix(
    tx: &LayerTx<'_>,
    project: &str,
    prefix: &str,
) -> rusqlite::Result<Result<(), String>> {
    let key = project_key(project);
    let whose: Option<Option<String>> = tx
        .query_row(
            "SELECT project_key FROM task_prefixes WHERE prefix = ?",
            [prefix],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(other) = whose.map(Option::unwrap_or_default)
        && other != key
    {
        return Ok(Err(other));
    }
    tx.execute(
        "UPDATE task_prefixes SET current = 0 WHERE project_key = ?",
        [&key],
    )?;
    tx.execute(
        "INSERT INTO task_prefixes (prefix, project_key, last, current) VALUES (?, ?, 0, 1)
         ON CONFLICT (prefix) DO UPDATE SET current = 1",
        (prefix, &key),
    )?;
    Ok(Ok(()))
}

/// The prefix a project named `name` that has none would be given now, all of `PREFIXES` being
/// `taken`; none once every one it could have is.
pub(crate) fn free_prefix(name: &str, taken: &[String]) -> Option<String> {
    prefix_for(name, |prefix| taken.iter().any(|t| t == prefix))
}

/// The prefix `project`'s new tasks take, given it now if it has none.
fn prefix_of(tx: &LayerTx<'_>, project: Option<&str>) -> rusqlite::Result<String> {
    let Some(project) = project else {
        return Ok(NO_PROJECT.to_owned());
    };
    if let Some(prefix) = current_prefix(tx, project)? {
        return Ok(prefix);
    }
    let taken = tx.query_map(PREFIXES, (), |row| row.get(0))?;
    let Some(prefix) = free_prefix(project, &taken) else {
        return Ok(NO_PROJECT.to_owned());
    };
    tx.execute(
        "INSERT INTO task_prefixes (prefix, project_key, last, current) VALUES (?, ?, 0, 1)",
        (&prefix, project_key(project)),
    )?;
    Ok(prefix)
}

/// The short id of the next task made in `project`, or in none, whose number no other is given:
/// in the write that makes the task, so a task that isn't made leaves its number for the next.
///
/// # Errors
///
/// `SQLite`'s, or a number past what a short id holds.
pub(crate) fn next_short_id(tx: &LayerTx<'_>, project: Option<&str>) -> rusqlite::Result<ShortId> {
    let prefix = prefix_of(tx, project)?;
    tx.execute(
        "UPDATE task_prefixes SET last = last + 1 WHERE prefix = ?",
        [&prefix],
    )?;
    let number: i64 = tx.query_row(
        "SELECT last FROM task_prefixes WHERE prefix = ?",
        [&prefix],
        |row| row.get(0),
    )?;
    u32::try_from(number)
        .ok()
        .and_then(|n| ShortId::new(&prefix, n))
        .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, number))
}

/// Gives each task that has no short id one, the oldest first.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn number_tasks(tx: &LayerTx<'_>) -> rusqlite::Result<()> {
    let tasks: Vec<(String, Option<String>)> = tx.query_map(
        "SELECT id, project FROM tasks WHERE short_number IS NULL ORDER BY created_event_id",
        (),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    for (task, project) in tasks {
        let short = next_short_id(tx, project.as_deref())?;
        tx.execute(
            "UPDATE tasks SET short_prefix = ?, short_number = ? WHERE id = ?",
            (short.prefix(), short.number(), &task),
        )?;
    }
    Ok(())
}

/// Whether `name` is the short id of a task that is done, as a git worktree is named for its task.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn finished(gated: &Gated<'_>, name: &str) -> rusqlite::Result<bool> {
    let Some(short) = ShortId::parse(name) else {
        return Ok(false);
    };
    let sql = "SELECT state = 'done' FROM tasks WHERE short_prefix = ? AND short_number = ?";
    let done = gated.query_row(sql, (short.prefix(), short.number()), |row| row.get(0));
    Ok(done.optional()?.unwrap_or(false))
}

/// The task whose short id has the prefix and the number it is bound to.
pub(crate) const BY_SHORT_ID: &str =
    "SELECT id FROM tasks WHERE short_prefix = ? AND short_number = ?";

/// The long id of the task `named`: a long one as it is, there or not; none for a short one no
/// task has.
///
/// # Errors
///
/// `SQLite`'s, or a stored id that isn't a task's.
pub(crate) fn task_named(
    gated: &Gated<'_>,
    named: &Named<kind::Task>,
) -> rusqlite::Result<Option<TaskId>> {
    let short = match named {
        Named::Long(id) => return Ok(Some(id.clone())),
        Named::Short(short) => short,
    };
    let id: Option<String> = gated
        .query_row(BY_SHORT_ID, (short.prefix(), short.number()), |row| {
            row.get(0)
        })
        .optional()?;
    id.map(|id| task_id(&id)).transpose()
}

/// The stored `id` of a task.
fn task_id(id: &str) -> rusqlite::Result<TaskId> {
    TaskId::parse(id).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            "not a task's id".into(),
        )
    })
}

/// The id and the title of each task there is of `named`, all in one query, with its short id. They are
/// as many as a page has rows: a query takes only so many values.
///
/// # Errors
///
/// `SQLite`'s, or a stored id that isn't a task's.
pub(crate) fn titled(
    gated: &Gated<'_>,
    named: &[ShortId],
) -> rusqlite::Result<Vec<(Option<ShortId>, TaskId, String)>> {
    if named.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT id, title, short_prefix, short_number FROM tasks
         WHERE (short_prefix, short_number) IN (VALUES {})",
        vec!["(?, ?)"; named.len()].join(", ")
    );
    let named = named.iter().flat_map(|short| {
        let (prefix, number) = (short.prefix().to_owned(), short.number());
        [Value::from(prefix), Value::from(number)]
    });
    gated.query_map(&sql, params_from_iter(named), |row| {
        let id: String = row.get(0)?;
        let prefix: String = row.get(2)?;
        let short = ShortId::new(&prefix, row.get(3)?);
        Ok((short, task_id(&id)?, row.get(1)?))
    })
}

#[cfg(test)]
mod tests;
