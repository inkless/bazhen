//! A Codex agent's thread across a crash, a respawn, a `/new` or `/fork` in its TUI, and a respawn
//! Codex refuses.

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{ActivityValue, AgentState, ExternalRefKind, LaunchAgentResponse};
use bazhen_testkit::fake_responses::FakeResponses;
use serde_json::{Value, json};

use crate::support::{
    CODEX_BANNER, Cursor, Daemon, Res, UP, requests_on, requests_told, shell_prompt, shows_thread,
    terminal, wait_within,
};

/// The thread the daemon has the agent bound to.
fn thread_of(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<String> {
    Ok(daemon
        .shown_agent(launched.agent_id.as_str())?
        .external_ref
        .ok_or("no thread bound")?
        .id)
}

/// Respawns the exited agent from the generation it exited at: the answer's status and body, a
/// refusal's as much as a success's.
fn respawn(daemon: &Daemon, launched: &LaunchAgentResponse, key: &str) -> Res<(u16, Value)> {
    let agent = launched.agent_id.as_str();
    let generation = daemon.shown_agent(agent)?.generation.unwrap_or_default();
    let reply = daemon.call(
        "POST",
        &format!("/v1/agents/{agent}/respawn"),
        Some(&json!({ "idempotencyKey": key, "generation": generation })),
    )?;
    let body = serde_json::from_slice(&reply.body)
        .map_err(|e| format!("{e}, reading {}", reply.text()))?;
    Ok((reply.status, body))
}

/// Prompts `launched` with `text`, and waits for the turn's request: the effort it asks for.
fn effort_of_a_turn(
    daemon: &Daemon,
    model: &FakeResponses,
    launched: &LaunchAgentResponse,
    text: &str,
) -> Res<Option<String>> {
    daemon.prompt(launched, text)?;
    let thread = thread_of(daemon, launched)?;
    let mut asked = None;
    wait_within(
        &format!("the request sending {text:?} on {thread}"),
        UP,
        || {
            let turns = requests_on(model, &thread);
            asked = turns.into_iter().find(|r| r.contains(text));
            Ok(asked.is_some())
        },
    )
    .map_err(|e| format!("{e}; the model was asked:\n{}", requests_told(model)))?;
    let asked: Value = serde_json::from_str(&asked.unwrap_or_default())?;
    let effort = asked.pointer("/reasoning/effort").and_then(Value::as_str);
    Ok(effort.map(str::to_owned))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn thinks_as_hard_as_its_launch_named_on_a_home_with_no_server_yet_and_once_respawned() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on_new_home(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "high",
            "harness": "codex",
            "effort": "high",
        }))?;
        let agent = launched.agent_id.as_str();
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        let first = effort_of_a_turn(&daemon, &model, &launched, "Say one.")?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        daemon.signal_agent(agent, Signal::Sigkill)?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        let (respawned, _) = respawn(&daemon, &launched, "again")?;
        daemon.agent_running(agent)?;
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        let second = effort_of_a_turn(&daemon, &model, &launched, "Say two.")?;
        Ok((respawned, [first, second], thread_of(&daemon, &launched)?))
    };
    let (respawned, efforts, thread) = daemon.explained(run()).unwrap();
    let high = || Some("high".to_owned());
    assert_eq!(
        (respawned, efforts),
        (200, [high(), high()]),
        "the agent is on {thread}; the model was asked:\n{}",
        requests_told(&model)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn shows_the_effort_codex_says_its_thread_started_at() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "high",
            "harness": "codex",
            "effort": "high",
        }))?;
        let agent = launched.agent_id.as_str();
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        let usage = daemon.shown_agent(agent)?.usage;
        let effort = usage.and_then(|usage| usage.effort);
        Ok(effort.map(|effort| effort.as_str().to_owned()))
    };
    let effort = daemon.explained(run()).unwrap();
    assert_eq!(effort.as_deref(), Some("high"));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn resumes_its_thread_itself_after_a_kill_with_no_tui_and_respawns_on_it_with_the_tui_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let agent = launched.agent_id.to_string();
        let terminal = terminal(&launched)?;
        let thread = thread_of(daemon, &launched)?;
        // With nothing but Bazhen to subscribe, a restarted Codex has the thread loaded only if
        // Bazhen resumed it: while the daemon is down, its TUI is killed and something else takes
        // its terminal.
        daemon.crash()?;
        daemon.replace_process(&terminal, &["sleep", "600"])?;
        // A stop and a start, not a restart: a restarted server reloads its threads by itself.
        daemon.codex(&[], &["app-server", "daemon", "stop"])?;
        daemon.start_codex_server(&[])?;
        daemon.restart()?;
        // Until the new server is up, asking it fails.
        let mut unanswered = String::new();
        wait_within(
            "the thread loaded on the new app-server",
            UP,
            || match daemon.codex_request("thread/loaded/list", &json!({})) {
                Ok(loaded) => Ok(loaded.to_string().contains(&thread)),
                Err(e) => {
                    unanswered = e.to_string();
                    Ok(false)
                }
            },
        )
        .map_err(|e| format!("{e}, last asked: {unanswered}"))?;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let exited_at = daemon.shown_agent(&agent)?.generation;
        let (status, _) = respawn(daemon, &launched, "respawn")?;
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        daemon.agent_running(&agent)?;
        // The TUI titles its terminal with the thread it shows: the same thread, not a new one.
        wait_within("the TUI titled with its thread", UP, || {
            Ok(shows_thread(&daemon.title(&terminal)?, &thread))
        })?;
        let after = daemon.shown_agent(&agent)?;
        Ok((
            status,
            after.state,
            after.generation.zip(exited_at).map(|(a, e)| a - e),
            after.external_ref.map(|r| (r.kind, r.id))
                == Some((ExternalRefKind::CodexThread, thread)),
        ))
    };
    let result = run(&mut daemon);
    assert_eq!(
        daemon.explained(result).unwrap(),
        (200, AgentState::Running, Some(1), true),
        "the thread loaded again by Bazhen alone, then respawned on it in the next generation"
    );
}

