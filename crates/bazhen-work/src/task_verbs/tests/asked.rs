//! Who is asked first of a project's questions under a name, as the human chose on a paired device,
//! and what that does to the questions still open.

use bazhen_daemon::layer::{NotPaired, PairedDevice};
use bazhen_daemon::testing::paired_device;
use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::views::NEED_SUMMARY_MAX_BYTES;
use bazhen_store::NewDevice;

use super::escalate::{escalations, raised_id, turned};
use super::question_lists::{entry, inbox, listed};
use super::questions::{after, answer_as, asked_of, led, led_by, pass_as};
use super::routes::{router, send};
use super::*;
use crate::questions::LEAD_TIME;

/// A device paired as `name`.
fn device(f: &Fixture, name: &'static str) -> DeviceId {
    on_store(f, move |store| {
        let new = NewDevice {
            name: name.to_owned(),
            token_hash: name.to_owned(),
            secure: true,
            origin: "https://h".to_owned(),
            address: None,
            forwarded: false,
        };
        store.pair_device(&new).unwrap().device_id
    })
}

fn project_of(f: &Fixture, agent: &AgentId) -> String {
    let agent = agent.to_string();
    on_store(f, move |store| {
        store.reads().agent_project(&agent).unwrap().unwrap()
    })
}

fn ask(key: &str, project: &str, name: &str, first: &str) -> Value {
    json!({ "idempotencyKey": key, "project": project, "name": name, "first": first })
}

fn choose_on(f: &Fixture, device: Result<PairedDevice, NotPaired>, body: &Value) -> (u16, Value) {
    f.answer(crate::asked::choose(
        State(f.core.clone()),
        Extension(caller(None)),
        device,
        Bytes::from(body.to_string()),
    ))
}

/// Chooses on `device`, under `key`, that `first` is asked first about plan in `f.to`'s project.
fn choose(f: &Fixture, device: &DeviceId, key: &str, first: &str) -> Vec<u64> {
    let body = ask(key, &project_of(f, &f.to), "plan", first);
    let (status, chosen) = choose_on(f, Ok(paired_device(device.clone())), &body);
    assert_eq!(status, 200, "{chosen}");
    serde_json::from_value(chosen["eventIds"].clone()).unwrap()
}

/// What `by` is answered as it asks `text` under `name`, about `task`.
fn asks(f: &Fixture, by: &AgentId, text: &str, name: Option<&str>, task: &str) -> (u16, Value) {
    let mut body =
        json!({ "idempotencyKey": format!("{text} {task}"), "taskId": task, "summary": text });
    if let Some(name) = name {
        body["name"] = json!(name);
    }
    f.answer(escalate(
        State(f.core.clone()),
        Extension(caller(Some(by.clone()))),
        Bytes::from(body.to_string()),
    ))
}

/// The summaries of the notices open that who is asked changed.
fn told(f: &Fixture) -> Vec<String> {
    let (status, state) = send(f, &router(f, true), "GET", "/v1/state", None);
    assert_eq!(status, 200, "{state}");
    let notices = state["notices"].as_array().unwrap().iter();
    notices
        .filter(|notice| notice["kind"] == "asked_changed" && notice["state"] == "open")
        .map(|notice| notice["summary"].as_str().unwrap().to_owned())
        .collect()
}

/// The `work.asked` view of what is asked under `plan`.
fn view(f: &Fixture) -> Value {
    let (status, view) = send(
        f,
        &router(f, true),
        "GET",
        "/v1/views/work.asked?name=plan",
        None,
    );
    assert_eq!(status, 200, "{view}");
    view["body"].clone()
}

