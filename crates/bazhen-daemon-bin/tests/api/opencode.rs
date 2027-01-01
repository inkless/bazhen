//! The real opencode as agents of a real Bazhen, on a fake model: launched, typed at as a person
//! would, and brought back. They run only in nextest's `opencode` profile (`make test-opencode`,
//! which installs the opencode they run).

mod elsewhere;

use std::fs;
use std::os::unix::fs::symlink;
use std::thread;
use std::time::Duration;

use bazhen_holder_proto::body::Signal;
use bazhen_protocol::agents::{
    ActivitySource, ActivityValue, AgentCommand, AgentState, BackgroundCount, BackgroundKind,
    ExternalRefKind, HarnessModelsResponse, LaunchAgentResponse,
};
use bazhen_protocol::mail::{
    Attention, AttentionAction, AttentionCloseReason, AttentionState, MailboxState,
};
use bazhen_protocol::names::Effort;
use bazhen_protocol::stream::AttachmentMode;
use bazhen_testkit::fake_chat::FakeChat;
use bazhen_testkit::processes;
use serde_json::{Value, json};

use crate::support::{Daemon, Res, UP, terminal, wait_within};

/// The opencode that `make test-opencode` installs.
const OPENCODE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../bazhen/tests/opencode/node_modules/@opencode/cli-linux-x64/bin/opencode"
);

/// What heads the instructions of an agent launched as a reviewer.
const REVIEWER: &str = "## You were started as: Reviewer";

/// A daemon that finds opencode, on a home where none has run, whose settings name `model`.
fn daemon(model: &FakeChat) -> Res<Daemon> {
    let mut daemon = unstarted(model)?;
    daemon.restart()?;
    Ok(daemon)
}

/// The same before its first start, so a test can write its settings.
fn unstarted(model: &FakeChat) -> Res<Daemon> {
    let daemon = Daemon::unstarted()?;
    daemon.link_cli_beside()?;
    symlink(OPENCODE, daemon.home.join("cli/opencode"))?;
    let settings = daemon.home.join(".config/opencode");
    fs::create_dir_all(&settings)?;
    fs::write(
        settings.join("opencode.json"),
        model.opencode_settings().to_string(),
    )?;
    Ok(daemon)
}

/// What the foot of opencode's screen shows once it has read its settings: the model's name, and
/// its provider's. Until then keys are lost, or go to a model of opencode's own choice.
const READY: &str = "One Fake";

/// Longer than the daemon gives opencode to list its models.
const LISTED: Duration = Duration::from_secs(40);

/// An opencode agent launched with `fields`, which may not be up yet.
fn begin(daemon: &Daemon, key: &str, fields: Value) -> Res<LaunchAgentResponse> {
    let mut asked = json!({ "idempotencyKey": key, "harness": "opencode" });
    if let (Some(asked), Value::Object(fields)) = (asked.as_object_mut(), fields) {
        asked.extend(fields);
    }
    daemon.launch_agent_with(asked)
}

/// The same, its screen ready for a prompt.
fn launch(daemon: &Daemon, key: &str, fields: Value) -> Res<LaunchAgentResponse> {
    let launched = begin(daemon, key, fields)?;
    daemon.agent_running(launched.agent_id.as_str())?;
    daemon.agent_shows(&launched, READY)?;
    Ok(launched)
}

/// The requests that hold every one of `texts`.
fn asked(model: &FakeChat, texts: &[&str]) -> Vec<String> {
    let mut requests = model.requests();
    requests.retain(|r| texts.iter().all(|text| r.contains(text)));
    requests
}

/// Types `text` at the agent, and waits until the model is asked it.
fn say(daemon: &Daemon, model: &FakeChat, to: &LaunchAgentResponse, text: &str) -> Res<()> {
    daemon.prompt(to, text)?;
    wait_within(&format!("the model asked {text:?}"), UP, || {
        Ok(!asked(model, &[text]).is_empty())
    })
}

/// Waits for the last step (12,345 prompt and five output tokens) in the agent's Details.
fn measured(daemon: &Daemon, it: &LaunchAgentResponse, effort: Option<&str>) -> Res<()> {
    let mut last = None;
    wait_within("the last step in Details", UP, || {
        last = daemon.shown_agent(it.agent_id.as_str())?.usage;
        Ok(last.as_ref().is_some_and(|u| {
            u.model.as_deref() == Some("fake/one")
                && u.effort.as_ref().map(Effort::as_str) == effort
                && u.context_window_tokens == Some(100_000)
                && u.context_used_tokens == Some(12_000)
                && u.context_used_percent == Some(12.0)
        }))
    })
    .map_err(|why| format!("{why}, last reported usage {last:?}").into())
}

/// What heads each message of Bazhen's an agent reads.
const LABEL: &str = "Message for you from Bazhen (";

