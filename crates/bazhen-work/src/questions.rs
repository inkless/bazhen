//! What agents ask, and who is asked: the agents the human's list names, one at a time, and then the
//! human, always. With no list, that is whoever gave the asker its task, for [`LEAD_TIME`]. An agent
//! that can't answer is passed over. The human's card is raised by [`ask_the_human`] alone, and when
//! is decided here: as the question is asked, as the last agent asked closes, can't answer any more
//! or has had its time, or as one passes the question to them. Passed to another agent instead, the
//! question is that agent's alone to answer, in the time that was left. A question keeps the list it
//! was asked under, unless the human chooses since who is asked first: [`move_open`] then moves it.
//!
//! An agent never has its question answered by itself, by one it started, or by one it ever gave
//! work, however many agents lie between: its answer would be the asker's own yes.

use std::collections::HashSet;
use std::time::Duration;

use bazhen_core::task::{Refusal, TaskRefused};
use bazhen_daemon::layer::{AppendError, AskTable, HookError, LayerTx, Turn, WorkCore};
use bazhen_protocol::ids::{AgentId, AttentionId, TaskId};
use bazhen_protocol::names::Role;
use bazhen_protocol::tasks::EscalateResponse;
use bazhen_store::Gated;
use rusqlite::OptionalExtension as _;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::asked::{AskedFirst, choice_for, turns_for};
use crate::attention::ESCALATION;
use crate::store::task_reads::{TaskReadError, TaskReads};
use crate::task_mail::{Agent, Time, answered_mail, asked_mail};
use crate::task_verbs::{Granting, name_of};
use crate::telling::reachable;

/// How long whoever gave the task has before the human is asked too, where no list says.
pub(crate) const LEAD_TIME: Duration = Duration::from_mins(15);

/// The table of `answers.toml` that says whom a question is asked of.
pub(crate) const LISTS: AskTable = AskTable {
    name: "questions",
    word: "lead",
    means: "whoever gave the task",
    time: LEAD_TIME,
    names: |name| Role::parse(name).is_some(),
};

/// The states of an agent that answers nothing until someone starts it again.
const STOPPED: [&str; 2] = ["exited", "lost"];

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
    /// This agent, about this task, where the asker has one it can mean.
    Agent(Next, Option<TaskId>),
    Human,
    /// The human, as the asker is on this many tasks and named none.
    Unnamed(usize),
}

/// An agent whose turn it is to be asked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Next {
    agent: AgentId,
    /// How long it is asked; none, and it is for as long as it can answer.
    time: Option<Duration>,
    /// Those asked after it, before the human is.
    rest: Vec<Turn>,
}

/// A question an agent was asked, as a row holds it.
struct Asked {
    agent: AgentId,
    task: Option<TaskId>,
    name: Option<String>,
    text: String,
    /// Who may answer it, beside the human.
    lead: Option<AgentId>,
    /// What is left of that agent's time; none where it has no limit.
    left: Option<Duration>,
    item: Option<AttentionId>,
    ended: bool,
}

impl Asked {
    fn asking(&self) -> Asking<'_> {
        Asking {
            agent: &self.agent,
            task: self.task.as_ref(),
            name: self.name.as_deref(),
            text: &self.text,
        }
    }
}

fn now() -> String {
    format!("{:.3}", jiff::Timestamp::now())
}