#[test]
fn asks_whoever_the_human_chose_whatever_the_lists_say() {
    let cases = [
        ("human", None, "", None),
        ("human", Some("ann"), "", None),
        ("agent", None, "", Some("lead")),
        ("agent", Some("me"), "", Some("lead")),
        (
            "agent",
            Some("ann"),
            "[questions.plan]\nask = [\"me\"]\n",
            Some("ann"),
        ),
        (
            "agent",
            Some("ann"),
            "[questions.plan]\nask = [\"lead\"]\n",
            Some("lead"),
        ),
    ];
    for (first, all, own, expected) in cases {
        let f = fixture();
        let (sub, ..) = led(&f);
        let ann = f.launched_in("ann", "worker");
        match all {
            Some("ann") => listed(&f, &[&entry(&f, &ann, "5m"), "me"], own),
            Some(who) => listed(&f, &[who], own),
            None => {}
        }
        choose(&f, &device(&f, "Tablet"), "c", first);
        let asked = asks(&f, &f.to, "Go?", Some("plan"), &sub);
        let expected = expected.map(|who| if who == "ann" { &ann } else { &f.peer }.as_str());
        assert_eq!(
            asked_of(&asked),
            expected,
            "{first} over {all:?} and {own:?}"
        );
    }
}

#[test]
fn asks_no_agent_listed_after_the_one_a_question_is_taken_from_for_the_human() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &["lead for 5m", &entry(&f, &ann, "5m"), "me"], "");
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    f.handed_to();
    choose(&f, &device(&f, "Tablet"), "c", "human");
    assert_eq!((inbox(&f).len(), f.handed_to()), (1, vec![]));
}

#[test]
fn leaves_the_human_one_card_where_each_agent_s_mail_is_refused() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let tablet = device(&f, "Tablet");
    choose(&f, &tablet, "c1", "human");
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    f.handed_to();
    let refuse = format!(
        "CREATE TRIGGER refuse BEFORE INSERT ON mailbox WHEN NEW.agent_session_id = '{}'
         BEGIN SELECT RAISE(ABORT, 'no mail'); END",
        f.peer
    );
    sql(&f, move |db| db.execute_batch(&refuse));
    choose(&f, &tablet, "c2", "agent");
    assert_eq!((inbox(&f).len(), f.handed_to()), (1, vec![]));
}

#[test]
fn moves_what_an_agent_has_to_the_human_and_takes_that_agent_s_word_no_more() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let id = raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    let before = inbox(&f);
    choose(&f, &device(&f, "Tablet"), "c", "human");
    let now = inbox(&f);
    let late = refused(&answer_as(&f, Some(&f.peer), &id, "Yes."));
    let passed = refused(&pass_as(&f, Some(&f.peer), &id, None, "p"));
    after(&f, LEAD_TIME);
    let theirs = format!("the human has {id} now: they chose to answer it themselves");
    assert_eq!(
        (before, now, late, passed, inbox(&f)),
        (
            vec![],
            vec!["Go?".to_owned()],
            (403, theirs.clone()),
            (403, theirs),
            vec!["Go?".to_owned()]
        )
    );
}

#[test]
fn moves_what_the_human_has_to_an_agent_each_time_they_choose_one() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let tablet = device(&f, "Tablet");
    choose(&f, &tablet, "c1", "human");
    let asked = asks(&f, &f.to, "Go?", Some("plan"), &sub);
    assert_eq!((asked_of(&asked), inbox(&f).len()), (None, 1));
    let id = raised_id(&asked);
    f.handed_to();
    for turn in ["one", "two"] {
        choose(&f, &tablet, &format!("agent-{turn}"), "agent");
        assert_eq!((inbox(&f), f.handed_to()), (vec![], vec![f.peer.clone()]));
        choose(&f, &tablet, &format!("human-{turn}"), "human");
        assert_eq!((inbox(&f).len(), f.handed_to()), (1, vec![]));
    }
    choose(&f, &tablet, "last", "agent");
    let mail = bodies(&f).pop().unwrap();
    assert!(
        mail.contains("asks you a question, named plan") && mail.contains("\n> Go?\n"),
        "{mail}"
    );
    f.handed_to();
    let answered = answer_as(&f, Some(&f.peer), &id, "Yes.").0;
    assert_eq!((answered, f.handed_to()), (200, vec![f.to.clone()]));
}

