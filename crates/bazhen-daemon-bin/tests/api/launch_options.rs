//! What a launch names, on a real Claude Code: the model, its effort, the permission mode and whether it is told
//! Bazhen's instructions reach the model's requests, and an agent started on a past session carries
//! on its conversation from a copy, leaving the original as it was.

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    ActivityValue, AgentState, LaunchAgentResponse, PastSessionsResponse,
};
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::{Value, json};

use crate::support::{Daemon, Res, UP, wait_within};

/// A daemon whose Claude Code agents take turns from `model`.
fn daemon(model: &FakeAnthropic) -> Res<Daemon> {
    Daemon::start_with(&[("ANTHROPIC_BASE_URL", model.url())])
}

/// The Messages requests `model` was sent after its first `skip` that hold `text`.
fn asked(model: &FakeAnthropic, skip: usize, text: &str) -> Vec<String> {
    model
        .requests()
        .into_iter()
        .skip(skip)
        .filter(|r| r.contains(text))
        .collect()
}

/// Prompts `launched` with `text` and waits for the request that sends it: every such request.
fn turn(
    daemon: &Daemon,
    model: &FakeAnthropic,
    launched: &LaunchAgentResponse,
    text: &str,
) -> Res<Vec<String>> {
    let sent = model.requests().len();
    daemon.prompt(launched, text)?;
    wait_within(&format!("the request sending {text:?}"), UP, || {
        Ok(!asked(model, sent, text).is_empty())
    })?;
    Ok(asked(model, sent, text))
}

