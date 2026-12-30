//! Approvals and questions: an item opened by the call it is about, the hook held for the human's
//! answer, and each path that ends it ending it once.

use std::task::{Context, Waker};
use std::time::Instant;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::*;
use crate::callers::Caller;
use crate::in_force::InForce;
use crate::routes::{PathId, Reason};
use crate::testing::paused;

mod approver;
mod unanswered;

/// Past how long a permission request is held for the inbox.
const PAST_THE_HOLD: Duration = Duration::from_secs(20 * 24 * 60 * 60 + 1);

impl Fixture {
    /// Has each request that comes from now on refused once the human was asked for `minutes`.
    fn deny_after(&self, minutes: impl Into<Option<u64>>) {
        self.shared.live.replace(InForce {
            deny_after: minutes.into().map(Duration::from_mins),
            ..InForce::default()
        });
    }

    /// Has the agent's screen wait for an answer to the requests `ids`, and to no other.
    async fn asks_on_screen(&self, ids: &[&str]) {
        let all = ids.iter().map(|id| {
            let key = ToolKey {
                key: (*id).to_owned(),
                caller: None,
                prompt_id: None,
            };
            (key, format!("asks {id}"))
        });
        let fact = Observed::AskedOnScreen(all.collect());
        let of = (&fact, Some("session-1"), None);
        let mut held = None;
        let hooks = &self.shared.hooks;
        let applied = hooks.requests(&self.shared, &self.agent, of, &mut held);
        applied.await.unwrap();
    }

    /// Sets the agent's state as its row records it, as a close would, from a test's runtime.
    async fn set_state_now(&self, state: &'static str) {
        let agent = self.agent.clone();
        write(&self.shared.store, move |w| {
            w.connection().execute(
                "UPDATE agent_sessions SET state = ? WHERE id = ?",
                (state, agent.as_str()),
            )?;
            Ok(())
        })
        .await
        .unwrap();
    }

    /// The agent's terminal's process ends, which nothing here records.
    fn its_process_ends(&self) {
        self.fake.exit(&self.its_terminal());
    }

    /// Whether the agent's terminal's process runs can't be read from now on.
    fn its_process_is_unreadable(&self) {
        let id = self.its_terminal();
        self.fake.set(|state| state.unreadable = [id].into());
    }

    fn its_terminal(&self) -> String {
        let state = self.fake.state.lock().unwrap();
        state.running.keys().next().unwrap().clone()
    }
}

/// What an agent on another computer asks is answered there, so each stays open for as long as its
/// screen asks it, and no longer.
#[test]
fn opens_what_only_the_screen_can_answer_once_and_closes_it_when_that_asks_no_more() {
    let f = fixture();
    let asked = |ids: &[&str]| {
        runtime().block_on(f.asks_on_screen(ids));
        let reader = f.shared.store.reader().unwrap();
        let open = reader.reads().open_attention(f.agent.as_str()).unwrap();
        let open = open.into_iter().map(|item| {
            let answerable = f.shared.hooks.approvals.held(&item.id);
            (item.kind, answerable)
        });
        open.collect::<Vec<_>>()
    };
    let one = || (AttentionKind::Question, false);
    assert_eq!(asked(&["a"]), [one()]);
    assert_eq!(asked(&["a", "b"]), [one(), one()]);
    assert_eq!(asked(&["b"]), [one()]);
    assert_eq!(asked(&[]), []);
    let opened = f.of("attention.opened");
    let summaries: Vec<_> = opened.iter().map(|item| &item["summary"]).collect();
    assert_eq!(summaries, ["asks a", "asks b"]);
    let why = f.of("attention.closed");
    assert_eq!(
        why.iter()
            .map(|closed| &closed["reason"])
            .collect::<Vec<_>>(),
        ["answered_in_tui", "answered_in_tui"]
    );
}

/// Polls until `done`, or for as long as the deadline on the wall clock allows: a paused clock
/// would run a timer's deadline out while the writer's thread works. Whether it was done.
async fn until(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > DEADLINE {
            return false;
        }
        tokio::time::sleep(POLL).await;
    }
    true
}

/// A call to run `command`, by the agent itself or the subagent `by`.
fn call(command: &str, by: Option<&str>) -> Value {
    let mut call = json!({
        "session_id": "session-1", "tool_name": "Bash", "tool_input": { "command": command },
    });
    if let Some(by) = by {
        call["agent_id"] = json!(by);
    }
    call
}

fn event(mut payload: Value, name: &str, use_id: Option<&str>) -> Value {
    payload["hook_event_name"] = json!(name);
    if let Some(use_id) = use_id {
        payload["tool_use_id"] = json!(use_id);
    }
    payload
}

/// A question the TUI asks, about the call `AskUserQuestion` with `asked`.
fn question(asked: &str) -> Value {
    json!({
        "session_id": "session-1", "tool_name": "AskUserQuestion",
        "tool_input": { "questions": [{ "question": asked }] },
    })
}

/// The hook `event` with `payload`, from the agent's TUI.
async fn posted(f: &Fixture, name: &str, payload: &Value) -> Response {
    let hook = f.request(HOOK_PROTOCOL_VERSION, name, payload);
    taken(
        &f.shared,
        hook,
        None,
        Some(its_tui()),
        Connection::default(),
        Instant::now(),
    )
    .await
}

/// Each open item of the agent, oldest first.
fn open_items(f: &Fixture) -> Vec<AttentionId> {
    let reader = f.shared.store.reader().unwrap();
    let open = reader.reads().open_attention(f.agent.as_str()).unwrap();
    open.into_iter().map(|item| item.id).collect()
}

/// Asks the permission request `payload` on a task of its own, answering its hook once the item it
/// opened is held; a request neither held nor answered by the deadline fails the test.
async fn asked(f: &Fixture, payload: Value) -> (JoinHandle<Response>, AttentionId) {
    let before = open_items(f);
    let (shared, hook) = (
        f.shared.clone(),
        f.request(HOOK_PROTOCOL_VERSION, "PermissionRequest", &payload),
    );
    let held = TaskTracker::new().spawn(async move {
        taken(
            &shared,
            hook,
            None,
            Some(its_tui()),
            Connection::default(),
            Instant::now(),
        )
        .await
    });
    let approvals = Arc::clone(&f.shared.hooks.approvals);
    let mut id = None;
    let found = until(|| {
        let new = open_items(f).into_iter().find(|id| !before.contains(id));
        id = new.filter(|id| approvals.held(id));
        id.is_some()
    })
    .await;
    assert!(
        found,
        "the request was neither held nor answered by the deadline"
    );
    (held, id.unwrap())
}

