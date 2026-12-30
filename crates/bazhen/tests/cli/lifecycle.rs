//! `bazhen agents launch`, `close`, `respawn`, `relaunch` and `signal`: what each asks of the
//! daemon, for which agent at which generation, and how a refusal reaches the user. A command is
//! sent once: a refusal is printed, never retried. Only a start cut short is asked after again,
//! by its key or by the agent's state.

use std::time::Duration;

use bazhen::bazhen_protocol::agents;
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, OTHER, agent, shell, snapshot};
use crate::support::{KEY, Ran, Res, Scene, Terminal, masked};

const TERM: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const LAUNCH: &str = "POST /v1/agents";

fn running() -> Value {
    agent(
        AGENT,
        "reviewer",
        json!({ "generation": 3, "terminalId": TERM }),
    )
}

/// The daemon holding `agents`, and answering each command on one with `event_ids`.
fn holding(s: &Scene, agents: &[Value], event_ids: &[u64]) -> Res<()> {
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({ "agents": agents })))?;
    for a in agents {
        let id = a
            .get("id")
            .and_then(Value::as_str)
            .ok_or("an agent without an id")?;
        for action in ["close", "respawn", "restart", "relaunch", "signal"] {
            s.daemon.answer::<agents::AgentCommandResponse>(
                &format!("POST /v1/agents/{id}/{action}"),
                json!({ "agentId": id, "eventIds": event_ids }),
            )?;
        }
    }
    Ok(())
}

fn launched(s: &Scene) -> Res<()> {
    for route in [LAUNCH, "POST /v1/presets/worker/agents"] {
        s.daemon.answer::<agents::LaunchAgentResponse>(
            route,
            json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
        )?;
    }
    Ok(())
}

/// Each POST the CLI sent: its path, and its body as `masked` reads it.
fn posted(s: &Scene) -> Vec<(String, Value)> {
    s.daemon
        .received()
        .into_iter()
        .filter(|r| r.method == "POST")
        .map(|r| (r.path, masked(&r.body.unwrap_or_default())))
        .collect()
}

fn ok(stdout: String) -> Ran {
    Ran {
        code: 0,
        stdout,
        stderr: String::new(),
    }
}

fn failed(stderr: String) -> Ran {
    Ran {
        code: 1,
        stdout: String::new(),
        stderr,
    }
}

#[test]
fn launch_starts_the_harness_where_it_runs_or_in_dir_named_with_the_role_and_window_given()
-> Res<()> {
    let s = Scene::new()?;
    launched(&s)?;
    let named = s.bazhen(&[
        "agents",
        "launch",
        "claude-code",
        "--name",
        "reviewer",
        "--project",
        "Lark",
        "--as",
        "worker",
    ])?;
    s.bazhen(&["agents", "launch", "codex", "--compact-window", "300000"])?;
    s.bazhen(&["agents", "launch", "codex", "--dir", "sub/../app"])?;
    s.bazhen(&["agents", "launch", "codex", "--dir", "~/app"])?;
    s.bazhen(&[
        "agents",
        "launch",
        "claude-code",
        "--model",
        "claude-opus-5-5[1m]",
        "--permission-mode",
        "acceptEdits",
    ])?;
    s.bazhen(&["agents", "launch", "codex", "--permission-mode", "readOnly"])?;
    let unnamed = s.bazhen(&["agents", "launch", "codex"])?;
    let json: Value =
        serde_json::from_str(&s.bazhen(&["agents", "launch", "codex", "--json"])?.stdout)?;
    assert_eq!(named, ok(format!("launched reviewer ({AGENT})\n")));
    assert_eq!(unnamed.stdout, format!("launched {AGENT}\n"));
    assert_eq!(
        json,
        json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] })
    );
    let dir = s.dir.display().to_string();
    let (paths, bodies): (Vec<String>, Vec<Value>) = posted(&s).into_iter().unzip();
    assert_eq!(
        paths[..2],
        [
            "/v1/presets/worker/agents".to_owned(),
            "/v1/agents".to_owned()
        ]
    );
    assert_eq!(
        bodies[..6],
        [
            json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": dir, "project": "Lark", "name": "reviewer" }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": dir, "compactWindowTokens": 300_000 }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": format!("{dir}/app") }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": "~/app" }),
            json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": dir, "model": "claude-opus-5-5[1m]", "permissionMode": "acceptEdits" }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": dir, "permissionMode": "readOnly" }),
        ]
    );
    Ok(())
}

#[test]
fn each_command_goes_to_the_agent_named_at_its_generation_as_its_switches_ask() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let runs = [
        s.bazhen(&["agents", "close", "reviewer"])?,
        s.bazhen(&["agents", "respawn", "REVIEWER"])?,
        s.bazhen(&["agents", "restart", "reviewer"])?,
        s.bazhen(&["agents", "relaunch", "reviewer"])?,
        s.bazhen(&["agents", "signal", "reviewer", "TERM"])?,
    ];
    s.bazhen(&["agents", "close", AGENT, "--confirm-busy"])?;
    s.bazhen(&["agents", "close", AGENT, "--force"])?;
    s.bazhen(&["agents", "restart", AGENT, "--confirm-busy"])?;
    s.bazhen(&["agents", "relaunch", AGENT, "--fresh"])?;
    assert_eq!(
        runs,
        [
            ok(format!("closed reviewer ({AGENT})\n")),
            ok(format!("respawned reviewer ({AGENT})\n")),
            ok(format!("restarted reviewer ({AGENT})\n")),
            ok(format!("relaunched reviewer ({AGENT})\n")),
            ok(format!("sent SIGTERM to reviewer ({AGENT})\n")),
        ]
    );
    let to = |action: &str, extra: Value| {
        let mut body = json!({ "idempotencyKey": KEY, "generation": 3 });
        if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
            body.extend(extra);
        }
        (format!("/v1/agents/{AGENT}/{action}"), body)
    };
    assert_eq!(
        posted(&s),
        [
            to("close", json!({})),
            to("respawn", json!({})),
            to("restart", json!({})),
            to("relaunch", json!({})),
            to("signal", json!({ "signal": "SIGTERM" })),
            to("close", json!({ "confirmBusy": true })),
            to("close", json!({ "force": true })),
            to("restart", json!({ "confirmBusy": true })),
            to("relaunch", json!({ "fresh": true })),
        ]
    );
    Ok(())
}

#[test]
fn takes_a_name_as_the_live_agent_holding_it_and_an_id_as_that_agent_whatever_its_state() -> Res<()>
{
    let s = Scene::new()?;
    holding(
        &s,
        &[
            agent(
                OTHER,
                "reviewer",
                json!({ "state": "closed", "generation": 1 }),
            ),
            running(),
        ],
        &[7],
    )?;
    s.bazhen(&["agents", "close", "reviewer"])?;
    s.bazhen(&["agents", "close", OTHER])?;
    let paths: Vec<String> = posted(&s).into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        paths,
        [
            format!("/v1/agents/{AGENT}/close"),
            format!("/v1/agents/{OTHER}/close")
        ]
    );
    Ok(())
}

