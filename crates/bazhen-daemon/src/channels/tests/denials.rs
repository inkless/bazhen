//! A denial with a reason, on a Codex server: its answer has no place for one, so the reason goes
//! into the turn that asked just before it, and the denial goes whatever became of the reason.

use bazhen_store::AttentionView;

use super::*;
use crate::approver::tests::{Setup, prints, put_on};
use crate::attention::Inbox;
use crate::testing::Said;

const REASON: &str = "s3cret plan first";

/// How long a server may take over the reason before the denial goes without it.
const WAIT: Duration = Duration::from_secs(3);

/// The server's request `id` about the call `call`, asked in the turn `t1`.
fn asking(id: u64, call: &str) -> Value {
    let mut asking = approval(id, call);
    asking["params"]["turnId"] = json!("t1");
    asking
}

/// The human's answer `body` to the item `id`, apart from the test: its status and body.
fn answering(f: &Fixture, id: &str, body: &Value) -> JoinHandle<(u16, Value)> {
    let (shared, id, body) = (f.shared.for_agents.clone(), id.to_owned(), body.to_string());
    TaskTracker::new().spawn(async move {
        let response = crate::attention::answer(
            State(shared),
            PathId(id),
            axum::Extension(crate::testing::caller(None)),
            Bytes::from(body),
        )
        .await;
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    })
}

fn denial(key: &str, reason: &str) -> Value {
    json!({ "idempotencyKey": key, "decision": "deny", "reason": reason })
}

/// A server that asked about `call-1` in a turn, and the item it opened.
async fn asked_in_turn(f: &Fixture) -> (Server, String) {
    let (mut server, _) = f.picked_up().await;
    say(&mut server, asking(7, "call-1")).await;
    offering(f, &[json!(["allow", "deny"])]).await;
    (server, f.items().remove(0))
}

/// The id of the reason the daemon sends `server`, once it is the one expected.
async fn told_reason(server: &mut Server) -> Value {
    let told = frame(server).await;
    let text = format!("About your request to run \"ls\", the owner says: {REASON}");
    assert_eq!(
        (&told["method"], &told["params"]),
        (
            &json!("turn/steer"),
            &json!({
                "threadId": STUB_SESSION,
                "expectedTurnId": "t1",
                "input": [{ "type": "text", "text": text }],
            })
        )
    );
    told["id"].clone()
}

async fn taken(server: &mut Server, id: &Value) {
    say(server, json!({ "id": id, "result": { "turnId": "t1" } })).await;
}

/// Whether the daemon sends `server` nothing for a while.
async fn silent(server: &mut Server) -> bool {
    tokio::time::timeout(QUIET, heard(server)).await.is_err()
}

async fn answer_of(answering: JoinHandle<(u16, Value)>) -> (u16, Value) {
    let (status, body) = within(LIMIT, answering).await.unwrap();
    (status, body["reasonGiven"].clone())
}

#[test]
fn gives_the_turn_that_asked_the_reason_then_denies_and_says_the_agent_was_told() {
    let f = fixture();
    let (early, sent, answered) = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let answer = answering(&f, &item, &denial("k", REASON));
        let told = told_reason(&mut server).await;
        let early = !silent(&mut server).await;
        taken(&mut server, &told).await;
        let sent = frame(&mut server).await;
        (early, sent, answer_of(answer).await)
    });
    assert_eq!(
        (early, sent, answered, f.of("attention.answered")),
        (
            false,
            decided(7, "decline"),
            (200, json!(true)),
            vec![json!({ "decision": "deny", "reasonGiven": true })]
        )
    );
}

