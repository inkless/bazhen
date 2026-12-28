//! `bazhen remote app`: a greeting, then a pass each time the app asks and each time the daemon
//! gives one, across a daemon that goes away, until the input ends or the app is refused.

use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::daemon;
use bazhen::bazhen_protocol::remote::RemoteLine;
use serde_json::{Value, json};

use crate::support::{Ran, Res, Running, Scene, Serve, Terminal};

const ID: &str = "0123456789abcdef0123456789abcdef";
const DAEMON: &str = "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const GREETING: &str = "bazhen-remote {\"v\":1,\"greeting\":{\"daemonId\":\"host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d\",\"port\":7900,\"version\":\"0.1.0\",\"name\":\"Mac\"}}\n";

fn health(id: &str, port: u16) -> Value {
    json!({
        "status": "ok", "appVersion": "0.1.0", "protocolId": "p", "runtimes": [],
        "page": format!("http://127.0.0.1:{port}"), "daemonId": id, "computerName": "Mac",
    })
}

/// A scene whose daemon says it is `DAEMON` at port 7900, and serves its streams as `serves`.
fn scene(serves: Vec<Serve>) -> Res<Scene> {
    let s = Scene::new()?;
    s.daemon
        .answer::<daemon::HealthResponse>("GET /v1/health", health(DAEMON, 7900))?
        .events(serves);
    Ok(s)
}

fn line(id: &str) -> String {
    format!("{{\"v\":1,\"id\":\"{id}\",\"name\":\"PC\"}}\n")
}

fn pass(n: u32) -> String {
    format!("{{\"pass\":\"p{n}\",\"expiresInMs\":600000}}")
}

fn pass_line(n: u32) -> String {
    format!("bazhen-remote {{\"v\":1,\"pass\":{}}}\n", pass(n))
}

/// A stream that gives the passes `n`, one after each time it is asked, then does `last`.
fn gives(
    n: &[u32],
    last: impl Fn(&crate::support::EventStream) -> Res<()> + Send + 'static,
) -> Serve {
    let n = n.to_vec();
    Box::new(move |stream| {
        for n in n {
            let asked: Value = serde_json::from_str(&stream.hears()?)?;
            assert_eq!(asked, json!({ "id": ID, "name": "PC" }));
            stream.text(&pass(n))?;
        }
        last(stream)
    })
}

fn app(s: &Scene) -> Res<Running> {
    s.start_fed(&["remote", "app"], &[])
}

/// The code of the refusal that is the last line of `ran`, which printed no word on stderr.
fn refusal(ran: &Ran) -> Res<(i32, String)> {
    assert_eq!(ran.stderr, "");
    let last = ran.stdout.lines().last().ok_or("no line")?;
    let json = last.strip_prefix("bazhen-remote ").ok_or("no prefix")?;
    let said: RemoteLine = serde_json::from_str(json)?;
    let refused = said.refused.ok_or("no refusal")?;
    assert_eq!(said.v, 1);
    assert_ne!(refused.message, "");
    Ok((ran.code, refused.code))
}

/// Whether the refusal of `ran` names this computer as `name`, and leaves no name to fill in.
fn names(ran: &Ran, name: &str) -> bool {
    let last = ran.stdout.lines().last().unwrap_or_default();
    last.contains(&format!(" on {name}")) && !last.contains("{computer}")
}

#[test]
fn remote_app_greets_and_ends_with_its_input_having_asked_for_no_pass() -> Res<()> {
    let s = scene(vec![])?;
    let ran = s.bazhen(&["remote", "app"])?;
    assert_eq!(
        ran,
        Ran {
            code: 0,
            stdout: GREETING.to_owned(),
            stderr: String::new()
        }
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/health"]);
    Ok(())
}

#[test]
fn remote_app_hands_on_a_pass_each_time_the_app_asks_and_each_the_daemon_sends_by_itself() -> Res<()>
{
    let s = scene(vec![gives(&[1, 2], |stream| stream.text(&pass(3)))])?;
    let mut run = app(&s)?;
    run.feed(&line(ID))?;
    run.printed(&pass_line(1))?;
    run.feed(&line(ID))?;
    run.printed(&pass_line(3))?;
    assert!(run.still_running()?);
    let ran = run.ended()?;
    let printed = format!("{GREETING}{}{}{}", pass_line(1), pass_line(2), pass_line(3));
    assert_eq!(
        (ran.code, ran.stdout, ran.stderr),
        (0, printed, String::new())
    );
    Ok(())
}

#[test]
fn remote_app_gives_a_new_pass_once_a_daemon_that_went_away_is_back_saying_nothing_meanwhile()
-> Res<()> {
    let mut s = scene(vec![gives(&[1], |_| Ok(()))])?;
    let mut run = app(&s)?;
    run.feed(&line(ID))?;
    run.printed(&pass_line(1))?;
    s.daemon.stop();
    // Asked while the daemon is away, which the one that comes back answers once.
    run.feed(&line(ID))?;
    s.daemon_back(|d| {
        d.answer::<daemon::HealthResponse>("GET /v1/health", health(DAEMON, 7900))?
            .events(vec![gives(&[2], |_| Ok(()))]);
        Ok(())
    })?;
    run.printed(&pass_line(2))?;
    let ran = run.ended()?;
    let printed = format!("{GREETING}{}{}", pass_line(1), pass_line(2));
    assert_eq!(
        (ran.code, ran.stdout, ran.stderr),
        (0, printed, String::new())
    );
    Ok(())
}

#[test]
fn remote_app_waits_out_a_busy_daemon_with_a_pause_between_tries_however_often_it_is_asked()
-> Res<()> {
    let s = scene(vec![gives(&[1], |_| Ok(()))])?;
    s.daemon
        .answer_unless_busy::<daemon::HealthResponse>(
            "GET /v1/health",
            |n| n == 1,
            health(DAEMON, 7900),
        )?
        .busy_at_the_next_stream()?;
    let mut run = app(&s)?;
    let started = Instant::now();
    run.feed(&line(ID).repeat(100))?;
    run.printed(&pass_line(1))?;
    // Half a second after the health that was refused, and one after the stream that was.
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(1500), "{waited:?}");
    let ran = run.ended()?;
    assert_eq!((ran.code, ran.stderr), (0, String::new()));
    Ok(())
}

#[test]
fn remote_app_tries_a_busy_daemon_three_times_for_its_greeting_then_says_so() -> Res<()> {
    let s = Scene::new()?;
    let tried = |busy: fn(usize) -> bool| -> Res<Ran> {
        s.daemon.answer_unless_busy::<daemon::HealthResponse>(
            "GET /v1/health",
            busy,
            health(DAEMON, 7900),
        )?;
        s.bazhen(&["remote", "app"])
    };
    let greeted = tried(|n| n < 2)?;
    assert_eq!((greeted.code, greeted.stdout.as_str()), (0, GREETING));
    assert_eq!(s.daemon.routes(), ["GET /v1/health"; 3]);
    let refused = tried(|_| true)?;
    assert_eq!(refusal(&refused)?, (1, "failed".to_owned()));
    assert!(refused.stdout.contains("Bazhen is too busy"), "{refused:?}");
    assert_eq!(s.daemon.routes(), ["GET /v1/health"; 6]);
    Ok(())
}

#[test]
fn remote_app_refuses_to_go_on_with_another_daemon_or_one_at_another_port() -> Res<()> {
    let other = "host_0190c3b2a1d47a3b8c1d2e3f4a5b6c7e";
    for now in [health(other, 7900), health(DAEMON, 7901)] {
        let s = Scene::new()?;
        s.daemon.answer_each::<daemon::HealthResponse>(
            "GET /v1/health",
            vec![health(DAEMON, 7900), now],
        )?;
        let mut run = app(&s)?;
        run.feed(&line(ID))?;
        run.printed("refused")?;
        assert_eq!(refusal(&run.ended()?)?, (1, "changed".to_owned()));
    }
    Ok(())
}

/// What a daemon of version `v` answers.
fn of_version(v: u32) -> Value {
    json!({
        "status": "ok", "appVersion": "0.1.0", "protocolId": "p", "v": v, "runtimes": [],
        "page": "http://127.0.0.1:7900", "daemonId": DAEMON, "computerName": "Mac",
    })
}

#[test]
fn remote_app_calls_for_another_connection_once_the_daemon_is_back_in_another_version() -> Res<()> {
    // It gives a pass to whoever asks, so only its version ends the command.
    let s = scene(vec![gives(&[1], |_| Ok(()))])?;
    s.daemon.answer_each::<daemon::HealthResponse>(
        "GET /v1/health",
        vec![of_version(1), of_version(2)],
    )?;
    let mut run = app(&s)?;
    run.feed(&line(ID))?;
    run.printed_lines(2)?;
    let ran = run.ended()?;
    assert!(!ran.stdout.contains("\"pass\""), "{ran:?}");
    assert_eq!(refusal(&ran)?, (1, "changed".to_owned()));
    Ok(())
}

#[test]
fn remote_app_greets_for_a_daemon_one_version_newer_and_refuses_for_one_two_newer() -> Res<()> {
    let ran = |v: u32| -> Res<Ran> {
        let s = Scene::new()?;
        s.daemon
            .answer::<daemon::HealthResponse>("GET /v1/health", of_version(v))?;
        s.bazhen(&["remote", "app"])
    };
    assert_eq!(ran(2)?.stdout, GREETING);
    let refused = ran(3)?;
    assert_eq!(refusal(&refused)?, (1, "failed".to_owned()));
    assert!(
        refused
            .stdout
            .contains("is older than the Bazhen that runs there")
    );
    Ok(())
}

#[test]
fn remote_app_says_the_device_was_removed_once_the_daemon_closes_it_out() -> Res<()> {
    let s = scene(vec![gives(&[1], |stream| stream.ends_with(1008))])?;
    let mut run = app(&s)?;
    run.feed(&line(ID))?;
    run.printed("refused")?;
    let ran = run.ended()?;
    assert_eq!(refusal(&ran)?, (1, "revoked".to_owned()));
    // As the greeting does.
    assert!(names(&ran, "Mac"), "{ran:?}");
    Ok(())
}

#[test]
fn remote_app_says_why_an_agent_gets_no_pass_in_the_daemons_words() -> Res<()> {
    let s = scene(vec![])?;
    let said = json!({ "error": "forbidden", "message": "an agent can't open a stream" });
    s.daemon.refuse_events(403, said)?;
    let mut run = app(&s)?;
    run.feed(&line(ID))?;
    run.printed("an agent can't open a stream")?;
    assert_eq!(refusal(&run.ended()?)?, (1, "not_allowed".to_owned()));
    Ok(())
}

#[test]
fn remote_app_refuses_a_line_of_another_version_or_app_and_one_it_cant_read() -> Res<()> {
    let newer = "{\"v\":3,\"who\":\"me\"}\n".to_owned();
    let other = line(ID) + &line("fedcba9876543210fedcba9876543210");
    // With no end of line, and more than one may hold.
    let endless = "x".repeat(5000);
    for (said, code) in [
        (newer, "version"),
        (other, "bad_line"),
        (endless, "bad_line"),
    ] {
        let s = scene(vec![gives(&[1], |_| Ok(()))])?;
        let mut run = app(&s)?;
        run.feed(&said)?;
        run.printed("refused")?;
        assert_eq!(refusal(&run.ended()?)?, (1, code.to_owned()), "{said}");
    }
    Ok(())
}

#[test]
fn remote_app_gives_no_greeting_in_a_terminal_where_a_pass_would_stay_on_the_screen() -> Res<()> {
    for which in [Terminal::Stdin, Terminal::Stdout] {
        let s = scene(vec![])?;
        let ran = s.start_at_terminal(which, &["remote", "app"])?.ended()?;
        assert_eq!(
            (ran.stdout.lines().count(), refusal(&ran)?),
            (1, (1, "terminal".to_owned())),
            "{which:?}"
        );
        assert_eq!(s.daemon.routes(), Vec::<String>::new());
    }
    Ok(())
}

#[test]
fn remote_app_gives_no_greeting_to_a_held_key_or_where_no_daemon_runs() -> Res<()> {
    let mut s = scene(vec![])?;
    let held = s.bazhen_with(
        &["remote", "app"],
        &[("SSH_ORIGINAL_COMMAND", "bazhen remote app")],
    )?;
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    s.daemon.stop();
    let none = s.bazhen(&["remote", "app"])?;
    assert_eq!(
        [
            (held.stdout.lines().count(), refusal(&held)?),
            (none.stdout.lines().count(), refusal(&none)?)
        ],
        [
            (1, (1, "held_key".to_owned())),
            (1, (3, "not_running".to_owned()))
        ]
    );
    // With no daemon to say what the person calls it.
    let host = rustix::system::uname();
    let host = host.nodename().to_str()?;
    assert!(
        names(&held, host) && names(&none, host),
        "{held:?} {none:?}"
    );
    Ok(())
}
