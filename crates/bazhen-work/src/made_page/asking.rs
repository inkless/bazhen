//! `/v1/notebook-made/<path>`: whether a plugin makes the file at that path, how its page stands, and
//! asking for a new one. Only a paired device may do either.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse as _, Response};
use bazhen_daemon::files::below;
use bazhen_daemon::layer::{Ended, PairedDevice, RouteCore, Stands, fail, internal};
use bazhen_protocol::daemon::ErrorCode;
use bazhen_protocol::edge::{EdgeCheck, Refused, edge};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use super::place::Way;
use super::{PAGE, Page, pages};
use crate::notebook_file::missing;
use crate::store::projects::all;

/// How old a page may be before opening it asks for a new one, and how long after a run failed opening
/// it asks for no other.
const FRESH: Duration = Duration::from_mins(10);

/// `GET /v1/notebook-made/<path>`, and what `POST` answers: how the page at that path in the notebook
/// stands, which a plugin makes. The path is as in `GET /v1/notebook/<path>`, and the file needn't be
/// there yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MadePage {
    /// The plugin that makes it, by its name; null where none does, and then so is all else.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub plugin: Option<String>,
    /// When the file that is there was written, by its own time; null where there is none, and where
    /// one is there that can't be read.
    #[cfg_attr(feature = "schema", schemars(schema_with = "time_schema"))]
    pub made_at: Option<String>,
    /// Whether a run that makes it is under way, or waits for another page of the plugin.
    pub making: bool,
    #[cfg_attr(feature = "schema", schemars(schema_with = "run_schema"))]
    pub last_run: Option<MadePageRun>,
}

/// How the last run that was to make a page ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MadePageRun {
    pub how: MadePageRunEnd,
    /// When it ended; null where none did.
    #[cfg_attr(feature = "schema", schemars(schema_with = "time_schema"))]
    pub at: Option<String>,
    /// Why it failed, with what its script said on stderr; null unless it did.
    #[cfg_attr(feature = "schema", schemars(schema_with = "text_schema"))]
    pub why: Option<String>,
}

/// How a run that was to make a page ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MadePageRunEnd {
    Made,
    /// The page from before is still there, if there was one.
    Failed,
    /// No run has ended since Bazhen started or the plugin was confirmed, whichever was last. How one
    /// before that ended isn't known.
    NoneSinceStart,
}

/// `POST /v1/notebook-made/<path>`: asks for the page to be made anew. A run under way is joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AskMadePageRequest {
    /// Whether the human asked for a new page. False where they only opened it: then it is made if it is
    /// over ten minutes old or isn't there, and no run failed in the last ten.
    pub pressed: bool,
}

impl EdgeCheck for AskMadePageRequest {
    fn checked(self) -> Result<Self, Refused> {
        Ok(self)
    }
}

#[cfg(feature = "schema")]
fn text_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": ["string", "null"] })
}

#[cfg(feature = "schema")]
fn time_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["string", "null"], "pattern": bazhen_protocol::time::TIMESTAMP_PATTERN,
    })
}

#[cfg(feature = "schema")]
fn run_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let run = generator.subschema_for::<MadePageRun>();
    schemars::json_schema!({ "anyOf": [run, { "type": "null" }] })
}

/// A page as it was found on the disk.
struct Looked {
    /// None where there is none; an error where it is there and that can't be told.
    made: Result<Option<SystemTime>, ()>,
    /// When it was looked at, before the disk was.
    at: Instant,
}

/// Whether a page that somebody opened, and was found as `looked` says, is to be made anew at `now`,
/// given how its last run ended.
fn is_due(looked: &Looked, now: (SystemTime, Instant), last: Option<&Ended>) -> bool {
    let (time, now) = now;
    // Only who presses the button has a page replaced that can't be looked at.
    let Ok(made) = looked.made else {
        return false;
    };
    let settled = last.is_some_and(|last| {
        // One that ended since the page was looked at has made it, or has just failed.
        last.when >= looked.at
            || (last.run.problem.is_some() && now.duration_since(last.when) < FRESH)
    });
    // A time in the future says nothing of when it was made.
    let age = made.and_then(|made| time.duration_since(made).ok());
    !settled && age.is_none_or(|age| age > FRESH)
}