/// Waits until the model was asked a message of Bazhen's that says `text`: how many times the last
/// such request says it.
fn reads(model: &FakeChat, text: &str) -> Res<usize> {
    wait_within(&format!("the model asked the message {text:?}"), UP, || {
        Ok(!asked(model, &[LABEL, text]).is_empty())
    })?;
    let last = asked(model, &[LABEL, text]).pop();
    Ok(last.map_or(0, |request| request.matches(text).count()))
}

/// Kills the agent's process and has the daemon respawn it from `generation`, until its screen is
/// ready: the commands it offered in between.
fn respawn(daemon: &Daemon, it: &LaunchAgentResponse, generation: u64) -> Res<Vec<AgentCommand>> {
    let agent = it.agent_id.as_str();
    daemon.signal_agent(agent, Signal::Sigkill)?;
    daemon.agent_becomes(agent, AgentState::Exited)?;
    let offered = daemon.shown_agent(agent)?.commands;
    let status = daemon.agent_verb(
        agent,
        "respawn",
        "back",
        json!({ "generation": generation }),
    )?;
    if status != 200 {
        return Err(format!("respawning answered {status}").into());
    }
    daemon.agent_running(agent)?;
    daemon.agent_shows(it, READY)?;
    Ok(offered)
}

/// What the agents' commands printed, as the model was told it.
fn printed(model: &FakeChat) -> Vec<String> {
    model
        .requests()
        .iter()
        .filter_map(|r| serde_json::from_str::<Value>(r).ok())
        .filter_map(|r| r.get("messages")?.as_array().cloned())
        .flatten()
        .filter(|message| message.get("role").is_some_and(|role| role == "tool"))
        .filter_map(|message| Some(message.get("content")?.to_string()))
        .collect()
}

/// Waits until a command printed `text`: all that one printed.
fn prints(model: &FakeChat, text: &str) -> Res<String> {
    let mut found = None;
    wait_within(&format!("a command that prints {text:?}"), UP, || {
        found = printed(model).into_iter().find(|out| out.contains(text));
        Ok(found.is_some())
    })
    .map_err(|e| format!("{e}; printed: {:?}", printed(model)))?;
    found.ok_or_else(|| "nothing printed".into())
}

/// Waits until an open item asks for `text`.
fn opens(daemon: &Daemon, text: &str) -> Res<Attention> {
    let mut item = None;
    wait_within(&format!("an item that asks for {text:?}"), UP, || {
        item = daemon.open_naming(text)?.into_iter().next();
        Ok(item.is_some())
    })?;
    item.ok_or_else(|| "no item".into())
}

/// Waits until `item` is closed, and gives why.
fn closes(daemon: &Daemon, item: &Attention) -> Res<Option<AttentionCloseReason>> {
    let mut closed = None;
    wait_within("the item closed", UP, || {
        let items = daemon.state()?.attention;
        let now = items.into_iter().find(|a| a.id == item.id);
        closed = now.filter(|now| now.state == AttentionState::Closed);
        Ok(closed.is_some())
    })?;
    Ok(closed.and_then(|item| item.close_reason))
}

/// How many opencode servers run for `agent`.
fn servers(agent: &str) -> Res<usize> {
    let whose = format!("BAZHEN_AGENT_ID={agent}");
    Ok(processes::running(&[&whose], processes::with(&["--stdio"]))?.len())
}

