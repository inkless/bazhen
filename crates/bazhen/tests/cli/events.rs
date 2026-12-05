//! `bazhen events follow`: each event a line from the state's cursor, on through dropped streams,
//! resets and a daemon that goes away, until no one reads what it prints.

use std::thread;
use std::time::Duration;

use bazhen::bazhen_protocol::{agents, events};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, snapshot};
use crate::support::{FakeDaemon, Ran, Res, Running, Scene, Serve};

const SH1: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c71";
const AT: &str = "2026-11-16T12:00:00.000Z";

fn event(id: u64, kind: &str, entity: &str) -> Value {
    json!({
        "id": id, "ts": AT, "type": kind, "entityType": kind.split('.').next(), "entityId": entity,
        "actor": "daemon", "causationId": null, "correlationId": null, "payload": {},
    })
}

fn running(id: u64) -> Value {
    event(id, "agent.running", AGENT)
}

fn line(id: u64, kind: &str, entity: &str) -> String {
    let of = kind.split('.').next().unwrap_or_default();
    format!("{id} {AT} {kind} {of} {entity} daemon\n")
}

fn running_line(id: u64) -> String {
    line(id, "agent.running", AGENT)
}

fn cursor(epoch: &str, event_id: u64) -> Value {
    snapshot(json!({ "epoch": epoch, "eventId": event_id }))
}

/// The daemon's state: `held` in turn, one a read, the last kept once they run out.
fn states(s: &Scene, held: Vec<Value>) -> Res<()> {
    s.daemon
        .answer_each::<agents::StateSnapshot>("GET /v1/state", held)?;
    Ok(())
}

/// A stream sent `events`, then left open.
fn sends(events: Vec<Value>) -> Serve {
    Box::new(move |stream| {
        for event in events {
            stream.send(json!({ "type": "event", "event": event }))?;
        }
        Ok(())
    })
}

/// A stream reset for `reason`, then ended.
fn resets(reason: &str) -> Serve {
    let frame = json!({ "type": "reset", "reason": reason });
    Box::new(move |stream| {
        stream.send(frame)?;
        stream.end()
    })
}

/// Ends a follow as `head` does, once it has opened its `nth` stream: stops reading, and the next
/// event, sent on that stream, finds no one to print to.
fn stop_reading(run: &mut Running, daemon: &FakeDaemon, nth: usize) -> Res<Ran> {
    daemon.until(&format!("stream {nth}"), |d| d.opened().len() >= nth)?;
    run.stop_reading()?;
    let opened = daemon.opened();
    let [.., last] = opened.as_slice() else {
        return Err("no stream open".into());
    };
    if opened.len() != nth {
        return Err(format!("{} streams opened, not {nth}", opened.len()).into());
    }
    last.send(json!({ "type": "event", "event": running(99) }))?;
    run.ended()
}

fn streams(daemon: &FakeDaemon) -> Vec<String> {
    daemon
        .routes()
        .into_iter()
        .filter(|r| r.starts_with("GET /v1/events"))
        .collect()
}

fn printed(stdout: String, stderr: &str) -> Ran {
    Ran {
        code: 0,
        stdout,
        stderr: stderr.into(),
    }
}

#[test]
fn prints_each_event_a_line_from_the_states_cursor_and_ends_once_no_one_reads() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e1", 7)])?;
    s.daemon.events(vec![sends(vec![
        running(8),
        event(9, "terminal.renamed", SH1),
    ])]);
    let mut run = s.start(&["events", "follow"])?;
    let renamed = line(9, "terminal.renamed", SH1);
    run.printed(&renamed)?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 1)?,
        printed(running_line(8) + &renamed, "")
    );
    assert_eq!(streams(&s.daemon), ["GET /v1/events?epoch=e1&after=7"]);
    Ok(())
}

#[test]
fn prints_each_event_as_the_daemon_sent_it_with_json_and_follows_from_after() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e1", 7)])?;
    let mut sent = running(3);
    sent["payload"] = json!({ "name": "x" });
    sent["causationId"] = json!(2);
    sent["correlationId"] = json!("c");
    let as_sent = serde_json::to_string(&serde_json::from_value::<events::Event>(sent.clone())?)?;
    s.daemon.events(vec![sends(vec![sent])]);
    let mut run = s.start(&["events", "follow", "--json", "--after", "2"])?;
    run.printed("\n")?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 1)?,
        printed(format!("{as_sent}\n"), "")
    );
    assert_eq!(streams(&s.daemon), ["GET /v1/events?epoch=e1&after=2"]);
    Ok(())
}

#[test]
fn says_events_were_missed_after_a_reset_and_follows_on_from_the_state_read_again() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e1", 7), cursor("e2", 20)])?;
    s.daemon
        .events(vec![resets("foreign"), sends(vec![running(21)])]);
    let mut run = s.start(&["events", "follow"])?;
    run.printed(&running_line(21))?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 2)?,
        printed(
            running_line(21),
            "events were missed (foreign); following on from the daemon's state now\n"
        )
    );
    assert_eq!(
        streams(&s.daemon),
        [
            "GET /v1/events?epoch=e1&after=7",
            "GET /v1/events?epoch=e2&after=20"
        ]
    );
    Ok(())
}

