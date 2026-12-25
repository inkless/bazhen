//! Whom a question is asked of by the lists of `answers.toml` the human confirmed: each agent in
//! its turn, passing over one that can't answer, and the human after them all.

use std::time::Duration;

use bazhen_store::NewDevice;

use super::escalate::{escalate_as, escalations, raised_id};
use super::questions::{after, answer_as, asked_of, close, launched_by, led, led_by, pass_as};
use super::*;
use crate::questions::LEAD_TIME;

const MINUTE: Duration = Duration::from_mins(1);

/// Has the human confirm an `answers.toml` whose questions' list is `ask`, with `more` after it.
pub(super) fn listed(f: &Fixture, ask: &[&str], more: &str) {
    let text = format!("[questions]\nask = {}\n{more}", json!(ask));
    on_store(f, move |store| {
        let phone = store
            .pair_device(&NewDevice {
                name: "Phone".to_owned(),
                token_hash: format!("t{}", text.len()),
                secure: true,
                origin: "https://h".to_owned(),
                address: None,
                forwarded: false,
            })
            .unwrap()
            .device_id;
        let list = bazhen_daemon::testing::answers_toml(&text);
        store.confirm_program(&list, &phone).unwrap();
    });
}

/// The entry of a list that asks `agent` for `time`.
pub(super) fn entry(f: &Fixture, agent: &AgentId, time: &str) -> String {
    format!("{} for {time}", agent_named(f, agent))
}

/// The summaries of the questions in the human's inbox.
pub(super) fn inbox(f: &Fixture) -> Vec<String> {
    let cards = escalations(f).into_iter().map(|card| card.3);
    // A close raises a card for the task it leaves, too.
    cards.filter(|text| text.ends_with('?')).collect()
}

/// `f.to`'s question about the part of a task `f.peer` gave it, first asked of `first`.
fn asked_first(f: &Fixture, sub: &str, first: &AgentId) -> String {
    let asked = escalate_as(f, Some(&f.to), "e", "Pin 24?", Some(sub));
    assert_eq!(asked_of(&asked), Some(first.as_str()));
    raised_id(&asked)
}

#[test]
fn asks_each_agent_listed_in_its_turn_and_the_human_after_them() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead for 5m", &entry(&f, &ann, "1h"), "me"], "");
    let id = asked_first(&f, &sub, &f.peer);
    let first = bodies(&f).pop().unwrap();
    f.handed_to();
    after(&f, 4 * MINUTE);
    let early = f.handed_to();
    after(&f, MINUTE);
    let second = bodies(&f).pop().unwrap();
    let turned = (f.handed_to(), inbox(&f));
    let late = refused(&answer_as(&f, Some(&f.peer), &id, "Yes."));
    after(&f, 59 * MINUTE);
    let before = inbox(&f);
    after(&f, MINUTE);
    let last = inbox(&f);
    let answered = answer_as(&f, Some(&ann), &id, "No.").0;
    assert!(
        first.ends_with(
            "Unless you answer within 5 minutes, whoever the human listed after you is asked \
             instead, or the human."
        ),
        "{first}"
    );
    assert!(
        second.contains(&format!(
            "({}) asks you a question, about task {}",
            f.to,
            f.called(&sub)
        )) && second.contains("\n> Pin 24?\n")
            && second.ends_with("The human is asked too unless you answer within an hour."),
        "{second}"
    );
    assert_eq!((early, turned), (vec![], (vec![ann.clone()], vec![])));
    assert_eq!(late, (403, format!("{id} is {ann}'s to answer, not yours")));
    assert_eq!((before, last), (vec![], vec!["Pin 24?".to_owned()]));
    assert_eq!((answered, inbox(&f)), (200, vec![]));
}

