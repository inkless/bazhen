//! What agents ask, and who is asked: first whoever gave the asker its task, for [`LEAD_TIME`],
//! then the human. The human's card is raised by [`ask_the_human`] alone, and when is decided
//! here: as the question is asked, as the agent asked
//! first closes or can't answer any more, as it passes the question to them, or as its time runs
//! out. Passed to another agent instead, the question is that agent's alone to answer, in the time
//! that was left.
//!
//! An agent never has its question answered by itself, by one it started, or by one it ever gave
//! work, however many agents lie between: its answer would be the asker's own yes.

use std::collections::HashSet;
use std::time::Duration;

use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{AppendError, HookError, LayerTx, WorkCore};
use bazhen_protocol::ids::{AgentId, AttentionId, TaskId};
use bazhen_protocol::tasks::EscalateResponse;
use bazhen_store::Gated;
use rusqlite::OptionalExtension as _;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::attention::ESCALATION;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::task_mail::{Agent, answered_mail, asked_mail};
use crate::task_verbs::{Granting, name_of};
use crate::telling::reachable;

/// How long the agent asked first has before the human is asked too.
pub(crate) const LEAD_TIME: Duration = Duration::from_mins(15);

/// How often the time spent is taken off what is left: how much too early the human may be asked,
/// and how much of the time a daemon that crashes forgets.
const TICK: Duration = Duration::from_mins(1);

/// A question as its asker puts it, checked.
pub(crate) struct Asking<'a> {
    pub(crate) agent: &'a AgentId,
    pub(crate) task: Option<&'a TaskId>,
    pub(crate) name: Option<&'a str>,
    /// One line, as the inbox can show it.
    pub(crate) text: &'a str,
}

/// Whom a question goes to first.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// This agent, which gave the asker this task or one above it.
    Lead(AgentId, TaskId),
    Human,
    /// The human, as the asker is on this many tasks and named none.
    Unnamed(usize),
}

/// A question an agent was asked, as a row holds it.
struct Asked {
    agent: AgentId,
    task: Option<TaskId>,
    name: Option<String>,
    text: String,
    /// Who may answer it, beside the human.
    lead: Option<AgentId>,
    left: Duration,
    item: Option<AttentionId>,
    ended: bool,
}

fn now() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}

/// Asks `asking` of `first`, or of the human where that agent takes no mail.
///
/// # Errors
///
/// [`Granting`]: a read or a write that failed, or mail refused other than for an agent that takes
/// none now.
pub(crate) fn ask(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    first: &First,
) -> Result<EscalateResponse, Granting> {
    if let First::Lead(lead, _) = first {
        let id: AttentionId = tx.mint()?;
        if sent_to(tx, asking, &id, lead)? {
            record(tx, asking, &id, Some(lead), None)?;
            return Ok(EscalateResponse {
                attention_id: id,
                asked_agent_id: Some(lead.clone()),
                why: None,
            });
        }
    }
    let task = asking.task.map(TaskId::as_str);
    let id = ask_the_human(tx, asking.agent, task, asking.text)?;
    record(tx, asking, &id, None, Some(&id))?;
    Ok(EscalateResponse {
        attention_id: id,
        asked_agent_id: None,
        why: match first {
            First::Unnamed(tasks) => Some(format!(
                "you have {tasks} tasks: name one with --task to ask whoever gave it"
            )),
            First::Lead(..) | First::Human => None,
        },
    })
}

/// Mails `lead` the question `id`; answers whether it takes mail.
fn sent_to(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    lead: &AgentId,
) -> Result<bool, Granting> {
    let mail = mail_asking(tx, asking, id, None, LEAD_TIME)?;
    match tx.send(lead, &format!("question:{id}"), asking.text, &mail) {
        Ok(_) => Ok(true),
        Err(refused) if refused.to_no_one() => Ok(false),
        Err(refused) => Err(refused.into()),
    }
}

