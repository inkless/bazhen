use std::sync::Mutex as StdMutex;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_protocol::agents::{HarnessId, LaunchAgentRequest};
use bazhen_protocol::edge::edge;
use bazhen_protocol::ids::AttentionId;
use bazhen_protocol::mail::{HOOK_PROTOCOL_VERSION, HookAck, HookRequest};
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::task::TaskTracker;

use super::super::tests::{ROOT, its_tui, until_at_turn};
use super::super::{Connection, Hooks, acked, taken};
use super::*;
use crate::accept::Held as Place;
use crate::agents::{Agents, AgentsDeps, prompts};
use crate::agents_shared::AgentsShared;
use crate::agents_testing::stub_harness::{production_for_test, production_with_cli_for_test};
use crate::agents_testing::{TempDir, paused, runtime};
use crate::budget::Budget;
use crate::budget::{Machine, roomy};
use crate::config::RemindAt;
use crate::terminals::fake::Fake;
use crate::tokens::AgentTokens;
use crate::writer::Thread;
use bazhen_answers::PathId;
use bazhen_harness::Waiting;

/// How long a test waits for what it waits on before it fails.
const DEADLINE: Duration = Duration::from_secs(5);

/// A short deadline, which a test waits out on the wall clock. Not on a paused one: each step
/// awaits the store's writer, a thread of its own, and a paused runtime with nothing else to run
/// moves its clock on to the next timer while it waits, so a deadline would come due in the middle
/// of the step it guards. So the tests assert only that a deadline took at least its time.
const SHORT: Duration = Duration::from_millis(100);

/// Deadlines no test waits out.
fn long() -> Deadlines {
    Deadlines {
        ack: Duration::from_secs(3600),
        unseen: Duration::from_secs(3600),
        wakes_after: Duration::ZERO,
    }
}

/// A Claude Code agent launched on the fake runtime, on the session `session-1`, with one
/// runtime for the whole test, on which the mailbox's deadlines run.
struct Fixture {
    shared: AgentsShared,
    handed: StdMutex<tokio::sync::mpsc::UnboundedReceiver<crate::mail::Queued>>,
    agent: AgentId,
    runtime: crate::agents_testing::Runtime,
    dir: TempDir,
    thread: Option<Thread>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

fn fixture(deadlines: Deadlines) -> Fixture {
    fixture_on(deadlines, runtime())
}

fn fixture_on(deadlines: Deadlines, runtime: crate::agents_testing::Runtime) -> Fixture {
    fixture_of(
        HarnessId::ClaudeCode,
        production_for_test(),
        deadlines,
        runtime,
    )
}

/// The same with an opencode agent, on the session `ses_session-1`, whose starter says itself what
/// opencode took.
fn taking(deadlines: Deadlines) -> Fixture {
    let harnesses = production_with_cli_for_test();
    fixture_of(HarnessId::Opencode, harnesses, deadlines, runtime())
}

fn fixture_of(
    harness: HarnessId,
    harnesses: bazhen_harness::Harnesses,
    deadlines: Deadlines,
    runtime: crate::agents_testing::Runtime,
) -> Fixture {
    let dir = TempDir::new("mailbox");
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("repo")).unwrap();
    let run = dir.path().join("run");
    let uid = rustix::process::getuid().as_raw();
    let budget = Budget::new(
        100,
        Arc::new(Machine(StdMutex::new(roomy()))),
        Box::new(|_| {}),
    );
    let hooks = Arc::new(Hooks::with_deadlines(Duration::from_millis(50), deadlines));
    let (handing, handed) = tokio::sync::mpsc::unbounded_channel();
    let agents = Arc::new(Agents::new(AgentsDeps {
        store: store.clone(),
        terminals: Arc::new(Fake::default()),
        budget: Arc::new(budget),
        home: home.to_string_lossy().into_owned(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        told: crate::agents_testing::told(),
        folders: bazhen_folders::Folders::default(),
        also_told: crate::promised::AlsoTold::default(),
        skills: crate::skills::GivenSkills::default(),
        places: crate::promised::Places::default(),
        harnesses: Arc::new(harnesses),
        run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
        worktrees: crate::worktrees::Worktrees::for_test(&home.to_string_lossy()),
        live: crate::in_force::Live::default(),
        no_hook: None,
        turns: Arc::default(),
        tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
        prompts: prompts::daemon_prompts(&run, uid),
        login_shell: None,
        hooks: Arc::clone(&hooks),
        handing,
        on_close: crate::promised::OnCloses::default(),
    }));
    let launched = runtime
        .block_on(agents.launch(&asked("launch-1", harness)))
        .unwrap();
    let shared = crate::agents_testing::serving(store, agents);
    Fixture {
        shared,
        handed: StdMutex::new(handed),
        agent: launched.agent_id,
        runtime,
        dir,
        thread: Some(thread),
    }
}

fn asked(key: &str, harness: HarnessId) -> LaunchAgentRequest {
    LaunchAgentRequest {
        idempotency_key: key.to_owned(),
        harness,
        cwd: "~/repo".to_owned(),
        project: None,
        cols: None,
        rows: None,
        name: None,
        compact_window_tokens: None,
        model: None,
        effort: None,
        permission_mode: None,
        session: None,
        instructions: None,
        launcher: None,
        launcher_digest: None,

        remote: None,
    }
}

/// A hook's reply as the hook client reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reply {
    exit: String,
    offered: Vec<String>,
    stdout: String,
    stderr: String,
}

impl Fixture {
    fn hook_of(&self, event: &str, payload: &Value) -> HookRequest {
        let body = json!({
            "protocolVersion": HOOK_PROTOCOL_VERSION, "agentId": self.agent.as_str(),
            "event": event, "pid": 77, "ppid": ROOT, "payload": payload,
        });
        edge::<HookRequest>(body.to_string().as_bytes()).unwrap()
    }

    /// Posts a hook from the agent's own TUI, and reads its reply.
    fn post(&self, event: &str, payload: &Value) -> Reply {
        let hook = self.hook_of(event, payload);
        let response = self.runtime.block_on(taken(
            &self.shared,
            hook,
            None,
            Some(its_tui()),
            Connection::default(),
            Instant::now(),
        ));
        self.read(response)
    }

