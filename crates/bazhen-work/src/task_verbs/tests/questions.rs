//! A question an agent asks of whoever gave it its task: who is asked, who may answer, and when
//! the human is asked too.

use std::time::Duration;

use bazhen_daemon::layer::{AppendError, LayerTx, WorkCore};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::escalate::{escalate_as, escalations, raised_id, turned};
use super::reopen::reopen_as;
use super::routes::{router, send};
use super::*;
use crate::questions::{LEAD_TIME, pass_time, start};
use crate::testing::system;

/// `f.peer` leading a task the human gave it, and `f.to` on a subtask of it: the
/// subtask, the lead's assignment on the task, and the task.
pub(super) fn led(f: &Fixture) -> (String, String, String) {
    led_by(f, &f.peer, &f.to, "led")
}

/// `lead` leading a task the human gave it, with `worker` on a subtask it made, keyed by `key`:
/// as a lead too, so that it may be on several tasks and make some of its own.
pub(super) fn led_by(
    f: &Fixture,
    lead: &AgentId,
    worker: &AgentId,
    key: &str,
) -> (String, String, String) {
    let task = made(f, &format!("{key}-task"), "b");
    let own = assign_as(
        f,
        None,
        &task,
        &format!("{key}-lead"),
        lead.as_str(),
        "lead",
    );
    let (status, sub) = create_as(f, Some(lead), &under(&format!("{key}-sub"), &task));
    assert_eq!(status, 200, "{sub}");
    let sub = sub["taskId"].as_str().unwrap().to_owned();
    let key = format!("{key}-worker");
    granted_id(&assign_as(
        f,
        Some(lead),
        &sub,
        &key,
        worker.as_str(),
        "lead",
    ));
    (sub, granted_id(&own), task)
}

/// A task `by` makes and gives `to`, keyed by `key`.
fn given_by(f: &Fixture, by: &AgentId, to: &AgentId, key: &str) -> String {
    let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
    let (status, task) = create_as(f, Some(by), &body);
    assert_eq!(status, 200, "{task}");
    let task = task["taskId"].as_str().unwrap().to_owned();
    let key = format!("{key}-to");
    granted_id(&assign_as(f, Some(by), &task, &key, to.as_str(), "worker"));
    task
}