/// The exit code and stdout a hook's reply gives, or none by the deadline.
async fn reply(held: JoinHandle<Response>) -> Option<(String, String)> {
    if !until(|| held.is_finished()).await {
        held.abort();
        return None;
    }
    let response = held.await.ok()?;
    let exit = response.headers().get("bazhen-exit-code")?.to_str().ok()?;
    let exit = exit.to_owned();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .ok()?;
    Some((exit, String::from_utf8_lossy(&body).into_owned()))
}

/// The behavior a hook's stdout gives the permission request, or none for a quiet one.
fn behavior(reply: Option<(String, String)>) -> Option<String> {
    let (_, stdout) = reply?;
    let said: Value = serde_json::from_str(&stdout).ok()?;
    said["hookSpecificOutput"]["decision"]["behavior"]
        .as_str()
        .map(str::to_owned)
}

/// The human's answer to `id` over HTTP: its status and body.
async fn answered(f: &Fixture, id: &str, key: &str, decision: &str) -> (u16, Value) {
    answered_by(f, id, key, decision, crate::testing::caller(None)).await
}

async fn answered_by(
    f: &Fixture,
    id: &str,
    key: &str,
    decision: &str,
    caller: Caller,
) -> (u16, Value) {
    let body = json!({ "idempotencyKey": key, "decision": decision });
    answered_with(f, id, &body, caller).await
}

/// The answer to `id` that `body` gives, by `caller`: its status and body.
async fn answered_with(f: &Fixture, id: &str, body: &Value, caller: Caller) -> (u16, Value) {
    let response = crate::attention::answer(
        State(f.shared.for_agents.clone()),
        PathId(id.to_owned()),
        Extension(caller),
        Bytes::from(body.to_string()),
    )
    .await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Runs nothing on the writer, which comes after all queued before it.
async fn flushed(f: &Fixture) {
    f.shared.store.run(|_| ()).await.unwrap();
}

/// A job queued on the writer now, after all queued before it, that holds the writer until it is
/// let go: what says the writer has reached it, and what lets it go, sent to or dropped.
fn writer_held(
    f: &Fixture,
) -> (
    tokio::sync::oneshot::Receiver<()>,
    std::sync::mpsc::Sender<()>,
) {
    let (reached, at) = tokio::sync::oneshot::channel();
    let (go, waits) = std::sync::mpsc::channel::<()>();
    f.shared
        .store
        .queue(move |_| {
            let _ = reached.send(());
            let _ = waits.recv();
        })
        .unwrap();
    (at, go)
}

/// An approval's item holds its hook from the job that opens it: no reader sees it open with
/// nothing to answer, and the human's answer reaches the hook.
#[test]
fn holds_an_approvals_hook_as_its_item_opens() {
    let f = fixture();
    let (unheld, allowed) = runtime().block_on(async {
        let (shared, hook) = (
            f.shared.clone(),
            f.request(
                HOOK_PROTOCOL_VERSION,
                "PermissionRequest",
                &event(call("ls", None), "PermissionRequest", None),
            ),
        );
        let held = TaskTracker::new().spawn(async move {
            taken(
                &shared,
                hook,
                None,
                Some(its_tui()),
                Connection::default(),
                Instant::now(),
            )
            .await
        });
        let approvals = &f.shared.hooks.approvals;
        let unheld = crate::testing::seen_unheld(&f.shared.store, approvals, &f.agent, || {
            open_items(&f).iter().any(|id| approvals.held(id))
        })
        .await;
        let id = open_items(&f).remove(0);
        answered(&f, id.as_str(), "k", "allow").await;
        (unheld, behavior(reply(held).await))
    });
    assert_eq!((unheld, allowed), (vec![], Some("allow".to_owned())));
}

/// The reason goes to the hook alone: what the daemon keeps says that it was given, and no file of
/// its store holds the words, the kept request of its key included.
#[test]
fn gives_a_held_hook_the_reason_of_a_denial_once_per_key_and_keeps_none_of_its_words() {
    let f = fixture();
    let because =
        |reason: &str| json!({ "idempotencyKey": "k", "decision": "deny", "reason": reason });
    let (first, replay, other, without, said) = runtime().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let human = || crate::testing::caller(None);
        let first = answered_with(&f, id.as_str(), &because("s3cret branch"), human()).await;
        let (_, stdout) = reply(held).await.unwrap();
        let replay = answered_with(&f, id.as_str(), &because("s3cret branch"), human()).await;
        let other = answered_with(&f, id.as_str(), &because("another"), human())
            .await
            .0;
        let without = answered(&f, id.as_str(), "k", "deny").await.0;
        flushed(&f).await;
        (
            first,
            replay,
            other,
            without,
            serde_json::from_str::<Value>(&stdout).unwrap(),
        )
    });
    let given: Vec<Value> = f
        .since_launch()
        .into_iter()
        .filter(|(kind, _)| kind == "attention.answered")
        .map(|(_, payload)| payload)
        .collect();
    let holding: Vec<String> = std::fs::read_dir(f.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .filter(|path| {
            let bytes = std::fs::read(path).unwrap();
            bytes.windows(6).any(|window| window == b"s3cret")
        })
        .map(|path| path.display().to_string())
        .collect();
    assert_eq!(
        (
            first.0,
            first.1["reasonGiven"].clone(),
            replay == first,
            other,
            without,
            said["hookSpecificOutput"]["decision"]["message"].clone(),
            given,
            holding,
        ),
        (
            200,
            json!(true),
            true,
            409,
            409,
            json!("s3cret branch"),
            vec![json!({ "decision": "deny", "reasonGiven": true })],
            Vec::new(),
        )
    );
}

#[test]
fn answers_a_held_approval_with_the_humans_decision_once_per_key() {
    let f = fixture();
    let (first, second, replay, other, allowed, denied) = runtime().block_on(async {
        posted(
            &f,
            "PreToolUse",
            &event(call("ls", None), "PreToolUse", Some("toolu_1")),
        )
        .await;
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let first = answered(&f, id.as_str(), "k", "allow").await;
        let allowed = behavior(reply(held).await);
        let replay = answered(&f, id.as_str(), "k", "allow").await;
        let other = answered(&f, id.as_str(), "k", "deny").await.0;
        let (held, next) = asked(&f, event(call("rm", None), "PermissionRequest", None)).await;
        let second = answered(&f, next.as_str(), "k2", "deny").await.0;
        let denied = behavior(reply(held).await);
        (first, second, replay, other, allowed, denied)
    });
    let answers: Vec<(String, Value)> = f
        .since_launch()
        .into_iter()
        .filter(|(kind, _)| kind == "attention.answered" || kind == "attention.opened")
        .map(|(kind, payload)| {
            let said = if kind == "attention.opened" {
                payload["toolUseId"].clone()
            } else {
                payload["decision"].clone()
            };
            (kind, said)
        })
        .collect();
    let actor: Vec<String> = {
        let reader = f.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .into_iter()
            .filter(|e| e.kind == "attention.answered")
            .map(|e| e.actor)
            .collect()
    };
    assert_eq!(
        (
            first.0,
            replay == first,
            other,
            second,
            allowed,
            denied,
            answers,
            actor,
            open_items(&f)
        ),
        (
            200,
            true,
            409,
            200,
            Some("allow".to_owned()),
            Some("deny".to_owned()),
            vec![
                ("attention.opened".to_owned(), json!("toolu_1")),
                ("attention.answered".to_owned(), json!("allow")),
                ("attention.opened".to_owned(), Value::Null),
                ("attention.answered".to_owned(), json!("deny")),
            ],
            vec!["user".to_owned(), "user".to_owned()],
            vec![]
        )
    );
}