#[test]
fn gives_an_agent_the_question_comes_back_to_its_whole_time_again() {
    let f = fixture();
    let (sub, ..) = led(&f);
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    after(&f, LEAD_TIME);
    let late = inbox(&f).len();
    choose(&f, &device(&f, "Tablet"), "c", "agent");
    let moved = inbox(&f).len();
    let almost = std::time::Duration::from_millis(1);
    after(&f, LEAD_TIME.checked_sub(almost).unwrap());
    let before = inbox(&f).len();
    after(&f, almost);
    assert_eq!((late, moved, before, inbox(&f).len()), (1, 0, 0, 1));
}

#[test]
fn leaves_the_human_what_no_agent_can_be_asked_and_what_they_saw_to() {
    let f = fixture();
    let tablet = device(&f, "Tablet");
    choose(&f, &tablet, "c1", "human");
    let own = made(&f, "own", "b");
    granted_id(&assign_as(&f, None, &own, "own-to", f.to.as_str(), "lead"));
    let (sub, ..) = led(&f);
    raised_id(&asks(&f, &f.to, "Alone?", Some("plan"), &own));
    let seen = raised_id(&asks(&f, &f.to, "Seen?", Some("plan"), &sub));
    assert_eq!(turned(&f, &seen, "dismiss"), 200);
    let card = escalations(&f);
    f.handed_to();
    choose(&f, &tablet, "c2", "agent");
    assert_eq!((escalations(&f), f.handed_to()), (card, vec![]));
}

#[test]
fn leaves_the_human_the_card_of_an_asker_that_has_closed() {
    let f = fixture();
    let (sub, ..) = led(&f);
    let ann = f.launched_in("ann", "worker");
    listed(&f, &[&entry(&f, &ann, "5m"), "me"], "");
    let tablet = device(&f, "Tablet");
    choose(&f, &tablet, "c1", "human");
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    // Only its state: what else a close does would leave it no agent to ask.
    f.set_state(&f.to, "closed");
    let card = escalations(&f);
    f.handed_to();
    choose(&f, &tablet, "c2", "agent");
    assert_eq!((card.len(), f.handed_to()), (1, vec![]));
    assert_eq!(escalations(&f), card);
}

#[test]
fn cuts_a_long_project_in_the_notice_so_that_it_still_says_which_device() {
    let f = fixture();
    let body = ask("c", &"项".repeat(255), "plan", "human");
    let chosen = choose_on(&f, Ok(paired_device(device(&f, "Tablet"))), &body);
    assert_eq!(chosen.0, 200, "{}", chosen.1);
    let said = told(&f).remove(0);
    let shown = format!("\"{}…\", set on a device", "项".repeat(40));
    assert!(
        said.len() <= NEED_SUMMARY_MAX_BYTES && said.contains(&shown) && said.ends_with(": Tablet"),
        "{said}"
    );
}

#[test]
fn moves_only_that_project_s_questions_of_that_name() {
    let f = fixture();
    let other = f.launched_in_root("other");
    let subs = ["a", "b", "c"].map(|key| led_by(&f, &f.peer, &f.to, key).0);
    let (theirs, ..) = led_by(&f, &f.peer, &other, "other");
    asks(&f, &f.to, "Mine?", Some("plan"), &subs[0]);
    let rest = [
        (&f.to, Some("merge"), &subs[1]),
        (&f.to, None, &subs[2]),
        (&other, Some("plan"), &theirs),
    ];
    let open = rest.map(|(by, name, task)| raised_id(&asks(&f, by, "First?", name, task)));
    choose(&f, &device(&f, "Tablet"), "c", "human");
    let answered = open.map(|id| answer_as(&f, Some(&f.peer), &id, "Yes.").0);
    let again = rest.map(|(by, name, task)| {
        let asked = asks(&f, by, "Again?", name, task);
        asked_of(&asked).map(str::to_owned)
    });
    let peer = Some(f.peer.to_string());
    assert_eq!(
        (answered, again, inbox(&f)),
        (
            [200; 3],
            [peer.clone(), peer.clone(), peer],
            vec!["Mine?".to_owned()]
        )
    );
}

