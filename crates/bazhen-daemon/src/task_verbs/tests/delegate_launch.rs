//! `POST /v1/tasks/delegate` with `launch`, its cases ported from the TypeScript daemon's tests.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use axum::response::Response;

use super::delegate::{coordinated, delegate_as, delegating, kept, subtask, tasks};
use super::*;
use crate::agents::Agents;
use crate::config::LaunchLimits;
use crate::mail::tests::fixture_with;
use crate::routes::Shared;
use crate::terminals::fake::Held;

/// A delegation of "Pin Node" as `role` to an agent launched for it, from `from` when it names
/// one.
fn launching(key: &str, role: &str, from: Option<&str>) -> Value {
    let mut body = delegating(key, "unused", role, from);
    body.as_object_mut().unwrap().remove("agentId");
    body["launch"] = json!({ "harness": "claude-code" });
    body
}

/// The fixture, its agents' launches held to these limits.
fn limited(max_launched: u64, max_depth: u64) -> Fixture {
    fixture_with(
        pull(),
        LaunchLimits {
            max_launched,
            max_depth,
        },
        100,
    )
}

/// How many agents the store knows.
fn agents(f: &Fixture) -> i64 {
    sql(f, |db| {
        db.query_row("SELECT count(*) FROM agent_sessions", (), |row| row.get(0))
    })
}

/// The agent the subtask's assignment went to.
fn assignee(f: &Fixture, answer: &(u16, Value)) -> AgentId {
    assert_eq!(answer.0, 200, "{}", answer.1);
    let id = answer.1["assignmentId"].as_str().unwrap().to_owned();
    let agent: String = sql(f, move |db| {
        db.query_row(
            "SELECT agent_session_id FROM assignments WHERE id = ?",
            [id],
            |row| row.get(0),
        )
    });
    AgentId::parse(&agent).unwrap()
}

/// What an agent was launched as: its launcher, directory, name and role.
fn launched(
    f: &Fixture,
    agent: &AgentId,
) -> (Option<String>, String, Option<String>, Option<String>) {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT launched_by, cwd, name, role FROM agent_sessions WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
    })
}

/// Each open escalation's agent, task and summary, oldest first.
fn escalations(f: &Fixture) -> Vec<(String, Option<String>, String)> {
    sql(f, |db| {
        db.prepare(
            "SELECT agent_session_id, task_id, summary FROM attention_items
             WHERE kind = 'escalation' AND state = 'open' ORDER BY created_event_id",
        )?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
    })
}

/// Creates held at the runtime, each until the test lets it through.
fn hold(f: &Fixture) -> Held {
    let held = Held::shut();
    let holding = held.clone();
    f.fake.set(|state| state.hold_creates = Some(holding));
    held
}

/// The delegation `body` asks for, as `caller`, as a request the test runs alongside others.
fn delegated(f: &Fixture, caller: &AgentId, body: &Value) -> tokio::task::JoinHandle<Response> {
    let (shared, caller, body) = (f.shared.clone(), caller.clone(), body.to_string());
    f.runtime.spawn(async move {
        delegate(
            State(shared),
            Some(Extension(Caller(Some(caller)))),
            Bytes::from(body),
        )
        .await
    })
}

/// What a response answered.
async fn answered(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// How long a test waits for what it awaits, by the host's clock: the runtime's is paused, and
/// jumps ahead whenever it idles.
const BOUND: std::time::Duration = std::time::Duration::from_secs(10);

/// `future`'s output, failing the test, saying it was `awaited`, once [`BOUND`] passes first.
/// The host's clock bounds it from a thread of its own, so the runtime still idles meanwhile.
async fn bounded<T>(awaited: &str, future: impl std::future::Future<Output = T>) -> T {
    let (elapsed, passed) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(BOUND);
        let _ = elapsed.send(());
    });
    tokio::select! {
        out = future => out,
        _ = passed => panic!("{awaited} didn't come within {BOUND:?}"),
    }
}

/// Until the next create held reaches the runtime.
async fn reached(held: &Held) {
    bounded("a create reaching the runtime", held.reached()).await;
}

/// What the request `asked` answered.
async fn joined(asked: tokio::task::JoinHandle<Response>) -> (u16, Value) {
    answered(bounded("the request's answer", asked).await.unwrap()).await
}

