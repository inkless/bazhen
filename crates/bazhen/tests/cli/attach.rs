//! `bazhen terminals attach` through the daemon: which agent, shell or terminal a target names,
//! and what keeps it from attaching.

use bazhen::bazhen_protocol::{agents, daemon};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, ANOTHER_BUILD, OTHER, THIRD, agent, health, snapshot};
use crate::support::{Ran, Res, Scene};

const TERM: &str = "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
const FOURTH: &str = "agent_0190c3b2a1d47a3b8c1d2e3f4a5b6cad";
const NOT_A_TERMINAL: &str =
    "bazhen terminals attach takes over a terminal: run it in one, not from a pipe or a script";

/// A fleet of three: one attachable, one on a holder no shared major reaches, one closed; and,
/// before them, a closed one that had the first one's name.
fn fleet() -> Value {
    snapshot(json!({ "agents": [
        agent(FOURTH, "worker", json!({ "state": "closed" })),
        agent(AGENT, "worker", json!({ "terminalId": TERM, "attachCommand": format!("bazhen terminals attach {TERM}") })),
        agent(OTHER, "stale", json!({
            "terminalId": "term_0190c3b2a1d47a3b8c1d2e3f4a5b6c8d",
            "needsRestart": { "holderPid": 4242, "served": false },
        })),
        agent(THIRD, "gone", json!({ "state": "closed" })),
    ] }))
}

fn attach(s: &Scene, target: &str) -> Res<Ran> {
    s.daemon
        .answer::<daemon::HealthResponse>("GET /v1/health", health(json!({})))?;
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", fleet())?;
    s.bazhen(&["terminals", "attach", target])
}

/// Each target resolves as the daemon resolves it, in any case; what can't be attached says why.
#[test]
fn finds_the_target_as_the_daemon_does_and_says_why_one_cant_be_attached() -> Res<()> {
    let s = Scene::new()?;
    let said: &[(&str, &str)] = &[
        ("worker", NOT_A_TERMINAL),
        ("@worker", NOT_A_TERMINAL),
        (AGENT, NOT_A_TERMINAL),
        (TERM, NOT_A_TERMINAL),
        ("nobody", "no agent, shell or terminal is named nobody"),
        (
            "stale",
            "stale runs on a holder this build can't speak to, so it can't be attached to or closed: it runs until its holder's process is ended",
        ),
        (
            "STALE",
            "STALE runs on a holder this build can't speak to, so it can't be attached to or closed: it runs until its holder's process is ended",
        ),
        ("gone", "gone has no running terminal to attach to"),
    ];
    for (target, says) in said {
        let ran = attach(&s, target)?;
        assert_eq!((ran.code, ran.stderr.trim()), (1, *says), "{target}");
    }
    Ok(())
}

#[test]
fn refuses_to_attach_through_a_daemon_of_another_build_or_none() -> Res<()> {
    let mut s = Scene::new()?;
    s.daemon.answer::<daemon::HealthResponse>(
        "GET /v1/health",
        health(json!({ "protocolId": "f".repeat(64) })),
    )?;
    let other = s.bazhen(&["terminals", "attach", "worker"])?;
    s.daemon.stop();
    let none = s.bazhen(&["terminals", "attach", "worker"])?;
    assert_eq!((other.code, other.stderr.trim()), (1, ANOTHER_BUILD));
    assert_eq!(
        (none.code, none.stderr.trim()),
        (3, "bazhen is not running; start it with `bazhen start`")
    );
    Ok(())
}

#[test]
fn takes_exactly_one_target_and_no_option_but_its_own() -> Res<()> {
    let s = Scene::new()?;
    for argv in [
        &["terminals", "attach"][..],
        &["terminals", "attach", "a", "b"],
        &["terminals", "attach", "a", "--all"],
    ] {
        let ran = s.bazhen(argv)?;
        assert_eq!(
            (ran.code, ran.stderr.lines().next()),
            (
                2,
                Some(
                    "bazhen terminals attach takes one agent, shell or terminal, and no option but --direct, --detach-keys and --home"
                )
            ),
            "{argv:?}"
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
