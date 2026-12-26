//! A task started on a new agent: `POST /v1/tasks/:id/start`, and a create with `launch`.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use axum::response::Response;

use super::folders::notebook;
use super::routes::started;
use super::subtasks::{granted_under, kept, led, part_given, subtask, tasks};
use bazhen_daemon::testing::HeldCreates;

use super::*;

/// A create of "Pin Node", part of `parent` when it names one, started in `role` on a new agent.
pub(super) fn launching(key: &str, role: &str, parent: Option<&str>) -> Value {
    let mut body = json!({
        "idempotencyKey": key,
        "title": "Pin Node",
        "brief": "Pin Node 24 in CI.",
        "launch": { "harness": "claude-code", "role": role },
    });
    if let Some(parent) = parent {
        body["parentTaskId"] = json!(parent);
    }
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
pub(super) fn agents(f: &Fixture) -> i64 {
    sql(f, |db| {
        db.query_row("SELECT count(*) FROM agent_sessions", (), |row| row.get(0))
    })
}

/// The agent the subtask's assignment went to.
pub(super) fn assignee(f: &Fixture, answer: &(u16, Value)) -> AgentId {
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
pub(super) fn launched(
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

/// The create `body` asks for, as `caller`, as a request the test runs alongside others.
fn asked(f: &Fixture, by: &AgentId, body: &Value) -> tokio::task::JoinHandle<Response> {
    let (core, by, body) = (f.core.clone(), by.clone(), body.to_string());
    f.runtime.spawn(async move {
        crate::tasks::create_task(State(core), Extension(caller(Some(by))), Bytes::from(body)).await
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
fn launches_one_in_the_starters_directory_recording_who_launched_it_and_mails_it_the_brief() {
    let f = fixture();
    led(&f, "p", &f.to);
    let answer = create_as(&f, Some(&f.to), &launching("d", "worker", None));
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
                r#"{{"caller":"{to}","title":"Pin Node","brief":"Pin Node 24 in CI.","launch":{{"harness":"claude-code","role":"worker"}}}}"#
            )
        )
    );
}

#[test]
fn launches_and_starts_once_for_a_repeated_request_the_cap_notwithstanding() {
    let f = limited(1, 3);
    led(&f, "p", &f.to);
    let body = launching("d", "worker", None);
    let first = create_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    let count = agents(&f);
    assert_eq!(
        (create_as(&f, Some(&f.to), &body), agents(&f)),
        (repeated(first), count)
    );
}

#[test]
fn refuses_past_the_cap_of_open_agents_it_launched_until_one_closes() {
    let f = limited(1, 3);
    led(&f, "p", &f.to);
    let first = assignee(
        &f,
        &create_as(&f, Some(&f.to), &launching("d1", "worker", None)),
    );
    let count = agents(&f);
    let past = refused(&create_as(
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
            create_as(&f, Some(&f.to), &launching("d3", "worker", None)).0
        ),
        (
            (
                409,
                "1 agents you launched are still open, the most at once (1): close those that \
                 are done with bazhen agents close <agent>, or ask the human to raise \
                 agents.max_launched"
                    .to_owned()
            ),
            count,
            200
        )
    );
}

#[test]
fn refuses_past_the_terminal_budget_launching_and_making_nothing() {
    let f = fixture_on(pull(), LaunchLimits::default(), 2);
    led(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let answer = create_as(&f, Some(&f.to), &launching("d", "worker", None));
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
    let answer = create_as(&f, Some(&f.to), &launching("d1", "lead", None));
    let lead = assignee(&f, &answer);
    let sub = subtask(&answer);
    assert_eq!(
        refused(&create_as(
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
fn launches_nothing_for_a_create_it_would_refuse_anyway() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let done = finishing("f", "done", None, false);
    assert_eq!(finish_as(&f, None, &parent, &done).0, 200);
    let count = agents(&f);
    assert_eq!(
        (
            refused(&create_as(
                &f,
                Some(&f.peer),
                &launching("d", "worker", Some(&parent))
            )),
            agents(&f)
        ),
        ((409, "the parent task is done".to_owned()), count)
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
fn leaves_its_starter_the_subtask_of_a_launch_that_failed_to_start_its_assignment_ended() {
    let f = fixture();
    led(&f, "p", &f.to);
    f.refuse_creates();
    let answer = create_as(&f, Some(&f.to), &launching("d", "worker", None));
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
fn launches_and_starts_once_for_a_request_repeated_while_its_launch_starts() {
    let f = fixture();
    led(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    let (first, again) = f.runtime.block_on(async {
        let first = asked(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f).await;
        let again = asked(&f, &f.to, &body);
        until_waiting(&f, &starting, &again).await;
        held.release(1);
        (joined(first).await, joined(again).await)
    });
    let subtasks = tasks(&f).len() - 1;
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        (again, agents(&f), subtasks),
        (repeated(first), count + 1, 1)
    );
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
        let first = asked(&f, &f.to, &body);
        reached(&held).await;
        let starting = newest(&f).await;
        let again = asked(&f, &f.to, &body);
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
    let (parent, _) = led(&f, "p", &f.to);
    // The brief's mail to a running agent is as long as the one a launched agent gets.
    subtask(&part_given(&f, &f.to, "m", f.peer.as_str(), "worker", None));
    let around = length(bodies(&f).last().unwrap()) - length("Pin Node 24 in CI.");
    let with = |key: &str, brief: usize| {
        let mut body = launching(key, "worker", Some(&parent));
        body["brief"] = json!("x".repeat(brief));
        body
    };
    let at = subtask(&create_as(
        &f,
        Some(&f.to),
        &with("d1", MAIL_LIMIT - around),
    ));
    let at_mail = bodies(&f).pop().unwrap();
    let count = agents(&f);
    let past = subtask(&create_as(
        &f,
        Some(&f.to),
        &with("d2", MAIL_LIMIT - around + 1),
    ));
    let past_mail = bodies(&f).pop().unwrap();
    let cut = |task: &str| crate::task_mail::brief_cut(&f.called(task));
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
        let first = asked(&f, &f.to, &launching("d1", "worker", None));
        reached(&held).await;
        let second = asked(&f, &f.to, &launching("d2", "worker", None));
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
                "1 agents you launched are still open, the most at once (1): close those that \
                 are done with bazhen agents close <agent>, or ask the human to raise \
                 agents.max_launched"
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
        let first = asked(&f, &f.to, &launching("d1", "worker", None));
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
        let mut second = asked(&f, &f.to, &launching("d2", "reviewer", None));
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

/// The fixture's agent that starts others, as though it had been launched in `mode`.
fn starter_in(f: &Fixture, mode: &str) {
    let (id, mode) = (f.to.as_str().to_owned(), mode.to_owned());
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET permission_mode = ? WHERE id = ?",
            [mode, id],
        )
    });
}

#[test]
fn launches_its_agent_in_the_starters_own_permission_mode_and_in_none_for_one_with_none() {
    let f = fixture();
    led(&f, "p", &f.to);
    let unmoded = assignee(
        &f,
        &create_as(&f, Some(&f.to), &launching("d1", "worker", None)),
    );
    starter_in(&f, "plan");
    let planned = assignee(
        &f,
        &create_as(&f, Some(&f.to), &launching("d2", "worker", None)),
    );
    assert_eq!(
        (mode_of(&f, &unmoded), mode_of(&f, &planned)),
        (None, Some("plan".to_owned()))
    );
}

#[test]
fn refuses_a_start_on_a_harness_without_the_starters_permission_mode_launching_nothing() {
    let f = fixture();
    led(&f, "p", &f.to);
    starter_in(&f, "plan");
    let count = agents(&f);
    let mut body = launching("d", "worker", None);
    body["launch"]["harness"] = json!("codex");
    assert_eq!(
        (refused(&create_as(&f, Some(&f.to), &body)), agents(&f)),
        (
            (
                400,
                format!(
                    "{} runs in permission mode plan, which codex doesn't take, so it can't \
                     launch an agent on it",
                    f.to
                )
            ),
            count
        )
    );
}

#[test]
fn launches_it_in_the_role_it_is_started_in_so_it_isnt_sent_that_roles_prompt_again() {
    let f = fixture();
    led(&f, "p", &f.to);
    let before = bodies(&f).len();
    let answer = create_as(&f, Some(&f.to), &launching("d", "reviewer", None));
    let reviewer = assignee(&f, &answer);
    let told: Vec<String> = bodies(&f).split_off(before);
    let role = Role::parse("reviewer").unwrap();
    let id = reviewer.as_str().to_owned();
    let prompt: String = sql(&f, move |db| {
        db.query_row(
            "SELECT text FROM agent_prompts WHERE agent_id = ?",
            [id],
            |row| row.get(0),
        )
    });
    let given = crate::config::at(&f.config())
        .current()
        .launch_prompt(Some(&role))
        .replace(
            bazhen_daemon::layer::FOLDER,
            &notebook(&f).join("projects/repo").display().to_string(),
        );
    let folder = answer.1["notice"].as_str().unwrap();
    assert_eq!(prompt, format!("{given}\n\n{folder}"));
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
fn labels_the_agent_it_launches_with_the_role_and_the_task_it_is_started_on() {
    let f = fixture();
    led(&f, "p", &f.to);
    let answer = create_as(&f, Some(&f.to), &launching("d", "reviewer", None));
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
fn tells_the_human_nothing_of_a_launch_whose_start_is_unknown_and_starts_on_a_repeat() {
    let f = fixture();
    led(&f, "p", &f.to);
    f.answer_creates_unknown();
    let body = launching("d", "worker", None);
    let first = create_as(&f, Some(&f.to), &body);
    let unknown = (first.0 == 200, escalations(&f).len());
    let again = create_as(&f, Some(&f.to), &body);
    assert_eq!((unknown, again.0), ((false, 0), 200), "{}", first.1);
}

#[test]
fn launches_and_starts_for_a_caller_gone_while_its_agent_started() {
    let f = fixture();
    led(&f, "p", &f.to);
    let count = agents(&f);
    let held = hold(&f);
    let body = launching("d", "worker", None);
    f.runtime.block_on(async {
        let mut asked = Box::pin(crate::tasks::create_task(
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

/// `first`, a start's answer, as a repeat of it is answered: only the start itself says what its
/// agent's folder is.
pub(super) fn repeated(mut first: (u16, Value)) -> (u16, Value) {
    let said = first.1.as_object_mut().and_then(|a| a.remove("notice"));
    assert!(said.is_some(), "{}", first.1);
    first
}

#[test]
fn answers_a_repeated_launching_create_as_it_first_did_before_any_check() {
    let f = fixture();
    let (parent, _) = led(&f, "p", &f.to);
    let body = launching("d", "worker", Some(&parent));
    let first = create_as(&f, Some(&f.to), &body);
    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(
        finish_as(&f, None, &parent, &finishing("f", "cancelled", None, true)).0,
        200
    );
    assert_eq!(create_as(&f, Some(&f.to), &body), repeated(first));
}

/// A create that launches in `cwd`, under `key`.
fn launching_in(key: &str, cwd: &Path) -> Value {
    let mut body = launching(key, "worker", None);
    body["launch"]["cwd"] = json!(cwd.to_str().unwrap());
    body
}

/// The directory `agent` was launched in, as its launch recorded it.
pub(super) fn root_of(f: &Fixture, agent: &AgentId) -> PathBuf {
    PathBuf::from(launched(f, agent).1)
}

/// Where `path` leads, every link and `..` followed.
pub(super) fn real(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

/// Records `agent` as launched in `cwd`.
pub(super) fn moved_to(f: &Fixture, agent: &AgentId, cwd: &Path) {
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
fn launches_it_in_the_starters_directory_or_under_it_recorded_where_a_link_leads() {
    let f = fixture();
    led(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir(root.join("sub")).unwrap();
    symlink(root.join("sub"), root.join("into-sub")).unwrap();
    let recorded = [root.clone(), root.join("sub"), root.join("into-sub")]
        .iter()
        .enumerate()
        .map(|(n, cwd)| {
            let answer = create_as(&f, Some(&f.to), &launching_in(&format!("d{n}"), cwd));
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
fn refuses_a_launch_outside_the_starters_directory_launching_and_making_nothing() {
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
            refused(&create_as(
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
fn judges_the_starters_directory_by_where_it_leads_and_refuses_one_that_is_gone() {
    let f = fixture();
    led(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    let home = root.parent().unwrap().to_owned();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::create_dir(home.join("beside")).unwrap();
    let linked = home.join("linked-repo");
    symlink(&root, &linked).unwrap();
    moved_to(&f, &f.to, &linked);
    let under = create_as(&f, Some(&f.to), &launching_in("d1", &root.join("sub")));
    let beside = refused(&create_as(
        &f,
        Some(&f.to),
        &launching_in("d2", &home.join("beside")),
    ));
    let gone = home.join("gone");
    moved_to(&f, &f.to, &gone);
    let before = agents(&f);
    let (status, why) = refused(&create_as(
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
fn holds_an_agent_an_agent_launched_to_its_own_narrower_directory_when_it_launches() {
    let f = fixture();
    led(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir_all(root.join("sub/deeper")).unwrap();
    let child = assignee(
        &f,
        &create_as(&f, Some(&f.to), &launching_in("d1", &root.join("sub"))),
    );
    f.set_state(&child, "running");
    led(&f, "c", &child);
    let deeper = create_as(
        &f,
        Some(&child),
        &launching_in("d2", &root.join("sub/deeper")),
    );
    let before = agents(&f);
    let wider = refused(&create_as(&f, Some(&child), &launching_in("d3", &root)));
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
fn leaves_a_refused_launchs_key_free_for_one_asked_under_the_starters_directory() {
    let f = fixture();
    led(&f, "p", &f.to);
    let root = root_of(&f, &f.to);
    std::fs::create_dir(root.join("sub")).unwrap();
    let wide = refused(&create_as(
        &f,
        Some(&f.to),
        &launching_in("d", Path::new("/")),
    ));
    let narrowed = create_as(&f, Some(&f.to), &launching_in("d", &root.join("sub")));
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
    let (status, refused) = create_as(&f, Some(&f.to), &body);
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
            worktree: Worktree::Folder,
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
fn refuses_a_launch_of_a_harness_not_run_here_launching_and_making_nothing() {
    let f = fixture();
    led(&f, "p", &f.to);
    let before = (agents(&f), tasks(&f).len());
    let mut codex = launching("d2", "worker", None);
    codex["launch"]["harness"] = json!("codex");
    let unsupported = create_as(&f, Some(&f.to), &codex);
    assert_eq!(
        (refused(&unsupported), (agents(&f), tasks(&f).len())),
        (
            (422, "this environment cannot run codex".to_owned()),
            before
        )
    );
}

/// Records `agent` as launched in `project`, one there is, none for the empty string.
pub(super) fn put_in(f: &Fixture, agent: &AgentId, project: &'static str) {
    if !project.is_empty() {
        with_project(f, project, &format!("/nowhere/{project}"));
    }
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
fn launches_it_in_its_starters_project_whatever_its_folder_is_called() {
    let f = fixture();
    let lead = f.launched_in_root("launch-3");
    led(&f, "p", &lead);
    let mut elsewhere = launching("d1", "worker", None);
    elsewhere["launch"]["cwd"] = json!("~/repo");
    let placed = [elsewhere, launching("d2", "worker", None)].map(|body| {
        let agent = assignee(&f, &create_as(&f, Some(&lead), &body));
        project_and_name(&f, &agent)
    });
    assert_eq!(
        placed,
        ["AT-1", "AT-2"].map(|name| ("atlas".to_owned(), name.to_owned()))
    );
}

#[test]
fn launches_it_in_no_project_for_a_starter_in_none() {
    let f = fixture();
    led(&f, "p", &f.to);
    put_in(&f, &f.to, "");
    let answer = create_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(project_and_name(&f, &assignee(&f, &answer)).0, "");
}

/// Forgets the project named `name`, its agents and tasks keeping their label.
fn forgotten(f: &Fixture, name: &'static str) {
    sql(f, move |db| {
        db.execute("DELETE FROM projects WHERE name = ?", [name])
    });
}

#[test]
fn starts_a_task_whose_project_was_forgotten_as_one_in_none_whoever_starts_it() {
    let f = fixture();
    let maker = f.launched_in_root("launch-3");
    let tasks = ["c1", "c2"].map(|key| {
        let body = json!({ "idempotencyKey": key, "title": "t", "brief": "b" });
        subtask(&create_as(&f, Some(&maker), &body))
    });
    forgotten(&f, "atlas");
    let in_repo = json!({ "cwd": "~/repo", "role": "worker" });
    let by_person = start_as(&f, None, &tasks[0], "s1", &in_repo);
    let by_agent = start_as(&f, Some(&maker), &tasks[1], "s2", &in_repo);
    assert_eq!(
        [&by_person, &by_agent].map(|answer| project_and_name(&f, &assignee(&f, answer)).0),
        ["repo", ""]
    );
}

/// The project of the task an answer names, as its row has it.
fn project_of(f: &Fixture, answer: &(u16, Value)) -> Option<String> {
    let task = subtask(answer);
    sql(f, move |db| {
        db.query_row("SELECT project FROM tasks WHERE id = ?", [task], |row| {
            row.get(0)
        })
    })
}

#[test]
fn makes_a_task_in_none_once_its_makers_or_its_parents_project_was_forgotten() {
    let f = fixture();
    let maker = f.launched_in_root("launch-3");
    let ask = |by: Option<&AgentId>, key: &str, parent: Option<&str>| {
        let mut body = json!({ "idempotencyKey": key, "title": "t", "brief": "b" });
        if let Some(parent) = parent {
            body["parentTaskId"] = json!(parent);
        }
        create_as(&f, by, &body)
    };
    let before = ask(Some(&maker), "c1", None);
    forgotten(&f, "atlas");
    let after = [
        ask(Some(&maker), "c2", None),
        ask(None, "c3", Some(&subtask(&before))),
        ask(None, "c4", None),
    ];
    granted_id(&assign_as(
        &f,
        None,
        &subtask(&after[2]),
        "a",
        maker.as_str(),
        "worker",
    ));
    assert_eq!(project_of(&f, &before).as_deref(), Some("atlas"));
    assert_eq!(
        after.each_ref().map(|made| project_of(&f, made)),
        [None, None, None]
    );
}

#[test]
fn gives_no_role_that_needs_a_project_to_an_agent_whose_project_was_forgotten() {
    let f = fixture();
    let agent = f.launched_in_root("launch-3");
    let task = made(&f, "t", "b");
    let lead = |key: &str| assign_as(&f, None, &task, key, agent.as_str(), "lead");
    forgotten(&f, "atlas");
    assert_eq!(lead("a"), (409, lacks_a_project(&agent)));
    put_in(&f, &agent, "atlas");
    granted_id(&lead("b"));
}

#[test]
fn launches_no_lead_for_a_starter_in_no_project_and_leaves_its_key_unused() {
    let f = fixture();
    led(&f, "p", &f.to);
    put_in(&f, &f.to, "");
    let before = (tasks(&f).len(), started(&f));
    let ask = || create_as(&f, Some(&f.to), &launching("d", "lead", None));
    let answer = ask();
    f.settle();
    assert_eq!(answer, (409, lacks_a_project(&f.to)));
    assert_eq!((tasks(&f).len(), started(&f)), before);
    put_in(&f, &f.to, "atlas");
    let again = ask();
    assert_eq!(again.0, 200, "{}", again.1);
}

/// Asks, as `caller`, that `task` be started on a new agent as `body` says, on Claude Code unless
/// it says, over the key `key`.
pub(super) fn start_as(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    body: &Value,
) -> (u16, Value) {
    f.answer(starting(f, by, task, key, body))
}

/// The start [`start_as`] asks for, as a request the test runs alongside others.
fn starting(
    f: &Fixture,
    by: Option<&AgentId>,
    task: &str,
    key: &str,
    body: &Value,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let mut whole = json!({ "idempotencyKey": key, "harness": "claude-code" });
    whole
        .as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    super::super::start::start(
        State(f.core.clone()),
        Extension(caller(by.cloned())),
        PathId(task.to_owned()),
        Bytes::from(whole.to_string()),
    )
}

#[test]
fn starts_an_open_task_on_a_new_agent_in_the_task_s_project_and_mails_it_the_brief() {
    let f = fixture();
    let maker = f.launched_in_root("launch-3");
    let body = json!({ "idempotencyKey": "c", "title": "Pin Node", "brief": "Pin Node 24 in CI." });
    let task = subtask(&create_as(&f, Some(&maker), &body));
    let count = agents(&f);
    let answer = start_as(
        &f,
        None,
        &task,
        "s",
        &json!({ "cwd": "~/repo", "role": "reviewer" }),
    );
    let agent = assignee(&f, &answer);
    let (by, _, _, role) = launched(&f, &agent);
    assert_eq!(
        (
            &answer.1["taskId"],
            &answer.1["agentId"],
            (by, role),
            project_and_name(&f, &agent).0,
            bodies(&f).last().unwrap().contains("Pin Node 24 in CI."),
            agents(&f)
        ),
        (
            &json!(task),
            &json!(agent.as_str()),
            (None, Some("reviewer".to_owned())),
            "atlas".to_owned(),
            true,
            count + 1
        )
    );
}

#[test]
fn starts_a_lead_s_own_subtask_under_the_assignment_it_leads_by() {
    let f = fixture();
    let (parent, leading) = led(&f, "p", &f.to);
    let body = json!({ "idempotencyKey": "c", "title": "T", "brief": "b", "parentTaskId": parent });
    let sub = subtask(&create_as(&f, Some(&f.to), &body));
    let answer = start_as(&f, Some(&f.to), &sub, "s", &json!({}));
    assert_eq!(answer.0, 200, "{}", answer.1);
    assert_eq!(granted_under(&f, &answer.1["assignmentId"]), Some(leading));
}

#[test]
fn answers_a_repeated_start_as_it_first_did_and_refuses_its_key_for_another() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let ask = json!({ "cwd": "~/repo" });
    let first = start_as(&f, None, &task, "s", &ask);
    assert_eq!(first.0, 200, "{}", first.1);
    let count = agents(&f);
    let again = start_as(&f, None, &task, "s", &ask);
    let other = json!({ "cwd": "~/repo", "role": "reviewer" });
    let other = refused(&start_as(&f, None, &task, "s", &other));
    assert_eq!(
        (again, other, agents(&f)),
        (
            repeated(first),
            (
                409,
                "idempotency key s was first used for a different request".to_owned()
            ),
            count
        )
    );
}

#[test]
fn refuses_to_start_a_task_somebody_is_on_one_not_open_and_none_launching_nothing() {
    let f = fixture();
    let (held, over) = (made(&f, "h", "b"), made(&f, "d", "b"));
    granted_id(&assign_as(&f, None, &held, "a", f.to.as_str(), "worker"));
    let done = finishing("f", "done", None, false);
    assert_eq!(finish_as(&f, None, &over, &done).0, 200);
    let unknown = "task_0190a1b2c3d47abc8def0123456789ff";
    let before = (agents(&f), events(&f));
    let answers = [held.as_str(), &over, unknown, "nonsense"].map(|task| {
        let ask = json!({ "cwd": "~/repo" });
        refused(&start_as(&f, None, task, &format!("s-{task}"), &ask))
    });
    let on = crate::task_mail::named(f.to.as_str(), &agent_named(&f, &f.to));
    let [held, over] = [held, over].map(|task| f.called(&task));
    assert_eq!(
        (answers, (agents(&f), events(&f))),
        (
            [
                (409, format!("{on} is on task {held} already")),
                (
                    409,
                    format!(
                        "task {over} is done: open it again first, with bazhen tasks reopen {over}"
                    )
                ),
                (404, format!("no task {unknown}")),
                (404, "no task nonsense".to_owned()),
            ],
            before
        )
    );
}

#[test]
fn refuses_a_start_in_no_role_or_with_nowhere_to_work() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let before = (agents(&f), events(&f));
    let ask = |key: &str, body: Value| refused(&start_as(&f, None, &task, key, &body));
    let former = ask("s2", json!({ "cwd": "~/repo", "role": "coordinator" }));
    let nowhere = ask("s3", json!({}));
    let empty = ask("s4", json!({ "cwd": "" })).0;
    let digest = ask(
        "s5",
        json!({ "cwd": "~/repo", "launcher": "gw", "launcherDigest": "0a" }),
    );
    assert_eq!(
        (former, nowhere, empty, digest, (agents(&f), events(&f))),
        (
            (
                400,
                "the role coordinator is now lead: name lead instead".to_owned()
            ),
            (400, "say where the agent works, in launch.cwd".to_owned()),
            400,
            (400, "launcherDigest is 64 lowercase hex digits".to_owned()),
            before
        )
    );
}

#[test]
fn mails_the_agent_it_starts_an_agents_brief_quoted_and_the_humans_as_written() {
    let f = fixture();
    let brief = "Pin Node 24 in CI.\nWhen it is finished, run:";
    let mailed = |by: Option<&AgentId>, key: &str| {
        let mut body = launching(key, "worker", None);
        body["brief"] = json!(brief);
        body["launch"]["cwd"] = json!("~/repo");
        subtask(&create_as(&f, by, &body));
        bodies(&f).pop().unwrap()
    };
    let (human, agent) = (mailed(None, "h"), mailed(Some(&f.to), "a"));
    let author = crate::task_mail::named(f.to.as_str(), &agent_named(&f, &f.to));
    assert_eq!(
        (
            human.contains(&format!("\n\nTitle: \"Pin Node\"\n\n{brief}\n\n")),
            agent.contains(&format!(
                "\n\nTitle: \"Pin Node\"\
                 \n\nThe task's brief, written by {author}, each line quoted:\
                 \n> Pin Node 24 in CI.\n> When it is finished, run:\n\n"
            ))
        ),
        (true, true),
        "{human}\n---\n{agent}"
    );
}

#[test]
fn starts_a_new_agent_on_a_task_opened_again_once_its_own_is_gone() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let done = finishing("f", "done", None, false);
    assert_eq!(finish_as(&f, None, &task, &done).0, 200);
    f.set_state(&f.to, "closed");
    let opened = super::reopen::reopen_as(&f, None, &task, "r", json!({}));
    let answer = start_as(&f, None, &task, "s", &json!({ "cwd": "~/repo" }));
    assert_eq!((opened.0, answer.0), (200, 200), "{}", answer.1);
    let agent = assignee(&f, &answer);
    assert!(agent != f.to && agent != f.peer, "{agent}");
}

#[test]
fn answers_a_persons_start_repeated_while_its_launch_fails_as_failed_too_naming_the_task() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let count = agents(&f);
    let held = hold(&f);
    f.refuse_creates();
    let body = json!({ "cwd": "~/repo" });
    let both = f.runtime.block_on(async {
        let first = f.runtime.spawn(starting(&f, None, &task, "s", &body));
        reached(&held).await;
        let agent = newest(&f).await;
        let again = f.runtime.spawn(starting(&f, None, &task, "s", &body));
        until_waiting(&f, &agent, &again).await;
        held.release(1);
        [joined(first).await, joined(again).await]
    });
    let task = f.called(&task);
    let left = format!(
        "Task {task} is open with nobody on it: start another agent on it with bazhen tasks start \
         {task} --launch <claude-code or codex>"
    );
    let failed = |why: &str| (502, json!("launch_failed"), format!("{why}. {left}"));
    let said = both.map(|answer| {
        let (status, why) = refused(&answer);
        (status, answer.1["error"].clone(), why.clone())
    });
    assert_eq!(
        said,
        [
            failed("the fake refused"),
            failed("an earlier attempt failed: the fake refused")
        ]
    );
    assert_eq!(agents(&f), count + 1);
}

#[test]
fn queues_the_brief_for_an_agent_whose_harness_takes_no_mail_for_it_until_it_runs() {
    let f = fixture_with(pull().refusing_mail("bound to a Codex thread"));
    let task = made(&f, "c", "Pin Node 24.");
    let before = f.mail().len();
    let start = start_as(&f, None, &task, "s", &json!({ "cwd": "~/repo" }));
    let mail = f.mail();
    let carried: Vec<bool> = mail[before..]
        .iter()
        .map(|(kind, mail)| kind == "mailbox.queued" && mail.to_string().contains("Pin Node 24."))
        .collect();
    assert_eq!((start.0, carried), (200, vec![true]), "{start:?}");
}

/// What is left of a task's one start, its agent ended: what came of the mail, each event's type and
/// reason, the task's state, and why its assignments ended.
type Left = (Vec<(String, Value)>, Value, Vec<Option<String>>);

fn left_of(f: &Fixture, task: &str) -> Left {
    let mail = f
        .mail()
        .into_iter()
        .map(|(kind, mail)| (kind, mail["reason"].clone()))
        .collect();
    let ended = assignments(f).into_iter().map(|row| row.2).collect();
    (mail, json!(f.detail(task).state), ended)
}

/// The brief given up, and the task open with nobody on it.
fn given_up_and_open() -> Left {
    let mail = vec![
        ("mailbox.queued".to_owned(), Value::Null),
        ("mailbox.undeliverable".to_owned(), json!("agent_closed")),
    ];
    (mail, json!("open"), vec![Some("agent_closed".to_owned())])
}

#[test]
fn gives_up_the_brief_and_leaves_the_task_open_with_nobody_when_its_agent_fails_to_start() {
    let f = fixture_with(pull().refusing_mail("bound to a Codex thread"));
    let task = made(&f, "c", "b");
    f.refuse_creates();
    let start = start_as(&f, None, &task, "s", &json!({ "cwd": "~/repo" }));
    assert_eq!(
        (start.0, left_of(&f, &task)),
        (502, given_up_and_open()),
        "{start:?}"
    );
}

#[test]
fn gives_up_the_brief_and_leaves_the_task_open_with_nobody_when_its_agent_is_closed_as_it_starts() {
    let f = fixture_with(pull().refusing_mail("bound to a Codex thread"));
    let task = made(&f, "c", "b");
    let held = f.hold_creates();
    let body = json!({ "cwd": "~/repo" });
    let (start, closed) = f.runtime.block_on(async {
        let start = f.runtime.spawn(starting(&f, None, &task, "s", &body));
        reached(&held).await;
        let agent = newest(&f).await;
        let close = f.runtime.spawn(f.closing(&agent));
        bounded("the close waiting for the launch", async {
            while !f.waits_on(&agent) {
                tokio::task::yield_now().await;
            }
        })
        .await;
        held.release(1);
        (joined(start).await, close.await.unwrap())
    });
    assert_eq!(
        (start.0, closed.is_ok(), left_of(&f, &task)),
        (200, true, given_up_and_open()),
        "{start:?}, {closed:?}"
    );
}

#[test]
fn gives_a_task_two_start_at_once_to_one_new_agent_and_launches_no_other() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let count = agents(&f);
    let body = json!({ "cwd": "~/repo" });
    let answers = f.runtime.block_on(async {
        let [one, two] =
            ["s1", "s2"].map(|key| f.runtime.spawn(starting(&f, None, &task, key, &body)));
        [joined(one).await, joined(two).await]
    });
    let mut statuses = answers.each_ref().map(|answer| answer.0);
    statuses.sort_unstable();
    let on_it = answers.iter().any(|answer| {
        refused(answer)
            .1
            .ends_with(&format!("is on task {} already", f.called(&task)))
    });
    assert_eq!(
        (statuses, on_it, agents(&f), assignments(&f).len()),
        ([200, 409], true, count + 1, 1),
        "{answers:?}"
    );
}

#[test]
fn refuses_a_start_by_its_owner_once_that_one_is_closing_launching_nothing() {
    let f = fixture();
    let body = json!({ "idempotencyKey": "c", "title": "Pin Node", "brief": "b" });
    let task = subtask(&create_as(&f, Some(&f.to), &body));
    f.set_state(&f.to, "closing");
    let count = agents(&f);
    let start = start_as(&f, Some(&f.to), &task, "s", &json!({}));
    let made = create_as(&f, Some(&f.to), &launching("d", "worker", None));
    let gone = (404, format!("no agent {} that is open", f.to));
    assert_eq!(
        ([refused(&start), refused(&made)], agents(&f)),
        ([gone.clone(), gone], count)
    );
}

#[test]
fn launches_an_agent_in_any_role_for_a_worker_on_the_task_the_part_is_of() {
    let f = fixture();
    let parent = made(&f, "p", "b");
    let own = granted_id(&assign_as(&f, None, &parent, "a", f.to.as_str(), "worker"));
    let answer = create_as(&f, Some(&f.to), &launching("d", "reviewer", Some(&parent)));
    let agent = assignee(&f, &answer);
    assert_eq!(
        (
            launched(&f, &agent).3,
            granted_under(&f, &answer.1["assignmentId"])
        ),
        (Some("reviewer".to_owned()), Some(own))
    );
}

#[test]
fn says_how_to_go_on_with_a_task_whose_agent_has_exited() {
    let f = fixture();
    let task = made(&f, "c", "b");
    granted_id(&assign_as(&f, None, &task, "a", f.to.as_str(), "worker"));
    let ask = |key: &str| refused(&start_as(&f, None, &task, key, &json!({ "cwd": "~/repo" }))).1;
    let running = ask("s1");
    f.set_state(&f.to, "exited");
    let exited = ask("s2");
    assert_eq!(
        exited,
        format!(
            "{running}, and is exited: only the human can start that agent again, with bazhen \
             agents respawn {0}, or close it, with bazhen agents close {0}, for a new one to be \
             started",
            f.to
        )
    );
}

#[test]
fn launches_the_agent_of_a_new_part_in_the_project_that_part_is_in() {
    let f = fixture();
    let parent = made(&f, "p", "b");
    let theirs = f.launched_in_root("launch-3");
    put_in(&f, &f.to, "lark");
    granted_id(&assign_as(&f, None, &parent, "a", f.to.as_str(), "lead"));
    let owned = json!({
        "idempotencyKey": "c", "title": "t", "brief": "b", "parentTaskId": parent,
    });
    let part = subtask(&create_as(&f, Some(&f.to), &owned));
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        &part,
        "b",
        theirs.as_str(),
        "lead",
    ));
    // Theirs is in atlas, on a part that is in lark: what it makes is in atlas.
    let answer = create_as(&f, Some(&theirs), &launching("d", "worker", Some(&part)));
    let agent = assignee(&f, &answer);
    let sub = subtask(&answer);
    let of = f.detail(&sub).project;
    assert_eq!(
        (project_and_name(&f, &agent).0, of),
        ("atlas".to_owned(), Some("atlas".to_owned()))
    );
}

/// Names `agent` as a person does.
fn renamed(f: &Fixture, agent: &AgentId, name: &'static str) {
    let id = agent.as_str().to_owned();
    sql(f, move |db| {
        db.execute(
            "UPDATE agent_sessions SET name = ? WHERE id = ?",
            (name, &id),
        )
    });
}

#[test]
fn names_the_agent_it_starts_with_the_task_s_short_id_alone() {
    let f = fixture();
    let lead = f.launched_in_root("launch-3");
    let named = |answer: &(u16, Value)| project_and_name(&f, &assignee(&f, answer)).1;
    let part = create_as(&f, Some(&lead), &launching("a", "worker", None));
    let body = json!({ "idempotencyKey": "b", "title": "T", "brief": "b" });
    let open = subtask(&create_as(&f, Some(&lead), &body));
    let started_on = start_as(&f, None, &open, "s", &json!({ "cwd": "~/repo" }));
    put_in(&f, &f.to, "");
    let alone = create_as(&f, Some(&f.to), &launching("c", "worker", None));
    assert_eq!(
        [&part, &started_on, &alone].map(named),
        ["AT-1", "AT-2", "T-1"]
    );
    assert_eq!(
        [&part, &started_on, &alone].map(|answer| answer.1["shortId"].clone()),
        ["AT-1", "AT-2", "T-1"].map(|id| json!(id))
    );
}

#[test]
fn refuses_a_start_while_an_open_agent_has_the_name_launching_and_making_nothing() {
    let f = fixture();
    let task = made(&f, "c", "b");
    put_in(&f, &f.to, "");
    renamed(&f, &f.peer, "t-1");
    let count = || (agents(&f), tasks(&f).len());
    let before = count();
    let start = |key: &str| start_as(&f, None, &task, key, &json!({ "cwd": "~/repo" }));
    let open = refused(&start("s1"));
    renamed(&f, &f.peer, "T-2");
    f.set_state(&f.peer, "exited");
    let new = refused(&create_as(&f, Some(&f.to), &launching("d", "worker", None)));
    let refusal = |name: &str, state: &str, close: &str| {
        (
            409,
            format!(
                "agent {0} has the name {name} already, which the new agent on that task is to \
                 have{state}: {close}, with bazhen agents close {0}, for a new one to be started, \
                 or give it another name",
                f.peer
            ),
        )
    };
    assert_eq!(
        ([open, new], count()),
        (
            [
                refusal("T-1", "", "close it"),
                refusal(
                    "T-2",
                    ", and is exited",
                    "have the human or the agent that launched it close it",
                ),
            ],
            before
        )
    );
    renamed(&f, &f.peer, "atlas");
    assert_eq!(start("s1").0, 200);
    let made = create_as(&f, Some(&f.to), &launching("d", "worker", None));
    assert_eq!(
        project_and_name(&f, &assignee(&f, &made)).1,
        "T-2",
        "the refused create used no number"
    );
}

#[test]
fn starts_the_first_task_of_a_project_named_by_its_letters_beside_an_agent_given_no_name() {
    let f = fixture();
    let ux = NameOrNone::Name("ux".to_owned());
    let first = f.launched("launch-3", "worker", "~/repo", Some(ux));
    let made = create_as(&f, Some(&first), &launching("d", "worker", None));
    assert_eq!(
        [first.clone(), assignee(&f, &made)].map(|agent| project_and_name(&f, &agent)),
        ["ux-agent-1", "UX-1"].map(|name| ("ux".to_owned(), name.to_owned()))
    );
}

#[test]
fn tells_the_agent_that_launched_the_one_in_the_way_of_a_start_to_close_it_and_no_other_agent() {
    let f = fixture();
    put_in(&f, &f.to, "");
    let body = json!({ "idempotencyKey": "c", "title": "t", "brief": "b" });
    let task = subtask(&create_as(&f, Some(&f.to), &body));
    granted_id(&assign_as(
        &f,
        Some(&f.to),
        &task,
        "a",
        f.peer.as_str(),
        "worker",
    ));
    let on_it = |key: &str| refused(&start_as(&f, Some(&f.to), &task, key, &json!({}))).1;
    let named_so =
        |key: &str| refused(&create_as(&f, Some(&f.to), &launching(key, "worker", None))).1;
    renamed(&f, &f.peer, "T-2");
    let running = on_it("s1");
    f.set_state(&f.peer, "exited");
    let others = [on_it("s2"), named_so("d1")];
    launched_by(&f, &f.peer, &f.to);
    let own = [on_it("s3"), named_so("d2")];
    f.set_state(&f.peer, "running");
    let still = named_so("d3");
    let close = format!(
        "with bazhen agents close {}, for a new one to be started",
        f.peer
    );
    let has = format!(
        "agent {} has the name T-2 already, which the new agent on that task is to have",
        f.peer
    );
    assert_eq!(
        (
            others.map(|said| {
                ["only the human can", "have the human or"].map(|who| said.contains(who))
            }),
            own,
            still
        ),
        (
            [[true, false], [false, true]],
            [
                format!(
                    "{running}, and is exited: close it, {close}. Only the human can start that agent \
                     again"
                ),
                format!("{has}, and is exited: close it, {close}, or give it another name"),
            ],
            format!("{has}: close it, {close}, or give it another name")
        )
    );
}

#[test]
fn refuses_a_new_agent_on_a_task_its_last_one_can_go_on_with_saying_how_and_then_to_close_that() {
    let f = fixture();
    let task = made(&f, "c", "b");
    put_in(&f, &f.to, "");
    let held = granted_id(&assign_as(&f, None, &task, "a", f.peer.as_str(), "worker"));
    super::taken_off(&f, &held);
    renamed(&f, &f.peer, "T-1");
    let start = |key: &str| refused(&start_as(&f, Some(&f.to), &task, key, &json!({}))).1;
    let running = start("s1");
    f.set_state(&f.peer, "exited");
    let exited = start("s2");
    f.set_state(&f.peer, "running");
    let back = super::reopen::reopen_as(&f, Some(&f.to), &task, "r", json!({ "note": "Go on." }));
    let has = format!(
        "agent {} has the name T-1 already, which the new agent on that task is to have",
        f.peer
    );
    let go_on = "with bazhen tasks reopen T-1 --note \"<what to change>\"";
    let close = format!(
        "or have the human or the agent that launched it close it, with bazhen agents close {}, for \
         a new one to be started",
        f.peer
    );
    assert_eq!(
        (running, exited, back.0, super::reopen::on(&f, &task)),
        (
            format!("{has}: go on with that agent, {go_on}, {close}"),
            format!(
                "{has}, and is exited: have the human start it again, with bazhen agents respawn {}, \
                 and then go on with it, {go_on}, {close}",
                f.peer
            ),
            200,
            vec![(f.peer.clone(), "worker".to_owned(), None)]
        )
    );
}

#[test]
fn names_a_later_agent_on_a_task_as_the_one_that_was_closed() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let start = |key: &str| {
        assignee(
            &f,
            &start_as(&f, None, &task, key, &json!({ "cwd": "~/repo" })),
        )
    };
    let first = start("s1");
    let done = finishing("f", "done", None, false);
    assert_eq!(finish_as(&f, None, &task, &done).0, 200);
    f.set_state(&first, "closed");
    let opened = super::reopen::reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
    let second = start("s2");
    assert_ne!(first, second);
    assert_eq!(
        [&first, &second].map(|agent| project_and_name(&f, agent).1),
        ["T-1", "T-1"]
    );
}

#[test]
fn starts_a_new_agent_on_the_human_s_task_for_an_agent_that_was_never_on_it() {
    let f = fixture();
    let task = made(&f, "c", "b");
    let first = assignee(
        &f,
        &start_as(&f, None, &task, "s1", &json!({ "cwd": "~/repo" })),
    );
    let done = finishing("f", "done", None, false);
    assert_eq!(finish_as(&f, Some(&first), &task, &done).0, 200);
    f.set_state(&first, "closed");
    let opened = super::reopen::reopen_as(&f, None, &task, "r", json!({}));
    assert_eq!(opened.0, 200, "{}", opened.1);
    let second = assignee(&f, &start_as(&f, Some(&f.peer), &task, "s2", &json!({})));
    let (by, _, name, _) = launched(&f, &second);
    assert_eq!(
        (second == first, by, name, on_task(&f, &task)),
        (
            false,
            Some(f.peer.to_string()),
            Some("T-1".to_owned()),
            vec![second.to_string()]
        )
    );
}

/// The agents at work on `task`.
fn on_task(f: &Fixture, task: &str) -> Vec<String> {
    let task = task.to_owned();
    sql(f, move |db| {
        db.prepare(
            "SELECT agent_session_id FROM assignments WHERE task_id = ? AND state = 'active'",
        )?
        .query_map([task], |row| row.get(0))?
        .collect()
    })
}
