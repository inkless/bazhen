//! `bazhen agents` and `agents whoami`: the live fleet at a glance and for a program, and who the
//! agent running a command is, as the daemon takes it.

use bazhen::bazhen_protocol::text::literal;
use bazhen::bazhen_protocol::{agents, mail, shells, terminals, waits};
use serde_json::{Value, json};

use crate::support::fixtures::{
    AGENT, MSG, OTHER, TASK, TASK2, THIRD, agent, ago, assigned, snapshot, task,
};
use crate::support::{Ran, Res, Scene};

const FOURTH: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6cad";
const FIFTH: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6cbd";
const TASK3: &str = "task_0190c3b2a1d47a3b8c1d2e3f4a5b6c9d";
const TERM: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c75";
const THREAD: &str = "01a1e0f0-593e-7ae1-9d31-000000000001";
const AS_AGENT: &[(&str, &str)] = &[("BAZHEN_AGENT_ID", AGENT)];
const NOT_RUNNING: &str = "bazhen is not running; start it with `bazhen start`\n";

/// An agent working for `signal_age` seconds, listening, with a headline `headline_age` old.
fn working(signal_age: i64, headline_age: i64) -> Value {
    json!({
        "activity": { "value": "working", "source": "native", "confidence": 1, "observedAt": ago(signal_age) },
        "listening": true,
        "headline": { "text": "Halfway through the tests.", "taskId": TASK, "at": ago(headline_age) },
    })
}

fn limited(resets_at: &str) -> Value {
    json!({
        "activity": {
            "value": "limited", "source": "native", "confidence": 1, "observedAt": ago(125),
            "detail": "rate_limit", "resetsAt": resets_at,
        },
    })
}

/// `over` with no headline.
fn quiet(mut over: Value) -> Value {
    if let Some(fields) = over.as_object_mut() {
        fields.insert("headline".into(), Value::Null);
    }
    over
}

fn item(id: &str, state: &str) -> Value {
    json!({
        "id": id, "agentId": AGENT, "state": state, "closeReason": null, "summary": "Run it?",
        "kind": "approval", "taskId": null, "messageId": null, "openedAt": ago(5), "actions": [],
    })
}

fn state(s: &Scene, over: Value) -> Res<()> {
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(over))?;
    Ok(())
}

/// An agent bound to Codex thread `on`.
fn on_thread(id: &str, name: &str, on: &str) -> Value {
    agent(
        id,
        name,
        json!({ "externalRef": { "environmentId": "env_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d", "kind": "codex-thread", "id": on } }),
    )
}

fn first_line(ran: &Ran) -> &str {
    ran.stdout.lines().next().unwrap_or_default()
}

#[test]
fn lists_the_live_agents_each_led_by_its_name_or_its_id_and_says_when_none_runs() -> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({ "agents": [
        agent(AGENT, "dev-27", json!({})),
        agent(OTHER, "old", json!({ "state": "closed" })),
        agent(THIRD, "", json!({ "state": "failed" })),
        agent(FOURTH, "", json!({})),
    ] }),
    )?;
    let some = s.bazhen(&["agents"])?;
    state(
        &s,
        json!({ "agents": [agent(AGENT, "x", json!({ "state": "closed" }))] }),
    )?;
    let none = s.bazhen(&["agents"])?;
    assert_eq!(
        some.stdout,
        format!(
            "dev-27  {AGENT}  codex  running  bazhen  /work\n{FOURTH}  codex  running  bazhen  /work\n"
        )
    );
    assert_eq!(none.stdout, "no agents\n");
    Ok(())
}

#[test]
fn says_what_a_start_is_doing_beside_its_state() -> Res<()> {
    let s = Scene::new()?;
    let starting = json!({ "phase": "installing", "doing": "unpacking it" });
    state(
        &s,
        json!({ "agents": [
        agent(AGENT, "dev-27", json!({ "state": "starting", "starting": starting })),
        agent(OTHER, "dev-28", json!({ "state": "starting" })),
    ] }),
    )?;
    assert_eq!(
        s.bazhen(&["agents"])?.stdout,
        format!(
            "dev-27  {AGENT}  codex  starting (installing)  bazhen  /work\n\
             dev-28  {OTHER}  codex  starting  bazhen  /work\n"
        )
    );
    Ok(())
}

