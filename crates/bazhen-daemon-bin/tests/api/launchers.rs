//! Claude Code started through a launcher config.toml names: a wrapper of the test's own, which
//! refuses the option a wrapper may need for itself.

#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::time::Duration;

use bazhen_holder_proto::body::Signal;
#[cfg(target_os = "linux")]
use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_protocol::agents::{ActivityValue, AgentState, LaunchersResponse};
use bazhen_protocol::mail::{AttentionKind, MailboxState};
#[cfg(target_os = "linux")]
use bazhen_protocol::shells::TuiTheme;
use bazhen_testkit::fake_anthropic::FakeAnthropic;
use serde_json::json;

#[cfg(target_os = "linux")]
use crate::launch::{TURNS, colours};
use crate::support::{Daemon, Res, UP, printed_after, terminal, wait_within};

/// Past a turn that runs a tool once allowed.
const TURN: Duration = Duration::from_secs(60);

/// What the wrapper says of a model it doesn't know, as its last line.
const REFUSED: &str = "wrapper: no model named claude-unknown";

/// A daemon whose launcher `gateway` is a wrapper that takes no `--settings` and no model named
/// `claude-unknown`, points Claude Code at `model` and runs it by `run`,
/// `exec` or nothing. Only the wrapper names `model`, so an agent that takes a turn went through
/// it.
fn daemon(model: &FakeAnthropic, run: &str) -> Res<Daemon> {
    daemon_with(model, run, "")
}

/// As [`daemon`], with more `settings` of config.toml.
fn daemon_with(model: &FakeAnthropic, run: &str, settings: &str) -> Res<Daemon> {
    let mut daemon = Daemon::unstarted()?;
    let wrapper = daemon.home.join("wrapper");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\n\
             for arg; do case $arg in\n\
             --settings*) echo 'wrapper: --settings is mine' >&2; exit 2 ;;\n\
             claude-unknown) echo '{REFUSED}' >&2; exit 2 ;;\n\
             esac; done\n\
             export ANTHROPIC_BASE_URL={}\n\
             {run} \"$@\"\n\
             exit $?\n",
            model.url()
        ),
    )?;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))?;
    daemon.write_config(&format!(
        "[agents]\nstart_deadline_seconds = 10\n\
         [launchers.gateway]\ntool = \"claude-code\"\ncommand = [{:?}, \"claude\"]\n{settings}",
        wrapper.display().to_string()
    ))?;
    daemon.restart()?;
    Ok(daemon)
}

/// The agent's state once it is no longer starting.
fn started(daemon: &Daemon, agent: &str) -> Res<AgentState> {
    let mut state = AgentState::Starting;
    wait_within(&format!("{agent} to have started or not"), UP, || {
        state = daemon.shown_agent(agent)?.state;
        Ok(state != AgentState::Starting)
    })?;
    Ok(state)
}

/// The digest a person reading the launchers is shown of `gateway`.
fn shown(daemon: &Daemon) -> Res<String> {
    let listed: LaunchersResponse = daemon.call("GET", "/v1/launchers", None::<&()>)?.json()?;
    let gateway = listed.launchers.into_iter().find_map(|l| l.digest);
    Ok(gateway.ok_or("the launcher can't be read")?)
}

/// The name of the launcher the agent is shown with.
fn launcher_of(daemon: &Daemon, agent: &str) -> Res<Option<String>> {
    let shown = daemon.shown_agent(agent)?.launcher;
    Ok(shown.map(|name| name.as_str().to_owned()))
}

