use bazhen_protocol::mail::{ListedMessage, MessageSender};
use bazhen_protocol::mail_events::{MailAccepted, MailOffered};

use super::*;
use crate::redaction::hides_the_secret;
use crate::testing::TempDir;
use crate::{MailChange, NewMail, Store};

const AGENT: &str = "agent_01900000000070008000000000000001";
const PEER: &str = "agent_01900000000070008000000000000002";
const FAR: &str = "agent_01900000000070008000000000000011";
const FARTHER: &str = "agent_01900000000070008000000000000012";
const ENV: &str = "env_01900000000070008000000000000009";

fn agent_id(text: &str) -> AgentId {
    AgentId::parse(text).unwrap()
}

fn host_id(n: u8) -> HostId {
    HostId::parse(&format!("host_019000000000700080000000000000{n:02}")).unwrap()
}

fn sent_id(n: u8) -> MessageId {
    MessageId::parse(&format!("msg_019000000000700080000000000000{n:02}")).unwrap()
}

fn name(text: &str) -> ComputerName {
    ComputerName::parse(text).unwrap()
}

fn to_agent(text: &str) -> AgentRef {
    AgentRef::parse(text).unwrap()
}

fn far(id: &str, name: &str) -> AwayAgent {
    AwayAgent {
        id: agent_id(id),
        name: Some(AgentName::parse(name).unwrap()),
    }
}

fn a_computer(n: u8, name: Option<&str>, host: &str) -> OtherComputer {
    OtherComputer {
        id: host_id(n),
        name: name.map(str::to_owned),
        host: host.to_owned(),
    }
}

/// A store with two running agents, `ada` and `peer`, that the computers 1, `mac`, and 2, `box`,
/// greeted.
fn store(dir: &TempDir) -> Store {
    let mut store = Store::open(&dir.db("away.db")).unwrap();
    store
        .db
        .execute_batch(&format!(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
             INSERT INTO environments (id, kind, created_event_id) VALUES ('{ENV}', 'local', 1);
             INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
               created_event_id, updated_event_id)
               VALUES ('{AGENT}', '{ENV}', 'claude-code', 'p', '/w', 'running', 'ada', 1, 1),
                      ('{PEER}', '{ENV}', 'codex', 'p', '/v', 'running', 'peer', 1, 1);"
        ))
        .unwrap();
    store
        .write(|w| {
            w.computer_greeted(&a_computer(1, Some("Mac"), "mac.local"))?;
            w.computer_greeted(&a_computer(2, None, "box"))
        })
        .unwrap();
    store
}

fn send(store: &mut Store, computer: u8, to: &str, text: &str) -> MessageId {
    let new = NewAway {
        from: &agent_id(AGENT),
        computer: &host_id(computer),
        on: &name("mac"),
        to: &to_agent(to),
        agent: None,
        text,
    };
    store.write_durable(|w| w.send_away(&new)).unwrap().0
}

/// What connecting `called` at `to` came to, `accepts` being the computer the human was shown.
fn connect(store: &mut Store, called: &str, to: &str, accepts: Option<u8>) -> Connected {
    let accepts = accepts.map(host_id);
    store
        .write_durable(|w| w.connect_computer(&name(called), to, accepts.as_ref()))
        .unwrap()
}

/// Connects `called`, where the computer `n` answers.
fn link(store: &mut Store, called: &str, n: u8) {
    connect(store, called, called, None);
    store
        .write(|w| w.link_answered(&name(called), &host_id(n)))
        .unwrap();
}

fn disconnect(store: &mut Store, called: &str) -> Option<Vec<MessageId>> {
    store
        .write_durable(|w| w.disconnect_computer(&name(called), AwayRefused::Disconnected))
        .unwrap()
}

fn forget(store: &mut Store, n: u8) -> Option<Vec<MessageId>> {
    store
        .write_durable(|w| w.forget_computer(&host_id(n)))
        .unwrap()
}

/// The names there are to write to a computer by.
fn names(store: &Store) -> Vec<String> {
    let all = store.reads().computers().unwrap().all();
    all.into_iter()
        .map(|(name, _)| name.as_str().to_owned())
        .collect()
}

/// Where the message `id` stands, and why it wasn't taken.
fn ended(store: &Store, id: &MessageId) -> (AwayState, Option<AwayRefused>) {
    let sent = store.reads().away_sent(id).unwrap().unwrap();
    (sent.state, sent.refused)
}

/// Takes the message `n` of `from`, an agent of the computer 1, as mail for `AGENT`.
fn take(store: &mut Store, n: u8, from: AwayAgent) -> MessageId {
    store
        .write_durable(|w| {
            let mail = NewMail {
                body: "framed",
                sender: MessageSender::Away {
                    computer: host_id(1),
                    on: name("mac"),
                    agent_id: from.id,
                    name: from.name,
                },
                words: Some("words"),
                answers: None,
            };
            let (mail, _) = w.queue_mail(&agent_id(AGENT), mail)?;
            w.away_took(&host_id(1), &sent_id(n), &mail, None)?;
            Ok::<_, AppendError>(mail)
        })
        .unwrap()
}