#[test]
fn tells_of_each_change_once_with_the_device_and_nothing_of_the_same_choice_again() {
    let f = fixture();
    let (sub, ..) = led(&f);
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    let tablet = device(&f, "Tablet");
    let before = crate::testing::latest_event(&f);
    let changed = choose(&f, &tablet, "c", "human");
    let latest = crate::testing::latest_event(&f);
    let again = choose(&f, &tablet, "c", "human");
    let same = choose(&f, &tablet, "same", "human");
    assert_eq!(
        (&changed, &again, same, crate::testing::latest_event(&f)),
        (&(before + 1..=latest).collect(), &changed, vec![], latest)
    );
    choose(&f, &tablet, "back", "agent");
    let project = literal(&project_of(&f, &f.to));
    let on = "set on a device paired less than a minute ago: Tablet";
    let mut said = told(&f);
    said.sort();
    assert_eq!(
        said,
        [
            format!("An agent is asked first about plan in {project}, {on}"),
            format!("You are asked first about plan in {project}, {on}"),
        ]
    );
}

#[test]
fn takes_a_choice_from_no_one_but_a_device_paired_still_and_keeps_none_of_it() {
    let f = fixture();
    let (sub, ..) = led(&f);
    raised_id(&asks(&f, &f.to, "Go?", Some("plan"), &sub));
    let lost = device(&f, "Lost");
    let gone = lost.clone();
    on_store(&f, move |store| {
        store.revoke_device(gone.as_str()).unwrap();
    });
    let body = ask("c", &project_of(&f, &f.to), "plan", "human");
    let socket = send(
        &f,
        &router(&f, true),
        "POST",
        "/v1/questions/asked",
        Some(&body),
    );
    let before = crate::testing::latest_event(&f);
    let revoked = choose_on(&f, Ok(paired_device(lost)), &body);
    let refusal = "only a paired device can do this: pair this browser first".to_owned();
    assert_eq!(
        (
            refused(&socket),
            refused(&revoked),
            inbox(&f),
            told(&f),
            &view(&f)["lists"]["projects"],
            crate::testing::latest_event(&f),
        ),
        (
            (403, refusal.clone()),
            (403, refusal),
            vec![],
            vec![],
            &json!([]),
            before,
        )
    );
}

#[test]
fn refuses_a_choice_it_cant_read_before_it_looks_at_who_makes_it() {
    let f = fixture();
    let long = "é".repeat(256);
    let bad = [
        ask("", "p", "plan", "human"),
        ask("k", "", "plan", "human"),
        ask("k", &long, "plan", "human"),
        ask("k", "p", "Plan", "human"),
        ask("k", "p", "plan", "lead"),
    ];
    let bad = bad.map(|body| choose_on(&f, Err(NotPaired), &body).0);
    let longest = ask("k", &"é".repeat(255), "plan", "human");
    let read = choose_on(&f, Err(NotPaired), &longest).0;
    assert_eq!((bad, read), ([400; 5], 403));
}

#[test]
fn shows_what_the_lists_come_to_and_each_project_the_human_chose_for() {
    let f = fixture();
    let shown = |f: &Fixture| {
        let view = view(f);
        (view["fields"].clone(), view["lists"]["projects"].clone())
    };
    let fresh = shown(&f);
    listed(&f, &["me"], "");
    let mine = shown(&f);
    let tablet = device(&f, "Tablet");
    choose(&f, &tablet, "c1", "agent");
    let other = ask("c2", &project_of(&f, &f.to), "merge", "human");
    assert_eq!(choose_on(&f, Ok(paired_device(tablet)), &other).0, 200);
    let project = project_of(&f, &f.to);
    let read = f.core.read(move |g| Ok(g.reads().group_id(&project)));
    let id = f.runtime.block_on(read).unwrap().unwrap().unwrap().unwrap();
    assert_eq!(
        (fresh, mine, shown(&f)),
        (
            (json!({ "first": "agent" }), json!([])),
            (json!({ "first": "human" }), json!([])),
            (
                json!({ "first": "human" }),
                json!([{ "id": id, "first": "agent" }])
            ),
        )
    );
}