    /// Posts a waiter's hook, and comes back once it is held or answered.
    fn hold(&self, payload: &Value) -> JoinHandle<Response> {
        let (shared, hook) = (self.shared.clone(), self.hook_of("wait", payload));
        let held = self.runtime.spawn(async move {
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
        let waiters = &self.shared.hooks.waiters;
        let settled = self.until(|| held.is_finished() || waiters.holds(&self.agent));
        assert!(settled, "the waiter was neither held nor answered");
        held
    }

    /// What a held waiter was answered with; none if it wasn't by the deadline.
    fn answered(&self, held: JoinHandle<Response>) -> Option<Reply> {
        let response = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, held).await })
            .ok()?;
        Some(self.read(response.unwrap()))
    }

    fn read(&self, response: Response) -> Reply {
        let header = |name: &str| {
            let value = response.headers().get(name);
            value.map_or(String::new(), |v| v.to_str().unwrap().to_owned())
        };
        let (exit, offered, split) = (
            header("bazhen-exit-code"),
            header("bazhen-offered"),
            header("bazhen-stdout-bytes"),
        );
        let body = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
            .unwrap();
        let (stdout, stderr) = body.split_at(split.parse().unwrap_or(0));
        Reply {
            exit,
            offered: offered
                .split(',')
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .collect(),
            stdout: String::from_utf8(stdout.to_vec()).unwrap(),
            stderr: String::from_utf8(stderr.to_vec()).unwrap(),
        }
    }

    /// Sends `body` as the human, answering the message's id.
    fn send(&self, body: &str) -> String {
        let key = format!("send-{}", self.mail().len());
        let request = json!({ "idempotencyKey": key, "body": body }).to_string();
        let response = self.runtime.block_on(crate::agents_testing::send(
            State(self.shared.clone()),
            PathId(self.agent.as_str().to_owned()),
            axum::Extension(crate::agents_testing::caller(None)),
            Bytes::from(request),
        ));
        assert_eq!(response.status().as_u16(), 200);
        let queued = self.handed.lock().unwrap().try_recv().unwrap();
        self.runtime
            .block_on(crate::mail::deliver(&self.shared, queued));
        let bytes = self
            .runtime
            .block_on(axum::body::to_bytes(response.into_body(), 1 << 20))
            .unwrap();
        let sent: Value = serde_json::from_slice(&bytes).unwrap();
        sent["messageId"].as_str().unwrap().to_owned()
    }

    /// Acks `offered` from the agent's own TUI.
    fn ack(&self, offered: &[String]) {
        let ack = json!({ "agentId": self.agent.as_str(), "offered": offered });
        let ack = edge::<HookAck>(ack.to_string().as_bytes()).unwrap();
        self.runtime
            .block_on(acked(&self.shared, &ack, None, Some(its_tui())));
    }

    /// Each mail event, by its type without `mailbox.`, and its payload.
    fn mail(&self) -> Vec<(String, Value)> {
        let reader = self.shared.store.reader().unwrap();
        let events = reader.reads().events(0, 1000).unwrap();
        events
            .into_iter()
            .filter_map(|e| {
                let kind = e.kind.strip_prefix("mailbox.")?.to_owned();
                Some((kind, serde_json::from_str(&e.payload).unwrap()))
            })
            .collect()
    }

    /// Each mail event's type without `mailbox.`.
    fn steps(&self) -> Vec<String> {
        self.mail().into_iter().map(|(kind, _)| kind).collect()
    }

    /// Whether `what` holds by the deadline, letting the runtime run meanwhile.
    fn until(&self, what: impl Fn() -> bool) -> bool {
        let since = Instant::now();
        while !what() {
            if since.elapsed() > DEADLINE {
                return false;
            }
            self.sleep(Duration::from_millis(5));
        }
        true
    }

    fn sleep(&self, wait: Duration) {
        self.runtime
            .block_on(async { tokio::time::sleep(wait).await });
    }

    fn set_state(&self, state: &'static str) {
        let agent = self.agent.clone();
        self.runtime
            .block_on(write(&self.shared.store, move |w| {
                w.connection().execute(
                    "UPDATE agent_sessions SET state = ? WHERE id = ?",
                    (state, agent.as_str()),
                )?;
                Ok(())
            }))
            .unwrap();
    }
}

/// A waiter that runs while the agent is idle, ending no turn.
fn idle() -> Value {
    json!({ "hook_event_name": "Notification", "session_id": "session-1" })
}

fn prompt(text: &str, prompt_id: &str) -> Value {
    json!({
        "hook_event_name": "UserPromptSubmit", "session_id": "session-1", "prompt": text,
        "prompt_id": prompt_id,
    })
}

fn stop(prompt_id: &str) -> Value {
    json!({ "hook_event_name": "Stop", "session_id": "session-1", "prompt_id": prompt_id })
}

fn stop_failure(prompt_id: &str) -> Value {
    json!({
        "hook_event_name": "StopFailure", "session_id": "session-1", "prompt_id": prompt_id,
        "error": "server_error",
    })
}

fn tool_done(prompt_id: &str) -> Value {
    json!({
        "hook_event_name": "PostToolUse", "session_id": "session-1", "prompt_id": prompt_id,
        "tool_use_id": "toolu_1", "tool_name": "Bash", "tool_input": { "command": "ls" },
    })
}

fn session_start(source: &str) -> Value {
    json!({
        "hook_event_name": "SessionStart", "session_id": "session-1", "source": source,
        "transcript_path": "/t/session-1.jsonl",
    })
}

fn step(kind: &str, payload: Value) -> (String, Value) {
    (kind.to_owned(), payload)
}

fn requeued(reason: &str) -> (String, Value) {
    step("requeued", json!({ "reason": reason }))
}

#[test]
fn wakes_a_held_waiter_with_mail_sent_to_it_and_takes_the_ack_of_that_offer_only() {
    let f = fixture(long());
    let held = f.hold(&idle());
    let id = f.send("hello");
    let reply = f.answered(held).unwrap();
    f.ack(&[format!("{id}-0")]);
    let after_another = f.steps();
    f.ack(&reply.offered);
    assert_eq!(
        (
            reply.exit.as_str(),
            reply.stderr.contains("hello"),
            reply.offered.len(),
            reply.offered[0].starts_with(&format!("{id}-")),
            after_another,
            f.mail(),
        ),
        (
            "2",
            true,
            1,
            true,
            vec!["queued".to_owned(), "offered".to_owned()],
            vec![
                step(
                    "queued",
                    json!({ "agentId": f.agent.as_str(), "body": "hello", "composed": false })
                ),
                step("offered", json!({})),
                step("emitted", json!({})),
            ],
        )
    );
}