#[test]
fn asks_by_the_list_of_the_question_s_name_before_the_one_for_all() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    let all = entry(&f, &ann, "5m");
    listed(
        &f,
        &[&all, "me"],
        "[questions.plan]\nask = [\"me\"]\n[questions.review]\nask = [\"lead\"]\n",
    );
    // An agent's answer closes each before the next is asked; the human's stays open.
    let asked = ["review", "merge", "plan"].map(|name| {
        let body = json!({
            "idempotencyKey": name, "taskId": sub, "name": name, "summary": "Go?",
        });
        let asked = f.answer(escalate(
            State(f.core.clone()),
            Extension(caller(Some(f.to.clone()))),
            Bytes::from(body.to_string()),
        ));
        let by = asked_of(&asked).and_then(AgentId::parse);
        if by.is_some() {
            let answered = answer_as(&f, by.as_ref(), &raised_id(&asked), "Yes.");
            assert_eq!(answered.0, 200, "{}", answered.1);
        }
        by
    });
    assert_eq!(asked, [Some(f.peer.clone()), Some(ann), None]);
}

#[test]
fn passes_over_each_agent_that_is_gone_unknown_or_never_may_answer_its_asker() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let [failed, started, worked, ann] =
        ["failed", "started", "worked", "ann"].map(|key| f.launched_in(key, "lead"));
    led_by(&f, &f.to, &worked, "worked");
    launched_by(&f, &started, &f.to);
    let mut list = vec!["nobody for 5m".to_owned()];
    list.extend([&failed, &f.to, &started, &worked, &ann].map(|one| entry(&f, one, "5m")));
    list.push("me".to_owned());
    let list: Vec<&str> = list.iter().map(String::as_str).collect();
    listed(&f, &list, "");
    f.set_state(&failed, "failed");
    f.handed_to();
    asked_first(&f, &sub, &ann);
    assert_eq!(f.handed_to(), [ann]);
}

#[test]
fn never_asks_an_agent_at_its_turn_that_the_asker_started_or_gave_work_since() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let [started, worked] = ["started", "worked"].map(|key| f.launched_in(key, "lead"));
    let list = [&started, &worked].map(|one| entry(&f, one, "5m"));
    listed(&f, &["lead for 5m", &list[0], &list[1], "me"], "");
    asked_first(&f, &sub, &f.peer);
    launched_by(&f, &started, &f.to);
    led_by(&f, &f.to, &worked, "worked");
    f.handed_to();
    after(&f, 5 * MINUTE);
    assert_eq!((f.handed_to(), inbox(&f)), (vec![], vec!["Pin 24?".into()]));
}

#[test]
fn waits_for_an_agent_with_no_time_until_it_stops_and_then_asks_the_human() {
    for state in ["exited", "lost", "failed"] {
        let f = fixture();
        let (sub, ..) = led(&f);
        listed(&f, &["lead"], "");
        asked_first(&f, &sub, &f.peer);
        let mail = bodies(&f).pop().unwrap();
        after(&f, 100 * LEAD_TIME);
        let waited = inbox(&f);
        f.set_state(&f.peer, state);
        after(&f, Duration::ZERO);
        assert!(
            mail.ends_with(
                "Nobody else is asked while you can answer, so answer it or pass it on."
            ),
            "{mail}"
        );
        assert_eq!(
            (waited, inbox(&f)),
            (vec![], vec!["Pin 24?".to_owned()]),
            "{state}"
        );
    }
}

#[test]
fn asks_an_agent_that_stopped_only_for_a_time() {
    let f = fixture();
    let (sub, ..) = led(&f);
    f.set_state(&f.peer, "exited");
    listed(&f, &["lead"], "");
    let untimed = escalate_as(&f, Some(&f.to), "e1", "Untimed?", Some(&sub));
    listed(&f, &["lead for 5m", "me"], "# timed\n");
    let (theirs, ..) = led_by(&f, &f.peer, &f.to, "again");
    let timed = escalate_as(&f, Some(&f.to), "e2", "Timed?", Some(&theirs));
    after(&f, Duration::ZERO);
    assert_eq!(
        (asked_of(&untimed), asked_of(&timed), inbox(&f)),
        (None, Some(f.peer.as_str()), vec!["Untimed?".to_owned()])
    );
}