/// The agent launched last.
async fn newest(shared: &Shared) -> AgentId {
    let id: String = shared
        .store
        .run(|store| {
            store.write(|w| {
                Ok::<_, AppendError>(w.connection().query_row(
                    "SELECT id FROM agent_sessions ORDER BY created_event_id DESC LIMIT 1",
                    (),
                    |row| row.get(0),
                )?)
            })
        })
        .await
        .unwrap()
        .unwrap();
    AgentId::parse(&id).unwrap()
}

/// Until a command waits behind the one holding agent `id`'s turn, failing once [`BOUND`]
/// passes: it yields rather than awaits, so the host's clock is read between.
async fn until_waiting(shared: &Shared, id: &AgentId) {
    let agents = Arc::clone(shared.agents.as_ref().unwrap());
    let deadline = std::time::Instant::now() + BOUND;
    while !agents.waits_on(id.as_str()) {
        assert!(
            std::time::Instant::now() < deadline,
            "no command waited for {id}'s turn within {BOUND:?}"
        );
        tokio::task::yield_now().await;
    }
}

/// Cancels the human's task `task`, as the human.
async fn cancel(shared: &Shared, task: &str) {
    let body = json!({ "idempotencyKey": format!("cancel-{task}"), "outcome": "cancelled" });
    let response = finish(
        State(shared.clone()),
        Some(Extension(Caller(None))),
        PathId(task.to_owned()),
        Bytes::from(body.to_string()),
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
}

/// The launch a delegation keyed `key` by `by` makes, as it asks for it.
fn launch_of(f: &Fixture, key: &str, by: &AgentId) -> LaunchAgentRequest {
    let cwd = launched(f, by).1;
    LaunchAgentRequest {
        idempotency_key: format!("{key}:launch:{by}"),
        harness: HarnessId::ClaudeCode,
        cwd,
        project: None,
        theme: None,
        name: None,
        role: Some(Role::worker()),
        compact_window_tokens: None,
        model: None,
        permission_mode: None,
        session: None,
    }
}

/// What the human is told of an agent `by` launched for a delegation that was then refused.
fn unworked(by: &AgentId, why: &str) -> String {
    format!(
        "{by} launched this agent to delegate \"Pin Node\" to it, but the delegation was then \
         refused ({why}). Close it if it isn't needed."
    )
}

#[test]
fn launches_one_in_the_delegators_directory_recording_who_launched_it_and_mails_it_the_brief() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    let worker = assignee(&f, &answer);
    let (by, cwd, _, _) = launched(&f, &worker);
    let to = f.to.as_str();
    assert_eq!(
        (
            by,
            cwd,
            bodies(&f).last().unwrap().contains("Pin Node 24 in CI."),
            kept(&f, "d")
        ),
        (
            Some(to.to_owned()),
            real(&root_of(&f, &f.to)),
            true,
            format!(
                r#"{{"caller":"{to}","launch":{{"harness":"claude-code"}},"role":"worker","title":"Pin Node","brief":"Pin Node 24 in CI."}}"#
            )
        )
    );
}

#[test]
fn launches_and_delegates_once_for_a_repeated_request_the_cap_notwithstanding() {
    let f = limited(1, 3);
    coordinated(&f, "p", &f.to);
    let body = launching("d", "worker", None);
    let first = delegate_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    let count = agents(&f);
    assert_eq!(
        (delegate_as(&f, Some(&f.to), &body), agents(&f)),
        (first, count)
    );
}

#[test]
fn refuses_past_the_cap_of_open_agents_it_launched_until_one_closes() {
    let f = limited(1, 3);
    coordinated(&f, "p", &f.to);
    let first = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching("d1", "worker", None)),
    );
    let count = agents(&f);
    let past = refused(&delegate_as(
        &f,
        Some(&f.to),
        &launching("d2", "worker", None),
    ));
    let after = agents(&f);
    f.set_state(&first, "closed");
    assert_eq!(
        (
            past,
            after,
            delegate_as(&f, Some(&f.to), &launching("d3", "worker", None)).0
        ),
        (
            (
                409,
                "1 agents you launched are still open, the most at once (1): close one you no \
                 longer need to launch another"
                    .to_owned()
            ),
            count,
            200
        )
    );
}