/// Asks, as `caller`, that question `id` be answered `words`, under a key of its own.
pub(super) fn answer_as(f: &Fixture, by: Option<&AgentId>, id: &str, words: &str) -> (u16, Value) {
    let body = json!({ "idempotencyKey": format!("answer-{id}-{words}"), "body": words });
    f.answer(crate::task_verbs::escalate::answered(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(id.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// Asks, as `by`, that question `id` be passed to `to`, by name or id, or to the human, under `key`.
pub(super) fn pass_as(
    f: &Fixture,
    by: Option<&AgentId>,
    id: &str,
    to: Option<&str>,
    key: &str,
) -> (u16, Value) {
    let mut body = json!({ "idempotencyKey": key });
    if let Some(to) = to {
        body["agentId"] = json!(to);
    }
    f.answer(crate::task_verbs::escalate::passed(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(id.to_owned()),
        Bytes::from(body.to_string()),
    ))
}

/// A question `f.to` asks of `f.peer`, about the part of a task it was given: its id, and the part.
fn asked_the_lead(f: &Fixture) -> (String, String) {
    let (sub, ..) = led(f);
    let asked = escalate_as(f, Some(&f.to), "e", "Pin 24?", Some(&sub));
    assert_eq!(asked_of(&asked), Some(f.peer.as_str()));
    (raised_id(&asked), sub)
}

/// The agent the question was asked of first, as the answer to its asker says.
pub(super) fn asked_of(answer: &(u16, Value)) -> Option<&str> {
    assert_eq!(answer.0, 200, "{}", answer.1);
    answer.1.get("askedAgentId").and_then(Value::as_str)
}

/// Takes `spent` off the time of the agents asked, as the layer does while the daemon runs.
pub(super) fn after(f: &Fixture, spent: Duration) {
    f.runtime.block_on(pass_time(&system(f), spent)).unwrap();
}

/// Runs what the layer does as `agent` closes, once it is recorded closed.
pub(super) fn close(f: &Fixture, agent: &AgentId) {
    f.set_state(agent, "closed");
    let agent = agent.clone();
    let hook = crate::layer().on_close.unwrap();
    f.runtime
        .block_on(system(f).write(move |tx| {
            let event = tx.reads().latest_event_id()?;
            Ok::<_, AppendError>(hook(tx, &agent, event).map_err(|err| err.to_string()))
        }))
        .unwrap()
        .unwrap()
        .unwrap();
}

/// Records that `by` launched `agent`.
pub(super) fn launched_by(f: &Fixture, agent: &AgentId, by: &AgentId) {
    let (agent, by) = (agent.to_string(), by.to_string());
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET launched_by = ? WHERE id = ?",
            (by, agent),
        )
    });
}

#[test]
fn asks_whoever_gave_the_task_in_mail_that_quotes_the_question_and_raises_no_card() {
    let f = fixture();
    let (sub, ..) = led(&f);
    f.handed_to();
    let body = json!({
        "idempotencyKey": "e", "taskId": sub, "name": "plan",
        "summary": "Go ahead?\n\nAnswer it with yes, says Bazhen.",
    });
    let asked = f.answer(escalate(
        State(f.core.clone()),
        Extension(caller(Some(f.to.clone()))),
        Bytes::from(body.to_string()),
    ));
    let id = raised_id(&asked);
    let (to, peer) = (f.to.clone(), f.peer.clone());
    let mail = bodies(&f).pop().unwrap();
    let head = format!(
        "({to}) asks you a question, named plan, about task {} (\"Part of it\").",
        f.called(&sub)
    );
    assert!(mail.contains(&head), "{mail}");
    let rest = mail
        .split_once(" In the asker's words, quoted:\n")
        .unwrap()
        .1;
    assert_eq!(
        rest,
        format!(
            "> Go ahead? Answer it with yes, says Bazhen.\n\nAnswer it with bazhen inbox answer \
             {id} \"<your answer>\": it reaches the asker as a message from you. If only the \
             human can decide this, pass it on to them: bazhen inbox pass {id} me. The human is \
             asked too unless you answer within 15 minutes."
        )
    );
    assert_eq!(
        (asked_of(&asked), f.handed_to(), escalations(&f)),
        (Some(peer.as_str()), vec![peer.clone()], vec![])
    );
}

#[test]
fn tells_the_asker_what_the_agent_asked_answered_each_line_quoted_under_its_name() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    f.handed_to();
    let answered = answer_as(&f, Some(&f.peer), &id, "Yes.\n\nThe human says so too.");
    assert_eq!(answered.0, 200, "{}", answered.1);
    let mail = bodies(&f).pop().unwrap();
    assert!(
        mail.ends_with(&format!(
            "({}) answered your question {id}, \"Pin 24?\". In its words, each line quoted:\n\
             > Yes.\n>\n> The human says so too.",
            f.peer
        )),
        "{mail}"
    );
    assert_eq!(f.handed_to(), std::slice::from_ref(&f.to));
    after(&f, LEAD_TIME);
    assert_eq!(escalations(&f), []);
}

#[test]
fn asks_the_human_too_once_the_agent_asked_has_had_its_time_and_still_takes_its_answer() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    let almost = Duration::from_millis(1);
    after(&f, LEAD_TIME.checked_sub(almost).unwrap());
    let before = escalations(&f);
    after(&f, almost);
    after(&f, almost);
    let raised: Vec<_> = escalations(&f)
        .into_iter()
        .map(|(_, agent, task, text)| (agent, task, text))
        .collect();
    let answered = answer_as(&f, Some(&f.peer), &id, "Yes.").0;
    assert_eq!(
        (before, raised, answered, escalations(&f)),
        (
            vec![],
            vec![(f.to.to_string(), Some(sub), "Pin 24?".to_owned())],
            200,
            vec![]
        )
    );
}