fn moved(store: &mut Store, computer: u8, id: &MessageId, state: AwayState) -> bool {
    store
        .write(|w| w.away_moved(&host_id(computer), id, state, None))
        .unwrap()
}

fn waiting(store: &Store, computer: u8) -> Vec<MessageId> {
    let waiting = store.reads().away_waiting(&host_id(computer), 10).unwrap();
    waiting.into_iter().map(|message| message.id).collect()
}

fn state_of(store: &Store, id: &MessageId) -> AwayState {
    store.reads().away_sent(id).unwrap().unwrap().state
}

#[test]
fn keeps_what_is_sent_for_its_computer_oldest_first_until_that_has_it() {
    let dir = TempDir::new("away-waiting");
    let mut store = store(&dir);
    let first = send(&mut store, 1, "bob", "one");
    let other = send(&mut store, 2, "bob", "elsewhere");
    let second = send(&mut store, 1, FAR, "two");
    let third = send(&mut store, 1, "bob", "three");
    assert_eq!(
        store.reads().away_waiting(&host_id(1), 2).unwrap(),
        [(&first, "bob", "one"), (&second, FAR, "two")].map(|(id, to, text)| HeldMessage {
            id: id.clone(),
            from: far(AGENT, "ada"),
            to: to_agent(to),
            text: text.to_owned(),
            heard: None,
        })
    );
    let bob = far(FAR, "bob");
    store
        .write(|w| w.away_moved(&host_id(1), &first, AwayState::Arrived, Some(&bob)))
        .unwrap();
    assert_eq!(
        (waiting(&store, 1), waiting(&store, 2)),
        (vec![second, third], vec![other])
    );
    let sent = store.reads().away_sent(&first).unwrap().unwrap();
    assert_eq!((sent.state, sent.agent), (AwayState::Arrived, Some(bob)));
}

#[test]
fn moves_a_message_until_it_ended_and_only_by_the_computer_it_was_sent_to() {
    let dir = TempDir::new("away-moved");
    let mut store = store(&dir);
    let id = send(&mut store, 1, "bob", "one");
    assert!(!moved(&mut store, 2, &id, AwayState::Delivered));
    for state in [AwayState::Arrived, AwayState::Read, AwayState::Arrived] {
        assert!(moved(&mut store, 1, &id, state), "{state:?}");
        assert_eq!(
            store.reads().away_moving(&host_id(1)).unwrap(),
            std::slice::from_ref(&id)
        );
    }
    let events = store.reads().latest_event_id().unwrap();
    assert!(!moved(&mut store, 1, &id, AwayState::Arrived));
    assert_eq!(store.reads().latest_event_id().unwrap(), events);
    // Lost there, it is sent again.
    assert!(moved(&mut store, 1, &id, AwayState::Waiting));
    assert_eq!(waiting(&store, 1), std::slice::from_ref(&id));
    assert!(moved(&mut store, 1, &id, AwayState::Delivered));
    for late in [AwayState::Read, AwayState::Waiting, AwayState::Refused] {
        assert!(!moved(&mut store, 1, &id, late), "{late:?}");
    }
    assert_eq!(state_of(&store, &id), AwayState::Delivered);
    assert_eq!(store.reads().away_moving(&host_id(1)).unwrap(), []);
    assert!(!moved(&mut store, 1, &sent_id(9), AwayState::Read));
}

#[test]
fn keeps_why_a_message_wasnt_taken_though_a_line_still_says_otherwise() {
    let dir = TempDir::new("away-untaken");
    let mut store = store(&dir);
    let id = send(&mut store, 1, "bob", "one");
    let untaken = |store: &mut Store, computer: u8, why| {
        store
            .write(|w| w.away_untaken(&host_id(computer), &id, why))
            .unwrap()
    };
    let stands = |store: &Store| {
        let sent = store.reads().away_sent(&id).unwrap().unwrap();
        (sent.state, sent.refused)
    };
    assert_eq!(stands(&store), (AwayState::Waiting, None));
    assert!(!untaken(&mut store, 2, AwayRefused::Other));
    assert!(untaken(&mut store, 1, AwayRefused::NoAgent));
    assert!(!untaken(&mut store, 1, AwayRefused::Other));
    assert!(!moved(&mut store, 1, &id, AwayState::Arrived));
    assert_eq!(
        stands(&store),
        (AwayState::Refused, Some(AwayRefused::NoAgent))
    );
}

