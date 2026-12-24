//! A request nobody answers in its time: the daemon answers no, unless something ends it first.

use super::*;

const TIME: Duration = Duration::from_mins(30);
const JUST_SHORT: Duration = Duration::from_secs(30 * 60 - 1);

/// Moves the paused clock on by `time`, then has it run while the store's writer does what that
/// began: paused, it would jump to the next deadline each time only the writer has work.
async fn passed(f: &Fixture, time: Duration) {
    tokio::time::advance(time).await;
    tokio::time::resume();
    for _ in 0..10 {
        flushed(f).await;
    }
    tokio::time::pause();
}

/// What a denied hook's model is told.
fn message(reply: Option<(String, String)>) -> Option<String> {
    let said: Value = serde_json::from_str(&reply?.1).ok()?;
    let decision = &said["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "deny");
    decision["message"].as_str().map(str::to_owned)
}

#[test]
fn refuses_a_request_nobody_answered_in_30_minutes_and_tells_its_agent_what_to_do_instead() {
    let f = fixture();
    let (early, told, late) = paused().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        tokio::time::sleep(JUST_SHORT).await;
        let early = (held.is_finished(), open_items(&f).len());
        tokio::time::sleep(Duration::from_secs(1)).await;
        let told = message(reply(held).await);
        let late = answered(&f, id.as_str(), "k", "allow").await.0;
        (early, told, late)
    });
    let told = told.unwrap_or_default();
    assert_eq!(
        (early, late, reasons(&f), open_items(&f)),
        ((false, 1), 409, vec!["timed_out".to_owned()], vec![])
    );
    assert_eq!(
        told,
        "Nobody answered this in 30 minutes, so it is refused for now. Don't look for another way \
         to do it. Go on with work that doesn't need it, and ask again only when that is done."
    );
}

#[test]
fn leaves_alone_a_request_that_was_answered_in_its_terminal_first() {
    let f = fixture();
    paused().block_on(async {
        let started = event(call("ls", None), "PreToolUse", Some("toolu_1"));
        posted(&f, "PreToolUse", &started).await;
        let (_held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let ran = event(call("ls", None), "PostToolUse", Some("toolu_1"));
        posted(&f, "PostToolUse", &ran).await;
        passed(&f, TIME * 2).await;
    });
    assert_eq!(reasons(&f), ["answered_in_tui"]);
}

#[test]
fn never_answers_a_question_and_asks_with_no_limit_where_told_to() {
    let f = fixture();
    let open = paused().block_on(async {
        posted(
            &f,
            "PermissionRequest",
            &event(question("Which?"), "PermissionRequest", None),
        )
        .await;
        f.asks_with_no_limit();
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        passed(&f, TIME * 2).await;
        let open = (open_items(&f).len(), held.is_finished());
        held.abort();
        open
    });
    assert_eq!(open, (2, false));
}
