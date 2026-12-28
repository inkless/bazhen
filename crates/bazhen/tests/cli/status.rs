//! `bazhen status` and `bazhen stop`: which daemon answers, of which build, and a stop that says
//! the daemon stopped only once it no longer answers and has let go of its start-up lock.

use std::thread;
use std::time::{Duration, Instant};

use bazhen::bazhen_protocol::{agents, daemon};
use serde_json::json;

use crate::support::fixtures::{
    AGENT, ANOTHER_BUILD, OTHER, THIRD, agent, health, short_id, snapshot,
};
use crate::support::{FakeDaemon, Ran, Res, Running, Scene, hold_lock};

const STOPPED: &str = "bazhen stopped; agents keep running\n";
const STOP: &str = "POST /v1/daemon/stop";
const HEALTH: &str = "GET /v1/health";

/// `/v1/health` as a daemon from before protocol ids answered it.
fn older_health() -> String {
    json!({
        "status": "ok", "appVersion": "0.1.0", "protocolVersion": "1.55", "schemaVersion": 30,
        "runtime": { "kind": "tmux", "state": "healthy", "version": "3.4" },
    })
    .to_string()
}

fn ok(stdout: &str) -> Ran {
    Ran {
        code: 0,
        stdout: stdout.into(),
        stderr: String::new(),
    }
}

/// A daemon that answers its health, and takes a stop.
fn stoppable(d: &FakeDaemon) -> Res<()> {
    d.answer::<daemon::HealthResponse>(HEALTH, health(json!({})))?;
    d.answer::<daemon::StopResponse>(STOP, json!({}))?;
    Ok(())
}

/// Runs `bazhen stop`, and stops the daemon `after` it was told to, as a daemon winding down.
fn stop_after(s: &mut Scene, after: Duration) -> Res<Running> {
    let mut run = s.start(&["stop"])?;
    s.daemon.until("a stop", |d| !d.calls(STOP).is_empty())?;
    thread::sleep(after);
    assert!(
        run.still_running()?,
        "bazhen stop ended while the daemon still answered"
    );
    s.daemon.stop();
    Ok(run)
}

#[test]
fn status_says_the_daemons_version_its_page_each_runtime_and_its_agents_counted_by_state() -> Res<()>
{
    let ours = short_id();
    let s = Scene::new()?;
    s.daemon.answer::<daemon::HealthResponse>(
        HEALTH,
        health(
            json!({ "page": "http://127.0.0.1:7910", "runtimes": [{ "kind": "holder", "state": "not-running", "version": null }] }),
        ),
    )?;
    s.daemon.answer::<agents::StateSnapshot>(
        "GET /v1/state",
        snapshot(json!({ "agents": [
            agent(AGENT, "a", json!({})), agent(OTHER, "b", json!({ "state": "closed" })), agent(THIRD, "c", json!({})),
        ] })),
    )?;
    assert_eq!(
        s.bazhen(&["status"])?,
        ok(&format!(
            "bazhen 0.1.0 (protocol {ours}), running\npage: http://127.0.0.1:7910\nholder: not-running\nagents: 2 running, 1 closed\n"
        ))
    );
    Ok(())
}

/// A daemon that can't open its store says so, with how to open it again, and fails without
/// asking for its agents, which are read from the store.
#[test]
fn status_says_a_store_the_daemon_cant_open_and_fails_without_asking_for_its_agents() -> Res<()> {
    let ours = short_id();
    let s = Scene::new()?;
    s.daemon.answer::<daemon::HealthResponse>(
        HEALTH,
        health(json!({ "store": { "unreadable": "unable to open database file: /h/bazhen.db" } })),
    )?;
    assert_eq!(
        (
            s.bazhen(&["status"])?,
            s.daemon.calls("GET /v1/state").len()
        ),
        (
            Ran {
                code: 1,
                stdout: format!(
                    "bazhen 0.1.0 (protocol {ours}), running\nstore: can't be read (unable to \
                     open database file: /h/bazhen.db); restart the daemon with `bazhen stop`, \
                     then `bazhen start`\nholder: healthy holder/1.2\n"
                ),
                stderr: String::new(),
            },
            0
        )
    );
    Ok(())
}