#[test]
fn leaves_an_approval_whose_wait_ran_out_open_to_the_tui_and_answers_its_hook_quiet() {
    let f = fixture();
    let (id, reply_of_hook, still, late, left, settled) = paused().block_on(async {
        let started = event(call("ls", None), "PreToolUse", Some("toolu_1"));
        posted(&f, "PreToolUse", &started).await;
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        tokio::time::sleep(PAST_THE_HOLD).await;
        let reply_of_hook = reply(held).await;
        let still = (open_items(&f), f.shared.hooks.approvals.held(&id));
        let late = answered(&f, id.as_str(), "k", "allow").await.0;
        let left = reasons(&f);
        let ran = event(call("ls", None), "PostToolUse", Some("toolu_1"));
        posted(&f, "PostToolUse", &ran).await;
        flushed(&f).await;
        let settled = (open_items(&f), reasons(&f));
        (id, reply_of_hook, still, late, left, settled)
    });
    assert_eq!(
        (reply_of_hook, still, late, left, settled),
        (
            Some(("0".to_owned(), String::new())),
            (vec![id], false),
            409,
            vec![],
            (vec![], vec!["answered_in_tui".to_owned()])
        )
    );
}

#[test]
fn hands_the_hook_an_answer_that_claimed_its_item_as_its_wait_ran_out() {
    let f = fixture();
    let replied = paused().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        // An answer has claimed it, and sends in the job that claimed it.
        let claimed = f.shared.hooks.approvals.claim(&id);
        tokio::time::sleep(PAST_THE_HOLD).await;
        flushed(&f).await;
        if let Some(Entry {
            responder: Some(crate::hooks::approvals::Responder::Hook { to: hook, .. }),
            ..
        }) = claimed
        {
            let _ = hook.send(HookReply {
                exit_code: 0,
                stdout: "answered".to_owned(),
                stderr: String::new(),
                offered: Vec::new(),
            });
        }
        reply(held).await
    });
    assert_eq!(
        (replied, reasons(&f)),
        (Some(("0".to_owned(), "answered".to_owned())), vec![])
    );
}

/// Each close's reason, and `answered` for an answer, in order.
fn reasons(f: &Fixture) -> Vec<String> {
    f.since_launch()
        .into_iter()
        .filter_map(|(kind, payload)| match kind.as_str() {
            "attention.closed" => payload["reason"].as_str().map(str::to_owned),
            "attention.answered" => Some("answered".to_owned()),
            _ => None,
        })
        .collect()
}

/// What closing a held approval's hook, as its client going does, records: `before` runs with the
/// approval held, ahead of the hook's going.
fn dropped(f: &Fixture, before: impl AsyncFnOnce(&Fixture, &AttentionId)) -> Vec<String> {
    runtime().block_on(async {
        let (held, id) = asked(f, event(call("ls", None), "PermissionRequest", None)).await;
        before(f, &id).await;
        held.abort();
        let _ = held.await;
        flushed(f).await;
    });
    reasons(f)
}

#[test]
fn closes_the_requests_of_a_process_a_respawn_or_relaunch_replaced_as_superseded() {
    let replaced = dropped(&fixture(), async |f, _| {
        crate::hooks::replaced(&f.shared, &f.agent).await;
    });
    assert_eq!(replaced, vec!["superseded".to_owned()]);
}

#[test]
fn closes_an_approval_whose_hook_went_as_answered_in_the_tui_or_as_its_agents_end_left_it() {
    let in_tui = dropped(&fixture(), async |_, _| {});
    let after_answer = dropped(&fixture(), async |f, id| {
        answered(f, id.as_str(), "k", "allow").await;
    });
    let closing = dropped(&fixture(), async |f, _| f.set_state_now("closing").await);
    let exited = dropped(&fixture(), async |f, _| {
        f.its_process_ends();
        f.set_state_now("exited").await;
    });
    let lost = dropped(&fixture(), async |f, _| {
        f.its_process_ends();
        f.set_state_now("lost").await;
    });
    let stopping = dropped(&fixture(), async |f, _| {
        f.shared.stop.now(Reason::Requested);
    });
    assert_eq!(
        [in_tui, after_answer, closing, exited, lost, stopping],
        [
            vec!["answered_in_tui".to_owned()],
            vec!["answered".to_owned()],
            vec!["agent_closed".to_owned()],
            vec!["stale".to_owned()],
            vec!["stale".to_owned()],
            vec![],
        ]
    );
}

/// The hook of a killed agent may go before the daemon has recorded the agent's end.
#[test]
fn closes_a_request_as_gone_where_its_agent_was_killed_and_its_end_isnt_recorded_yet() {
    let killed = dropped(&fixture(), async |f, _| f.its_process_ends());
    let closing = dropped(&fixture(), async |f, _| {
        f.its_process_ends();
        f.set_state_now("closing").await;
    });
    assert_eq!(
        [killed, closing],
        [vec!["stale".to_owned()], vec!["agent_closed".to_owned()]]
    );
}

/// The agent runs as its hook goes, so a human answered; then it ends, and that is recorded before
/// the request is closed.
#[test]
fn closes_a_request_as_answered_in_the_tui_though_its_agent_ends_right_after_the_answer() {
    let f = fixture();
    runtime().block_on(async {
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let (_, writer) = writer_held(&f);
        let mut exits = Box::pin(f.set_state_now("exited"));
        let queued = exits
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending();
        assert!(queued, "the exit was recorded while the writer was held");
        held.abort();
        let _ = held.await;
        f.its_process_ends();
        drop(writer);
        exits.await;
        flushed(&f).await;
    });
    assert_eq!(reasons(&f), ["answered_in_tui"]);
}