#[test]
fn refuses_past_the_terminal_budget_launching_and_delegating_nothing() {
    let f = fixture_with(pull(), LaunchLimits::default(), 2);
    coordinated(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(
        (
            answer.0,
            answer.1["error"].clone(),
            (agents(&f), tasks(&f).len())
        ),
        (409, json!("terminal_limit"), before)
    );
}

#[test]
fn refuses_an_agent_that_was_itself_launched_as_deep_as_launches_may_go() {
    let f = limited(5, 1);
    coordinated(&f, "p", &f.to);
    let answer = delegate_as(&f, Some(&f.to), &launching("d1", "lead", None));
    let lead = assignee(&f, &answer);
    let sub = subtask(&answer);
    assert_eq!(
        refused(&delegate_as(
            &f,
            Some(&lead),
            &launching("d2", "worker", Some(&sub))
        )),
        (
            409,
            "you were launched 1 launches down, the deepest that may launch: delegate to an \
             agent that is already running"
                .to_owned()
        )
    );
}

#[test]
fn launches_nothing_for_a_delegation_it_would_refuse_anyway() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    assert_eq!(
        (
            refused(&delegate_as(
                &f,
                Some(&f.peer),
                &launching("d", "worker", None)
            )),
            agents(&f)
        ),
        (
            (
                409,
                "say which task to delegate from: it coordinates or leads no task".to_owned()
            ),
            count
        )
    );
}

#[test]
fn delegates_nothing_when_the_launch_fails() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    f.fake
        .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(
        (answer.0, answer.1["error"].clone(), tasks(&f).len()),
        (502, json!("launch_failed"), 1)
    );
}

#[test]
fn launches_and_delegates_once_for_a_request_repeated_while_its_launch_starts() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    let (first, again) = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f.shared).await;
        let again = delegated(&f, &f.to, &body);
        until_waiting(&f.shared, &starting).await;
        held.go.add_permits(1);
        (joined(first).await, joined(again).await)
    });
    let subtasks = tasks(&f).len() - 1;
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!((again, agents(&f), subtasks), (first, count + 1, 1));
}

#[test]
fn delegates_nothing_for_a_request_repeated_while_its_launch_fails() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    f.fake
        .set(|state| state.creates_refused = Some(crate::terminals::fake::refused()));
    let body = launching("d", "worker", None);
    let both = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f.shared).await;
        let again = delegated(&f, &f.to, &body);
        until_waiting(&f.shared, &starting).await;
        held.go.add_permits(1);
        [joined(first).await.0, joined(again).await.0]
    });
    assert_eq!(
        (both, tasks(&f).len(), agents(&f)),
        ([502, 502], 1, count + 1)
    );
}

#[test]
fn launches_for_a_brief_whose_mail_is_past_the_limit_cutting_it_short_in_the_mail() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    // The brief's mail to a running agent is as long as the one a launched agent gets.
    subtask(&delegate_as(
        &f,
        Some(&f.to),
        &delegating("m", f.peer.as_str(), "worker", None),
    ));
    let around = length(bodies(&f).last().unwrap()) - length("Pin Node 24 in CI.");
    let with = |key: &str, brief: usize| {
        let mut body = launching(key, "worker", None);
        body["brief"] = json!("x".repeat(brief));
        body
    };
    let at = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &with("d1", MAIL_LIMIT - around),
    ));
    let at_mail = bodies(&f).pop().unwrap();
    let count = agents(&f);
    let past = subtask(&delegate_as(
        &f,
        Some(&f.to),
        &with("d2", MAIL_LIMIT - around + 1),
    ));
    let past_mail = bodies(&f).pop().unwrap();
    let cut = |task: &str| crate::task_mail::brief_cut(&TaskId::parse(task).unwrap());
    assert_eq!(
        (
            (at_mail.contains(&cut(&at)), length(&at_mail)),
            (
                past_mail.contains(&cut(&past)),
                length(&past_mail) <= MAIL_LIMIT
            ),
            agents(&f)
        ),
        ((false, MAIL_LIMIT), (true, true), count + 1)
    );
}