#[test]
fn offers_mail_queued_while_no_waiter_is_held_to_the_next_waiter_at_once() {
    let f = fixture(long());
    let id = f.send("hello");
    let before = f.steps();
    let reply = f.hold(&idle());
    let reply = f.answered(reply).map(|r| r.offered.len());
    assert_eq!(
        (before, reply, f.steps(), id.starts_with("msg_")),
        (
            vec!["queued".to_owned()],
            Some(1),
            vec!["queued".to_owned(), "offered".to_owned()],
            true
        )
    );
}

/// Deadlines no test waits out, but a waiter held for `wait` before mail wakes its agent.
fn settling(wait: Duration) -> Deadlines {
    Deadlines {
        wakes_after: wait,
        ..long()
    }
}

/// How many messages `held` was answered with, if it was, and how long after `since`.
fn woken(f: &Fixture, held: JoinHandle<Response>, since: Instant) -> Option<(usize, Duration)> {
    let reply = f.answered(held)?;
    Some((reply.offered.len(), since.elapsed()))
}

#[test]
fn wakes_a_claude_code_agent_once_its_waiter_was_held_long_enough_with_all_that_came_meanwhile() {
    let wait = Duration::from_millis(400);
    let f = fixture(settling(wait));
    f.send("queued before");
    let since = Instant::now();
    let held = f.hold(&idle());
    f.send("sent at once");
    f.send("and another");
    let early = f.steps();
    let (offered, after) = woken(&f, held, since).unwrap();
    assert_eq!(
        (early, offered, after >= wait),
        (vec!["queued".to_owned(); 3], 3, true),
        "woken after {after:?}"
    );
}

#[test]
fn hands_mail_at_once_to_a_waiter_held_long_enough_already() {
    let wait = Duration::from_millis(400);
    let f = fixture(settling(wait));
    let held = f.hold(&idle());
    f.sleep(wait);
    f.send("hello");
    // Offered as it was sent: no timer has run since.
    assert_eq!(f.steps(), ["queued", "offered"]);
    assert_eq!(f.answered(held).unwrap().offered.len(), 1);
}

#[test]
fn counts_afresh_for_a_waiter_that_takes_the_place_of_one_mail_waited_on() {
    let wait = Duration::from_millis(400);
    let f = fixture(settling(wait));
    let first = f.hold(&idle());
    f.send("hello");
    f.sleep(wait / 2);
    let since = Instant::now();
    let second = f.hold(&idle());
    let replaced = f.answered(first).unwrap().offered.len();
    let (offered, after) = woken(&f, second, since).unwrap();
    assert_eq!(
        (replaced, offered, after >= wait),
        (0, 1, true),
        "woken after {after:?}"
    );
}

#[test]
fn hands_mail_at_once_to_a_new_waiter_of_a_harness_that_asks_for_no_wait() {
    let f = taking(settling(Duration::from_secs(3600)));
    let payload = json!({ "session_id": "ses_session-1" });
    let held = f.hold(&payload);
    f.send("hello");
    assert_eq!(f.answered(held).map(|r| r.offered.len()), Some(1));
}

#[test]
fn hands_an_agent_on_another_computer_its_first_mail_only_once_it_was_told_how_to_answer() {
    let f = taking(long());
    let place = bazhen_lent::Place {
        session: "ses_session-1".to_owned(),
        at: ([127, 0, 0, 1], 1).into(),
        folder: "/work".to_owned(),
    };
    f.shared.lent.put(&f.agent, Some(place.clone()));
    let held = f.hold(&json!({ "session_id": "ses_session-1" }));
    f.send("hello");
    f.sleep(Duration::from_secs(1));
    assert!(!held.is_finished(), "it was handed over too soon");
    f.shared.lent.told(&f.agent, &place);
    let (offered, _) = woken(&f, held, Instant::now()).unwrap();
    assert_eq!(offered, 1);
}

#[test]
fn requeues_mail_its_hook_never_wrote_and_offers_it_again_as_a_possible_redelivery() {
    let f = fixture(Deadlines {
        ack: SHORT,
        ..long()
    });
    let held = f.hold(&idle());
    let id = f.send("hello");
    let first = f.answered(held).unwrap();
    let requeued_in_time = f.until(|| f.steps().len() == 3);
    let again = f.hold(&idle());
    let again = f.answered(again);
    assert_eq!(
        (
            requeued_in_time,
            f.mail().into_iter().skip(1).collect::<Vec<_>>(),
            again
                .as_ref()
                .map(|r| r.stderr.contains(&format!("possible re-delivery of {id}"))),
            again.map(|r| r.offered == first.offered),
        ),
        (
            true,
            vec![
                step("offered", json!({})),
                requeued("not_written"),
                step("offered", json!({})),
            ],
            Some(true),
            Some(false),
        )
    );
}

#[test]
fn sees_a_wake_in_the_prompt_carrying_it_and_delivers_it_once_its_turn_stops() {
    let f = fixture(long());
    let held = f.hold(&idle());
    f.send("hello");
    let wake = f.answered(held).unwrap();
    f.ack(&wake.offered);
    f.post("UserPromptSubmit", &prompt(&wake.stderr, "p-1"));
    f.post("Stop", &stop("p-0"));
    let after_another_turn = f.steps();
    f.post("Stop", &stop("p-1"));
    assert_eq!(
        (after_another_turn.last().cloned(), f.mail().split_off(3)),
        (
            Some("seen".to_owned()),
            vec![
                step("seen", json!({ "promptId": "p-1" })),
                step("delivered", json!({})),
            ],
        )
    );
}

#[test]
fn requeues_what_a_failed_or_interrupted_turn_took_and_gives_a_message_up_after_four_failures() {
    let f = fixture(long());
    f.send("hello");
    for turn in 0..4 {
        let held = f.hold(&idle());
        let wake = f.answered(held).unwrap();
        f.ack(&wake.offered);
        let prompt_id = format!("p-{turn}");
        f.post("UserPromptSubmit", &prompt(&wake.stderr, &prompt_id));
        if turn % 2 == 0 {
            f.post("StopFailure", &stop_failure(&prompt_id));
        } else {
            f.post("UserPromptSubmit", &prompt("go on", &format!("q-{turn}")));
        }
    }
    let reasons: Vec<Value> = f
        .mail()
        .into_iter()
        .filter(|(kind, _)| kind == "requeued" || kind == "undeliverable")
        .map(|(_, payload)| payload["reason"].clone())
        .collect();
    assert_eq!(
        reasons,
        [
            "stop_failed",
            "interrupted",
            "stop_failed",
            "interrupted",
            "gave_up"
        ]
        .map(|reason| json!(reason))
    );
}

