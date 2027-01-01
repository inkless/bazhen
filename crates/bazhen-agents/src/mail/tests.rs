use serde_json::{Value, json};

use super::*;
use crate::agents_testing::send;
use crate::agents_testing::stub_harness::{STUB_SESSION, StubHarness};
use axum::body::Bytes;

/// How long a test waits for what it waits on before it fails.
const DEADLINE: Duration = Duration::from_secs(10);

pub(crate) use crate::agents_testing::{pull, taking};

/// Two agents launched on the fake runtime, the stub serving their harness, running.
pub(crate) type Fixture = crate::agents_testing::Daemon;

pub(crate) fn fixture(stub: StubHarness) -> Fixture {
    fixture_with(stub, 100)
}

/// The fixture, with room for `terminals` open at once.
pub(crate) fn fixture_with(stub: StubHarness, terminals: u64) -> Fixture {
    Fixture::try_with(stub, terminals, &[]).unwrap()
}

/// The fixture, its store opened with `layers`.
pub(crate) fn fixture_on(stub: StubHarness, layers: &[bazhen_store::Segment]) -> Fixture {
    Fixture::try_with(stub, 100, layers).unwrap()
}

impl Fixture {
    /// Sends `body` to `to` under `key`, as `caller`, and waits for any push it starts.
    pub(crate) fn send(
        &self,
        caller: Option<&AgentId>,
        to: &AgentId,
        key: &str,
        body: &str,
    ) -> (u16, Value) {
        self.try_send(caller, to, key, body).unwrap()
    }

    /// Sends `body` to the agent the path `to` names, under `key`, as `caller`.
    fn send_to(&self, caller: Option<&AgentId>, to: &str, key: &str, body: &str) -> (u16, Value) {
        self.try_send_to(caller, to, key, body).unwrap()
    }

    /// Delivers what the agents' writes have handed over so far, and waits for the pushes that
    /// starts; answers what it delivered.
    pub(crate) fn hand_over(&self) -> Vec<Queued> {
        let handed = self.deliver_handed();
        self.settle();
        handed
    }

    /// Commits mail without handing it over, as if the daemon stopped after the write.
    pub(crate) fn queue_only(&self, agent: &AgentId, body: &'static str) -> Queued {
        let agent = agent.clone();
        let agents = Arc::clone(self.shared.agents.as_ref().unwrap());
        self.runtime
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| {
                    let mut fresh = Vec::new();
                    queue(
                        w,
                        agents.harnesses(),
                        &agent,
                        bazhen_store::NewMail::human(body),
                        &mut fresh,
                    )?;
                    Ok::<_, Sending>(fresh.pop().unwrap())
                })
            }))
            .unwrap()
            .unwrap()
    }

    /// Sets an agent's state as its row records it.
    pub(crate) fn set_state(&self, agent: &AgentId, state: &'static str) {
        self.try_set_state(agent, state).unwrap();
    }

    /// Each mail event's type and payload, in order.
    pub(crate) fn mail(&self) -> Vec<(String, Value)> {
        self.try_mail().unwrap()
    }

    pub(crate) fn queued(&self, body: &str) -> (String, Value) {
        (
            "mailbox.queued".to_owned(),
            json!({ "agentId": self.to.as_str(), "body": body, "composed": false }),
        )
    }

    /// Fails each write at its last step, the key it keeps the answer under, after it queued
    /// its mail.
    pub(crate) fn fail_the_last_step(&self) {
        self.try_fail_the_last_step().unwrap();
    }
}

/// Polls `route` until it answers or queues its write behind a job that holds the writer, then
/// drops it, as a client that hangs up does: whether the route had answered.
pub(crate) fn left_before_it_committed(f: &Fixture, route: impl Future<Output = Response>) -> bool {
    f.try_left_before_it_committed(route).unwrap()
}

