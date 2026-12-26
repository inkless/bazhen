//! What a command a Codex agent runs is given: the daemon's socket under the user's or the
//! project's shell policy, and its own agent's variables on a server another agent started.

use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res};

/// Launches a Codex agent keyed by `key` and has it run a command that shows the socket and the
/// user-set variable it got and which agent the daemon at that socket says it is: whether it got
/// the daemon's socket, was known as itself, and exited 0.
fn reached_daemon(daemon: &Daemon, model: &FakeResponses, key: &str) -> Res<(bool, bool, bool)> {
    let agent = daemon.launch_codex(key, None)?;
    let output = daemon.ran_allowed(
        model,
        &agent,
        (
            "echo s=$BAZHEN_SOCKET b=$BZ_SET; ../cli/bazhen agents whoami",
            key,
        ),
    )?;
    Ok((
        output.contains(&format!("s={} ", daemon.socket().display())),
        output.contains(agent.agent_id.as_str()),
        output.contains(&format!("{key}=0")),
    ))
}

/// The user's shell policies, each added to the Codex config in turn, and what the agent's
/// command gets under it.
const POLICIES: [(&str, &str); 4] = [
    (
        "only",
        "[shell_environment_policy]\ninclude_only = [\"PATH\", \"HOME\"]\n\n\
         [shell_environment_policy.set]\nBZ_SET = \"kept\"\n",
    ),
    (
        "filters",
        "[shell_environment_policy.filters]\nPATH = \"include\"\nHOME = \"include\"\n",
    ),
    // The thread's include filter for the socket replaces the user's exclude filter of it.
    (
        "named",
        "[shell_environment_policy.filters]\nPATH = \"include\"\nHOME = \"include\"\n\
         BAZHEN_SOCKET = \"exclude\"\n",
    ),
    // It joins an exclude filter that names the socket by a pattern, and Codex lets it through.
    (
        "pattern",
        "[shell_environment_policy.filters]\nPATH = \"include\"\nHOME = \"include\"\n\
         \"BAZHEN_*\" = \"exclude\"\n",
    ),
];

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_the_daemons_socket_to_a_command_the_agent_runs_under_the_users_or_projects_policy() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let mut reached = Vec::new();
        for (key, policy) in POLICIES {
            let original = daemon.edit_codex_config(|config| format!("{config}\n{policy}"))?;
            reached.push((key, reached_daemon(&daemon, &model, key)?));
            daemon.edit_codex_config(|_| original)?;
        }
        daemon.project_codex_config(Some(
            "[shell_environment_policy]\ninclude_only = [\"PATH\", \"HOME\"]\n",
        ))?;
        reached.push(("project", reached_daemon(&daemon, &model, "project")?));
        Ok(reached)
    };
    let all = (true, true, true);
    assert_eq!(
        daemon.explained(run()).unwrap(),
        [
            ("only", all),
            ("filters", all),
            ("named", all),
            ("pattern", all),
            ("project", all)
        ],
        "the socket, the agent known as itself and exit 0 under the user's include_only, include \
         filters, exclude filter of the socket by name and by pattern, and the project's \
         include_only"
    );
}

// Codex's managed server keeps the environment of whatever started it, and an agent's tool call
// can start it. Its commands on every thread then inherit that agent's variables.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_a_command_the_agent_runs_its_own_on_a_server_started_inside_another_agent() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let starter = daemon.launch_codex("codex-starter", None)?;
        let own = daemon.agent_env(starter.agent_id.as_str())?;
        let leaked: Vec<(&str, String)> =
            ["BAZHEN_AGENT_ID", "BAZHEN_AGENT_AUTH_FILE", "BAZHEN_SOCKET"]
                .into_iter()
                .map(|name| (name, own.get(name).cloned().unwrap_or_default()))
                .collect();
        let extra: Vec<(&str, &str)> = leaked.iter().map(|(k, v)| (*k, v.as_str())).collect();
        // With Bazhen down, nothing but this start brings the server back.
        daemon.crash()?;
        daemon.codex(&[], &["app-server", "daemon", "stop"])?;
        daemon.start_codex_server(&extra)?;
        daemon.restart()?;
        let server = daemon.codex_server_env()?.get("BAZHEN_AGENT_ID").cloned();
        let agent = daemon.launch_codex("codex-on-leaked", None)?;
        let output = daemon.ran_allowed(
            &model,
            &agent,
            (
                "env | grep ^BAZHEN_AGENT; ../cli/bazhen agents whoami",
                "leak",
            ),
        )?;
        let id = starter.agent_id.as_str();
        let leaked_as = |name| {
            leaked
                .iter()
                .find(|(k, _)| *k == name)
                .map_or("", |(_, v)| v.as_str())
        };
        Ok((
            (
                // The server got every one of the starter's variables, so none missing below is
                // for want of one.
                leaked.iter().all(|(_, v)| !v.is_empty()),
                leaked_as("BAZHEN_AGENT_ID") == id,
                server.as_deref() == Some(id),
            ),
            (
                output.contains(id),
                output.contains(leaked_as("BAZHEN_AGENT_AUTH_FILE")),
                output.contains(agent.agent_id.as_str()),
                output.contains("leak=0"),
            ),
        ))
    };
    let result = run(&mut daemon);
    assert_eq!(
        daemon.explained(result).unwrap(),
        ((true, true, true), (false, false, true, true)),
        "a server started with the starter's variables, whose command on another agent's thread \
         has none of them and is known as its own agent"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_codexs_screen_alone_to_send_its_copies_to_the_terminal() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let codex = daemon.launch_codex("codex", None)?;
        let claude = daemon.launch_agent("claude")?;
        Ok([
            daemon.agent_env(codex.agent_id.as_str())?,
            daemon.codex_server_env()?,
            daemon.agent_env(claude.agent_id.as_str())?,
        ]
        .map(|env| env.get("HC_TERMINAL_ID").cloned()))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        [Some("bazhen".to_owned()), None, None],
        "what Codex's screen, its server, whose environment its commands get, and a Claude Code \
         agent have it as"
    );
}
