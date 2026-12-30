//! `GET /v1/search`: the tasks, folders and files that are called as some words say, and the tasks and
//! folders whose files say them. Nothing is kept between two searches: each reads the files as they are, so what it finds is what
//! is there, and it stops at the bounds below, saying what it left out.

mod files;
mod names;
mod page;
mod place;
mod rank;
mod store;
mod words;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::layer::{Most, RouteCore, Unavailable, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::short_ids::ShortId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, SemaphorePermit};

pub(crate) use self::files::{Around, says};
use self::rank::Place;

/// How much one search reads.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    /// Of all the files there are, in whatever folder.
    listed: Most,
    /// The bytes of one file.
    file: u64,
    /// From its start, once its turn has come.
    time: Duration,
    /// How many files are read at once.
    readers: usize,
}

/// The most bytes a file has that is read.
pub(crate) const FILE_MAX_BYTES: u64 = 10 * 1024 * 1024;

const BOUNDS: Bounds = Bounds {
    listed: Most {
        files: 100_000,
        looked: 1_000_000,
    },
    file: FILE_MAX_BYTES,
    time: Duration::from_secs(3),
    readers: 4,
};

/// The most results a page has, and the most names.
pub const SEARCH_PAGE: usize = 100;

/// The most characters `find` may have.
pub const SEARCH_FIND_MAX_CHARS: usize = 200;

/// The most characters of a line that are shown.
pub const SEARCH_LINE_MAX_CHARS: usize = 300;

/// The most files a result names where no words were asked for.
pub const SEARCH_FILES_SHOWN: usize = 20;

/// The most characters `called` may have, which are the most bytes of a file's name.
pub const SEARCH_CALLED_MAX_CHARS: usize = 255;

/// `GET /v1/search`: what is called so, and what says so in its text, each a list of its own: a task may
/// stand in both. The results are in the order of [`SearchPart`]. In each part, what has the words
/// together as they were typed comes first, then what is newest. Where no words were asked for,
/// everything is one part of the results, and there are no names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Search {
    /// What is called so, the best first: exactly so, then with words that start so, then with it in
    /// the middle of a word, then with the rest of it in its place, then with it only across words, as
    /// `foo-bar` has "foobar", then with it only from a name on its way on, as `foo/bar` has; in each the
    /// newest first. Where no text has the words, and no name but so, what is called much like them
    /// comes last. None on a page that goes on with the results.
    #[cfg_attr(feature = "schema", schemars(length(max = SEARCH_PAGE)))]
    pub names: Vec<SearchName>,
    /// How many `names` there are, on this page or not, those that share a row too.
    pub name_count: u64,
    /// What `after` takes for more names; null at the end.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub names_next: Option<String>,
    /// None on a page of names alone, which reads no file.
    #[cfg_attr(feature = "schema", schemars(length(max = SEARCH_PAGE)))]
    pub results: Vec<SearchResult>,
    /// How many there are in each part, on this page or not.
    pub counts: SearchCounts,
    /// What other projects have of it, names and results together, the one with the most first, where one
    /// was asked for.
    pub elsewhere: Vec<SearchElsewhere>,
    /// How many files weren't looked in: too large, closed to the daemon, or not come to in time.
    pub left_out: u64,
    /// Whether there may be files that weren't even listed.
    pub more: bool,
    /// Whether it ran out of time with files still to list or to look in. The same search again comes
    /// further, as the disk's own memory has what this one read.
    pub out_of_time: bool,
    /// What `after` takes for the page after this one; null at the end.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub next: Option<String>,
}

/// How many results each part has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchCounts {
    pub heading: u64,
    pub text: u64,
    pub apart: u64,
}

/// Where in a text the words were found, the best place first: in one heading; in one line, or a
/// paragraph of notes; or on one page, but in no one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum SearchPart {
    Heading,
    Text,
    Apart,
}

/// What a name is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum SearchNamed {
    Task,
    Folder,
    File,
}