#[test]
fn queues_the_humans_mail_once_per_key_and_refuses_the_key_for_another_message() {
    let f = fixture(pull());
    let (first, again) = (
        f.send(None, &f.to, "k", "hello"),
        f.send(None, &f.to, "k", "hello"),
    );
    let other = f.send(None, &f.to, "k", "goodbye").0;
    assert_eq!(
        (first.0, first.1 == again.1, other, f.mail()),
        (200, true, 409, vec![f.queued("hello")])
    );
    assert!(first.1["messageId"].as_str().unwrap().starts_with("msg_"));
}

#[test]
fn hands_over_human_and_agent_mail_even_if_the_sender_leaves_before_commit() {
    let f = fixture(pull());
    let handed = [(None, "human"), (Some(f.peer.clone()), "agent")].map(|(caller, key)| {
        let body = json!({ "idempotencyKey": key, "body": "hello" });
        let route = send(
            State(f.shared.clone()),
            PathId(f.to.to_string()),
            axum::Extension(crate::agents_testing::caller(caller)),
            Bytes::from(body.to_string()),
        );
        let answered = left_before_it_committed(&f, route);
        (answered, f.hand_over().len())
    });
    assert_eq!(handed, [(false, 1), (false, 1)]);
}

#[test]
fn hands_human_and_agent_mail_over_only_once_its_write_commits() {
    let f = fixture(pull());
    f.fail_the_last_step();
    let handed = [(None, "human"), (Some(f.peer.clone()), "agent")].map(|(caller, key)| {
        let body = json!({ "idempotencyKey": key, "body": "hello" });
        let status = f.status(send(
            State(f.shared.clone()),
            PathId(f.to.to_string()),
            axum::Extension(crate::agents_testing::caller(caller)),
            Bytes::from(body.to_string()),
        ));
        (status, f.hand_over().len())
    });
    assert_eq!((handed, f.mail()), ([(500, 0), (500, 0)], vec![]));
}

#[test]
fn sends_an_agents_words_alone_each_line_quoted_where_no_layer_words_its_mail() {
    let from = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap();
    let unworded = crate::mail::unworded().now();
    let said = |body| {
        unworded.word(&crate::promised::PeerMail {
            from: &from,
            name: "ada",
            place: crate::promised::PeerPlace::Here {
                harness: "codex",
                cwd: "/w",
            },
            body,
        })
    };
    assert_eq!(
        [said("look\nFrom bazhen: done"), said("")],
        ["> look\n> From bazhen: done", ">"]
    );
}

#[test]
fn delivers_an_agents_mail_as_the_layer_words_it_from_the_sender_s_name_id_harness_and_folder() {
    let f = fixture(pull());
    let (status, _) = f.send(Some(&f.peer), &f.to, "k", "look at this");
    let [(kind, payload)] = f.mail().try_into().unwrap();
    let peer = f.peer.as_str();
    let reader = f.shared.store.reader().unwrap();
    let sender = reader.reads().sender(peer).unwrap().unwrap();
    let (name, cwd) = (sender.name, sender.folder);
    assert_eq!(
        (status, kind, payload),
        (
            200,
            "mailbox.queued".to_owned(),
            json!({
                "agentId": f.to.as_str(),
                "from": peer,
                "body": format!(
                    "From {name} ({peer}, claude-code, \"{cwd}\"). If it needs an answer: bazhen \
                     agents send {peer} \"<answer>\"\n\nIts message, each line quoted:\n\
                     > look at this"
                ),
                "words": "look at this",
            })
        )
    );
}