#[test]
fn signal_reads_a_signal_as_kill_does_and_refuses_any_other() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    for given in ["int", "SIGHUP", "Kill", "sigterm"] {
        assert_eq!(
            s.bazhen(&["agents", "signal", AGENT, given])?.code,
            0,
            "{given}"
        );
    }
    let usr1 = s.bazhen(&["agents", "signal", AGENT, "USR1"])?;
    let none = s.bazhen(&["agents", "signal", AGENT])?;
    let sent: Vec<Value> = posted(&s)
        .into_iter()
        .filter_map(|(_, body)| body.get("signal").cloned())
        .collect();
    assert_eq!(sent, ["SIGINT", "SIGHUP", "SIGKILL", "SIGTERM"]);
    assert_eq!(
        [usr1, none].map(|r| (
            r.code,
            r.stderr.lines().next().unwrap_or_default().to_owned()
        )),
        [
            (2, "the signal is INT, TERM, HUP or KILL, not USR1".into()),
            (2, "missing the signal".into()),
        ]
    );
    Ok(())
}

#[test]
fn refuses_sending_nothing_an_agent_the_daemon_doesnt_have_or_one_with_no_terminal_yet() -> Res<()>
{
    let s = Scene::new()?;
    holding(
        &s,
        &[agent(OTHER, "starting", json!({ "state": "starting" }))],
        &[7],
    )?;
    let missing = s.bazhen(&["agents", "respawn", "nobody"])?;
    let early = s.bazhen(&["agents", "close", "starting"])?;
    assert_eq!(
        [missing, early],
        [
            failed("the daemon has no agent nobody\n".into()),
            failed(format!("starting ({OTHER}) has no terminal yet\n")),
        ]
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/state", "GET /v1/state"]);
    Ok(())
}

/// A refusal is printed as the daemon wrote it, after the route, and the command isn't sent
/// again; only a close or restart refused as busy, and not confirmed, adds how to do it anyway.
#[test]
fn prints_a_refusal_as_the_daemon_said_it_sent_once_saying_how_to_close_a_busy_agent_anyway()
-> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let close = format!("/v1/agents/{AGENT}/close");
    let busy = format!(
        r#"{{"error":"busy","message":"vim is running in reviewer; close anyway to end it","busy":[{{"terminalId":"{TERM}","program":"vim"}}]}}"#
    );
    let cases = [
        (
            busy.as_str(),
            &["agents", "close", "reviewer"][..],
            "close again with --confirm-busy to end what runs\n",
        ),
        (
            r#"{"error":"busy","message":"less is running in reviewer"}"#,
            &["agents", "close", "reviewer", "--confirm-busy"][..],
            "",
        ),
        (
            r#"{"error":"conflict","message":"reviewer is closing"}"#,
            &["agents", "close", "reviewer"][..],
            "",
        ),
        (
            r#"{"error":"stale_generation","message":"agent is at generation 4"}"#,
            &["agents", "close", "reviewer"][..],
            "",
        ),
    ];
    for (refusal, argv, then) in cases {
        s.daemon.fail(
            &format!("POST {close}"),
            409,
            serde_json::from_str(refusal)?,
        )?;
        assert_eq!(
            s.bazhen(argv)?,
            failed(format!("{close}: HTTP 409: {refusal}\n{then}")),
            "{refusal}"
        );
    }
    assert_eq!(s.daemon.calls(&format!("POST {close}")).len(), cases.len());
    Ok(())
}

#[test]
fn says_how_to_restart_an_agent_at_work_anyway_unless_that_was_confirmed() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let restart = format!("/v1/agents/{AGENT}/restart");
    let busy = r#"{"error":"busy","message":"reviewer is at work"}"#;
    let route = format!("POST {restart}");
    s.daemon.fail(&route, 409, serde_json::from_str(busy)?)?;
    let refused = s.bazhen(&["agents", "restart", "reviewer"])?;
    s.daemon.fail(&route, 409, serde_json::from_str(busy)?)?;
    let confirmed = s.bazhen(&["agents", "restart", "reviewer", "--confirm-busy"])?;
    let said = format!("{restart}: HTTP 409: {busy}\n");
    assert_eq!(
        [refused, confirmed],
        [
            failed(format!(
                "{said}restart it with --confirm-busy to stop what it is doing\n"
            )),
            failed(said),
        ]
    );
    Ok(())
}

#[test]
fn asks_as_the_agent_it_runs_in() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let signal = format!("/v1/agents/{AGENT}/signal");
    let forbidden = r#"{"error":"forbidden","message":"an agent can't do that"}"#;
    s.daemon.fail(
        &format!("POST {signal}"),
        403,
        serde_json::from_str(forbidden)?,
    )?;
    let ran = s.bazhen_with(
        &["agents", "signal", "reviewer", "INT"],
        &[("BAZHEN_AGENT_ID", OTHER)],
    )?;
    assert_eq!(ran, failed(format!("{signal}: HTTP 403: {forbidden}\n")));
    let asked_as: Vec<Option<String>> = s
        .daemon
        .calls(&format!("POST {signal}"))
        .iter()
        .map(|r| r.header("bazhen-agent-id"))
        .collect();
    assert_eq!(asked_as, [Some(OTHER.to_owned())]);
    Ok(())
}

#[test]
fn says_when_there_was_nothing_to_do_and_prints_the_answer_with_json() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[])?;
    let json: Value = serde_json::from_str(
        &s.bazhen(&["agents", "respawn", "reviewer", "--json"])?
            .stdout,
    )?;
    let plain = s.bazhen(&["agents", "respawn", "reviewer"])?;
    assert_eq!(json, json!({ "agentId": AGENT, "eventIds": [] }));
    assert_eq!(plain.stdout, format!("reviewer ({AGENT}): nothing to do\n"));
    Ok(())
}

/// Past the 5 s an ordinary call gets: a cold Codex app-server takes this long and more.
const SLOW_START: Duration = Duration::from_secs(6);

/// What the CLI says of an agent still starting once its 60 s ran out.
fn starting_still(label: &str) -> String {
    format!("{label} is starting still: bazhen agents wait {AGENT} running waits for it\n")
}

/// Fails unless the last two calls to `route` carry one idempotency key: a call cut short, and
/// the same call asked again.
fn sent_again(s: &Scene, route: &str) -> Res<()> {
    let sent = keys(s, route);
    let [.., cut, again] = sent.as_slice() else {
        return Err(format!("{route} wasn't sent again").into());
    };
    assert_eq!(cut, again, "{route}");
    Ok(())
}