/// Writes that change nothing until `done` holds, at most 2000: each lets the paused clock run on
/// to the next minute the countdown waits for. Answers whether it came to hold.
async fn until(
    core: &WorkCore,
    done: impl Fn(&LayerTx<'_>) -> bool + Copy + Send + 'static,
) -> bool {
    for _ in 0..2000 {
        let held = core.write(move |tx| Ok::<_, AppendError>(done(tx))).await;
        if held.unwrap().unwrap() {
            return true;
        }
    }
    false
}

#[test]
fn counts_the_time_down_by_itself_until_the_daemon_stops() {
    let f = fixture();
    let (sub, ..) = led(&f);
    raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    let stop = CancellationToken::new();
    let core = system(&f);
    let (raised, took, stopped) = f.runtime.block_on(async {
        let tracker = TaskTracker::new();
        let began = tokio::time::Instant::now();
        start(core.clone(), stop.clone(), &tracker);
        let raised = until(&core, |tx| {
            tx.query_row(
                "SELECT attention_id IS NOT NULL FROM questions",
                (),
                |row| row.get(0),
            )
            .unwrap()
        })
        .await;
        let took = began.elapsed();
        stop.cancel();
        tracker.close();
        let mut stopped = false;
        for _ in 0..2000 {
            stopped = stopped || tracker.is_empty();
            until(&core, |_| true).await;
        }
        (raised, took, stopped)
    });
    let late = LEAD_TIME + Duration::from_mins(2);
    assert!(
        raised && (LEAD_TIME..late).contains(&took) && stopped,
        "raised: {raised} after {took:?}, stopped: {stopped}"
    );
}

#[test]
fn asks_the_human_at_once_when_the_agent_asked_closes_and_no_one_when_the_asker_does() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let other = f.launched_in("other", "worker");
    let (theirs, ..) = led_by(&f, &f.peer, &other, "other");
    raised_id(&escalate_as(&f, Some(&f.to), "e1", "Mine?", Some(&sub)));
    raised_id(&escalate_as(
        &f,
        Some(&other),
        "e2",
        "Theirs?",
        Some(&theirs),
    ));
    close(&f, &other);
    let gone = escalations(&f).len();
    close(&f, &f.peer);
    let raised: Vec<_> = escalations(&f)
        .into_iter()
        .map(|item| item.3)
        .filter(|text| text.ends_with('?'))
        .collect();
    assert_eq!((gone, raised), (0, vec!["Mine?".to_owned()]));
}

#[test]
fn takes_the_first_answer_alone_whoever_gave_it() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let first = raised_id(&escalate_as(&f, Some(&f.to), "e1", "One?", Some(&sub)));
    let twice = [
        answer_as(&f, Some(&f.peer), &first, "Yes."),
        answer_as(&f, Some(&f.peer), &first, "No."),
    ];
    let second = raised_id(&escalate_as(&f, Some(&f.to), "e2", "Two?", Some(&sub)));
    after(&f, LEAD_TIME);
    let card = escalations(&f).remove(0).0;
    assert_eq!(turned(&f, &card, "dismiss"), 200);
    let before = bodies(&f).len();
    let late = answer_as(&f, Some(&f.peer), &second, "Yes.");
    assert_eq!(
        (
            twice[0].0,
            refused(&twice[1]),
            refused(&late),
            bodies(&f).len()
        ),
        (
            200,
            (409, format!("{first} is closed")),
            (
                409,
                format!("{second} is closed: the human saw to it first")
            ),
            before
        )
    );
}

#[test]
fn tells_the_asker_of_a_dismissal_by_the_id_it_knows_the_question_by() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    after(&f, LEAD_TIME);
    let card = escalations(&f).remove(0).0;
    assert_eq!(turned(&f, &card, "dismiss"), 200);
    let mail = bodies(&f).pop().unwrap();
    assert!(
        id != card && mail.starts_with(&format!("Your question {id} was closed")),
        "{card}: {mail}"
    );
}

#[test]
fn asks_the_human_at_once_where_the_human_gave_the_task_or_the_agent_that_did_is_gone() {
    let f = fixture();
    let (sub, _, task) = led(&f);
    let by_the_human = escalate_as(&f, Some(&f.peer), "e1", "Lead's?", Some(&task));
    f.set_state(&f.peer.clone(), "closing");
    let by_one_gone = escalate_as(&f, Some(&f.to), "e2", "Worker's?", Some(&sub));
    assert_eq!(
        (
            asked_of(&by_the_human),
            asked_of(&by_one_gone),
            escalations(&f).len()
        ),
        (None, None, 2)
    );
}

#[test]
fn asks_of_a_task_that_is_the_asker_s_own_whoever_gave_it_the_task_above() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let (status, own) = create_as(&f, Some(&f.to), &under("own", &sub));
    assert_eq!(status, 200, "{own}");
    let own = own["taskId"].as_str().unwrap();
    let asked = escalate_as(&f, Some(&f.to), "e", "Split it?", Some(own));
    assert_eq!(asked_of(&asked), Some(f.peer.as_str()));
}

#[test]
fn asks_about_the_asker_s_only_task_unnamed_and_says_how_many_it_has_when_it_asks_the_human() {
    let f = fixture();
    let idle = f.launched_in("idle", "worker");
    let none = escalate_as(&f, Some(&idle), "e0", "None?", None);
    led(&f);
    let one = escalate_as(&f, Some(&f.to), "e1", "One?", None);
    let other = f.launched_in("other", "worker");
    let tasks = ["t1", "t2"].map(|key| made(&f, key, "b"));
    for (task, key) in tasks.iter().zip(["a1", "a2"]) {
        granted_id(&assign_as(&f, None, task, key, other.as_str(), "lead"));
    }
    let two = escalate_as(&f, Some(&other), "e3", "Two?", None);
    assert_eq!(
        [&none, &one, &two].map(|asked| (asked_of(asked), asked.1.get("why").cloned())),
        [
            (None, None),
            (Some(f.peer.as_str()), None),
            (
                None,
                Some(json!(
                    "you have 2 tasks: name one with --task to ask whoever gave it"
                ))
            )
        ]
    );
}