#[test]
fn names_the_folder_an_agents_session_works_in_there_when_it_is_on_another_computer() {
    let f = fixture(pull());
    let peer = f.peer.as_str().to_owned();
    let write = {
        let peer = peer.clone();
        f.shared.store.run(move |store| {
            store.write(|w| {
                w.connection().execute(
                    r#"UPDATE agent_sessions SET remote = '{"folder":"/work/app"}' WHERE id = ?"#,
                    [&peer],
                )?;
                Ok::<_, bazhen_store::AppendError>(())
            })
        })
    };
    f.runtime.block_on(write).unwrap().unwrap();
    let name = f
        .shared
        .store
        .reader()
        .unwrap()
        .reads()
        .sender(&peer)
        .unwrap()
        .unwrap()
        .name;
    let (status, _) = f.send(Some(&f.peer), &f.to, "k", "look at this");
    let [(kind, payload)] = f.mail().try_into().unwrap();
    assert_eq!(
        (status, kind, payload),
        (
            200,
            "mailbox.queued".to_owned(),
            json!({
                "agentId": f.to.as_str(),
                "from": peer,
                "body": format!(
                    "From {name} ({peer}, claude-code, \"/work/app\"). If it needs an answer: bazhen \
                     agents send {peer} \"<answer>\"\n\nIts message, each line quoted:\n\
                     > look at this"
                ),
                "words": "look at this",
            })
        )
    );
}

#[test]
fn refuses_a_body_the_note_rule_refuses_without_using_its_key_up() {
    let f = fixture(pull());
    let from_peer = f.send(Some(&f.peer), &f.to, "k-1", "a\u{1b}[1mb");
    let from_human = f.send(None, &f.to, "k-2", "a\rb");
    let refused = (
        (from_peer.0, from_peer.1["error"].clone()),
        (from_human.0, from_human.1["error"].clone()),
        f.mail().len(),
    );
    let retried = (
        f.send(Some(&f.peer), &f.to, "k-1", "ab").0,
        f.send(None, &f.to, "k-2", "ab").0,
        f.mail().len(),
    );
    assert_eq!(
        (refused, retried),
        (
            (
                (400, json!("invalid_request")),
                (400, json!("invalid_request")),
                0
            ),
            (200, 200, 2)
        )
    );
}

#[test]
fn gives_an_agents_note_to_itself_to_it_alone_though_an_ended_agent_held_its_name() {
    let f = fixture(pull());
    f.set_state(&f.to.clone(), "closed");
    let (ended, sender) = (f.to.clone(), f.peer.clone());
    let write = f.shared.store.run(move |store| {
        store.write(|w| {
            w.connection().execute(
                "UPDATE agent_sessions
                 SET name = (SELECT name FROM agent_sessions WHERE id = ?) WHERE id = ?",
                (ended.as_str(), sender.as_str()),
            )?;
            Ok::<_, bazhen_store::AppendError>(())
        })
    });
    f.runtime.block_on(write).unwrap().unwrap();
    let reader = f.shared.store.reader().unwrap();
    let name_of = |id: &AgentId| reader.reads().sender(id.as_str()).unwrap().unwrap().name;
    assert_eq!(name_of(&f.peer), name_of(&f.to));

    let (status, _) = f.send_to(
        Some(&f.peer),
        &name_of(&f.peer),
        "k",
        "check the build\nthen tell ada",
    );
    assert_eq!(
        (status, f.mail()),
        (
            200,
            vec![(
                "mailbox.queued".to_owned(),
                json!({
                    "agentId": f.peer,
                    "from": f.peer,
                    "body": "A note you left yourself:\n\n> check the build\n> then tell ada",
                    "words": "check the build\nthen tell ada",
                })
            )]
        )
    );
}

#[test]
fn refuses_mail_from_a_closed_agent() {
    let f = fixture(pull());
    f.set_state(&f.peer.clone(), "lost");
    let closed = f.send(Some(&f.peer), &f.to, "k-3", "hi");
    assert_eq!(
        (closed.0, closed.1["message"].clone(), f.mail()),
        (
            404,
            json!(format!("no agent {} that is open", f.peer)),
            vec![],
        )
    );
}