/// The mail that asks an agent `asking`, passed on by `passed_by` if one was asked before it, with
/// `left` to answer in.
fn mail_asking(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    passed_by: Option<&AgentId>,
    left: Duration,
) -> Result<String, TaskReadError> {
    let task = match asking.task {
        Some(task) => TaskReads(tx).task(task)?,
        None => None,
    };
    let (from, by) = (name_of(tx, Some(asking.agent))?, name_of(tx, passed_by)?);
    let from = Agent {
        id: asking.agent,
        name: &from,
    };
    let passed_by = passed_by.map(|id| Agent { id, name: &by });
    Ok(asked_mail(id, from, task.as_ref(), asking, passed_by, left))
}

fn record(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    lead: Option<&AgentId>,
    item: Option<&AttentionId>,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO questions (id, agent_id, task_id, name, text, asked_at, lead_id, left_ms,
           attention_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            id.as_str(),
            asking.agent.as_str(),
            asking.task.map(TaskId::as_str),
            asking.name,
            asking.text,
            now(),
            lead.map(AgentId::as_str),
            lead.map(|_| millis(LEAD_TIME)),
            item.map(AttentionId::as_str),
        ),
    )?;
    Ok(())
}

/// Puts `agent`'s question `text` in the human's inbox, about `task` where it names one: the one
/// place a question's card is raised.
fn ask_the_human(
    tx: &LayerTx<'_>,
    agent: &AgentId,
    task: Option<&str>,
    text: &str,
) -> Result<AttentionId, AppendError> {
    let id = tx.raise(ESCALATION, agent, text)?;
    if let Some(task) = task {
        tx.execute(
            "INSERT INTO escalations (attention_id, task_id) VALUES (?, ?)",
            (id.as_str(), task),
        )?;
    }
    Ok(id)
}

/// Whom `asker`'s question about `task` goes to first; about its only task, where it names none.
///
/// # Errors
///
/// [`TaskReadError`].
pub(crate) fn first(
    gated: &Gated<'_>,
    asker: &AgentId,
    task: Option<&TaskId>,
) -> Result<First, TaskReadError> {
    let task = if let Some(task) = task {
        task.clone()
    } else {
        let held = TaskReads(gated).active_assignments_of(asker)?;
        let tasks: HashSet<_> = held.into_iter().map(|a| a.task_id).collect();
        let count = tasks.len();
        match tasks.into_iter().next() {
            Some(only) if count == 1 => only,
            Some(_) => return Ok(First::Unnamed(count)),
            None => return Ok(First::Human),
        }
    };
    match giver(gated, asker, task.clone())? {
        Some(lead) if may_answer(gated, &lead, asker)? => Ok(First::Lead(lead, task)),
        _ => Ok(First::Human),
    }
}

/// Whether `lead` can be asked `asker`'s questions now, and its answer be its own.
fn may_answer(gated: &Gated<'_>, lead: &AgentId, asker: &AgentId) -> Result<bool, TaskReadError> {
    Ok(reachable(gated, lead)? && !answers_to(gated, lead, asker)?)
}

/// The agent that gave `asker` `task`, as its finish is told: the one holding the assignment it was
/// given under, or else the task's owner. For a task that is the asker's own, whoever gave it the
/// nearest task above; none for the human.
fn giver(
    gated: &Gated<'_>,
    asker: &AgentId,
    task: TaskId,
) -> Result<Option<AgentId>, TaskReadError> {
    let reads = TaskReads(gated);
    let mut next = Some(task);
    while let Some(task) = next {
        let Some(view) = reads.task_view(&task)? else {
            return Ok(None);
        };
        if let Some(own) = view.active.iter().find(|a| a.agent_id == *asker) {
            let under = reads.granters(&own.id)?.into_iter().next();
            let giver = under.or(view.owner_agent_id);
            if giver.as_ref() != Some(asker) {
                return Ok(giver);
            }
        }
        next = reads.task(&task)?.and_then(|task| task.parent_task_id);
    }
    Ok(None)
}