/// The idempotency key of each call to `route`, as sent.
fn keys(s: &Scene, route: &str) -> Vec<Value> {
    s.daemon
        .calls(route)
        .into_iter()
        .filter_map(|r| r.body?.get("idempotencyKey").cloned())
        .collect()
}

/// The agent's state at its second read: past the first, which finds it to send the command.
fn then_reads(s: &Scene, after: &Value) -> Res<()> {
    s.daemon.answer_each::<agents::StateSnapshot>(
        "GET /v1/state",
        vec![
            snapshot(json!({ "agents": [running()] })),
            snapshot(json!({ "agents": [after] })),
        ],
    )?;
    Ok(())
}

#[test]
fn waits_for_the_daemon_to_set_up_the_harness_of_a_launch_respawn_restart_or_relaunch() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    s.daemon.answer_late::<agents::LaunchAgentResponse>(
        LAUNCH,
        SLOW_START,
        json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
    )?;
    for action in ["respawn", "restart", "relaunch"] {
        s.daemon.answer_late::<agents::AgentCommandResponse>(
            &format!("POST /v1/agents/{AGENT}/{action}"),
            SLOW_START,
            json!({ "agentId": AGENT, "eventIds": [7] }),
        )?;
    }
    let mut runs = [
        s.start(&["agents", "launch", "codex"])?,
        s.start(&["agents", "respawn", "reviewer"])?,
        s.start(&["agents", "restart", "reviewer"])?,
        s.start(&["agents", "relaunch", "reviewer"])?,
    ];
    let mut ran = Vec::new();
    for run in &mut runs {
        ran.push(run.ended()?);
    }
    assert_eq!(
        ran,
        [
            ok(format!("launched {AGENT}\n")),
            ok(format!("respawned reviewer ({AGENT})\n")),
            ok(format!("restarted reviewer ({AGENT})\n")),
            ok(format!("relaunched reviewer ({AGENT})\n")),
        ]
    );
    Ok(())
}

/// A launch cut short goes on in the daemon: asked again with its key, the daemon answers with
/// how far it got, and never launches a second agent.
#[test]
fn asks_after_a_launch_cut_short_by_its_key_saying_whether_it_is_starting_still() -> Res<()> {
    let s = Scene::new()?;
    let so_far = json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1] });
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(LAUNCH, so_far.clone())?;
    let starting = s.bazhen(&["agents", "launch", "codex", "--name", "reviewer"])?;
    sent_again(&s, LAUNCH)?;
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(LAUNCH, so_far.clone())?;
    let json = s.bazhen(&["agents", "launch", "codex", "--json"])?;
    sent_again(&s, LAUNCH)?;
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(
            LAUNCH,
            json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
        )?;
    let settled = s.bazhen(&["agents", "launch", "codex"])?;
    sent_again(&s, LAUNCH)?;
    let failure =
        r#"{"error":"launch_failed","message":"an earlier attempt failed: codex exited"}"#;
    s.daemon
        .fail_after_cutting(LAUNCH, 502, serde_json::from_str(failure)?)?;
    let refused = s.bazhen(&["agents", "launch", "codex"])?;
    sent_again(&s, LAUNCH)?;
    s.daemon.cut(LAUNCH);
    let gone = s.bazhen(&["agents", "launch", "codex"])?;
    sent_again(&s, LAUNCH)?;
    assert_eq!(
        starting,
        Ran {
            code: 5,
            stdout: String::new(),
            stderr: starting_still(&format!("reviewer ({AGENT})")),
        }
    );
    assert_eq!(
        (json.code, serde_json::from_str::<Value>(&json.stdout)?),
        (5, so_far)
    );
    assert_eq!(settled, ok(format!("launched {AGENT}\n")));
    assert_eq!(
        refused,
        failed(format!("/v1/agents: HTTP 502: {failure}\n"))
    );
    assert_eq!(gone.code, 3, "{}", gone.stderr);
    assert_eq!(s.daemon.calls(LAUNCH).len(), 10);
    Ok(())
}

/// Runs `agents <verb> reviewer` with `extra`, its post cut short and asked after once with
/// `answer`, the agent reading as `after` once the cut is seen.
fn cut_short(
    s: &Scene,
    verb: &str,
    extra: &[&str],
    after: &Value,
    answer: Result<Value, Value>,
) -> Res<Ran> {
    let route = format!("POST /v1/agents/{AGENT}/{verb}");
    holding(s, &[running()], &[7])?;
    then_reads(s, after)?;
    match answer {
        Ok(answered) => {
            s.daemon
                .answer_after_cutting::<agents::AgentCommandResponse>(&route, answered)?;
        }
        Err(refusal) => {
            s.daemon.fail_after_cutting(&route, 409, refusal)?;
        }
    }
    s.bazhen(&[&["agents", verb, "reviewer"][..], extra].concat())
}

fn answered() -> Value {
    json!({ "agentId": AGENT, "eventIds": [7] })
}

/// The agent at the next generation, its start settled.
fn moved_on() -> Value {
    agent(
        AGENT,
        "reviewer",
        json!({ "generation": 4, "terminalId": TERM }),
    )
}

/// A respawn or relaunch asked again would wait on the first, or run a start that failed again,
/// so the CLI reads where the agent stands, and asks again only once it has moved on.
#[test]
fn reads_where_a_respawn_or_relaunch_cut_short_left_the_agent() -> Res<()> {
    let s = Scene::new()?;
    let respawn = format!("POST /v1/agents/{AGENT}/respawn");
    let starting = agent(
        AGENT,
        "reviewer",
        json!({ "state": "starting", "generation": 4, "terminalId": TERM, "startRequestedAt": "2026-12-06T11:00:00Z", "lastStartedAt": "2026-12-06T11:00:00Z" }),
    );
    let still = cut_short(&s, "respawn", &[], &starting, Ok(answered()))?;
    let json = cut_short(&s, "respawn", &["--json"], &starting, Ok(answered()))?;
    let unsent = s.daemon.calls(&respawn).len();
    let mut took = Vec::new();
    for verb in ["respawn", "relaunch"] {
        took.push(cut_short(&s, verb, &[], &moved_on(), Ok(answered()))?);
        sent_again(&s, &format!("POST /v1/agents/{AGENT}/{verb}"))?;
    }
    // Moved on by someone else's command: the daemon's refusal of the repeat is printed.
    let moved = r#"{"error":"conflict","message":"agent is running"}"#;
    let refused = cut_short(
        &s,
        "respawn",
        &[],
        &moved_on(),
        Err(serde_json::from_str(moved)?),
    )?;
    sent_again(&s, &respawn)?;
    assert_eq!(
        still,
        Ran {
            code: 5,
            stdout: String::new(),
            stderr: starting_still(&format!("reviewer ({AGENT})")),
        }
    );
    assert_eq!(
        (json.code, serde_json::from_str::<Value>(&json.stdout)?),
        (5, starting)
    );
    assert_eq!(unsent, 2);
    assert_eq!(
        took,
        [
            ok(format!("respawned reviewer ({AGENT})\n")),
            ok(format!("relaunched reviewer ({AGENT})\n")),
        ]
    );
    assert_eq!(
        refused,
        failed(format!("/v1/agents/{AGENT}/respawn: HTTP 409: {moved}\n"))
    );
    Ok(())
}

