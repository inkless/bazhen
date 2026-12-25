//! `POST /v1/tasks/delegate` with `launch`, its cases ported from the TypeScript daemon's tests.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use axum::response::Response;

use super::delegate::{delegate_as, delegating, kept, led, subtask, tasks};
use super::routes::started;
use bazhen_daemon::testing::HeldCreates;

use super::*;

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
    fixture_on(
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
            "SELECT launched_by, cwd, name,
               (SELECT value FROM agent_labels WHERE agent_id = id AND key = 'role')
             FROM agent_sessions WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
    })
}

/// Each open escalation's agent, task and summary, oldest first.
fn escalations(f: &Fixture) -> Vec<(String, Option<String>, String)> {
    sql(f, |db| {
        db.prepare(
            "SELECT a.agent_session_id, coalesce(a.task_id, e.task_id), a.summary
             FROM attention_items a LEFT JOIN escalations e ON e.attention_id = a.id
             WHERE a.kind = 'escalation' AND a.state = 'open' ORDER BY a.created_event_id",
        )?
        .query_map((), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
    })
}

/// Creates held at the runtime, each until the test lets it through.
fn hold(f: &Fixture) -> HeldCreates {
    f.hold_creates()
}

/// The delegation `body` asks for, as `caller`, as a request the test runs alongside others.
fn delegated(f: &Fixture, by: &AgentId, body: &Value) -> tokio::task::JoinHandle<Response> {
    let (core, by, body) = (f.core.clone(), by.clone(), body.to_string());
    f.runtime.spawn(async move {
        delegate(State(core), Extension(caller(Some(by))), Bytes::from(body)).await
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
async fn reached(held: &HeldCreates) {
    bounded("a create reaching the runtime", held.reached()).await;
}

/// What the request `asked` answered.
async fn joined(asked: tokio::task::JoinHandle<Response>) -> (u16, Value) {
    answered(bounded("the request's answer", asked).await.unwrap()).await
}

/// The agent launched last.
async fn newest(f: &Fixture) -> AgentId {
    let id: String = f
        .store()
        .run(|store| {
            store.write(|w| {
                Ok::<_, bazhen_store::AppendError>(w.connection().query_row(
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

/// Until `asked` waits behind the one holding agent `id`'s turn, or has answered without, failing
/// once [`BOUND`] passes: it yields rather than awaits, so the host's clock is read between.
async fn until_waiting(f: &Fixture, id: &AgentId, asked: &tokio::task::JoinHandle<Response>) {
    let deadline = std::time::Instant::now() + BOUND;
    while !f.waits_on(id) && !asked.is_finished() {
        assert!(
            std::time::Instant::now() < deadline,
            "no command waited for {id}'s turn within {BOUND:?}"
        );
        tokio::task::yield_now().await;
    }
}

#[test]
fn launches_one_in_the_delegators_directory_recording_who_launched_it_and_mails_it_the_brief() {
    let f = fixture();
    led(&f, "p", &f.to);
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
    led(&f, "p", &f.to);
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
    led(&f, "p", &f.to);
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
                "1 agents you launched are still open, the most at once (1): ask the human to \
                 close those that are done, or to raise agents.max_launched"
                    .to_owned()
            ),
            count,
            200
        )
    );
}

#[test]
fn refuses_past_the_terminal_budget_launching_and_delegating_nothing() {
    let f = fixture_on(pull(), LaunchLimits::default(), 2);
    led(&f, "p", &f.to);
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
    led(&f, "p", &f.to);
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
            "you were launched 1 launches down, the deepest that may launch \
             (agents.max_launch_depth)"
                .to_owned()
        )
    );
}

#[test]
fn launches_nothing_for_a_delegation_it_would_refuse_anyway() {
    let f = fixture();
    led(&f, "p", &f.to);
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
                "say which task to delegate from: it leads no task".to_owned()
            ),
            count
        )
    );
}

/// How many tasks there are, the newest's owner, and how the newest assignment ended.
fn handed_back(f: &Fixture) -> (usize, Option<String>, Option<String>) {
    let tasks = tasks(f);
    let owner = tasks.last().and_then(|task| task.1.clone());
    let ended = assignments(f).last().and_then(|row| row.2.clone());
    (tasks.len(), owner, ended)
}

#[test]
fn leaves_its_delegator_the_subtask_of_a_launch_that_failed_to_start_its_assignment_ended() {
    let f = fixture();
    led(&f, "p", &f.to);
    f.refuse_creates();
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(
        (answer.0, answer.1["error"].clone(), handed_back(&f)),
        (
            502,
            json!("launch_failed"),
            (
                2,
                Some(f.to.as_str().to_owned()),
                Some("agent_closed".to_owned())
            )
        )
    );
}

#[test]
fn launches_and_delegates_once_for_a_request_repeated_while_its_launch_starts() {
    let f = fixture();
    led(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    let (first, again) = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f).await;
        let again = delegated(&f, &f.to, &body);
        until_waiting(&f, &starting, &again).await;
        held.release(1);
        (joined(first).await, joined(again).await)
    });
    let subtasks = tasks(&f).len() - 1;
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!((again, agents(&f), subtasks), (first, count + 1, 1));
}

#[test]
fn answers_a_request_repeated_while_its_launch_fails_as_failed_too() {
    let f = fixture();
    led(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    f.refuse_creates();
    let body = launching("d", "worker", None);
    let both = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f).await;
        let again = delegated(&f, &f.to, &body);
        until_waiting(&f, &starting, &again).await;
        held.release(1);
        [joined(first).await.0, joined(again).await.0]
    });
    assert_eq!(
        (both, handed_back(&f).0, agents(&f)),
        ([502, 502], 2, count + 1)
    );
}

