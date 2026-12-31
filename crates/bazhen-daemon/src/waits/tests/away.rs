//! What a wait says of a message to another computer: where it stands, and of the reply to it.

use axum::Extension;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_away::testing::{Pipe, dialling, read};
use bazhen_protocol::away::{AwayStands, AwayTook, MailLine};
use bazhen_protocol::ids::MessageId;
use bazhen_protocol::mail::WaitMessagesResponse;
use bazhen_protocol::mail_events::{AwayRefused, AwayState};
use bazhen_protocol::remote::RemoteRefusal;
use bazhen_protocol::waits::{WaitResponse, WaitVerdict};
use serde_json::{Value, json};

use crate::away::Connected;
use crate::testing::away::*;
use crate::waits::On;

/// Long enough that a wait which ends within `DEADLINE` ended by itself.
const LONG_MS: u64 = 600_000;

async fn body_of(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

/// What `POST /v1/messages/wait` answers of the one message `id`, which went away.
async fn stands(f: &Fixture, id: &MessageId, until: &str, timeout_ms: u64) -> Value {
    let request = json!({ "messageIds": [id], "timeoutMs": timeout_ms, "until": until });
    let asked = crate::waits::messages(
        State(f.shared.clone()),
        Extension(On::Socket),
        axum::Extension(crate::testing::caller(None)),
        None,
        None,
        Bytes::from(request.to_string()),
    );
    let answer = tokio::time::timeout(DEADLINE, asked).await.unwrap();
    let (status, body) = body_of(answer).await;
    assert_eq!(status, 200, "{body}");
    let read: WaitMessagesResponse = serde_json::from_value(body.clone()).unwrap();
    assert_eq!((read.messages.len(), read.away.len()), (0, 1), "{body}");
    body["away"][0].clone()
}

/// What `POST /v1/waits` answers of the reply to `id`.
async fn replied(f: &Fixture, id: &MessageId, timeout_ms: u64) -> WaitResponse {
    let condition = json!({ "on": "reply", "messageId": id });
    let request = json!({ "condition": condition, "timeoutMs": timeout_ms });
    let asked = crate::waits::condition::wait(
        State(f.shared.clone()),
        Extension(On::Socket),
        Extension(crate::testing::caller(Some(f.peer.clone()))),
        None,
        None,
        Bytes::from(request.to_string()),
    );
    let answer = tokio::time::timeout(DEADLINE, asked).await.unwrap();
    let (status, body) = body_of(answer).await;
    assert_eq!(status, 200, "{body}");
    serde_json::from_value(body).unwrap()
}

/// Waits until a wait at `f` was judged once and is held open.
async fn held(f: &Fixture) {
    eventually(|| f.shared.waits.held_open() == 1).await;
}

#[test]
fn a_wait_says_where_a_message_to_another_computer_stands_and_ends_once_its_agent_has_it() {
    let p = pair();
    let id = p.sent("mac-to", "hi");
    let waiting = json!({
        "id": id, "on": "mac", "to": "mac-to", "state": "waiting", "connected": false
    });
    let now = p.runtime.block_on(stands(&p.pc, &id, "settled", 0));
    assert_eq!(now, waiting);
    p.until(&Pipe::whole(), async {
        let reads = async {
            eventually(|| sent_state(&p.pc, &id) == AwayState::Arrived).await;
            steps(&p.mac, &only(&p.mac, &p.mac.to).0, read()).await;
        };
        let (read, ()) = tokio::join!(stands(&p.pc, &id, "settled", LONG_MS), reads);
        assert_eq!(
            (&read["state"], &read["connected"]),
            (&json!("read"), &json!(true))
        );
    });
}

#[test]
fn a_wait_says_why_a_message_wasnt_taken_by_a_code_of_bazhens_own_alone() {
    for (code, known) in [
        ("agent_gone", AwayRefused::AgentGone),
        ("run rm -rf", AwayRefused::Other),
    ] {
        let f = dialler();
        with_bob(&f, |mut far| async {
            let id = kept(send_on(&f, "k", "bob", "mac", "hi").await);
            let refuses = async {
                far.next(|line| line.message).await;
                let refused = Some(RemoteRefusal {
                    code: code.to_owned(),
                    message: "s3cret".to_owned(),
                });
                let took = AwayTook {
                    id: id.clone(),
                    agent: None,
                    state: None,
                    refused,
                };
                far.say(|line| line.took = Some(took));
            };
            let (stood, ()) = tokio::join!(stands(&f, &id, "settled", LONG_MS), refuses);
            assert_eq!(
                (&stood["state"], &stood["refused"]),
                (&json!("refused"), &json!(known)),
                "{code}"
            );
            let payload: String = db(&f)
                .query_row(
                    "SELECT payload FROM events WHERE type = 'message.away_moved'",
                    (),
                    |row| row.get(0),
                )
                .unwrap();
            let kept = json!({ "state": "refused", "refused": known });
            assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(), kept);
            let bounced = replied(&f, &id, LONG_MS).await;
            assert_eq!(bounced.verdict, WaitVerdict::Bounced, "{bounced:?}");
            assert!(!bounced.said.contains("rm -rf"), "{bounced:?}");
            far
        });
    }
}