/// Takes the message `n` that `from`, an agent of the computer 1, wrote `AGENT` once it had `heard`.
fn answered(store: &mut Store, n: u8, from: AwayAgent, heard: Option<&MessageId>) -> MessageId {
    let mail = take(store, n, from);
    store
        .db
        .execute(
            "UPDATE away_taken SET heard = ? WHERE mailbox_id = ?",
            (heard.map(MessageId::as_str), mail.as_str()),
        )
        .unwrap();
    mail
}

#[test]
fn reads_as_the_reply_the_first_message_of_its_agent_written_after_it_had_this_one_or_a_later() {
    let dir = TempDir::new("away-reply");
    let mut store = store(&dir);
    let (bob, eve) = (far(FAR, "bob"), far(FARTHER, "eve"));
    let before = send(&mut store, 1, FAR, "before");
    let asked = send(&mut store, 1, FAR, "asked");
    let to_eve = send(&mut store, 1, FARTHER, "to eve");
    let later = send(&mut store, 1, FAR, "later");
    let reply = |store: &Store, id: &MessageId| store.reads().away_reply(id).unwrap();
    // Each crossed it, or is another's.
    answered(&mut store, 1, bob.clone(), None);
    let to_before = answered(&mut store, 2, bob.clone(), Some(&before));
    answered(&mut store, 3, eve, Some(&to_eve));
    answered(&mut store, 4, bob.clone(), Some(&sent_id(99)));
    let known = |store: &mut Store, id: &MessageId| {
        store
            .write(|w| w.away_moved(&host_id(1), id, AwayState::Read, Some(&bob)))
            .unwrap()
    };
    assert_eq!(reply(&store, &asked), None);
    // Its agent there isn't said yet, so only one that had this very message answers it.
    let to_later = answered(&mut store, 5, bob.clone(), Some(&later));
    assert_eq!(reply(&store, &asked), None);
    assert_eq!(reply(&store, &later), Some(to_later.clone()));
    known(&mut store, &asked);
    assert_eq!(reply(&store, &asked), Some(to_later.clone()));
    answered(&mut store, 6, bob.clone(), Some(&asked));
    assert_eq!(reply(&store, &asked), Some(to_later));
    assert_eq!(reply(&store, &before), Some(to_before));
    assert_eq!(reply(&store, &sent_id(99)), None);
}