#[test]
fn folds_mail_into_the_running_turn_and_delivers_it_when_that_turn_stops_unwatched_meanwhile() {
    let f = fixture(Deadlines {
        unseen: SHORT,
        ..long()
    });
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    f.send("hello");
    let fold = f.post("PostToolUse", &tool_done("p-1"));
    f.ack(&fold.offered);
    // Past the four checks a wake's watch makes in a turn.
    f.sleep(SHORT * 6);
    let after_its_deadline = f.steps();
    f.post("Stop", &stop("p-1"));
    assert_eq!(
        (
            fold.stdout.contains("additionalContext") && fold.stdout.contains("hello"),
            after_its_deadline.last().cloned(),
            f.mail().split_off(1),
        ),
        (
            true,
            Some("emitted".to_owned()),
            vec![
                step("offered", json!({ "promptId": "p-1" })),
                step("emitted", json!({})),
                step("delivered", json!({})),
            ],
        )
    );
}

#[test]
fn requeues_a_written_wake_unseen_by_its_deadline_waiting_out_a_turn_under_way_three_times_more() {
    let unseen_after = |turn: bool| {
        let f = fixture(Deadlines {
            unseen: SHORT,
            ..long()
        });
        if turn {
            f.post("UserPromptSubmit", &prompt("go", "p-1"));
        }
        let held = f.hold(&idle());
        f.send("hello");
        let wake = f.answered(held).unwrap();
        f.ack(&wake.offered);
        let since = Instant::now();
        let requeued = f.until(|| f.steps().contains(&"requeued".to_owned()));
        (requeued, f.mail().last().cloned(), since.elapsed())
    };
    let (idle, turn) = (unseen_after(false), unseen_after(true));
    assert_eq!(
        (idle.0, idle.1, turn.0, turn.1),
        (
            true,
            Some(requeued("not_seen")),
            true,
            Some(requeued("not_seen"))
        )
    );
    assert!(idle.2 >= SHORT, "requeued after {:?}", idle.2);
    assert!(turn.2 >= SHORT * 4, "requeued after {:?}", turn.2);
}

#[test]
fn requeues_a_written_wake_still_unseen_when_a_second_turn_ends() {
    let f = fixture(long());
    let held = f.hold(&idle());
    f.send("hello");
    let wake = f.answered(held).unwrap();
    f.ack(&wake.offered);
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    f.post("Stop", &stop("p-1"));
    let after_one = f.steps().last().cloned();
    f.post("UserPromptSubmit", &prompt("go", "p-2"));
    f.post("Stop", &stop("p-2"));
    assert_eq!(
        (after_one, f.mail().last().cloned()),
        (Some("emitted".to_owned()), Some(requeued("not_seen")))
    );
}

#[test]
fn requeues_what_a_new_session_cant_see_and_keeps_what_a_compaction_keeps() {
    let f = fixture(long());
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    let folded = f.send("folded");
    let fold = f.post("PostToolUse", &tool_done("p-1"));
    f.ack(&fold.offered);
    let held = f.hold(&idle());
    let woken = f.send("woken");
    f.answered(held).unwrap();
    let state = |id: &str| {
        let reader = f.shared.store.reader().unwrap();
        let message = reader.reads().message(id).unwrap();
        message.map(|m| m.state.as_str())
    };
    // The compacted session's waiter is offered the wake again, and the new session's both.
    let compacted = f.answered(f.hold(&session_start("compact")));
    let after_compaction = (state(&folded), f.mail().into_iter().rev().nth(1));
    let cleared = f.answered(f.hold(&session_start("startup")));
    assert_eq!(
        (
            compacted.map(|r| r.offered.len()),
            after_compaction,
            cleared.map(|r| r.offered.len()),
            state(&folded),
            state(&woken),
            f.steps().iter().filter(|k| *k == "requeued").count()
        ),
        (
            Some(1),
            (Some("emitted"), Some(requeued("session_started"))),
            Some(2),
            Some("offered"),
            Some("offered"),
            3,
        )
    );
}

/// A status line of `session` whose context holds `percent` of a window of 1000 tokens.
fn status_line(session: &str, tokens: u64) -> Value {
    json!({
        "session_id": session, "model": { "display_name": "Opus" },
        "context_window": { "total_input_tokens": tokens, "context_window_size": 1000 },
    })
}

#[test]
fn mails_the_agent_its_reminder_as_its_memory_fills_up_and_once_it_was_shortened() {
    let mut f = fixture(long());
    f.shared.reminders = Arc::new(crate::agents_testing::reminders(
        crate::agents_testing::reminding(RemindAt::Percent(26)),
    ));
    let bodies = || {
        let mail = rusqlite::Connection::open(f.dir.path().join("bazhen.db")).unwrap();
        let mut read = mail
            .prepare("SELECT body, composed FROM mailbox ORDER BY rowid")
            .unwrap();
        let rows = read.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.unwrap()
            .collect::<rusqlite::Result<Vec<(String, Option<bool>)>>>()
            .unwrap()
    };
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    // Another session's would start the count over, and the agent's own next one call for nothing.
    for (session, tokens) in [("session-1", 259), ("session-9", 260)] {
        f.post("statusline", &status_line(session, tokens));
    }
    let before = bodies().len();
    for tokens in [260, 270] {
        f.post("statusline", &status_line("session-1", tokens));
    }
    let nearly = bodies();
    let folded = f.post("PostToolUse", &tool_done("p-1"));
    let started = f.answered(f.hold(&session_start("compact")));
    let one = |words: &str| (words.to_owned(), Some(true));
    assert_eq!(
        (
            before,
            nearly,
            folded.stdout.contains("write it down"),
            bodies()
        ),
        (
            0,
            vec![one("write it down")],
            true,
            vec![one("write it down"), one("read it again")]
        )
    );
    let started = started.unwrap();
    assert!(started.stderr.contains("read it again"), "{started:?}");
}

#[test]
fn mails_the_reminder_by_the_share_its_status_line_tells_of_the_size_it_is_shortened_at() {
    let mut f = fixture(long());
    f.shared.reminders = Arc::new(crate::agents_testing::reminders(
        crate::agents_testing::reminding(RemindAt::Percent(70)),
    ));
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    let mailed = [69, 70, 69, 71].map(|share| {
        let mut line = status_line("session-1", 300);
        line["context_window"]["used_percentage"] = json!(share);
        f.post("statusline", &line);
        f.steps().iter().filter(|k| *k == "queued").count()
    });
    assert_eq!(mailed, [0, 1, 1, 1]);
}