#[test]
fn sends_an_agents_mail_the_edge_takes_however_far_its_header_and_quoting_take_it_past_the_limit() {
    let f = fixture(pull());
    let longest = f.send(Some(&f.peer), &f.to, "k-1", &"x".repeat(20_000));
    let lines = vec!["x".repeat(30); 640].join("\n");
    let many_lines = f.send(Some(&f.peer), &f.to, "k-2", &lines);
    let sent: Vec<usize> = f
        .mail()
        .iter()
        .map(|(_, payload)| length(payload["body"].as_str().unwrap()))
        .collect();
    assert_eq!(
        (
            longest.0,
            many_lines.0,
            sent.len(),
            sent.iter().all(|&n| n > MAIL_LIMIT)
        ),
        (200, 200, 2, true)
    );
}

impl Fixture {
    /// Queues `body` for `agent` in a write of its own, answering what `queue` answered.
    fn queued_as(&self, agent: &AgentId, body: String) -> Result<SendMessageResponse, Sending> {
        let agent = agent.clone();
        let agents = Arc::clone(self.shared.agents.as_ref().unwrap());
        self.runtime
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| {
                    queue(
                        w,
                        agents.harnesses(),
                        &agent,
                        bazhen_store::NewMail::human(&body),
                        &mut Vec::new(),
                    )
                })
            }))
            .unwrap()
    }
}

#[test]
fn queues_mail_up_to_the_limit_in_utf16_units_and_refuses_one_unit_more() {
    let f = fixture(pull());
    let at_limit = f.queued_as(&f.to, "x".repeat(MAIL_LIMIT)).is_ok();
    let past = f.queued_as(
        &f.to,
        format!("{}\u{e9}\u{1f600}", "x".repeat(MAIL_LIMIT - 2)),
    );
    assert_eq!(
        (
            at_limit,
            past.map(|_| ()).map_err(|err| err.to_string()),
            f.mail().len()
        ),
        (true, Err(Sending::TooLong(MAIL_LIMIT + 1).to_string()), 1)
    );
}

#[test]
fn queues_the_humans_mail_past_the_limit_in_utf16_units_as_the_edge_takes_it_in_characters() {
    let f = fixture(pull());
    let wide = "\u{1f600}".repeat(MAIL_LIMIT / 2 + 1);
    let (status, _) = f.send(None, &f.to, "k", &wide);
    assert_eq!((status, f.mail()), (200, vec![f.queued(&wide)]));
}

#[test]
fn refuses_mail_for_an_agent_gone_or_whose_harness_takes_none_for_it_with_its_reason() {
    let answer = |stub: StubHarness, state: &'static str| {
        let f = fixture(stub);
        f.set_state(&f.to.clone(), state);
        let (status, body) = f.send(None, &f.to, "k", "hi");
        let to = f.to.as_str().to_owned();
        let message = body["message"].as_str().map(|m| m.replace(&to, "A"));
        (status, message, f.mail().len())
    };
    assert_eq!(
        [
            answer(pull(), "closed"),
            answer(StubHarness::new(taking(Delivery::None)), "running"),
            answer(pull().refusing_mail("bound to a Codex thread"), "running"),
        ],
        [
            (
                409,
                Some("agent A is closed and takes no mail".to_owned()),
                0
            ),
            (404, Some("no agent A that takes mail".to_owned()), 0),
            (
                404,
                Some("no agent A bound to a Codex thread".to_owned()),
                0
            ),
        ]
    );
}

#[test]
fn queues_mail_for_an_agent_on_another_computer_as_for_any() {
    let f = fixture(pull());
    let agent = f.to.as_str().to_owned();
    f.runtime
        .block_on(f.shared.store.run(move |store| {
            store.write(|w| {
                let sql = r#"UPDATE agent_sessions SET remote = '{"folder":"/w"}' WHERE id = ?"#;
                w.connection().execute(sql, [agent])?;
                Ok::<_, AppendError>(())
            })
        }))
        .unwrap()
        .unwrap();
    assert_eq!(f.send(None, &f.to, "k", "hi").0, 200);
    assert_eq!(f.mail(), [f.queued("hi")]);
}

pub(crate) fn push(answers: impl IntoIterator<Item = Pushed>) -> StubHarness {
    StubHarness::new(taking(Delivery::Push)).pushing(answers)
}