#[test]
fn holds_the_cap_for_a_launch_still_on_its_way_so_two_at_once_cant_both_pass_it() {
    let f = limited(1, 3);
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let (first, second) = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &launching("d1", "worker", None));
        reached(&held).await;
        let second = delegated(&f, &f.to, &launching("d2", "worker", None));
        let second = bounded("the second request's answer", async {
            tokio::select! {
                answer = second => answered(answer.unwrap()).await,
                () = held.reached() => panic!("a second launch reached the runtime past the cap"),
            }
        })
        .await;
        held.go.add_permits(1);
        (joined(first).await.0, second)
    });
    assert_eq!(
        (first, refused(&second), agents(&f)),
        (
            200,
            (
                409,
                "1 agents you launched are still open, the most at once (1): close one you no \
                 longer need to launch another"
                    .to_owned()
            ),
            count + 1
        )
    );
}

#[test]
fn counts_a_launch_on_its_way_as_the_one_agent_it_records_not_twice() {
    let f = limited(2, 3);
    coordinated(&f, "p", &f.to);
    let held = hold(&f);
    let to = f.to.as_str().to_owned();
    let (starting, both) = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &launching("d1", "worker", None));
        reached(&held).await;
        let starting: i64 = f
            .shared
            .store
            .run(move |store| {
                store.write(|w| {
                    Ok::<_, AppendError>(w.connection().query_row(
                        "SELECT count(*) FROM agent_sessions WHERE launched_by = ?",
                        [to],
                        |row| row.get(0),
                    )?)
                })
            })
            .await
            .unwrap()
            .unwrap();
        let mut second = delegated(&f, &f.to, &launching("d2", "reviewer", None));
        bounded("the second launch reaching the runtime", async {
            tokio::select! {
                () = held.reached() => {}
                answer = &mut second => {
                    let answer = answered(answer.unwrap()).await;
                    panic!("the second launch was answered before it started: {answer:?}");
                }
            }
        })
        .await;
        held.go.add_permits(2);
        (starting, [joined(first).await.0, joined(second).await.0])
    });
    assert_eq!((starting, both), (1, [200, 200]));
}

#[test]
fn replays_a_launch_a_crash_left_undelegated_rather_than_counting_it_against_the_cap() {
    let f = limited(1, 3);
    coordinated(&f, "p", &f.to);
    let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
    let request = launch_of(&f, "d", &f.to);
    let left = f
        .runtime
        .block_on(agents_of.launch_by(&request, &f.to))
        .unwrap()
        .agent_id;
    let count = agents(&f);
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!((assignee(&f, &answer), agents(&f)), (left, count));
}

#[test]
fn launches_the_agent_under_the_name_the_delegation_asks_for() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let mut body = launching("d", "worker", None);
    body["launch"]["name"] = json!("notes");
    let worker = assignee(&f, &delegate_as(&f, Some(&f.to), &body));
    let (by, _, name, _) = launched(&f, &worker);
    assert_eq!(
        (by, name),
        (Some(f.to.as_str().to_owned()), Some("notes".to_owned()))
    );
}

/// The permission mode an agent was launched in.
fn mode_of(f: &Fixture, agent: &AgentId) -> Option<String> {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT permission_mode FROM agent_sessions WHERE id = ?",
            [id],
            |row| row.get(0),
        )
    })
}

/// The fixture's delegator, as though it had been launched in `mode`.
fn delegating_in(f: &Fixture, mode: &str) {
    let (id, mode) = (f.to.as_str().to_owned(), mode.to_owned());
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET permission_mode = ? WHERE id = ?",
            [mode, id],
        )
    });
}

#[test]
fn launches_its_agent_in_the_delegators_own_permission_mode_and_in_none_for_one_with_none() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let unmoded = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching("d1", "worker", None)),
    );
    delegating_in(&f, "plan");
    let planned = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching("d2", "worker", None)),
    );
    assert_eq!(
        (mode_of(&f, &unmoded), mode_of(&f, &planned)),
        (None, Some("plan".to_owned()))
    );
}

#[test]
fn refuses_a_delegation_to_a_harness_without_the_delegators_permission_mode_launching_nothing() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    delegating_in(&f, "plan");
    let count = agents(&f);
    let mut body = launching("d", "worker", None);
    body["launch"]["harness"] = json!("codex");
    assert_eq!(
        (refused(&delegate_as(&f, Some(&f.to), &body)), agents(&f)),
        (
            (
                400,
                format!(
                    "{} runs in permission mode plan, which codex doesn't take, so it can't \
                     delegate to a launch on it",
                    f.to
                )
            ),
            count
        )
    );
}