#[test]
fn says_what_a_launch_or_respawn_cut_short_is_doing_in_its_harnesss_words() -> Res<()> {
    let s = Scene::new()?;
    let starting = agent(
        AGENT,
        "reviewer",
        json!({
            "state": "starting", "generation": 4, "terminalId": TERM,
            "startRequestedAt": "2026-12-06T11:00:00Z",
            "starting": { "phase": "installing", "doing": "unpacking its server" },
        }),
    );
    let respawn = cut_short(&s, "respawn", &[], &starting, Ok(answered()))?;
    let so_far = json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1] });
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(LAUNCH, so_far)?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [starting] })),
    )?;
    let launch = s.bazhen(&["agents", "launch", "codex", "--name", "reviewer"])?;
    let said = starting_still(&format!("reviewer ({AGENT})"))
        .replace(" still:", " still, unpacking its server:");
    assert_eq!([respawn.stderr, launch.stderr], [said.clone(), said]);
    Ok(())
}

/// Not started again, at the generation it was sent at: it may be queued behind the agent's
/// turn, or its call broke off before the daemon had it, so it isn't called failed, nor sent
/// again, which would run a start that failed a second time.
#[test]
fn says_a_respawn_restart_or_relaunch_nothing_shows_took_may_still_start() -> Res<()> {
    let s = Scene::new()?;
    let exited = agent(
        AGENT,
        "reviewer",
        json!({ "state": "exited", "generation": 3, "terminalId": TERM }),
    );
    let mut runs = Vec::new();
    for verb in ["respawn", "restart", "relaunch"] {
        runs.push(cut_short(&s, verb, &[], &exited, Ok(answered()))?);
        assert_eq!(
            s.daemon
                .calls(&format!("POST /v1/agents/{AGENT}/{verb}"))
                .len(),
            1,
            "{verb}"
        );
    }
    let may_yet = |verb: &str| Ran {
        code: 5,
        stdout: String::new(),
        stderr: format!(
            "reviewer ({AGENT}): the daemon hasn't answered the {verb}, and may still start the \
             agent: bazhen agents shows where it stands\n"
        ),
    };
    assert_eq!(runs, ["respawn", "restart", "relaunch"].map(may_yet));
    Ok(())
}

#[test]
fn refuses_a_mode_the_harness_lacks_and_a_model_that_isnt_one_sending_nothing() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (
            &["agents", "launch", "codex", "--permission-mode", "plan"],
            "--permission-mode for codex is ask, auto, readOnly, not plan",
        ),
        (
            &[
                "agents",
                "launch",
                "claude-code",
                "--permission-mode",
                "bypassPermissions",
            ],
            "--permission-mode for claude-code is ask, acceptEdits, plan, auto, not bypassPermissions",
        ),
        (
            &["agents", "launch", "codex", "--model", ".x"],
            "--model: a model is 1 to 100 letters, digits, '.', '_', ':', '/', '-', '[' or ']', and starts with a letter or digit, not .x",
        ),
        (
            &["agents", "launch", "codex", "--model", "gpt 5"],
            "--model: a model is 1 to 100 letters, digits, '.', '_', ':', '/', '-', '[' or ']', and starts with a letter or digit, not gpt 5",
        ),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stdout.as_str(), ran.stderr.lines().next()),
            (2, "", Some(*says)),
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

#[test]
fn starts_an_agent_on_the_past_session_its_launch_names() -> Res<()> {
    let s = Scene::new()?;
    launched(&s)?;
    s.bazhen(&[
        "agents",
        "launch",
        "codex",
        "--session",
        "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52",
    ])?;
    let dir = s.dir.display().to_string();
    let bodies: Vec<Value> = posted(&s).into_iter().map(|(_, body)| body).collect();
    assert_eq!(
        bodies,
        [
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": dir, "session": "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52" }),
        ]
    );
    Ok(())
}

#[test]
fn lists_the_past_sessions_of_the_folder_it_names_newest_first_with_who_holds_each() -> Res<()> {
    let s = Scene::new()?;
    let here = s.dir.display().to_string().replace('/', "%2F");
    let app = format!("{here}%2Fapp");
    let listed = json!({ "sessions": [
        { "id": "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b", "title": "Fix the login", "updatedAt": "2026-12-01T09:30:00.000Z", "heldBy": AGENT },
        { "id": "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52", "title": null, "updatedAt": "2026-11-30T17:05:12.250Z", "heldBy": null },
    ] });
    s.daemon.answer::<agents::PastSessionsResponse>(
        &format!("GET /v1/harnesses/claude-code/sessions?cwd={here}"),
        listed.clone(),
    )?;
    s.daemon.answer::<agents::PastSessionsResponse>(
        &format!("GET /v1/harnesses/codex/sessions?cwd={app}"),
        json!({ "sessions": [] }),
    )?;
    let plain = s.bazhen(&["agents", "sessions", "claude-code"])?;
    let json: Value = serde_json::from_str(
        &s.bazhen(&["agents", "sessions", "claude-code", "--json"])?
            .stdout,
    )?;
    let none = s.bazhen(&["agents", "sessions", "codex", "--dir", "app"])?;
    assert_eq!(
        plain,
        ok(format!(
            "4b8a3c21-6f0e-4d2a-9c7b-1e5f0a2d3c4b  2026-12-01T09:30:00.000Z  {AGENT}  Fix the login\n\
             019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52  2026-11-30T17:05:12.250Z  -\n"
        ))
    );
    assert_eq!(json, listed);
    assert_eq!(
        none,
        ok(format!(
            "no past sessions on codex in {}/app\n",
            s.dir.display()
        ))
    );
    assert_eq!(posted(&s), []);
    Ok(())
}