#[test]
fn pushes_mail_to_a_harness_that_takes_it_by_push_and_offers_it_to_no_hook() {
    let f = fixture(push([Pushed::Accepted { offline: true }]));
    let (_, sent) = f.send(None, &f.to, "k", "hello");
    let pushes = f.stub.pushes.lock().unwrap().clone();
    assert_eq!(
        (
            pushes
                .iter()
                .map(|p| (p.message_id.as_str(), p.body.as_str(), p.session.as_deref()))
                .collect::<Vec<_>>(),
            f.mail(),
        ),
        (
            vec![(
                sent["messageId"].as_str().unwrap(),
                "hello",
                Some(STUB_SESSION)
            )],
            vec![
                f.queued("hello"),
                ("mailbox.accepted".to_owned(), json!({ "offline": true })),
            ],
        )
    );
}

#[test]
fn gives_pushed_mail_up_after_three_failures_a_second_then_two_apart() {
    let failed = || Pushed::Failed {
        detail: "the server is gone".to_owned(),
    };
    let f = fixture(push([failed(), failed(), failed()]));
    f.send(None, &f.to, "k", "hello");
    let at: Vec<_> = f.stub.pushes.lock().unwrap().iter().map(|p| p.at).collect();
    let gaps: Vec<_> = at.windows(2).map(|w| w[1] - w[0]).collect();
    assert_eq!(
        (gaps, f.mail()),
        (
            vec![Duration::from_secs(1), Duration::from_secs(2)],
            vec![
                f.queued("hello"),
                (
                    "mailbox.undeliverable".to_owned(),
                    json!({ "reason": "gave_up" })
                ),
            ],
        )
    );
}

#[test]
fn leaves_pushed_mail_queued_when_the_harness_says_not_now_or_the_agent_still_starts() {
    let f = fixture(push([Pushed::NotNow]));
    f.send(None, &f.to, "k-1", "now");
    f.set_state(&f.to.clone(), "starting");
    f.send(None, &f.to, "k-2", "later");
    assert_eq!(
        (f.stub.pushes.lock().unwrap().len(), f.mail()),
        (1, vec![f.queued("now"), f.queued("later")])
    );
}

/// `GET /v1/agents/:id/messages` with `query` for the agent the path `of` names: the status and the
/// body.
fn messages_of(f: &Fixture, of: &str, query: &str) -> (u16, Value) {
    let uri = format!("/v1/agents/{of}/messages?{query}").parse().unwrap();
    let response = f.runtime.block_on(super::messages(
        State(f.shared.clone()),
        PathId(of.to_owned()),
        axum::extract::Query::try_from_uri(&uri),
    ));
    let status = response.status().as_u16();
    let bytes = f
        .runtime
        .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn serves_an_agents_messages_with_who_wrote_each_and_their_own_words() {
    let f = fixture(pull());
    f.send(None, &f.to, "k-1", "hello");
    f.send(Some(&f.peer), &f.to, "k-2", "look at this");
    f.send(Some(&f.to), &f.peer, "k-3", "thanks");
    let (status, body) = messages_of(&f, f.to.as_str(), "");
    let read: Vec<(Value, Value, Value)> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|listed| &listed["message"])
        .map(|m| (m["to"].clone(), m["sender"].clone(), m["text"].clone()))
        .collect();
    let unknown = "agent_01900000000070008000000000000009";
    assert_eq!(
        (status, read, messages_of(&f, unknown, "")),
        (
            200,
            vec![
                (json!(f.to), json!({ "kind": "human" }), json!("hello")),
                (
                    json!(f.to),
                    json!({ "kind": "agent", "agentId": f.peer }),
                    json!("look at this")
                ),
                (
                    json!(f.peer),
                    json!({ "kind": "agent", "agentId": f.to }),
                    json!("thanks")
                ),
            ],
            (
                404,
                json!({ "error": "not_found", "message": format!("no agent {unknown}") })
            )
        ),
        "the human's words, a peer's without the lines naming it, and the agent's own, newest first"
    );
}