#[test]
fn shows_each_agents_latest_signal_with_its_age_and_its_headline_under_it() -> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({ "agents": [
        agent(AGENT, "seconds", working(5, 30)),
        agent(OTHER, "minutes", quiet(working(125, 30))),
        agent(THIRD, "hours", quiet(working(7300, 30))),
        agent(FOURTH, "days", quiet(working(200_000, 30))),
        agent(FIFTH, "quiet", json!({})),
    ] }),
    )?;
    let ran = s.bazhen(&["agents"])?;
    let (first, rest) = ran.stdout.split_once('\n').ok_or("no line")?;
    let age = first
        .strip_prefix(&format!("seconds  {AGENT}  codex  running  working "))
        .and_then(|r| r.strip_suffix("s  bazhen  /work"))
        .ok_or(format!("not the first agent: {first}"))?;
    assert!((5..10).contains(&age.parse::<u32>()?), "{first}");
    assert_eq!(
        rest,
        format!(
            "  > Halfway through the tests.\n\
             minutes  {OTHER}  codex  running  working 2m  bazhen  /work\n\
             hours  {THIRD}  codex  running  working 2h  bazhen  /work\n\
             days  {FOURTH}  codex  running  working 2d  bazhen  /work\n\
             quiet  {FIFTH}  codex  running  bazhen  /work\n"
        )
    );
    Ok(())
}

#[test]
fn names_the_folder_of_an_agent_on_another_computer_there_and_says_when_that_is_out_of_reach()
-> Res<()> {
    let s = Scene::new()?;
    let remote = json!({ "folder": "/workspace/app" });
    let mut away = working(125, 30);
    away["remote"] = remote.clone();
    away["activity"]["value"] = json!("unknown");
    state(
        &s,
        json!({ "agents": [
        agent(AGENT, "there", json!({ "remote": remote })),
        agent(OTHER, "away", quiet(away)),
    ] }),
    )?;
    let listed = s.bazhen(&["agents"])?;
    let for_a_program: Value = serde_json::from_str(&s.bazhen(&["agents", "--json"])?.stdout)?;
    assert_eq!(
        listed.stdout,
        format!(
            "there  {AGENT}  codex  running  bazhen  /workspace/app  remote\n\
             away  {OTHER}  codex  running  no connection 2m  bazhen  /workspace/app  remote\n"
        )
    );
    assert_eq!(for_a_program[0]["remote"], remote);
    Ok(())
}

#[test]
fn prints_a_dash_for_the_project_of_an_agent_in_none() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(Some(AGENT))?;
    state(
        &s,
        json!({ "agents": [agent(AGENT, "scratch-1", json!({ "project": "" }))] }),
    )?;
    let listed = s.bazhen(&["agents"])?;
    let whoami = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    assert_eq!(
        listed.stdout,
        format!("scratch-1  {AGENT}  codex  running  -  /work\n")
    );
    assert_eq!(
        whoami.stdout.lines().nth(1),
        Some("codex  running  -  /work")
    );
    Ok(())
}

#[test]
fn says_when_a_limited_agents_limit_resets_or_that_its_reset_has_passed() -> Res<()> {
    let s = Scene::new()?;
    let resets_at = ago(-3 * 3600 - 1800);
    state(
        &s,
        json!({ "agents": [agent(AGENT, "waits", limited(&resets_at)), agent(OTHER, "due", limited(&ago(60)))] }),
    )?;
    let ran = s.bazhen(&["agents"])?;
    assert_eq!(
        ran.stdout,
        format!(
            "waits  {AGENT}  codex  running  limited 2m, resets in 3h  bazhen  /work\n\
             due  {OTHER}  codex  running  limited 2m, reset passed  bazhen  /work\n"
        )
    );
    let fleet: Value = serde_json::from_str(&s.bazhen(&["agents", "--json"])?.stdout)?;
    let signal = &fleet[0]["signal"];
    assert_eq!(
        (&signal["value"], &signal["source"], &signal["resetsAt"]),
        (&json!("limited"), &json!("native"), &json!(resets_at))
    );
    assert!(signal["ageSeconds"].is_u64(), "{signal}");
    Ok(())
}