#[test]
fn records_a_message_sent_away_and_each_move_as_events_without_its_text() {
    let dir = TempDir::new("away-events");
    let mut store = store(&dir);
    let id = send(&mut store, 1, "bob", "export TOKEN=s3cret");
    moved(&mut store, 1, &id, AwayState::Read);
    let events: Vec<(String, String, String, String)> = store
        .db
        .prepare(
            "SELECT type, entity_id, actor, payload FROM events WHERE type LIKE 'message.%'
             ORDER BY id",
        )
        .unwrap()
        .query_map((), |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let sent = format!(
        r#"{{"from":"{AGENT}","computer":"{}","on":"mac","to":"bob"}}"#,
        host_id(1)
    );
    let event = |kind: &str, actor: &str, payload: &str| {
        let [kind, actor, payload] = [kind, actor, payload].map(str::to_owned);
        (kind, id.as_str().to_owned(), actor, payload)
    };
    assert_eq!(
        events,
        [
            event("message.sent_away", AGENT, &sent),
            event("message.away_moved", "system", r#"{"state":"read"}"#),
        ]
    );
}

#[test]
fn knows_what_it_took_by_the_computer_and_its_id_there_and_takes_none_twice() {
    let dir = TempDir::new("away-taken");
    let mut store = store(&dir);
    let mail = take(&mut store, 1, far(FAR, "bob"));
    let taken = |store: &Store, computer: u8, n: u8| {
        store
            .reads()
            .away_taken(&host_id(computer), &sent_id(n))
            .unwrap()
    };
    let ada = |state| {
        Some(Taken::Mail {
            agent: far(AGENT, "ada"),
            state,
        })
    };
    assert_eq!(taken(&store, 1, 1), ada(MailboxState::Queued));
    store
        .write(|w| {
            let offered = MailChange::Offered(MailOffered { prompt_id: None });
            w.mail_step(&mail, offered)
        })
        .unwrap();
    assert_eq!(taken(&store, 1, 1), ada(MailboxState::Offered));
    assert_eq!((taken(&store, 2, 1), taken(&store, 1, 2)), (None, None));
    let twice = store.write(|w| w.away_took(&host_id(1), &sent_id(1), &mail, None));
    assert!(twice.is_err());
    store
        .write(|w| w.away_refused(&host_id(1), &sent_id(2), "no_agent"))
        .unwrap();
    assert_eq!(
        taken(&store, 1, 2),
        Some(Taken::Refused("no_agent".to_owned()))
    );
}

#[test]
fn keeps_with_a_message_the_last_of_its_agents_that_had_reached_the_writer() {
    let dir = TempDir::new("away-heard");
    let mut store = store(&dir);
    let heard = |store: &mut Store, to: &str| {
        let id = send(store, 1, to, "hi");
        let waiting = store.reads().away_waiting(&host_id(1), 99).unwrap();
        waiting.into_iter().find(|m| m.id == id).unwrap().heard
    };
    let first = take(&mut store, 1, far(FAR, "bob"));
    let second = take(&mut store, 2, far(FAR, "bob"));
    let others = take(&mut store, 3, far(FARTHER, "eve"));
    let reaches = |store: &mut Store, mail: &MessageId| {
        store
            .write(|w| w.mail_step(mail, MailChange::Accepted(MailAccepted { offline: false })))
            .unwrap()
    };
    assert_eq!(heard(&mut store, FAR), None);
    reaches(&mut store, &first);
    reaches(&mut store, &others);
    assert_eq!(heard(&mut store, FAR), Some(sent_id(1)));
    assert_eq!(heard(&mut store, "Bob"), Some(sent_id(1)));
    assert_eq!(heard(&mut store, "eve"), Some(sent_id(3)));
    reaches(&mut store, &second);
    assert_eq!(heard(&mut store, FAR), Some(sent_id(2)));
}

#[test]
fn sends_to_the_agent_known_by_the_name_whoever_has_that_name_later() {
    let dir = TempDir::new("away-known");
    let mut store = store(&dir);
    let bob = far(FAR, "bob");
    let new = NewAway {
        from: &agent_id(AGENT),
        computer: &host_id(1),
        on: &name("mac"),
        to: &to_agent("bob"),
        agent: Some(&bob),
        text: "hi",
    };
    let (id, _) = store.write_durable(|w| w.send_away(&new)).unwrap();
    let [waiting] = store
        .reads()
        .away_waiting(&host_id(1), 9)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(waiting.to.as_str(), FAR);
    let sent = store.reads().away_sent(&id).unwrap().unwrap();
    assert_eq!((sent.to.as_str(), sent.agent), ("bob", Some(bob)));
}

#[test]
fn tells_which_messages_of_a_computer_moved_since_an_event_and_none_only_just_taken() {
    let dir = TempDir::new("away-since");
    let mut store = store(&dir);
    let start = store.reads().latest_event_id().unwrap();
    let first = take(&mut store, 1, far(FAR, "bob"));
    let second = take(&mut store, 2, far(FAR, "bob"));
    let since = |store: &Store, computer: u8, event: u64| {
        store
            .reads()
            .away_moved_since(&host_id(computer), event)
            .unwrap()
    };
    assert_eq!(since(&store, 1, start), []);
    let mut offer = |mail: &MessageId| {
        let offered = MailChange::Offered(MailOffered { prompt_id: None });
        store.write(|w| w.mail_step(mail, offered)).unwrap();
        store.reads().latest_event_id().unwrap()
    };
    offer(&second);
    let between = offer(&first) - 1;
    let offered = |n| (sent_id(n), MailboxState::Offered);
    assert_eq!(since(&store, 1, start), [offered(2), offered(1)]);
    assert_eq!(since(&store, 1, between), [offered(1)]);
    assert_eq!(since(&store, 2, start), []);
}

#[test]
fn names_the_agents_that_can_be_written_to_the_newest_first() {
    let dir = TempDir::new("away-agents");
    let store = store(&dir);
    let open = |limit| store.reads().open_agents(limit).unwrap();
    let all = open(10);
    assert_eq!(all.len(), 2);
    assert!(all.contains(&far(AGENT, "ada")) && all.contains(&far(PEER, "peer")));
    assert_eq!(open(1).len(), 1);
    for state in ["closing", "closed", "failed"] {
        store
            .db
            .execute(
                "UPDATE agent_sessions SET state = ? WHERE id = ?",
                (state, PEER),
            )
            .unwrap();
        assert_eq!(open(10), [far(AGENT, "ada")], "{state}");
    }
}

fn computers(known: &[OtherComputer], links: &[(&str, Option<u8>)]) -> Computers {
    let links = links.iter().map(|(link, answered)| ComputerLink {
        name: name(link),
        destination: "d".to_owned(),
        computer: answered.map(host_id),
        before: None,
        instead: None,
    });
    Computers {
        here: None,
        known: known.to_vec(),
        links: links.collect(),
    }
}

#[test]
fn calls_a_computer_by_its_own_name_else_what_it_was_connected_as_else_its_host() {
    let called = |of: &OtherComputer, links: &[(&str, Option<u8>)]| {
        computers(std::slice::from_ref(of), links)
            .called(of)
            .ok()
            .map(|name| name.as_str().to_owned())
    };
    let named = a_computer(1, Some("Work Mac"), "mbp.local");
    let unnamed = a_computer(1, None, "mbp.local");
    let nothing = a_computer(1, Some("办公室"), "办公室");
    let link: &[(&str, Option<u8>)] = &[("mac", Some(1))];
    assert_eq!(called(&named, link).as_deref(), Some("work-mac"));
    assert_eq!(called(&unnamed, link).as_deref(), Some("mac"));
    assert_eq!(called(&unnamed, &[]).as_deref(), Some("mbp"));
    assert_eq!(called(&nothing, link).as_deref(), Some("mac"));
    assert_eq!(called(&nothing, &[]), None);
}

#[test]
fn a_computer_that_says_a_name_another_goes_by_never_gets_it() {
    let known = [
        a_computer(1, Some("Mac"), "a"),
        a_computer(2, Some("Mac"), "b"),
    ];
    let taken = Err(Unnamed::Taken);
    // The human connected 1, as that name or as another: 2 connects by itself, for the first time.
    for link in ["mac", "work"] {
        let first = computers(&known[..1], &[(link, Some(1))]);
        assert_eq!(
            [&known[0], &known[1]].map(|computer| first.called(computer)),
            [Ok(name("mac")), taken.clone()],
            "{link}"
        );
        for said in ["MAC", link] {
            assert_eq!(
                first.named(&name(said)),
                Named::Computer(host_id(1), name("mac")),
                "{link}, {said}"
            );
        }
    }
    // What the human connected 1 as counts too, though 1 goes by what it says.
    let work = a_computer(2, Some("Work"), "b");
    let connected = computers(&[known[0].clone(), work.clone()], &[("work", Some(1))]);
    assert_eq!(connected.called(&work), taken);
    // Neither was connected.
    let neither = computers(&known[..1], &[]);
    assert_eq!(
        [&known[0], &known[1]].map(|computer| neither.called(computer)),
        [Ok(name("mac")), taken]
    );
    assert_eq!(
        neither.named(&name("dev")),
        Named::Nothing(vec![name("mac")])
    );
}

#[test]
fn a_computer_keeps_the_name_it_had_first_but_for_one_the_human_gave_an_entry() {
    let known = [
        a_computer(1, Some("Mac"), "a"),
        a_computer(2, Some("Mac"), "b"),
    ];
    let called = |link: &str| {
        let both = computers(&known, &[(link, Some(1))]);
        [&known[0], &known[1]].map(|computer| both.called(computer))
    };
    // 2 connected by itself and had the name before 1, which the human connected, said it.
    assert_eq!(called("work"), [Ok(name("work")), Ok(name("mac"))]);
    assert_eq!(called("mac"), [Ok(name("mac")), Err(Unnamed::Taken)]);
}

#[test]
fn a_computer_that_says_this_ones_name_goes_by_what_it_was_connected_as_or_by_none() {
    let mac = a_computer(1, Some("PC"), "mac");
    let called = |links: &[(&str, Option<u8>)]| {
        let known = Computers {
            here: Some(name("pc")),
            ..computers(std::slice::from_ref(&mac), links)
        };
        known.called(&mac)
    };
    assert_eq!(called(&[("mac", Some(1))]), Ok(name("mac")));
    assert_eq!(called(&[]), Err(Unnamed::Taken));
}

#[test]
fn lists_each_computer_that_can_be_written_to_once_by_the_name_it_goes_by() {
    let known = [
        a_computer(1, Some("Mac"), "a"),
        a_computer(2, Some("Mac"), "b"),
        a_computer(3, None, "desk.local"),
        a_computer(4, None, "办公室"),
    ];
    let links = [("work", Some(1)), ("Desk", None), ("dev", None)];
    assert_eq!(
        computers(&known, &links).all(),
        [
            (name("work"), Some(host_id(1))),
            (name("mac"), Some(host_id(2))),
            (name("desk"), Some(host_id(3))),
            (name("dev"), None)
        ]
    );
}

#[test]
fn two_connected_computers_that_say_one_name_go_by_what_they_were_connected_as() {
    let known = [
        a_computer(1, Some("Mac"), "a"),
        a_computer(2, Some("Mac"), "b"),
    ];
    let both = computers(&known, &[("home", Some(1)), ("work", Some(2))]);
    assert_eq!(
        [&known[0], &known[1]].map(|computer| both.called(computer)),
        [Ok(name("home")), Ok(name("work"))]
    );
    assert_eq!(
        both.named(&name("mac")),
        Named::Nothing(vec![name("home"), name("work")])
    );
}

#[test]
fn admits_a_computer_whose_name_only_a_link_nothing_answered_at_has() {
    let mac = a_computer(1, Some("Mac"), "a");
    let unreached = |known: &[OtherComputer]| computers(known, &[("mac", None)]);
    let never = |by_itself| Named::NeverReached {
        on: name("mac"),
        by_itself,
    };
    assert_eq!(unreached(&[]).called(&mac), Ok(name("mac")));
    assert_eq!(unreached(&[]).named(&name("mac")), never(None));
    assert_eq!(
        unreached(std::slice::from_ref(&mac)).named(&name("Mac")),
        never(Some(host_id(1)))
    );
    let nameless = a_computer(1, None, "办公室");
    assert_eq!(
        computers(&[], &[]).called(&nameless),
        Err(Unnamed::Nameless)
    );
    let connected = computers(&[], &[("mac", Some(1))]);
    assert_eq!(connected.called(&nameless), Ok(name("mac")));
}

#[test]
fn a_link_takes_the_computer_that_answers_there_instead_only_as_the_human_accepts_that_one() {
    let dir = TempDir::new("away-instead");
    let mut store = store(&dir);
    let link = |store: &Store| {
        let [link] = store.reads().computer_links().unwrap().try_into().unwrap();
        (link.computer, link.instead)
    };
    let refuses = |store: &mut Store, n: u8| {
        let computer = a_computer(n, Some("New"), "mac.local");
        store
            .write(|w| w.link_answered_by_another(&name("mac"), &computer))
            .unwrap();
        Some(computer)
    };
    let one = Some(host_id(1));
    let yes = Connected::Yes { gave_up: vec![] };
    assert_eq!(connect(&mut store, "mac", "my-mac", None), yes);
    store
        .write(|w| w.link_answered(&name("mac"), &host_id(1)))
        .unwrap();
    assert_eq!(
        connect(&mut store, "mac", "my-mac", Some(3)),
        Connected::NotShown
    );
    refuses(&mut store, 3);
    let four = refuses(&mut store, 4);
    // Another was shown than the one refused last; or none, or elsewhere.
    assert_eq!(
        connect(&mut store, "mac", "my-mac", Some(3)),
        Connected::NotShown
    );
    assert_eq!(
        connect(&mut store, "mac", "elsewhere", Some(4)),
        Connected::NotShown
    );
    assert_eq!(connect(&mut store, "mac", "my-mac", None), yes);
    assert_eq!(link(&store), (one.clone(), four));
    assert_eq!(connect(&mut store, "mac", "my-mac", Some(4)), yes);
    assert_eq!(link(&store), (Some(host_id(4)), None));
    // The right one answers again: nothing is left to accept.
    refuses(&mut store, 3);
    store
        .write(|w| w.link_answered(&name("mac"), &host_id(4)))
        .unwrap();
    assert_eq!(link(&store), (Some(host_id(4)), None));
    refuses(&mut store, 3);
    assert_eq!(connect(&mut store, "mac", "elsewhere", None), yes);
    assert_eq!(link(&store), (None, None));
}

#[test]
fn a_link_remembers_who_answered_there_through_new_destinations_until_one_answers_again() {
    let dir = TempDir::new("away-before");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    let known_elsewhere = |store: &Store| {
        let computers = store.reads().computers().unwrap();
        let link = computers.links.first().unwrap();
        [1, 2, 9].map(|n| computers.is_known_elsewhere(link, &host_id(n)))
    };
    for to in ["other", "another"] {
        connect(&mut store, "mac", to, None);
        assert_eq!(known_elsewhere(&store), [false, true, false], "{to}");
    }
    store
        .write(|w| w.link_answered(&name("mac"), &host_id(2)))
        .unwrap();
    let before = |store: &Store| store.reads().computer_links().unwrap()[0].before.clone();
    assert_eq!(before(&store), None);
    connect(&mut store, "mac", "third", None);
    assert_eq!(before(&store), Some(host_id(2)));
    // 1 was let go as 2 took its place.
    assert_eq!(known_elsewhere(&store), [false; 3]);
}

#[test]
fn a_link_connected_elsewhere_names_no_computer_until_one_answers_there() {
    let dir = TempDir::new("away-link");
    let mut store = store(&dir);
    let link = |store: &Store| {
        let [link] = store.reads().computer_links().unwrap().try_into().unwrap();
        let ComputerLink {
            destination,
            computer,
            ..
        } = link;
        (destination, computer)
    };
    connect(&mut store, "mac", "my-mac", None);
    assert_eq!(link(&store), ("my-mac".to_owned(), None));
    store
        .write(|w| w.link_answered(&name("mac"), &host_id(1)))
        .unwrap();
    connect(&mut store, "Mac", "my-mac", None);
    assert_eq!(link(&store), ("my-mac".to_owned(), Some(host_id(1))));
    connect(&mut store, "mac", "other", None);
    assert_eq!(link(&store), ("other".to_owned(), None));
}

#[test]
fn lists_mail_from_another_computer_as_that_agents_and_nobody_elses() {
    let dir = TempDir::new("away-listed");
    let mut store = store(&dir);
    let mail = take(&mut store, 1, far(FAR, "bob"));
    let sender = MessageSender::Away {
        computer: host_id(1),
        on: name("mac"),
        agent_id: agent_id(FAR),
        name: Some(AgentName::parse("bob").unwrap()),
    };
    let reads = store.reads();
    assert_eq!(
        reads.message(mail.as_str()).unwrap().unwrap().sender,
        sender
    );
    let listed = reads.agent_messages(AGENT, 9).unwrap();
    let senders: Vec<_> = listed.into_iter().map(|m| (m.sender, m.text)).collect();
    assert_eq!(senders, [(sender.clone(), "words".to_owned())]);
    let page = reads.message_page(AGENT, None, 9).unwrap();
    assert_eq!((page.count, page.messages.len()), (1, 1));
    // An id there that is an agent's here too is no mail of that agent's.
    let same = take(&mut store, 2, far(PEER, "peer"));
    assert_eq!(
        store.reads().message_page(PEER, None, 9).unwrap().count,
        0,
        "{same}"
    );
}

/// The page of `AGENT`'s messages before `before`, two of them: whom each is from or to, with what it
/// says, how many there are, and what the page after it starts before.
fn page(store: &Store, before: Option<u64>) -> (Vec<String>, u64, Option<u64>) {
    let page = store.reads().message_page(AGENT, before, 2).unwrap();
    let said = page.messages.into_iter().map(|listed| match listed {
        ListedMessage::Mailed(mail) => format!("mail {}", mail.text),
        ListedMessage::Observed(row) => row.summary,
        ListedMessage::Away(sent) => {
            let why = sent.refused.map(|why| format!(" {why:?}"));
            format!(
                "{} on {} {}{}: {}",
                sent.to.as_str(),
                sent.on.as_str(),
                sent.state.as_str(),
                why.unwrap_or_default(),
                sent.text
            )
        }
    });
    (said.collect(), page.count, page.next)
}

#[test]
fn lists_what_an_agent_sent_to_other_computers_among_its_mail_a_page_at_a_time() {
    let dir = TempDir::new("away-page");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    let first = send(&mut store, 1, FAR, "one");
    take(&mut store, 1, far(FAR, "bob"));
    let refused = send(&mut store, 2, "carol", "two");
    send(&mut store, 1, "bob", "three");
    let bob = far(FAR, "bob");
    store
        .write(|w| {
            w.away_moved(&host_id(1), &first, AwayState::Read, Some(&bob))?;
            w.away_untaken(&host_id(2), &refused, AwayRefused::NoAgent)
        })
        .unwrap();
    let newest = page(&store, None);
    let older = page(&store, newest.2);
    assert_eq!(
        (newest.0, newest.1),
        (
            vec![
                "bob on mac waiting: three".to_owned(),
                "carol on mac refused NoAgent: two".to_owned(),
            ],
            4
        )
    );
    assert_eq!(
        older,
        (
            vec!["mail words".to_owned(), "bob on mac read: one".to_owned()],
            4,
            None
        )
    );
    let page = store.reads().message_page(PEER, None, 9).unwrap();
    assert_eq!((page.count, page.messages.len()), (0, 0));
}

#[test]
fn a_new_message_shows_how_long_its_text_is_but_never_the_text() {
    let new = NewAway {
        from: &agent_id(AGENT),
        computer: &host_id(1),
        on: &name("mac"),
        to: &to_agent("bob"),
        agent: None,
        text: "export TOKEN=s3cret",
    };
    hides_the_secret(&new, &["text: 19"]);
}

#[test]
fn disconnecting_a_computer_gives_up_what_waits_for_it_alone_and_leaves_it_no_name() {
    let dir = TempDir::new("away-disconnect");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    let first = send(&mut store, 1, "bob", "first");
    let second = send(&mut store, 1, "bob", "second");
    let other = send(&mut store, 2, "bob", "to the box");
    let there = send(&mut store, 1, "bob", "there");
    moved(&mut store, 1, &there, AwayState::Arrived);
    assert_eq!(disconnect(&mut store, "nas"), None);
    assert_eq!(
        disconnect(&mut store, "MAC"),
        Some(vec![first.clone(), second])
    );
    let given_up = (AwayState::Refused, Some(AwayRefused::Disconnected));
    assert_eq!(
        [&first, &other, &there].map(|id| ended(&store, id)),
        [
            given_up,
            (AwayState::Waiting, None),
            (AwayState::Arrived, None)
        ]
    );
    assert_eq!(names(&store), ["box"]);
    assert_eq!(disconnect(&mut store, "mac"), None);
    // It greets again by itself, and is known again.
    store
        .write(|w| w.computer_greeted(&a_computer(1, Some("Mac"), "mac.local")))
        .unwrap();
    assert_eq!(names(&store), ["mac", "box"]);
}

#[test]
fn a_computer_connected_by_two_names_keeps_its_messages_until_the_last_is_disconnected() {
    let dir = TempDir::new("away-two-links");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    link(&mut store, "laptop", 1);
    let id = send(&mut store, 1, "bob", "hi");
    assert_eq!(disconnect(&mut store, "mac"), Some(vec![]));
    assert_eq!(ended(&store, &id), (AwayState::Waiting, None));
    assert_eq!(disconnect(&mut store, "laptop"), Some(vec![id]));
}

#[test]
fn what_waits_for_the_computer_before_a_new_destination_ends_as_another_answers_or_it_is_disconnected()
 {
    for answers in [None, Some(1), Some(2)] {
        let dir = TempDir::new("away-new-destination");
        let mut store = store(&dir);
        link(&mut store, "mac", 1);
        let id = send(&mut store, 1, "bob", "hi");
        connect(&mut store, "mac", "elsewhere", None);
        assert_eq!(ended(&store, &id), (AwayState::Waiting, None));
        let (gave_up, ends) = match answers {
            None => {
                let gave_up = disconnect(&mut store, "mac").unwrap();
                (
                    gave_up,
                    (AwayState::Refused, Some(AwayRefused::Disconnected)),
                )
            }
            Some(n) => {
                let gave_up = store.write(|w| w.link_answered(&name("mac"), &host_id(n)));
                let ends = match n {
                    1 => (AwayState::Waiting, None),
                    _ => (AwayState::Refused, Some(AwayRefused::Replaced)),
                };
                (gave_up.unwrap(), ends)
            }
        };
        let is_given_up = answers != Some(1);
        assert_eq!(gave_up.contains(&id), is_given_up, "{answers:?}");
        assert_eq!(ended(&store, &id), ends, "{answers:?}");
    }
}

#[test]
fn forgets_a_computer_that_dialled_in_and_never_one_the_human_connected() {
    let dir = TempDir::new("away-forget");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    let id = send(&mut store, 2, "bob", "hi");
    assert_eq!(
        [
            forget(&mut store, 1),
            forget(&mut store, 3),
            forget(&mut store, 2)
        ],
        [None, None, Some(vec![id.clone()])]
    );
    assert_eq!(
        ended(&store, &id),
        (AwayState::Refused, Some(AwayRefused::Disconnected))
    );
    assert_eq!(names(&store), ["mac"]);
    // One that is installed anew may take the name the old one had.
    let anew = a_computer(4, None, "box");
    let computers = store.reads().computers().unwrap();
    assert_eq!(computers.called(&anew), Ok(name("box")));
}

#[test]
fn accepting_another_bazhen_in_a_computers_place_gives_up_what_waited_for_the_one_before() {
    let dir = TempDir::new("away-replaced");
    let mut store = store(&dir);
    link(&mut store, "mac", 1);
    let id = send(&mut store, 1, "bob", "hi");
    let anew = a_computer(3, Some("Mac"), "mac.local");
    store
        .write(|w| w.link_answered_by_another(&name("mac"), &anew))
        .unwrap();
    assert_eq!(
        connect(&mut store, "mac", "mac", Some(3)),
        Connected::Yes {
            gave_up: vec![id.clone()]
        }
    );
    assert_eq!(
        ended(&store, &id),
        (AwayState::Refused, Some(AwayRefused::Replaced))
    );
    assert_eq!(
        store.reads().computers().unwrap().named(&name("mac")),
        Named::Computer(host_id(3), name("mac"))
    );
}

#[test]
fn names_a_message_whose_sender_is_to_be_told_that_it_waits_once_and_only_an_older_one() {
    let dir = TempDir::new("away-told");
    let mut store = store(&dir);
    let first = send(&mut store, 1, "bob", "first");
    let there = send(&mut store, 1, "bob", "there");
    moved(&mut store, 1, &there, AwayState::Arrived);
    send(&mut store, 2, "bob", "to the box");
    let mut tell = |before: &str| {
        store
            .write(|w| w.away_to_tell(&host_id(1), before))
            .unwrap()
    };
    assert_eq!(tell("2000-01-01T00:00:00.000Z"), []);
    assert_eq!(tell("9999-01-01T00:00:00.000Z"), [first]);
    assert_eq!(tell("9999-01-01T00:00:00.000Z"), []);
}

#[test]
fn counts_what_waits_for_each_computer() {
    let dir = TempDir::new("away-waits");
    let mut store = store(&dir);
    for text in ["one", "two"] {
        send(&mut store, 1, "bob", text);
    }
    let there = send(&mut store, 2, "bob", "there");
    moved(&mut store, 2, &there, AwayState::Arrived);
    assert_eq!(
        store.reads().away_waits().unwrap(),
        [(host_id(1), 2)].into()
    );
}