#[test]
fn prints_a_reset_as_a_line_of_its_own_with_json() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e", 1), cursor("e", 30)])?;
    s.daemon.events(vec![resets("stale")]);
    let mut run = s.start(&["events", "follow", "--json"])?;
    run.printed("\n")?;
    let ran = stop_reading(&mut run, &s.daemon, 2)?;
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    assert!(
        ran.stdout
            .starts_with("{\"type\":\"reset\",\"reason\":\"stale\"}\n"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn opens_a_dropped_stream_again_after_the_last_event_it_printed() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e1", 7)])?;
    let drops: Serve = Box::new(|stream| {
        stream.send(json!({ "type": "event", "event": running(8) }))?;
        stream.end()
    });
    s.daemon.events(vec![drops, sends(vec![running(9)])]);
    let mut run = s.start(&["events", "follow"])?;
    run.printed(&running_line(9))?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 2)?,
        printed(running_line(8) + &running_line(9), "")
    );
    assert_eq!(
        streams(&s.daemon),
        [
            "GET /v1/events?epoch=e1&after=7",
            "GET /v1/events?epoch=e1&after=8"
        ]
    );
    Ok(())
}

#[test]
fn says_once_that_the_daemon_went_away_and_follows_on_once_it_is_back() -> Res<()> {
    let mut s = Scene::new()?;
    states(&s, vec![cursor("e1", 7)])?;
    s.daemon.events(vec![sends(vec![])]);
    let mut run = s.start(&["events", "follow"])?;
    s.daemon.until("a stream", |d| !d.opened().is_empty())?;
    s.daemon.stop();
    run.printed("trying again")?;
    // Past the retries at 0.5 s and 1 s after it, to show it is still said only once.
    thread::sleep(Duration::from_secs(2));
    s.daemon_back(|d| {
        d.events(vec![sends(vec![running(8)])]);
        Ok(())
    })?;
    run.printed(&running_line(8))?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 1)?,
        printed(
            running_line(8),
            "the daemon isn't answering; trying again\n"
        )
    );
    assert_eq!(s.daemon.routes(), ["GET /v1/events?epoch=e1&after=7"]);
    Ok(())
}

#[test]
fn prints_the_events_that_came_in_the_same_write_as_the_streams_answer() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e1", 7)])?;
    s.daemon.events_with_the_answer(vec![
        json!({ "type": "event", "event": running(8) }).to_string(),
    ]);
    let mut run = s.start(&["events", "follow"])?;
    run.printed(&running_line(8))?;
    assert_eq!(
        stop_reading(&mut run, &s.daemon, 1)?,
        printed(running_line(8), "")
    );
    Ok(())
}

#[test]
fn prints_the_events_before_a_frame_it_cant_read_then_says_it_cant_read_it() -> Res<()> {
    let s = Scene::new()?;
    states(&s, vec![cursor("e", 1)])?;
    s.daemon.events_with_the_answer(vec![
        json!({ "type": "event", "event": running(8) }).to_string(),
        json!({ "type": "hello" }).to_string(),
    ]);
    let ran = s.bazhen(&["events", "follow"])?;
    assert_eq!((ran.code, ran.stdout), (1, running_line(8)));
    assert!(
        ran.stderr
            .starts_with("the daemon sent an event this build can't read:"),
        "{}",
        ran.stderr
    );
    Ok(())
}

#[test]
fn prints_the_daemons_refusal_of_the_stream_or_that_no_daemon_answers() -> Res<()> {
    let mut s = Scene::new()?;
    states(&s, vec![cursor("e", 1)])?;
    s.daemon.refuse_events(
        403,
        json!({ "error": "forbidden", "message": "agents can't follow events" }),
    )?;
    let refused = s.bazhen(&["events", "follow"])?;
    s.daemon.stop();
    let none = s.bazhen(&["events", "follow"])?;
    assert_eq!(
        refused,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: "agents can't follow events\n".into()
        }
    );
    assert_eq!(
        none,
        Ran {
            code: 3,
            stdout: String::new(),
            stderr: "bazhen is not running; start it with `bazhen start`\n".into()
        }
    );
    Ok(())
}

#[test]
fn refuses_no_follow_an_after_not_an_id_and_anothers_option_sending_nothing() -> Res<()> {
    let s = Scene::new()?;
    let refused: &[(&[&str], &str)] = &[
        (&["events"], "events needs a verb"),
        (
            &["events", "follow", "--after", "x"],
            "--after is an event's id, not x",
        ),
        (
            &["events", "follow", "--all"],
            "events follow takes no --all",
        ),
        (&["events", "follow", "now"], "events follow takes no now"),
    ];
    for (argv, says) in refused {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (2, Some(*says)),
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