/// Has the TUI run `command`, a `/new` or `/fork`, once it has ended the turn `ran_allowed` ran
/// `last` in, and a first prompt, which saves the thread it starts; returns once the agent is bound
/// to that thread and the TUI shows it.
pub(super) fn switched(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
    (last, tag): (&str, &str),
    command: &str,
) -> Res<()> {
    let terminal = terminal(launched)?;
    let before = thread_of(daemon, launched)?;
    // The TUI refuses a `/fork` typed while a turn runs, and drops it. A `/new` it takes, and then
    // keeps the thread it left.
    daemon.doing_becomes(launched.agent_id.as_str(), ActivityValue::Idle, UP)?;
    daemon.tui_ends_turn(launched, &shell_prompt(last, tag))?;
    daemon.prompt(launched, command)?;
    daemon
        .on_another_thread(&terminal, &before)
        .map_err(|e| format!("after {command}: {e}"))?;
    daemon.prompt(launched, &format!("hello after {command}"))?;
    let (mut now, mut title) = (String::new(), String::new());
    wait_within(
        &format!("the agent bound to the thread {command} started"),
        UP,
        || {
            now = thread_of(daemon, launched)?;
            title = daemon.title(&terminal)?;
            Ok(now != before && shows_thread(&title, &now))
        },
    )
    .map_err(|e| {
        let screen = daemon
            .screen(&terminal)
            .unwrap_or_else(|read| format!("unread: {read}"));
        format!("{e}: bound to {now}, titled {title:?} and showing:\n{screen}")
    })?;
    Ok(())
}

/// What a command sees of two variables: `BZ_HIDE`, in the app-server's environment, and `BZ_SET`,
/// which only a policy sets; `u` for one it lacks.
const PROBE: &str = r#"echo "p=${BZ_HIDE-u}/${BZ_SET-u}""#;