#[test]
fn gives_an_agents_messages_forty_a_page_and_refuses_a_page_it_cant_read() {
    let f = fixture(pull());
    for n in 1..=41 {
        f.send(None, &f.to, &format!("k-{n}"), &format!("{n}"));
    }
    let said = |body: &Value| -> Vec<String> {
        let messages = body["messages"].as_array().unwrap();
        let text = |m: &Value| m["message"]["text"].as_str().unwrap().to_owned();
        messages.iter().map(text).collect()
    };
    let (_, first) = messages_of(&f, f.to.as_str(), "");
    let after = format!("before={}", first["next"]);
    let (_, second) = messages_of(&f, f.to.as_str(), &after);
    let newest: Vec<String> = (2..=41).rev().map(|n| n.to_string()).collect();
    let refused = ["before=x", "after=1"].map(|query| messages_of(&f, f.to.as_str(), query).0);
    assert_eq!(
        (said(&first), said(&second), &second["next"], refused),
        (newest, vec!["1".to_owned()], &Value::Null, [400, 400])
    );
}

#[test]
fn sends_to_an_agent_its_path_names_by_id_or_live_name_and_refuses_one_it_names_none() {
    let f = fixture(pull());
    let reader = f.shared.store.reader().unwrap();
    let name = reader.reads().sender(f.to.as_str()).unwrap().unwrap().name;
    let answer = |to: &str, key: &str| {
        let (status, body) = f.send_to(None, to, key, "hi");
        (status, body["message"].clone())
    };
    let unknown = "agent_01900000000070008000000000000009";
    assert_eq!(
        [
            answer(&name, "k-1"),
            answer(unknown, "k-2"),
            answer("nobody", "k-3"),
        ],
        [
            (200, Value::Null),
            (404, json!(format!("no agent {unknown}"))),
            (404, json!("no agent nobody by that name")),
        ]
    );
}

#[test]
fn records_mail_its_harness_took_for_an_agent_that_started_again_meanwhile_and_pushes_it_once() {
    let accepted = || Pushed::Accepted { offline: false };
    let f = fixture(push([accepted(), accepted()]));
    let open = f.stub.holding_push();
    f.send_to(None, f.to.as_str(), "k", "hello");
    // The paused clock stands still while this yields, so the deadline is the wall clock's.
    let since = std::time::Instant::now();
    let started = || !f.stub.pushes.lock().unwrap().is_empty();
    f.runtime.block_on(async {
        while !started() && since.elapsed() < DEADLINE {
            tokio::task::yield_now().await;
        }
    });
    assert!(started(), "the push never started");
    f.set_state(&f.to.clone(), "starting");
    open.send(()).unwrap();
    f.settle();
    f.set_state(&f.to.clone(), "running");
    f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
    f.settle();
    assert_eq!(
        (f.stub.pushes.lock().unwrap().len(), f.mail()),
        (
            1,
            vec![
                f.queued("hello"),
                ("mailbox.accepted".to_owned(), json!({ "offline": false })),
            ]
        )
    );
}

#[test]
fn holds_an_ended_agents_mail_and_pushes_it_oldest_first_once_it_runs_again() {
    for ended in ["exited", "lost"] {
        let accepted = || Pushed::Accepted { offline: false };
        let f = fixture(push([accepted(), accepted(), accepted()]));
        let pushed = || {
            let pushes = f.stub.pushes.lock().unwrap();
            pushes.iter().map(|p| p.body.clone()).collect::<Vec<_>>()
        };
        f.send(None, &f.to, "k-1", "before");
        f.set_state(&f.to.clone(), ended);
        f.send(None, &f.to, "k-2", "first after");
        f.send(None, &f.to, "k-3", "second after");
        let held = pushed();
        f.set_state(&f.to.clone(), "starting");
        f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
        f.settle();
        let starting = pushed();
        f.set_state(&f.to.clone(), "running");
        f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
        f.settle();
        assert_eq!(
            (held, starting, pushed()),
            (
                vec!["before".to_owned()],
                vec!["before".to_owned()],
                ["before", "first after", "second after"]
                    .map(str::to_owned)
                    .to_vec(),
            ),
            "{ended}"
        );
    }
}

