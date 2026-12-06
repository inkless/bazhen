//! A Codex agent on a holder: its TUI titled with the thread Bazhen bound it to, and the agent
//! following its TUI to each new thread, while the daemon runs and while it was down.

use bazhen_protocol::agents::LaunchAgentResponse;
use bazhen_testkit::fake_responses::FakeResponses;

use crate::support::{Daemon, Res, UP, shows_thread, terminal, wait_within};

/// Whether `title` names a thread, as the TUI sets it: an id's first characters, perhaps cut
/// with an ellipsis.
fn names_a_thread(title: &str) -> bool {
    let id = title
        .strip_suffix("...")
        .or_else(|| title.strip_suffix('…'))
        .unwrap_or(title);
    let (head, rest) = id.split_at_checked(8).unwrap_or_default();
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    head.len() == 8
        && head.bytes().all(hex)
        && rest.starts_with('-')
        && (21..=28).contains(&rest.len())
        && rest.bytes().all(|b| b == b'-' || hex(b))
}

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
    wait_within("the agent bound to the TUI's new thread", UP, || {
        now = bound(daemon, launched)?;
        Ok(now != before && shows_thread(&daemon.title(&terminal)?, &now))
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
        wait_within("the TUI on a new thread", UP, || {
            let title = daemon.title(&terminal)?;
            Ok(names_a_thread(&title) && !shows_thread(&title, &first))
        })?;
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
        wait_within("the TUI titled with a new thread", UP, || {
            let title = daemon.title(&terminal)?;
            Ok(names_a_thread(&title) && !shows_thread(&title, &before))
        })?;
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
