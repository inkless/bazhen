//! An agent's messages to an agent of another computer, by the commands it runs, on a real daemon:
//! the test is the other computer, at the end of `bazhen remote mail`.

use std::thread;

use bazhen_protocol::away::AwayStands;

use crate::support::{Daemon, Mac, Ran, Res, wait_until};

/// An agent here that does nothing by itself.
fn sender(daemon: &Daemon) -> Res<String> {
    Ok(daemon.program(&["sh", "-c", "exec sleep 600"])?.0)
}

/// A line to mac, once the daemon knows who is open there.
fn mac(daemon: &Daemon, agent: &str) -> Res<Mac> {
    let mac = Mac::dials(daemon)?;
    wait_until("bob among the agents on mac", || {
        let ran = daemon.as_agent(agent, &["agents", "--on", "mac"])?;
        Ok(ran.stdout.starts_with("bob  agent_"))
    })?;
    Ok(mac)
}

/// What `run` printed, its exit code first and the message's id written as `msg`.
fn said(ran: &Ran) -> (Option<i32>, String) {
    let all = format!("{}{}", ran.stdout, ran.stderr);
    let words = all.split_inclusive([' ', '\n', ':']).map(|word| {
        if word.starts_with("msg_") {
            let end = word.chars().last().unwrap_or(' ');
            format!("msg{end}")
        } else {
            word.to_owned()
        }
    });
    (ran.code, words.collect())
}

