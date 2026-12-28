//! `--on`: a message to an agent on another computer, in words for each place it can be in, and
//! who is open there.

use bazhen::bazhen_protocol::{agents, computers, mail, waits};
use serde_json::{Value, json};

use crate::support::fixtures::{AGENT, MSG, MSG2, OTHER, agent, snapshot};
use crate::support::{KEY, Ran, Res, Scene, masked};

const WAIT: &str = "POST /v1/messages/wait";
const TO_BOB: &str = "POST /v1/agents/bob/messages";

/// A scene whose daemon takes a message to bob as MSG.
fn scene() -> Res<Scene> {
    let s = Scene::new()?;
    s.daemon
        .takes(Some(AGENT))?
        .answer::<mail::SendMessageResponse>(
            TO_BOB,
            json!({ "messageId": MSG, "eventIds": [1] }),
        )?;
    Ok(s)
}

/// The wait answers that MSG, for bob on mac, is at `state`.
fn stands(s: &Scene, state: &str, refused: Option<&str>, connected: bool) -> Res<()> {
    let mut away = json!({
        "id": MSG, "on": "mac", "to": "bob", "state": state, "connected": connected
    });
    if let (Some(why), Some(away)) = (refused, away.as_object_mut()) {
        away.insert("refused".to_owned(), json!(why));
    }
    let answer = json!({ "messages": [], "away": [away] });
    s.daemon
        .answer::<mail::WaitMessagesResponse>(WAIT, answer)?;
    Ok(())
}

fn to_bob(s: &Scene, more: &[&str]) -> Res<(i32, String, String)> {
    let ran = s.bazhen(&[&["agents", "send", "bob", "--on", "Mac", "hi"][..], more].concat())?;
    Ok((ran.code, ran.stdout, ran.stderr))
}

fn body(s: &Scene, route: &str, n: usize) -> Res<Value> {
    Ok(masked(&s.daemon.body(route, n)?))
}

#[test]
fn send_on_says_where_the_message_is_once_it_arrived_or_can_t_for_now() -> Res<()> {
    let s = scene()?;
    for (state, refused, connected, code, said) in [
        ("arrived", None, true, 0, "is with bob on mac"),
        ("read", None, true, 0, "was read by bob on mac"),
        ("waiting", None, true, 0, "is on its way to mac"),
        (
            "waiting",
            None,
            false,
            0,
            "waits here: mac can't be reached. It goes by itself once it can.",
        ),
        (
            "refused",
            Some("no_agent"),
            true,
            4,
            "wasn't taken: mac has no open agent bob",
        ),
        ("refused", None, true, 4, "wasn't taken: mac didn't take it"),
        ("gone", None, true, 4, "to bob on mac bounced"),
    ] {
        stands(&s, state, refused, connected)?;
        let said = format!("{MSG} {said}\n");
        assert_eq!(to_bob(&s, &[])?, (code, said, String::new()));
    }
    assert_eq!(
        body(&s, TO_BOB, 0)?,
        json!({ "idempotencyKey": KEY, "body": "hi", "on": "Mac" })
    );
    assert_eq!(
        body(&s, WAIT, 0)?,
        json!({ "messageIds": [MSG], "timeoutMs": 5000, "until": "arrived" })
    );
    Ok(())
}

#[test]
fn send_on_says_why_the_message_waits_here_and_that_one_was_given_up() -> Res<()> {
    let s = scene()?;
    let ssh = "waits here: ssh can't log in to mac, as none of its keys is let in there. Only the \
               human can mend that.";
    let connecting =
        "waits here: Bazhen is still connecting to mac. It goes by itself once it has.";
    for (what, code, said) in [
        (
            json!({ "state": "waiting", "held": "connecting" }),
            0,
            connecting,
        ),
        (json!({ "state": "waiting", "held": "not_let_in" }), 0, ssh),
        (
            json!({ "state": "refused", "refused": "disconnected" }),
            4,
            "was given up: the human disconnected mac",
        ),
    ] {
        let mut away = json!({ "id": MSG, "on": "mac", "to": "bob", "connected": false });
        if let (Some(away), Value::Object(what)) = (away.as_object_mut(), what) {
            away.extend(what);
        }
        let answer = json!({ "messages": [], "away": [away] });
        s.daemon
            .answer::<mail::WaitMessagesResponse>(WAIT, answer)?;
        assert_eq!(
            to_bob(&s, &[])?,
            (code, format!("{MSG} {said}\n"), String::new())
        );
    }
    Ok(())
}