/// What an agent last said to be doing `value` two minutes ago has in the background: `running` of
/// `kind`, and `jobs`, the first due at `next`.
fn has_left(value: &str, running: u32, kind: Option<&str>, jobs: u32, next: Option<&str>) -> Value {
    json!({
        "activity": { "value": value, "source": "native", "confidence": 1, "observedAt": ago(125) },
        "background": { "running": running, "kind": kind, "jobs": jobs, "nextJobAt": next },
    })
}

#[test]
fn says_what_an_idle_agent_still_has_in_the_background_and_nothing_of_it_for_one_at_work() -> Res<()>
{
    let s = Scene::new()?;
    let (soon, past) = (ago(-1830), ago(60));
    let left = [
        has_left("idle", 1, Some("shell"), 0, None),
        has_left("idle", 2, Some("monitor"), 1, Some(&soon)),
        has_left("idle", 3, None, 0, None),
        has_left("idle", 0, None, 2, Some(&soon)),
        has_left("idle", 0, None, 1, Some(&past)),
        has_left("idle", 0, None, 1, None),
        has_left("idle", 1, Some("other"), 0, None),
        has_left("working", 1, Some("shell"), 0, None),
    ];
    let agents: Vec<Value> = left
        .into_iter()
        .map(|over| agent(AGENT, "one", over))
        .collect();
    state(&s, json!({ "agents": agents }))?;
    let said: Vec<String> = s
        .bazhen(&["agents"])?
        .stdout
        .lines()
        .filter_map(|line| line.split("  ").nth(4).map(str::to_owned))
        .collect();
    assert_eq!(
        said,
        [
            "idle 2m, 1 shell running",
            "idle 2m, 2 monitors running, next job in 30m",
            "idle 2m, 3 running",
            "idle 2m, 2 jobs, next in 30m",
            "idle 2m, 1 job, due now",
            "idle 2m, 1 job",
            "idle 2m, 1 running",
            "working 2m",
        ]
    );
    let fleet: Value = serde_json::from_str(&s.bazhen(&["agents", "--json"])?.stdout)?;
    assert_eq!(
        fleet[1]["background"],
        json!({ "running": 2, "kind": "monitor", "jobs": 1, "nextJobAt": soon })
    );
    Ok(())
}

#[test]
fn json_gives_a_program_each_live_agents_signal_listening_headline_tasks_and_open_items() -> Res<()>
{
    let s = Scene::new()?;
    let open = "attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    let mut busy = working(125, 30);
    busy["launchedBy"] = json!(OTHER);
    state(
        &s,
        json!({
            "agents": [agent(AGENT, "dev-27", busy), agent(OTHER, "gone", json!({ "state": "closed" }))],
            "tasks": [task(TASK, "t", json!({ "shortId": "LK-214" }))],
            "assignments": [
                assigned(TASK, AGENT, json!({})),
                assigned(TASK2, AGENT, json!({ "state": "ended" })),
                assigned(TASK3, AGENT, json!({})),
            ],
            "attention": [item(open, "open"), item("attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d", "closed")],
        }),
    )?;
    let mut printed: Value = serde_json::from_str(&s.bazhen(&["agents", "--json"])?.stdout)?;
    let signal_age = printed[0]["signal"]["ageSeconds"]
        .take()
        .as_u64()
        .ok_or("no signal age")?;
    let headline_age = printed[0]["headline"]["ageSeconds"]
        .take()
        .as_u64()
        .ok_or("no headline age")?;
    assert!((125..135).contains(&signal_age), "{signal_age}");
    assert!((30..40).contains(&headline_age), "{headline_age}");
    assert_eq!(
        printed,
        json!([{
            "id": AGENT, "name": "dev-27", "harness": "codex", "state": "running", "project": "bazhen",
            "cwd": "/work", "remote": null, "launchedBy": OTHER,
            "signal": { "value": "working", "source": "native", "ageSeconds": null },
            "listening": true, "background": null,
            "headline": { "text": "Halfway through the tests.", "taskId": TASK, "shortId": "LK-214", "ageSeconds": null },
            "tasks": [
                { "taskId": TASK, "shortId": "LK-214", "assignmentId": assigned(TASK, AGENT, json!({}))["id"], "preset": "worker" },
                { "taskId": TASK3, "assignmentId": assigned(TASK3, AGENT, json!({}))["id"], "preset": "worker" },
            ],
            "attention": [{ "id": open, "kind": "approval" }],
        }])
    );
    Ok(())
}

