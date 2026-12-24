//! What an agent's hooks say of its going quiet, each agent looked at at once rather than after a
//! wait.

use super::*;
use crate::hooks::quiet;

/// How long a test waits for the task that watches.
const SETTLES: Duration = Duration::from_secs(5);

fn hook(event: &str, more: &Value) -> Value {
    let mut payload = json!({ "hook_event_name": event, "session_id": "session-1" });
    let fields = payload.as_object_mut().unwrap();
    fields.extend(more.as_object().unwrap().clone());
    payload
}

fn tool(event: &str, id: &str) -> Value {
    let call = json!({
        "tool_name": "Bash", "tool_use_id": id, "tool_input": { "command": "true" },
        "tool_response": {},
    });
    hook(event, &call)
}

fn subagent(event: &str) -> Value {
    hook(
        event,
        &json!({ "agent_id": "s1", "agent_type": "general-purpose" }),
    )
}

fn status_line(dollars: f64) -> Value {
    json!({ "session_id": "session-1", "cost": { "total_cost_usd": dollars } })
}

impl Fixture {
    fn hooked(&self, payload: &Value) {
        let event = payload["hook_event_name"].as_str().unwrap_or(STATUS_LINE);
        self.hook(event, payload, its_tui());
    }

    /// Looks at the agent now; how many items have said it had gone quiet, and how many of them
    /// closed.
    fn looked(&self) -> (usize, usize) {
        runtime().block_on(quiet::look_now(&self.shared));
        self.told()
    }

    fn told(&self) -> (usize, usize) {
        let opened = self.of("attention.opened");
        let quiet = opened.iter().filter(|item| item["kind"] == "quiet").count();
        (quiet, self.of("attention.closed").len())
    }
}

/// Whether an agent has gone quiet once it stops after `hooks`.
fn quiet_after(hooks: &[Value]) -> bool {
    let f = fixture();
    f.hooked(&prompt("session-1"));
    for payload in hooks {
        f.hooked(payload);
    }
    f.looked() == (1, 0)
}

#[test]
fn tells_of_an_agent_that_stopped_in_its_turn_with_no_call_of_its_open() {
    assert_eq!(
        [
            quiet_after(&[]),
            quiet_after(&[tool("PreToolUse", "a"), tool("PostToolUse", "a")]),
            quiet_after(&[subagent("SubagentStart"), subagent("SubagentStop")]),
        ],
        [true; 3]
    );
}

#[test]
fn tells_nothing_of_an_agent_with_a_call_or_a_subagent_open_or_its_turn_over() {
    let (a, b) = (tool("PreToolUse", "a"), tool("PreToolUse", "b"));
    assert_eq!(
        [
            quiet_after(&[a.clone(), b, tool("PostToolUse", "b")]),
            quiet_after(&[subagent("SubagentStart")]),
            quiet_after(&[stop_in("session-1")]),
        ],
        [false; 3]
    );
}

#[test]
fn tells_once_each_time_an_agent_stops_and_closes_the_item_when_it_goes_on() {
    let f = fixture();
    f.hooked(&prompt("session-1"));
    let stopped = [f.looked(), f.looked()];
    f.hooked(&tool("PreToolUse", "a"));
    let went_on = f.told();
    f.hooked(&tool("PostToolUse", "a"));
    assert_eq!(
        (stopped, went_on, f.looked()),
        ([(1, 0); 2], (1, 1), (2, 1))
    );
}

#[test]
fn takes_no_other_sessions_hook_for_a_step_of_the_agents() {
    let f = fixture();
    f.hooked(&prompt("session-1"));
    f.looked();
    let mut other = tool("PreToolUse", "a");
    other["session_id"] = json!("other");
    f.hooked(&other);
    assert_eq!(f.told(), (1, 0));
}

#[test]
fn takes_a_status_line_for_a_step_only_once_it_shows_more_spent() {
    let f = fixture();
    f.hooked(&prompt("session-1"));
    f.hooked(&status_line(0.1));
    f.looked();
    f.hooked(&status_line(0.1));
    let same = f.told();
    f.hooked(&status_line(0.2));
    assert_eq!((same, f.told()), ((1, 0), (1, 1)));
}