/// The approver's no, once the server is told why: the item was never open for the human.
#[test]
fn gives_the_turn_that_asked_the_approvers_reason_then_denies() {
    let mut f = fixture();
    let (told, sent) = runtime().block_on(async {
        let does = prints("no\nit writes outside the project");
        f.shared = put_on(&f.shared, f.dir.path(), Some(&does), Setup::default()).await;
        let (mut server, _) = f.picked_up().await;
        say(&mut server, asking(7, "call-1")).await;
        let told = frame(&mut server).await;
        taken(&mut server, &told["id"]).await;
        (told, frame(&mut server).await)
    });
    let text = told["params"]["input"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("The automatic approver refused this: it writes outside the project"),
        "{text}"
    );
    assert_eq!(sent, decided(7, "decline"));
    let because = json!({
        "decision": "deny", "reasonGiven": true, "because": "it writes outside the project",
        "rules": "bazhen",
    });
    assert_eq!(f.of("attention.answered"), [because]);
}

/// Two requests about one item, `slow` and then, under an approval id of its own, `quick`.
fn twice() -> [Value; 2] {
    let (mut slow, mut quick) = (asking(7, "call-1"), asking(8, "call-1"));
    slow["params"]["command"] = json!("slow");
    quick["params"]["command"] = json!("quick");
    quick["params"]["approvalId"] = json!("again");
    [slow, quick]
}

#[test]
fn answers_each_of_two_requests_about_one_item_with_its_own_answer() {
    let f = fixture();
    let (answered, sent) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        for request in twice() {
            say(&mut server, request).await;
        }
        let held = json!(["allow", "deny"]);
        offering(&f, &[held.clone(), held]).await;
        let items = f.items();
        let answered = [
            decide(&f, &items[0], "answer-1", "allow").await,
            decide(&f, &items[1], "answer-2", "deny").await,
        ];
        let sent = [frame(&mut server).await, frame(&mut server).await];
        (answered, sent)
    });
    assert_eq!(answered, [200, 200]);
    assert_eq!(sent, [decided(7, "accept"), decided(8, "decline")]);
}

/// The second comes while the approver is asked about the first, and is left to the human.
#[test]
fn answers_only_the_request_the_approver_was_asked_about_of_two_about_one_item() {
    let mut f = fixture();
    let (sent, more, open) = runtime().block_on(async {
        let (asked, go) = (f.dir.path().join("asked"), f.dir.path().join("go"));
        let does = format!(
            "case \"$(cat)\" in\n*slow*) touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done; \
             {};;\n*) {};;\nesac",
            asked.display(),
            go.display(),
            prints("yes\nslow"),
            prints("pass")
        );
        f.shared = put_on(&f.shared, f.dir.path(), Some(&does), Setup::default()).await;
        let (mut server, _) = f.picked_up().await;
        let [slow, quick] = twice();
        say(&mut server, slow).await;
        until("the approver is asked", || asked.exists()).await;
        say(&mut server, quick).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        std::fs::write(&go, "").unwrap();
        let sent = frame(&mut server).await;
        (sent, !silent(&mut server).await, actions(&f).await)
    });
    assert_eq!(
        (sent, more, open),
        (decided(7, "accept"), false, vec![json!(["allow", "deny"])])
    );
}

/// Codex's error may quote the reason, so the log names the method and the code alone.
#[test]
fn denies_without_the_reason_its_server_refuses_and_logs_none_of_its_words() {
    let said = Said::default();
    let _logging = said.logging();
    let f = fixture();
    let (sent, answered) = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let answer = answering(&f, &item, &denial("k", REASON));
        let told = told_reason(&mut server).await;
        let error = json!({ "code": -32600, "message": format!("no active turn for {REASON}") });
        say(&mut server, json!({ "id": told, "error": error })).await;
        (frame(&mut server).await, answer_of(answer).await)
    });
    assert_eq!(
        (sent, answered, f.of("attention.answered")),
        (
            decided(7, "decline"),
            (200, json!(false)),
            vec![json!({ "decision": "deny", "reasonGiven": false })]
        )
    );
    assert_eq!(
        (said.times("turn/steer: error -32600"), said.times("s3cret")),
        (1, 0),
        "{}",
        said.text()
    );
}