#[test]
fn closes_a_request_by_its_agents_recorded_state_where_its_process_cant_be_read() {
    let [running, exited] = ["running", "exited"].map(|state| {
        dropped(&fixture(), async |f, _| {
            f.its_process_ends();
            f.its_process_is_unreadable();
            f.set_state_now(state).await;
        })
    });
    assert_eq!(
        [running, exited],
        [vec!["answered_in_tui".to_owned()], vec!["stale".to_owned()]]
    );
}

/// A killed agent's hook outlives it for a moment, and would take an answer nobody reads.
#[test]
fn refuses_an_answer_once_the_agent_has_exited_though_its_hook_still_waits() {
    let mut refused = 0;
    let after = dropped(&fixture(), async |f, id| {
        f.its_process_ends();
        f.set_state_now("exited").await;
        let denial = json!({ "idempotencyKey": "k", "decision": "deny", "reason": "Not now." });
        refused = answered_with(f, id.as_str(), &denial, crate::testing::caller(None))
            .await
            .0;
    });
    assert_eq!((refused, after), (409, vec!["stale".to_owned()]));
}

#[test]
fn refuses_an_answer_whose_hook_went_before_the_answer_was_recorded() {
    let f = fixture();
    let refused = runtime().block_on(async {
        let settle = async || {
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
        };
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let mut route = Box::pin(answered(&f, id.as_str(), "k", "allow"));
        // The writer is held at each step: the answer's read is queued behind the first hold, and
        // its claim behind the second, ahead of what the hook's going queues.
        let (_, first) = writer_held(&f);
        assert!(
            route
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        settle().await;
        let (read, second) = writer_held(&f);
        drop(first);
        read.await.unwrap();
        settle().await;
        held.abort();
        let _ = held.await;
        drop(second);
        let refused = route.await.0;
        flushed(&f).await;
        refused
    });
    assert_eq!(
        (refused, reasons(&f)),
        (409, vec!["answered_in_tui".to_owned()])
    );
}

#[test]
fn closes_a_held_approval_once_as_its_agent_closes_whether_its_hook_goes_first_or_after() {
    let closed_first = dropped(&fixture(), async |f, _| {
        f.set_state_now("closed").await;
        f.shared.hooks.closed(&f.shared.store, &f.agent).await;
    });
    let f = fixture();
    let went_first = runtime().block_on(async {
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        f.set_state_now("closed").await;
        held.abort();
        let _ = held.await;
        f.shared.hooks.closed(&f.shared.store, &f.agent).await;
        flushed(&f).await;
        reasons(&f)
    });
    assert_eq!(
        [closed_first, went_first],
        [
            vec!["agent_closed".to_owned()],
            vec!["agent_closed".to_owned()]
        ]
    );
}

#[test]
fn hands_over_an_answer_committed_after_the_route_that_made_it_went() {
    let f = fixture();
    let (early, allowed) = runtime().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let mut route = Box::pin(answered(&f, id.as_str(), "k", "allow"));
        let mut poll = || {
            route
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        };
        // The writer is held at each step, so neither of the route's jobs can be done by the
        // time it is polled for it: the writer runs on a thread of its own.
        let (_, first) = writer_held(&f);
        // The route queues its read of the agent's harness behind the first hold.
        let mut early = poll();
        let (read, second) = writer_held(&f);
        drop(first);
        read.await.unwrap();
        // The read done, the route queues its claim behind the second hold; then its caller goes.
        early |= poll();
        drop(route);
        drop(second);
        flushed(&f).await;
        (early, behavior(reply(held).await))
    });
    assert_eq!(
        (early, allowed, reasons(&f)),
        (false, Some("allow".to_owned()), vec!["answered".to_owned()])
    );
}

#[test]
fn settles_a_request_by_its_call_ending_and_not_by_anothers() {
    let f = fixture();
    let (other, own, late) = runtime().block_on(async {
        posted(
            &f,
            "PreToolUse",
            &event(call("ls", None), "PreToolUse", Some("toolu_1")),
        )
        .await;
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let settle = |use_id| event(call("ls", None), "PostToolUseFailure", Some(use_id));
        posted(&f, "PostToolUseFailure", &settle("toolu_2")).await;
        let other = f.shared.hooks.approvals.held(&id);
        posted(&f, "PostToolUseFailure", &settle("toolu_1")).await;
        let own = reply(held).await;
        let late = answered(&f, id.as_str(), "k", "allow").await.0;
        (other, own, late)
    });
    assert_eq!(
        (other, own, late, reasons(&f)),
        (
            true,
            Some(("0".to_owned(), String::new())),
            409,
            vec!["answered_in_tui".to_owned()]
        )
    );
}

#[test]
fn settles_the_requests_a_turn_a_subagent_or_a_session_ends_and_no_others() {
    let f = fixture();
    let settled = runtime().block_on(async {
        let ask = |command: &str, by: Option<&str>, session: &str| {
            let mut payload = event(call(command, by), "PermissionRequest", None);
            payload["session_id"] = json!(session);
            payload
        };
        let (main, _) = asked(&f, ask("a", None, "session-1")).await;
        let (sub, _) = asked(&f, ask("b", Some("sub-1"), "session-1")).await;
        let (other_sub, other_sub_id) = asked(&f, ask("c", Some("sub-2"), "session-1")).await;
        let (elsewhere, elsewhere_id) = asked(&f, ask("d", None, "session-0")).await;
        let mut settled = Vec::new();
        // Another session's turn ends: nothing of this one's.
        posted(&f, "Stop", &stop_in("session-9")).await;
        settled.push(open_items(&f).len());
        posted(&f, "Stop", &stop_in("session-1")).await;
        settled.push(usize::from(reply(main).await.is_some()));
        let over = json!({ "hook_event_name": "SubagentStop", "session_id": "session-1",
            "agent_id": "sub-1" });
        posted(&f, "SubagentStop", &over).await;
        settled.push(usize::from(reply(sub).await.is_some()));
        let held = [&other_sub_id, &elsewhere_id]
            .iter()
            .filter(|id| f.shared.hooks.approvals.held(id))
            .count();
        settled.push(held);
        // A new prompt in session-1 leaves sub-2's, whose own end settles it; session-0's goes as
        // the agent starts again.
        posted(&f, "UserPromptSubmit", &prompt("session-1")).await;
        settled.push(usize::from(f.shared.hooks.approvals.held(&other_sub_id)));
        let over = json!({ "hook_event_name": "SubagentStop", "session_id": "session-1",
            "agent_id": "sub-2" });
        posted(&f, "SubagentStop", &over).await;
        settled.push(usize::from(reply(other_sub).await.is_some()));
        settled.push(usize::from(f.shared.hooks.approvals.held(&elsewhere_id)));
        let started = TaskTracker::new().spawn({
            let (shared, hook) = (
                f.shared.clone(),
                f.request(
                    HOOK_PROTOCOL_VERSION,
                    "wait",
                    &session_start("session-1", "clear"),
                ),
            );
            async move {
                taken(
                    &shared,
                    hook,
                    None,
                    Some(its_tui()),
                    Connection::default(),
                    Instant::now(),
                )
                .await
            }
        });
        settled.push(usize::from(reply(elsewhere).await.is_some()));
        started.abort();
        settled
    });
    assert_eq!(
        (settled, reasons(&f)),
        (
            vec![4, 1, 1, 2, 1, 1, 1, 1],
            vec![
                "answered_in_tui".to_owned(),
                "answered_in_tui".to_owned(),
                "answered_in_tui".to_owned(),
                "superseded".to_owned()
            ]
        )
    );
}