/// Whether `agent` is `above`, or `above` started it or ever gave it work, itself or through others.
/// Work that is over counts: else an agent could give one work, be given work back, and take the
/// first away.
fn answers_to(gated: &Gated<'_>, agent: &AgentId, above: &AgentId) -> Result<bool, TaskReadError> {
    let mut seen = HashSet::new();
    let mut next = vec![agent.clone()];
    while let Some(one) = next.pop() {
        if one == *above {
            return Ok(true);
        }
        if seen.insert(one.clone()) {
            next.extend(gated.reads().launched_by(&one)?);
            next.extend(TaskReads(gated).gave_work_to(&one)?);
        }
    }
    Ok(false)
}

/// `agent`'s questions an agent was asked and the human wasn't yet, each with its task.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn waiting(
    gated: &Gated<'_>,
    agent: &AgentId,
) -> rusqlite::Result<Vec<(String, Option<String>)>> {
    gated.query_map(
        "SELECT id, task_id FROM questions
         WHERE agent_id = ? AND attention_id IS NULL AND ended_at IS NULL ORDER BY id",
        [agent.as_str()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

/// The question the item `item` puts to the human, as its asker knows it.
///
/// # Errors
///
/// `SQLite`'s.
pub(crate) fn known_as(gated: &Gated<'_>, item: &AttentionId) -> rusqlite::Result<AttentionId> {
    let id: Option<String> = gated
        .query_row(
            "SELECT id FROM questions WHERE attention_id = ?",
            [item.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(id
        .and_then(|id| AttentionId::parse(&id))
        .unwrap_or_else(|| item.clone()))
}

fn asked(gated: &Gated<'_>, id: &str) -> rusqlite::Result<Option<Asked>> {
    let row = gated
        .query_row(
            "SELECT agent_id, task_id, name, text, lead_id, coalesce(left_ms, 0), attention_id,
               ended_at IS NOT NULL
             FROM questions WHERE id = ?",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()?;
    Ok(
        row.and_then(|(agent, task, name, text, lead, left, item, ended)| {
            Some(Asked {
                agent: AgentId::parse(&agent)?,
                task: task.as_deref().and_then(TaskId::parse),
                name,
                text,
                lead: lead.as_deref().and_then(AgentId::parse),
                left: Duration::from_millis(u64::try_from(left).unwrap_or(0)),
                item: item.as_deref().and_then(AttentionId::parse),
                ended,
            })
        }),
    )
}

/// The question `id`, still open and `by`'s to answer.
fn held(tx: &LayerTx<'_>, id: &str, by: &AgentId) -> Result<(AttentionId, Asked), Granting> {
    let no_question = || Granting::NoQuestion(id.to_owned());
    let known = AttentionId::parse(id).ok_or_else(no_question)?;
    let asked = asked(tx, id)?.ok_or_else(no_question)?;
    if asked.lead.as_ref() != Some(by) {
        let message = match &asked.lead {
            Some(lead) => format!("{id} is {lead}'s to answer, not yours"),
            None => format!("{id} wasn't asked of you"),
        };
        return Err(refused(Refusal::Forbidden, message));
    }
    if asked.ended {
        return Err(refused(Refusal::Conflict, format!("{id} is closed")));
    }
    if let Some(item) = &asked.item {
        let open = tx.reads().open_attention(asked.agent.as_str())?;
        if !open.iter().any(|one| one.id == *item) {
            return Err(refused(
                Refusal::Conflict,
                format!("{id} is closed: the human saw to it first"),
            ));
        }
    }
    Ok((known, asked))
}

/// Refuses `by` whatever decides `asked` once its asker started it or gave it work: asked of it
/// once, but the asker may have given it work since.
fn check_unbound(tx: &LayerTx<'_>, by: &AgentId, asked: &Asked) -> Result<(), Granting> {
    if answers_to(tx, by, &asked.agent)? {
        return Err(refused(
            Refusal::Forbidden,
            format!(
                "{} started you or gave you work, so you can't answer it, nor say which agent \
                 does: the human is asked instead",
                asked.agent
            ),
        ));
    }
    Ok(())
}

/// Has `by`, the agent asked, answer the question `id` in `words`, which reach its asker as mail
/// from it; an item the human has of it by then goes. Answers the events recorded. The first
/// answer stands: once the human has answered or dismissed it, `by` is refused.
///
/// # Errors
///
/// [`Granting`].
pub(crate) fn answer(
    tx: &LayerTx<'_>,
    id: &str,
    by: &AgentId,
    words: &str,
) -> Result<Vec<u64>, Granting> {
    let (known, asked) = held(tx, id, by)?;
    check_unbound(tx, by, &asked)?;
    let name = name_of(tx, Some(by))?;
    let mail = answered_mail(
        &known,
        Agent {
            id: by,
            name: &name,
        },
        &asked.text,
        words,
    );
    let sent = tx.send(&asked.agent, &format!("answer:{id}"), words, &mail)?;
    let mut event_ids = sent.event_ids;
    tx.execute(
        "UPDATE questions SET answer = ?, ended_at = ? WHERE id = ?",
        (words, now(), id),
    )?;
    if let Some(item) = &asked.item {
        event_ids.push(tx.withdraw(item)?);
    }
    Ok(event_ids)
}

/// Has `by`, the agent asked, pass the question `id` on, under the verb's `key`. To the human, who is
/// asked at once, and `by` may still answer. Or to the agent `to`, in the time `by` had left, which
/// alone may answer it from then on: one that could itself have been asked, as nothing else
/// keeps the asker from its own yes. Answers the events recorded.
///
/// # Errors
///
/// [`Granting`]; the question then stays where it is.
pub(crate) fn pass_on(
    tx: &LayerTx<'_>,
    id: &str,
    by: &AgentId,
    to: Option<&AgentId>,
    key: &str,
) -> Result<Vec<u64>, Granting> {
    let (known, asked) = held(tx, id, by)?;
    if asked.item.is_some() {
        return Err(refused(
            Refusal::Conflict,
            format!("the human is asked {id} already"),
        ));
    }
    if !reachable(tx, &asked.agent)? {
        return Err(refused(
            Refusal::Conflict,
            format!("{} is gone: nobody waits for {id}", asked.agent),
        ));
    }
    let Some(to) = to else {
        let task = asked.task.as_ref().map(TaskId::as_str);
        turn(tx, id, &asked.agent, task, &asked.text)?;
        return Ok(vec![tx.reads().latest_event_id()?]);
    };
    if to == by {
        return Err(refused(Refusal::Conflict, format!("you have {id} already")));
    }
    check_unbound(tx, by, &asked)?;
    if answers_to(tx, to, &asked.agent)? {
        return Err(refused(
            Refusal::Forbidden,
            format!(
                "{to} can't answer {id}: it is the agent that asks, or was started or given work \
                 by it. Pass it to another agent, or to the human"
            ),
        ));
    }
    let asking = Asking {
        agent: &asked.agent,
        task: asked.task.as_ref(),
        name: asked.name.as_deref(),
        text: &asked.text,
    };
    let mail = mail_asking(tx, &asking, &known, Some(by), asked.left)?;
    let sent = tx.deliver(to, &format!("{key}:passed"), &mail)?;
    tx.execute(
        "UPDATE questions SET lead_id = ? WHERE id = ?",
        (to.as_str(), id),
    )?;
    Ok(sent.event_ids)
}

fn refused(refusal: Refusal, message: String) -> Granting {
    Granting::Refused(TaskRefused { refusal, message })
}

/// Asks the human each question waiting for the agent `agent`, now closed, and ends each it was
/// waiting on itself.
///
/// # Errors
///
/// [`AppendError`]; the core undoes what the hook wrote, logs it, and the close goes ahead.
pub(crate) fn on_close(tx: &LayerTx<'_>, agent: &AgentId) -> Result<(), HookError> {
    Ok(turn_to_the_human(
        tx,
        "lead_id = ?1 OR agent_id = ?1",
        [agent.as_str()],
    )?)
}

/// Turns the waiting questions `which` picks to the human, and ends those whose asker is gone.
fn turn_to_the_human(
    tx: &LayerTx<'_>,
    which: &str,
    params: impl rusqlite::Params,
) -> Result<(), AppendError> {
    let due: Vec<(String, String, Option<String>, String)> = tx.query_map(
        &format!(
            "SELECT id, agent_id, task_id, text FROM questions
             WHERE attention_id IS NULL AND ended_at IS NULL AND ({which}) ORDER BY id"
        ),
        params,
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    for (id, agent, task, text) in due {
        match AgentId::parse(&agent) {
            Some(agent) if reachable(tx, &agent)? => {
                turn(tx, &id, &agent, task.as_deref(), &text)?;
            }
            _ => {
                tx.execute(
                    "UPDATE questions SET ended_at = ? WHERE id = ?",
                    (now(), &id),
                )?;
            }
        }
    }
    Ok(())
}

/// Asks the human the question `id` that `agent` asked an agent first.
fn turn(
    tx: &LayerTx<'_>,
    id: &str,
    agent: &AgentId,
    task: Option<&str>,
    text: &str,
) -> Result<(), AppendError> {
    let item = ask_the_human(tx, agent, task, text)?;
    tx.execute(
        "UPDATE questions SET attention_id = ? WHERE id = ?",
        (item.as_str(), id),
    )?;
    Ok(())
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

/// Takes `spent` off the time of every agent asked, all of it from one that can't answer any more:
/// it failed, or the asker gave it work since. Then asks the human what has none left.
pub(crate) fn spend(tx: &LayerTx<'_>, spent: Duration) -> Result<(), HookError> {
    tx.execute(
        "UPDATE questions SET left_ms = left_ms - ?
         WHERE attention_id IS NULL AND ended_at IS NULL",
        [millis(spent)],
    )?;
    let waiting: Vec<(String, String, String)> = tx.query_map(
        "SELECT id, agent_id, lead_id FROM questions
         WHERE attention_id IS NULL AND ended_at IS NULL AND left_ms > 0",
        (),
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    for (id, asker, lead) in waiting {
        let able = match (AgentId::parse(&lead), AgentId::parse(&asker)) {
            (Some(lead), Some(asker)) => may_answer(tx, &lead, &asker)?,
            _ => false,
        };
        if !able {
            tx.execute("UPDATE questions SET left_ms = 0 WHERE id = ?", [&id])?;
        }
    }
    Ok(turn_to_the_human(tx, "left_ms <= 0", ())?)
}

/// Counts down the time of the agents asked, beside the daemon.
pub(crate) fn start(core: WorkCore, stop: CancellationToken, tracker: &TaskTracker) {
    tracker.spawn(count_down(core, stop));
}

/// Runs [`spend`] every [`TICK`], the first at once. It counts on tokio's clock, which stops while
/// the machine sleeps, as the agent asked does. One that fails is made up for by the next.
async fn count_down(core: WorkCore, stop: CancellationToken) {
    let mut last = Instant::now();
    loop {
        let at = Instant::now();
        let spent = at.duration_since(last);
        match core.write(move |tx| spend(tx, spent)).await {
            Ok(Ok(())) => last = at,
            Ok(Err(err)) => tracing::warn!("bazhen: questions weren't passed to the human: {err}"),
            Err(err) => tracing::warn!("bazhen: questions weren't passed to the human: {err}"),
        }
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = tokio::time::sleep(TICK) => {}
        }
    }
}
