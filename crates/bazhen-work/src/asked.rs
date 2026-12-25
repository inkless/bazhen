//! Who is asked first of the questions agents in a project ask under a name, as the human chose on
//! a paired device: themselves, or an agent. What they never chose goes by the lists of
//! `answers.toml`. The name is the asker's own word, compared and never read.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{
    Caller, LayerTx, NotPaired, PairedDevice, RouteCore, Turn, Undelivered,
};
use bazhen_protocol::edge::{EdgeCheck, KEY_RULE, QUESTION_NAME_RULE, Refused, edge, is_key};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::TaskCommandResponse;
use bazhen_protocol::text::literal;
use bazhen_store::Gated;
use rusqlite::OptionalExtension as _;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};

use crate::questions::{LISTS, move_open};
use crate::task_verbs::{Granting, answer, once_in};

/// The most characters of a project's name.
pub const PROJECT_MAX_CHARS: usize = 255;

/// The most characters of a project's name its notice says: a row of the inbox is cut, and the
/// device comes after the name.
const PROJECT_SAID_CHARS: usize = 40;

const PROJECT_RULE: &str = "project is 1 to 255 characters";

/// Who is asked a question first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum AskedFirst {
    /// The human, and no agent.
    Human,
    /// An agent, wherever one can be asked, and then the human.
    Agent,
}

impl AskedFirst {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
        }
    }

    /// Whoever `turns` have asked first.
    pub(crate) const fn by(turns: &[Turn]) -> Self {
        if turns.is_empty() {
            Self::Human
        } else {
            Self::Agent
        }
    }
}

impl ToSql for AskedFirst {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(self.as_str().into())
    }
}

impl FromSql for AskedFirst {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        [Self::Human, Self::Agent]
            .into_iter()
            .find(|first| first.as_str() == text)
            .ok_or(FromSqlError::InvalidType)
    }
}

/// `POST /v1/questions/asked`: who is asked first, from now on, of the questions agents in
/// `project` ask under `name`. Those still open move with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ChooseAskedRequest {
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = 200)))]
    pub idempotency_key: String,
    /// The agents' project, whole and as they have it.
    #[cfg_attr(feature = "schema", schemars(length(min = 1, max = PROJECT_MAX_CHARS)))]
    pub project: String,
    #[cfg_attr(
        feature = "schema",
        schemars(regex(pattern = "^[a-z][a-z0-9-]{0,31}$"))
    )]
    pub name: String,
    pub first: AskedFirst,
}

impl EdgeCheck for ChooseAskedRequest {
    fn checked(self) -> Result<Self, Refused> {
        if !is_key(&self.idempotency_key) {
            return Err(Refused(KEY_RULE.to_owned()));
        }
        if !(1..=PROJECT_MAX_CHARS).contains(&self.project.chars().count()) {
            return Err(Refused(PROJECT_RULE.to_owned()));
        }
        if Role::parse(&self.name).is_none() {
            return Err(Refused(QUESTION_NAME_RULE.to_owned()));
        }
        Ok(self)
    }
}

/// `POST /v1/questions/asked`: a paired device's alone. Agents are refused by the caller guard, as
/// the route isn't opened to them.
pub(crate) async fn choose(
    State(core): State<RouteCore>,
    Extension(caller): Extension<Caller>,
    device: Result<PairedDevice, NotPaired>,
    body: Bytes,
) -> Response {
    answer(chosen(&core, &caller, device, &body).await)
}

async fn chosen(
    core: &RouteCore,
    caller: &Caller,
    device: Result<PairedDevice, NotPaired>,
    body: &[u8],
) -> Result<TaskCommandResponse, Granting> {
    let req =
        edge::<ChooseAskedRequest>(body).map_err(|refused| Undelivered::invalid(refused.0))?;
    let device = device.map_err(unpaired)?;
    let kept = serde_json::to_string(&req)?;
    core.acting_for(caller)
        .write(move |tx| {
            once_in(tx, &req.idempotency_key, &kept, || {
                record(tx, &req, &device)
            })
        })
        .await?
}

fn unpaired(err: NotPaired) -> Granting {
    Granting::Refused(TaskRefused {
        refusal: Refusal::Forbidden,
        message: err.to_string(),
    })
}

/// Records what `device` chose, tells of it, and moves the questions still open; nothing where that
/// was chosen already.
fn record(
    tx: &LayerTx<'_>,
    req: &ChooseAskedRequest,
    device: &PairedDevice,
) -> Result<TaskCommandResponse, Granting> {
    if choice(tx, &req.project, &req.name)? == Some(req.first) {
        return Ok(TaskCommandResponse { event_ids: vec![] });
    }
    let before = tx.reads().latest_event_id()?;
    let who = match req.first {
        AskedFirst::Human => "You are",
        AskedFirst::Agent => "An agent is",
    };
    let mut said: String = req.project.chars().take(PROJECT_SAID_CHARS).collect();
    if said != req.project {
        said.push('…');
    }
    let project = literal(&said);
    let change = format!("{who} asked first about {} in {project}, set", req.name);
    tx.asked_changed(device, &change)?
        .ok_or_else(|| unpaired(NotPaired))?;
    tx.execute(
        "INSERT INTO asked_first (project, name, first) VALUES (?, ?, ?)
         ON CONFLICT (project, name) DO UPDATE SET first = excluded.first",
        (&req.project, &req.name, req.first),
    )?;
    move_open(tx, &req.project, &req.name, req.first)
        .map_err(|err| Granting::Internal(err.to_string()))?;
    Ok(TaskCommandResponse {
        event_ids: (before + 1..=tx.reads().latest_event_id()?).collect(),
    })
}

fn choice(gated: &Gated<'_>, project: &str, name: &str) -> rusqlite::Result<Option<AskedFirst>> {
    gated
        .query_row(
            "SELECT first FROM asked_first WHERE project = ? AND name = ?",
            (project, name),
            |row| row.get(0),
        )
        .optional()
}

/// What the human chose for what `asker` asks under `name`, if they did.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn choice_for(
    gated: &Gated<'_>,
    asker: &AgentId,
    name: Option<&str>,
) -> rusqlite::Result<Option<AskedFirst>> {
    let project = gated.reads().agent_project(asker.as_str())?;
    match project.zip(name) {
        Some((project, name)) => choice(gated, &project, name),
        None => Ok(None),
    }
}

/// The agents asked, in order, before the human is, of what `asker` asks now under `name`. Where the
/// human chose that an agent is, they are the first list's that asks one: the name's, the one for
/// all, or, with neither, whoever gave the task.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn turns_for(
    tx: &LayerTx<'_>,
    asker: &AgentId,
    name: Option<&str>,
) -> rusqlite::Result<Vec<Turn>> {
    match choice_for(tx, asker, name)? {
        None => tx.turns(&LISTS, name),
        Some(AskedFirst::Human) => Ok(Vec::new()),
        Some(AskedFirst::Agent) => {
            for list in [name, None] {
                let turns = tx.turns(&LISTS, list)?;
                if !turns.is_empty() {
                    return Ok(turns);
                }
            }
            Ok(vec![Turn {
                who: LISTS.word.to_owned(),
                time: Some(LISTS.time),
            }])
        }
    }
}
