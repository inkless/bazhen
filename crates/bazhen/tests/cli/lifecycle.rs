//! `bazhen agents launch`, `close`, `respawn`, `relaunch` and `signal`: what each asks of the
//! daemon, for which agent at which generation, and how a refusal reaches the user. A command is
//! sent once: a refusal is printed, never retried. Only a start cut short is asked after again,
//! by its key or by the agent's state.

use std::time::Duration;

use bazhen::bazhen_protocol::agents;
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, OTHER, agent, snapshot};
use crate::support::{KEY, Ran, Res, Scene, masked};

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
        for action in ["close", "respawn", "relaunch", "signal"] {
            s.daemon.answer::<agents::AgentCommandResponse>(
                &format!("POST /v1/agents/{id}/{action}"),
                json!({ "agentId": id, "eventIds": event_ids }),
            )?;
        }
    }
    Ok(())
}

fn launched(s: &Scene) -> Res<()> {
    s.daemon.answer::<agents::LaunchAgentResponse>(
        LAUNCH,
        json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
    )?;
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
        "--role",
        "worker",
    ])?;
    s.bazhen(&["agents", "launch", "codex", "--compact-window", "300000"])?;
    s.bazhen(&["agents", "launch", "codex", "--dir", "sub/../app"])?;
    s.bazhen(&["agents", "launch", "codex", "--dir", "~/app"])?;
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
    let bodies: Vec<Value> = posted(&s).into_iter().map(|(_, body)| body).collect();
    assert_eq!(
        bodies[..4],
        [
            json!({ "idempotencyKey": KEY, "harness": "claude-code", "cwd": dir, "name": "reviewer", "role": "worker" }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": dir, "compactWindowTokens": 300_000 }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": format!("{dir}/app") }),
            json!({ "idempotencyKey": KEY, "harness": "codex", "cwd": "~/app" }),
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
        s.bazhen(&["agents", "relaunch", "reviewer"])?,
        s.bazhen(&["agents", "signal", "reviewer", "TERM"])?,
    ];
    s.bazhen(&["agents", "close", AGENT, "--confirm-busy"])?;
    s.bazhen(&["agents", "close", AGENT, "--force"])?;
    s.bazhen(&["agents", "relaunch", AGENT, "--fresh"])?;
    assert_eq!(
        runs,
        [
            ok(format!("closed reviewer ({AGENT})\n")),
            ok(format!("respawned reviewer ({AGENT})\n")),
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
            to("relaunch", json!({})),
            to("signal", json!({ "signal": "SIGTERM" })),
            to("close", json!({ "confirmBusy": true })),
            to("close", json!({ "force": true })),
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
/// again; only a close refused as busy, and not confirmed, adds how to close anyway.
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
fn asks_as_the_agent_it_runs_in() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    let signal = format!("/v1/agents/{AGENT}/signal");
    let forbidden = r#"{"error":"forbidden","message":"an agent can't signal an agent"}"#;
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
    format!(
        "{label} is starting still, after 60 s: bazhen agents wait {AGENT} running waits for it\n"
    )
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
fn waits_for_the_daemon_to_set_up_the_harness_of_a_launch_respawn_or_relaunch() -> Res<()> {
    let s = Scene::new()?;
    holding(&s, &[running()], &[7])?;
    s.daemon.answer_late::<agents::LaunchAgentResponse>(
        LAUNCH,
        SLOW_START,
        json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
    )?;
    for action in ["respawn", "relaunch"] {
        s.daemon.answer_late::<agents::AgentCommandResponse>(
            &format!("POST /v1/agents/{AGENT}/{action}"),
            SLOW_START,
            json!({ "agentId": AGENT, "eventIds": [7] }),
        )?;
    }
    let mut runs = [
        s.start(&["agents", "launch", "codex"])?,
        s.start(&["agents", "respawn", "reviewer"])?,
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
    let sent = keys(&s, LAUNCH);
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(LAUNCH, so_far.clone())?;
    let json = s.bazhen(&["agents", "launch", "codex", "--json"])?;
    s.daemon
        .answer_after_cutting::<agents::LaunchAgentResponse>(
            LAUNCH,
            json!({ "agentId": AGENT, "terminalId": TERM, "eventIds": [1, 2] }),
        )?;
    let settled = s.bazhen(&["agents", "launch", "codex"])?;
    let failure =
        r#"{"error":"launch_failed","message":"an earlier attempt failed: codex exited"}"#;
    s.daemon
        .fail_after_cutting(LAUNCH, 502, serde_json::from_str(failure)?)?;
    let refused = s.bazhen(&["agents", "launch", "codex"])?;
    s.daemon.cut(LAUNCH);
    let gone = s.bazhen(&["agents", "launch", "codex"])?;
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
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
    assert_eq!(s.daemon.calls(LAUNCH).len(), 10);
    Ok(())
}

/// A respawn or relaunch asked again would wait on the first, or run a start that failed again,
/// so the CLI reads where the agent stands instead.
#[test]
fn reads_where_a_respawn_or_relaunch_cut_short_left_the_agent() -> Res<()> {
    let s = Scene::new()?;
    let respawn = format!("POST /v1/agents/{AGENT}/respawn");
    let relaunch = format!("POST /v1/agents/{AGENT}/relaunch");
    let answered = json!({ "agentId": AGENT, "eventIds": [7] });
    let starting = agent(
        AGENT,
        "reviewer",
        json!({ "state": "starting", "generation": 4, "terminalId": TERM, "startRequestedAt": "2026-12-06T11:00:00Z" }),
    );
    let mut runs = Vec::new();
    for json in [false, true] {
        holding(&s, &[running()], &[7])?;
        then_reads(&s, &starting)?;
        s.daemon
            .answer_after_cutting::<agents::AgentCommandResponse>(&respawn, answered.clone())?;
        let argv = [
            &["agents", "respawn", "reviewer"][..],
            if json { &["--json"] } else { &[] },
        ]
        .concat();
        runs.push(s.bazhen(&argv)?);
    }
    let first_respawns = s.daemon.calls(&respawn).len();
    let mut took = Vec::new();
    for (route, verb) in [(&respawn, "respawn"), (&relaunch, "relaunch")] {
        holding(&s, &[running()], &[7])?;
        then_reads(
            &s,
            &agent(
                AGENT,
                "reviewer",
                json!({ "generation": 4, "terminalId": TERM }),
            ),
        )?;
        s.daemon
            .answer_after_cutting::<agents::AgentCommandResponse>(route, answered.clone())?;
        took.push(s.bazhen(&["agents", verb, "reviewer"])?);
        let sent = keys(&s, route);
        let [.., cut, again] = sent.as_slice() else {
            return Err(format!("{route} wasn't sent again").into());
        };
        assert_eq!(cut, again, "{route}");
    }
    holding(&s, &[running()], &[7])?;
    then_reads(
        &s,
        &agent(
            AGENT,
            "reviewer",
            json!({ "state": "exited", "generation": 3, "terminalId": TERM }),
        ),
    )?;
    s.daemon
        .answer_after_cutting::<agents::AgentCommandResponse>(&respawn, answered.clone())?;
    let unknown = s.bazhen(&["agents", "respawn", "reviewer"])?;
    assert_eq!(
        runs[0],
        Ran {
            code: 5,
            stdout: String::new(),
            stderr: starting_still(&format!("reviewer ({AGENT})")),
        }
    );
    assert_eq!(
        (
            runs[1].code,
            serde_json::from_str::<Value>(&runs[1].stdout)?
        ),
        (5, starting)
    );
    assert_eq!(first_respawns, 2);
    assert_eq!(
        took,
        [
            ok(format!("respawned reviewer ({AGENT})\n")),
            ok(format!("relaunched reviewer ({AGENT})\n")),
        ]
    );
    assert_eq!(
        unknown,
        failed(format!(
            "reviewer ({AGENT}): the daemon didn't answer within 60 s, and nothing shows the \
             agent started again: bazhen agents shows where it stands\n"
        ))
    );
    assert_eq!(s.daemon.calls(&respawn).len(), first_respawns + 2 + 1);
    Ok(())
}

/// Each is a usage error, exit 2, said before anything reaches the daemon.
#[test]
fn refuses_a_malformed_lifecycle_command_as_usage() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["agents", "launch"], "missing the harness"),
        (
            &["agents", "launch", "vim"],
            "the harness is claude-code or codex, not vim",
        ),
        (
            &["agents", "launch", "codex", "--name", "two words"],
            "a name is 1 to 40 letters",
        ),
        (
            &["agents", "launch", "codex", "--role", "Lead"],
            "--role is a role bazhen roles lists, not Lead",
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
            &["agents", "signal", AGENT, "INT", "--force"],
            "agents signal takes no --force",
        ),
        (
            &["agents", "close", AGENT, "--wait"],
            "agents close takes no --wait",
        ),
        (
            &["tasks", "list", "--confirm-busy"],
            "--confirm-busy is for agents close and shells close",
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