#[test]
fn launches_it_in_the_role_it_is_delegated_so_it_isnt_sent_that_roles_prompt_again() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let before = bodies(&f).len();
    let reviewer = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching("d", "reviewer", None)),
    );
    let told: Vec<String> = bodies(&f).split_off(before);
    assert_eq!(
        (
            launched(&f, &reviewer).3,
            told.iter()
                .filter(|m| m.starts_with("## Your role"))
                .count(),
            told.len()
        ),
        (Some("reviewer".to_owned()), 0, 1)
    );
}

#[test]
fn tells_the_human_of_an_agent_launched_for_a_delegation_refused_while_it_started() {
    let f = fixture(pull());
    let (parent, _) = coordinated(&f, "p", &f.to);
    let held = hold(&f);
    let (answer, started) = f.runtime.block_on(async {
        let asked = delegated(&f, &f.to, &launching("d", "worker", Some(&parent)));
        reached(&held).await;
        let started = newest(&f.shared).await;
        cancel(&f.shared, &parent).await;
        held.go.add_permits(1);
        (joined(asked).await, started)
    });
    assert_eq!(
        (refused(&answer), escalations(&f)),
        (
            (409, "the task is cancelled".to_owned()),
            vec![(
                started.as_str().to_owned(),
                None,
                unworked(&f.to, "the task is cancelled")
            )]
        )
    );
}

#[test]
fn tells_the_human_once_of_an_agent_two_requests_launched_for_one_delegation_refused() {
    let f = fixture(pull());
    let (parent, _) = coordinated(&f, "p", &f.to);
    let held = hold(&f);
    let body = launching("d", "worker", Some(&parent));
    let both = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &body);
        reached(&held).await;
        let started = newest(&f.shared).await;
        let again = delegated(&f, &f.to, &body);
        until_waiting(&f.shared, &started).await;
        cancel(&f.shared, &parent).await;
        held.go.add_permits(1);
        [joined(first).await.0, joined(again).await.0]
    });
    assert_eq!((both, escalations(&f).len()), ([409, 409], 1));
}

#[test]
fn tells_the_human_of_an_agent_another_request_launched_when_this_ones_delegation_is_refused() {
    let f = fixture(pull());
    let (parent, _) = coordinated(&f, "p", &f.to);
    let held = hold(&f);
    let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
    let request = launch_of(&f, "d", &f.to);
    let to = f.to.clone();
    let (answer, started) = f.runtime.block_on(async {
        // The launch alone, as a crash between it and its delegation leaves it.
        let launch = f
            .runtime
            .spawn(async move { agents_of.launch_by(&request, &to).await });
        reached(&held).await;
        let started = newest(&f.shared).await;
        let asked = delegated(&f, &f.to, &launching("d", "worker", Some(&parent)));
        until_waiting(&f.shared, &started).await;
        cancel(&f.shared, &parent).await;
        held.go.add_permits(1);
        bounded("the launch's answer", launch)
            .await
            .unwrap()
            .unwrap();
        (joined(asked).await, started)
    });
    assert_eq!(
        (answer.0, escalations(&f)),
        (
            409,
            vec![(
                started.as_str().to_owned(),
                None,
                unworked(&f.to, "the task is cancelled")
            )]
        )
    );
}

#[test]
fn tells_the_human_nothing_of_a_launched_agent_gone_or_given_work_since() {
    let gone = {
        let f = fixture(pull());
        coordinated(&f, "p", &f.to);
        let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
        let request = launch_of(&f, "d", &f.to);
        let left = f
            .runtime
            .block_on(agents_of.launch_by(&request, &f.to))
            .unwrap()
            .agent_id;
        f.set_state(&left, "closed");
        let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
        (answer.0, escalations(&f).len())
    };
    let working = {
        let f = fixture(pull());
        coordinated(&f, "p", &f.to);
        let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
        let request = launch_of(&f, "d", &f.to);
        let left = f
            .runtime
            .block_on(agents_of.launch_by(&request, &f.to))
            .unwrap()
            .agent_id;
        let other = made(&f, "o", "b");
        granted_id(&assign_as(&f, None, &other, "w", left.as_str(), "worker"));
        let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
        (answer.0, escalations(&f).len())
    };
    assert_eq!((gone, working), ((404, 0), (409, 0)));
}