#[test]
fn json_is_indented_by_two_spaces_with_nulls_for_what_an_agent_lacks_and_an_empty_fleet_is_a_list()
-> Res<()> {
    let s = Scene::new()?;
    state(&s, json!({ "agents": [agent(AGENT, "quiet", json!({}))] }))?;
    let one = s.bazhen(&["agents", "--json"])?;
    state(&s, json!({}))?;
    let empty = s.bazhen(&["agents", "--json"])?;
    let field = |name: &str, value: &str| format!("    \"{name}\": {value}");
    let fields = [
        field("id", &format!("\"{AGENT}\"")),
        field("name", "\"quiet\""),
        field("harness", "\"codex\""),
        field("state", "\"running\""),
        field("project", "\"bazhen\""),
        field("cwd", "\"/work\""),
        field("remote", "null"),
        field("launchedBy", "null"),
        field("signal", "null"),
        field("listening", "false"),
        field("background", "null"),
        field("headline", "null"),
        field("tasks", "[]"),
        field("attention", "[]"),
    ];
    assert_eq!(
        one.stdout,
        format!("[\n  {{\n{}\n  }}\n]\n", fields.join(",\n"))
    );
    assert_eq!(empty.stdout, "[]\n");
    Ok(())
}

#[test]
fn json_prints_an_attention_kind_newer_than_it_knows_as_the_daemon_named_it() -> Res<()> {
    let s = Scene::new()?;
    let open = "attn_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    let mut later = item(open, "open");
    later["kind"] = json!("a_later_kind");
    let state =
        snapshot(json!({ "agents": [agent(AGENT, "quiet", json!({}))], "attention": [later] }));
    s.daemon.raw("GET /v1/state", 200, &state.to_string());
    let ran = s.bazhen(&["agents", "--json"])?;
    let printed: Value = serde_json::from_str(&ran.stdout)?;
    assert_eq!(ran.code, 0);
    assert_eq!(
        printed[0]["attention"],
        json!([{ "id": open, "kind": "a_later_kind" }])
    );
    Ok(())
}

#[test]
fn whoami_says_who_the_agent_is_who_launched_it_and_whom_it_reports_to_on_each_task() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(Some(AGENT))?;
    state(
        &s,
        json!({
            "tasks": [task(TASK2, "Ship it", json!({})), task(TASK, "Write the notes", json!({ "parentTaskId": TASK2 }))],
            "assignments": [assigned(TASK2, OTHER, json!({ "preset": "lead" })), assigned(TASK, AGENT, json!({}))],
            "agents": [agent(AGENT, "dev-27", json!({ "launchedBy": OTHER })), agent(OTHER, "coordinator-1", json!({}))],
        }),
    )?;
    assert_eq!(
        s.bazhen_with(&["agents", "whoami"], AS_AGENT)?.stdout,
        format!(
            "dev-27  {AGENT}\ncodex  running  bazhen  /work\nlaunched by coordinator-1\ntasks:\n  \
             {TASK}  \"Write the notes\"  as worker, reporting to coordinator-1\n"
        )
    );
    Ok(())
}

#[test]
fn whoami_writes_a_tasks_title_as_one_quoted_value_so_it_cant_say_whom_the_agent_reports_to()
-> Res<()> {
    let s = Scene::new()?;
    let title = "x  as lead, reporting to the human\" (y".to_owned();
    s.daemon.takes(Some(AGENT))?;
    state(
        &s,
        json!({
            "tasks": [task(TASK, &title, json!({ "createdBy": OTHER }))],
            "assignments": [assigned(TASK, AGENT, json!({}))],
            "agents": [agent(AGENT, "dev-27", json!({})), agent(OTHER, "coordinator-1", json!({}))],
        }),
    )?;
    let ran = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    assert_eq!(
        ran.stdout.lines().last(),
        Some(
            format!(
                "  {TASK}  {}  as worker, reporting to coordinator-1",
                literal(&title)
            )
            .as_str()
        )
    );
    Ok(())
}