#[test]
fn reminds_an_agent_told_none_of_bazhens_words_of_nothing() {
    let mut f = fixture(long());
    f.shared.reminders = Arc::new(crate::agents_testing::reminders(
        crate::agents_testing::reminding(RemindAt::Percent(26)),
    ));
    rusqlite::Connection::open(f.dir.path().join("bazhen.db"))
        .unwrap()
        .execute(
            "UPDATE agent_prompts SET told = 0 WHERE agent_id = ?",
            [f.agent.as_str()],
        )
        .map(|changed| assert_eq!(changed, 1))
        .unwrap();
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    for tokens in [259, 260] {
        f.post("statusline", &status_line("session-1", tokens));
    }
    let folded = f.post("PostToolUse", &tool_done("p-1"));
    let mail = rusqlite::Connection::open(f.dir.path().join("bazhen.db")).unwrap();
    let sent: i64 = mail
        .query_row("SELECT count(*) FROM mailbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!((sent, folded.stdout.contains("write it down")), (0, false));
}

#[test]
fn says_what_of_an_agents_takes_its_mail_through_each_turn_and_nothing_once_it_closes() {
    let f = fixture(long());
    let mailbox = &f.shared.hooks.mailbox;
    let now = || mailbox.listening(&f.agent);
    let mut said = vec![now()];
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    said.push(now());
    f.post("Stop", &stop("p-1"));
    said.push(now());
    // A tool call ending, mail folded into it, with no prompt heard: a turn is under way.
    f.send("hello");
    let fold = f.post("PostToolUse", &tool_done("p-2"));
    f.ack(&fold.offered);
    said.push(now());
    f.post("StopFailure", &stop_failure("p-2"));
    said.push(now());
    // A new prompt with no Stop for the last, then that last one's end, heard late.
    f.post("UserPromptSubmit", &prompt("a", "p-3"));
    f.post("UserPromptSubmit", &prompt("b", "p-4"));
    said.push(now());
    f.post("Stop", &stop("p-3"));
    said.push(now());
    f.post("UserPromptSubmit", &prompt("c", "p-5"));
    f.forget();
    said.push(now());
    // Closed, wanted again: no step touches its mail.
    f.post("UserPromptSubmit", &prompt("d", "p-6"));
    said.push(now());
    let (nothing, turn) = (Waiting::Nothing, Waiting::Turn);
    assert_eq!(
        said,
        [
            nothing, turn, nothing, turn, nothing, turn, turn, nothing, nothing
        ]
    );
}

#[test]
fn keeps_an_agents_turn_through_a_compaction_and_ends_it_with_a_new_session() {
    let f = fixture(long());
    let mailbox = &f.shared.hooks.mailbox;
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    let compacted = f.hold(&session_start("compact"));
    let after_compaction = mailbox.turn(&f.agent);
    // The new session's waiter answers the compacted one's first.
    let _started = f.hold(&session_start("startup"));
    let answered = f.answered(compacted).is_some();
    let ended = f.until(|| mailbox.turn(&f.agent).is_none());
    assert_eq!(
        (after_compaction, answered, ended),
        (Some("p-1".to_owned()), true, true)
    );
}

#[test]
fn says_a_held_waiter_takes_an_agents_mail_whatever_its_turn() {
    let f = fixture(long());
    let mailbox = &f.shared.hooks.mailbox;
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    let _held = f.hold(&idle());
    assert!(f.until(|| mailbox.listening(&f.agent) == Waiting::Waiter));
}

/// A permission request to run `ls`, as its hook and the waiter beside it both report it.
fn asking() -> Value {
    json!({
        "hook_event_name": "PermissionRequest", "session_id": "session-1",
        "tool_name": "Bash", "tool_input": { "command": "ls" },
    })
}

impl Fixture {
    /// Posts the permission request's hook, and comes back once the inbox holds it.
    fn ask(&self) -> (JoinHandle<Response>, AttentionId) {
        self.ask_with(&asking())
    }

    fn ask_with(&self, asking: &Value) -> (JoinHandle<Response>, AttentionId) {
        let (shared, hook) = (
            self.shared.clone(),
            self.hook_of("PermissionRequest", asking),
        );
        let held = self.runtime.spawn(async move {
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
        let approvals = &self.shared.hooks.approvals;
        let item = || {
            approvals
                .matching(&self.agent, |_| true)
                .into_iter()
                .find(|id| approvals.held(id))
        };
        assert!(
            self.until(|| item().is_some()),
            "the approval was never held"
        );
        (held, item().unwrap())
    }

    /// The human's `decision` on the item `id`, from the inbox.
    fn decide(&self, id: &AttentionId, decision: &str) {
        let body = json!({ "idempotencyKey": "decide", "decision": decision }).to_string();
        let response = self.runtime.block_on(crate::attention::answer(
            State(self.shared.clone()),
            PathId(id.as_str().to_owned()),
            axum::Extension(crate::agents_testing::caller(None)),
            Bytes::from(body),
        ));
        assert_eq!(response.status().as_u16(), 200);
    }
}

#[test]
fn keeps_mail_from_the_waiter_while_the_inbox_can_answer_an_approval_and_offers_it_once_tui_decides()
 {
    let f = fixture(long());
    let (approval, _) = f.ask();
    let waiter = f.hold(&asking());
    let id = f.send("hello");
    let while_held = f.steps();
    // Its client goes, as when the human answers in the TUI or the hook gives up.
    approval.abort();
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            while_held,
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-")))
        ),
        (vec!["queued".to_owned()], true)
    );
}

#[test]
fn offers_mail_held_back_by_an_approval_whose_client_went_before_it_read_the_answer() {
    let f = fixture(long());
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    let (cap, places) = (Arc::new(tokio::sync::Semaphore::new(1)), TaskTracker::new());
    let place = Place::of(
        Arc::clone(&cap).try_acquire_owned().unwrap(),
        places.token(),
    );
    let connection = Connection {
        place: Some(place),
        holdable: None,
    };
    let hook = f.hook_of("PermissionRequest", &asking());
    let mut going = Box::pin(taken(
        &f.shared,
        hook,
        None,
        Some(its_tui()),
        connection,
        Instant::now(),
    ));
    f.runtime.block_on(async {
        let held = hooks.turn(agent).await;
        until_at_turn(hooks, agent, 2, &mut going).await;
        drop(held);
        places.close();
        tokio::time::timeout(DEADLINE, places.wait())
            .await
            .expect("the approval's ingest never ended");
    });
    let waiter = f.hold(&asking());
    let id = f.send("hello");
    let while_held = f.steps();
    // Its client goes with the answer sent to it and unread.
    f.runtime.block_on(async move { drop(going) });
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            while_held,
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-")))
        ),
        (vec!["queued".to_owned()], true)
    );
}