#[test]
fn denies_without_a_reason_its_server_says_nothing_of_for_3_seconds() {
    let f = fixture();
    let (early, sent, answered) = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let answer = answering(&f, &item, &denial("k", REASON));
        told_reason(&mut server).await;
        let early = !silent(&mut server).await;
        tokio::time::pause();
        tokio::time::advance(WAIT).await;
        tokio::time::resume();
        (early, frame(&mut server).await, answer_of(answer).await)
    });
    assert_eq!(
        (early, sent, answered),
        (false, decided(7, "decline"), (200, json!(false)))
    );
}

#[test]
fn denies_at_once_a_request_that_names_no_turn_to_tell_the_reason_to() {
    let f = fixture();
    let (sent, answered) = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, approval(7, "call-1")).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let answer = answering(&f, &f.items()[0], &denial("k", REASON));
        (frame(&mut server).await, answer_of(answer).await)
    });
    assert_eq!(
        (sent, answered),
        (decided(7, "decline"), (200, json!(false)))
    );
}

/// As a phone that locks right after its owner pressed Deny.
#[test]
fn denies_though_the_one_who_asked_went_while_the_reason_was_on_its_way() {
    let f = fixture();
    let sent = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let answer = answering(&f, &item, &denial("k", REASON));
        let told = told_reason(&mut server).await;
        answer.abort();
        assert!(answer.await.unwrap_err().is_cancelled());
        taken(&mut server, &told).await;
        frame(&mut server).await
    });
    assert_eq!(
        (sent, f.of("attention.answered")),
        (
            decided(7, "decline"),
            vec![json!({ "decision": "deny", "reasonGiven": true })]
        )
    );
}

#[test]
fn tells_a_reason_once_for_a_key_sent_again_and_refuses_another_key_meanwhile() {
    let f = fixture();
    let (meanwhile, sent, answers, after, quiet) = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let first = answering(&f, &item, &denial("k", REASON));
        let told = told_reason(&mut server).await;
        let again = answering(&f, &item, &denial("k", REASON));
        let meanwhile = [
            decide(&f, &item, "k-allow", "allow").await,
            answer_of(answering(&f, &item, &denial("k-deny", "Another.")))
                .await
                .0,
        ];
        let waits = !again.is_finished() && silent(&mut server).await;
        taken(&mut server, &told).await;
        let sent = frame(&mut server).await;
        let answers = [answer_of(first).await, answer_of(again).await];
        let after = [
            answer_of(answering(&f, &item, &denial("k", REASON))).await,
            answer_of(answering(&f, &item, &denial("k", "Another."))).await,
        ];
        let quiet = waits && silent(&mut server).await;
        (meanwhile, sent, answers, after, quiet)
    });
    let given = (200, json!(true));
    assert_eq!(
        (meanwhile, sent, answers, after, quiet),
        (
            [409, 409],
            decided(7, "decline"),
            [given.clone(), given.clone()],
            [given, (409, Value::Null)],
            true
        )
    );
}

#[test]
fn refuses_a_denial_whose_request_was_answered_in_the_tui_while_its_reason_was_on_its_way() {
    let f = fixture();
    let (answered, quiet) = runtime().block_on(async {
        let (mut server, item) = asked_in_turn(&f).await;
        let answer = answering(&f, &item, &denial("k", REASON));
        let told = told_reason(&mut server).await;
        let resolved = json!({ "threadId": STUB_SESSION, "requestId": 7 });
        say(
            &mut server,
            notification("serverRequest/resolved", &resolved),
        )
        .await;
        until("the item closed", || f.open_items() == 0).await;
        taken(&mut server, &told).await;
        (answer_of(answer).await.0, silent(&mut server).await)
    });
    assert_eq!(
        (answered, quiet, f.closed()),
        (409, true, vec![json!("answered_in_tui")])
    );
}