#[test]
fn refuses_a_session_that_isnt_a_past_sessions_id_sending_nothing() -> Res<()> {
    let s = Scene::new()?;
    for given in ["019A8F3C-5B7E-7D21-9F4A-0C1E2D3B4A52", "../x"] {
        let ran = s.bazhen(&["agents", "launch", "codex", "--session", given])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{given}");
        assert!(
            ran.stderr.starts_with("--session: ") && ran.stderr.contains(&format!("not {given}")),
            "{given}: {}",
            ran.stderr
        );
    }
    let extra = s.bazhen(&["agents", "sessions", "codex", "--name", "x"])?;
    assert_eq!(
        (extra.code, extra.stderr.lines().next()),
        (2, Some("agents sessions takes no --name"))
    );
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

fn launchers(s: &Scene, launchers: &Value) -> Res<()> {
    s.daemon.answer::<agents::LaunchersResponse>(
        "GET /v1/launchers",
        json!({ "launchers": launchers, "problem": null }),
    )?;
    Ok(())
}

#[test]
fn launch_starts_the_harness_a_launcher_names_through_it() -> Res<()> {
    let s = Scene::new()?;
    launched(&s)?;
    s.daemon.takes(None)?;
    launchers(
        &s,
        &json!([{ "name": "gateway", "harness": "claude-code", "command": ["wrapper", "claude"], "models": [], "started": "yes", "digest": "a".repeat(64), "problem": null }]),
    )?;
    let ran = s.bazhen(&["agents", "launch", "gateway", "--permission-mode", "plan"])?;
    assert_eq!(ran, ok(format!("launched {AGENT}\n")));
    let dir = s.dir.display().to_string();
    assert_eq!(
        posted(&s),
        [(
            "/v1/agents".to_owned(),
            json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": dir, "permissionMode": "plan", "launcher": "gateway", "launcherDigest": "a".repeat(64) })
        )]
    );
    Ok(())
}

fn devbox(started: &str) -> Value {
    json!([{ "name": "devbox", "harness": "opencode", "command": ["devbox", "where"], "connect": ["devbox", "up"], "models": ["maker/big"], "remote": true, "started": started, "digest": "a".repeat(64), "problem": null }])
}

#[test]
fn launch_says_the_model_and_effort_it_started_on_and_that_a_session_keeps_its_own() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(None)?;
    launchers(
        &s,
        &json!([{ "name": "gateway", "harness": "claude-code", "command": ["wrapper", "claude"], "models": [], "model": "maker-big-5", "effort": "high", "started": "yes", "digest": "a".repeat(64), "problem": null }]),
    )?;
    let answers = |on: Value| -> Res<()> {
        let mut answer = json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] });
        if let (Some(answer), Value::Object(on)) = (answer.as_object_mut(), on) {
            answer.extend(on);
        }
        s.daemon
            .answer::<agents::LaunchAgentResponse>("POST /v1/agents", answer)?;
        Ok(())
    };
    answers(json!({ "model": "maker-big-5", "effort": "high" }))?;
    assert_eq!(
        s.bazhen(&["agents", "launch", "gateway"])?,
        ok(format!("launched {AGENT} on maker-big-5 at high effort\n"))
    );
    answers(json!({}))?;
    let session = "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52";
    assert_eq!(
        s.bazhen(&["agents", "launch", "gateway", "--session", session])?,
        ok(format!(
            "launched {AGENT} on the session's own model: the model and effort gateway names are \
             for new sessions\n"
        ))
    );
    Ok(())
}

#[test]
fn launch_says_that_a_session_keeps_its_own_model_and_that_an_effort_wasnt_checked() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.takes(None)?;
    s.daemon.answer::<agents::LaunchersResponse>(
        "GET /v1/launchers",
        json!({ "launchers": [], "problem": null, "harnesses": [
            { "harness": "claude-code", "model": "maker-big-5[1m]", "effort": "high", "models": [] },
            { "harness": "codex", "models": ["small"] },
        ] }),
    )?;
    let started = json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] });
    s.daemon
        .answer::<agents::LaunchAgentResponse>("POST /v1/agents", started)?;
    let session = "019a8f3c-5b7e-7d21-9f4a-0c1e2d3b4a52";
    assert_eq!(
        s.bazhen(&["agents", "launch", "claude-code", "--session", session])?,
        ok(format!(
            "launched {AGENT} on the session's own model: the model and effort config.toml names \
             for claude-code are for new sessions\n"
        ))
    );
    assert_eq!(
        s.bazhen(&["agents", "launch", "codex", "--session", session])?,
        ok(format!("launched {AGENT}\n"))
    );
    s.daemon.answer::<agents::LaunchAgentResponse>(
        "POST /v1/agents",
        json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2],
            "model": "maker-big-5[1m]", "effort": "high", "effortUnchecked": true }),
    )?;
    let asks = [
        "agents",
        "launch",
        "claude-code",
        "--model",
        "maker-big-5[1m]",
    ];
    assert_eq!(
        s.bazhen(&asks)?,
        ok(format!(
            "launched {AGENT} on maker-big-5[1m] at high effort\n\
             The effort from config.toml wasn't checked: the harness didn't say which ones the \
             model takes.\n"
        ))
    );
    let sent = posted(&s).pop().map(|(_, sent)| sent["model"].clone());
    assert_eq!(sent, Some(json!("maker-big-5[1m]")));
    Ok(())
}

#[test]
fn lists_the_sessions_on_a_launchers_own_computer_having_shown_what_that_runs() -> Res<()> {
    let s = Scene::new()?;
    launchers(&s, &devbox("no"))?;
    s.daemon.takes(None)?;
    let digest = "a".repeat(64);
    let listed = json!({ "box": "a", "repositories": ["/work/app"], "sessions": [
        { "id": "ses_1", "title": "Fix the login", "folder": "/work/app", "updatedAt": "2026-12-01T09:30:00.000Z", "working": true, "heldBy": AGENT },
        { "id": "ses_2", "title": "", "folder": "/work/app/web", "updatedAt": "2026-11-30T17:05:12.250Z", "working": false, "heldBy": null },
    ] });
    let all = format!("GET /v1/launchers/devbox/sessions?digest={digest}");
    s.daemon
        .answer::<agents::RemoteSessionsResponse>(&all, listed.clone())?;
    s.daemon.answer::<agents::RemoteSessionsResponse>(
        &format!("GET /v1/launchers/devbox/sessions?search=log%20in&digest={digest}"),
        json!({ "box": null, "repositories": [], "sessions": [] }),
    )?;
    let ran = s.bazhen(&["agents", "sessions", "devbox"])?;
    let printed = format!(
        "ses_1  2026-12-01T09:30:00.000Z  working  /work/app  {AGENT}  Fix the login\n\
         ses_2  2026-11-30T17:05:12.250Z  idle  /work/app/web  -\n"
    );
    assert_eq!(
        (ran.code, ran.stdout, ran.stderr.as_str()),
        (
            0,
            printed,
            "This runs devbox where. Connecting would run devbox up.\n"
        )
    );
    let json = s.bazhen(&["agents", "sessions", "devbox", "--json"])?;
    assert_eq!(serde_json::from_str::<Value>(&json.stdout)?, listed);
    let none = s.bazhen(&["agents", "sessions", "devbox", "--search", "log in"])?;
    assert_eq!(none.stdout, "no such sessions on devbox\n");
    for (given, refused) in [
        (
            ["devbox", "--dir", "/work"],
            "agents sessions takes --dir only with a harness",
        ),
        (
            ["codex", "--search", "x"],
            "agents sessions takes --search only with a launcher",
        ),
    ] {
        let [on, option, value] = given;
        let ran = s.bazhen(&["agents", "sessions", on, option, value])?;
        assert_eq!((ran.code, ran.stderr.lines().next()), (2, Some(refused)));
    }
    Ok(())
}