#[test]
fn offers_mail_once_an_approval_runs_out_unanswered_to_the_waiter_beside_it() {
    let f = fixture_on(long(), paused());
    let id = f.send("hello");
    let (approval, _) = f.ask();
    let waiter = f.hold(&asking());
    let while_held = f.steps();
    f.sleep(Duration::from_secs(20 * 24 * 60 * 60 + 1));
    let ran_out = f.until(|| approval.is_finished() && waiter.is_finished());
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            while_held,
            ran_out,
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-")))
        ),
        (vec!["queued".to_owned()], true, true)
    );
}

#[test]
fn leaves_mail_sent_while_an_approval_is_held_to_fold_into_the_turn_the_inbox_lets_go_on() {
    let f = fixture(long());
    let (approval, item) = f.ask();
    let _waiter = f.hold(&asking());
    f.send("hello");
    f.decide(&item, "allow");
    let answered = f.until(|| approval.is_finished());
    f.sleep(Duration::from_millis(100));
    assert_eq!(
        (answered, f.steps(), f.shared.hooks.waiters.holds(&f.agent)),
        (true, vec!["queued".to_owned()], true)
    );
}

#[test]
fn hands_mail_at_once_to_an_agent_that_folds_none_while_the_inbox_can_answer_its_approval() {
    let f = taking(long());
    let (_approval, item) = f.ask_with(&json!({
        "session_id": "ses_session-1",
        "permission": {
            "id": "per_1", "sessionID": "ses_session-1", "action": "shell", "resources": ["ls"],
        },
    }));
    let waiter = f.hold(&json!({ "session_id": "ses_session-1" }));
    let id = f.send("hello");
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-"))),
            f.shared.hooks.approvals.held(&item)
        ),
        (true, true)
    );
}

#[test]
fn offers_mail_to_an_idle_agent_whose_subagent_waits_on_an_approval() {
    let f = fixture(long());
    let waiter = f.hold(&idle());
    let mut asked = asking();
    asked["agent_id"] = json!("sub-1");
    let (_approval, item) = f.ask_with(&asked);
    let id = f.send("hello");
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-"))),
            f.shared.hooks.approvals.held(&item)
        ),
        (true, true)
    );
}

#[test]
fn offers_mail_sent_after_the_inbox_answers_an_approval_to_the_waiter_beside_it() {
    let f = fixture(long());
    let (approval, item) = f.ask();
    let waiter = f.hold(&asking());
    f.decide(&item, "allow");
    let answered = f.until(|| approval.is_finished());
    let id = f.send("hello");
    let offered = f.answered(waiter).map(|reply| reply.offered);
    assert_eq!(
        (
            answered,
            offered.is_some_and(|o| o.len() == 1 && o[0].starts_with(&format!("{id}-")))
        ),
        (true, true)
    );
}

#[test]
fn offers_no_mail_to_an_agent_closing_and_calls_a_forgotten_agents_deadlines_off() {
    let f = fixture(Deadlines {
        ack: SHORT,
        ..long()
    });
    f.send("hello");
    f.set_state("closing");
    let held = f.hold(&idle());
    f.sleep(SHORT);
    let offered_closing = held.is_finished() || f.steps().len() > 1;
    f.set_state("running");
    let reply = f.answered(f.hold(&idle()));
    f.forget();
    f.sleep(SHORT * 4);
    assert_eq!(
        (offered_closing, reply.map(|r| r.offered.len()), f.steps()),
        (
            false,
            Some(1),
            vec!["queued".to_owned(), "offered".to_owned()]
        )
    );
}

#[test]
fn leaves_a_forgotten_agents_mail_alone_for_a_step_that_comes_after() {
    let f = fixture(long());
    f.forget();
    f.send("hello");
    let held = f.hold(&idle());
    f.sleep(SHORT);
    assert_eq!(
        (held.is_finished(), f.steps()),
        (false, vec!["queued".to_owned()])
    );
}

/// Closing an agent forgets its mail: the store has settled it as undeliverable, and what the
/// mailbox held of it, an offer awaiting its ack, goes, and the agent is marked so that no step
/// touches its mail again.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn forgets_a_closed_agents_mail_and_the_offers_it_held() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = fixture(long());
    f.send("hello");
    let reply = f.answered(f.hold(&idle()));
    let before = f.held_mail();
    let closed = f.close();
    assert_eq!(
        (
            reply.map(|r| r.offered.len()),
            before,
            closed,
            f.held_mail()
        ),
        (Some(1), (false, 1), Ok(()), (true, 0))
    );
}

impl Fixture {
    fn close(&self) -> Result<(), crate::agents::AgentError> {
        let agents = self.shared.agents.as_deref().unwrap();
        let reader = self.shared.store.reader().unwrap();
        let generation = reader
            .reads()
            .agent_terminal(self.agent.as_str())
            .unwrap()
            .and_then(|found| found.generation)
            .unwrap_or_default();
        let request = bazhen_protocol::agents::CloseAgentRequest {
            idempotency_key: "close-1".to_owned(),
            generation,
            force: None,
            keep_shells: None,
            confirm_busy: None,
            confirmed_busy: None,
        };
        self.runtime
            .block_on(agents.close(self.agent.as_str(), &request, None))
            .map(drop)
    }

    /// Whether the mailbox has forgotten the agent, and how many offers it holds awaiting their
    /// acks.
    fn held_mail(&self) -> (bool, usize) {
        let mail = self.shared.hooks.mailbox.of(&self.agent);
        self.runtime.block_on(async {
            let mail = mail.lock().await;
            (mail.forgotten, mail.unacked.len())
        })
    }

    fn forget(&self) {
        let agents = self.shared.agents.as_deref().unwrap();
        let forgotten = self.shared.hooks.mailbox.forget(agents, &self.agent);
        let forgotten = self
            .runtime
            .block_on(async { tokio::time::timeout(DEADLINE, forgotten).await });
        assert_eq!(forgotten, Ok(Ok(())));
    }
}