#[test]
fn launches_for_a_brief_whose_mail_is_past_the_limit_cutting_it_short_in_the_mail() {
    let f = fixture();
    led(&f, "p", &f.to);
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
    led(&f, "p", &f.to);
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
        held.release(1);
        (joined(first).await.0, second)
    });
    assert_eq!(
        (first, refused(&second), agents(&f)),
        (
            200,
            (
                409,
                "1 agents you launched are still open, the most at once (1): ask the human to \
                 close those that are done, or to raise agents.max_launched"
                    .to_owned()
            ),
            count + 1
        )
    );
}

#[test]
fn counts_a_launch_on_its_way_as_the_one_agent_it_records_not_twice() {
    let f = limited(2, 3);
    led(&f, "p", &f.to);
    let held = hold(&f);
    let to = f.to.as_str().to_owned();
    let (starting, both) = f.runtime.block_on(async {
        let first = delegated(&f, &f.to, &launching("d1", "worker", None));
        reached(&held).await;
        let starting: i64 = f
            .store()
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
        held.release(2);
        (starting, [joined(first).await.0, joined(second).await.0])
    });
    assert_eq!((starting, both), (1, [200, 200]));
}

#[test]
fn launches_the_agent_under_the_name_the_delegation_asks_for() {
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
fn labels_the_agent_it_launches_with_the_role_and_the_subtask_it_is_delegated() {
    let f = fixture();
    led(&f, "p", &f.to);
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "reviewer", None));
    let reviewer = assignee(&f, &answer);
    let labels: Vec<String> = sql(&f, move |db| {
        db.prepare("SELECT key || '=' || value FROM agent_labels WHERE agent_id = ? ORDER BY key")?
            .query_map([reviewer.as_str()], |row| row.get(0))?
            .collect()
    });
    let task = answer.1["taskId"].as_str().unwrap();
    assert_eq!(labels, ["role=reviewer".to_owned(), format!("task={task}")]);
}

#[test]
fn tells_the_human_nothing_of_a_launch_whose_start_is_unknown_and_delegates_on_a_repeat() {
    let f = fixture();
    led(&f, "p", &f.to);
    f.answer_creates_unknown();
    let body = launching("d", "worker", None);
    let first = delegate_as(&f, Some(&f.to), &body);
    let unknown = (first.0 == 200, escalations(&f).len());
    let again = delegate_as(&f, Some(&f.to), &body);
    assert_eq!((unknown, again.0), ((false, 0), 200), "{}", first.1);
}

