//! A Codex agent on a holder: its TUI titled with the thread Bazhen bound it to, and the agent
//! following its TUI to each new thread, while the daemon runs and while it was down.

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, shows_thread, terminal, wait_within};

/// The thread the daemon has the agent bound to.
fn bound(daemon: &Daemon, launched: &LaunchAgentResponse) -> Res<String> {
    daemon
        .shown_agent(launched.agent_id.as_str())?
        .external_ref
        .map(|r| r.id)
        .ok_or_else(|| "no thread bound".into())
}

/// Waits until the agent is bound to a thread other than `before`, which its TUI's title names:
/// that thread.
fn follows_to_another(
    daemon: &Daemon,
    launched: &LaunchAgentResponse,
    before: &str,
) -> Res<String> {
    let terminal = terminal(launched)?;
    let mut now = String::new();
    let mut title = String::new();
    wait_within("the agent bound to the TUI's new thread", UP, || {
        now = bound(daemon, launched)?;
        title = daemon.title(&terminal)?;
        Ok(now != before && shows_thread(&title, &now))
    })
    .map_err(|e| {
        let screen = daemon
            .screen(&terminal)
            .unwrap_or_else(|read| format!("unread: {read}"));
        let shown = daemon.shown_agent(launched.agent_id.as_str()).map_or_else(
            |read| format!("unread: {read}"),
            |agent| {
                let detail = agent.activity.and_then(|a| a.detail);
                format!("{:?}, its activity's detail {detail:?}", agent.state)
            },
        );
        format!("{e}: bound to {now}, {shown}, titled {title:?} and showing:\n{screen}")
    })?;
    Ok(now)
}

/// Waits until the model is asked with `body`: whether that request names `now` and whether it
/// names `before`. Codex keys each request's prompt cache by its thread, so the request names the
/// thread the mail carrying `body` went to.
fn asked_with(model: &FakeResponses, body: &str, (now, before): (&str, &str)) -> Res<(bool, bool)> {
    let mut carrying = None;
    wait_within(&format!("the model asked with {body:?}"), UP, || {
        carrying = model.requests().into_iter().find(|r| r.contains(body));
        Ok(carrying.is_some())
    })?;
    let carrying = carrying.unwrap_or_default();
    Ok((carrying.contains(now), carrying.contains(before)))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn titles_its_terminal_with_its_thread_and_follows_its_tui_to_the_one_a_new_starts_with_mail() {
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let daemon = Daemon::codex_on(&model, "").unwrap();
    let run = || -> Res<_> {
        let launched = daemon.launch_codex("codex-on-holder", None)?;
        let terminal = terminal(&launched)?;
        let open = daemon.terminal_open(&terminal)?;
        let first = bound(&daemon, &launched)?;
        wait_within("the TUI titled with its thread", UP, || {
            Ok(shows_thread(&daemon.title(&terminal)?, &first))
        })?;
        daemon.prompt(&launched, "/new")?;
        daemon.on_another_thread(&terminal, &first)?;
        daemon.prompt(&launched, "hello from the new thread")?;
        let now = follows_to_another(&daemon, &launched, &first)?;
        let body = "mail for the new thread";
        daemon.mail(launched.agent_id.as_str(), "mail-after-new", body)?;
        let mail = asked_with(&model, body, (&now, &first))?;
        Ok((open, mail))
    };
    assert_eq!(
        daemon.explained(run()).unwrap(),
        (true, (true, false)),
        "on a holder, titled with its thread; then bound to the thread /new started, which its \
         mail goes to"
    );
}

// The new thread's first prompt waits until the daemon is back: a /new thread is listed only
// once that prompt saves it, and its announcement went out while the daemon was down, so the
// daemon starts on a title naming a thread it can't find yet, every run.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn binds_it_once_the_daemon_is_back_to_the_thread_its_tui_went_to_meanwhile_holding_mail_till_then()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let model = FakeResponses::start().unwrap();
    let mut daemon = Daemon::codex_on(&model, "").unwrap();
    let run = |daemon: &mut Daemon| -> Res<_> {
        let launched = daemon.launch_codex("codex-on-holder", None)?;
        let terminal = terminal(&launched)?;
        let before = bound(daemon, &launched)?;
        wait_within("the TUI titled with its thread", UP, || {
            Ok(shows_thread(&daemon.title(&terminal)?, &before))
        })?;
        daemon.crash()?;
        daemon.prompt_on_holder(&terminal, "/new")?;
        daemon.on_another_thread(&terminal, &before)?;
        daemon.restart()?;
        let body = "mail sent as the daemon came back";
        daemon.mail(launched.agent_id.as_str(), "mail-after-restart", body)?;
        daemon.prompt(
            &launched,
            "hello from the thread made while the daemon was down",
        )?;
        let now = follows_to_another(daemon, &launched, &before)?;
        asked_with(&model, body, (&now, &before))
    };
    let result = run(&mut daemon);
    assert_eq!(
        daemon.explained(result).unwrap(),
        (true, false),
        "bound to the thread its TUI went to while the daemon was down, which the mail held till \
         then goes to"
    );
}