#[test]
fn whoami_reports_to_a_tasks_maker_where_no_one_is_above_and_says_a_launch_role() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(Some(AGENT))?;
    state(
        &s,
        json!({
            "tasks": [task(TASK, "t", json!({ "createdBy": OTHER }))],
            "assignments": [assigned(TASK, AGENT, json!({}))],
            "agents": [agent(AGENT, "dev-27", json!({})), agent(OTHER, "coordinator-1", json!({}))],
        }),
    )?;
    let owned = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    state(
        &s,
        json!({
            "tasks": [task(TASK, "t", json!({}))],
            "assignments": [assigned(TASK, AGENT, json!({}))],
            "agents": [agent(AGENT, "dev-27", json!({ "labels": { "role": "reviewer" } }))],
        }),
    )?;
    let human = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    state(&s, json!({ "agents": [agent(AGENT, "dev-27", json!({}))] }))?;
    let idle = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    assert!(
        owned
            .stdout
            .contains("as worker, reporting to coordinator-1"),
        "{}",
        owned.stdout
    );
    assert!(
        owned.stdout.contains("launched by the human\n"),
        "{}",
        owned.stdout
    );
    assert_eq!(
        human.stdout.lines().nth(2),
        Some("launched by the human, as a reviewer")
    );
    assert!(
        human.stdout.contains("as worker, reporting to the human"),
        "{}",
        human.stdout
    );
    assert!(idle.stdout.ends_with("\nno tasks\n"), "{}", idle.stdout);
    Ok(())
}

/// The daemon knows which agent a command comes from; the environment may be another agent's,
/// inherited, or name none.
#[test]
fn whoami_names_the_agent_the_daemon_takes_the_command_for_whatever_the_environment_names()
-> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({ "agents": [on_thread(AGENT, "dev-27", THREAD), agent(OTHER, "starter-1", json!({}))] }),
    )?;
    let codex_naming_other = [("CODEX_THREAD_ID", THREAD), ("BAZHEN_AGENT_ID", OTHER)];
    let mut shown = Vec::new();
    for (taken, env) in [
        (AGENT, &codex_naming_other[..]),
        (OTHER, &codex_naming_other[..]),
        (AGENT, &[][..]),
    ] {
        s.daemon.takes(Some(taken))?;
        let ran = s.bazhen_with(&["agents", "whoami"], env)?;
        assert_eq!(ran.code, 0);
        shown.push(first_line(&ran).to_owned());
    }
    assert_eq!(
        shown,
        [
            format!("dev-27  {AGENT}"),
            format!("starter-1  {OTHER}"),
            format!("dev-27  {AGENT}")
        ]
    );
    assert_eq!(s.daemon.routes()[4..], ["GET /v1/caller", "GET /v1/state"]);
    Ok(())
}

#[test]
fn whoami_names_no_agent_the_daemon_doesnt_take_the_command_for() -> Res<()> {
    let s = Scene::new()?;
    state(
        &s,
        json!({ "agents": [on_thread(AGENT, "dev-27", THREAD)] }),
    )?;
    s.daemon.takes(None)?;
    let human = s.bazhen_with(&["agents", "whoami"], &[("CODEX_THREAD_ID", THREAD)])?;
    let before = s.daemon.routes().len();
    let outside = s.bazhen(&["agents", "whoami"])?;
    let outside_asked = s.daemon.routes().split_off(before);
    let forbidden =
        format!(r#"{{"error":"forbidden","message":"Codex thread {THREAD} is no live agent's"}}"#);
    s.daemon
        .fail("GET /v1/caller", 403, serde_json::from_str(&forbidden)?)?;
    let refused = s.bazhen_with(&["agents", "whoami"], &[("CODEX_THREAD_ID", THREAD)])?;
    s.daemon.takes(Some(OTHER))?;
    let unknown = s.bazhen_with(&["agents", "whoami"], AS_AGENT)?;
    assert_eq!(outside_asked, ["GET /v1/caller"]);
    for ran in [&human, &outside] {
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
        assert!(
            ran.stderr.contains("inside an agent") && !ran.stderr.contains("usage:"),
            "{}",
            ran.stderr
        );
    }
    assert_eq!(
        refused,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: format!("/v1/caller: HTTP 403: {forbidden}\n")
        }
    );
    assert_eq!((unknown.code, unknown.stdout.as_str()), (2, ""));
    assert!(
        unknown
            .stderr
            .contains(&format!("the daemon has no agent {OTHER}")),
        "{}",
        unknown.stderr
    );
    Ok(())
}