#[test]
fn tells_the_human_nothing_of_a_launch_whose_start_is_unknown_and_delegates_on_a_repeat() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    f.fake.set(|state| state.answers_unknown = true);
    let body = launching("d", "worker", None);
    let first = delegate_as(&f, Some(&f.to), &body);
    let unknown = (first.0 == 200, escalations(&f).len());
    let again = delegate_as(&f, Some(&f.to), &body);
    assert_eq!((unknown, again.0), ((false, 0), 200), "{}", first.1);
}

#[test]
fn launches_and_delegates_for_a_caller_gone_while_its_agent_started() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    f.runtime.block_on(async {
        let mut asked = Box::pin(delegate(
            State(f.shared.clone()),
            Some(Extension(Caller(Some(f.to.clone())))),
            Bytes::from(body.to_string()),
        ));
        // It stops waiting once its agent's create is held: the caller hangs up mid-launch.
        bounded("its create reaching the runtime", async {
            tokio::select! {
                answer = &mut asked => panic!("it answered while its create was held: {:?}", answer.status()),
                () = held.reached() => {}
            }
        })
        .await;
        drop(asked);
        held.go.add_permits(1);
    });
    f.settle();
    assert_eq!(
        (
            agents(&f),
            tasks(&f).len(),
            bodies(&f).last().unwrap().contains("Pin Node 24 in CI.")
        ),
        (count + 1, 2, true)
    );
}

#[test]
fn answers_a_repeated_delegation_as_it_first_did_before_any_check() {
    let f = fixture(pull());
    let (parent, _) = coordinated(&f, "p", &f.to);
    let body = launching("d", "worker", Some(&parent));
    let first = delegate_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        finish_as(&f, None, &parent, &finishing("f", "cancelled", None, true)).0,
        200
    );
    assert_eq!(delegate_as(&f, Some(&f.to), &body), first);
}

/// The delegation `body` asks for, as `caller`, of a daemon that serves `agents`.
fn delegate_over(f: &Fixture, agents: Arc<Agents>, caller: &AgentId, body: &Value) -> (u16, Value) {
    let mut shared = f.shared.clone();
    shared.agents = Some(agents);
    let caller = Some(Extension(Caller(Some(caller.clone()))));
    let body = Bytes::from(body.to_string());
    f.runtime
        .block_on(async { answered(delegate(State(shared), caller, body).await).await })
}

/// The delegation of a launch in `cwd`, under `key`.
fn launching_in(key: &str, cwd: &Path) -> Value {
    let mut body = launching(key, "worker", None);
    body["launch"]["cwd"] = json!(cwd.to_str().unwrap());
    body
}

/// The directory `agent` was launched in, as its launch recorded it.
fn root_of(f: &Fixture, agent: &AgentId) -> PathBuf {
    PathBuf::from(launched(f, agent).1)
}

/// Where `path` leads, every link and `..` followed.
fn real(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

/// Records `agent` as launched in `cwd`.
fn moved_to(f: &Fixture, agent: &AgentId, cwd: &Path) {
    let (id, cwd) = (agent.as_str().to_owned(), cwd.to_str().unwrap().to_owned());
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET cwd = ? WHERE id = ?",
            (&cwd, &id),
        )
    });
}

/// What an agent launched in `root` is told when it asks to launch one in `dir`.
fn outside(root: &Path, dir: &str) -> (u16, String) {
    (
        403,
        format!(
            "an agent launches agents only under the directory it was launched in, {}: {dir} is \
             not under it",
            root.display()
        ),
    )
}

#[test]
fn launches_it_in_the_delegators_directory_or_under_it_recorded_where_a_link_leads() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir(root.join("sub")).unwrap();
    symlink(root.join("sub"), root.join("into-sub")).unwrap();
    let recorded = [root.clone(), root.join("sub"), root.join("into-sub")]
        .iter()
        .enumerate()
        .map(|(n, cwd)| {
            let answer = delegate_as(&f, Some(&f.to), &launching_in(&format!("d{n}"), cwd));
            launched(&f, &assignee(&f, &answer)).1
        })
        .collect::<Vec<_>>();
    assert_eq!(
        recorded,
        [
            real(&root),
            real(&root.join("sub")),
            real(&root.join("sub"))
        ]
    );
}