#[test]
fn has_nobody_stand_in_for_the_human_where_they_gave_the_task_or_the_asker_named_none_of_several() {
    let f = fixture();
    let (_, _, task) = led(&f);
    let ann = f.launched_in("ann", "worker");
    let several = f.launched_in("several", "worker");
    for key in ["t1", "t2"] {
        let one = made(&f, key, "b");
        let key = format!("{key}-a");
        granted_id(&assign_as(&f, None, &one, &key, several.as_str(), "lead"));
    }
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    let given = escalate_as(&f, Some(&f.peer), "e1", "Given?", Some(&task));
    let unnamed = escalate_as(&f, Some(&several), "e2", "Unnamed?", None);
    assert_eq!(
        [&given, &unnamed].map(|asked| (asked_of(asked), asked.1.get("why").is_some())),
        [(None, false), (None, true)]
    );
    assert_eq!(inbox(&f), ["Given?", "Unnamed?"]);
}

#[test]
fn asks_an_agent_named_first_of_an_asker_with_no_task_and_whoever_gave_the_task_at_its_turn() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let [ann, idle] = ["ann", "idle"].map(|key| f.launched_in(key, "worker"));
    listed(&f, &[&entry(&f, &ann, "5m"), "lead for 5m", "me"], "");
    let none = escalate_as(&f, Some(&idle), "e1", "None?", None);
    assert_eq!(asked_of(&none), Some(ann.as_str()));
    asked_first(&f, &sub, &ann);
    f.handed_to();
    after(&f, 5 * MINUTE);
    assert_eq!(
        (f.handed_to(), inbox(&f)),
        (vec![f.peer.clone()], vec!["None?".to_owned()])
    );
}

#[test]
fn passes_a_question_on_in_the_time_left_and_then_asks_whoever_was_next() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let [ann, other] = ["ann", "other"].map(|key| f.launched_in(key, "worker"));
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    let id = asked_first(&f, &sub, &f.peer);
    after(&f, 3 * MINUTE);
    f.handed_to();
    let passed = pass_as(&f, Some(&f.peer), &id, Some(other.as_str()), "p");
    assert_eq!(passed.0, 200, "{}", passed.1);
    let mail = bodies(&f).pop().unwrap();
    after(&f, 2 * MINUTE);
    assert!(
        mail.contains("Unless you answer within 2 minutes, whoever the human listed after you"),
        "{mail}"
    );
    assert_eq!((f.handed_to(), inbox(&f)), (vec![other, ann], vec![]));
}

#[test]
fn asks_no_agent_after_the_human_a_question_was_passed_to() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    let id = asked_first(&f, &sub, &f.peer);
    f.handed_to();
    assert_eq!(pass_as(&f, Some(&f.peer), &id, None, "p").0, 200);
    after(&f, 20 * MINUTE);
    close(&f, &f.peer);
    let left: i64 = sql(&f, |db| {
        db.query_row("SELECT count(*) FROM question_turns", (), |row| row.get(0))
    });
    assert_eq!(
        (f.handed_to().contains(&ann), inbox(&f), left),
        (false, vec!["Pin 24?".to_owned()], 0)
    );
}

#[test]
fn asks_whoever_is_next_at_once_when_the_agent_asked_closes_and_no_one_when_the_asker_does() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    let id = asked_first(&f, &sub, &f.peer);
    f.handed_to();
    close(&f, &f.peer);
    let next = f.handed_to().contains(&ann);
    close(&f, &f.to);
    after(&f, 5 * MINUTE);
    let closed = refused(&answer_as(&f, Some(&ann), &id, "Yes."));
    assert_eq!(
        (next, closed, inbox(&f)),
        (true, (409, format!("{id} is closed")), vec![])
    );
}

#[test]
fn asks_the_rest_of_the_list_a_question_was_asked_under_whatever_the_human_confirms_since() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    asked_first(&f, &sub, &f.peer);
    listed(&f, &["me"], "");
    f.handed_to();
    after(&f, 5 * MINUTE);
    assert_eq!((f.handed_to(), inbox(&f)), (vec![ann], vec![]));
}