/// Waits until the agent's first turn is over and in its transcript, which a respawn resumes it
/// from. Idle alone doesn't say so: Claude Code can end a turn before it has written it all.
fn first_turn_kept(daemon: &Daemon, agent: &str) -> Res<()> {
    wait_within("the turn in its transcript", UP, || {
        Ok(daemon.transcript(agent)?.contains(r#""type":"assistant""#))
    })?;
    daemon.doing_becomes(agent, ActivityValue::Idle, UP)
}

/// The model a Messages request names.
fn model_of(request: &str) -> Option<String> {
    serde_json::from_str::<Value>(request)
        .ok()?
        .get("model")?
        .as_str()
        .map(str::to_owned)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_asks_for_the_model_its_launch_named_in_each_mode_it_takes() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let mut seen = Vec::new();
        for mode in ["ask", "acceptEdits", "plan", "auto"] {
            let launched = daemon.launch_agent_with(json!({
                "idempotencyKey": mode,
                "model": "claude-sonnet-5-5",
                "permissionMode": mode,
            }))?;
            let agent = launched.agent_id.to_string();
            daemon.agent_running(&agent)?;
            let requests = turn(&daemon, &model, &launched, &format!("Say {mode}."))?;
            let shown = daemon.shown_agent(&agent)?;
            seen.push((
                mode,
                shown.model.map(|m| m.as_str().to_owned()),
                shown.permission_mode.map(|m| m.as_str().to_owned()),
                requests.iter().map(|r| model_of(r)).collect::<Vec<_>>(),
            ));
        }
        Ok(seen)
    };
    let sonnet = || Some("claude-sonnet-5-5".to_owned());
    let seen = daemon.explained(run()).unwrap();
    assert_eq!(
        seen.iter()
            .map(|(mode, model, shown_mode, asked)| (
                *mode,
                model.clone(),
                shown_mode.clone(),
                !asked.is_empty() && asked.iter().all(|m| *m == sonnet())
            ))
            .collect::<Vec<_>>(),
        ["ask", "acceptEdits", "plan", "auto"].map(|mode| (
            mode,
            sonnet(),
            Some(mode.to_owned()),
            true
        )),
        "each agent started in its mode, `ask` as Claude Code's `default`, shows its model and \
         mode, and sends its turn on that model: {seen:?}"
    );
}

/// The effort a Messages request asks the model for.
fn effort_of(request: &str) -> Option<String> {
    let request: Value = serde_json::from_str(request).ok()?;
    let effort = request.pointer("/output_config/effort")?.as_str()?;
    Some(effort.to_owned())
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_thinks_as_hard_as_its_launch_named_also_once_respawned_and_takes_no_other_word() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let refused = daemon.call(
            "POST",
            "/v1/agents",
            Some(&json!({
                "idempotencyKey": "wrong",
                "harness": "claude-code",
                "cwd": daemon.work(),
                "effort": "bogus",
            })),
        )?;
        let refused = (refused.status, refused.text());
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "low",
            "model": "opus",
            "effort": "low",
        }))?;
        let agent = launched.agent_id.to_string();
        daemon.agent_running(&agent)?;
        let first = turn(&daemon, &model, &launched, "Say one.")?;
        first_turn_kept(&daemon, &agent)?;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let again = json!({ "idempotencyKey": "again", "generation": 0 });
        // Read, so that a refusal fails here with what it says.
        daemon
            .call("POST", &format!("/v1/agents/{agent}/respawn"), Some(&again))?
            .json::<Value>()?;
        daemon.agent_running(&agent)?;
        let second = turn(&daemon, &model, &launched, "Say two.")?;
        let shown = daemon.shown_agent(&agent)?.effort;
        let efforts =
            [first, second].map(|asked| asked.last().and_then(|request| effort_of(request)));
        Ok((refused, shown.map(|e| e.as_str().to_owned()), efforts))
    };
    let (refused, shown, efforts) = daemon.explained(run()).unwrap();
    assert_eq!(refused.0, 400, "{}", refused.1);
    assert!(
        refused
            .1
            .contains("claude-code has no effort bogus: it takes low, "),
        "{}",
        refused.1
    );
    let low = || Some("low".to_owned());
    assert_eq!((shown, efforts), (low(), [low(), low()]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_effort_claude_code_runs_at_as_launched_and_once_changed_in_its_tui() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "low",
            "model": "opus",
            "effort": "low",
        }))?;
        let agent = launched.agent_id.to_string();
        daemon.agent_running(&agent)?;
        turn(&daemon, &model, &launched, "Say one.")?;
        let first = daemon.runs_at_after(&agent, None)?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        daemon.prompt(&launched, "/effort high")?;
        let then = daemon.runs_at_after(&agent, first.as_deref())?;
        let launched_at = daemon.shown_agent(&agent)?.effort;
        let launched_at = launched_at.map(|effort| effort.as_str().to_owned());
        Ok([launched_at, first, then])
    };
    let efforts = daemon.explained(run()).unwrap();
    assert_eq!(efforts, ["low", "low", "high"].map(|e| Some(e.to_owned())));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_saves_in_the_notebook_s_folder_it_is_given_unasked_and_asks_beside_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "saves",
            "permissionMode": "acceptEdits",
            "project": { "none": true },
        }))?;
        daemon.agent_running(launched.agent_id.as_str())?;
        let mut seen = Vec::new();
        for file in [
            "../data/notebook/tasks/kept.md",
            "../data/notebook/beside.md",
        ] {
            let saved = || daemon.in_work(file).exists();
            daemon.prompt(&launched, &format!("[[fake:bash:echo x > {file}]]"))?;
            let mut asked = false;
            wait_within(&format!("{file} saved or asked about"), UP, || {
                asked = !daemon.open_naming(file)?.is_empty();
                Ok(asked || saved())
            })?;
            seen.push((file, asked, saved()));
            // The next prompt would go to the open question.
            if asked {
                break;
            }
        }
        Ok(seen)
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        [
            ("../data/notebook/tasks/kept.md", false, true),
            ("../data/notebook/beside.md", true, false),
        ],
        "(file, asked first, saved)"
    );
}

/// The line every agent launched from no preset is told, unless its launch asks for no instructions.
const FLEET_LINE: &str = "You are an agent in a Bazhen fleet";