/// Asks `asking` of `first`, or of whoever is next where that agent takes no mail.
///
/// # Errors
///
/// [`Granting`]: a read or a write that failed, or mail refused other than for an agent that takes
/// none now.
pub(crate) fn ask(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    first: First,
) -> Result<EscalateResponse, Granting> {
    let (mut next, why) = match first {
        First::Agent(next, _) => (Some(next), None),
        First::Human => (None, None),
        First::Unnamed(tasks) => (
            None,
            Some(format!(
                "you have {tasks} tasks: name one with --task to ask whoever gave it"
            )),
        ),
    };
    while let Some(one) = next {
        let id: AttentionId = tx.mint()?;
        if sent_to(tx, asking, &id, &one)? {
            record(tx, asking, &id, Some(&one), None)?;
            return Ok(EscalateResponse {
                attention_id: id,
                asked_agent_id: Some(one.agent),
                why: None,
            });
        }
        next = next_of(tx, asking.agent, asking.task, Some(&one.agent), &one.rest)?;
    }
    let task = asking.task.map(TaskId::as_str);
    let id = ask_the_human(tx, asking.agent, task, asking.text)?;
    record(tx, asking, &id, None, Some(&id))?;
    Ok(EscalateResponse {
        attention_id: id,
        asked_agent_id: None,
        why,
    })
}

/// Mails `next` the question `id`; answers whether it takes mail.
fn sent_to(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    next: &Next,
) -> Result<bool, Granting> {
    let mail = mail_asking(tx, asking, id, None, next.has())?;
    match tx.send(&next.agent, &format!("question:{id}"), asking.text, &mail) {
        Ok(_) => Ok(true),
        Err(refused) if refused.to_no_one() => Ok(false),
        Err(refused) => Err(refused.into()),
    }
}

impl Next {
    /// What it is told of its time.
    fn has(&self) -> Time {
        Time {
            left: self.time,
            others: !self.rest.is_empty(),
        }
    }
}

/// The mail that asks an agent `asking`, passed on by `passed_by` if one had it before and did, with
/// `time` to answer in.
fn mail_asking(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    passed_by: Option<&AgentId>,
    time: Time,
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
    Ok(asked_mail(id, from, task.as_ref(), asking, passed_by, time))
}

fn record(
    tx: &LayerTx<'_>,
    asking: &Asking<'_>,
    id: &AttentionId,
    next: Option<&Next>,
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
            next.map(|next| next.agent.as_str()),
            next.and_then(|next| next.time).map(millis),
            item.map(AttentionId::as_str),
        ),
    )?;
    keep_turns(tx, id.as_str(), next.map_or(&[], |next| &next.rest))
}

/// Keeps `turns` as whom the question `id`, which has none, is still to be asked of.
fn keep_turns(tx: &LayerTx<'_>, id: &str, turns: &[Turn]) -> rusqlite::Result<()> {
    for (turn, behind) in turns.iter().rev().zip(0_i64..) {
        tx.execute(
            "INSERT INTO question_turns (question_id, behind, who, time_ms) VALUES (?, ?, ?, ?)",
            (id, behind, &turn.who, turn.time.map(millis)),
        )?;
    }
    Ok(())
}