#[test]
fn asks_whoever_is_listed_after_an_agent_with_no_time_once_that_one_stops() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead", &entry(&f, &ann, "5m"), "me"], "");
    asked_first(&f, &sub, &f.peer);
    f.handed_to();
    after(&f, 100 * LEAD_TIME);
    let waited = f.handed_to();
    f.set_state(&f.peer, "exited");
    after(&f, Duration::ZERO);
    assert_eq!((waited, f.handed_to()), (vec![], vec![ann]));
}

#[test]
fn asks_the_human_after_a_lead_that_is_listed_by_its_name_too() {
    let f = fixture();
    let (sub, ..) = led(&f);
    listed(&f, &["lead for 5m", &entry(&f, &f.peer, "5m"), "me"], "");
    asked_first(&f, &sub, &f.peer);
    f.handed_to();
    after(&f, 5 * MINUTE);
    assert_eq!((f.handed_to(), inbox(&f)), (vec![], vec!["Pin 24?".into()]));
}

#[test]
fn never_goes_back_to_an_agent_it_passed_over() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let keys = ["gone", "away", "ann", "bob"];
    let [gone, away, ann, bob] = keys.map(|key| f.launched_in(key, "worker"));
    let list = [&gone, &away, &ann, &bob].map(|one| entry(&f, one, "5m"));
    let mut names = vec!["lead for 5m"];
    names.extend(list.iter().map(String::as_str));
    listed(&f, &[&names[..], &["me"]].concat(), "");
    asked_first(&f, &sub, &f.peer);
    f.handed_to();
    f.set_state(&gone, "failed");
    f.set_state(&away, "failed");
    after(&f, 5 * MINUTE);
    let second = f.handed_to();
    f.set_state(&gone, "running");
    f.set_state(&away, "running");
    after(&f, 5 * MINUTE);
    assert_eq!((second, f.handed_to()), (vec![ann], vec![bob]));
}

#[test]
fn passes_over_an_agent_whose_mail_is_refused_at_its_turn() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let [ann, bob] = ["ann", "bob"].map(|key| f.launched_in(key, "worker"));
    let list = [&ann, &bob].map(|one| entry(&f, one, "5m"));
    listed(&f, &["lead for 5m", &list[0], &list[1], "me"], "");
    asked_first(&f, &sub, &f.peer);
    f.handed_to();
    let refuse = format!(
        "CREATE TRIGGER refuse BEFORE INSERT ON mailbox WHEN NEW.agent_session_id = '{ann}'
         BEGIN SELECT RAISE(ABORT, 'no mail'); END"
    );
    sql(&f, move |db| db.execute_batch(&refuse));
    after(&f, 5 * MINUTE);
    assert_eq!((f.handed_to(), inbox(&f)), (vec![bob], vec![]));
}

#[test]
fn holds_up_no_question_for_one_that_fails_and_asks_that_one_again() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let (other, ..) = led_by(&f, &f.peer, &f.to, "other");
    listed(&f, &["lead for 5m", "me"], "");
    asked_first(&f, &sub, &f.peer);
    let second = escalate_as(&f, Some(&f.to), "e2", "Or 26?", Some(&other));
    assert_eq!(asked_of(&second), Some(f.peer.as_str()));
    let fail = "CREATE TRIGGER fail BEFORE INSERT ON attention_items WHEN NEW.summary = 'Pin 24?'
         BEGIN SELECT RAISE(ABORT, 'broken'); END";
    sql(&f, move |db| db.execute_batch(fail));
    after(&f, 5 * MINUTE);
    let without = inbox(&f);
    sql(&f, |db| db.execute_batch("DROP TRIGGER fail"));
    after(&f, Duration::ZERO);
    let mut both = inbox(&f);
    both.sort();
    assert_eq!(without, ["Or 26?"]);
    assert_eq!(both, ["Or 26?", "Pin 24?"]);
}