/// A task, a folder or a file that is called as was asked for. A task's own folder is the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchName {
    pub of: SearchNamed,
    /// The task's title, or the name of the folder or the file. A project's folder goes by its project's.
    pub name: String,
    /// The task it is, or in whose folder it is; null for none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "task_schema"))]
    pub task: Option<SearchTask>,
    /// The project it is in; null for none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    /// The path of the folder it is in, below its task's, or else below its project's or the one of the
    /// tasks in no project; empty for what is right in that one, for a project's own, and for a task.
    pub below: String,
    /// The folder's path in the notebook; empty for a task and a file.
    pub path: String,
    /// When the file was written, or the newest in the folder or of the task; for a task with none, or
    /// where only tasks were asked for, its own time, as [`SearchStands`] goes. Null for a task finished
    /// before the daemon kept when.
    #[cfg_attr(feature = "schema", schemars(schema_with = "at_schema"))]
    pub at: Option<String>,
    /// The file; null for a task and a folder.
    #[cfg_attr(feature = "schema", schemars(schema_with = "file_schema"))]
    pub file: Option<SearchFile>,
    /// How many files the folder holds, at any depth, of the time asked for; 0 for a task and a file.
    pub file_count: u64,
    /// How many others are called just so, which this row stands for. `called` asks for each.
    pub alike: u64,
    /// The words of it that are like those asked for; null where it has those.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub like: Option<String>,
}

/// A task, or a folder of no task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    /// Null for a folder of no task.
    #[cfg_attr(feature = "schema", schemars(schema_with = "task_schema"))]
    pub task: Option<SearchTask>,
    /// The project it is in; null for none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    /// The folder's path below its project's, or below the one of the tasks in no project; empty for
    /// that folder itself, and for a task with no files.
    pub below: String,
    /// When the file it was found in was written, or its newest; for a task with none, or where only
    /// tasks were asked for, when it was made, taken or finished, as [`SearchStands`] goes. Null for a task
    /// finished before the daemon kept when.
    #[cfg_attr(feature = "schema", schemars(schema_with = "at_schema"))]
    pub at: Option<String>,
    pub part: SearchPart,
    /// The best place of the words in it; null where none were asked for.
    #[cfg_attr(feature = "schema", schemars(schema_with = "hit_schema"))]
    pub hit: Option<SearchHit>,
    /// How many lines have all the words.
    pub places: u64,
    /// How many files have them all.
    pub pages: u64,
    /// Its newest files, where no words were asked for.
    #[cfg_attr(feature = "schema", schemars(length(max = SEARCH_FILES_SHOWN)))]
    pub files: Vec<SearchFile>,
    /// How many files it has, of the kind and time asked for.
    pub file_count: u64,
}

/// A task found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchTask {
    #[cfg_attr(
        feature = "schema",
        schemars(schema_with = "crate::views::id_schema::<bazhen_protocol::ids::kind::Task>")
    )]
    pub id: TaskId,
    /// Null only where the daemon couldn't give it one as it started.
    #[cfg_attr(feature = "schema", schemars(schema_with = "short_id_schema"))]
    pub short_id: Option<ShortId>,
    pub title: String,
    pub stands: SearchStands,
}

/// Where a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SearchStands {
    Held,
    Available,
    PutOff,
    Done,
    Cancelled,
}

/// The best place of the words in a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    /// The file they are in; null for the task's brief.
    #[cfg_attr(feature = "schema", schemars(schema_with = "file_schema"))]
    pub file: Option<SearchFile>,
    /// The heading they stand under; null for none.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub under: Option<String>,
    /// The line, cut around them to [`SEARCH_LINE_MAX_CHARS`]: the one that has them all, or else the
    /// first of them.
    pub line: String,
}

/// A file of a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchFile {
    /// Its path in the result's folder.
    pub path: String,
    /// What follows `/v1/files/` in its address.
    pub address: String,
    #[cfg_attr(feature = "schema", schemars(schema_with = "timestamp_schema"))]
    pub modified_at: String,
    /// Whether it holds an old version of another.
    pub kept: bool,
    /// What it calls itself, where that says more than its name and the result's; else null.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub says: Option<String>,
}