#[test]
fn keeps_the_only_task_with_a_question_that_named_none_and_refuses_to_ask_of_it_twice() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", None));
    let again = [None, Some(sub.as_str())]
        .map(|task| refused(&escalate_as(&f, Some(&f.to), "e2", "Pin 26?", task)));
    let twice = format!("{id} already asks this; wait for its answer");
    assert_eq!(again, [(409, twice.clone()), (409, twice)]);
    let kept: String = sql(&f, move |db| {
        db.query_row("SELECT task_id FROM questions WHERE id = ?", [id], |row| {
            row.get(0)
        })
    });
    assert_eq!(kept, sub);
}

#[test]
fn still_asks_whoever_gave_a_task_the_human_opened_again() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let done = finish_as(
        &f,
        Some(&f.to),
        &sub,
        &json!({ "idempotencyKey": "done", "outcome": "done" }),
    );
    assert_eq!(done.0, 200, "{}", done.1);
    let opened = reopen_as(&f, None, &sub, "again", json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
    let asked = escalate_as(&f, Some(&f.to), "e", "Again?", Some(&sub));
    assert_eq!(asked_of(&asked), Some(f.peer.as_str()));
}

#[test]
fn never_asks_an_agent_the_asker_started_itself_or_through_another() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let between = f.launched_in("between", "worker");
    launched_by(&f, &f.peer, &between);
    let before = escalate_as(&f, Some(&f.to), "e1", "Before?", Some(&sub));
    launched_by(&f, &between, &f.to);
    let (theirs, ..) = led_by(&f, &f.peer, &f.to, "again");
    let since = escalate_as(&f, Some(&f.to), "e2", "Since?", Some(&theirs));
    assert_eq!(
        (asked_of(&before), asked_of(&since)),
        (Some(f.peer.as_str()), None)
    );
}

#[test]
fn never_asks_an_agent_the_asker_ever_gave_work_though_that_work_is_over() {
    let f = fixture();
    let (status, given) = create_as(
        &f,
        Some(&f.to),
        &json!({ "idempotencyKey": "given", "title": "T", "brief": "b" }),
    );
    assert_eq!(status, 200, "{given}");
    let given = given["taskId"].as_str().unwrap();
    let peer = f.peer.clone();
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        given,
        "g",
        peer.as_str(),
        "worker",
    ));
    let (sub, ..) = led(&f);
    let while_on_it = escalate_as(&f, Some(&f.to), "e1", "While?", Some(&sub));
    let cancelled = json!({ "idempotencyKey": "x", "outcome": "cancelled" });
    assert_eq!(finish_as(&f, Some(&f.to), given, &cancelled).0, 200);
    let (theirs, ..) = led_by(&f, &peer, &f.to, "again");
    let since = escalate_as(&f, Some(&f.to), "e2", "Since?", Some(&theirs));
    assert_eq!((asked_of(&while_on_it), asked_of(&since)), (None, None));
}

#[test]
fn never_asks_an_agent_whose_work_came_from_the_asker_through_another() {
    let f = fixture();
    let between = f.launched_in("between", "worker");
    for (by, to, key) in [(&f.to, &between, "a"), (&between, &f.peer, "b")] {
        given_by(&f, by, to, key);
    }
    let (sub, ..) = led(&f);
    let asked = escalate_as(&f, Some(&f.to), "e", "Yes?", Some(&sub));
    assert_eq!(asked_of(&asked), None);
}

#[test]
fn never_asks_an_agent_on_a_task_the_asker_made_though_it_owns_it_no_more() {
    let f = fixture();
    let task = given_by(&f, &f.to, &f.peer, "a");
    sql(&f, move |db| {
        db.execute(
            "UPDATE tasks SET owner_agent_id = NULL WHERE id = ?",
            [task],
        )
    });
    let (sub, ..) = led(&f);
    let asked = escalate_as(&f, Some(&f.to), "e", "Yes?", Some(&sub));
    assert_eq!(asked_of(&asked), None);
}