/// A daemon of another build is said to be one, to restart: a warning when it speaks a protocol
/// this CLI can read the health of, a failure when it reports tmux or predates protocol ids.
#[test]
fn status_says_a_daemon_of_another_build_is_one_to_restart() -> Res<()> {
    let ours = short_id();
    let s = Scene::new()?;
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    s.daemon.answer::<daemon::HealthResponse>(
        HEALTH,
        health(json!({ "protocolId": "f".repeat(64) })),
    )?;
    let other = s.bazhen(&["status"])?;
    assert_eq!(other.code, 0);
    assert_eq!(
        other.stdout.lines().take(2).collect::<Vec<_>>(),
        [
            "bazhen 0.1.0 (protocol ffffffffffff), running".to_owned(),
            format!("  warning: this CLI speaks protocol {ours}; {ANOTHER_BUILD}"),
        ]
    );
    let mut tmux = health(json!({ "protocolId": "f".repeat(64) }));
    tmux["runtimes"] = json!([
        { "kind": "tmux", "state": "unused", "version": null },
        { "kind": "holder", "state": "healthy", "version": "holder/1.2" },
    ]);
    for body in [tmux.to_string(), older_health()] {
        s.daemon.raw(HEALTH, 200, &body);
        let ran = s.bazhen(&["status"])?;
        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{body}");
        assert_eq!(
            ran.stderr.trim_end().lines().last(),
            Some(ANOTHER_BUILD),
            "{body}"
        );
    }
    Ok(())
}

#[test]
fn stop_stops_the_daemon_and_waits_until_it_no_longer_answers() -> Res<()> {
    let mut s = Scene::new()?;
    stoppable(&s.daemon)?;
    let mut run = stop_after(&mut s, Duration::from_millis(300))?;
    assert_eq!(run.ended()?, ok(STOPPED));
    let routes = s.daemon.routes();
    assert_eq!(
        routes.get(..2),
        Some(&[HEALTH.to_owned(), STOP.to_owned()][..])
    );
    assert!(
        routes.len() > 2 && routes[2..].iter().all(|r| r == HEALTH),
        "{routes:?}"
    );
    Ok(())
}

#[test]
fn stop_stops_a_daemon_from_before_protocol_ids() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.raw(HEALTH, 200, &older_health());
    s.daemon.answer::<daemon::StopResponse>(STOP, json!({}))?;
    let mut run = stop_after(&mut s, Duration::from_millis(100))?;
    assert_eq!(run.ended()?, ok(STOPPED));
    Ok(())
}

/// Stopping is idempotent.
#[test]
fn stop_says_it_isnt_running_and_succeeds() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    assert_eq!(s.bazhen(&["stop"])?, ok("bazhen is not running\n"));
    Ok(())
}

#[test]
fn stop_fails_when_the_daemon_still_answers_five_seconds_after_it_was_told_to_stop() -> Res<()> {
    let s = Scene::new()?;
    stoppable(&s.daemon)?;
    assert_eq!(
        s.bazhen(&["stop"])?,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: "bazhen is still answering after 5 s\n".into()
        }
    );
    Ok(())
}

/// A daemon holding the start-up lock with no socket is stopping or starting: stop waits for it to
/// let go, and tells it to stop if its socket answers first.
#[test]
fn stop_waits_for_a_daemon_with_the_lock_and_no_socket_telling_it_to_stop_once_it_answers()
-> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    let lock = hold_lock(&s.socket)?;
    let mut run = s.start(&["stop"])?;
    thread::sleep(Duration::from_secs(2));
    drop(lock);
    assert_eq!(run.ended()?, ok(STOPPED));

    let lock = hold_lock(&s.socket)?;
    let mut run = s.start(&["stop"])?;
    thread::sleep(Duration::from_secs(2));
    s.daemon_back(stoppable)?;
    s.daemon.until("a stop", |d| !d.calls(STOP).is_empty())?;
    thread::sleep(Duration::from_millis(100));
    s.daemon.stop();
    drop(lock);
    assert_eq!(run.ended()?, ok(STOPPED));
    Ok(())
}

#[test]
fn stop_fails_once_the_wait_runs_out_with_the_lock_still_held() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.stop();
    let _lock = hold_lock(&s.socket)?;
    let begun = Instant::now();
    let ran = s.bazhen(&["stop"])?;
    assert_eq!(
        ran,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: format!(
                "bazhen is stopping or still starting: a daemon holds {}.lock but has no socket; try again in a moment\n",
                s.socket.display()
            ),
        }
    );
    assert!(
        begun.elapsed() >= Duration::from_millis(5900),
        "{:?}",
        begun.elapsed()
    );
    Ok(())
}