#[test]
fn launches_and_delegates_for_a_caller_gone_while_its_agent_started() {
    let f = fixture();
    led(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    f.runtime.block_on(async {
        let mut asked = Box::pin(delegate(
            State(f.core.clone()),
            Extension(caller(Some(f.to.clone()))),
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
        held.release(1);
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
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let body = launching("d", "worker", Some(&parent));
    let first = delegate_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        finish_as(&f, None, &parent, &finishing("f", "cancelled", None, true)).0,
        200
    );
    assert_eq!(delegate_as(&f, Some(&f.to), &body), first);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
    let f = fixture();
    led(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir_all(root.join("sub/deeper")).unwrap();
    let child = assignee(
        &f,
        &delegate_as(&f, Some(&f.to), &launching_in("d1", &root.join("sub"))),
    );
    f.set_state(&child, "running");
    led(&f, "c", &child);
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
    let f = fixture();
    led(&f, "p", &f.to);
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
fn refuses_a_launcher_not_run_here_rather_than_launch_the_harness_by_itself() {
    let f = fixture();
    led(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let mut body = launching("d", "worker", None);
    body["launch"]["launcher"] = json!("gateway");
    let (status, refused) = delegate_as(&f, Some(&f.to), &body);
    let why = refused.to_string();
    assert!(
        why.contains("config.toml names no launcher gateway"),
        "{why}"
    );
    assert_eq!((status, (agents(&f), tasks(&f).len())), (400, before));
}

#[test]
fn launches_the_humans_agent_anywhere_recorded_as_asked() {
    let f = fixture();
    let root = root_of(&f, &f.to);
    let home = root.parent().unwrap().to_owned();
    symlink(&root, home.join("linked-repo")).unwrap();
    let recorded = ["/", "~/linked-repo"].map(|cwd| {
        let launch = Launch {
            idempotency_key: format!("human:{cwd}"),
            harness: HarnessId::ClaudeCode,
            cwd: cwd.to_owned(),
            project: None,
            name: None,
            theme: None,
            cols: None,
            rows: None,
            compact_window_tokens: None,
            model: None,
            permission_mode: None,
            session: None,
            launcher: None,
            launcher_digest: None,
            prompt: String::new(),
            labels: std::collections::BTreeMap::new(),
            by: None,
        };
        let (agent, _) = f
            .runtime
            .block_on(acting(&f, None).launch(launch, |_, _| Ok::<_, std::convert::Infallible>(())))
            .unwrap();
        launched(&f, &agent.agent_id).1
    });
    assert_eq!(
        recorded,
        ["/".to_owned(), format!("{}/linked-repo", home.display())]
    );
}

#[test]
fn refuses_a_launch_of_a_harness_not_run_here_launching_and_delegating_nothing() {
    let f = fixture();
    led(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let mut codex = launching("d2", "worker", None);
    codex["launch"]["harness"] = json!("codex");
    let unsupported = delegate_as(&f, Some(&f.to), &codex);
    assert_eq!(
        (refused(&unsupported), (agents(&f), tasks(&f).len())),
        (
            (422, "this environment cannot run codex".to_owned()),
            before
        )
    );
}

/// Records `agent` as launched in `project`, none for the empty string.
fn put_in(f: &Fixture, agent: &AgentId, project: &'static str) {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET project = ? WHERE id = ?",
            (project, &id),
        )
    });
}

/// The project `agent` was launched in, the empty string for none, and its name.
fn project_and_name(f: &Fixture, agent: &AgentId) -> (String, String) {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.query_row(
            "SELECT project, name FROM agent_sessions WHERE id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    })
}

#[test]
fn launches_it_in_its_delegators_project_whatever_its_folder_is_called() {
    let f = fixture();
    let lead = f.launched_in_root("launch-3");
    led(&f, "p", &lead);
    let mut elsewhere = launching("d1", "worker", None);
    elsewhere["launch"]["cwd"] = json!("~/repo");
    let placed = [elsewhere, launching("d2", "worker", None)].map(|body| {
        let agent = assignee(&f, &delegate_as(&f, Some(&lead), &body));
        project_and_name(&f, &agent)
    });
    assert_eq!(
        placed,
        ["atlas-2", "atlas-3"].map(|name| ("atlas".to_owned(), name.to_owned()))
    );
}

#[test]
fn launches_it_in_no_project_for_a_delegator_in_none() {
    let f = fixture();
    led(&f, "p", &f.to);
    put_in(&f, &f.to, "");
    let answer = delegate_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(project_and_name(&f, &assignee(&f, &answer)).0, "");
}

#[test]
fn launches_no_lead_for_a_delegator_in_no_project_and_leaves_its_key_unused() {
    let f = fixture();
    led(&f, "p", &f.to);
    put_in(&f, &f.to, "");
    let before = (tasks(&f).len(), started(&f));
    let ask = || delegate_as(&f, Some(&f.to), &launching("d", "lead", None));
    let answer = ask();
    f.settle();
    assert_eq!(answer, (409, lacks_a_project(&f.to)));
    assert_eq!((tasks(&f).len(), started(&f)), before);
    put_in(&f, &f.to, "atlas");
    let again = ask();
    assert_eq!(again.0, 200, "{}", again.1);
}