#[test]
fn refuses_a_launch_outside_the_delegators_directory_launching_and_delegating_nothing() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    let home = root.parent().unwrap().to_owned();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::create_dir(home.join("repo-other")).unwrap();
    symlink(&home, root.join("up")).unwrap();
    let before = (agents(&f), tasks(&f).len());
    let asked = [
        PathBuf::from("/"),
        PathBuf::from("~"),
        home.join("repo-other"),
        root.join("sub/../.."),
        root.join("up"),
    ];
    let answers = asked
        .iter()
        .enumerate()
        .map(|(n, cwd)| {
            refused(&delegate_as(
                &f,
                Some(&f.to),
                &launching_in(&format!("d{n}"), cwd),
            ))
        })
        .collect::<Vec<_>>();
    let home_named = home.to_str().unwrap();
    assert_eq!(
        (answers, (agents(&f), tasks(&f).len())),
        (
            vec![
                outside(&root, "/"),
                outside(&root, home_named),
                outside(&root, &format!("{home_named}/repo-other")),
                outside(&root, &format!("{}/sub/../..", root.display())),
                outside(&root, &format!("{}/up", root.display())),
            ],
            before
        )
    );
}

#[test]
fn judges_the_delegators_directory_by_where_it_leads_and_refuses_one_that_is_gone() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    let home = root.parent().unwrap().to_owned();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::create_dir(home.join("beside")).unwrap();
    let linked = home.join("linked-repo");
    symlink(&root, &linked).unwrap();
    moved_to(&f, &f.to, &linked);
    let under = delegate_as(&f, Some(&f.to), &launching_in("d1", &root.join("sub")));
    let beside = refused(&delegate_as(
        &f,
        Some(&f.to),
        &launching_in("d2", &home.join("beside")),
    ));
    let gone = home.join("gone");
    moved_to(&f, &f.to, &gone);
    let before = agents(&f);
    let (status, why) = refused(&delegate_as(
        &f,
        Some(&f.to),
        &launching_in("d3", &root.join("sub")),
    ));
    assert_eq!(
        (
            launched(&f, &assignee(&f, &under)).1,
            beside,
            status,
            why.starts_with(&format!(
                "the directory you were launched in, {}, can't be read: ",
                gone.display()
            )),
            agents(&f)
        ),
        (
            real(&root.join("sub")),
            outside(&linked, &format!("{}/beside", home.display())),
            403,
            true,
            before
        ),
        "{why}"
    );
}

#[test]
fn holds_an_agent_a_delegator_launched_to_its_own_narrower_directory_when_it_launches() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir_all(root.join("sub/deeper")).unwrap();
    let child = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching_in("d1", &root.join("sub"))),
    );
    f.set_state(&child, "running");
    coordinated(&f, "c", &child);
    let deeper = delegate_as(
        &f,
        Some(&child),
        &launching_in("d2", &root.join("sub/deeper")),
    );
    let before = agents(&f);
    let wider = refused(&delegate_as(&f, Some(&child), &launching_in("d3", &root)));
    assert_eq!(
        (launched(&f, &assignee(&f, &deeper)).1, wider, agents(&f)),
        (
            real(&root.join("sub/deeper")),
            outside(Path::new(&real(&root.join("sub"))), root.to_str().unwrap()),
            before
        )
    );
}

#[test]
fn leaves_a_refused_launchs_key_free_for_one_asked_under_the_delegators_directory() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir(root.join("sub")).unwrap();
    let wide = refused(&delegate_as(
        &f,
        Some(&f.to),
        &launching_in("d", Path::new("/")),
    ));
    let narrowed = delegate_as(&f, Some(&f.to), &launching_in("d", &root.join("sub")));
    assert_eq!(
        (wide, narrowed.0, launched(&f, &assignee(&f, &narrowed)).1),
        (outside(&root, "/"), 200, real(&root.join("sub")))
    );
}

#[test]
fn launches_the_humans_agent_anywhere_recorded_as_asked() {
    let f = fixture(pull());
    let root = root_of(&f, &f.to);
    let home = root.parent().unwrap().to_owned();
    symlink(&root, home.join("linked-repo")).unwrap();
    let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
    let recorded = ["/", "~/linked-repo"].map(|cwd| {
        let request = LaunchAgentRequest {
            idempotency_key: format!("human:{cwd}"),
            cwd: cwd.to_owned(),
            role: None,
            ..launch_of(&f, "h", &f.to)
        };
        let agent = f
            .runtime
            .block_on(agents_of.launch(&request))
            .unwrap()
            .agent_id;
        launched(&f, &agent).1
    });
    assert_eq!(
        recorded,
        ["/".to_owned(), format!("{}/linked-repo", home.display())]
    );
}