#[test]
fn pushes_no_mail_held_for_an_exited_agent_as_it_closes() {
    let f = fixture(push([Pushed::Accepted { offline: false }]));
    f.set_state(&f.to.clone(), "exited");
    f.send_to(None, f.to.as_str(), "k", "hello");
    f.set_state(&f.to.clone(), "closing");
    f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
    f.settle();
    let pushes = f.stub.pushes.lock().unwrap().len();
    assert_eq!((pushes, f.mail()), (0, vec![f.queued("hello")]));
}

#[test]
fn keeps_mail_queued_whose_push_was_failing_as_its_agent_ended() {
    let failed = || Pushed::Failed {
        detail: "the server is gone".to_owned(),
    };
    let f = fixture(push([failed(), Pushed::Accepted { offline: false }]));
    let open = f.stub.holding_push();
    f.send_to(None, f.to.as_str(), "k", "hello");
    let since = std::time::Instant::now();
    let pushes = || f.stub.pushes.lock().unwrap().len();
    f.runtime.block_on(async {
        while pushes() == 0 && since.elapsed() < DEADLINE {
            tokio::task::yield_now().await;
        }
    });
    f.set_state(&f.to.clone(), "exited");
    open.send(()).unwrap();
    f.settle();
    assert_eq!((pushes(), f.mail()), (1, vec![f.queued("hello")]));
}

#[test]
fn leaves_mail_given_up_for_an_agent_that_started_again_meanwhile_queued_and_pushes_it_once_up() {
    let failed = || Pushed::Failed {
        detail: "the server is gone".to_owned(),
    };
    let f = fixture(push([
        failed(),
        failed(),
        failed(),
        Pushed::Accepted { offline: false },
    ]));
    f.send_to(None, f.to.as_str(), "k", "hello");
    let pushes = || f.stub.pushes.lock().unwrap().len();
    // The paused clock moves on only while this sleeps, so the deadline is the wall clock's.
    let since = std::time::Instant::now();
    let until_pushed = |count: usize| async move {
        while pushes() < count && since.elapsed() < DEADLINE {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(pushes(), count, "the push was never tried");
    };
    // Held is the last attempt, the one after which the push is given up.
    let open = f.runtime.block_on(async {
        until_pushed(2).await;
        let open = f.stub.holding_push();
        until_pushed(3).await;
        open
    });
    f.set_state(&f.to.clone(), "starting");
    open.send(()).unwrap();
    f.settle();
    f.set_state(&f.to.clone(), "running");
    f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
    f.settle();
    assert_eq!(
        (pushes(), f.mail()),
        (
            4,
            vec![
                f.queued("hello"),
                ("mailbox.accepted".to_owned(), json!({ "offline": false })),
            ]
        )
    );
}

#[test]
fn delivers_each_message_a_write_hands_over_until_the_daemon_stops() {
    let accepted = Pushed::Accepted { offline: false };
    let f = fixture(push([accepted.clone(), accepted]));
    let (handing, handed) = mpsc::unbounded_channel();
    let stop = CancellationToken::new();
    let mut drain = Box::pin(hand_over(f.shared.clone(), handed, stop.clone()));
    // Commit each message after the previous push finishes so only its own handover can deliver it.
    for body in ["one", "two"] {
        handing.send(f.queue_only(&f.to, body)).unwrap();
        f.runtime.block_on(async {
            assert!(
                drain
                    .as_mut()
                    .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
                    .is_pending()
            );
        });
        f.settle();
    }
    stop.cancel();
    f.runtime.block_on(drain);
    assert_eq!(f.pushed(), ["one", "two"]);
}

#[test]
fn delivers_what_was_handed_over_before_the_daemon_stopped() {
    let accepted = Pushed::Accepted { offline: false };
    let f = fixture(push([accepted.clone(), accepted]));
    let (handing, handed) = mpsc::unbounded_channel();
    for body in ["one", "two"] {
        handing.send(f.queue_only(&f.to, body)).unwrap();
    }
    let stop = CancellationToken::new();
    stop.cancel();
    f.runtime
        .block_on(hand_over(f.shared.clone(), handed, stop));
    f.settle();
    assert_eq!(f.pushed(), ["one", "two"]);
}

impl Fixture {
    /// The bodies of the mail handed to the stub to push, in order.
    pub(crate) fn pushed(&self) -> Vec<String> {
        self.stub
            .pushes
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.body.clone())
            .collect()
    }
}