/// `ran`'s value, or a failure that shows each agent's screen.
fn shown<T>(daemon: &Daemon, ran: Res<T>) -> Res<T> {
    ran.map_err(|e| {
        let screens = daemon.state().map(|state| {
            let terminals = state.agents.into_iter().filter_map(|a| a.terminal_id);
            terminals
                .map(|t| daemon.screen(t.as_str()).unwrap_or_else(|e| e.to_string()))
                .collect::<Vec<_>>()
                .join("\n----\n")
        });
        let screens = screens.unwrap_or_else(|e| e.to_string());
        format!("{e}\n{screens}\n{}", daemon.explanation()).into()
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_the_commands_of_each_of_two_as_that_agent_whatever_their_environment_says() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let who = "echo $1; bazhen agents whoami; \
               env -u BAZHEN_AGENT_ID -u BAZHEN_AGENT_AUTH_FILE bazhen agents whoami";
    fs::write(daemon.in_work("who"), who).unwrap();
    let run = || -> Res<_> {
        let mut said = Vec::new();
        for name in ["first", "second"] {
            let launched = launch(&daemon, name, json!({}))?;
            daemon.prompt(&launched, &format!("[[fake:bash:sh who {name}]]"))?;
            let agent = launched.agent_id.to_string();
            said.push((prints(&model, name)?.matches(&agent).count(), agent));
        }
        let kinds = said
            .iter()
            .map(|(_, agent)| Ok(daemon.shown_agent(agent)?.external_ref.map(|r| r.kind)))
            .collect::<Res<Vec<_>>>()?;
        Ok((said, kinds))
    };
    let (said, kinds) = shown(&daemon, run()).unwrap();
    assert!(said.iter().all(|(times, _)| *times == 2), "{said:?}");
    assert_eq!(kinds, [Some(ExternalRefKind::OpencodeSession); 2]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn outlives_the_daemon_and_once_ended_comes_back_on_its_conversation_told_who_it_is_once() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "back", json!({ "preset": "reviewer" }))?;
        let agent = launched.agent_id.to_string();
        say(&daemon, &model, &launched, "the first words")?;
        let before = (daemon.agent_pid(&agent)?, daemon.shown_agent(&agent)?);

        daemon.crash()?;
        daemon.restart()?;
        say(&daemon, &model, &launched, "the second words")?;
        let after = (daemon.agent_pid(&agent)?, daemon.shown_agent(&agent)?);

        let offered = respawn(&daemon, &launched, 0)?;
        say(&daemon, &model, &launched, "the third words")?;
        let back = daemon.shown_agent(&agent)?;
        Ok((before, after, offered, back, servers(&agent)?))
    };
    let ran = run();
    let (before, after, offered, back, servers) = shown(&daemon, ran).unwrap();
    assert_eq!(
        (before.0, before.1.state, before.1.generation),
        (after.0, after.1.state, after.1.generation),
        "the same process, with a new daemon"
    );
    assert!(offered.contains(&AgentCommand::Respawn), "{offered:?}");
    assert_eq!((back.generation, servers), (Some(1), 1));
    assert!(back.external_ref.is_some() && back.external_ref == before.1.external_ref);
    let last = asked(
        &model,
        &["the first words", "the second words", "the third words"],
    );
    assert!(!last.is_empty(), "the conversation before was sent");
    assert!(
        last.iter().all(|r| r.matches(REVIEWER).count() == 1),
        "{last:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn comes_back_in_the_folder_it_moved_its_session_to() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    fs::create_dir(daemon.in_work("moved")).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "moves", json!({}))?;
        let code = r#"await tools.opencode.session.move({ directory: "moved" })"#;
        daemon.prompt(&launched, &format!("[[fake:execute:{code}]]"))?;
        prints(&model, "moved")?;
        respawn(&daemon, &launched, 0)?;
        daemon.prompt(&launched, "[[fake:bash:pwd]]")?;
        let moved = daemon.in_work("moved");
        prints(&model, &format!("{}\\n", moved.display()))
    };
    shown(&daemon, run()).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn is_told_who_it_is_once_still_after_its_conversation_is_compacted() {
    bazhen_test_signal::require_sandbox().unwrap();
    use crate::reminders::{NEARLY_FULL, SHORTENED, mailed, write_reminders};

    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        write_reminders(&daemon)?;
        let launched = launch(&daemon, "compacted", json!({ "preset": "reviewer" }))?;
        let agent = launched.agent_id.as_str();
        let idle = || daemon.doing_becomes(agent, ActivityValue::Idle, UP);
        say(
            &daemon,
            &model,
            &launched,
            "the first words [[fake:input:12345]]",
        )?;
        measured(&daemon, &launched, None)?;
        idle()?;
        say(&daemon, &model, &launched, "fill [[fake:input:60000]]")?;
        reads(&model, NEARLY_FULL)?;
        idle()?;
        daemon.prompt(&launched, "/compact")?;
        daemon.agent_shows(&launched, "a summary by the fake")?;
        reads(&model, SHORTENED)?;
        idle()?;
        say(
            &daemon,
            &model,
            &launched,
            "the second words [[fake:input:12345]]",
        )?;
        measured(&daemon, &launched, None)?;
        idle()?;
        say(&daemon, &model, &launched, "refill [[fake:input:60000]]")?;
        wait_within("the next nearly full reminder", UP, || {
            Ok(mailed(&daemon, agent)?.len() >= 3)
        })?;
        let signs = daemon.store_rows::<String, String>(
            "SELECT entity_id, json_extract(payload, '$.sign') FROM events WHERE type = 'agent.compacted'",
        )?;
        Ok((mailed(&daemon, agent)?, signs, agent.to_owned()))
    };
    let (mail, signs, agent) = shown(&daemon, run()).unwrap();
    assert_eq!(mail, [NEARLY_FULL, SHORTENED, NEARLY_FULL]);
    assert_eq!(signs, [(agent, "opencode_message".to_owned())]);
    let after = asked(&model, &["the second words"]);
    let is_whole = |r: &String| {
        r.contains("a summary by the fake")
            && !r.contains("the first words")
            && r.matches(REVIEWER).count() == 1
    };
    assert!(after.iter().all(is_whole), "{after:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_on_its_screen_before_a_command_in_ask_mode_but_not_before_bazhens_own() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({ "permissionMode": "ask" }))?;
        daemon.prompt(&launched, "[[fake:bash:bazhen agents whoami]]")?;
        prints(&model, launched.agent_id.as_str())?;
        daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        daemon.agent_shows(&launched, "Allow once")?;
        let unasked = daemon.in_work("made").exists();
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("\r")?;
        view.close();
        wait_within("the command allowed", UP, || {
            Ok(daemon.in_work("made").exists())
        })?;
        Ok(unasked)
    };
    assert!(!shown(&daemon, run()).unwrap());
}

/// Whether opencode asks on its screen before it runs `command`, which is then refused there.
fn asks(
    daemon: &Daemon,
    model: &FakeChat,
    agent: &LaunchAgentResponse,
    command: &str,
) -> Res<bool> {
    let terminal = terminal(agent)?;
    let asking = || -> Res<bool> { Ok(daemon.screen(&terminal)?.contains("Allow once")) };
    let prompt = format!("[[fake:bash:{command}]]");
    let before = asked(model, &[&prompt]).len();
    daemon.prompt(agent, &prompt)?;
    let mut asked_first = false;
    wait_within(&format!("{command:?} asked about, or run"), UP, || {
        asked_first = asking()?;
        // The second request from here holds what the command printed.
        Ok(asked_first || asked(model, &[&prompt]).len() > before + 1)
    })?;
    if asked_first {
        let view = daemon.view(&terminal, AttachmentMode::Interactive)?;
        view.drive()?;
        // A key can be lost, and the question missing from one screen, while opencode redraws.
        let mut gone = 0;
        wait_within("the question gone", UP, || {
            gone = if asking()? { 0 } else { gone + 1 };
            if gone == 0 {
                view.type_text("\u{1b}")?;
                thread::sleep(Duration::from_millis(200));
            }
            Ok(gone > 5)
        })?;
        view.close();
    }
    Ok(asked_first)
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_before_a_command_of_bazhens_that_does_more_than_it_in_every_mode_and_with_none() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let mut own = model.opencode_settings();
    own["permission"] = json!({ "bash": "ask" });
    let settings = daemon.home.join(".config/opencode/opencode.json");
    fs::write(settings, own.to_string()).unwrap();
    let outside = daemon.home.join("made");
    let outside = outside.to_str().unwrap();
    let mut wrong = Vec::new();
    for mode in [Some("ask"), Some("plan"), None] {
        let run = || -> Res<_> {
            let fields = mode.map_or_else(|| json!({}), |mode| json!({ "permissionMode": mode }));
            let agent = launch(&daemon, mode.unwrap_or("none"), fields)?;
            let mut wrong = Vec::new();
            for made in ["made", outside] {
                for (command, expected) in [
                    ("bazhen tasks list".to_owned(), false),
                    (
                        "bazhen agents send no-one 'a - b; c && d'".to_owned(),
                        false,
                    ),
                    ("bazhen agents send no-one 'a -> b'".to_owned(), true),
                    (format!("bazhen tasks list; touch {made}"), true),
                    (format!("bazhen tasks list && touch {made}"), true),
                    (format!("bazhen tasks list | tee {made}"), true),
                    (format!("bazhen tasks list $(touch {made})"), true),
                    (format!("bazhen tasks list > {made}"), true),
                    (format!("bazhen tasks list >> {made}"), true),
                    (format!("bazhen tasks list &>{made}"), true),
                    (format!("bazhen tasks list 2>{made} --json"), true),
                    (format!("> {made} bazhen tasks list"), true),
                ] {
                    let asked = asks(&daemon, &model, &agent, &command)?;
                    if asked != expected {
                        wrong.push(format!("{mode:?}: {command} asked: {asked}"));
                    }
                }
            }
            Ok(wrong)
        };
        wrong.extend(shown(&daemon, run()).unwrap());
    }
    assert_eq!(wrong, Vec::<String>::new());
    assert!(!daemon.in_work("made").exists() && !daemon.home.join("made").exists());
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn keeps_its_mode_and_who_it_is_in_a_session_begun_on_its_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let fields = json!({ "permissionMode": "ask", "preset": "reviewer" });
        let launched = launch(&daemon, "begins", fields)?;
        say(&daemon, &model, &launched, "the first words")?;
        daemon.prompt(&launched, "/new")?;
        say(&daemon, &model, &launched, "the second words")?;
        daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        daemon.agent_shows(&launched, "Allow once")?;
        Ok(daemon.in_work("made").exists())
    };
    assert!(!shown(&daemon, run()).unwrap());
    let last = asked(&model, &["the second words", "[[fake:bash:touch made]]"]);
    let is_told = |r: &String| !r.contains("the first words") && r.matches(REVIEWER).count() == 1;
    let told = last.iter().filter(|r| is_told(r)).count();
    assert!(told > 0 && told == last.len(), "{last:?}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_what_it_is_doing_and_what_waits_for_a_person_also_to_a_new_daemon() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "does", json!({ "permissionMode": "ask" }))?;
        let agent = launched.agent_id.as_str();
        let press = |daemon: &Daemon, key: &str| -> Res<()> {
            let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
            view.drive()?;
            view.type_text(key)?;
            view.close();
            Ok(())
        };
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        daemon.prompt(&launched, "[[fake:slow:3000]]")?;
        daemon.doing_becomes(agent, ActivityValue::Working, UP)?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;

        daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        daemon.doing_becomes(agent, ActivityValue::NeedsApproval, UP)?;
        daemon.crash()?;
        daemon.restart()?;
        daemon.doing_becomes(agent, ActivityValue::NeedsApproval, UP)?;
        // Opened once the new daemon has answered the state it was told.
        let waits = || daemon.helpers(agent, &["wait", "once"]);
        wait_within("a request held at the new daemon", UP, || {
            Ok(!waits()?.is_empty())
        })?;
        let held = waits()?;
        daemon.agent_shows(&launched, "Allow once")?;
        press(&daemon, "\r")?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;

        daemon.prompt(&launched, "[[fake:question:Which way?]]")?;
        daemon.doing_becomes(agent, ActivityValue::WaitingInput, UP)?;
        daemon.agent_shows(&launched, "Which way?")?;
        press(&daemon, "\r")?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        Ok((held, waits()?))
    };
    let ran = run();
    let (held, after) = shown(&daemon, ran).unwrap();
    assert_eq!(held, after, "the request the new daemon holds");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn stays_idle_through_a_restart_of_the_daemon() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "rests", json!({}))?;
        let agent = launched.agent_id.as_str();
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        let activity = |daemon: &Daemon| -> Res<_> {
            Ok(daemon.shown_agent(agent)?.activity.ok_or("no activity")?)
        };
        let before = activity(&daemon)?.observed_at;
        daemon.crash()?;
        daemon.restart()?;
        let mut shown = Vec::new();
        wait_within("its own word to the new daemon", UP, || {
            let now = activity(&daemon)?;
            shown.push(now.value);
            Ok(now.source == ActivitySource::Native && now.observed_at != before)
        })?;
        shown.dedup();
        Ok(shown)
    };
    let ran = run();
    assert_eq!(shown(&daemon, ran).unwrap(), vec![ActivityValue::Idle]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_it_left_a_shell_running_once_idle_to_a_new_daemon_too_and_nothing_once_it_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let shell = BackgroundCount {
        running: 1,
        kind: Some(BackgroundKind::Shell),
        jobs: 0,
        next_job_at: None,
    };
    let mut run = || -> Res<()> {
        let until_over = "while [ ! -e over ]; do sleep 0.2; done\n";
        fs::write(daemon.in_work("until-over.sh"), until_over)?;
        let launched = launch(&daemon, "leaves", json!({ "cwd": daemon.work() }))?;
        let agent = launched.agent_id.as_str();
        let becomes = |daemon: &Daemon, what: &str, left: Option<&BackgroundCount>| {
            wait_within(what, UP, || {
                Ok(daemon.shown_agent(agent)?.background.as_ref() == left)
            })
        };
        daemon.prompt(&launched, "[[fake:background:sh until-over.sh]]")?;
        becomes(&daemon, "the shell left running", Some(&shell))?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        daemon.crash()?;
        daemon.restart()?;
        becomes(&daemon, "the shell again", Some(&shell))?;
        fs::write(daemon.in_work("over"), "")?;
        becomes(&daemon, "nothing once it ended", None)
    };
    let ran = run();
    shown(&daemon, ran).unwrap();
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn follows_its_person_to_another_session_on_the_screen_and_comes_back_on_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "goes", json!({}))?;
        let agent = launched.agent_id.as_str();
        say(&daemon, &model, &launched, "the first words")?;
        let session = || -> Res<_> { Ok(daemon.shown_agent(agent)?.external_ref) };
        let first = session()?;
        daemon.prompt(&launched, "/new")?;
        say(&daemon, &model, &launched, "the second words")?;
        wait_within("the agent on the new session", UP, || {
            Ok(session()?.is_some_and(|now| first.as_ref() != Some(&now)))
        })?;
        let second = session()?;
        daemon.doing_becomes(agent, ActivityValue::Idle, UP)?;
        respawn(&daemon, &launched, 0)?;
        say(&daemon, &model, &launched, "the third words")?;
        Ok((second, session()?))
    };
    let (second, after) = shown(&daemon, run()).unwrap();
    assert_eq!(second, after);
    let last = asked(&model, &["the third words"]);
    assert!(
        last.iter()
            .all(|r| r.contains("the second words") && !r.contains("the first words")),
        "{last:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn started_by_an_agent_in_auto_does_unasked_what_its_persons_own_settings_let_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let settings = daemon.home.join(".config/opencode/opencode.json");
    let mut own = model.opencode_settings();
    own["permission"] = json!({ "bash": { "*": "ask", "touch let*": "allow" } });
    fs::write(settings, own.to_string()).unwrap();
    let run = || -> Res<_> {
        let lead = daemon.launch_agent_with(json!({
            "idempotencyKey": "lead", "permissionMode": "auto",
        }))?;
        daemon.agent_running(lead.agent_id.as_str())?;
        // It starts in the home, where the command that asks for it runs.
        let ran = daemon.as_agent(
            lead.agent_id.as_str(),
            &["agents", "launch", "opencode", "--json"],
        )?;
        let launched: LaunchAgentResponse = serde_json::from_str(&ran.stdout)
            .map_err(|e| format!("{e}: {} {}", ran.stdout, ran.stderr))?;
        daemon.agent_running(launched.agent_id.as_str())?;
        daemon.agent_shows(&launched, READY)?;
        daemon.prompt(&launched, "[[fake:bash:touch let-it]]")?;
        wait_within("the command its settings let it", UP, || {
            Ok(daemon.home.join("let-it").exists())
        })?;
        daemon.prompt(&launched, "[[fake:bash:touch asked]]")?;
        daemon.agent_shows(&launched, "Allow once")?;
        let mode = daemon
            .shown_agent(launched.agent_id.as_str())?
            .permission_mode;
        Ok((mode, daemon.home.join("asked").exists()))
    };
    assert_eq!(shown(&daemon, run()).unwrap(), (None, false));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn lists_the_models_of_its_own_settings_starts_on_one_and_says_which_is_not_there() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let models = "/v1/harnesses/opencode/models";
        let listed = daemon.call_within("GET", models, None::<&()>, LISTED)?;
        let listed = (listed.status, listed.text());
        launch(&daemon, "there", json!({ "model": "fake/one" }))?;
        let gone = daemon.launch_agent_with(json!({
            "idempotencyKey": "gone", "harness": "opencode", "model": "fake/none",
        }))?;
        daemon.agent_shows(&gone, "fake/none")?;
        daemon.agent_becomes(gone.agent_id.as_str(), AgentState::Exited)?;
        Ok(listed)
    };
    let (status, listed) = shown(&daemon, run()).unwrap();
    assert_eq!(status, 200, "{listed}");
    let listed: HarnessModelsResponse = serde_json::from_str(&listed).unwrap();
    let ids: Vec<_> = listed.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["fake/one"]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn thinks_as_hard_as_its_launch_named_also_once_it_is_back_and_takes_no_other_word() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let refused = daemon.call_within(
            "POST",
            "/v1/agents",
            Some(&json!({
                "idempotencyKey": "wrong",
                "harness": "opencode",
                "cwd": daemon.work(),
                "model": "fake/one",
                "effort": "bogus",
            })),
            LISTED,
        )?;
        let refused = (refused.status, refused.text());
        let fields = json!({ "model": "fake/one", "effort": "high" });
        let it = launch(&daemon, "high", fields)?;
        let effort = |text: &str| -> Res<Option<String>> {
            say(&daemon, &model, &it, text)?;
            let request = asked(&model, &[text]).pop().unwrap_or_default();
            let request: Value = serde_json::from_str(&request)?;
            let effort = request.get("reasoning_effort").and_then(Value::as_str);
            Ok(effort.map(str::to_owned))
        };
        let first = effort("Say one. [[fake:input:24000]]")?;
        daemon.doing_becomes(it.agent_id.as_str(), ActivityValue::Idle, UP)?;
        respawn(&daemon, &it, 0)?;
        let second = effort("Say two. [[fake:input:12345]]")?;
        measured(&daemon, &it, Some("high"))?;
        Ok((refused, [first, second]))
    };
    let ((status, why), efforts) = shown(&daemon, run()).unwrap();
    assert_eq!(status, 400, "{why}");
    assert!(
        why.contains("opencode's fake/one has no effort bogus: it takes "),
        "{why}"
    );
    assert_eq!(efforts, [(); 2].map(|()| Some("high".to_owned())));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_message_from_the_app_and_from_another_agent_once_idle_or_at_work() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let to = launch(&daemon, "to", json!({}))?;
        let agent = to.agent_id.to_string();
        let idle = daemon.mail(&agent, "idle", "said-while-idle")?;
        let mut times = vec![reads(&model, "said-while-idle")?];
        daemon.message_becomes(&idle, MailboxState::Delivered, UP)?;

        say(&daemon, &model, &to, "[[fake:bash:sleep 4]] a long turn")?;
        let during = daemon.mail(&agent, "during", "said-at-work")?;
        daemon.message_becomes(&during, MailboxState::Delivered, UP)?;
        times.push(reads(&model, "said-at-work")?);
        let turn = asked(&model, &["a long turn"]);
        let in_it = turn.get(1).is_some_and(|r| r.contains("said-at-work"));

        let from = launch(&daemon, "from", json!({}))?;
        let send = format!("[[fake:bash:bazhen agents send {agent} said-by-a-peer]]");
        daemon.prompt(&from, &send)?;
        times.push(reads(&model, "said-by-a-peer")?);

        say(&daemon, &model, &to, "the last words")?;
        let last = asked(&model, &["the last words"]).pop().unwrap_or_default();
        let kept = ["said-while-idle", "said-at-work", "said-by-a-peer"]
            .map(|text| last.matches(text).count());
        Ok((times, in_it, kept))
    };
    let (times, in_it, kept) = shown(&daemon, run()).unwrap();
    assert!(
        in_it,
        "it wasn't read with what the command of that turn printed"
    );
    assert_eq!((times, kept), (vec![1; 3], [1; 3]));
}

