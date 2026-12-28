//! `bazhen remote mail`: a pipe between its input, its output and the daemon's end of the line to
//! another computer, which ends as either side does.

use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::away::{MAIL_LINE_MAX_BYTES, MailLine};
use serde_json::json;

use crate::support::{Ran, Res, Running, Scene, Serve, Terminal};

const MAIL: &[&str] = &["remote", "mail"];

fn scene(serve: Serve) -> Res<Scene> {
    let s = Scene::new()?;
    s.daemon.events(vec![serve]);
    Ok(s)
}

/// The code of the refusal that is the one line of `ran`, and how it exited.
fn refusal(ran: &Ran) -> Res<(i32, String)> {
    assert_eq!((ran.stdout.lines().count(), ran.stderr.as_str()), (1, ""));
    let json = ran.stdout.trim_end().strip_prefix("bazhen-remote ");
    let line = MailLine::read(json.ok_or("no prefix")?.as_bytes()).map_err(|e| format!("{e:?}"))?;
    let refused = line.refused.ok_or("no refusal")?;
    assert!(!refused.message.contains("{computer}"), "{refused:?}");
    Ok((ran.code, refused.code))
}

/// Whether `run` ends within `within`, its input as it is.
fn ends(run: &mut Running, within: Duration) -> Res<bool> {
    let by = Instant::now() + within;
    while run.still_running()? {
        if Instant::now() >= by {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(true)
}

#[test]
fn remote_mail_carries_each_line_both_ways_unread_with_a_prefix_before_those_it_prints_alone()
-> Res<()> {
    let s = scene(Box::new(|stream| {
        stream.text("not json, \u{e9}")?;
        for said in ["{\"v\":9,\"new\":1}", " any thing "] {
            assert_eq!(stream.hears()?, said);
        }
        stream.text("{\"v\":1}")
    }))?;
    let mut run = s.start_fed(MAIL, &[("SSH_ORIGINAL_COMMAND", "a held key's")])?;
    run.printed("bazhen-remote not json, \u{e9}\n")?;
    run.feed("{\"v\":9,\"new\":1}\n any thing \n")?;
    run.printed("bazhen-remote {\"v\":1}\n")?;
    assert!(run.still_running()?);
    let ran = run.ended()?;
    let printed = "bazhen-remote not json, \u{e9}\nbazhen-remote {\"v\":1}\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (0, printed, "")
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/computers/line"]);
    Ok(())
}

#[test]
fn remote_mail_ends_as_the_daemon_does_and_as_its_input_does_though_nobody_reads_it() -> Res<()> {
    let mut s = scene(Box::new(|stream| stream.text("a")))?;
    let mut run = s.start_fed(MAIL, &[])?;
    run.printed("bazhen-remote a\n")?;
    s.daemon.stop();
    assert!(ends(&mut run, Duration::from_secs(5))?, "with the daemon");

    for left_open in [true, false] {
        // More than a pipe holds, so the command stands in the middle of printing it.
        let s = scene(Box::new(|stream| {
            stream.text("a")?;
            assert_eq!(stream.hears()?, "more");
            for _ in 0..32 {
                stream.text(&"a".repeat(60_000))?;
            }
            Ok(())
        }))?;
        let mut run = s.start_fed(MAIL, &[])?;
        run.printed("bazhen-remote a\n")?;
        if left_open {
            run.leave_unread();
            run.feed("more\n")?;
            thread::sleep(Duration::from_millis(200));
            assert!(run.still_running()?);
            run.close_input();
        } else {
            run.stop_reading()?;
            run.feed("more\n")?;
        }
        let ended = ends(&mut run, Duration::from_secs(5))?;
        assert!(ended, "stdout left open: {left_open}");
    }
    Ok(())
}

#[test]
fn remote_mail_refuses_a_terminal_a_line_too_long_an_agent_and_a_daemon_that_isnt_there() -> Res<()>
{
    let mut s = scene(Box::new(|_| Ok(())))?;
    for which in [Terminal::Stdin, Terminal::Stdout] {
        let ran = s.start_at_terminal(which, MAIL)?.ended()?;
        assert_eq!(refusal(&ran)?, (1, "terminal".to_owned()), "{which:?}");
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());

    let mut run = s.start_fed(MAIL, &[])?;
    // A pipe that is let go of by the refusal may break under what is left.
    let _ = run.feed(&"a".repeat(MAIL_LINE_MAX_BYTES + 1));
    run.printed("refused")?;
    assert_eq!(refusal(&run.ended()?)?, (1, "bad_line".to_owned()));

    let why = json!({ "error": "forbidden", "message": "an agent can't" });
    s.daemon.refuse_events(403, why)?;
    let agent = s.bazhen(MAIL)?;
    assert_eq!(refusal(&agent)?, (1, "not_allowed".to_owned()));
    assert!(agent.stdout.contains("an agent can't"), "{agent:?}");

    s.daemon.stop();
    let none = s.bazhen(MAIL)?;
    assert_eq!(refusal(&none)?, (3, "not_running".to_owned()));
    Ok(())
}