#[test]
fn keeps_an_offer_whole_when_its_caller_goes_mid_step_so_its_ack_deadline_still_requeues_it() {
    let f = fixture(Deadlines {
        ack: SHORT,
        ..long()
    });
    f.send("hello");
    let _waiting = f.shared.hooks.waiters.wait(&f.agent);
    // The writer takes the offer's write only once this one lets it go.
    let (release, stalled) = std::sync::mpsc::channel::<()>();
    let store = f.shared.store.clone();
    let stall = f.runtime.spawn(async move {
        write(&store, move |_| {
            stalled.recv().ok();
            Ok(())
        })
        .await
    });
    f.sleep(Duration::from_millis(20));
    let (shared, agent) = (f.shared.clone(), f.agent.clone());
    let caller = f
        .runtime
        .spawn(async move { shared.hooks.mailbox.offer(&shared, &agent).await });
    f.sleep(Duration::from_millis(20));
    caller.abort();
    release.send(()).unwrap();
    let stalled_write = f.runtime.block_on(stall).ok();
    let in_time = f.until(|| f.steps().contains(&"requeued".to_owned()));
    assert_eq!(
        (stalled_write, in_time, f.mail().split_off(1)),
        (
            Some(Ok(())),
            true,
            vec![step("offered", json!({})), requeued("not_written")]
        )
    );
}

#[test]
fn takes_the_late_end_of_a_turn_a_newer_prompt_cut_short_for_no_end_of_the_turn_under_way() {
    let f = fixture(long());
    let held = f.hold(&idle());
    f.send("hello");
    let wake = f.answered(held).unwrap();
    f.ack(&wake.offered);
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    f.post("UserPromptSubmit", &prompt("go on", "p-2"));
    f.post("Stop", &stop("p-1"));
    f.post("Stop", &stop("p-2"));
    // Only the turn under way ended: one boundary, which a wake outlasts.
    assert_eq!(f.mail().last().cloned(), Some(step("emitted", json!({}))));
}

impl Fixture {
    /// Which deadline waits on `message`'s ack: none once it is acked or requeued.
    fn ack_deadline(&self, message: &str) -> Option<u64> {
        let mail = self.shared.hooks.mailbox.of(&self.agent);
        self.runtime.block_on(async {
            let mail = mail.lock().await;
            mail.unacked.get(message).map(|unacked| unacked.deadline.id)
        })
    }

    /// Folds the agent's queued mail into its turn `prompt` directly, and reads `message`'s ack
    /// deadline before letting the agent's mail go, so no deadline can have come due since: the
    /// offers made, and that deadline.
    fn fold_reading_deadline(&self, prompt: &str, message: &str) -> (Vec<String>, Option<u64>) {
        let mailbox = &self.shared.hooks.mailbox;
        self.runtime.block_on(async {
            let mut mail = mailbox.held(&self.agent).await.unwrap();
            let folded = mailbox
                .hand(&self.shared, &self.agent, &mut mail, Some(prompt), None)
                .await
                .unwrap()
                .unwrap();
            let deadline = mail.unacked.get(message).map(|unacked| unacked.deadline.id);
            let offered = folded.offered.iter().map(ToString::to_string).collect();
            (offered, deadline)
        })
    }

    /// Folds the agent's queued mail into its turn `prompt` directly, its client taking the reply
    /// only up to `by`.
    fn fold_by(&self, prompt: &str, by: Instant) -> Reply {
        let mailbox = &self.shared.hooks.mailbox;
        let folded = self
            .runtime
            .block_on(mailbox.fold(&self.shared, &self.agent, prompt, Some(by)))
            .unwrap();
        Reply {
            exit: folded.exit_code.to_string(),
            offered: folded.offered.iter().map(ToString::to_string).collect(),
            stdout: folded.stdout,
            stderr: folded.stderr,
        }
    }
}

#[test]
fn takes_a_folds_ack_late_while_its_turn_runs_and_delivers_it_once_when_the_turn_stops() {
    let f = fixture(Deadlines {
        ack: SHORT,
        ..long()
    });
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    let id = f.send("hello");
    let (offered, first) = f.fold_reading_deadline("p-1", &id);
    let came_due = f.until(|| f.ack_deadline(&id) != first);
    f.ack(&offered);
    f.post("Stop", &stop("p-1"));
    let _held = f.hold(&idle());
    assert_eq!(
        (
            first.is_some(),
            came_due,
            f.mail().split_off(1),
            f.shared.hooks.waiters.holds(&f.agent),
        ),
        (
            true,
            true,
            vec![
                step("offered", json!({ "promptId": "p-1" })),
                step("emitted", json!({})),
                step("delivered", json!({})),
            ],
            true,
        )
    );
}

#[test]
fn requeues_a_fold_never_acked_once_its_turn_ends_however_it_ends_and_wakes_the_agent_with_it() {
    let ended_by = |end: &dyn Fn(&Fixture)| {
        let f = fixture(long());
        f.post("UserPromptSubmit", &prompt("go", "p-1"));
        let id = f.send("hello");
        let fold = f.post("PostToolUse", &tool_done("p-1"));
        end(&f);
        let after_the_end = f.mail().split_off(1);
        // A waiter offered nothing is answered only at the test's deadline: not waited on.
        let requeued = after_the_end.contains(&requeued("not_written"));
        let again = requeued.then(|| f.answered(f.hold(&idle()))).flatten();
        (
            fold.offered.len(),
            after_the_end,
            again.map(|r| r.stderr.contains(&format!("possible re-delivery of {id}"))),
        )
    };
    let stopped = ended_by(&|f| drop(f.post("Stop", &stop("p-1"))));
    let failed = ended_by(&|f| drop(f.post("StopFailure", &stop_failure("p-1"))));
    let cut_short = ended_by(&|f| drop(f.post("UserPromptSubmit", &prompt("next", "p-2"))));
    let requeued_at_the_end = (
        1,
        vec![
            step("offered", json!({ "promptId": "p-1" })),
            requeued("not_written"),
        ],
        Some(true),
    );
    assert_eq!(
        (stopped, failed, cut_short),
        (
            requeued_at_the_end.clone(),
            requeued_at_the_end.clone(),
            requeued_at_the_end
        )
    );
}

#[test]
fn requeues_a_fold_whose_turn_never_ends_once_its_ack_deadline_has_waited_out_the_turn() {
    let f = fixture(Deadlines {
        ack: SHORT,
        unseen: SHORT,
        wakes_after: Duration::ZERO,
    });
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    f.send("hello");
    let since = Instant::now();
    f.post("PostToolUse", &tool_done("p-1"));
    let requeued_in_time = f.until(|| f.steps().contains(&"requeued".to_owned()));
    let took = since.elapsed();
    assert_eq!(
        (requeued_in_time, f.mail().split_off(1)),
        (
            true,
            vec![
                step("offered", json!({ "promptId": "p-1" })),
                requeued("not_written"),
            ]
        )
    );
    // Its ack's own deadline, then as many more as a wake waits out a turn under way.
    let backstop = SHORT * (1 + UNSEEN_TURN_CHECKS);
    assert!(took >= backstop, "requeued after {took:?}");
}