/// The daemon told to stop is gone only once it lets go of its lock, whether its socket is
/// removed or left behind refusing connections.
#[test]
fn stop_says_it_stopped_only_once_the_daemon_lets_go_of_its_lock() -> Res<()> {
    for leaves_socket in [false, true] {
        let mut s = Scene::new()?;
        let lock = hold_lock(&s.socket)?;
        stoppable(&s.daemon)?;
        let mut run = s.start(&["stop"])?;
        s.daemon.until("a stop", |d| !d.calls(STOP).is_empty())?;
        thread::sleep(Duration::from_millis(100));
        let kept = s.socket.with_extension("sock.kept");
        if leaves_socket {
            std::fs::hard_link(&s.socket, &kept)?;
        }
        s.daemon.stop();
        if leaves_socket {
            std::fs::rename(&kept, &s.socket)?;
        }
        thread::sleep(Duration::from_millis(900));
        assert!(run.still_running()?, "stop ended with the lock held");
        drop(lock);
        assert_eq!(run.ended()?, ok(STOPPED), "socket left: {leaves_socket}");
    }
    Ok(())
}

/// A daemon that takes no start-up lock may bind while the stopped one still holds it. Its first
/// health goes unanswered, so stop has seen the socket go quiet before anything answers there.
#[test]
fn stop_says_it_stopped_when_another_daemon_answers_before_the_stopped_one_lets_go() -> Res<()> {
    let mut s = Scene::new()?;
    let _lock = hold_lock(&s.socket)?;
    stoppable(&s.daemon)?;
    let mut run = s.start(&["stop"])?;
    s.daemon.until("a stop", |d| !d.calls(STOP).is_empty())?;
    thread::sleep(Duration::from_millis(100));
    s.daemon_back(|d| {
        d.answer_after_hanging::<daemon::HealthResponse>(HEALTH, 1, health(json!({})))?;
        Ok(())
    })?;
    assert_eq!(
        run.ended()?,
        ok(&format!(
            "{STOPPED}another daemon now answers on {}\n",
            s.socket.display()
        ))
    );
    assert!(s.daemon.calls(STOP).is_empty());
    Ok(())
}

/// Runs `bazhen stop` against a daemon that answers its health but cuts the stop short
/// unanswered, as one already stopping may, and returns once stop has asked its health after the
/// cut: it took the cut as a stop that may have been taken, not as no daemon. Then the daemon
/// goes, while `_lock` is still held.
fn stop_with_its_answer_cut(s: &mut Scene) -> Res<Running> {
    s.daemon
        .answer::<daemon::HealthResponse>(HEALTH, health(json!({})))?;
    s.daemon.cut(STOP);
    let mut run = s.start(&["stop"])?;
    let asked = |d: &FakeDaemon| {
        d.routes()
            .iter()
            .skip_while(|r| *r != STOP)
            .skip(1)
            .any(|r| r == HEALTH)
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ended = None;
    while !asked(&s.daemon) && Instant::now() < deadline {
        if !run.still_running()? {
            ended = Some(run.ended()?);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        asked(&s.daemon),
        "stop never asked its health after the cut stop: it ended as {ended:?}"
    );
    assert!(run.still_running()?, "stop ended at the cut answer");
    s.daemon.stop();
    Ok(run)
}

#[test]
fn stop_whose_answer_is_cut_says_it_stopped_once_the_daemon_lets_go_of_its_lock() -> Res<()> {
    let mut s = Scene::new()?;
    let lock = hold_lock(&s.socket)?;
    let mut run = stop_with_its_answer_cut(&mut s)?;
    assert!(run.still_running()?, "stop ended with the lock held");
    drop(lock);
    assert_eq!(run.ended()?, ok(STOPPED));
    Ok(())
}

#[test]
fn stop_whose_answer_is_cut_fails_as_still_stopping_when_the_lock_outlasts_the_wait() -> Res<()> {
    let mut s = Scene::new()?;
    let _lock = hold_lock(&s.socket)?;
    let mut run = stop_with_its_answer_cut(&mut s)?;
    assert_eq!(
        run.ended()?,
        Ran {
            code: 1,
            stdout: String::new(),
            stderr: format!(
                "bazhen took the stop but hasn't finished stopping: a daemon still holds {}.lock \
                 and has no socket; try again in a moment\n",
                s.socket.display()
            ),
        }
    );
    Ok(())
}
