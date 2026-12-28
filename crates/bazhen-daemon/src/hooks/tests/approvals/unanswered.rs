//! A request nobody answers in its time: the daemon answers no, unless something ends it first.

use bazhen_store::AttentionView;
use jiff::Timestamp;

use super::*;
use crate::attention::Inbox;

const TIME: Duration = Duration::from_mins(30);
const JUST_SHORT: Duration = Duration::from_secs(30 * 60 - 1);

/// Moves the clock on by `time`, then has the store's writer do what that began. The clock is paused
/// for the move alone: paused, it would jump to the next deadline each time only the writer has
/// work.
pub(super) async fn passed(f: &Fixture, time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
    for _ in 0..10 {
        flushed(f).await;
    }
}

/// The reply to a hook whose time has just run out, none once the writer has done far more than a
/// no takes and none came. It waits on no clock: a wait of seconds would outlast falsify's limit
/// on a test.
async fn refused(f: &Fixture, held: JoinHandle<Response>) -> Option<(String, String)> {
    tokio::time::resume();
    for _ in 0..200 {
        if held.is_finished() {
            break;
        }
        flushed(f).await;
    }
    tokio::time::pause();
    if !held.is_finished() {
        held.abort();
        return None;
    }
    reply(held).await
}

/// What a denied hook's model is told.
fn message(reply: Option<(String, String)>) -> Option<String> {
    let said: Value = serde_json::from_str(&reply?.1).ok()?;
    let decision = &said["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "deny");
    decision["message"].as_str().map(str::to_owned)
}

#[test]
fn refuses_a_request_nobody_answered_in_the_time_set_and_tells_its_agent_what_to_do_instead() {
    let f = fixture();
    f.deny_after(30);
    let (early, told, late) = paused().block_on(async {
        let (held, id) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        tokio::time::sleep(JUST_SHORT).await;
        let early = (held.is_finished(), open_items(&f).len());
        tokio::time::sleep(Duration::from_secs(1)).await;
        let told = message(refused(&f, held).await);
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
    f.deny_after(30);
    runtime().block_on(async {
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
fn asks_for_as_long_as_it_takes_where_no_time_is_set() {
    let f = fixture();
    let open = runtime().block_on(async {
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        passed(&f, Duration::from_hours(21)).await;
        let open = (open_items(&f).len(), held.is_finished());
        held.abort();
        open
    });
    assert_eq!(open, (1, false));
}

#[test]
fn keeps_to_the_time_that_was_set_as_the_request_came() {
    let f = fixture();
    f.deny_after(45);
    let (at_30, told) = paused().block_on(async {
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        f.deny_after(None);
        tokio::time::sleep(TIME).await;
        let at_30 = open_items(&f).len();
        tokio::time::sleep(Duration::from_mins(15)).await;
        (at_30, message(refused(&f, held).await))
    });
    let told = told.unwrap_or_default();
    assert_eq!((at_30, reasons(&f)), (1, vec!["timed_out".to_owned()]));
    assert!(
        told.starts_with("Nobody answered this in 45 minutes,"),
        "{told}"
    );
}

#[test]
fn says_when_an_answer_becomes_no_only_while_a_no_can_reach_what_asked() {
    let f = fixture();
    f.deny_after(30);
    let (hooks, agent) = (&f.shared.hooks, &f.agent);
    let inbox = Inbox(Arc::clone(&hooks.approvals), f.shared.store.kinds());
    let minutes: Vec<Option<i64>> = runtime().block_on(async {
        let left = event(call("pwd", None), "PermissionRequest", None);
        let turn = hooks.turn(agent).await;
        let mut going = Box::pin(posted(&f, "PermissionRequest", &left));
        until_at_turn(hooks, agent, 2, &mut going).await;
        drop(going);
        drop(turn);
        until_turns_done(&f).await;
        let (held, _) = asked(&f, event(call("ls", None), "PermissionRequest", None)).await;
        let now = Timestamp::now();
        let left = open_items(&f)
            .iter()
            .map(|id| inbox.refuses_at(id))
            .map(|at| at.map(|at| at.parse::<Timestamp>().unwrap().duration_since(now)))
            .map(|left| left.map(|left| (left.as_secs() + 30) / 60))
            .collect();
        held.abort();
        left
    });
    assert_eq!(minutes, [None, Some(30)]);
}