/// `payload` in the turn of the prompt `prompt`.
fn in_turn(mut payload: Value, prompt: &str) -> Value {
    payload["prompt_id"] = json!(prompt);
    payload
}

/// A request to run `command`, asked in the turn of the prompt `prompt`.
fn request(command: &str, prompt: &str) -> Value {
    in_turn(
        event(call(command, None), "PermissionRequest", None),
        prompt,
    )
}

#[test]
fn keeps_a_request_open_and_its_agent_waiting_past_a_prompt_of_the_turn_that_asked_it() {
    let f = fixture();
    let (open, doing, allowed) = runtime().block_on(async {
        let (held, id) = asked(&f, request("ls", "prompt-1")).await;
        let beside = in_turn(prompt("session-1"), "prompt-1");
        posted(&f, "UserPromptSubmit", &beside).await;
        let open = (open_items(&f) == [id.clone()], held.is_finished());
        let doing = f.doing().pop().map(|doing| doing[0].clone());
        answered(&f, id.as_str(), "k", "allow").await;
        (open, doing, behavior(reply(held).await))
    });
    assert_eq!(
        (open, doing, allowed, reasons(&f)),
        (
            (true, false),
            Some(json!("needs_approval")),
            Some("allow".to_owned()),
            vec!["answered".to_owned()]
        )
    );
}

#[test]
fn settles_a_request_by_a_prompt_of_another_turn_or_of_none_it_names() {
    let settled = [
        in_turn(prompt("session-1"), "prompt-2"),
        prompt("session-1"),
    ]
    .map(|next| {
        let f = fixture();
        runtime().block_on(async {
            let (held, _) = asked(&f, request("ls", "prompt-1")).await;
            posted(&f, "UserPromptSubmit", &next).await;
            let quiet = reply(held).await;
            let doing = f.doing().pop().map(|doing| doing[0].clone());
            (quiet, doing, reasons(&f))
        })
    });
    let answered = (
        Some(("0".to_owned(), String::new())),
        Some(json!("working")),
        vec!["answered_in_tui".to_owned()],
    );
    assert_eq!(settled, [answered.clone(), answered]);
}

#[test]
fn settles_a_request_asked_after_a_prompt_of_its_turn_by_its_call_ending() {
    let f = fixture();
    let open = runtime().block_on(async {
        let of = |name, use_id| in_turn(event(call("ls", None), name, use_id), "prompt-1");
        posted(&f, "PreToolUse", &of("PreToolUse", Some("toolu_1"))).await;
        let beside = in_turn(prompt("session-1"), "prompt-1");
        posted(&f, "UserPromptSubmit", &beside).await;
        let (held, _) = asked(&f, of("PermissionRequest", None)).await;
        posted(&f, "PostToolUse", &of("PostToolUse", Some("toolu_1"))).await;
        let open = open_items(&f);
        held.abort();
        open
    });
    assert_eq!(
        (open, reasons(&f)),
        (vec![], vec!["answered_in_tui".to_owned()])
    );
}

#[test]
fn settles_only_the_request_answered_of_two_a_prompt_of_their_turn_came_beside() {
    let f = fixture();
    let (after_prompt, left) = runtime().block_on(async {
        let started = |command, use_id| {
            in_turn(
                event(call(command, None), "PreToolUse", Some(use_id)),
                "prompt-1",
            )
        };
        posted(&f, "PreToolUse", &started("a", "toolu_a")).await;
        posted(&f, "PreToolUse", &started("b", "toolu_b")).await;
        let (first, _) = asked(&f, request("a", "prompt-1")).await;
        let (second, second_id) = asked(&f, request("b", "prompt-1")).await;
        let beside = in_turn(prompt("session-1"), "prompt-1");
        posted(&f, "UserPromptSubmit", &beside).await;
        let after_prompt = open_items(&f).len();
        let ran = event(call("a", None), "PostToolUse", Some("toolu_a"));
        posted(&f, "PostToolUse", &in_turn(ran, "prompt-1")).await;
        let answered = reply(first).await.is_some();
        let left = (
            answered,
            open_items(&f) == [second_id.clone()],
            f.shared.hooks.approvals.held(&second_id),
        );
        second.abort();
        (after_prompt, left)
    });
    assert_eq!((after_prompt, left), (2, (true, true, true)));
}

/// A request to run `ls`, asked by the subagent `sub-1` in the turn of the prompt `prompt-1`.
fn subagents_request() -> Value {
    in_turn(
        event(call("ls", Some("sub-1")), "PermissionRequest", None),
        "prompt-1",
    )
}

/// The agent goes on past a request of its subagent: to a prompt of its next turn, or, once it is
/// `cleared`, to the session `/clear` starts.
async fn goes_on(f: &Fixture, cleared: bool) {
    if !cleared {
        let next = in_turn(prompt("session-1"), "prompt-2");
        posted(f, "UserPromptSubmit", &next).await;
        return;
    }
    // Its hook waits for mail, and the start is applied before it does.
    let (shared, hook) = (f.shared.clone(), f.session_started("session-2"));
    let waits = TaskTracker::new().spawn(async move {
        taken(
            &shared,
            hook,
            None,
            Some(its_tui()),
            Connection::default(),
            Instant::now(),
        )
        .await
    });
    let waiting = until(|| f.shared.hooks.holds_waiter(&f.agent)).await;
    assert!(waiting, "the new session's hook didn't wait for mail");
    waits.abort();
}

