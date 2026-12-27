//! `GET /v1/tasks`: every task there is, a page at a time, or those that have some words in their
//! title or short id. `work.tasks` keeps what goes on now up to date; this is read when asked for.

use std::collections::{HashMap, HashSet};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{RouteCore, ViewReads, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::TaskId;
use jiff::Timestamp;
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use super::tasks::{
    AVAILABLE, AvailableTaskRow, FinishedTaskRow, HELD, HeldTaskRow, OLDEST_FIRST, PUT_OFF, WAITS,
    count, finished, held, unheld,
};
use crate::store::projects::name_key;

/// The most tasks a page has.
pub const TASKS_PAGE: usize = 100;

/// The most characters `find` may have.
pub const FIND_MAX_CHARS: usize = 200;

/// `GET /v1/tasks`: a page of the tasks asked for. The one whose number or short id is what `find`
/// says comes first, then the open ones, the oldest first, then the finished ones, the newest first.
/// Of the ones in progress alone, the last taken comes first, and of the available ones alone, those
/// that wait for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TaskList {
    #[cfg_attr(feature = "schema", schemars(length(max = TASKS_PAGE)))]
    pub tasks: Vec<ListedTask>,
    /// How many there are, on this page or not.
    pub count: u64,
    /// What `after` takes for the page after this one; null at the end.
    #[cfg_attr(feature = "schema", schemars(schema_with = "super::task::text_schema"))]
    pub next: Option<String>,
}

/// A task: which list of `work.tasks` it would be in, and its row there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "stands", content = "task", rename_all = "snake_case")]
pub enum ListedTask {
    Held(HeldTaskRow),
    Available(AvailableTaskRow),
    PutOff(AvailableTaskRow),
    Finished(FinishedTaskRow),
}

/// What the query asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    /// Words the title or the short id has, each somewhere, in either case.
    #[serde(default)]
    find: String,
    /// Left out for every task.
    list: Option<List>,
    /// A project's name, empty for the tasks in none; left out for every project's.
    project: Option<String>,
    /// The first time a task's row may say: when it finished, was taken or was made.
    since: Option<String>,
    /// The time the one its row says is before.
    before: Option<String>,
    /// How many tasks a page has at most; left out for [`TASKS_PAGE`].
    limit: Option<usize>,
    /// The page before's `next`.
    after: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum List {
    Held,
    Available,
    PutOff,
    Finished,
    Done,
    Cancelled,
}

impl List {
    /// Its tasks, as SQL.
    const fn tasks(self) -> &'static str {
        match self {
            Self::Held => HELD,
            Self::Available => AVAILABLE,
            Self::PutOff => PUT_OFF,
            Self::Finished => "t.state <> 'open'",
            Self::Done => "t.state = 'done'",
            Self::Cancelled => "t.state = 'cancelled'",
        }
    }
}

/// When a task was first given to an agent that holds it now, as its assignment's id starts: the
/// milliseconds, in hex.
pub(crate) const TAKEN: &str = "(SELECT substr(a.id, instr(a.id, '_') + 1, 12) FROM assignments a
      WHERE a.task_id = t.id AND a.state = 'active' ORDER BY a.created_event_id, a.id LIMIT 1)";

/// Where a task is in the order, by which the next page goes on, so one finished or opened again
/// meanwhile moves no other: its rank, when it finished or was taken, its event and its id.
#[derive(Serialize, Deserialize)]
struct Place(i64, String, i64, String);