/// The model of the settings is the only one that answers here, so a message that went to another
/// is never read.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_on_the_model_of_its_settings_a_message_sent_as_it_starts_and_as_it_comes_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = begin(&daemon, "early", json!({}))?;
        let agent = launched.agent_id.to_string();
        let first = daemon.mail(&agent, "first", "said-at-the-start")?;
        let at_start = reads(&model, "said-at-the-start")?;
        daemon.message_becomes(&first, MailboxState::Delivered, UP)?;
        daemon.agent_shows(&launched, "said-at-the-start")?;

        daemon.signal_agent(&agent, Signal::Sigkill)?;
        daemon.agent_becomes(&agent, AgentState::Exited)?;
        let respawned = json!({ "generation": 0 });
        let status = daemon.agent_verb(&agent, "respawn", "back", respawned)?;
        let back = daemon.mail(&agent, "second", "said-as-it-returns")?;
        let at_return = reads(&model, "said-as-it-returns")?;
        daemon.message_becomes(&back, MailboxState::Delivered, UP)?;
        Ok((status, at_start, at_return))
    };
    assert_eq!(shown(&daemon, run()).unwrap(), (200, 1, 1));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_a_message_sent_once_the_daemon_is_back() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "outlives", json!({}))?;
        daemon.crash()?;
        daemon.restart()?;
        daemon.mail(
            launched.agent_id.as_str(),
            "after",
            "said-after-the-restart",
        )?;
        reads(&model, "said-after-the-restart")
    };
    let ran = run();
    assert_eq!(shown(&daemon, ran).unwrap(), 1);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_a_command_once_for_each_time_the_inbox_allows_it_and_reads_why_it_was_denied() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let line = "echo ran | tee -a log";
    let run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({ "permissionMode": "ask" }))?;
        let log = || fs::read_to_string(daemon.in_work("log")).unwrap_or_default();
        daemon.prompt(&launched, &format!("[[fake:bash:{line}]] first"))?;
        let first = opens(&daemon, line)?;
        let before = log();
        daemon.answer(&first, "allow", "allow")?;
        wait_within("the command allowed", UP, || Ok(!log().is_empty()))?;

        let agent = launched.agent_id.as_str();
        daemon.mail(agent, "again", &format!("[[fake:bash:{line}]] second"))?;
        let second = opens(&daemon, line)?;
        let given = daemon.deny_for(&second, "not a second time")?;
        prints(&model, "not a second time")?;
        let detail = first.detail.ok_or("no detail")?;
        Ok((detail, given, before, log()))
    };
    let (detail, given, before, after) = shown(&daemon, run()).unwrap();
    assert_eq!(
        (detail.command.as_deref(), detail.cut),
        (Some(line), vec![])
    );
    assert_eq!(
        (given, before, after),
        (Some(true), String::new(), "ran\n".to_owned())
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_a_request_answered_on_its_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({ "permissionMode": "ask" }))?;
        daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        let item = opens(&daemon, "touch made")?;
        daemon.agent_shows(&launched, "Allow once")?;
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("\r")?;
        view.close();
        let reason = closes(&daemon, &item)?;
        wait_within("the command allowed", UP, || {
            Ok(daemon.in_work("made").exists())
        })?;
        Ok(reason)
    };
    let closed = shown(&daemon, run()).unwrap();
    assert_eq!(closed, Some(AttentionCloseReason::AnsweredInTui));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn asks_again_what_was_open_as_the_daemon_ended_and_takes_the_answer() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({ "permissionMode": "ask" }))?;
        daemon.prompt(&launched, "[[fake:bash:touch made]]")?;
        opens(&daemon, "touch made")?;
        daemon.crash()?;
        daemon.restart()?;
        let item = opens(&daemon, "touch made")?;
        let unasked = daemon.in_work("made").exists();
        daemon.answer(&item, "allow", "allow")?;
        wait_within("the command allowed", UP, || {
            Ok(daemon.in_work("made").exists())
        })?;
        Ok((unasked, daemon.open_naming("touch made")?.len()))
    };
    let ran = run();
    assert_eq!(shown(&daemon, ran).unwrap(), (false, 0));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn reads_the_humans_words_for_a_question_open_as_the_daemon_ended() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let mut daemon = daemon(&model).unwrap();
    let mut run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({}))?;
        daemon.prompt(&launched, "[[fake:question:Which way?]]")?;
        opens(&daemon, "Which way?")?;
        daemon.crash()?;
        daemon.restart()?;
        let item = opens(&daemon, "Which way?")?;
        let replied = daemon.call(
            "POST",
            &format!("/v1/attention/{}/reply", item.id),
            Some(&json!({ "idempotencyKey": "words", "body": "the way back" })),
        )?;
        let read = prints(&model, "the way back")?;
        let closed = closes(&daemon, &item)?;
        Ok((item.actions, item.summary, replied.status, read, closed))
    };
    let ran = run();
    let (actions, summary, status, read, closed) = shown(&daemon, ran).unwrap();
    assert_eq!((actions, status), (vec![AttentionAction::Reply], 200));
    assert_eq!(summary, "Which way?");
    assert!(read.contains("Which way?"), "{read}");
    assert_eq!(closed, Some(AttentionCloseReason::Replied));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn answers_a_question_with_what_was_picked_and_the_humans_words() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({}))?;
        daemon.prompt(&launched, "[[fake:question:Which way?]]")?;
        let item = opens(&daemon, "Which way?")?;
        let replied = daemon.call(
            "POST",
            &format!("/v1/attention/{}/reply", item.id),
            Some(&json!({
                "idempotencyKey": "pick",
                "body": "No\n\nthe way back",
                "answers": [{ "picks": ["No"], "words": "the way back" }],
            })),
        )?;
        let read = prints(&model, "the way back")?;
        Ok((replied.status, read, closes(&daemon, &item)?))
    };
    let (status, read, closed) = shown(&daemon, run()).unwrap();
    assert_eq!((status, closed), (200, Some(AttentionCloseReason::Replied)));
    // As JSON has the tool's result, its line breaks escaped.
    assert!(read.contains(r"No\n\nthe way back"), "{read}");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn closes_a_question_answered_on_its_screen() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let launched = launch(&daemon, "asks", json!({}))?;
        daemon.prompt(&launched, "[[fake:question:Which way?]]")?;
        let item = opens(&daemon, "Which way?")?;
        daemon.agent_shows(&launched, "Type your own answer")?;
        let view = daemon.view(&terminal(&launched)?, AttachmentMode::Interactive)?;
        view.drive()?;
        view.type_text("\r")?;
        view.close();
        let reason = closes(&daemon, &item)?;
        prints(&model, "Yes")?;
        Ok(reason)
    };
    let closed = shown(&daemon, run()).unwrap();
    assert_eq!(closed, Some(AttentionCloseReason::AnsweredInTui));
}