/// What one other project has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SearchElsewhere {
    /// Null for what is in no project.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub project: Option<String>,
    pub count: u64,
}

#[cfg(feature = "schema")]
fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
fn timestamp_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "pattern": bazhen_protocol::time::TIMESTAMP_PATTERN,
    })
}

#[cfg(feature = "schema")]
fn at_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"],
        "pattern": bazhen_protocol::time::TIMESTAMP_PATTERN,
    })
}

#[cfg(feature = "schema")]
fn short_id_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"],
        "pattern": bazhen_protocol::short_ids::SHORT_ID_PATTERN,
    })
}

#[cfg(feature = "schema")]
fn or_null<T: schemars::JsonSchema>(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [generator.subschema_for::<T>(), { "type": "null" }],
    })
}

#[cfg(feature = "schema")]
fn task_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    or_null::<SearchTask>(generator)
}

#[cfg(feature = "schema")]
fn hit_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    or_null::<SearchHit>(generator)
}

#[cfg(feature = "schema")]
fn file_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    or_null::<SearchFile>(generator)
}

/// What the query asks for.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    /// The words to find, all of them; everything where there are none.
    #[serde(default)]
    find: String,
    /// A project's name, empty for what is in none; left out for all.
    project: Option<String>,
    of: Option<Of>,
    /// The tasks alone that stand so.
    state: Option<SearchStands>,
    /// The files alone of this kind.
    kind: Option<FileKind>,
    /// The first time what is found may have.
    since: Option<String>,
    /// The time that what is found is before.
    before: Option<String>,
    /// The page before's `next`, or its `namesNext`.
    after: Option<String>,
    /// Of what is found by name, each that is called just so, and nothing else.
    called: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Of {
    Tasks,
    /// What is called so alone, for which no file is read.
    Names,
    TaskNames,
    /// Of files and folders; the newest files where nothing is typed.
    FileNames,
}

/// What a file is, to a person choosing among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Web,
    Text,
    Picture,
}

/// What is searched for, as the query asks for it.
struct Wanted {
    words: words::Asked,
    /// The words as a place in the notebook, where they can be one.
    written: Option<place::Written>,
    project: Option<String>,
    /// Whether only tasks are, each by the time its row in a list shows.
    tasks: bool,
    /// Whether only names are, and whether only those of files and folders.
    names: bool,
    files: bool,
    state: Option<SearchStands>,
    kind: Option<FileKind>,
    since: Option<String>,
    before: Option<String>,
    after: Option<After>,
    /// Folded.
    called: Option<String>,
}

/// Which of the two lists a page goes on with, and from where.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum After {
    Name(names::Rank),
    Text(Place),
}

impl Wanted {
    /// What `asked` asks for; none where it can't be read.
    fn of(asked: Asked) -> Option<Self> {
        let called = asked.called.as_deref().map(words::folded);
        if asked.find.chars().count() > SEARCH_FIND_MAX_CHARS
            || (asked.called.as_ref())
                .is_some_and(|called| called.chars().count() > SEARCH_CALLED_MAX_CHARS)
        {
            return None;
        }
        // Written as every time here is, so that two compare as they read.
        let time = |at: Option<String>| {
            at.map(|at| at.parse::<Timestamp>().map(|at| format!("{at:.3}")))
                .transpose()
        };
        let after = asked.after.as_deref().map(serde_json::from_str);
        Some(Self {
            words: words::Asked::of(&asked.find),
            written: place::Written::of(asked.find.trim()),
            project: asked.project,
            tasks: matches!(asked.of, Some(Of::Tasks | Of::TaskNames)),
            names: asked.of.is_some_and(|of| of != Of::Tasks),
            files: asked.of == Some(Of::FileNames),
            state: asked.state,
            kind: asked.kind,
            since: time(asked.since).ok()?,
            before: time(asked.before).ok()?,
            after: after.transpose().ok()?,
            called,
        })
    }

    /// Whether only names are, for which no file is read.
    const fn is_of_names(&self) -> bool {
        self.names || self.called.is_some() || matches!(self.after, Some(After::Name(_)))
    }

    const fn is_empty(&self) -> bool {
        self.words.words.is_empty()
    }

