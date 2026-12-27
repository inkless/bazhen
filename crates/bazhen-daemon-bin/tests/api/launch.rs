//! Launching Claude Code: the directory it runs in, what it is started with, and the launches
//! refused.

use bazhen_protocol::agents::DefaultAgentNameResponse;
#[cfg(target_os = "linux")]
use bazhen_protocol::agents::{AgentCommand, AgentState, ExternalRefKind, HarnessId};
#[cfg(target_os = "linux")]
use bazhen_protocol::daemon::DoctorResponse;
use bazhen_protocol::daemon::ErrorCode;
use serde_json::json;

#[cfg(target_os = "linux")]
use crate::support::{BANNER, terminal};
use crate::support::{Cursor, Daemon, Reply, Res, Upgrade};

fn launch_in(daemon: &Daemon, key: &str, cwd: &str) -> Res<Reply> {
    daemon.call(
        "POST",
        "/v1/agents",
        Some(&json!({ "idempotencyKey": key, "harness": "claude-code", "cwd": cwd })),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn refuses_a_directory_that_isnt_one_in_words_reading_a_leading_tilde_as_the_users_home() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let refused = |key: &str, cwd: &str| -> Res<(u16, ErrorCode, String)> {
        let reply = launch_in(&daemon, key, cwd)?;
        let error = reply.error()?;
        Ok((reply.status, error.error, error.message))
    };
    let missing = "bazhen-api-no-such-dir";
    let home = refused("home", &format!("~/{missing}")).unwrap();
    // A file the daemon is sure to have made.
    let file = daemon.home.join("data/bazhen.db").display().to_string();
    let words = [("relative", "work"), ("file", file.as_str())]
        .map(|(key, cwd)| refused(key, cwd).unwrap());
    assert_eq!(
        (home.0, home.2),
        (400, format!("~/{missing} does not exist"))
    );
    assert!(
        matches!(
            &words,
            [(400, ErrorCode::InvalidRequest, m1), (400, ErrorCode::InvalidRequest, m2)] if m1.contains("is not a full path")
                && m2.contains("is not a directory")
        ),
        "a relative path and a file refused in words: {words:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn names_the_program_a_launch_failed_for_want_of_for_each_harness() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start_with(&[("PATH", "/usr/bin:/bin")]).unwrap();
    let said = ["claude-code", "codex", "opencode"].map(|harness| {
        let asked = json!({ "idempotencyKey": harness, "harness": harness, "cwd": daemon.work() });
        let reply = daemon.call("POST", "/v1/agents", Some(&asked)).unwrap();
        let error = reply.error().unwrap();
        (reply.status, error.error, error.message)
    });
    let unfound = |name: &str, program: &str| {
        let why = format!(
            "Bazhen can't find {name}: it isn't installed, or isn't on the PATH Bazhen was started \
             with. Once `{program}` runs in a terminal, run `bazhen env refresh` there"
        );
        (502, ErrorCode::LaunchFailed, why)
    };
    assert_eq!(
        said,
        [
            unfound("Claude Code", "claude"),
            unfound("Codex", "codex"),
            unfound("opencode", "opencode")
        ]
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_claude_code_on_its_own_holder_through_the_hook_link_and_shows_how_to_attach() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let launched = daemon.launch_agent("first").unwrap();
    let agent = launched.agent_id.to_string();
    let terminal = terminal(&launched).unwrap();
    daemon.agent_shows(&launched, BANNER).unwrap();
    daemon.agent_running(&agent).unwrap();
    let shown = daemon.shown_agent(&agent).unwrap();
    let state = daemon.state().unwrap();
    let link = daemon.home.join("state/hook/bazhen-hook");
    let client = daemon.hook_client().unwrap();
    let doctor: DoctorResponse = daemon
        .call("GET", "/v1/daemon/doctor", None::<&()>)
        .unwrap()
        .json()
        .unwrap();
    let copied_as = client
        .strip_prefix(daemon.home.join("state/hook"))
        .unwrap()
        .display()
        .to_string();
    assert_eq!(
        (
            daemon.holder_at(&terminal).exists(),
            daemon.holder_tags(&terminal).unwrap().remove("agentId"),
            daemon
                .agent_command(&agent)
                .unwrap()
                .join(" ")
                .contains(&format!("'{}'", link.display())),
            daemon
                .agent_env(&agent)
                .unwrap()
                .remove("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL"),
            copied_as.len() == 16 + "/bazhen-hook".len()
                && copied_as.ends_with("/bazhen-hook")
                && copied_as.chars().take(16).all(|c| c.is_ascii_hexdigit()),
            doctor.hook_client.path == client.display().to_string(),
        ),
        (
            true,
            Some(agent.clone()),
            true,
            Some("1".to_owned()),
            true,
            true
        ),
        "its holder, the holder's agent tag, the hook link in its command, the marketplace kept \
         off, the hook link's copy under its build, and doctor naming it: {copied_as}"
    );
    assert_eq!(
        (
            shown.harness,
            shown.state,
            shown.cwd,
            shown.external_ref.map(|r| r.kind),
            shown.commands,
            shown.attach_command,
            state
                .environments
                .iter()
                .map(|e| e.host.as_str())
                .collect::<Vec<_>>(),
        ),
        (
            HarnessId::ClaudeCode,
            AgentState::Running,
            daemon.work(),
            Some(ExternalRefKind::ClaudeSession),
            vec![AgentCommand::Close, AgentCommand::Signal],
            Some(format!("bazhen terminals attach {terminal}")),
            vec![
                rustix::system::uname()
                    .nodename()
                    .to_string_lossy()
                    .as_ref()
            ],
        ),
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn launches_once_for_a_repeated_key_streaming_its_events_and_nothing_for_a_page_on_another_origin()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let before = daemon.state().unwrap();
    let stream = daemon
        .events(&Cursor::of(&before), Upgrade::default())
        .unwrap()
        .unwrap();
    let first = daemon.launch_agent("repeat").unwrap();
    let again = daemon.launch_agent("repeat").unwrap();
    let holders = daemon.holder_sockets().unwrap();
    let cross = daemon
        .browser(
            "POST",
            "/v1/agents",
            &[("Origin", "https://evil.example")],
            Some(&json!({ "idempotencyKey": "cross-site", "harness": "claude-code", "cwd": daemon.work() })),
        )
        .unwrap();
    daemon.caught_up(&stream).unwrap();
    let seen = stream.seen().unwrap();
    assert_eq!(
        (
            &again,
            holders,
            cross.status,
            daemon.state().unwrap().agents.len()
        ),
        (&first, 1, 403, 1)
    );
    assert!(
        first.event_ids.iter().all(|id| seen.ids().contains(id))
            && seen.ids() == (before.event_id + 1..=seen.last()).collect::<Vec<_>>()
            && seen.payloads("agent.launched").len() == 1,
        "the launch's events {:?}, one agent.launched, streamed in order: {:?}",
        first.event_ids,
        seen.ids()
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn previews_the_name_the_next_launch_asking_for_none_takes_and_refuses_a_folder_it_would() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let preview = |cwd: &str| {
        daemon.call(
            "POST",
            "/v1/agents/default-name",
            Some(&json!({ "cwd": cwd })),
        )
    };
    let named = |agent: &str| -> Res<String> {
        let state = daemon.state()?;
        let found = state.agents.iter().find(|a| a.id.as_str() == agent);
        Ok(found
            .ok_or("the launched agent isn't in the state")?
            .name
            .clone())
    };
    daemon.make_work_project("lark-song").unwrap();
    let before: DefaultAgentNameResponse = preview(&daemon.work()).unwrap().json().unwrap();
    let launched = daemon.launch_agent("first").unwrap();
    let after: DefaultAgentNameResponse = preview(&daemon.work()).unwrap().json().unwrap();
    let missing = preview("~/bazhen-api-no-such-dir").unwrap();
    assert_eq!(
        (
            named(launched.agent_id.as_str()).unwrap(),
            before.name,
            after.name,
            after.project,
        ),
        (
            "lark-song-1".to_owned(),
            "lark-song-1".to_owned(),
            "lark-song-2".to_owned(),
            "lark-song".to_owned(),
        )
    );
    assert_eq!(
        (missing.status, missing.error().unwrap().error),
        (400, ErrorCode::InvalidRequest)
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn launches_an_agent_in_its_folders_project_and_in_none_when_asked_or_where_none_has_it() -> Res<()>
{
    bazhen_test_signal::require_sandbox()?;
    let daemon = Daemon::start()?;
    let none = json!({ "none": true });
    let preview: DefaultAgentNameResponse = daemon
        .call(
            "POST",
            "/v1/agents/default-name",
            Some(&json!({ "cwd": daemon.work(), "project": none })),
        )?
        .json()?;
    let alone = daemon.launch_agent_with(json!({ "idempotencyKey": "alone", "project": none }))?;
    let before = daemon.launch_agent("before")?;
    daemon.make_work_project("lark-song")?;
    let other = daemon.launch_agent("other")?;
    let state = daemon.state()?;
    let recorded = [&alone, &before, &other].map(|launched| {
        let agent = state.agents.iter().find(|a| a.id == launched.agent_id);
        agent.map(|a| (a.project.clone(), a.name.clone()))
    });
    let work = daemon.work();
    let folder = work.rsplit('/').next().unwrap_or_default();
    let named = |project: &str, name: String| Some((project.to_owned(), name));
    assert_eq!(
        recorded,
        [
            named("", format!("{folder}-1")),
            named("", format!("{folder}-2")),
            named("lark-song", "lark-song-1".to_owned()),
        ]
    );
    assert_eq!(
        (preview.project, preview.name),
        (String::new(), format!("{folder}-1"))
    );
    Ok(())
}
