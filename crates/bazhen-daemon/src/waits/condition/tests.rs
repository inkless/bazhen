use std::sync::atomic::Ordering;

use bazhen_store::AppendError;
use serde_json::{Value, json};

use super::*;
use crate::mail::tests::{Fixture, fixture, pull};

/// How long a test waits for what it waits on before it fails.
const DEADLINE: Duration = Duration::from_secs(10);

const NOBODY: &str = "agent_01900000000070008000000000000099";

/// The route's answer to `body`, on the socket, as `caller`.
async fn wait(shared: Shared, caller: Option<AgentId>, body: Value) -> (u16, Value) {
    let response = super::wait(
        State(shared),
        Extension(On::Socket),
        Some(Extension(Caller(caller))),
        None,
        None,
        Bytes::from(body.to_string()),
    )
    .await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

fn on_agent(agent: &str, until: &str, timeout_ms: u64) -> Value {
    json!({ "condition": { "on": "agent", "agentId": agent, "until": until }, "timeoutMs": timeout_ms })
}

/// Runs `sql` with `params` in a commit that adds an event, as every change of state does.
async fn commit(shared: &Shared, sql: &'static str, params: (String, String)) {
    shared
        .store
        .run(move |store| {
            store.write(|w| {
                w.connection().execute(sql, (&params.0, &params.1))?;
                w.connection().execute(
                    "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                       SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}'
                       FROM host",
                    (),
                )?;
                Ok::<_, AppendError>(())
            })
        })
        .await
        .unwrap()
        .unwrap();
}

/// Sets `agent`'s state as its row records it.
async fn set_state(shared: &Shared, agent: &AgentId, state: &'static str) {
    let sql = "UPDATE agent_sessions SET state = ? WHERE id = ?";
    commit(shared, sql, (state.to_owned(), agent.as_str().to_owned())).await;
}

/// Records a running shell named `name` with no runtime or locator behind it, so no pid.
async fn add_shell(shared: &Shared, id: &str, name: &str) {
    let sql = "INSERT INTO terminals (id, host_id, state, generation, kind, name, cwd,
                 environment_id, created_event_id, updated_event_id)
               SELECT ?1, h.id, 'running', 0, 'shell', ?2, '/w',
                 (SELECT environment_id FROM agent_sessions LIMIT 1), e.id, e.id
               FROM host h, (SELECT max(id) AS id FROM events) e";
    commit(shared, sql, (id.to_owned(), name.to_owned())).await;
}

/// `agent` as the owner's `/v1/state` names it: its name and its id.
fn label(f: &Fixture, agent: &AgentId) -> String {
    let reader = f.shared.store.reader().unwrap();
    let view = Snapshotter::of(&f.shared).take(reader.reads()).unwrap();
    let name = &view.agents.iter().find(|a| &a.id == agent).unwrap().name;
    format!("{name} ({agent})")
}