/// Mails `agent` a turn that runs `command`, allows it in the inbox, and waits for the turn's end.
fn allowed_in_the_inbox(daemon: &Daemon, agent: &str, key: &str, command: &str) -> Res<()> {
    let message = daemon.mail(agent, key, &format!("[[fake:bash:{command}]]"))?;
    wait_within(&format!("the ask to run {command:?}"), UP, || {
        Ok(daemon.open_naming(command)?.len() == 1)
    })?;
    for item in daemon.open_naming(command)? {
        daemon.answer(&item, &format!("{key}-allow"), "allow")?;
    }
    daemon.message_becomes(&message, MailboxState::Delivered, TURN)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_started_through_a_wrapper_gets_mail_asks_the_inbox_and_goes_through_it_again_respawned()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<_> {
        let launched = daemon
            .launch_agent_with(json!({ "idempotencyKey": "wrapped", "launcher": "gateway", "launcherDigest": shown(&daemon)? }))?;
        let agent = launched.agent_id.to_string();
        let gateway = Some("gateway".to_owned());
        assert_eq!(launcher_of(&daemon, &agent)?, gateway);
        assert_eq!(started(&daemon, &agent)?, AgentState::Running);
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        allowed_in_the_inbox(&daemon, &agent, "tool", "touch allowed")?;
        // A verb agents are taught runs with no ask, which would hold its turn open, a file or not.
        for (key, verb) in [
            ("verb", "bazhen agents whoami"),
            (
                "reads-a-file",
                "bazhen agents send nobody --file missing.txt",
            ),
        ] {
            let verb = daemon.mail(&agent, key, &format!("[[fake:bash:{verb}]]"))?;
            daemon.message_becomes(&verb, MailboxState::Delivered, TURN)?;
        }
        wait_within("a turn in its transcript", UP, || {
            Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
        })?;

        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let generation = daemon.shown_agent(&agent)?.generation;
        let respawned = daemon.agent_verb(
            &agent,
            "respawn",
            "respawn",
            json!({ "generation": generation }),
        )?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        allowed_in_the_inbox(&daemon, &agent, "respawned", "touch allowed-again")?;
        Ok((
            respawned,
            launcher_of(&daemon, &agent)? == gateway,
            daemon.in_work("allowed").exists(),
            daemon.in_work("allowed-again").exists(),
        ))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (200, true, true, true),
        "respawned, its launcher shown, and both tools run once allowed"
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_through_a_wrapper_follows_light_and_dark_once_restarted_with_its_claude_code_on_auto() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<()> {
        let launch = |key: &str| -> Res<_> {
            let launched = daemon.launch_agent_with(json!({
                "idempotencyKey": key,
                "launcher": "gateway",
                "launcherDigest": shown(&daemon)?,
            }))?;
            daemon.takes_typing(&launched, "x")?;
            Ok(launched)
        };
        let seen = |launched: &LaunchAgentResponse| -> Res<BTreeSet<String>> {
            Ok(colours(&daemon.styled_screen(&terminal(launched)?)?))
        };
        daemon.choose_theme("light")?;
        // The first Claude Code in a new home walks its logo in, and a screen read before it is
        // there lacks the logo's colour, which both themes have: it would then count as light's.
        daemon.claude_settings(json!({ "prefersReducedMotion": true }))?;
        let agent = launch("before")?;
        let dark = seen(&agent)?;
        daemon.claude_settings(json!({ "theme": "auto" }))?;
        let after = launch("after")?;
        let light = seen(&after)?;
        let theme = |of: &LaunchAgentResponse| -> Res<TuiTheme> {
            Ok(daemon.shown_agent(of.agent_id.as_str())?.theme)
        };
        assert_eq!(
            (theme(&agent)?, theme(&after)?),
            (TuiTheme::Dark, TuiTheme::Light),
            "the themes of the terminals of one started before auto was chosen and one after"
        );

        // A restart goes on with a conversation, so it has one first.
        let id = agent.agent_id.as_str();
        daemon.prompt(&agent, "hello there")?;
        wait_within("the answer in the transcript", UP, || {
            Ok(daemon.transcript(id)?.contains(r#""type":"assistant""#))
        })?;
        daemon.doing_becomes(id, ActivityValue::Idle, UP)?;
        let restarted = daemon.bazhen(&["agents", "restart", id])?;
        assert_eq!(restarted.code, Some(0), "{}", restarted.stderr);
        daemon.takes_typing(&agent, "y")?;
        // Whether it has colours only the one theme has, and ones only the other has. Each is
        // compared before the next wait, so one that never turns fails within falsify's limit.
        let turns_to = |own: &BTreeSet<String>, others: &BTreeSet<String>| -> Res<_> {
            let mut drawn = (false, false);
            let _ = wait_within("only the colours of the theme", TURNS, || {
                let now = seen(&agent)?;
                let has = |of: &BTreeSet<String>, not: &BTreeSet<String>| {
                    of.difference(not).any(|colour| now.contains(colour))
                };
                drawn = (has(own, others), has(others, own));
                Ok(drawn == (true, false))
            });
            Ok(drawn)
        };
        assert_eq!(turns_to(&light, &dark)?, (true, false), "restarted");
        daemon.choose_theme("dark")?;
        assert_eq!(turns_to(&dark, &light)?, (true, false), "at work");
        Ok(())
    };
    daemon.explained(run()).unwrap();
}

/// How the reminder Bazhen ships for a memory that was shortened begins.
const SHORTENED: &str = "Your memory was just shortened";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_started_through_a_wrapper_is_mailed_bazhens_reminder_once_its_memory_was_shortened() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "shortened",
            "launcher": "gateway",
            "launcherDigest": shown(&daemon)?,
            "preset": "worker",
        }))?;
        let agent = launched.agent_id.as_str();
        assert_eq!(started(&daemon, agent)?, AgentState::Running);
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        let heard = |text: &str| {
            wait_within(&format!("the model sent {text:?}"), UP, || {
                Ok(model.requests().iter().any(|r| r.contains(text)))
            })
        };
        daemon.prompt(&launched, "hello there")?;
        heard("hello there")?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        daemon.prompt(&launched, "/compact")?;
        heard(SHORTENED)?;
        let mail: Vec<(String, String)> =
            daemon.store_rows("SELECT agent_session_id, body FROM mailbox ORDER BY rowid")?;
        Ok((mail, agent.to_owned()))
    };
    let (mail, agent) = daemon.explained(run()).unwrap();
    assert!(
        matches!(&mail[..], [(to, body)] if *to == agent && body.starts_with(SHORTENED)),
        "{mail:?}"
    );
}