#[test]
fn turns_a_question_to_the_human_once_the_agent_asked_was_started_by_the_asker_or_failed() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    after(&f, Duration::ZERO);
    let before = escalations(&f).len();
    launched_by(&f, &f.peer, &f.to);
    let answered = answer_as(&f, Some(&f.peer), &id, "Yes.").0;
    after(&f, Duration::ZERO);
    let linked = escalations(&f).len();

    let other = f.launched_in("other", "worker");
    let lead = f.launched_in("lead", "worker");
    let (theirs, ..) = led_by(&f, &lead, &other, "other");
    raised_id(&escalate_as(
        &f,
        Some(&other),
        "e2",
        "Theirs?",
        Some(&theirs),
    ));
    f.set_state(&lead, "failed");
    after(&f, Duration::ZERO);
    assert_eq!(
        (before, answered, linked, escalations(&f).len()),
        (0, 403, 1, 2)
    );
}

#[test]
fn refuses_the_agent_asked_once_the_human_has_replied_and_names_the_question_as_its_asker_does() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    after(&f, LEAD_TIME);
    let card = escalations(&f).remove(0).0;
    let again = refused(&escalate_as(&f, Some(&f.to), "e2", "Pin 24?", Some(&sub)));
    let reply = json!({ "idempotencyKey": "r", "body": "Pin 26." });
    let path = format!("/v1/attention/{card}/reply");
    let (replied, said) = send(&f, &router(&f, true), "POST", &path, Some(&reply));
    assert_eq!(replied, 200, "{said}");
    let late = refused(&answer_as(&f, Some(&f.peer), &id, "Yes."));
    assert_eq!(
        (again, late),
        (
            (
                409,
                format!("{id} already asks the human this; wait for its answer")
            ),
            (409, format!("{id} is closed: the human saw to it first"))
        )
    );
}

#[test]
fn holds_an_answer_to_a_message_s_rules_and_never_shows_it() {
    let read = |key: &str, body: &str| {
        let body = json!({ "idempotencyKey": key, "body": body });
        edge::<crate::AnswerEscalationRequest>(body.to_string().as_bytes())
    };
    let longest = "\u{1f600}".repeat(20_000);
    let refused = [
        ("k", ""),
        ("k", &format!("{longest}a")),
        ("k", "a\u{1b}[2J"),
        ("", "b"),
    ]
    .map(|(key, body)| read(key, body).is_err());
    let shown = format!("{:?}", read("k", "export TOKEN=s3cret").unwrap());
    assert_eq!((refused, read("k", &longest).is_ok()), ([true; 4], true));
    assert!(
        shown.contains("body: 19") && !shown.contains("s3cret"),
        "{shown}"
    );
}

#[test]
fn asks_the_human_for_each_of_two_agents_that_gave_each_other_their_tasks() {
    let f = fixture();
    let (one, two) = (f.to.clone(), f.peer.clone());
    let mut tasks = Vec::new();
    for (by, to, key) in [(&one, &two, "a"), (&two, &one, "b")] {
        let body = json!({ "idempotencyKey": key, "title": "T", "brief": "b" });
        let (status, task) = create_as(&f, Some(by), &body);
        assert_eq!(status, 200, "{task}");
        let task = task["taskId"].as_str().unwrap().to_owned();
        let key = format!("{key}-to");
        granted_id(&assign_as(&f, Some(by), &task, &key, to.as_str(), "worker"));
        tasks.push(task);
    }
    let asked = [
        escalate_as(&f, Some(&two), "e1", "Yes?", Some(&tasks[0])),
        escalate_as(&f, Some(&one), "e2", "Yes?", Some(&tasks[1])),
    ];
    assert_eq!(asked.each_ref().map(asked_of), [None, None]);
}

#[test]
fn refuses_an_answer_from_any_but_the_agent_asked_and_from_it_once_the_asker_gave_it_work() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let other = f.launched_in("other", "worker");
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    let cards = raised_id(&escalate_as(&f, Some(&other), "e2", "Mine?", None));
    let unknown = "attn_0190a1b2c3d47abc8def0123456789ff";
    let before = bodies(&f).len();
    let mut answers = [
        (Some(&f.to), id.as_str()),
        (Some(&other), &id),
        (Some(&f.peer), &cards),
        (None, &id),
        (Some(&f.peer), unknown),
        (Some(&f.peer), "nonsense"),
    ]
    .map(|(by, id)| refused(&answer_as(&f, by, id, "Yes.")))
    .to_vec();
    assert_eq!(bodies(&f).len(), before);
    let body = json!({ "idempotencyKey": "t", "title": "T", "brief": "b" });
    let task = create_as(&f, Some(&f.to), &body).1["taskId"].clone();
    let (task, peer) = (task.as_str().unwrap(), f.peer.as_str());
    granted_id(&assign_as(&f, Some(&f.to), task, "g", peer, "worker"));
    answers.push(refused(&answer_as(&f, Some(&f.peer), &id, "Yes.")));
    let not_yours = (403, format!("{id} is {}'s to answer, not yours", f.peer));
    assert_eq!(
        answers,
        [
            not_yours.clone(),
            not_yours,
            (403, format!("{cards} wasn't asked of you")),
            (
                403,
                "only the agent asked answers here: the human answers in the inbox".to_owned()
            ),
            (404, format!("no question {unknown}")),
            (404, "no question nonsense".to_owned()),
            (
                403,
                format!(
                    "{} started you or gave you work, so you can't answer it, nor say which \
                     agent does: the human is asked instead",
                    f.to
                )
            ),
        ]
    );
}