/// Runs `bazhen agents send bob --on mac <more>` as `agent`, while `far` is what mac does.
fn while_mac(
    daemon: &Daemon,
    agent: &str,
    more: &[&str],
    far: impl FnOnce() -> Res<()>,
) -> Res<(Option<i32>, String)> {
    let args = [&["agents", "send", "bob", "--on", "mac"][..], more].concat();
    thread::scope(|scope| {
        let ran = scope.spawn(|| daemon.as_agent(agent, &args));
        far()?;
        let ran = ran.join().map_err(|_| "the command's thread panicked")??;
        Ok(said(&ran))
    })
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_is_told_where_its_message_to_another_computer_is_or_why_it_can_t_go() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<_> {
        let agent = sender(&daemon)?;
        let mut mac = mac(&daemon, &agent)?;
        let as_agent = |args: &[&str]| {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(said(&daemon.as_agent(&agent, args)?))
        };
        let listed = daemon.as_agent(&agent, &["agents"])?.stdout;
        let last = listed.lines().last().unwrap_or_default().to_owned();
        let refused = [
            as_agent(&["agents", "send", "bob", "hi"])?,
            as_agent(&["agents", "send", "bo", "--on", "mac", "hi"])?,
            as_agent(&["agents", "send", "bob", "--on", "dev", "hi"])?,
            as_agent(&["agents", "wait", "bob", "idle", "--on", "mac"])?,
        ];
        let arrived = while_mac(&daemon, &agent, &["hi"], || {
            let (id, _) = mac.message()?;
            mac.takes(&id)
        })?;
        let mut unanswered = None;
        let on_its_way = while_mac(&daemon, &agent, &["hi"], || {
            unanswered = Some(mac.message()?.0);
            Ok(())
        })?;
        mac.takes(&unanswered.ok_or("no message")?)?;
        let read = while_mac(&daemon, &agent, &["hi", "--wait"], || {
            let (id, _) = mac.message()?;
            mac.takes(&id)?;
            mac.moves(&id, AwayStands::Read)
        })?;
        let untaken = while_mac(&daemon, &agent, &["hi", "--wait"], || {
            let (id, _) = mac.message()?;
            mac.refuses(&id)
        })?;
        let hung_up = mac.hangs_up()?;
        wait_until("mac to be known as away", || {
            let listed = daemon.as_agent(&agent, &["agents"])?.stdout;
            Ok(listed.ends_with("Other computers: mac (not connected).\n"))
        })?;
        let away = [
            as_agent(&["agents", "send", "bob", "--on", "mac", "later"])?,
            as_agent(&["agents", "--on", "mac"])?,
        ];
        let mac = Mac::dials(&daemon)?;
        let later = mac.message()?.1;
        Ok((
            last, refused, arrived, on_its_way, read, untaken, hung_up, away, later,
        ))
    };
    let (last, refused, arrived, on_its_way, read, untaken, hung_up, away, later) =
        daemon.explained(run()).unwrap();
    let words = |code, words: &str| (Some(code), format!("{words}\n"));
    assert_eq!(
        last,
        "Other computers: mac (connected). bazhen agents --on mac names the agents there."
    );
    assert_eq!(
        refused,
        [
            words(1, "no agent bob here. There is one on mac: add --on mac"),
            words(1, "mac has no open agent bo. Open there: bob"),
            words(1, "no computer dev. Known: mac"),
            words(
                2,
                "--on is for agents send and agents list: only messages go to another computer. \
                 Ask an agent there to do the rest, or open that computer in Bazhen's desktop app"
            ),
        ]
    );
    assert_eq!(arrived, words(0, "msg is with bob on mac"));
    assert_eq!(on_its_way, words(0, "msg is on its way to mac"));
    let waited = "sent msg to bob on mac\nwaiting up to 60 s";
    assert_eq!(
        [read, untaken],
        [
            words(0, &format!("msg was read by bob on mac\n{waited}")),
            words(
                4,
                &format!("msg wasn't taken: bob on mac is closed\n{waited}")
            ),
        ]
    );
    assert_eq!(hung_up, Some(0));
    assert_eq!(
        away,
        [
            words(
                0,
                "msg waits here: mac can't be reached. It goes by itself once it can."
            ),
            words(1, "mac can't be reached, so who is open there isn't known"),
        ]
    );
    assert_eq!(later, "later");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_agent_that_waits_for_a_reply_gets_it_over_a_line_cut_meanwhile_and_not_an_older_one() {
    bazhen_test_signal::require_sandbox().unwrap();
    let daemon = Daemon::start().unwrap();
    let run = || -> Res<_> {
        let agent = sender(&daemon)?;
        let mut first = mac(&daemon, &agent)?;
        let mut older = None;
        while_mac(&daemon, &agent, &["older"], || {
            let (id, _) = first.message()?;
            first.takes(&id)?;
            older = Some(id);
            Ok(())
        })?;
        let older = older.ok_or("no older message")?;
        let args = ["agents", "send", "bob", "--on", "mac", "asked", "--reply"];
        let (ran, early) = thread::scope(|scope| -> Res<_> {
            let waiting = scope.spawn(|| daemon.as_agent(&agent, &args));
            let (asked, _) = first.message()?;
            first.takes(&asked)?;
            let answer = |n: u8| format!("msg_019000000000700080000000000000{n:02}");
            first.sends(&answer(1), &agent, "to the older", &older)?;
            first.hangs_up()?;
            let mut again = mac(&daemon, &agent)?;
            let early = waiting.is_finished();
            again.sends(&answer(2), &agent, "to the asked", &asked)?;
            let ran = waiting
                .join()
                .map_err(|_| "the command's thread panicked")??;
            Ok((ran, early))
        })?;
        let reply = ran.stdout.trim_end().rsplit(' ').next().unwrap_or_default();
        let text: Option<String> =
            daemon.store_row("SELECT words FROM mailbox WHERE id = ?", reply)?;
        Ok((ran, early, text))
    };
    let (ran, early, text) = daemon.explained(run()).unwrap();
    assert!(!early, "it ended before the answer: {ran:?}");
    assert_eq!(text.as_deref(), Some("to the asked"), "{ran:?}");
    assert_eq!(ran.code, Some(0));
    assert!(
        ran.stdout.starts_with("bob on mac replied: msg_"),
        "{ran:?}"
    );
}