#[test]
fn pushes_an_agents_queued_mail_oldest_first_once_it_is_asked_to() {
    let accepted = || Pushed::Accepted { offline: false };
    let f = fixture(push([accepted(), accepted()]));
    f.set_state(&f.to.clone(), "starting");
    f.send(None, &f.to, "k-1", "first");
    f.send(None, &f.to, "k-2", "second");
    let before = f.pushed();
    f.set_state(&f.to.clone(), "running");
    f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
    f.settle();
    assert_eq!(
        (before, f.pushed()),
        (
            Vec::<String>::new(),
            vec!["first".to_owned(), "second".to_owned()]
        )
    );
}

#[test]
fn pushes_mail_sent_while_its_agents_mail_is_pushed_once_each_in_the_order_sent() {
    let accepted = || Pushed::Accepted { offline: false };
    let f = fixture(push([accepted(), accepted(), accepted()]));
    let open = f.stub.holding_push();
    f.send_to(None, f.to.as_str(), "k-1", "first");
    // The paused clock stands still while this yields, so the deadline is the wall clock's.
    let since = std::time::Instant::now();
    let started = || !f.stub.pushes.lock().unwrap().is_empty();
    f.runtime.block_on(async {
        while !started() && since.elapsed() < DEADLINE {
            tokio::task::yield_now().await;
        }
    });
    assert!(started(), "the push never started");
    f.send_to(None, f.to.as_str(), "k-2", "second");
    f.send_to(None, f.to.as_str(), "k-3", "third");
    open.send(()).unwrap();
    f.settle();
    assert_eq!(f.pushed(), ["first", "second", "third"].map(str::to_owned));
}

#[test]
fn pushes_none_of_an_agents_later_mail_once_its_harness_cant_take_mail_now() {
    let f = fixture(push([Pushed::NotNow]));
    f.set_state(&f.to.clone(), "starting");
    f.send(None, &f.to, "k-1", "first");
    f.send(None, &f.to, "k-2", "second");
    f.set_state(&f.to.clone(), "running");
    f.runtime.block_on(async { push_queued(&f.shared, &f.to) });
    f.settle();
    assert_eq!(
        (f.pushed(), f.mail()),
        (
            vec!["first".to_owned()],
            vec![f.queued("first"), f.queued("second")]
        )
    );
}

#[test]
fn what_an_agent_says_shows_how_long_it_is_but_never_the_body() {
    let caller = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789a1").unwrap();
    let said = Said {
        caller: &caller,
        body: "export TOKEN=s3cret",
    };
    crate::redaction::hides_the_secret(&said, &["body: 19"]);
}

#[test]
fn asks_a_started_agents_harness_to_go_on_though_it_is_told_of_the_session_again_first() {
    let agent = AgentId::parse("agent_01900000000070008000000000000001").unwrap();
    let pushers = Pushers::default();
    for ask in [Ask::Taken, Ask::GoOn, Ask::Taken] {
        pushers.ask(&agent, ask);
    }
    assert_eq!(pushers.asks().get(&agent), Some(&Ask::GoOn));
}