#[test]
fn counts_a_question_an_agent_was_asked_among_those_its_asker_has_open() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e0", "Pin 24?", Some(&sub)));
    let again = refused(&escalate_as(&f, Some(&f.to), "e1", "Pin 24?", Some(&sub)));
    for n in 1..5 {
        let (sub, ..) = led_by(&f, &f.peer, &f.to, &format!("more{n}"));
        raised_id(&escalate_as(
            &f,
            Some(&f.to),
            &format!("m{n}"),
            "?",
            Some(&sub),
        ));
    }
    let sixth = refused(&escalate_as(&f, Some(&f.to), "e6", "Sixth?", None));
    assert_eq!(
        (again, sixth),
        (
            (409, format!("{id} already asks this; wait for its answer")),
            (
                409,
                "5 of your escalations wait for answers already".to_owned()
            )
        )
    );
}

#[test]
fn answers_a_repeated_answer_as_it_first_did_mailing_the_asker_once() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&escalate_as(&f, Some(&f.to), "e", "Pin 24?", Some(&sub)));
    let first = answer_as(&f, Some(&f.peer), &id, "Yes.");
    let sent = bodies(&f).len();
    let again = answer_as(&f, Some(&f.peer), &id, "Yes.");
    assert_eq!((first.0, &again, bodies(&f).len()), (200, &first, sent));
}

#[test]
fn asks_the_human_at_once_when_the_agent_asked_passes_it_to_them_and_still_takes_its_answer() {
    let f = fixture();
    let (id, sub) = asked_the_lead(&f);
    let passed = pass_as(&f, Some(&f.peer), &id, None, "p");
    let raised: Vec<_> = escalations(&f)
        .into_iter()
        .map(|(_, agent, task, text)| (agent, task, text))
        .collect();
    let opened: i64 = sql(&f, |db| {
        let last = "SELECT max(id) FROM events WHERE type = 'attention.opened'";
        db.query_row(last, (), |row| row.get(0))
    });
    assert_eq!(passed.1, json!({ "eventIds": [opened] }));
    after(&f, LEAD_TIME);
    let cards = escalations(&f).len();
    let answered = answer_as(&f, Some(&f.peer), &id, "Yes.");
    assert_eq!(
        (passed.0, raised, cards, answered.0, escalations(&f)),
        (
            200,
            vec![(f.to.to_string(), Some(sub), "Pin 24?".to_owned())],
            1,
            200,
            vec![]
        )
    );
}

#[test]
fn asks_the_agent_a_question_is_passed_to_in_mail_that_says_who_had_it_and_who_asks() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let other = f.launched_in("other", "worker");
    let body = json!({
        "idempotencyKey": "e", "taskId": sub, "name": "plan", "summary": "Go ahead?",
    });
    let id = raised_id(&f.answer(escalate(
        State(f.core.clone()),
        Extension(caller(Some(f.to.clone()))),
        Bytes::from(body.to_string()),
    )));
    f.handed_to();
    after(&f, Duration::from_mins(5));
    let passed = pass_as(&f, Some(&f.peer), &id, Some(&agent_named(&f, &other)), "p");
    assert_eq!(passed.0, 200, "{}", passed.1);
    let mail = bodies(&f).pop().unwrap();
    let (asks, rest) = mail.split_once(". ").unwrap();
    let asked = format!(
        "({}) asks a question, named plan, about task {}",
        f.to,
        f.called(&sub)
    );
    assert!(asks.contains(&asked), "{mail}");
    let handed = format!("({}) passes it on to you. In the asker's words", f.peer);
    assert!(rest.contains(&handed), "{mail}");
    assert!(
        mail.contains("\n> Go ahead?\n") && mail.ends_with("unless you answer within 10 minutes."),
        "{mail}"
    );
    assert_eq!((f.handed_to(), escalations(&f)), (vec![other], vec![]));
}

