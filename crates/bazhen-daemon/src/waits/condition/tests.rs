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
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, body)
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

const NOTE: &str = "note_0190a7b2c3d47e8f9a0b1c2d3e4f5a6b";

const NOTES: crate::layer::Layer = crate::layer::Layer {
    owns: &["notes"],
    migrations: &[bazhen_store::Migration {
        name: "2026-12-14-notes",
        sql: "CREATE TABLE notes (id TEXT NOT NULL, state TEXT NOT NULL)",
        run: None,
    }],
    waits: &[
        crate::layer::WaitKindSpec {
            on: "note.read",
            judge: read_note,
        },
        crate::layer::WaitKindSpec {
            on: "note.shown",
            judge: show_call,
        },
        crate::layer::WaitKindSpec {
            on: "note.stuck",
            judge: stuck,
        },
        crate::layer::WaitKindSpec {
            on: "note.panics",
            judge: panics,
        },
    ],
    ..crate::layer::Layer::named("notes")
};

/// Whether a note is read: an agent may not wait on one, and a note's state says where it stands.
fn read_note(call: &crate::layer::WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    if call.caller.is_some() {
        return Err(WaitRefused::Forbidden("agents don't wait on notes"));
    }
    let Some(Value::String(id)) = call.fields.get("noteId") else {
        return Err(WaitRefused::Invalid("noteId names the note"));
    };
    let state = call
        .store
        .query_row("SELECT state FROM notes WHERE id = ?1", [id], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|_| WaitRefused::Unknown("no such note"))?;
    let (verdict, said, subject) = match state.as_str() {
        "read" => (LayerVerdict::Met, "is read", id.clone()),
        "lost" => (
            LayerVerdict::Never,
            "is lost, and can't be read now",
            id.clone(),
        ),
        "odd" => (LayerVerdict::Pending, "is odd", "not an id".to_owned()),
        _ => (LayerVerdict::Pending, "isn't read yet", id.clone()),
    };
    Ok(LayerJudged {
        verdict,
        said,
        subject: Some(subject),
        named: None,
        task: None,
    })
}

/// What `show_call` saw of each call, as Debug shows it.
static SHOWN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn show_call(call: &crate::layer::WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    SHOWN.lock().unwrap().push(format!("{call:?}"));
    Err(WaitRefused::Invalid("shown"))
}

/// How many of `stuck`'s judgements have started, and whether they may end.
static STUCK: (std::sync::Mutex<(usize, bool)>, std::sync::Condvar) =
    (std::sync::Mutex::new((0, false)), std::sync::Condvar::new());

/// A judge that blocks its thread until the test lets it go.
fn stuck(_: &crate::layer::WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    let (state, freed) = &STUCK;
    let mut state = state.lock().unwrap();
    state.0 += 1;
    while !state.1 {
        state = freed.wait(state).unwrap();
    }
    Err(WaitRefused::Invalid("stuck"))
}

/// A judge that panics with a field's value in its message, as an `unwrap` over a field would.
fn panics(call: &crate::layer::WaitCall<'_>) -> Result<LayerJudged, WaitRefused> {
    let said = call
        .fields
        .get("said")
        .and_then(Value::as_str)
        .unwrap_or_default();
    call.fields.get("missing").expect(said);
    Err(WaitRefused::Invalid("unpanicked"))
}

/// Lets every `stuck` judgement end.
fn free_the_stuck() {
    let (state, freed) = &STUCK;
    state.lock().unwrap().1 = true;
    freed.notify_all();
}

/// The fixture, its store opened with the notes layer and its waits judged.
fn notes_fixture() -> Fixture {
    let mut f = crate::mail::tests::fixture_on(pull(), &[NOTES.segment()]);
    let kinds = crate::layer::wait_kinds(&f.shared.store, &[NOTES]).unwrap();
    f.shared = f.shared.clone().with_layer_waits(kinds);
    f
}

