//! What agents and people are told of other computers: who is open there, and where a message to one
//! stands.

use super::*;
use bazhen_answers::PathId;

async fn body_of(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

async fn listed(f: &Fixture) -> Value {
    let (status, body) = body_of(list(State(f.shared.clone())).await).await;
    assert_eq!(status, 200, "{body}");
    body
}

#[test]
fn lists_each_computer_with_who_is_open_there_only_while_it_is_connected_and_not_how_its_reached() {
    let f = dialler();
    connect(&f, "dev", &host(9));
    let dev = json!({ "name": "dev", "connected": false });
    let away = json!({ "computers": [dev, { "name": "mac", "connected": false }] });
    assert_eq!(f.runtime.block_on(listed(&f)), away);
    scripted(&f, dialling(&host(1)), |mut far| {
        let f = &f;
        async move {
            far.greet(&host(1), None);
            far.next(|line| line.agents).await;
            let unsaid = json!({ "name": "mac", "connected": true });
            assert_eq!(listed(f).await, json!({ "computers": [dev, unsaid] }));
            far.say(|line| line.agents = Some(vec![bob()]));
            eventually(|| greeted(f)).await;
            let agents = json!([{ "id": bob().id, "name": "bob" }]);
            let mac = json!({ "name": "mac", "connected": true, "agents": agents });
            assert_eq!(listed(f).await, json!({ "computers": [dev, mac] }));
        }
    });
    assert_eq!(f.runtime.block_on(listed(&f)), away);
}

#[test]
fn tells_an_agent_and_not_the_human_which_computer_has_the_agent_nobody_here_is() {
    let f = dialler();
    let send = async |caller: Option<&AgentId>, to: &str| {
        let sent = crate::send_message(
            State(f.shared.clone()),
            PathId(to.to_owned()),
            Extension(crate::testing::caller(caller.cloned())),
            Bytes::from(json!({ "idempotencyKey": "k", "body": "hi" }).to_string()),
        );
        let (status, body) = body_of(sent.await).await;
        (status, body["message"].as_str().unwrap().to_owned())
    };
    let peer = Some(&f.peer);
    let said = |message: &str| (404, message.to_owned());
    let nobody = said("no agent Bob by that name");
    assert_eq!(f.runtime.block_on(send(peer, "Bob")), nobody);
    with_bob(&f, |far| async {
        let there = said("no agent Bob here. There is one on mac: add --on mac");
        assert_eq!(send(peer, "Bob").await, there);
        let id = bob().id;
        let by_id = said(&format!(
            "no agent {id} here. There is one on mac: add --on mac"
        ));
        assert_eq!(send(peer, id.as_str()).await, by_id);
        assert_eq!(send(None, "Bob").await, nobody);
        assert_eq!(send(peer, "eve").await, said("no agent eve by that name"));
        far
    });
}

#[test]
fn says_who_is_open_only_once_no_message_is_left_to_say() {
    let f = dialler();
    let ids: Vec<MessageId> = (0..40)
        .map(|n| {
            let n = n.to_string();
            kept(f.runtime.block_on(send_on(&f, &n, "bob", "mac", &n)))
        })
        .collect();
    scripted(&f, dialling(&host(1)), |mut far| async move {
        far.greet(&host(1), None);
        let mut answered = 0;
        loop {
            let line = far.hear().await;
            if line.agents.is_some() {
                break;
            }
            let Some(message) = line.message else {
                continue;
            };
            let took = AwayTook {
                id: MessageId::parse(&message.id).unwrap(),
                agent: Some(bob()),
                state: Some(AwayStands::Arrived),
                refused: None,
            };
            answered += 1;
            far.say(|line| line.took = Some(took));
        }
        assert_eq!(answered, ids.len());
    });
}