/// How the line that names its project's folder starts, up to the folder's path.
const FOLDER_LINE: &str = "Your project's folder: /";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn claude_code_is_sent_bazhens_instructions_unless_its_launch_asks_for_none() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let mut told = Vec::new();
        for fields in [
            json!({ "idempotencyKey": "plain", "instructions": "none" }),
            json!({ "idempotencyKey": "told" }),
        ] {
            let launched = daemon.launch_agent_with(fields)?;
            daemon.agent_running(launched.agent_id.as_str())?;
            let requests = turn(&daemon, &model, &launched, "Say hello.")?;
            told.push(
                [FLEET_LINE, FOLDER_LINE].map(|line| requests.iter().any(|r| r.contains(line))),
            );
        }
        Ok(told)
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        [[false, false], [true, true]]
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn carries_on_a_past_conversation_from_a_copy_leaving_the_original_and_a_new_launch_starts_afresh()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let first = daemon.launch_agent("first")?;
        let agent = first.agent_id.to_string();
        daemon.agent_running(&agent)?;
        turn(&daemon, &model, &first, "Remember the word kestrel.")?;
        first_turn_kept(&daemon, &agent)?;
        let original = daemon
            .shown_agent(&agent)?
            .external_ref
            .ok_or("no session")?
            .id;
        let listed = daemon
            .call(
                "GET",
                &format!("/v1/harnesses/claude-code/sessions?cwd={}", daemon.work()),
                None::<&()>,
            )?
            .json::<PastSessionsResponse>()?;
        let held = listed
            .sessions
            .iter()
            .find(|s| s.id.as_str() == original)
            .map(|s| s.held_by.as_ref().map(ToString::to_string));
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let before = daemon.transcript(&agent)?;

        let forked = daemon.launch_agent_with(json!({
            "idempotencyKey": "forked",
            "session": original,
        }))?;
        let copy = forked.agent_id.to_string();
        wait_within("the copy to start or end", UP, || {
            Ok(daemon.shown_agent(&copy)?.state != AgentState::Starting)
        })?;
        let held = held == Some(Some(agent.clone()));
        if daemon.shown_agent(&copy)?.state != AgentState::Running {
            let left = daemon.transcript(&agent)? == before;
            return Ok((held, false, false, false, left, false));
        }
        let carried = turn(&daemon, &model, &forked, "Which bird did I name?")?;
        let bound = daemon
            .shown_agent(&copy)?
            .external_ref
            .ok_or("no session")?
            .id;

        let fresh = daemon.launch_agent("fresh")?;
        daemon.agent_running(fresh.agent_id.as_str())?;
        let anew = turn(&daemon, &model, &fresh, "Which bird, if any?")?;
        Ok((
            held,
            true,
            carried.iter().any(|r| r.contains("kestrel")),
            bound != original,
            daemon.transcript(&agent)? == before,
            anew.iter().any(|r| r.contains("kestrel")),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (true, true, true, true, true, false),
        "the folder lists the session, held by its agent; the copy runs, and sends the earlier \
         turn, bound to a session of its own; the original transcript is left as it was; and a \
         launch naming no session sends none of it"
    );
}

// TEMPORARY PROBE, never committed.
fn probe_kill(name: &str, mended: bool) {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let mut said = std::collections::BTreeMap::<String, u32>::new();
    for n in 0..40 {
        let one = || -> Res<String> {
            let launched = daemon.launch_agent_with(
                json!({ "idempotencyKey": format!("k{n}"), "model": "opus", "effort": "low" }),
            )?;
            let agent = launched.agent_id.to_string();
            daemon.agent_running(&agent)?;
            let sent = model.requests().len();
            let text = format!("Say {n}.");
            daemon.prompt(&launched, &text)?;
            let at = std::time::Instant::now();
            while asked(&model, sent, &text).is_empty() && at.elapsed() < UP {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if mended {
                first_turn_kept(&daemon, &agent)?;
            } else {
                while daemon.doing(&agent)? != Some(ActivityValue::Idle) && at.elapsed() < UP {}
            }
            daemon.signal_agent(&agent, Signal::Sigkill)?;
            daemon.agent_becomes(&agent, AgentState::Exited)?;
            let kept = daemon.transcript(&agent)?;
            let kinds: Vec<String> = kept
                .lines()
                .filter_map(|l| {
                    Some(
                        serde_json::from_str::<Value>(l).ok()?["type"]
                            .as_str()?
                            .to_owned(),
                    )
                })
                .collect();
            let screen = daemon.screen(&crate::support::terminal(&launched)?)?;
            let drawn = if screen.contains("UserPromptSubmit") {
                "hook on screen"
            } else if screen.contains("done") {
                "done on screen"
            } else {
                "other screen"
            };
            let again = json!({ "idempotencyKey": format!("again{n}"), "generation": 0 });
            let answer =
                daemon.call("POST", &format!("/v1/agents/{agent}/respawn"), Some(&again))?;
            let text = answer.text().replace(&agent, "AGENT");
            let text = if answer.status == 200 {
                daemon.agent_running(&agent).map_or_else(
                    |e| format!("BUT {}", e.to_string().replace(&agent, "AGENT")),
                    |()| "and running".to_owned(),
                )
            } else {
                format!("{text} transcript={kinds:?}")
            };
            daemon.agent_verb(
                &agent,
                "close",
                &format!("close{n}"),
                json!({ "generation": u64::from(answer.status == 200) }),
            )?;
            Ok(format!("{} {drawn} {text}", answer.status))
        };
        *said
            .entry(one().unwrap_or_else(|e| format!("ERR {e}")))
            .or_default() += 1;
    }
    for (what, times) in &said {
        eprintln!("PROBE {name} x{times} {what}");
    }
    panic!("PROBE {name} done");
}
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn probe_kill_at_idle_old() {
    probe_kill("old", false);
}
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn probe_kill_at_idle_new() {
    probe_kill("new", true);
}