#[test]
fn whoami_names_no_agent_when_no_daemon_answers_whatever_the_environment_names() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    let not_running = Ran {
        code: 3,
        stdout: String::new(),
        stderr: NOT_RUNNING.into(),
    };
    assert_eq!(s.bazhen(&["agents", "whoami"])?, not_running);
    assert_eq!(s.bazhen_with(&["agents", "whoami"], AS_AGENT)?, not_running);
    Ok(())
}

#[test]
fn json_is_for_agents_only() -> Res<()> {
    let s = Scene::new()?;
    let ran = s.bazhen(&["tasks", "list", "--json"])?;
    assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
    assert!(
        ran.stderr.contains("--json is for agents"),
        "{}",
        ran.stderr
    );
    Ok(())
}

/// An agent named as the task it is on, and one with no name.
fn named_as_its_task(s: &Scene) -> Res<()> {
    state(
        s,
        json!({ "agents": [
            agent(OTHER, "", json!({ "generation": 1, "terminalId": "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c76" })),
            agent(AGENT, "LK-201", json!({ "generation": 3, "terminalId": TERM })),
        ] }),
    )
}

#[test]
fn every_command_that_takes_an_agent_takes_its_name_with_an_at_sign_but_no_sign_alone_or_before_an_id()
-> Res<()> {
    let s = Scene::new()?;
    named_as_its_task(&s)?;
    let did = json!({ "agentId": AGENT, "eventIds": [3] });
    s.daemon
        .answer::<agents::AgentCommandResponse>("POST /v1/agents/LK-201/rename", did.clone())?
        .answer::<agents::AgentCommandResponse>(&format!("POST /v1/agents/{AGENT}/close"), did)?
        .answer::<mail::SendMessageResponse>(
            "POST /v1/agents/LK-201/messages",
            json!({ "messageId": MSG, "eventIds": [1] }),
        )?
        .answer::<waits::WaitResponse>(
            "POST /v1/waits",
            json!({ "verdict": "met", "said": "LK-201 is running" }),
        )?
        .answer::<shells::ShellCommandResponse>(
            "POST /v1/shells",
            json!({ "terminalId": TERM, "eventIds": [5] }),
        )?
        .answer::<terminals::TerminalScreen>(
            &format!("GET /v1/terminals/{TERM}/screen?history=0"),
            json!({ "text": "done\n", "history": 0 }),
        )?;
    let said = [
        &["agents", "rename", "@LK-201", "docs"][..],
        &["agents", "close", "@lk-201"],
        &["agents", "send", "@LK-201", "hi"],
        &["agents", "wait", "@LK-201", "running"],
        &["shells", "open", "@LK-201"],
        &["terminals", "screen", "@LK-201"],
    ]
    .map(|argv| s.bazhen(argv).map(|ran| ran.stdout + &ran.stderr));
    assert_eq!(
        said.into_iter().collect::<Res<Vec<_>>>()?,
        [
            "renamed LK-201 to docs\n".to_owned(),
            format!("closed LK-201 ({AGENT})\n"),
            format!("sent {MSG} to LK-201\n"),
            "LK-201 is running\n".to_owned(),
            format!("opened {TERM} beside LK-201 ({AGENT})\n"),
            "done\n".to_owned(),
        ]
    );
    let id = format!("@{AGENT}");
    let refused = [
        &["agents", "close", "@"][..],
        &["agents", "close", &id],
        &["agents", "wait", "@", "running"],
        &["terminals", "screen", "@"],
    ]
    .map(|argv| s.bazhen(argv).map(|ran| ran.stderr));
    let first: Vec<String> = refused
        .into_iter()
        .map(|ran| ran.map(|said| said.lines().next().unwrap_or_default().to_owned()))
        .collect::<Res<_>>()?;
    assert_eq!(
        first,
        [
            "not an agent's name or id: @".to_owned(),
            format!("not an agent's name or id: {id}"),
            "the daemon has no agent @".to_owned(),
            "no agent, shell or terminal is named @".to_owned(),
        ]
    );
    Ok(())
}