#[test]
fn hands_a_subagent_the_answer_given_after_its_agent_got_a_prompt_or_was_cleared() {
    let answers = [false, true].map(|cleared| {
        let f = fixture();
        let (open, status, allowed) = runtime().block_on(async {
            let (held, id) = asked(&f, subagents_request()).await;
            goes_on(&f, cleared).await;
            let open = open_items(&f) == [id.clone()];
            let status = answered(&f, id.as_str(), "k", "allow").await.0;
            (open, status, behavior(reply(held).await))
        });
        (f.session(), open, status, allowed, reasons(&f))
    });
    let on = |session: &str| {
        (
            Some(session.to_owned()),
            true,
            200,
            Some("allow".to_owned()),
            vec!["answered".to_owned()],
        )
    };
    assert_eq!(answers, [on("session-1"), on("session-2")]);
}

#[test]
fn says_an_agent_needs_approval_while_a_subagents_request_outlives_its_next_prompt() {
    let f = fixture();
    let (open, doing) = runtime().block_on(async {
        let (held, _) = asked(&f, subagents_request()).await;
        goes_on(&f, false).await;
        let now = (
            open_items(&f).len(),
            f.doing().pop().map(|doing| doing[0].clone()),
        );
        held.abort();
        now
    });
    assert_eq!((open, doing), (1, Some(json!("needs_approval"))));
}

/// Claude Code tells no end of a subagent that is stopped, but ends the hook it held.
#[test]
fn settles_a_subagents_request_that_outlived_a_prompt_or_a_clear_as_its_hook_ends() {
    let settled = [false, true].map(|cleared| {
        let f = fixture();
        runtime().block_on(async {
            let (held, _) = asked(&f, subagents_request()).await;
            goes_on(&f, cleared).await;
            let before = open_items(&f).len();
            held.abort();
            let _ = held.await;
            flushed(&f).await;
            (before, open_items(&f).len(), reasons(&f))
        })
    });
    let once = (1, 0, vec!["answered_in_tui".to_owned()]);
    assert_eq!(settled, [once.clone(), once]);
}

/// No hook's end would tell that its subagent was stopped.
#[test]
fn settles_a_subagents_request_no_hook_is_held_for_by_a_prompt_or_a_clear() {
    let settled = [false, true].map(|cleared| {
        let f = fixture();
        paused().block_on(async {
            let (held, _) = asked(&f, subagents_request()).await;
            tokio::time::sleep(PAST_THE_HOLD).await;
            let quiet = reply(held).await;
            let before = open_items(&f).len();
            goes_on(&f, cleared).await;
            (quiet, before, reasons(&f))
        })
    });
    let by = |reason: &str| {
        (
            Some(("0".to_owned(), String::new())),
            1,
            vec![reason.to_owned()],
        )
    };
    assert_eq!(settled, [by("answered_in_tui"), by("superseded")]);
}

/// What the agent was doing, and each close, from the question it last waited on.
fn since_waiting(f: &Fixture) -> Vec<String> {
    let story: Vec<String> = f
        .since_launch()
        .into_iter()
        .filter_map(|(kind, payload)| match kind.as_str() {
            "agent.activity" => payload["value"].as_str().map(str::to_owned),
            "attention.closed" => payload["reason"].as_str().map(|r| format!("closed {r}")),
            _ => None,
        })
        .collect();
    let waiting = story.iter().rposition(|e| e == "waiting_input");
    story[waiting.map_or(0, |at| at + 1)..].to_vec()
}

#[test]
fn applies_a_calls_end_whose_client_went_waiting_on_the_turn_before_the_turns_end_after_it() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    let ask = question("Which?");
    let (started, asking, settled) = (
        event(ask.clone(), "PreToolUse", Some("toolu_1")),
        event(ask.clone(), "PermissionRequest", None),
        event(ask, "PostToolUse", Some("toolu_1")),
    );
    let stop = stop_in("session-1");
    runtime().block_on(async {
        posted(&f, "PreToolUse", &started).await;
        posted(&f, "PermissionRequest", &asking).await;
        let held = hooks.turn(agent).await;
        let mut settling = Box::pin(posted(&f, "PostToolUse", &settled));
        until_at_turn(hooks, agent, 2, &mut settling).await;
        let mut ending = Box::pin(posted(&f, "Stop", &stop));
        until_at_turn(hooks, agent, 3, &mut ending).await;
        // Its client gives up while the call's end waits on the turn, as one past its deadline does.
        drop(settling);
        drop(held);
        ending.await;
    });
    assert_eq!(
        since_waiting(&f),
        ["working", "closed answered_in_tui", "idle"]
    );
}

/// Polls until no hook holds or waits on `agent`'s turn, then until the writer has run all they
/// queued.
async fn until_turns_done(f: &Fixture) {
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    assert!(
        until(|| hooks.turn_claims(agent).unwrap_or(0) == 0).await,
        "a hook still held the agent's turn at the deadline"
    );
    flushed(f).await;
}

#[test]
fn registers_no_waiter_for_a_client_that_went_waiting_on_the_turn() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    let stop = stop_in("session-1");
    runtime().block_on(async {
        let (shared, hook) = (
            f.shared.clone(),
            f.request(HOOK_PROTOCOL_VERSION, "wait", &stop),
        );
        let live = TaskTracker::new().spawn(async move {
            taken(
                &shared,
                hook,
                None,
                Some(its_tui()),
                Connection::default(),
                Instant::now(),
            )
            .await
        });
        assert!(
            until(|| hooks.waiters.holds(agent)).await,
            "the live waiter was never held"
        );
        let held = hooks.turn(agent).await;
        let mut going = Box::pin(posted(&f, "wait", &stop));
        until_at_turn(hooks, agent, 2, &mut going).await;
        drop(going);
        drop(held);
        until_turns_done(&f).await;
        let live_waits = (hooks.waiters.holds(agent), !live.is_finished());
        live.abort();
        assert_eq!(live_waits, (true, true));
    });
}

#[test]
fn opens_an_approval_whose_client_went_waiting_on_the_turn_unheld_for_the_tui() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    let asking = event(call("ls", None), "PermissionRequest", None);
    runtime().block_on(async {
        let held = hooks.turn(agent).await;
        let mut going = Box::pin(posted(&f, "PermissionRequest", &asking));
        until_at_turn(hooks, agent, 2, &mut going).await;
        drop(going);
        drop(held);
        until_turns_done(&f).await;
    });
    let approvals = &f.shared.hooks.approvals;
    let held: Vec<bool> = open_items(&f).iter().map(|id| approvals.held(id)).collect();
    assert_eq!((held, reasons(&f)), (vec![false], Vec::<String>::new()));
}