// The TUI loads the threads it starts itself, so only its own flags can give them the socket: the
// daemon's resume of a loaded thread changes nothing. These pin a Codex whose `--remote` TUI sends
// its `-c` flags with each thread it starts. No BAZHEN_HOME: the socket must come from the thread.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_a_thread_a_new_or_fork_starts_the_daemons_socket_keeping_the_users_shell_policy() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    // BZ_HIDE reaches the app-server as the user's own variable, for a policy to exclude.
    let daemon = Daemon::codex_on_with(&model, &[("BZ_HIDE", "leaked")], "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex", None)?;
        let id = launched.agent_id.as_str();
        // Before the policy names it, the variable reaches the agent's commands.
        let before = daemon.ran_allowed(&model, &launched, (PROBE, "pold"))?;
        daemon.edit_codex_config(|config| {
            format!(
                "{config}\n[shell_environment_policy]\nexclude = [\"BZ_HIDE\"]\n\
                 \n[shell_environment_policy.set]\nBZ_SET = \"kept\"\n"
            )
        })?;
        switched(&daemon, &launched, (PROBE, "pold"), "/new")?;
        let whoami = format!("{PROBE}; ../cli/bazhen agents whoami");
        let new = daemon.ran_allowed(&model, &launched, (&whoami, "pnew"))?;
        switched(&daemon, &launched, (&whoami, "pnew"), "/fork")?;
        let fork =
            daemon.ran_allowed(&model, &launched, ("../cli/bazhen agents whoami", "pfork"))?;
        Ok((
            before.contains("p=leaked/u"),
            (
                new.contains("p=u/kept"),
                new.contains(id),
                new.contains("pnew=0"),
            ),
            (fork.contains(id), fork.contains("pfork=0")),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (true, (true, true, true), (true, true)),
        "the user's variable reaching a command until the policy excludes it; then the policy kept \
         on the thread /new started, with the agent known there, and on the one /fork started"
    );
}

/// Whether `text` names the model provider `fake`, quoted any way.
fn names_fake_provider(text: &str) -> bool {
    text.match_indices("provider ").any(|(at, word)| {
        let mut rest = text.get(at + word.len()..).unwrap_or_default().chars();
        rest.next().is_some()
            && rest.as_str().starts_with("fake")
            && rest.as_str().chars().nth(4).is_some()
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_a_respawn_codex_refuses_with_codexs_own_reason_and_records_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let quitter = daemon.launch_codex("codex-refused", None)?;
        let agent = quitter.agent_id.as_str();
        daemon.prompt_in(&terminal(&quitter)?, "/quit")?;
        daemon.agent_becomes(agent, AgentState::Exited)?;
        // The provider the thread started on is taken out of the user's config, and a server
        // started after that must load the thread from disk to resume it.
        daemon.edit_codex_config(|config| {
            config
                .replace(r#"model_provider = "fake""#, r#"model_provider = "other""#)
                .replace("[model_providers.fake]", "[model_providers.other]")
        })?;
        daemon.codex(&[], &["app-server", "daemon", "stop"])?;
        daemon.start_codex_server(&[])?;
        let events = daemon.socket_events(&Cursor::of(&daemon.state()?))?;
        let (status, body) = respawn(&daemon, &quitter, "respawn-refused")?;
        let seen = events.wait_for("the respawn rejected", |seen| {
            !seen.payloads("agent.respawn_rejected").is_empty()
        })?;
        let rejected = seen.payloads("agent.respawn_rejected");
        let said = |v: &Value, field: &str| {
            v.get(field)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Ok((
            (
                status,
                said(&body, "error"),
                names_fake_provider(&said(&body, "message")),
                body.as_object().map(serde_json::Map::len),
            ),
            rejected
                .iter()
                .map(|r| (said(r, "reason"), names_fake_provider(&said(r, "detail"))))
                .collect::<Vec<_>>(),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (
            (502, "launch_failed".to_owned(), true, Some(2)),
            vec![("harness_refused".to_owned(), true)]
        ),
        "refused with Codex's reason, naming the provider it lost, and recorded once as the \
         harness's refusal"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn thinks_as_hard_as_config_names_for_codex_where_its_launch_names_no_effort() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "[harnesses.codex]\neffort = \"high\"\n").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "default",
            "harness": "codex",
        }))?;
        daemon.agent_shows(&launched, CODEX_BANNER)?;
        effort_of_a_turn(&daemon, &model, &launched, "Say one.")
    };
    let effort = daemon.explained(run()).unwrap();
    assert_eq!(effort.as_deref(), Some("high"), "{}", requests_told(&model));
}