/// The connection ends once the reason is taken: the denial is refused, and the request its
/// server asks again on the next is answered as any other.
#[test]
fn answers_a_request_asked_again_after_its_connection_ended_with_the_reason_on_its_way() {
    let f = fixture();
    let (refused, sent, answered) = runtime().block_on(async {
        let listener = f.started();
        let (mut server, _) = f.pickup(&listener, &[]).await;
        say(&mut server, asking(7, "call-1")).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let item = f.items().remove(0);
        let answer = answering(&f, &item, &denial("k", REASON));
        told_reason(&mut server).await;
        drop(server);
        let refused = answer_of(answer).await.0;
        let (mut server, _) = f.pickup(&listener, &[asking(12, "call-1")]).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        let answer = answering(&f, &item, &denial("k-2", REASON));
        let told = told_reason(&mut server).await;
        taken(&mut server, &told).await;
        (refused, frame(&mut server).await, answer_of(answer).await)
    });
    assert_eq!(
        (refused, sent, answered),
        (409, decided(12, "decline"), (200, json!(true)))
    );
}

/// Moves the clock on by `time` while nothing else runs on it.
async fn passed(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
}

pub(super) fn deny_after_30_minutes(f: &Fixture) {
    f.shared.live.replace(crate::in_force::InForce {
        deny_after: Some(Duration::from_mins(30)),
        ..crate::in_force::InForce::default()
    });
}

const UNANSWERED: &str = "About your request to run \"ls\": Nobody answered this in 30 minutes, \
    so it is refused for now.";

#[test]
fn refuses_a_request_nobody_answered_in_the_time_set_once_its_turn_is_told_by_nobodys_name() {
    let f = fixture();
    deny_after_30_minutes(&f);
    let (told, sent) = runtime().block_on(async {
        let (mut server, _) = asked_in_turn(&f).await;
        passed(Duration::from_mins(30)).await;
        let told = frame(&mut server).await;
        taken(&mut server, &told["id"]).await;
        (told, frame(&mut server).await)
    });
    let text = told["params"]["input"][0]["text"].as_str().unwrap_or("");
    assert!(text.starts_with(UNANSWERED), "{told}");
    assert_eq!(
        (sent, f.closed(), f.of("attention.answered")),
        (decided(7, "decline"), vec![json!("timed_out")], vec![])
    );
}

#[test]
fn refuses_a_request_whose_time_ran_out_while_its_server_was_away_once_it_is_asked_again() {
    let f = fixture();
    deny_after_30_minutes(&f);
    let (away, sent) = runtime().block_on(async {
        let listener = f.started();
        let (mut server, _) = f.pickup(&listener, &[]).await;
        say(&mut server, approval(7, "call-1")).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        drop(server);
        offering(&f, &[json!([])]).await;
        passed(Duration::from_mins(30)).await;
        tokio::time::sleep(QUIET).await;
        let away = f.items().len();
        let (mut server, _) = f.pickup(&listener, &[approval(12, "call-1")]).await;
        offering(&f, &[json!(["allow", "deny"])]).await;
        passed(Duration::from_secs(5)).await;
        (away, frame(&mut server).await)
    });
    assert_eq!(
        (away, sent, f.closed()),
        (1, decided(12, "decline"), vec![json!("timed_out")])
    );
}

#[test]
fn says_when_the_answer_becomes_no_for_a_request_its_server_holds_and_never_for_a_question() {
    let f = fixture();
    deny_after_30_minutes(&f);
    let timed: Vec<bool> = runtime().block_on(async {
        let (mut server, _) = f.picked_up().await;
        say(&mut server, user_input(11)).await;
        offering(&f, &[json!(["reply"])]).await;
        say(&mut server, asking(12, "call-1")).await;
        offering(&f, &[json!(["reply"]), json!(["allow", "deny"])]).await;
        let approvals = Arc::clone(&f.shared.hooks.approvals);
        let inbox = Inbox(approvals, f.shared.store.kinds());
        f.items()
            .iter()
            .map(|id| inbox.refuses_at(&AttentionId::parse(id).unwrap()).is_some())
            .collect()
    });
    assert_eq!(timed, [false, true]);
}