#[test]
fn matches_requests_to_calls_in_order_and_never_to_one_that_settled_unasked() {
    let f = fixture();
    runtime().block_on(async {
        let ask = question("Which?");
        for use_id in ["toolu_1", "toolu_2", "toolu_3"] {
            posted(
                &f,
                "PreToolUse",
                &event(ask.clone(), "PreToolUse", Some(use_id)),
            )
            .await;
        }
        posted(
            &f,
            "PostToolUse",
            &event(ask.clone(), "PostToolUse", Some("toolu_1")),
        )
        .await;
        for _ in 0..3 {
            posted(
                &f,
                "PermissionRequest",
                &event(ask.clone(), "PermissionRequest", None),
            )
            .await;
        }
    });
    let opened: Vec<Value> = f
        .of("attention.opened")
        .into_iter()
        .map(|opened| opened["toolUseId"].clone())
        .collect();
    assert_eq!(
        opened,
        vec![json!("toolu_2"), json!("toolu_3"), Value::Null]
    );
}

#[test]
fn answers_the_old_waiter_quiet_when_a_session_start_fails_settling_another_sessions_request() {
    let f = fixture();
    let (hooks, agent) = (&f.shared.hooks, f.agent.clone());
    let (start, peer) = (f.session_started("session-1"), peer_on(&[(ROOT, "claude")]));
    let (failed, old, held) = runtime().block_on(async {
        let mut elsewhere = event(call("ls", None), "PermissionRequest", None);
        elsewhere["session_id"] = json!("session-0");
        let _asked = asked(&f, elsewhere).await;
        let mut old = hooks.waiter(&agent);
        crate::testing::failing_appends(&f.shared.store, "attention.closed").await;
        let ingested = hooks.ingest(&f.shared, &agent, &start, Some(&peer)).await;
        (
            ingested.is_err(),
            old.try_answered(),
            hooks.holds_waiter(&agent),
        )
    });
    assert_eq!((failed, old, held), (true, Some(quiet()), false));
}

#[test]
fn answers_the_agents_other_hooks_while_an_approval_is_held() {
    let f = fixture();
    let (answered_meanwhile, held_still) = runtime().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let other = event(call("pwd", None), "PostToolUse", Some("toolu_9"));
        let meanwhile =
            tokio::time::timeout(Duration::from_secs(2), posted(&f, "PostToolUse", &other))
                .await
                .is_ok();
        let held_still = f.shared.hooks.approvals.held(&id);
        held.abort();
        (meanwhile, held_still)
    });
    assert_eq!((answered_meanwhile, held_still), (true, true));
}

#[test]
fn offers_allow_and_deny_only_while_a_hook_holds_the_approval_and_never_for_a_question() {
    let f = fixture();
    let (held, unheld) = runtime().block_on(async {
        posted(
            &f,
            "PermissionRequest",
            &event(question("Which?"), "PermissionRequest", None),
        )
        .await;
        let (hook, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let held = actions(&f).await;
        hook.abort();
        let _ = hook.await;
        flushed(&f).await;
        // One opened before a restart, which no hook of this daemon holds.
        let agent = f.agent.clone();
        write(&f.shared.store, move |w| {
            let asked = bazhen_store::Asked {
                kind: AttentionKind::Approval,
                summary: "x",
                detail: None,
                asks: Vec::new(),
                tool_use_id: None,
                main_agent: true,
            };
            w.ask_attention(&agent, asked)
        })
        .await
        .unwrap();
        (held, actions(&f).await)
    });
    assert_eq!(
        (held, unheld),
        (
            vec![json!([]), json!(["allow", "deny"])],
            vec![json!([]), json!([])]
        )
    );
}

/// An agent whose harness holds a hook for a question too.
fn holds_questions() -> Fixture {
    let asked = LaunchAgentRequest {
        harness: HarnessId::Opencode,
        ..launch()
    };
    launched_as(Duration::from_millis(50), &asked)
}

/// Its question `id`, which offers `A` and takes any text, from a starter that gives the answers it
/// `takes`, or from one that can't yet.
fn form(id: &str, takes: bool) -> Value {
    let field = json!({
        "key": "q0", "description": "Which?", "type": "string", "custom": true,
        "options": [{ "value": "a", "label": "A" }],
    });
    json!({
        "session_id": "ses_1",
        "form": { "id": id, "sessionID": "ses_1", "fields": [field] },
        "takes": if takes { json!("answers") } else { Value::Null },
    })
}

/// The human's words for `id` over HTTP: its status and body.
async fn told(f: &Fixture, id: &AttentionId, key: &str, words: &str) -> (u16, Value) {
    replied(f, id, &json!({ "idempotencyKey": key, "body": words })).await
}

/// The human's reply `req` to `id` over HTTP: its status and body.
async fn replied(f: &Fixture, id: &AttentionId, req: &Value) -> (u16, Value) {
    let response = crate::attention::reply(
        State(f.shared.for_agents.clone()),
        PathId(id.to_string()),
        axum::Extension(crate::testing::caller(None)),
        Bytes::from(req.to_string()),
    )
    .await;
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[test]
fn answers_the_hook_held_for_a_question_with_the_humans_words_once_per_key_and_sends_no_mail() {
    let f = holds_questions();
    f.deny_after(1);
    let (offers, first, again, late, replied) = runtime().block_on(async {
        let (held, id) = asked(&f, form("frm_1", true)).await;
        let offers = actions(&f).await;
        let first = told(&f, &id, "k", "neither").await;
        let again = told(&f, &id, "k", "neither").await;
        let late = told(&f, &id, "other", "both").await.0;
        (offers, first, again, late, reply(held).await)
    });
    assert_eq!(offers, [json!(["reply"])]);
    assert_eq!((first.0, &first.1["messageId"]), (200, &Value::Null));
    assert_eq!((again, late), (first, 409));
    assert_eq!(
        (replied, reasons(&f)),
        (
            Some((
                "0".to_owned(),
                json!({ "answers": [{ "picks": [], "words": "neither" }] }).to_string()
            )),
            vec!["replied".to_owned()]
        )
    );
}

/// The human's pick for `id`, under the key `key`.
fn pick(key: &str, label: &str) -> Value {
    json!({ "idempotencyKey": key, "body": label, "answers": [{ "picks": [label] }] })
}

#[test]
fn answers_a_question_with_what_was_picked_and_refuses_what_it_never_offered() {
    let f = holds_questions();
    let (asks, other, held_still, first, again, changed, answer) = runtime().block_on(async {
        let (held, id) = asked(&f, form("frm_1", true)).await;
        let asks = opened_asks(&f);
        let other = replied(&f, &id, &pick("k", "C")).await;
        let held_still = f.shared.hooks.approvals.held(&id);
        let first = replied(&f, &id, &pick("k", "A")).await;
        let again = replied(&f, &id, &pick("k", "A")).await;
        let changed = replied(&f, &id, &pick("k", "B")).await.0;
        (
            asks,
            other,
            held_still,
            first,
            again,
            changed,
            reply(held).await,
        )
    });
    assert_eq!(
        asks,
        json!([{ "question": null, "many": false,
                 "options": [{ "label": "A", "why": null, "recommended": false }] }])
    );
    assert_eq!((other.0, held_still), (400, true), "{}", other.1);
    assert_eq!((first.0, changed), (200, 409));
    assert_eq!(again, first);
    let picked = json!({ "answers": [{ "picks": [0], "words": null }] });
    assert_eq!(answer, Some(("0".to_owned(), picked.to_string())));
}

/// What the only item opened asks, as its event has it.
fn opened_asks(f: &Fixture) -> Value {
    let opened = f.of("attention.opened").remove(0);
    opened["asks"].clone()
}

#[test]
fn holds_claude_codes_questions_for_the_inbox_and_answers_them_in_its_own_input() {
    let f = fixture();
    let questions = json!([
        { "question": "Tabs?", "header": "T", "multiSelect": false,
          "options": [{ "label": "Yes", "description": "y" }, { "label": "No", "description": "n" }] },
        { "question": "Where?", "header": "W", "multiSelect": true,
          "options": [{ "label": "Code", "description": "c" }, { "label": "Docs", "description": "d" }] },
    ]);
    let asks = json!({
        "session_id": "session-1", "prompt_id": "p", "tool_name": "AskUserQuestion",
        "tool_input": { "questions": questions },
    });
    let answers = json!({
        "idempotencyKey": "k", "body": "Tabs?\nYes\n\nWhere?\nCode, Docs\n\nand tests",
        "answers": [{ "picks": ["Yes"] }, { "picks": ["Docs", "Code"], "words": "and tests" }],
    });
    let (one_for_two, status, answer) = runtime().block_on(async {
        let (held, id) = asked(&f, asks).await;
        let one_for_two = told(&f, &id, "k", "yes").await.0;
        let status = replied(&f, &id, &answers).await.0;
        (one_for_two, status, reply(held).await)
    });
    assert_eq!((one_for_two, status), (400, 200));
    let answer: Value = serde_json::from_str(&answer.unwrap().1).unwrap();
    assert_eq!(
        answer["hookSpecificOutput"]["decision"],
        json!({ "behavior": "allow", "updatedInput": {
            "questions": questions,
            "answers": { "Tabs?": "Yes", "Where?": "Code, Docs\n\nand tests" },
        } })
    );
}

#[test]
fn keeps_a_question_only_the_screen_answers_open_while_its_hook_is_held_and_takes_no_words_for_it()
{
    let f = holds_questions();
    let (offers, refused, open, reasons) = runtime().block_on(async {
        let hook = f.request(
            HOOK_PROTOCOL_VERSION,
            "PermissionRequest",
            &form("frm_1", false),
        );
        let shared = f.shared.clone();
        let held = TaskTracker::new().spawn(async move {
            let connection = Connection::default();
            taken(
                &shared,
                hook,
                None,
                Some(its_tui()),
                connection,
                Instant::now(),
            )
            .await
        });
        assert!(until(|| !open_items(&f).is_empty()).await, "never opened");
        let offers = actions(&f).await;
        let refused = told(&f, &open_items(&f)[0], "k", "neither").await.0;
        flushed(&f).await;
        let open = (open_items(&f).len(), held.is_finished());
        held.abort();
        let _ = held.await;
        flushed(&f).await;
        (offers, refused, open, reasons(&f))
    });
    assert_eq!(
        (offers, refused, open, reasons),
        (
            vec![json!([])],
            409,
            (1, false),
            vec!["answered_in_tui".to_owned()]
        )
    );
}

/// What `/v1/state` offers for each open item, oldest first; it lists the closed ones too.
async fn actions(f: &Fixture) -> Vec<Value> {
    let response = crate::routes::state(
        State(f.shared.clone()),
        axum::Extension(crate::testing::caller(None)),
    )
    .await;
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let state: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    state["attention"]
        .as_array()
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter(|item| item["state"] == "open")
                .map(|item| item["actions"].clone())
                .collect()
        })
}