/// Waits until the waits hold `want` places on the socket.
async fn holding(waits: &Waits, want: usize) {
    tokio::time::timeout(DEADLINE, async {
        while waits.0.held.lock().unwrap().socket != want {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the waits never took their places");
}

fn said(answer: &(u16, Value)) -> (u16, &str, &str) {
    (
        answer.0,
        answer.1["verdict"].as_str().unwrap_or_default(),
        answer.1["said"]
            .as_str()
            .or_else(|| answer.1["message"].as_str())
            .unwrap_or_default(),
    )
}

#[test]
fn answers_a_wait_on_an_agent_once_a_commit_ends_it_and_refuses_one_the_caller_cant_read() {
    let f = fixture(pull());
    let to = label(&f, &f.to);
    crate::testing::runtime().block_on(async {
        let now = wait(f.shared.clone(), None, on_agent(f.to.as_str(), "ended", 0)).await;
        let unknown = wait(f.shared.clone(), None, on_agent(NOBODY, "running", 60_000)).await;
        let mut resumed = on_agent(NOBODY, "running", 60_000);
        resumed["resumed"] = json!(true);
        let resumed = wait(f.shared.clone(), None, resumed).await;
        assert_eq!(
            [said(&now), said(&unknown), said(&resumed)],
            [
                (200, "pending", format!("{to} is running").as_str()),
                (404, "", format!("no agent {NOBODY}").as_str()),
                (
                    200,
                    "never",
                    format!("{NOBODY} is gone, and can't be running now").as_str()
                ),
            ]
        );
        let mut waiting = tokio::task::JoinSet::new();
        waiting.spawn(wait(
            f.shared.clone(),
            None,
            on_agent(f.to.as_str(), "ended", 60_000),
        ));
        holding(&f.shared.waits, 1).await;
        set_state(&f.shared, &f.peer, "closed").await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            waiting.try_join_next().is_none(),
            "answered on another agent's commit"
        );
        set_state(&f.shared, &f.to, "closed").await;
        let answer = tokio::time::timeout(DEADLINE, waiting.join_next())
            .await
            .expect("still waiting once the agent closed")
            .unwrap()
            .unwrap();
        assert_eq!(
            said(&answer),
            (200, "met", format!("{to} is closed").as_str())
        );
        assert_eq!(answer.1["agent"]["id"], json!(f.to));
    });
    assert_eq!(f.shared.waits.0.held.lock().unwrap().socket, 0);
}

#[test]
fn refuses_a_reply_wait_by_anyone_but_the_agent_that_sent_it_and_answers_once_the_recipient_ends() {
    let f = fixture(pull());
    let (status, sent) = f.send(Some(&f.peer), &f.to, "key-1", "hi");
    assert_eq!(status, 200);
    let message = sent["messageId"].as_str().unwrap().to_owned();
    let (status, humans) = f.send(None, &f.to, "key-2", "hello");
    assert_eq!(status, 200);
    let humans = humans["messageId"].as_str().unwrap().to_owned();
    let to = label(&f, &f.to);
    let on_reply =
        |id: &str| json!({ "condition": { "on": "reply", "messageId": id }, "timeoutMs": 60_000 });
    let unsent = "msg_01900000000070008000000000000099";
    crate::testing::runtime().block_on(async {
        let mut refused = Vec::new();
        for caller in [None, Some(f.to.clone())] {
            refused.push(wait(f.shared.clone(), caller, on_reply(&message)).await);
        }
        refused.push(wait(f.shared.clone(), None, on_reply(&humans)).await);
        refused.push(wait(f.shared.clone(), Some(f.peer.clone()), on_reply(unsent)).await);
        let not_sender = format!("only the agent that sent {message} may wait for its reply");
        let not_an_agent = format!("only the agent that sent {humans} may wait for its reply");
        assert_eq!(
            refused.iter().map(said).collect::<Vec<_>>(),
            [
                (403, "", not_sender.as_str()),
                (403, "", not_sender.as_str()),
                (403, "", not_an_agent.as_str()),
                (404, "", format!("no message {unsent}").as_str()),
            ]
        );
        let mut waiting = tokio::task::JoinSet::new();
        waiting.spawn(wait(
            f.shared.clone(),
            Some(f.peer.clone()),
            on_reply(&message),
        ));
        holding(&f.shared.waits, 1).await;
        set_state(&f.shared, &f.to, "closed").await;
        let answer = tokio::time::timeout(DEADLINE, waiting.join_next())
            .await
            .expect("still waiting once the recipient closed")
            .unwrap()
            .unwrap();
        assert_eq!(
            said(&answer),
            (
                200,
                "never",
                format!("{to} is closed, and can't reply now").as_str()
            )
        );
    });
}

#[test]
fn reads_the_snapshot_and_every_watched_target_once_a_commit_however_many_waits_it_wakes() {
    let f = fixture(pull());
    let (status, sent) = f.send(Some(&f.peer), &f.to, "key-1", "hi");
    assert_eq!(status, 200);
    let message = sent["messageId"].as_str().unwrap().to_owned();
    let reads = || f.shared.waits.0.reads.load(Ordering::Relaxed);
    crate::testing::runtime().block_on(async {
        let mut ending = tokio::task::JoinSet::new();
        let mut open = tokio::task::JoinSet::new();
        for _ in 0..3 {
            ending.spawn(wait(
                f.shared.clone(),
                None,
                on_agent(f.to.as_str(), "exited", 60_000),
            ));
            open.spawn(wait(
                f.shared.clone(),
                None,
                on_agent(f.peer.as_str(), "idle", 60_000),
            ));
            open.spawn(wait(
                f.shared.clone(),
                Some(f.peer.clone()),
                json!({ "condition": { "on": "reply", "messageId": message }, "timeoutMs": 60_000 }),
            ));
        }
        holding(&f.shared.waits, 9).await;
        assert_eq!(f.shared.waits.0.targets.lock().unwrap().len(), 2);
        let before = reads();
        set_state(&f.shared, &f.to, "exited").await;
        let answered = tokio::time::timeout(DEADLINE, ending.join_all())
            .await
            .expect("still waiting once the agent exited");
        assert!(answered.iter().all(|answer| said(answer).1 == "met"));
        holding(&f.shared.waits, 6).await;
        assert_eq!(reads() - before, 1, "reads for the one commit");
        open.abort_all();
        while open.join_next().await.is_some() {}
    });
    assert_eq!(f.shared.waits.0.held.lock().unwrap().socket, 0);
    assert!(f.shared.waits.0.targets.lock().unwrap().is_empty());
    assert!(
        f.shared.waits.0.seen.try_lock().unwrap().view.is_none(),
        "the shared read kept once no wait is open"
    );
}

#[test]
fn answers_a_wait_on_a_shell_that_leaves_the_state_mid_wait_as_gone() {
    let f = fixture(pull());
    let shell = "term_01900000000070008000000000000042";
    crate::testing::runtime().block_on(async {
        add_shell(&f.shared, shell, "build").await;
        let on_shell =
            json!({ "condition": { "on": "shell", "shellId": shell, "until": "ended" }, "timeoutMs": 60_000 });
        let mut waiting = tokio::task::JoinSet::new();
        waiting.spawn(wait(f.shared.clone(), None, on_shell));
        holding(&f.shared.waits, 1).await;
        let sql = "UPDATE terminals SET state = ?1 WHERE id = ?2";
        commit(&f.shared, sql, ("closed".to_owned(), shell.to_owned())).await;
        let answer = tokio::time::timeout(DEADLINE, waiting.join_next())
            .await
            .expect("still waiting once the shell closed")
            .unwrap()
            .unwrap();
        assert_eq!(said(&answer), (200, "met", format!("{shell} is gone").as_str()));
    });
}

#[test]
fn reads_a_target_a_wait_watches_only_after_its_commits_read_alone_and_keeps_it() {
    let f = fixture(pull());
    let (status, sent) = f.send(Some(&f.peer), &f.to, "key-1", "hi");
    assert_eq!(status, 200);
    let message = MessageId::parse(sent["messageId"].as_str().unwrap()).unwrap();
    let reads = || f.shared.waits.0.reads.load(Ordering::Relaxed);
    let target = Target::Reply(message);
    crate::testing::runtime().block_on(async {
        f.shared.waits.seen(&f.shared, None).await.unwrap();
        let before = reads();
        let (_, late) = f.shared.waits.seen(&f.shared, Some(&target)).await.unwrap();
        let (_, again) = f.shared.waits.seen(&f.shared, Some(&target)).await.unwrap();
        assert!(
            matches!(
                (&late, &again),
                (Some(Found::Sent(Some(_))), Some(Found::Sent(Some(_))))
            ),
            "{late:?} {again:?}"
        );
        assert_eq!(reads() - before, 1, "reads for the late target");
    });
}

#[test]
fn answers_a_wait_of_no_time_from_a_caller_at_its_cap() {
    let f = fixture(pull());
    let mut slots = Vec::new();
    while let Ok(slot) = f.shared.waits.enter(On::Socket, Waiter::Owner) {
        slots.push(slot);
    }
    crate::testing::runtime().block_on(async {
        let now = wait(f.shared.clone(), None, on_agent(f.to.as_str(), "ended", 0)).await;
        let held = wait(
            f.shared.clone(),
            None,
            on_agent(f.to.as_str(), "ended", 60_000),
        )
        .await;
        assert_eq!((said(&now).0, said(&now).1, held.0), (200, "pending", 429));
    });
    drop(slots);
}

#[test]
fn reads_the_roles_for_a_waits_first_snapshot_off_the_routes_thread() {
    let f = fixture(pull());
    f.roles_read_on();
    let answer = f.runtime.block_on(wait(
        f.shared.clone(),
        None,
        on_agent(f.to.as_str(), "ended", 0),
    ));
    let read_on = f.roles_read_on();
    assert_eq!(said(&answer).1, "pending");
    assert!(!read_on.is_empty(), "the wait read no roles");
    assert!(
        !read_on.contains(&std::thread::current().id()),
        "the wait read the roles on the route's thread"
    );
}