/// How `page` stands, found as `looked` says.
fn said(page: Page, looked: &Looked, stands: Stands) -> MadePage {
    let time = |time: SystemTime| {
        let time = jiff::Timestamp::try_from(time).ok()?;
        Some(format!("{time:.3}"))
    };
    let run = match stands.last {
        None => MadePageRun {
            how: MadePageRunEnd::NoneSinceStart,
            at: None,
            why: None,
        },
        Some(Ended { run, .. }) => MadePageRun {
            how: match run.problem {
                None => MadePageRunEnd::Made,
                Some(_) => MadePageRunEnd::Failed,
            },
            at: Some(run.at),
            why: run.problem,
        },
    };
    MadePage {
        plugin: Some(page.wanted.plugin),
        made_at: looked.made.ok().flatten().and_then(time),
        making: stands.is_under_way,
        last_run: Some(run),
    }
}

/// Why how a page stands can't be told.
type Untold = Box<dyn std::error::Error + Send + Sync>;

/// The page at `at`, a path in the notebook, as a plugin makes it, and as it is on the disk; none where
/// none does. The path is compared letter by letter.
async fn found(core: &RouteCore, at: PathBuf) -> Result<Option<(Page, Looked)>, Untold> {
    let parts = core.confirmed_plugins(PAGE).await?;
    let projects = core.read(all).await??;
    let mut pages = pages(&projects, &parts).into_iter();
    let Some(page) = pages.find(|page| page.at == at) else {
        return Ok(None);
    };
    let (folders, looked) = (core.folders(), Instant::now());
    // What is no file, or behind a link, is no page: the run that is to make it says so.
    let made = move || match Way::to(&folders, &at) {
        Ok(way) => way.made().map_err(drop),
        Err(_) => Ok(None),
    };
    let made = core.blocking(made).await?;
    Ok(Some((page, Looked { made, at: looked })))
}

/// How the page at `at` stands.
pub(super) async fn stands(core: &RouteCore, at: PathBuf) -> Result<MadePage, Untold> {
    let found = found(core, at).await?;
    Ok(found.map_or_else(MadePage::default, |(page, looked)| {
        let stands = core.stands(&page.wanted);
        said(page, &looked, stands)
    }))
}

/// How the page at `at` stands once it was asked for, by the button where that was `pressed`; none where
/// no plugin makes it.
pub(super) async fn asked(
    core: &RouteCore,
    at: PathBuf,
    pressed: bool,
) -> Result<Option<MadePage>, Untold> {
    let Some((page, looked)) = found(core, at).await? else {
        return Ok(None);
    };
    let now = (SystemTime::now(), Instant::now());
    let stands = core.ask(&page.wanted, |last| pressed || is_due(&looked, now, last));
    Ok(Some(said(page, &looked, stands)))
}

/// The path in the notebook that `uri` names.
fn named(uri: &Uri) -> Option<PathBuf> {
    uri.path().strip_prefix("/notebook-made/").and_then(below)
}

/// `GET /v1/notebook-made/<path>`, to a paired device alone.
pub(crate) async fn show(_: PairedDevice, State(core): State<RouteCore>, uri: Uri) -> Response {
    let Some(at) = named(&uri) else {
        return missing();
    };
    match stands(&core, at).await {
        Ok(page) => axum::Json(page).into_response(),
        Err(err) => internal(&*err),
    }
}

/// `POST /v1/notebook-made/<path>`, to a paired device alone. It answers at once.
pub(crate) async fn ask(
    _: PairedDevice,
    State(core): State<RouteCore>,
    uri: Uri,
    body: Bytes,
) -> Response {
    let pressed = match edge::<AskMadePageRequest>(&body) {
        Ok(asked) => asked.pressed,
        Err(refused) => {
            return fail(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidRequest,
                &refused.0,
            );
        }
    };
    let Some(at) = named(&uri) else {
        return missing();
    };
    match asked(&core, at, pressed).await {
        Ok(Some(page)) => axum::Json(page).into_response(),
        Ok(None) => fail(
            StatusCode::NOT_FOUND,
            ErrorCode::NotFound,
            "no plugin makes this file",
        ),
        Err(err) => internal(&*err),
    }
}

#[cfg(test)]
mod tests;