/// Sets the note `NOTE`'s state, in a commit that adds an event.
async fn note(shared: &Shared, state: &'static str) {
    let owner = shared.store.owner("notes").unwrap();
    shared
        .store
        .run(move |store| {
            store.write(|w| {
                let notes = w.gated(owner);
                notes.execute("DELETE FROM notes WHERE id = ?1", [NOTE])?;
                notes.execute(
                    "INSERT INTO notes (id, state) VALUES (?1, ?2)",
                    (NOTE, state),
                )?;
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

fn on_note(fields: &Value, timeout_ms: u64) -> Value {
    let mut condition = json!({ "on": "note.read" });
    condition
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    json!({ "condition": condition, "timeoutMs": timeout_ms })
}

#[test]
fn judges_a_wait_on_a_layer_s_kind_as_its_judge_says_after_the_subject_s_id_and_nothing_else() {
    let f = notes_fixture();
    crate::testing::runtime().block_on(async {
        note(&f.shared, "new").await;
        let now = wait(
            f.shared.clone(),
            None,
            on_note(&json!({ "noteId": NOTE }), 0),
        )
        .await;
        let mut waiting = tokio::task::JoinSet::new();
        waiting.spawn(wait(
            f.shared.clone(),
            None,
            on_note(&json!({ "noteId": NOTE }), 60_000),
        ));
        holding(&f.shared.waits, 1).await;
        note(&f.shared, "read").await;
        let answer = tokio::time::timeout(DEADLINE, waiting.join_next())
            .await
            .expect("still waiting once the note was read")
            .unwrap()
            .unwrap();
        let keys: Vec<&str> = answer
            .1
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            (said(&now), said(&answer), keys),
            (
                (200, "pending", format!("{NOTE}: isn't read yet").as_str()),
                (200, "met", format!("{NOTE}: is read").as_str()),
                vec!["said", "verdict"],
            )
        );
    });
}

#[test]
fn refuses_a_wait_its_layer_s_judge_refuses_one_on_a_kind_no_layer_serves_and_a_subject_not_an_id()
{
    let f = notes_fixture();
    let agent = Some(f.to.clone());
    crate::testing::runtime().block_on(async {
        let noted = json!({ "noteId": NOTE });
        let unknown = wait(f.shared.clone(), None, on_note(&noted, 60_000)).await;
        let mut resumed = on_note(&noted, 60_000);
        resumed["resumed"] = json!(true);
        let resumed = wait(f.shared.clone(), None, resumed).await;
        let by_agent = wait(f.shared.clone(), agent, on_note(&noted, 0)).await;
        let invalid = wait(f.shared.clone(), None, on_note(&json!({ "id": NOTE }), 0)).await;
        let unserved = json!({ "condition": { "on": "note.lost" }, "timeoutMs": 0 });
        let unserved = wait(f.shared.clone(), None, unserved).await;
        note(&f.shared, "lost").await;
        let lost = wait(f.shared.clone(), None, on_note(&noted, 0)).await;
        note(&f.shared, "odd").await;
        let odd = wait(f.shared.clone(), None, on_note(&noted, 0)).await;
        assert_eq!(
            [
                said(&unknown),
                said(&resumed),
                said(&by_agent),
                said(&invalid),
                said(&unserved),
                said(&lost),
            ],
            [
                (404, "", "note.read: no such note"),
                (200, "never", "note.read: no such note"),
                (403, "", "note.read: agents don't wait on notes"),
                (400, "", "note.read: noteId names the note"),
                (400, "", "no layer serves a wait on note.lost"),
                (
                    200,
                    "never",
                    format!("{NOTE}: is lost, and can't be read now").as_str()
                ),
            ]
        );
        assert_eq!(odd, (500, json!("Internal Server Error")));
    });
}

#[test]
fn shows_a_layer_s_judge_how_many_fields_a_wait_holds_but_never_a_field() {
    let f = notes_fixture();
    crate::testing::runtime().block_on(async {
        let shown = json!({
            "condition": { "on": "note.shown", "said": "a secret", "noteId": NOTE },
            "timeoutMs": 0
        });
        assert_eq!(said(&wait(f.shared.clone(), None, shown).await).0, 400);
    });
    assert_eq!(
        *SHOWN.lock().unwrap(),
        ["WaitCall { fields: 2, caller: None, resumed: false, first: true, .. }"]
    );
}

#[test]
fn judges_a_layer_s_waits_on_a_lane_of_their_own_so_a_stuck_judge_holds_up_no_core_wait() {
    let f = notes_fixture();
    let started = || STUCK.0.lock().unwrap().0;
    crate::testing::runtime().block_on(async {
        let mut stuck = tokio::task::JoinSet::new();
        for _ in 0..=crate::layer::LAYER_JUDGES {
            let body = json!({ "condition": { "on": "note.stuck" }, "timeoutMs": 0 });
            stuck.spawn(wait(f.shared.clone(), None, body));
        }
        tokio::time::timeout(DEADLINE, async {
            while started() < crate::layer::LAYER_JUDGES {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the lane never filled");
        let core = tokio::time::timeout(
            DEADLINE,
            wait(f.shared.clone(), None, on_agent(f.to.as_str(), "ended", 0)),
        )
        .await
        .expect("a core wait waited on the layers' lane");
        let waiting = started();
        free_the_stuck();
        let ended = tokio::time::timeout(DEADLINE, stuck.join_all())
            .await
            .expect("the stuck waits never ended");
        assert_eq!(
            (
                core.0,
                waiting,
                ended.iter().map(|a| a.0).collect::<Vec<_>>()
            ),
            (
                200,
                crate::layer::LAYER_JUDGES,
                vec![400; crate::layer::LAYER_JUDGES + 1]
            )
        );
    });
}

#[test]
fn judges_open_waits_on_a_layer_s_kind_through_readers_kept_not_one_opened_each_commit() {
    let f = notes_fixture();
    let opened = || f.shared.layer_waits.opened.load(Ordering::Relaxed);
    crate::testing::runtime().block_on(async {
        note(&f.shared, "new").await;
        let mut waiting = tokio::task::JoinSet::new();
        for open in 1..=8 {
            waiting.spawn(wait(
                f.shared.clone(),
                None,
                on_note(&json!({ "noteId": NOTE }), 60_000),
            ));
            holding(&f.shared.waits, open).await;
        }
        for _ in 0..5 {
            note(&f.shared, "new").await;
        }
        note(&f.shared, "read").await;
        let answered = tokio::time::timeout(DEADLINE, waiting.join_all())
            .await
            .expect("still waiting once the note was read");
        let verdicts: Vec<&str> = answered.iter().map(|answer| said(answer).1).collect();
        assert_eq!(verdicts, ["met"; 8]);
        assert!(
            opened() <= crate::layer::LAYER_JUDGES,
            "{} readers opened for judgements at most {} at once",
            opened(),
            crate::layer::LAYER_JUDGES
        );
    });
}

/// A judge's refusal may be a read failing, so the reader it read through isn't kept.
#[test]
fn opens_a_reader_afresh_after_a_layer_s_judge_refuses_a_wait() {
    let f = notes_fixture();
    let opened = || f.shared.layer_waits.opened.load(Ordering::Relaxed);
    let answers = crate::testing::runtime().block_on(async {
        let mut answers = Vec::new();
        for _ in 0..2 {
            answers.push(wait(f.shared.clone(), None, on_note(&json!({}), 0)).await.0);
        }
        answers
    });
    assert_eq!((answers, opened()), (vec![400, 400], 2));
}

#[test]
fn fails_a_wait_whose_layer_s_judge_panics_logging_its_kind_and_none_of_the_panic_s_message() {
    let f = notes_fixture();
    let said = crate::shells::tests::Said::default();
    let _logging = said.logging();
    let answer = crate::testing::runtime().block_on(async {
        let body =
            json!({ "condition": { "on": "note.panics", "said": "s3cret" }, "timeoutMs": 0 });
        wait(f.shared.clone(), None, body).await
    });
    let logged = said.text();
    assert_eq!(
        (
            answer,
            logged.contains("layer wait note.panics's judge panicked"),
            logged.contains("s3cret")
        ),
        ((500, json!("Internal Server Error")), true, false)
    );
}

#[test]
fn names_a_layer_s_judge_in_the_log_once_it_runs_past_its_time_while_it_still_runs() {
    let f = notes_fixture();
    let said = crate::shells::tests::Said::default();
    let _logging = said.logging();
    let warned = "bazhen: layer wait note.stuck's judge has run past 50 ms";
    crate::testing::runtime().block_on(async {
        let mut stuck = tokio::task::JoinSet::new();
        let body = json!({ "condition": { "on": "note.stuck" }, "timeoutMs": 0 });
        stuck.spawn(wait(f.shared.clone(), None, body));
        // Well past the 50 ms it warns at, and well inside falsify's least limit.
        let named = tokio::time::timeout(Duration::from_secs(2), async {
            while said.times(warned) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        let running = stuck.len();
        free_the_stuck();
        let ended = tokio::time::timeout(DEADLINE, stuck.join_all())
            .await
            .expect("the stuck wait never ended");
        assert_eq!(
            (named.is_ok(), running, ended.len(), said.times(warned)),
            (true, 1, 1, 1)
        );
    });
}