#[test]
fn refuses_an_answer_from_an_agent_and_to_an_id_that_names_no_item() {
    let f = fixture();
    let (by_agent, malformed, held) = runtime().block_on(async {
        let (hook, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let agent = crate::testing::caller(Some(f.agent.clone()));
        let by_agent = answered_by(&f, id.as_str(), "k", "allow", agent).await.0;
        let malformed = answered(&f, "attn_none", "k2", "allow").await.0;
        let held = f.shared.hooks.approvals.held(&id);
        hook.abort();
        (by_agent, malformed, held)
    });
    assert_eq!((by_agent, malformed, held), (403, 404, true));
}

#[test]
fn keeps_the_hook_held_and_the_item_open_when_its_answer_cant_be_recorded() {
    let f = fixture();
    let (refused, held, allowed) = runtime().block_on(async {
        let (hook, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let refuse = |sql: &'static str| {
            write(&f.shared.store, move |w| {
                w.connection().execute_batch(sql)?;
                Ok(())
            })
        };
        refuse(
            "CREATE TEMP TRIGGER refuse BEFORE INSERT ON events
             WHEN NEW.type = 'attention.answered' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .await
        .unwrap();
        let refused = answered(&f, id.as_str(), "k", "allow").await.0;
        let held = (
            f.shared.hooks.approvals.held(&id),
            open_items(&f) == [id.clone()],
        );
        refuse("DROP TRIGGER refuse;").await.unwrap();
        answered(&f, id.as_str(), "k2", "allow").await;
        (refused, held, behavior(reply(hook).await))
    });
    assert_eq!(
        (refused, held, allowed),
        (500, (true, true), Some("allow".to_owned()))
    );
}

#[test]
fn refuses_an_agents_answer_over_http_and_keeps_its_hook_held_for_the_humans() {
    use tower::ServiceExt;
    let f = fixture();
    let (by_agent, held, allowed) = runtime().block_on(async {
        let (hook, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let allow = crate::guard::allowlists(7900, &[], &[]);
        let http = crate::routes::http_router(&f.shared, allow);
        let body = json!({ "idempotencyKey": "k", "decision": "allow" }).to_string();
        let request = axum::http::Request::post(format!("/v1/attention/{id}/answer"))
            .header("host", "127.0.0.1:7900")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body))
            .unwrap();
        let by_agent = http.oneshot(request).await.unwrap().status().as_u16();
        let held = (
            f.shared.hooks.approvals.held(&id),
            open_items(&f) == [id.clone()],
        );
        answered(&f, id.as_str(), "k2", "allow").await;
        (by_agent, held, behavior(reply(hook).await))
    });
    assert_eq!(
        (by_agent, held, allowed),
        (401, (true, true), Some("allow".to_owned()))
    );
}