#[test]
fn send_on_says_it_was_sent_though_the_daemon_can_t_say_where_it_is() -> Res<()> {
    let s = scene()?;
    s.daemon.cut(WAIT);
    let sent = format!("sent {MSG} to bob on Mac\n");
    assert_eq!(to_bob(&s, &[])?, (0, sent, String::new()));
    Ok(())
}

#[test]
fn send_on_with_wait_exits_as_the_message_stands_and_says_where_it_is() -> Res<()> {
    let s = scene()?;
    for (state, connected, code, said) in [
        ("read", true, 0, "was read by bob on mac"),
        ("delivered", false, 0, "was read by bob on mac"),
        ("arrived", true, 5, "is with bob on mac"),
        ("waiting", true, 5, "is on its way to mac"),
        (
            "waiting",
            false,
            5,
            "waits here: mac can't be reached. It goes by itself once it can.",
        ),
        ("gone", true, 4, "to bob on mac bounced"),
        ("refused", true, 4, "wasn't taken: mac didn't take it"),
    ] {
        stands(&s, state, None, connected)?;
        let first = format!("sent {MSG} to bob on Mac\nwaiting up to 7 s\n");
        assert_eq!(
            to_bob(&s, &["--wait", "--timeout", "7"])?,
            (code, format!("{MSG} {said}\n"), first)
        );
    }
    assert_eq!(
        body(&s, WAIT, 0)?,
        json!({ "messageIds": [MSG], "timeoutMs": 7000, "until": "settled" })
    );
    Ok(())
}

#[test]
fn send_on_writes_to_one_of_the_senders_own_name_there_waiting_or_not() -> Res<()> {
    let s = scene()?;
    let me = agent(AGENT, "bob", json!({}));
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({ "agents": [me] })))?
        .answer::<waits::WaitResponse>(
            "POST /v1/waits",
            json!({ "verdict": "met", "said": "bob on mac replied", "replyId": MSG2 }),
        )?;
    stands(&s, "read", None, true)?;
    assert_eq!(to_bob(&s, &["--wait"])?.0, 0);
    let replied = format!("bob on mac replied: {MSG2}\n");
    let first = format!("sent {MSG} to bob on Mac\nwaiting up to 60 s for a reply\n");
    assert_eq!(to_bob(&s, &["--reply"])?, (0, replied, first));
    assert_eq!(body(&s, TO_BOB, 1)?["on"], "Mac");
    let here = s.bazhen(&["agents", "send", "bob", "hi", "--wait"])?;
    assert_eq!(here.code, 2);
    Ok(())
}

#[test]
fn a_refused_send_says_only_what_the_daemon_said_and_a_name_no_computer_has_isnt_asked() -> Res<()>
{
    let s = scene()?;
    let hint = "no agent bob here. There is one on mac: add --on mac";
    s.daemon.fail(
        TO_BOB,
        404,
        json!({ "error": "not_found", "message": hint }),
    )?;
    let said = |ran: Ran| (ran.code, ran.stdout, ran.stderr);
    let refused = (1, String::new(), format!("{hint}\n"));
    for argv in [
        &["agents", "send", "bob", "hi"][..],
        &["agents", "send", "bob", "hi", "--reply"],
        &["agents", "send", "bob", "hi", "--on", "dev", "--reply"],
        &["agents", "send", "bob", "hi", "--on", "dev"],
    ] {
        assert_eq!(said(s.bazhen(argv)?), refused, "{argv:?}");
    }
    let asked = s.daemon.calls(TO_BOB).len();
    let bad = s.bazhen(&["agents", "send", "bob", "hi", "--on", "my mac"])?;
    assert_eq!(bad.code, 2);
    assert!(
        bad.stderr
            .starts_with("--on is a computer's name, not my mac\n"),
        "{}",
        bad.stderr
    );
    assert_eq!(s.daemon.calls(TO_BOB).len(), asked);
    Ok(())
}