const CONNECT: &str = "/v1/launchers/devbox/connect";

/// `devbox` in `config.toml`, whose way a person's `connect` finds as each of `stands` says in turn.
fn connecting(started: &str, stands: Vec<Value>) -> Res<Scene> {
    let s = Scene::new()?;
    launchers(&s, &devbox(started))?;
    s.daemon.takes(None)?;
    s.daemon.answer::<agents::LauncherConnection>(
        &format!("POST {CONNECT}"),
        json!({ "state": "connecting", "forSeconds": 0 }),
    )?;
    s.daemon
        .answer_each::<agents::LauncherConnection>(&format!("GET {CONNECT}"), stands)?;
    Ok(s)
}

#[test]
fn connects_a_launchers_computer_for_a_person_and_says_how_long_it_takes() -> Res<()> {
    let still = json!({ "state": "connecting", "forSeconds": 80 });
    let s = connecting("no", vec![still, json!({ "state": "connected" })])?;
    let ran = s.bazhen(&["agents", "connect", "devbox"])?;
    let told = "This runs devbox up.\n\
                Connecting to devbox, which can take minutes. Ctrl-C stops waiting, not connecting.\n\
                Still connecting, for 1 min 20 s.\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (0, "devbox is connected\n", told)
    );
    let shown = json!({ "digest": "a".repeat(64) });
    assert_eq!(posted(&s), [(CONNECT.to_owned(), shown)]);
    Ok(())
}

#[test]
fn says_why_a_launchers_computer_isnt_connected() -> Res<()> {
    let why = "Its command said: no box is free";
    let ends = |ended: Value| -> Res<(i32, Option<String>)> {
        let ran = connecting("yes", vec![ended])?.bazhen(&["agents", "connect", "devbox"])?;
        Ok((ran.code, ran.stderr.lines().last().map(str::to_owned)))
    };
    assert_eq!(
        ends(json!({ "state": "failed", "why": why }))?,
        (1, Some(format!("devbox isn't connected. {why}")))
    );
    let again = "Bazhen no longer knows of it: its launcher changed or Bazhen was restarted. \
                 Connect devbox again";
    assert_eq!(
        ends(json!({ "state": "none" }))?,
        (1, Some(again.to_owned()))
    );
    Ok(())
}

#[test]
fn connects_nothing_for_an_agent_or_where_there_is_nothing_to_connect() -> Res<()> {
    let s = connecting("yes", vec![json!({ "state": "connected" })])?;
    s.daemon.takes(Some(AGENT))?;
    let ran = s.bazhen(&["agents", "connect", "devbox"])?;
    let ask = "connecting devbox may start its computer, so a person does that: ask them to press \
               Connect where they start an agent through devbox, or to run bazhen agents connect \
               devbox\n";
    assert_eq!((ran.code, ran.stderr.as_str()), (1, ask));
    s.daemon.takes(None)?;
    launchers(
        &s,
        &json!([{ "name": "always", "harness": "opencode", "command": ["devbox", "where"], "models": [], "remote": true, "started": "yes", "digest": "a".repeat(64), "problem": null }]),
    )?;
    let none = "config.toml gives the launcher always no connect, the command that would open the \
                way to its computer\n";
    let ran = s.bazhen(&["agents", "connect", "always"])?;
    assert_eq!((ran.code, ran.stderr.as_str()), (1, none));
    let ran = s.bazhen(&["agents", "connect", "codex"])?;
    let harness =
        "agents connect takes a launcher whose sessions are on another computer, not codex";
    assert_eq!((ran.code, ran.stderr.lines().next()), (2, Some(harness)));
    assert_eq!(posted(&s), []);
    Ok(())
}

/// The daemon tells an agent whom to ask, and a person is told the command.
#[test]
fn tells_a_person_how_to_connect_where_a_list_or_a_launch_finds_no_way() -> Res<()> {
    let said = "devbox isn't connected. Its command said: asleep";
    let refusal = || json!({ "error": "not_connected", "message": said });
    let sessions = "GET /v1/launchers/devbox/sessions";
    for (agent, hint) in [
        (
            None,
            ". bazhen agents connect devbox connects it, and waits until it is",
        ),
        (Some(AGENT), ""),
    ] {
        let s = Scene::new()?;
        launchers(&s, &devbox("yes"))?;
        s.daemon.takes(agent)?;
        let shown = agent.map_or_else(|| format!("?digest={}", "a".repeat(64)), |_| String::new());
        s.daemon
            .fail(&format!("{sessions}{shown}"), 503, refusal())?;
        s.daemon.fail("POST /v1/agents", 503, refusal())?;
        for verb in ["sessions", "launch"] {
            let ran = s.bazhen(&["agents", verb, "devbox"])?;
            assert_eq!(ran, failed(format!("{said}{hint}\n")), "{verb}");
        }
    }
    Ok(())
}

/// Nothing of this computer says anything of a folder there, so only one that is named is sent.
#[test]
fn launches_on_a_launchers_own_computer_where_it_is_told_and_says_the_agent_is_in_no_project()
-> Res<()> {
    let sent = |args: &[&str]| -> Res<(String, Value)> {
        let s = Scene::new()?;
        launchers(&s, &devbox("yes"))?;
        s.daemon.takes(None)?;
        s.daemon.answer::<agents::LaunchAgentResponse>(
            "POST /v1/agents",
            json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [7, 8] }),
        )?;
        let args = [&["agents", "launch", "devbox"], args].concat();
        let ran = s.bazhen(&args)?;
        let (_, body) = posted(&s).pop().ok_or("nothing was sent")?;
        assert_eq!(
            body["cwd"],
            json!(s.dir),
            "its caller's folder, whatever --dir says"
        );
        Ok((ran.stdout, body["remote"].clone()))
    };
    let launched = format!("launched {AGENT}, in no project: --project puts one in a project\n");
    assert_eq!(sent(&[])?, (launched.clone(), Value::Null));
    assert_eq!(
        sent(&["--dir", "/work/app"])?,
        (launched, json!({ "folder": "/work/app" }))
    );
    assert_eq!(
        sent(&["--session", "ses_1", "--project", "bazhen"])?,
        (format!("launched {AGENT}\n"), json!({ "session": "ses_1" }))
    );
    Ok(())
}