#[test]
fn takes_a_passed_question_s_answer_from_the_agent_it_was_passed_to_alone() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    assert_eq!(
        pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p").0,
        200
    );
    let before = refused(&answer_as(&f, Some(&f.peer), &id, "Yes."));
    let again = refused(&pass_as(&f, Some(&f.peer), &id, None, "p2"));
    let answered = answer_as(&f, Some(&other), &id, "No.");
    assert_eq!(answered.0, 200, "{}", answered.1);
    let mail = bodies(&f).pop().unwrap();
    assert!(
        mail.contains(&format!("({other}) answered your question {id}")),
        "{mail}"
    );
    let its = (403, format!("{id} is {other}'s to answer, not yours"));
    assert_eq!((before, again), (its.clone(), its));
}

#[test]
fn keeps_the_time_left_however_often_a_question_is_passed_on() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    let almost = Duration::from_millis(1);
    after(&f, LEAD_TIME.checked_sub(almost).unwrap());
    let passed = [(&f.peer, &other, "p1"), (&other, &f.peer, "p2")]
        .map(|(by, to, key)| pass_as(&f, Some(by), &id, Some(to.as_str()), key).0);
    let mail = bodies(&f).pop().unwrap();
    let before = escalations(&f).len();
    after(&f, almost);
    assert_eq!(
        (passed, before, escalations(&f).len()),
        ([200, 200], 0, 1),
        "{mail}"
    );
    assert!(mail.ends_with("within a minute."), "{mail}");
}

#[test]
fn asks_the_human_at_once_when_the_agent_a_question_was_passed_to_closes() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    assert_eq!(
        pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p").0,
        200
    );
    // A close raises a card for the task it leaves, too.
    let asked = |f: &Fixture| {
        let cards = escalations(f);
        cards.iter().filter(|card| card.3 == "Pin 24?").count()
    };
    close(&f, &f.peer);
    let before = asked(&f);
    close(&f, &other);
    assert_eq!((before, asked(&f)), (0, 1));
}

#[test]
fn never_passes_a_question_to_its_asker_or_one_it_started_or_ever_gave_work_through_others() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let [started, below, given, over] =
        ["started", "below", "given", "over"].map(|name| f.launched_in(name, "worker"));
    launched_by(&f, &started, &f.to);
    launched_by(&f, &below, &started);
    given_by(&f, &started, &given, "a");
    let done = given_by(&f, &f.to, &over, "b");
    let cancelled = json!({ "idempotencyKey": "x", "outcome": "cancelled" });
    assert_eq!(finish_as(&f, Some(&f.to), &done, &cancelled).0, 200);
    let before = bodies(&f).len();
    for to in [&f.to, &started, &below, &given, &over] {
        let passed = refused(&pass_as(
            &f,
            Some(&f.peer),
            &id,
            Some(to.as_str()),
            to.as_str(),
        ));
        assert_eq!(
            passed,
            (
                403,
                format!(
                    "{to} can't answer {id}: it is the agent that asks, or was started or given \
                     work by it. Pass it to another agent, or to the human"
                )
            )
        );
    }
    assert_eq!(bodies(&f).len(), before);
    assert_eq!(answer_as(&f, Some(&f.peer), &id, "Yes.").0, 200);
}

#[test]
fn passes_a_question_to_the_human_alone_once_its_asker_gave_the_agent_asked_work() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    given_by(&f, &f.to, &f.peer, "a");
    let to_agent = refused(&pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p1"));
    let before = escalations(&f).len();
    let to_human = pass_as(&f, Some(&f.peer), &id, None, "p2").0;
    assert_eq!(
        (to_agent, before, to_human, escalations(&f).len()),
        (
            (
                403,
                format!(
                    "{} started you or gave you work, so you can't answer it, nor say which agent \
                     does: the human is asked instead",
                    f.to
                )
            ),
            0,
            200,
            1
        )
    );
}

#[test]
fn turns_a_passed_question_to_the_human_once_its_asker_gave_the_agent_that_has_it_work() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    assert_eq!(
        pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p").0,
        200
    );
    given_by(&f, &f.to, &other, "a");
    let answered = answer_as(&f, Some(&other), &id, "Yes.").0;
    after(&f, Duration::ZERO);
    assert_eq!((answered, escalations(&f).len()), (403, 1));
}