/// As an update does that puts the newer programs elsewhere.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn starts_agents_and_lists_models_once_its_own_programs_are_gone_and_the_one_there_goes_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let before = launch(&daemon, "before", json!({}))?;
        fs::remove_dir_all(daemon.home.join("target"))?;
        say(&daemon, &model, &before, "said-to-the-one-there")?;
        daemon.mail(before.agent_id.as_str(), "mail", "mailed-to-the-one-there")?;
        reads(&model, "mailed-to-the-one-there")?;
        let after = launch(&daemon, "after", json!({}))?;
        say(&daemon, &model, &after, "said-to-the-new-one")?;
        let models = "/v1/harnesses/opencode/models";
        Ok(daemon
            .call_within("GET", models, None::<&()>, LISTED)?
            .status)
    };
    assert_eq!(shown(&daemon, run()).unwrap(), 200);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn runs_on_the_model_and_effort_config_names_for_opencode() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        daemon.write_config("[harnesses.opencode]\nmodel = \"fake/one\"\neffort = \"high\"\n")?;
        daemon.bazhen(&["config", "apply"])?;
        let it = launch(&daemon, "default", json!({}))?;
        say(&daemon, &model, &it, "Say one.")?;
        let request = asked(&model, &["Say one."]).pop().unwrap_or_default();
        let request: Value = serde_json::from_str(&request)?;
        let effort = request.get("reasoning_effort").and_then(Value::as_str);
        let on = (
            it.model.map(|m| m.to_string()),
            it.effort.map(|e| e.to_string()),
        );
        Ok((on, effort.map(str::to_owned)))
    };
    let (on, effort) = shown(&daemon, run()).unwrap();
    assert_eq!(on, (Some("fake/one".to_owned()), Some("high".to_owned())));
    assert_eq!(effort.as_deref(), Some("high"));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn tells_its_model_of_the_persons_skills_once_there_is_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeChat::start().unwrap();
    let daemon = daemon(&model).unwrap();
    let run = || -> Res<_> {
        let hears = |key: &str| -> Res<bool> {
            let it = launch(&daemon, key, json!({}))?;
            let text = format!("Say {key}.");
            say(&daemon, &model, &it, &text)?;
            Ok(!asked(&model, &[&text, "bazhen:release-note"]).is_empty())
        };
        let before = hears("one")?;
        daemon.write_skill("release-note")?;
        Ok([before, hears("two")?])
    };
    assert_eq!(shown(&daemon, run()).unwrap(), [false, true]);
}