#[test]
fn waits_for_a_used_up_limit_to_reset_before_it_tells() {
    let f = fixture();
    let resets = jiff::Timestamp::now().as_second() + 3600;
    let mut spent = status_line(0.1);
    spent["rate_limits"] = json!({ "five_hour": { "used_percentage": 100, "resets_at": resets } });
    f.hooked(&prompt("session-1"));
    f.hooked(&spent);
    assert_eq!(f.looked(), (0, 0));
}

#[test]
fn closes_the_item_the_last_daemon_left_at_the_agents_next_step_but_not_at_its_waiters_word() {
    let f = fixture();
    f.set_state("running");
    let agent = f.agent.clone();
    let harnesses = production_for_test();
    runtime().block_on(async {
        write(&f.shared.store, move |w| w.went_quiet(&agent, "s"))
            .await
            .unwrap();
        f.shared
            .hooks
            .restarted(&f.shared.store, &harnesses)
            .await
            .unwrap();
        quiet::take_over(&f.shared).await;
    });
    f.wait(&stop_in("session-1"), its_tui());
    let repeated = f.told();
    f.hooked(&tool("PostToolUse", "a"));
    assert_eq!((repeated, f.told()), ((1, 0), (1, 1)));
}

#[test]
fn closes_an_item_the_human_opened_again_once_the_agent_that_went_on_takes_another_step() {
    let f = fixture();
    let open = || {
        let reader = f.shared.store.reader().unwrap();
        let items = reader.reads().open_attention(f.agent.as_str()).unwrap();
        items.first().map(|item| item.id.to_string())
    };
    let key = |key: &str| Bytes::from(json!({ "idempotencyKey": key }).to_string());
    f.hooked(&prompt("session-1"));
    f.looked();
    let item = open().unwrap();
    runtime().block_on(crate::attention::dismiss(
        State(f.shared.clone()),
        crate::routes::PathId(item.clone()),
        key("dismiss"),
    ));
    f.hooked(&tool("PreToolUse", "a"));
    let dismissed = open();
    runtime().block_on(crate::needs::reopen(
        State(f.shared.clone()),
        crate::routes::PathId(item.clone()),
        None,
        axum::http::HeaderMap::new(),
        key("reopen"),
    ));
    let reopened = open();
    f.hooked(&tool("PostToolUse", "a"));
    assert_eq!((dismissed, reopened, open()), (None, Some(item), None));
}

#[test]
fn tells_nothing_of_an_agent_the_daemon_restarted_under_until_its_turn_ends() {
    let f = fixture();
    let harnesses = production_for_test();
    runtime()
        .block_on(f.shared.hooks.restarted(&f.shared.store, &harnesses))
        .unwrap();
    f.hooked(&tool("PostToolUse", "a"));
    let in_it = f.looked();
    f.hooked(&prompt("session-1"));
    assert_eq!((in_it, f.looked()), ((0, 0), (1, 0)));
}

#[test]
fn tells_by_itself_once_the_time_has_passed() {
    let f = fixture();
    // The store says it works before the step whose time passes: a step is heard before what it
    // says is stored, and 1 ms can pass between them.
    f.hooked(&prompt("session-1"));
    f.hooked(&tool("PreToolUse", "t1"));
    assert_eq!(f.looked(), (0, 0));
    let stop = tokio_util::sync::CancellationToken::new();
    let task = quiet::follow(f.shared.clone(), Duration::from_millis(1), stop);
    let ended = tool("PostToolUse", "t1");
    let hook = f.request(HOOK_PROTOCOL_VERSION, "PostToolUse", &ended);
    let peer = Some(its_tui());
    let told = async {
        taken(
            &f.shared,
            hook,
            None,
            peer,
            Connection::default(),
            Instant::now(),
        )
        .await;
        while f.told().0 == 0 {
            tokio::time::sleep(POLL).await;
        }
    };
    let told = runtime().block_on(async {
        tokio::select! {
            () = task => false,
            told = tokio::time::timeout(SETTLES, told) => told.is_ok(),
        }
    });
    assert_eq!((told, f.told()), (true, (1, 0)));
}