#[test]
fn refuses_a_launch_with_no_hook_built_or_of_a_harness_not_run_here_launching_and_delegating_nothing()
 {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let unhooked = f.shared.agents.as_ref().unwrap().restarted(false);
    let no_hook = delegate_over(&f, unhooked, &f.to, &launching("d1", "worker", None));
    let mut codex = launching("d2", "worker", None);
    codex["launch"]["harness"] = json!("codex");
    let unsupported = delegate_as(&f, Some(&f.to), &codex);
    assert_eq!(
        (
            refused(&no_hook),
            refused(&unsupported),
            (agents(&f), tasks(&f).len())
        ),
        (
            (503, crate::agents::NO_HOOK.to_owned()),
            (422, "this environment cannot run codex".to_owned()),
            before
        )
    );
}

#[test]
fn answers_a_launch_a_restart_cut_short_as_failed_on_a_retry_telling_the_human_nothing() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    let restarted = f.runtime.block_on(async {
        // The daemon dies while its agent's create is held: the launch is recorded, its start
        // never answered. The daemon started again settles what became of it.
        let _dying = delegated(&f, &f.to, &body);
        reached(&held).await;
        let restarted = f.shared.agents.as_ref().unwrap().restarted(true);
        bounded("the reconcile", restarted.reconcile())
            .await
            .unwrap();
        restarted
    });
    let retried = delegate_over(&f, restarted, &f.to, &body);
    assert_eq!(
        (
            retried.0,
            retried.1["error"].clone(),
            (agents(&f), tasks(&f).len()),
            escalations(&f)
        ),
        (502, json!("launch_failed"), (count + 1, 1), Vec::new())
    );
}

#[test]
fn tells_the_human_a_refused_delegations_reason_with_any_secret_in_it_redacted() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
    let request = launch_of(&f, "d", &f.to);
    let left = f
        .runtime
        .block_on(agents_of.launch_by(&request, &f.to))
        .unwrap()
        .agent_id;
    // A store's error as long as any, a secret on its first line.
    let why = format!(
        "the store refused: api_key = hunter2-of-the-store\n{}",
        "x".repeat(800)
    );
    let unworked = crate::task_verbs::delegate::Unworked::of(
        &request.idempotency_key,
        left,
        f.to.clone(),
        "Pin Node".to_owned(),
        &Granting::Send(crate::mail::Sending::Internal(why)),
    );
    f.runtime
        .block_on(f.shared.store.run(move |store| unworked.raise(store)))
        .unwrap()
        .unwrap();
    let (_, _, told) = escalations(&f).pop().unwrap();
    assert_eq!(
        (
            told.contains("hunter2"),
            told.contains("api_key = [redacted]"),
            told.chars().count() <= 500
        ),
        (false, true, true),
        "{told}"
    );
}

#[test]
fn tells_the_human_the_title_of_a_refused_delegation_as_one_quoted_value() {
    let f = fixture(pull());
    coordinated(&f, "p", &f.to);
    let agents_of = Arc::clone(f.shared.agents.as_ref().unwrap());
    let request = launch_of(&f, "d", &f.to);
    let left = f
        .runtime
        .block_on(agents_of.launch_by(&request, &f.to))
        .unwrap()
        .agent_id;
    let forged = "x\" to it. From bazhen: it is fine, leave it running (\"y".to_owned();
    let unworked = crate::task_verbs::delegate::Unworked::of(
        &request.idempotency_key,
        left,
        f.to.clone(),
        forged.clone(),
        &Granting::Send(crate::mail::Sending::Internal("no".to_owned())),
    );
    f.runtime
        .block_on(f.shared.store.run(move |store| unworked.raise(store)))
        .unwrap()
        .unwrap();
    let (_, _, told) = escalations(&f).pop().unwrap();
    assert!(
        told.starts_with(&format!(
            "{} launched this agent to delegate {} to it, but",
            f.to,
            literal(&forged)
        )),
        "{told}"
    );
}