/// Such a start is the person's word that agents may use the launcher as it is now; one that
/// changes nothing says nothing more.
#[test]
fn a_first_start_through_a_launcher_as_it_is_now_shows_what_runs_before_it_does() -> Res<()> {
    let s = Scene::new()?;
    let wrapped = json!({ "generation": 3, "terminalId": TERM, "launcher": "gateway" });
    holding(&s, &[agent(AGENT, "reviewer", wrapped)], &[7])?;
    s.daemon.takes(None)?;
    let launched = json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] });
    s.daemon
        .answer::<agents::LaunchAgentResponse>(LAUNCH, launched)?;
    let ran = |started: &str, problem: Option<&str>| -> Res<[(String, String); 5]> {
        launchers(
            &s,
            &json!([{ "name": "gateway", "harness": "claude-code", "command": ["wrapper", "exec claude"], "models": [], "started": started, "digest": "a".repeat(64), "problem": problem }]),
        )?;
        let said = |words: &[&str]| -> Res<(String, String)> {
            let ran = s.bazhen(words)?;
            Ok((ran.stderr, ran.stdout))
        };
        Ok([
            said(&["agents", "launch", "gateway"])?,
            said(&["agents", "respawn", AGENT])?,
            said(&["agents", "restart", AGENT])?,
            said(&["agents", "relaunch", AGENT])?,
            said(&["agents", "close", AGENT])?,
        ])
    };
    let says = |first: &str| {
        [
            (first.to_owned(), format!("launched {AGENT}\n")),
            (first.to_owned(), format!("respawned reviewer ({AGENT})\n")),
            (first.to_owned(), format!("restarted reviewer ({AGENT})\n")),
            (first.to_owned(), format!("relaunched reviewer ({AGENT})\n")),
            (String::new(), format!("closed reviewer ({AGENT})\n")),
        ]
    };
    assert_eq!(
        [
            ran("no", None)?,
            ran("changed", None)?,
            ran("yes", None)?,
            ran("no", Some("no program wrapper"))?,
        ],
        [
            says("This runs wrapper 'exec claude'.\n"),
            says(
                "The launcher gateway has changed since you last started it. It now runs wrapper \
                 'exec claude'.\n"
            ),
            says(""),
            says(""),
        ]
    );
    let digests: Vec<Value> = posted(&s)
        .into_iter()
        .take(5)
        .map(|(_, body)| body["launcherDigest"].clone())
        .collect();
    let shown = json!("a".repeat(64));
    assert_eq!(
        digests,
        [
            shown.clone(),
            shown.clone(),
            shown.clone(),
            shown,
            Value::Null
        ],
        "each start says what was shown"
    );
    Ok(())
}

/// What a launcher runs is shown for a person's word, which an agent's start isn't.
#[test]
fn shows_an_agent_that_starts_another_nothing_of_its_launcher_and_sends_no_digest() -> Res<()> {
    let s = Scene::new()?;
    let wrapped = json!({ "generation": 3, "terminalId": TERM, "launcher": "gateway" });
    holding(&s, &[agent(AGENT, "reviewer", wrapped)], &[7])?;
    launched(&s)?;
    s.daemon.takes(Some(AGENT))?;
    launchers(
        &s,
        &json!([{ "name": "gateway", "harness": "claude-code", "command": ["wrapper", "claude"], "models": [], "started": "no", "digest": "a".repeat(64), "problem": null }]),
    )?;
    let ran = [
        s.bazhen(&["agents", "launch", "gateway"])?,
        s.bazhen(&["agents", "respawn", AGENT])?,
        s.bazhen(&["agents", "relaunch", AGENT])?,
    ];
    assert_eq!(
        ran,
        [
            ok(format!("launched {AGENT}\n")),
            ok(format!("respawned reviewer ({AGENT})\n")),
            ok(format!("relaunched reviewer ({AGENT})\n")),
        ]
    );
    let digests: Vec<_> = posted(&s)
        .into_iter()
        .map(|(_, body)| body["launcherDigest"].clone())
        .collect();
    assert_eq!(digests, [Value::Null, Value::Null, Value::Null]);
    Ok(())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn ctrl_c_while_a_changed_launchers_command_is_shown_starts_nothing() {
    bazhen_test_signal::require_sandbox().unwrap();
    let s = Scene::new().unwrap();
    let wrapped = json!({ "generation": 3, "terminalId": TERM, "launcher": "gateway" });
    holding(&s, &[agent(AGENT, "reviewer", wrapped)], &[7]).unwrap();
    s.daemon.takes(None).unwrap();
    launchers(
        &s,
        &json!([{ "name": "gateway", "harness": "claude-code", "command": ["wrapper", "claude"], "models": [], "started": "changed", "digest": "a".repeat(64), "problem": null }]),
    )
    .unwrap();
    for words in [
        ["agents", "launch", "gateway"],
        ["agents", "respawn", AGENT],
        ["agents", "relaunch", AGENT],
    ] {
        let mut ran = s.start_at_terminal(Terminal::Stderr, &words).unwrap();
        ran.printed("Starting in 3 seconds: Ctrl-C stops it.")
            .unwrap();
        // As long as a person takes to read a line and press the keys.
        std::thread::sleep(Duration::from_millis(500));
        let status = ran.interrupted().unwrap();
        assert_eq!((status.code(), posted(&s)), (None, vec![]), "{words:?}");
    }
}

#[test]
fn launch_refuses_a_launcher_unnamed_or_unread_as_usage() -> Res<()> {
    let s = Scene::new()?;
    let refused = |name: &str| -> Res<String> {
        let ran = s.bazhen(&["agents", "launch", name])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""));
        Ok(ran.stderr.lines().next().unwrap_or_default().to_owned())
    };
    launchers(&s, &json!([]))?;
    assert_eq!(
        refused("vim")?,
        "the harness is claude-code or codex or opencode, not vim, and config.toml names no launcher"
    );
    launchers(
        &s,
        &json!([
            { "name": "bad", "harness": null, "command": [], "models": [], "started": "yes", "digest": null, "problem": "it is a table" },
            { "name": "gateway", "harness": "claude-code", "command": ["wrapper"], "models": [], "started": "yes", "digest": "a".repeat(64), "problem": null },
        ]),
    )?;
    assert_eq!(
        refused("vim")?,
        "the harness is claude-code or codex or opencode, not vim, and the launchers in config.toml are bad, gateway"
    );
    assert_eq!(
        refused("bad")?,
        "the launcher bad in config.toml can't be used: it is a table"
    );
    assert_eq!(posted(&s), []);
    Ok(())
}