    /// Whether what is in `project`, or in none, is of the one asked for.
    fn is_in(&self, project: Option<&str>) -> bool {
        self.project.as_deref().is_none_or(|wanted| {
            let own = project.unwrap_or_default();
            crate::store::projects::name_key(own) == crate::store::projects::name_key(wanted)
        })
    }

    const fn is_timed(&self) -> bool {
        self.since.is_some() || self.before.is_some()
    }

    /// Whether what is dated `at` is of the time asked for.
    fn in_time(&self, at: Option<&str>) -> bool {
        let since = self.since.as_deref();
        let before = self.before.as_deref();
        since.is_none_or(|since| at.is_some_and(|at| at >= since))
            && before.is_none_or(|before| at.is_some_and(|at| at < before))
    }
}

const REFUSED: &str = "a search is asked for by find, of up to 200 characters, project, of, which is \
    tasks, names, taskNames or fileNames, state, which is held, available, put_off, done or cancelled, kind, which is web, text or \
    picture, since and before, which are times, after, and called, of up to 255 characters, each at \
    most once";

/// One search at a time, whoever asks: each reads as fast as the disk allows, so two would only slow
/// each other, and any number of them take one of the daemon's blocking threads.
static TURN: Semaphore = Semaphore::const_new(1);

/// Says that no one waits for a search any more, once its request is dropped: the threads that read
/// for it don't end with it.
struct Waited(Arc<AtomicBool>);

impl Drop for Waited {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// `GET /v1/search`, to the human. A page that asks anew gives up its request before, which ends that
/// search; one of another page waits for its turn.
pub(crate) async fn search(
    State(core): State<RouteCore>,
    query: Result<Query<Asked>, QueryRejection>,
) -> Response {
    let wanted = query.ok().and_then(|Query(asked)| Wanted::of(asked));
    let Some(wanted) = wanted else {
        return fail(StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest, REFUSED);
    };
    let turn = match TURN.acquire().await {
        Ok(turn) => turn,
        Err(err) => return internal(&err),
    };
    let known = match core.read(store::known).await {
        Ok(Ok(known)) => known,
        Ok(Err(err)) => return internal(&err),
        Err(err) => return internal(&err),
    };
    let (config, folders) = (crate::config::at(core.config()), core.folders());
    let found = while_waited(&core, turn, BOUNDS.time, move |goes_on| {
        let now = config.current();
        files::found(&folders, &now, known, &wanted, BOUNDS, goes_on)
    });
    match found.await {
        Ok(Ok(found)) => axum::Json(found).into_response(),
        Ok(Err(err)) => internal(&err),
        Err(err) => internal(&err),
    }
}

/// What `job` answers off the async threads, told whether to go on: until `time` is over, or this is
/// dropped. `turn` is held until the job ends, which a request given up doesn't wait for.
async fn while_waited<T: Send + 'static>(
    core: &RouteCore,
    turn: SemaphorePermit<'static>,
    time: Duration,
    job: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> T + Send + 'static,
) -> Result<T, Unavailable> {
    let given_up = Arc::new(AtomicBool::new(false));
    let _waited = Waited(Arc::clone(&given_up));
    core.blocking(move || {
        let _turn = turn;
        let until = Instant::now() + time;
        job(&|| !given_up.load(Ordering::Relaxed) && Instant::now() < until)
    })
    .await
}

/// What a page says, and the line shown of it for `find`: the search of one file, for the fuzz target.
pub(crate) fn searched(
    name: &str,
    text: &str,
    find: &str,
) -> (crate::fuzzed::Page, Option<String>) {
    let words = words::Asked::of(find);
    let page = page::Form::of(name).page(text);
    let line = rank::seen(&page, &words)
        .map(|seen| words::shortened(&seen.line, &words, SEARCH_LINE_MAX_CHARS));
    let lines = page.text.lines().map(str::to_owned).collect();
    let page = crate::fuzzed::Page {
        lines,
        headings: page.headings,
        title: page.title,
    };
    (page, line)
}

#[cfg(test)]
mod tests;