/// How the reminder Bazhen ships for a memory that is nearly full begins.
const NEARLY_FULL: &str = "Your memory is nearly full";

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_started_through_a_wrapper_says_how_full_it_is_and_is_mailed_the_first_reminder_once() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let settings = "[memory]\nremind_at = \"10%\"\n";
    let daemon = daemon_with(&model, "exec", settings).unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "fills",
            "launcher": "gateway",
            "launcherDigest": shown(&daemon)?,
            "model": "claude-opus-5-5",
            "preset": "worker",
        }))?;
        let agent = launched.agent_id.as_str();
        assert_eq!(started(&daemon, agent)?, AgentState::Running);
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        // A turn's end may come before its answer is in the transcript, which is read again only
        // as the next one ends: so each turn waits for its answer to be there, and the size it
        // brings is looked for after one turn more.
        let turn = |text: &str, asks: &str| -> Res<()> {
            daemon.prompt(&launched, &format!("{text}{asks}"))?;
            wait_within(
                &format!("the answer to {text:?} in the transcript"),
                UP,
                || {
                    let kept = daemon.transcript(agent)?;
                    Ok(kept
                        .split_once(text)
                        .is_some_and(|(_, after)| after.contains(r#""type":"assistant""#)))
                },
            )?;
            daemon.doing_becomes(agent, ActivityValue::Idle, UP)
        };
        turn("hello there", "")?;
        turn("and once more", "")?;
        wait_within("the first answer's size", UP, || {
            let usage = daemon.shown_agent(agent)?.usage;
            Ok(usage.is_some_and(|usage| usage.context_used_percent == Some(0.0)))
        })?;
        for fill in ["fill up", "top it up"] {
            turn(fill, " [[fake:holds:40000]]")?;
        }
        wait_within("the model sent the first reminder", UP, || {
            Ok(model.requests().iter().any(|r| r.contains(NEARLY_FULL)))
        })?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        let told: Vec<(String, String)> = daemon.store_rows(
            "SELECT payload, type FROM events WHERE type = 'agent.usage' ORDER BY id",
        )?;
        let mail: Vec<(String, String)> =
            daemon.store_rows("SELECT agent_session_id, body FROM mailbox ORDER BY rowid")?;
        Ok((told, mail, agent.to_owned()))
    };
    let (told, mail, agent) = daemon.explained(run()).unwrap();
    // 40,000 tokens of the 400k its model is shortened at.
    let tenth = r#""contextUsedPercent":10"#;
    assert!(
        told.iter().any(|(usage, _)| usage.contains(tenth)),
        "{told:?}"
    );
    assert!(
        matches!(&mail[..], [(to, body)] if *to == agent && body.starts_with(NEARLY_FULL)),
        "{mail:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_whose_wrapper_refuses_its_model_exits_with_the_wrappers_words_on_its_terminal() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_agent_with(json!({
            "idempotencyKey": "refused",
            "launcher": "gateway",
            "launcherDigest": shown(&daemon)?,
            "model": "claude-unknown",
        }))?;
        let state = started(&daemon, launched.agent_id.as_str())?;
        assert_eq!(state, AgentState::Exited);
        daemon.screen(&terminal(&launched)?)
    };
    let screen = daemon.explained(run()).unwrap();
    assert!(screen.contains(REFUSED), "{screen}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_whose_wrapper_stays_as_its_parent_is_said_stuck_with_what_the_command_must_do() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon
            .launch_agent_with(json!({ "idempotencyKey": "parent", "launcher": "gateway", "launcherDigest": shown(&daemon)? }))?;
        let agent = launched.agent_id.to_string();
        let mut said = None;
        wait_within("the agent said stuck", UP, || {
            said = daemon
                .state()?
                .attention
                .into_iter()
                .find(|a| a.agent_id == launched.agent_id && a.kind == AttentionKind::StuckStarting)
                .map(|a| a.summary);
            Ok(said.is_some() || daemon.shown_agent(&agent)?.state != AgentState::Starting)
        })?;
        Ok((daemon.shown_agent(&agent)?.state, said))
    };
    let (state, said) = daemon.explained(run()).unwrap();
    assert_eq!(state, AgentState::Starting);
    assert!(
        said.as_deref()
            .is_some_and(|said| said.contains("the launcher gateway must end by replacing itself")),
        "{said:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_starts_another_through_a_launcher_it_changed_and_a_person_is_shown_it_first() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<_> {
        let launch = |key: &str, digest: Option<&str>| -> Res<u16> {
            let mut request = json!({
                "harness": "claude-code",
                "cwd": daemon.work(),
                "idempotencyKey": key,
                "launcher": "gateway",
            });
            if let Some(digest) = digest {
                request["launcherDigest"] = json!(digest);
            }
            let answered = daemon.call_within("POST", "/v1/agents", Some(&request), UP)?;
            Ok(answered.status)
        };
        let first = shown(&daemon)?;
        let agent = daemon
            .launch_agent_with(json!({ "idempotencyKey": "first", "launcher": "gateway", "launcherDigest": first }))?
            .agent_id
            .to_string();
        assert_eq!(started(&daemon, &agent)?, AgentState::Running);
        let made = daemon.as_agent(&agent, &["tasks", "create", "--title", "t", "--brief", "b"])?;
        let task = printed_after(&made.out(), "created ")?;

        let moved = daemon.home.join("moved");
        fs::copy(daemon.home.join("wrapper"), &moved)?;
        daemon.write_config(&format!(
            "[agents]\nstart_deadline_seconds = 10\n\
             [launchers.gateway]\ntool = \"claude-code\"\ncommand = [{:?}, \"claude\"]\n",
            moved.display().to_string()
        ))?;
        let applied = daemon.as_agent(&agent, &["config", "apply"])?;
        assert_eq!(applied.code, Some(0), "{}", applied.stderr);
        assert!(
            applied
                .stdout
                .starts_with("counts now: launchers.gateway\n"),
            "{}",
            applied.stdout
        );
        let start = ["tasks", "start", &task, "--launch", "gateway"];
        let theirs = daemon.as_agent(&agent, &start)?;
        let before = daemon.state()?.agents.len();
        let refused = [launch("unseen", None)?, launch("as-before", Some(&first))?];
        let after = daemon.state()?.agents.len();
        let seen = launch("seen", Some(&shown(&daemon)?))?;
        Ok((theirs, refused, (before, after), seen))
    };
    let (theirs, refused, agents, seen) = daemon.explained(run()).unwrap();
    assert_eq!(theirs.code, Some(0), "{}", theirs.stderr);
    assert_eq!((refused, agents, seen), ([409, 409], (2, 2), 200));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_starts_on_its_launchers_model_and_effort_and_restarts_on_them_though_the_file_changed()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeAnthropic::start().unwrap();
    let daemon = daemon(&model, "exec").unwrap();
    let run = || -> Res<_> {
        let (telling, asked) = (daemon.home.join("telling"), daemon.home.join("asked"));
        let wrapper = daemon.home.join("wrapper");
        fs::write(
            &telling,
            format!("#!/bin/sh\necho \"$@\" > {asked:?}\nexec {wrapper:?} \"$@\"\n"),
        )?;
        fs::set_permissions(&telling, fs::Permissions::from_mode(0o755))?;
        let applied = |model: &str| -> Res<()> {
            daemon.write_config(&format!(
                "[launchers.gateway]\ntool = \"claude-code\"\ncommand = [{:?}, \"claude\"]\n\
                 model = {model:?}\neffort = \"high\"\n",
                telling.display().to_string()
            ))?;
            let applied = daemon.bazhen(&["config", "apply"])?;
            assert_eq!(applied.code, Some(0), "{}", applied.stderr);
            Ok(())
        };
        applied("claude-first-1")?;
        let work = daemon.work();
        let made = daemon.bazhen(&[
            "tasks", "create", "--title", "t", "--brief", "b", "--launch", "gateway", "--dir",
            &work,
        ])?;
        let first = fs::read_to_string(&asked)?;
        let task = printed_after(&made.out(), "created ")?;
        let on = daemon.task_detail(&task)?.assignments.into_iter().next();
        let agent = on.ok_or("nobody is on it")?.agent_id.to_string();
        // A session with no turn on disk has nothing to resume, and a respawn is refused.
        wait_within("a turn in its transcript", UP, || {
            Ok(daemon.transcript(&agent)?.contains(r#""type":"assistant""#))
        })?;
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;

        applied("claude-second-1")?;
        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let generation = daemon.shown_agent(&agent)?.generation;
        let generation = json!({ "generation": generation });
        fs::remove_file(&asked)?;
        let respawned = daemon.agent_verb(&agent, "respawn", "respawn", generation)?;
        assert_eq!(respawned, 200);
        daemon.doing_becomes(&agent, ActivityValue::Idle, UP)?;
        Ok((made.out(), first, fs::read_to_string(&asked)?))
    };
    let (told, first, again) = daemon.explained(run()).unwrap();
    assert!(
        told.contains("which runs on claude-first-1 at high effort"),
        "{told}"
    );
    for asked in [first, again] {
        assert!(
            asked.contains("--model claude-first-1") && asked.contains("--effort high"),
            "{asked}"
        );
    }
}