/// The daemon says `computers` are the others.
fn others(s: &Scene, computers: &Value) -> Res<()> {
    s.daemon.answer::<computers::ComputersResponse>(
        "GET /v1/computers",
        json!({ "computers": computers }),
    )?;
    Ok(())
}

#[test]
fn agents_ends_with_the_other_computers_only_where_there_is_one_and_never_as_json() -> Res<()> {
    let s = Scene::new()?;
    s.daemon
        .answer::<agents::StateSnapshot>("GET /v1/state", snapshot(json!({})))?;
    let listed = || -> Res<_> {
        let ran = s.bazhen(&["agents"])?;
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
        Ok(ran.stdout)
    };
    // A daemon of an older build, which has no such route.
    assert_eq!(listed()?, "no agents\n");
    others(&s, &json!([]))?;
    assert_eq!(listed()?, "no agents\n");
    let dev = json!({ "name": "dev", "connected": false });
    others(&s, &json!([dev]))?;
    assert_eq!(
        listed()?,
        "no agents\nOther computers: dev (not connected).\n"
    );
    others(
        &s,
        &json!([dev, { "name": "mac", "connected": true, "agents": [] }]),
    )?;
    assert_eq!(
        listed()?,
        "no agents\nOther computers: dev (not connected), mac (connected). \
         bazhen agents --on mac names the agents there.\n"
    );
    assert_eq!(s.bazhen(&["agents", "--json"])?.stdout, "[]\n");
    Ok(())
}

#[test]
fn agents_on_lists_who_is_open_there_or_says_why_it_can_t() -> Res<()> {
    let s = Scene::new()?;
    let agents = json!([{ "id": AGENT, "name": "bob" }, { "id": OTHER }]);
    others(
        &s,
        &json!([
            { "name": "dev", "connected": false },
            { "name": "mac", "connected": true, "agents": agents },
            { "name": "new", "connected": true },
            { "name": "still", "connected": true, "agents": [] },
        ]),
    )?;
    let on = |name: &str| -> Res<_> {
        let ran = s.bazhen(&["agents", "--on", name])?;
        Ok((ran.code, ran.stdout + &ran.stderr))
    };
    assert_eq!(on("Mac")?, (0, format!("bob  {AGENT}\n{OTHER}\n")));
    assert_eq!(on("still")?, (0, "no agents on still\n".to_owned()));
    for (name, why) in [
        (
            "dev",
            "dev can't be reached, so who is open there isn't known",
        ),
        (
            "new",
            "new is connected, but hasn't said yet who is open there",
        ),
        ("box", "no computer box. Known: dev, mac, new, still"),
    ] {
        assert_eq!(on(name)?, (1, format!("{why}\n")));
    }
    let json = s.bazhen(&["agents", "list", "--on", "mac", "--json"])?;
    assert_eq!(serde_json::from_str::<Value>(&json.stdout)?, agents);
    others(&s, &json!([]))?;
    let none = "no computer mac: no other computer is connected to this one\n";
    assert_eq!(on("mac")?, (1, none.to_owned()));
    Ok(())
}

#[test]
fn every_other_command_refuses_on_in_words_before_it_asks_anything() -> Res<()> {
    let s = Scene::new()?;
    for argv in [
        &["agents", "wait", "bob", "idle"][..],
        &["agents", "launch", "claude-code"],
        &["agents", "close", "bob"],
        &["agents", "rename", "bob", "eve"],
        &["terminals", "screen", "bob"],
        &["tasks"],
        &["tasks", "create", "--title", "t", "--brief", "b"],
        &["shells"],
    ] {
        let ran = s.bazhen(&[argv, &["--on", "mac"]].concat())?;
        assert_eq!(ran.code, 2, "{argv:?}");
        assert!(
            ran.stderr
                .starts_with("--on is for agents send and agents list: only messages go to"),
            "{argv:?}: {}",
            ran.stderr
        );
    }
    assert_eq!(s.daemon.routes(), Vec::<String>::new());
    Ok(())
}