/// Whom the question `id` is still to be asked of before the human is, in order.
fn turns_left(gated: &Gated<'_>, id: &str) -> rusqlite::Result<Vec<Turn>> {
    gated.query_map(
        "SELECT who, time_ms FROM question_turns WHERE question_id = ? ORDER BY behind DESC",
        [id],
        |row| {
            Ok(Turn {
                who: row.get(0)?,
                time: row.get::<_, Option<i64>>(1)?.map(time_of),
            })
        },
    )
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

/// Whom of `turns`, and the human after them, `asker`'s question about `task` goes to first; about
/// its only task, where it names none.
///
/// # Errors
///
/// [`TaskReadError`].
pub(crate) fn first(
    gated: &Gated<'_>,
    asker: &AgentId,
    task: Option<&TaskId>,
    turns: &[Turn],
) -> Result<First, TaskReadError> {
    let mut several = None;
    let task = if let Some(task) = task {
        Some(task.clone())
    } else {
        let held = TaskReads(gated).active_assignments_of(asker)?;
        let tasks: HashSet<_> = held.into_iter().map(|a| a.task_id).collect();
        several = Some(tasks.len()).filter(|count| *count > 1);
        tasks.into_iter().next().filter(|_| several.is_none())
    };
    Ok(match next_of(gated, asker, task.as_ref(), None, turns)? {
        Some(next) => First::Agent(next, task),
        None => match several {
            Some(count) if turns.iter().any(|turn| turn.who == LISTS.word) => First::Unnamed(count),
            _ => First::Human,
        },
    })
}

/// The first of `turns` that can be asked `asker`'s question about `task` now, after `had`, if one
/// had it; none for the human, whose turn it is once no agent is left. It is theirs too where a turn
/// is of whoever gave the task and that is the human, or no one can tell: nobody stands in for them.
fn next_of(
    gated: &Gated<'_>,
    asker: &AgentId,
    task: Option<&TaskId>,
    had: Option<&AgentId>,
    turns: &[Turn],
) -> Result<Option<Next>, TaskReadError> {
    let mut left = turns.iter();
    while let Some(turn) = left.next() {
        let agent = if turn.who == LISTS.word {
            let lead = match task {
                Some(task) => giver(gated, asker, task.clone())?,
                None => None,
            };
            if lead.is_none() {
                return Ok(None);
            }
            lead
        } else {
            let named = gated.reads().resolve_agent(&turn.who)?;
            named.as_deref().and_then(AgentId::parse)
        };
        if let Some(agent) = agent
            && had != Some(&agent)
            && may_have(gated, &agent, asker, turn.time.is_some())?
        {
            return Ok(Some(Next {
                agent,
                time: turn.time,
                rest: left.as_slice().to_vec(),
            }));
        }
    }
    Ok(None)
}

/// Whether `agent` can have `asker`'s question now. Where nothing ends its time, it must be up as
/// well: a question would wait for nobody with one that stopped.
fn may_have(
    gated: &Gated<'_>,
    agent: &AgentId,
    asker: &AgentId,
    timed: bool,
) -> Result<bool, TaskReadError> {
    let state = gated.reads().agent_state(agent.as_str())?;
    let up = state.is_some_and(|state| !STOPPED.contains(&state.as_str()));
    Ok((timed || up) && may_answer(gated, agent, asker)?)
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
            "SELECT agent_id, task_id, name, text, lead_id, left_ms, attention_id,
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
                    row.get::<_, Option<i64>>(5)?,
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
                left: left.map(time_of),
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
    if let Some(item) = &asked.item
        && !is_open(tx, &asked.agent, item)?
    {
        return Err(refused(
            Refusal::Conflict,
            format!("{id} is closed: the human saw to it first"),
        ));
    }
    if choice_for(tx, &asked.agent, asked.name.as_deref())? == Some(AskedFirst::Human) {
        return Err(refused(
            Refusal::Forbidden,
            format!("the human has {id} now: they chose to answer it themselves"),
        ));
    }
    Ok((known, asked))
}

/// Whether the human still has `item`, of `agent`'s, to see to.
fn is_open(gated: &Gated<'_>, agent: &AgentId, item: &AttentionId) -> rusqlite::Result<bool> {
    let open = gated.reads().open_attention(agent.as_str())?;
    Ok(open.iter().any(|one| one.id == *item))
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
/// alone may answer it from then on, and whoever was next still is: one that could itself have been
/// asked, as nothing else keeps the asker from its own yes. Answers the events recorded.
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
        turn_to_the_human(tx, id, &asked.agent, task, &asked.text)?;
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
    let time = Time {
        left: asked.left,
        others: !turns_left(tx, id)?.is_empty(),
    };
    let mail = mail_asking(tx, &asked.asking(), &known, Some(by), time)?;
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

/// Asks whoever is next each question waiting for the agent `agent`, now closed, and ends each it
/// was waiting on itself.
///
/// # Errors
///
/// [`AppendError`]; the core undoes what the hook wrote, logs it, and the close goes ahead.
pub(crate) fn on_close(tx: &LayerTx<'_>, agent: &AgentId) -> Result<(), HookError> {
    let due: Vec<String> = tx.query_map(
        "SELECT id FROM questions
         WHERE attention_id IS NULL AND ended_at IS NULL AND (lead_id = ?1 OR agent_id = ?1)
         ORDER BY id",
        [agent.as_str()],
        |row| row.get(0),
    )?;
    for id in due {
        ask_the_next(tx, &id)?;
    }
    Ok(())
}

/// Asks the waiting question `id` of whoever is next after the agent that has it, and ends it where
/// its asker is gone.
fn ask_the_next(tx: &LayerTx<'_>, id: &str) -> Result<(), HookError> {
    let read = asked(tx, id)?.zip(AttentionId::parse(id));
    let read = match read {
        Some((asked, known)) if reachable(tx, &asked.agent)? => Some((asked, known)),
        _ => None,
    };
    let Some((asked, known)) = read else {
        tx.execute(
            "UPDATE questions SET ended_at = ? WHERE id = ?",
            (now(), id),
        )?;
        return Ok(());
    };
    let asking = asked.asking();
    let mut turns = turns_left(tx, id)?;
    while let Some(next) = next_of(tx, asking.agent, asking.task, asked.lead.as_ref(), &turns)? {
        let behind = i64::try_from(next.rest.len())?;
        let mail = mail_asking(tx, &asking, &known, None, next.has())?;
        // An agent asked again, as the human chose, gets mail again.
        let key = format!("question:{id}:{behind}:{}", tx.reads().latest_event_id()?);
        match tx.deliver(&next.agent, &key, &mail) {
            Ok(_) => {
                tx.execute(
                    "UPDATE questions SET lead_id = ?, left_ms = ? WHERE id = ?",
                    (next.agent.as_str(), next.time.map(millis), id),
                )?;
                tx.execute(
                    "DELETE FROM question_turns WHERE question_id = ? AND behind >= ?",
                    (id, behind),
                )?;
                return Ok(());
            }
            // Whatever the reason, a question that waited for it would wait for nobody.
            Err(err) => tracing::warn!("bazhen: {id} wasn't asked of {}: {err}", next.agent),
        }
        turns = next.rest;
    }
    let task = asking.task.map(TaskId::as_str);
    Ok(turn_to_the_human(tx, id, asking.agent, task, asking.text)?)
}

/// Asks the human the question `id` that `agent` asked an agent first.
fn turn_to_the_human(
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
    tx.execute("DELETE FROM question_turns WHERE question_id = ?", [id])?;
    Ok(())
}

/// Moves each open question agents in `project` asked under `name` to whoever is asked `first` now:
/// from the agent that has it to the human, or from the human to the first agent of the list that
/// holds now. Where no agent can be asked, the human keeps it.
///
/// # Errors
///
/// `SQLite`'s, or a card that can't be raised or withdrawn.
pub(crate) fn move_open(
    tx: &LayerTx<'_>,
    project: &str,
    name: &str,
    first: AskedFirst,
) -> Result<(), HookError> {
    let open: Vec<(String, String)> = tx.query_map(
        "SELECT id, agent_id FROM questions
         WHERE name = ? AND (attention_id IS NULL) = ? AND ended_at IS NULL ORDER BY id",
        (name, first == AskedFirst::Human),
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    for (id, agent) in open {
        if tx.reads().agent_project(&agent)?.as_deref() != Some(project) {
            continue;
        }
        match first {
            AskedFirst::Human => {
                tx.execute("DELETE FROM question_turns WHERE question_id = ?", [&id])?;
                ask_the_next(tx, &id)?;
            }
            AskedFirst::Agent => take_back(tx, &id)?,
        }
    }
    Ok(())
}

/// Takes the question `id` off the human's inbox and asks it as if it were asked now, where the
/// human hasn't seen to it and an agent can be asked.
fn take_back(tx: &LayerTx<'_>, id: &str) -> Result<(), HookError> {
    let read = asked(tx, id)?.and_then(|asked| Some((asked.item.clone()?, asked)));
    let Some((item, asked)) = read else {
        return Ok(());
    };
    // Most cards were seen to long ago, so what costs least is read first.
    if !is_open(tx, &asked.agent, &item)? || !reachable(tx, &asked.agent)? {
        return Ok(());
    }
    let turns = turns_for(tx, &asked.agent, asked.name.as_deref())?;
    let First::Agent(_, task) = first(tx, &asked.agent, asked.task.as_ref(), &turns)? else {
        return Ok(());
    };
    tx.withdraw(&item)?;
    tx.execute(
        "UPDATE questions SET attention_id = NULL, lead_id = NULL, left_ms = NULL, task_id = ?
         WHERE id = ?",
        (task.as_ref().map(TaskId::as_str), id),
    )?;
    keep_turns(tx, id, &turns)?;
    ask_the_next(tx, id)
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

fn time_of(millis: i64) -> Duration {
    Duration::from_millis(u64::try_from(millis).unwrap_or(0))
}

/// Takes `spent` off the time of every agent asked that has a limit, then sees to each question
/// still waiting for one. Each has a transaction of its own, so one that fails holds up no other,
/// and is tried again the next time.
///
/// # Errors
///
/// `SQLite`'s, or a store that is closed: no time was taken off then.
pub(crate) async fn pass_time(core: &WorkCore, spent: Duration) -> Result<(), HookError> {
    for id in core.write(move |tx| spend(tx, spent)).await?? {
        let one = id.clone();
        let seen_to = core.write(move |tx| move_on(tx, &one)).await;
        if let Err(err) = seen_to.map_err(HookError::from).flatten() {
            tracing::warn!("bazhen: {id} wasn't passed on: {err}");
        }
    }
    Ok(())
}

/// Takes `spent` off the time of every agent asked; the questions that wait for one.
fn spend(tx: &LayerTx<'_>, spent: Duration) -> rusqlite::Result<Vec<String>> {
    tx.execute(
        "UPDATE questions SET left_ms = left_ms - ?
         WHERE attention_id IS NULL AND ended_at IS NULL",
        [millis(spent)],
    )?;
    tx.query_map(
        "SELECT id FROM questions WHERE attention_id IS NULL AND ended_at IS NULL ORDER BY id",
        (),
        |row| row.get(0),
    )
}

/// Asks whoever is next the question `id`, if it still waits for an agent that has no time left or
/// can't answer any more: it failed, or the asker gave it work since; or, with no limit, it stopped.
fn move_on(tx: &LayerTx<'_>, id: &str) -> Result<(), HookError> {
    let waiting: Vec<(String, String, Option<i64>)> = tx.query_map(
        "SELECT agent_id, lead_id, left_ms FROM questions
         WHERE id = ? AND attention_id IS NULL AND ended_at IS NULL",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    for (asker, lead, left) in waiting {
        let able = match (AgentId::parse(&lead), AgentId::parse(&asker)) {
            (Some(lead), Some(asker)) => may_have(tx, &lead, &asker, left.is_some())?,
            _ => false,
        };
        if !able || left.is_some_and(|left| left <= 0) {
            ask_the_next(tx, id)?;
        }
    }
    Ok(())
}

/// Counts down the time of the agents asked, beside the daemon.
pub(crate) fn start(core: WorkCore, stop: CancellationToken, tracker: &TaskTracker) {
    tracker.spawn(count_down(core, stop));
}

/// Runs [`pass_time`] every [`TICK`], the first at once. It counts on tokio's clock, which stops while
/// the machine sleeps, as the agent asked does. One that fails is made up for by the next.
async fn count_down(core: WorkCore, stop: CancellationToken) {
    let mut last = Instant::now();
    loop {
        let at = Instant::now();
        let spent = at.duration_since(last);
        match pass_time(&core, spent).await {
            Ok(()) => last = at,
            Err(err) => tracing::warn!("bazhen: questions weren't passed on: {err}"),
        }
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = tokio::time::sleep(TICK) => {}
        }
    }
}