#[test]
fn hands_a_fold_nothing_once_its_client_has_stopped_waiting_and_leaves_the_mail_for_the_next() {
    let f = fixture(long());
    f.post("UserPromptSubmit", &prompt("go", "p-1"));
    f.send("hello");
    let gone = Instant::now()
        .checked_sub(Duration::from_millis(1))
        .unwrap();
    let late = f.fold_by("p-1", gone);
    let after_the_late_one = f.steps();
    let next = f.fold_by("p-1", Instant::now() + DEADLINE);
    assert_eq!(
        (
            late.offered.len(),
            late.stdout.is_empty(),
            after_the_late_one,
            next.offered.len(),
            next.stdout.contains("hello"),
        ),
        (0, true, vec!["queued".to_owned()], 1, true)
    );
}

#[test]
fn nudges_the_views_as_a_turn_starts_or_ends_and_not_for_one_already_so() {
    let nudge = crate::nudge::Nudge::default();
    let mailbox = Mailbox::new(
        Arc::new(Waiters::nudging(nudge.clone())),
        Deadlines::default(),
    );
    let agent = AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ab").unwrap();
    let mut seen = vec![nudge.was_nudged()];
    mailbox.set_turn(&agent, "p-1");
    seen.push(nudge.was_nudged());
    mailbox.set_turn(&agent, "p-2");
    seen.push(nudge.was_nudged());
    mailbox.clear_turn(&agent);
    seen.push(nudge.was_nudged());
    mailbox.clear_turn(&agent);
    seen.push(nudge.was_nudged());
    assert_eq!(seen, [false, true, false, true, false]);
}

/// A report of an opencode agent's starter: the agent is at work, and has the messages `ids`.
fn messages_taken(session: &str, ids: &[&str]) -> Value {
    json!({ "session_id": session, "active": [session], "messages": ids })
}

#[test]
fn delivers_what_a_hook_says_its_harness_took_acked_or_not_and_once() {
    for acked in [true, false] {
        let f = taking(long());
        let held = f.hold(&json!({ "session_id": "ses_session-1" }));
        let id = f.send("hello");
        let handed = f.answered(held).unwrap();
        if acked {
            f.ack(&handed.offered);
        }
        f.post("State", &messages_taken("ses_session-1", &[&id]));
        f.post("State", &messages_taken("ses_session-1", &[&id]));
        f.ack(&handed.offered);
        assert_eq!(
            f.steps(),
            ["queued", "offered", "emitted", "delivered"],
            "acked: {acked}"
        );
    }
}

#[test]
fn delivers_nothing_for_an_id_the_agent_was_never_sent() {
    let f = taking(long());
    let held = f.hold(&json!({ "session_id": "ses_session-1" }));
    f.send("hello");
    f.answered(held).unwrap();
    let unsent = "msg_01900000000070008000000000000009";
    let said = messages_taken("ses_session-1", &[unsent, "", "x"]);
    let answer = f.post("State", &said).stdout;
    assert!(!answer.is_empty(), "the starter would say it again");
    assert_eq!(f.steps(), ["queued", "offered"]);
}

#[test]
fn delivers_what_an_agent_took_as_it_went_over_to_another_session() {
    let f = taking(long());
    let held = f.hold(&json!({ "session_id": "ses_session-1" }));
    let id = f.send("hello");
    f.answered(held).unwrap();
    f.post("State", &messages_taken("ses_other", &[&id]));
    assert_eq!(f.steps(), ["queued", "offered", "requeued", "delivered"]);
}

#[test]
fn records_the_work_a_message_began_before_its_delivery_and_the_end_of_it_after() {
    let f = taking(long());
    let held = f.hold(&json!({ "session_id": "ses_session-1" }));
    let id = f.send("hello");
    f.answered(held).unwrap();
    f.post("State", &messages_taken("ses_session-1", &[&id]));
    let over = json!({ "session_id": "ses_session-1", "active": [] });
    f.post("State", &over);
    let reader = f.shared.store.reader().unwrap();
    let events = reader.reads().events(0, 1000).unwrap();
    let said = events.iter().filter_map(|e| match e.kind.as_str() {
        "mailbox.delivered" => Some(json!("delivered")),
        "agent.activity" => {
            let doing: Value = serde_json::from_str(&e.payload).unwrap();
            Some(doing["value"].clone())
        }
        _ => None,
    });
    let said: Vec<_> = said.collect();
    assert_eq!(said, ["working", "delivered", "idle"]);
}

#[test]
fn delivers_no_other_agents_message_on_an_agents_word() {
    let mut f = taking(long());
    let held = f.hold(&json!({ "session_id": "ses_session-1" }));
    let its = f.send("for it");
    f.answered(held).unwrap();
    let agents = f.shared.agents.clone().unwrap();
    let other = asked("launch-2", HarnessId::ClaudeCode);
    let other = f.runtime.block_on(agents.launch(&other)).unwrap().agent_id;
    let own = std::mem::replace(&mut f.agent, other.clone());
    let others = f.send("for the other");
    f.agent = own;
    // The fake gives both terminals one pid, which would leave whose report it is in doubt.
    let close = write(&f.shared.store, move |w| {
        let close = "UPDATE terminals SET state = 'closed' WHERE agent_session_id = ?";
        Ok(w.connection().execute(close, [other.as_str()])?)
    });
    assert_eq!(f.runtime.block_on(close), Ok(1));
    f.post("State", &messages_taken("ses_session-1", &[&others, &its]));
    let steps = ["queued", "offered", "queued", "emitted", "delivered"];
    assert_eq!(f.steps(), steps);
}

#[test]
fn offers_a_requeued_message_to_nobody_once_its_harness_says_it_has_it() {
    let f = taking(Deadlines {
        ack: SHORT,
        ..long()
    });
    let wait = json!({ "session_id": "ses_session-1" });
    let held = f.hold(&wait);
    let id = f.send("hello");
    f.answered(held).unwrap();
    assert!(f.until(|| f.steps().len() == 3), "{:?}", f.steps());
    f.post("State", &messages_taken("ses_session-1", &[&id]));
    let next = f.hold(&wait);
    assert!(!next.is_finished(), "the next wait was answered");
    assert_eq!(f.steps(), ["queued", "offered", "requeued", "delivered"]);
}