#[test]
fn a_wait_for_a_message_to_arrive_ends_as_it_does_and_at_once_where_nothing_can() {
    let f = dialler();
    let asleep = kept(f.runtime.block_on(send_on(&f, "k", "bob", "mac", "hi")));
    let stood = f.runtime.block_on(stands(&f, &asleep, "arrived", LONG_MS));
    assert_eq!(
        (&stood["state"], &stood["connected"]),
        (&json!("waiting"), &json!(false))
    );
    let mut second = None;
    with_bob(&f, |mut far| async {
        far.next(|line| line.message).await;
        let arrives = async {
            held(&f).await;
            let took = AwayTook {
                id: asleep.clone(),
                agent: Some(bob()),
                state: Some(AwayStands::Arrived),
                refused: None,
            };
            far.say(|line| line.took = Some(took));
        };
        let (stood, ()) = tokio::join!(stands(&f, &asleep, "arrived", LONG_MS), arrives);
        assert_eq!(stood["state"], "arrived");
        second = Some(kept(send_on(&f, "k2", "bob", "mac", "ho").await));
        far
    });
    // A line that ends is no commit, and ends the wait all the same.
    let second = second.unwrap();
    let (serving, far) = by_hand(&f, dialling(&host(1)));
    crate::testing::runtime().block_on(async {
        far.greet(&host(1), None);
        let ends = async {
            eventually(|| f.shared.lines.connected() != Connected::default()).await;
            let waits = stands(&f, &second, "arrived", LONG_MS);
            let cut = async {
                held(&f).await;
                drop(far);
            };
            tokio::join!(waits, cut).0
        };
        let (_, stood) = tokio::join!(serving, ends);
        assert_eq!(
            (&stood["state"], &stood["connected"]),
            (&json!("waiting"), &json!(false))
        );
    });
}

#[test]
fn a_reply_written_while_the_line_was_cut_is_the_reply_though_its_agent_closed_since() {
    let p = pair();
    let older = p.sent("mac-to", "older");
    p.until_state(&older, AwayState::Arrived);
    let (mail, _, _) = only(&p.mac, &p.mac.to);
    p.runtime.block_on(steps(&p.mac, &mail, read()));
    let to_older = send_as(&p.mac, Some(p.mac.to.clone()), "a", "pc-peer", "pc", "a");
    kept(p.runtime.block_on(to_older));
    let asked = p.sent("mac-to", "asked");
    // The answer to the older one crosses it.
    p.until(&Pipe::whole(), async {
        eventually(|| words(&p.pc, &p.pc.peer) == ["a"]).await;
        eventually(|| sent_state(&p.pc, &asked) == AwayState::Arrived).await;
        let now = replied(&p.pc, &asked, 0).await;
        assert_eq!(now.verdict, WaitVerdict::Pending, "{now:?}");
        assert_eq!(now.said, "mac-to on mac hasn't replied");
    });
    let mail: String = db(&p.mac)
        .query_row("SELECT id FROM mailbox WHERE words = 'asked'", (), |row| {
            row.get(0)
        })
        .unwrap();
    let mail = MessageId::parse(&mail).unwrap();
    p.runtime.block_on(async {
        steps(&p.mac, &mail, read()).await;
        let answer = send_as(&p.mac, Some(p.mac.to.clone()), "b", "pc-peer", "pc", "b");
        kept(answer.await);
    });
    p.mac.try_set_state(&p.mac.to.clone(), "closed").unwrap();
    let pipe = Pipe::whole();
    p.until(&pipe, async {
        let answer = replied(&p.pc, &asked, LONG_MS).await;
        assert_eq!(
            (answer.verdict, answer.said.as_str()),
            (WaitVerdict::Met, "mac-to on mac replied")
        );
        let id = answer.reply_id.unwrap();
        let reader = p.pc.shared.store.reader().unwrap();
        let page = reader
            .reads()
            .agent_messages(p.pc.peer.as_str(), 9)
            .unwrap();
        let read = page.into_iter().find(|message| message.id == id).unwrap();
        assert_eq!(read.text, "b");
        eventually(|| greeted(&p.pc)).await;
    });
    // Its answer is said before that it is closed.
    let said = pipe.passed();
    let first = |picks: fn(&MailLine) -> bool| {
        let from_mac = |(dialler, line): &(bool, MailLine)| !dialler && picks(line);
        said.iter().position(from_mac).unwrap()
    };
    assert!(first(|line| line.message.is_some()) < first(|line| line.agents.is_some()));
}

#[test]
fn a_wait_for_a_reply_ends_once_its_agent_is_said_to_be_closed_with_no_commit_here() {
    let p = pair();
    let id = p.sent("mac-to", "hi");
    p.until(&Pipe::whole(), async {
        eventually(|| sent_state(&p.pc, &id) == AwayState::Arrived).await;
        eventually(|| greeted(&p.pc)).await;
        let closes = async {
            held(&p.pc).await;
            let (store, to) = (p.mac.shared.store.clone(), p.mac.to.clone());
            let closed = store.run(move |store| {
                store.write(|w| {
                    w.connection().execute(
                        "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
                        [to.as_str()],
                    )?;
                    // As every change of state adds one.
                    w.connection().execute(
                        "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor,
                           payload)
                           SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}'
                           FROM host",
                        (),
                    )?;
                    Ok::<_, bazhen_store::AppendError>(())
                })
            });
            closed.await.unwrap().unwrap();
        };
        let (ended, ()) = tokio::join!(replied(&p.pc, &id, LONG_MS), closes);
        assert_eq!(
            (ended.verdict, ended.said.as_str()),
            (
                WaitVerdict::Never,
                "mac-to on mac is closed, and can't reply now"
            )
        );
    });
}