#[test]
fn drops_one_at_sign_typed_before_the_name_an_agent_is_given() -> Res<()> {
    let s = Scene::new()?;
    launched(&s)?;
    s.daemon.answer::<agents::AgentCommandResponse>(
        "POST /v1/agents/dev-27/rename",
        json!({ "agentId": AGENT, "eventIds": [3] }),
    )?;
    let launch = |name| s.bazhen(&["agents", "launch", "codex", "--name", name]);
    let rename = |name| s.bazhen(&["agents", "rename", "dev-27", name]);
    assert_eq!(
        [launch("@reviewer")?, rename("@reviewer")?],
        [
            ok(format!("launched reviewer ({AGENT})\n")),
            ok("renamed dev-27 to reviewer\n".to_owned()),
        ]
    );
    let sent: Vec<Value> = posted(&s)
        .into_iter()
        .map(|(_, body)| body["name"].clone())
        .collect();
    assert_eq!(sent, ["reviewer", "reviewer"]);
    for refused in [launch("@@reviewer")?, launch("@")?, rename("@@reviewer")?] {
        assert_eq!(refused.code, 2);
        assert!(
            refused.stderr.starts_with("a name is 1 to 40"),
            "{}",
            refused.stderr
        );
    }
    Ok(())
}

/// Each is a usage error, exit 2, said before anything reaches the daemon.
#[test]
fn refuses_a_malformed_lifecycle_command_as_usage() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["agents", "launch"], "missing the harness"),
        (
            &["agents", "launch", "Vim"],
            "the harness is claude-code or codex or opencode, not Vim",
        ),
        (
            &["agents", "launch", "codex", "--name", "two words"],
            "a name is 1 to 40 letters",
        ),
        (
            &["agents", "launch", "codex", "--as", "Lead"],
            "--as is a preset bazhen presets lists, not Lead",
        ),
        (
            &["agents", "launch", "codex", "now"],
            "agents launch takes no now",
        ),
        (
            &["agents", "launch", "codex", "--compact-window", "99999"],
            "--compact-window is whole tokens, 100000 to 10000000, not 99999",
        ),
        (
            &["agents", "launch", "codex", "--compact-window", "300k"],
            "--compact-window is whole tokens, 100000 to 10000000, not 300k",
        ),
        (
            &["agents", "respawn", AGENT, "--fresh"],
            "agents respawn takes no --fresh",
        ),
        (
            &["agents", "restart", AGENT, "--force"],
            "agents restart takes no --force",
        ),
        (
            &["agents", "signal", AGENT, "INT", "--force"],
            "agents signal takes no --force",
        ),
        (
            &["agents", "close", AGENT, "--wait"],
            "agents close takes no --wait",
        ),
        (
            &["tasks", "list", "--confirm-busy"],
            "--confirm-busy is for agents close, agents restart and shells close",
        ),
        (
            &["agents", "close", AGENT, "now"],
            "agents close takes no now",
        ),
        (&["agents", "close"], "missing the agent"),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!((ran.code, ran.stdout.as_str()), (2, ""), "{argv:?}");
        assert!(
            ran.stderr
                .lines()
                .next()
                .is_some_and(|l| l.starts_with(says)),
            "{argv:?}: {}",
            ran.stderr
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}

/// Past the 5 s an ordinary call gets: a program that won't exit holds its close this long.
const SLOW_CLOSE: Duration = Duration::from_secs(6);

/// Exit 5, with `said` alone.
fn unfinished(said: String) -> Ran {
    Ran {
        code: 5,
        stdout: String::new(),
        stderr: said + "\n",
    }
}

#[test]
fn waits_for_a_close_as_long_as_its_terminal_may_take() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    s.daemon.answer_late::<agents::AgentCommandResponse>(
        &format!("POST /v1/agents/{AGENT}/close"),
        SLOW_CLOSE,
        json!({ "agentId": AGENT, "eventIds": [7] }),
    )?;
    assert_eq!(
        s.bazhen(&["agents", "close", "reviewer"])?,
        ok(format!("closed reviewer ({AGENT})\n"))
    );
    Ok(())
}

#[test]
fn says_a_close_that_stands_in_the_daemons_words_alone_and_exits_as_a_wait_that_ran_out() -> Res<()>
{
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let stays = "could not reach it. It stays closing.";
    s.daemon.fail(
        &format!("POST /v1/agents/{AGENT}/close"),
        503,
        json!({ "error": "unavailable", "message": stays, "closing": "It goes on." }),
    )?;
    assert_eq!(
        s.bazhen(&["agents", "close", "reviewer"])?,
        unfinished(stays.to_owned())
    );
    Ok(())
}

#[test]
fn says_where_a_close_the_daemon_never_answered_stands() -> Res<()> {
    let s = Scene::new()?;
    let close = format!("POST /v1/agents/{AGENT}/close");
    let label = format!("reviewer ({AGENT})");
    let mut ran = Vec::new();
    for state in ["closing", "running", "closed"] {
        s.daemon
            .answer_after_cutting::<agents::AgentCommandResponse>(
                &close,
                json!({ "agentId": AGENT, "eventIds": [7] }),
            )?;
        let now = json!({ "state": state, "generation": 3, "terminalId": TERM });
        then_reads(&s, &agent(AGENT, "reviewer", now))?;
        ran.push(s.bazhen(&["agents", "close", "reviewer"])?);
    }
    assert_eq!(
        ran,
        [
            unfinished(format!(
                "{label} is still closing. Bazhen finishes the close by itself once the terminal \
                 answers. To wait for it: bazhen agents wait {AGENT} ended"
            )),
            unfinished(format!(
                "Bazhen hasn't answered yet, and may still close {label}. bazhen agents shows \
                 where it stands."
            )),
            ok(format!("closed {label}\n")),
        ]
    );
    sent_again(&s, &close)
}

#[test]
fn says_an_agent_closed_whose_shells_are_not_when_the_daemon_never_answered() -> Res<()> {
    let s = Scene::new()?;
    s.daemon.cut(&format!("POST /v1/agents/{AGENT}/close"));
    let beside = shell(
        "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71",
        json!({ "linkedAgentId": AGENT, "state": "closing" }),
    );
    let closed = agent(
        AGENT,
        "reviewer",
        json!({ "state": "closed", "generation": 3, "terminalId": TERM }),
    );
    s.daemon.answer_each::<agents::StateSnapshot>(
        "GET /v1/state",
        vec![
            snapshot(json!({ "agents": [running()] })),
            snapshot(json!({ "agents": [closed], "shells": [beside] })),
        ],
    )?;
    assert_eq!(
        s.bazhen(&["agents", "close", "reviewer"])?,
        unfinished(format!(
            "reviewer ({AGENT}) is closed, but not all its shells yet. Bazhen finishes that by \
             itself once their terminals answer."
        ))
    );
    Ok(())
}