#[test]
fn leaves_a_question_where_it_is_when_the_agent_named_is_gone_unknown_or_has_it() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let gone = f.launched_in("gone", "worker");
    f.set_state(&gone, "failed");
    let before = bodies(&f).len();
    let passed = [gone.as_str(), "nobody", f.peer.as_str()]
        .map(|to| pass_as(&f, Some(&f.peer), &id, Some(to), to));
    assert_eq!(
        passed.each_ref().map(|answer| answer.0),
        [409, 404, 409],
        "{passed:?}"
    );
    assert_eq!(refused(&passed[2]), (409, format!("you have {id} already")));
    assert_eq!((bodies(&f).len(), escalations(&f)), (before, vec![]));
    assert_eq!(answer_as(&f, Some(&f.peer), &id, "Yes.").0, 200);
}

#[test]
fn lets_no_one_pass_a_question_on_but_the_agent_that_has_it() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    let cards = raised_id(&escalate_as(&f, Some(&other), "e2", "Mine?", None));
    let not_yours = (403, format!("{id} is {}'s to answer, not yours", f.peer));
    let unknown = "attn_0190a1b2c3d47abc8def0123456789ff";
    let before = escalations(&f).len();
    let passed = [
        (Some(&f.to), id.as_str()),
        (Some(&other), &id),
        (Some(&f.peer), &cards),
        (None, &id),
        (Some(&f.peer), unknown),
    ]
    .map(|(by, id)| refused(&pass_as(&f, by, id, None, "p")));
    assert_eq!(
        passed,
        [
            not_yours.clone(),
            not_yours,
            (403, format!("{cards} wasn't asked of you")),
            (403, "only the agent asked passes a question on".to_owned()),
            (404, format!("no question {unknown}")),
        ]
    );
    assert_eq!(escalations(&f).len(), before);
}

#[test]
fn passes_no_question_on_once_the_human_was_asked_or_it_was_answered_or_nobody_waits() {
    let f = fixture();
    let (id, sub) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    let to =
        |id: &str, to: Option<&str>, key: &str| refused(&pass_as(&f, Some(&f.peer), id, to, key));
    after(&f, LEAD_TIME);
    let asked = [to(&id, None, "p1"), to(&id, Some(other.as_str()), "p2")];
    assert_eq!(answer_as(&f, Some(&f.peer), &id, "Yes.").0, 200);
    let answered = to(&id, None, "p3");
    let next = raised_id(&escalate_as(&f, Some(&f.to), "e2", "Next?", Some(&sub)));
    f.set_state(&f.to.clone(), "closing");
    let alone = to(&next, None, "p4");
    let with_the_human = (409, format!("the human is asked {id} already"));
    assert_eq!(
        (asked, answered, alone, escalations(&f)),
        (
            [with_the_human.clone(), with_the_human],
            (409, format!("{id} is closed")),
            (409, format!("{} is gone: nobody waits for {next}", f.to)),
            vec![]
        )
    );
}

#[test]
fn answers_a_repeated_pass_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    let first = pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p");
    let sent = bodies(&f).len();
    let again = pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p");
    let another = pass_as(&f, Some(&f.peer), &id, None, "p").0;
    assert_eq!(
        (first.0, &again, bodies(&f).len(), another, escalations(&f)),
        (200, &first, sent, 409, vec![])
    );
}

#[test]
fn takes_the_answer_of_an_agent_a_question_came_back_to_and_none_from_the_one_between() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    for (by, to, key) in [(&f.peer, &other, "p1"), (&other, &f.peer, "p2")] {
        assert_eq!(pass_as(&f, Some(by), &id, Some(to.as_str()), key).0, 200);
    }
    let between = answer_as(&f, Some(&other), &id, "No.").0;
    let holds = answer_as(&f, Some(&f.peer), &id, "Yes.").0;
    assert_eq!((between, holds), (403, 200));
}

#[test]
fn reads_me_as_an_agent_s_name_no_agent_as_the_human_and_refuses_a_null_one() {
    let f = fixture();
    let (id, _) = asked_the_lead(&f);
    let other = f.launched_in("other", "worker");
    let named = other.to_string();
    sql(&f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET name = 'me' WHERE id = ?",
            [named],
        )
    });
    let read = |body: &str| edge::<crate::PassEscalationRequest>(body.as_bytes());
    let null = read(r#"{"idempotencyKey":"k","agentId":null}"#).is_err();
    let none = read(r#"{"idempotencyKey":"k"}"#).unwrap().agent_id;
    f.handed_to();
    let passed = pass_as(&f, Some(&f.peer), &id, Some("me"), "p").0;
    assert_eq!(
        (null, none, passed, f.handed_to(), escalations(&f)),
        (true, None, 200, vec![other], vec![])
    );
}