/// How the time a task's row says compares with each that was asked for, if it was.
type Times = [(&'static str, Option<Timestamp>); 2];

/// Some of the tasks, as SQL and what it is bound to.
struct Which {
    sql: String,
    with: Vec<Value>,
}

const REFUSED: &str = "the tasks are asked for by find, of up to 200 characters, list, which is \
    held, available, putOff, finished, done or cancelled, project, since and before, which are \
    times, limit, from 1 to 100, and after, each at most once";

/// `GET /v1/tasks`.
pub(crate) async fn list(
    State(core): State<RouteCore>,
    query: Result<Query<Asked>, QueryRejection>,
) -> Response {
    let refused = || fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, REFUSED);
    let Ok(Query(asked)) = query else {
        return refused();
    };
    let limit = asked.limit.unwrap_or(TASKS_PAGE);
    if asked.find.chars().count() > FIND_MAX_CHARS || !(1..=TASKS_PAGE).contains(&limit) {
        return refused();
    }
    let after = asked.after.as_deref().map(serde_json::from_str::<Place>);
    let Ok(after) = after.transpose() else {
        return refused();
    };
    let [Ok(since), Ok(before)] = [&asked.since, &asked.before]
        .map(|at| at.as_deref().map(str::parse::<Timestamp>).transpose())
    else {
        return refused();
    };
    let times = [(">=", since), ("<", before)];
    let read = core.read(move |gated| page(ViewReads::new(gated), &asked, times, limit, after));
    match read.await {
        Ok(Ok(page)) => axum::Json(page).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

fn page(
    gated: ViewReads<'_, '_>,
    asked: &Asked,
    times: Times,
    limit: usize,
    after: Option<Place>,
) -> rusqlite::Result<TaskList> {
    let words: Vec<String> = (asked.find.split_whitespace())
        .map(str::to_ascii_lowercase)
        .collect();
    let which = which(gated, asked, times, &words)?;
    let count = count(gated, &which.sql, params_from_iter(&which.with))?;
    let mut places = places(gated, asked.list, which, &words.join(" "), limit, after)?;
    let more = places.len() > limit;
    places.truncate(limit);
    let next = places.last().filter(|_| more).map(|(place, _)| {
        serde_json::to_string(place)
            .map_err(|err| rusqlite::Error::ToSqlConversionFailure(err.into()))
    });
    Ok(TaskList {
        next: next.transpose()?,
        tasks: rows(gated, &places)?,
        count,
    })
}

/// The tasks `asked` for, `words` being those of its `find`.
fn which(
    gated: ViewReads<'_, '_>,
    asked: &Asked,
    times: Times,
    words: &[String],
) -> rusqlite::Result<Which> {
    let mut sql = asked.list.map_or("1", List::tasks).to_owned();
    let mut with: Vec<Value> = Vec::new();
    for (is, at) in times {
        let Some(at) = at else { continue };
        sql.extend([
            " AND CASE t.state WHEN 'open' THEN ifnull(",
            TAKEN,
            ", substr(t.id, instr(t.id, '_') + 1, 12)) ",
            is,
            " ? ELSE t.finished_at ",
            is,
            " ? END",
        ]);
        with.push(format!("{:012x}", at.as_millisecond().max(0)).into());
        with.push(format!("{at:.3}").into());
    }
    for word in words {
        sql.push_str(
            " AND instr(lower(ifnull(t.short_prefix || '-' || t.short_number || ' ', '') || t.title), ?) > 0",
        );
        with.push(word.clone().into());
    }
    if let Some(project) = &asked.project {
        let labels = labels(gated, project)?;
        let none = if project.is_empty() {
            "t.project IS NULL OR "
        } else {
            ""
        };
        let marks = vec!["?"; labels.len()].join(", ");
        sql.extend([" AND (", none, "t.project IN (", &marks, "))"]);
        with.extend(labels.into_iter().map(Value::from));
    }
    Ok(Which { sql, with })
}

/// What the tasks of `project` are labelled: its name in any case, and for none, each name no
/// project has now, as a label outlives its project.
fn labels(gated: ViewReads<'_, '_>, project: &str) -> rusqlite::Result<Vec<String>> {
    let mut labels = gated.query_map(
        "SELECT DISTINCT project FROM tasks WHERE project IS NOT NULL",
        (),
        |row| row.get::<_, String>(0),
    )?;
    if project.is_empty() {
        let keys = gated.query_map("SELECT name_key FROM projects", (), |row| row.get(0))?;
        let keys: HashSet<String> = keys.into_iter().collect();
        labels.retain(|label| !keys.contains(&name_key(label)));
    } else {
        let key = name_key(project);
        labels.retain(|label| name_key(label) == key);
    }
    Ok(labels)
}

/// The place of each task of a page and of the one after it, with whether it is put off. `find` is
/// what was asked for, in lower case.
fn places(
    gated: ViewReads<'_, '_>,
    list: Option<List>,
    which: Which,
    find: &str,
    limit: usize,
    after: Option<Place>,
) -> rusqlite::Result<Vec<(Place, bool)>> {
    let mut with = vec![Value::from(find.to_owned()), Value::from(find.to_owned())];
    with.extend(which.with);
    let mut from = "1";
    if let Some(Place(rank, at, event, id)) = after {
        from = "rank > ? OR (rank = ? AND (at < ? OR (at = ? AND (event, id) > (?, ?))))";
        with.extend([
            rank.into(),
            rank.into(),
            at.clone().into(),
            at.into(),
            event.into(),
            id.into(),
        ]);
    }
    let at = if matches!(list, Some(List::Held)) {
        TAKEN
    } else {
        "ifnull(t.finished_at, '')"
    };
    let behind = if matches!(list, Some(List::Available)) {
        WAITS
    } else {
        "t.state <> 'open'"
    };
    gated.query_map(
        &format!(
            "SELECT rank, at, event, id, put_off FROM (
               SELECT t.id, t.put_off, {at} AS at,
                      CASE t.state WHEN 'open' THEN t.created_event_id ELSE -t.updated_event_id END AS event,
                      CASE WHEN lower(t.short_prefix || '-' || t.short_number) = ?
                             OR CAST(t.short_number AS TEXT) = ? THEN 0 ELSE 2 END
                        + ({behind}) AS rank
                 FROM tasks t WHERE {which})
              WHERE {from} ORDER BY rank, at DESC, event, id LIMIT {limit}",
            which = which.sql,
            limit = limit + 1,
        ),
        params_from_iter(with),
        |row| {
            let place = Place(row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            Ok((place, row.get(4)?))
        },
    )
}

/// The rows of the tasks at `places`, in that order.
fn rows(gated: ViewReads<'_, '_>, places: &[(Place, bool)]) -> rusqlite::Result<Vec<ListedTask>> {
    let ids: Vec<Value> = places
        .iter()
        .map(|(Place(.., id), _)| Value::from(id.clone()))
        .collect();
    let marks = vec!["?"; ids.len()].join(", ");
    let with = || params_from_iter(&ids);
    let put_off: HashSet<&str> = places
        .iter()
        .filter(|(_, put_off)| *put_off)
        .map(|(Place(.., id), _)| id.as_str())
        .collect();
    let mut rows: HashMap<TaskId, ListedTask> = HashMap::new();
    for row in finished(gated, &marks, with)? {
        rows.insert(row.id.clone(), ListedTask::Finished(row));
    }
    for row in unheld(gated, &marks, OLDEST_FIRST, with)? {
        let id = row.id.clone();
        let stands = if put_off.contains(id.as_str()) {
            ListedTask::PutOff
        } else {
            ListedTask::Available
        };
        rows.insert(id, stands(row));
    }
    for row in held(gated, &marks, with)? {
        rows.insert(row.id.clone(), ListedTask::Held(row));
    }
    Ok(places
        .iter()
        .filter_map(|(Place(.., id), _)| rows.remove(&TaskId::parse(id)?))
        .collect())
}
