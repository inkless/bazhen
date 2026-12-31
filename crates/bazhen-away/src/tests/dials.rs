//! What this computer dials, with a program of the test's own in the place of `ssh`.

use std::sync::Arc;

use super::*;
use crate::testing::{NOT_LET_IN, UNREACHABLE, stands};
use crate::tries::{Ask, How};

/// Stands as [`stands`] does, until the file `dies` is there, then ends as `end` says.
fn stands_until_told(end: &str) -> String {
    let stood = stands(&host(1));
    let (greets, _) = stood.split_once("cat ").unwrap();
    format!("{greets}while [ ! -e \"$HOME/dies\" ]; do sleep 0.05; done\n{end}")
}

#[test]
fn dials_only_what_the_human_connected() {
    let dialler = Dialler::new(UNREACHABLE);
    // One that connects by itself, which this computer has no way to reach.
    assert_eq!(begins(&dialler.f, Side::dialled(), &host(3), "lab"), Ok(()));
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        assert!(!dialler.f.shared.lines.ask(&host(3), Ask::Again));
        dialler.f.shared.lines.woke();
        eventually(|| dialler.ran() == 2).await;
    });
    assert_eq!(dialler.lines("ran"), ["my-host"; 2]);
}

#[test]
fn a_line_it_dialled_carries_what_waits_and_is_dialled_again_soon_after_the_other_side_ended_it() {
    let dialler = known(UNREACHABLE);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        dialler.does(&stands(&host(1)));
        dialler.writes("hello").await;
        eventually(|| {
            dialler
                .lines("heard")
                .iter()
                .any(|line| line.contains("hello"))
        })
        .await;
        dialler.is_up().await;
    });
    // As a Bazhen that starts again does: it goes, and ssh with it, with no complaint.
    let ends = stands(&host(1)).replace("cat ", "head -n 1 ");
    let dialler = known(&ends);
    dialler.while_it_dials(eventually(|| dialler.ran() == 2));
}

#[test]
fn a_line_that_was_dead_as_this_computer_woke_is_dialled_anew_as_soon_as_ssh_sees_it() {
    let dialler = known(&stands_until_told(UNREACHABLE));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        dialler.f.shared.lines.woke();
        dialler.does(&stands(&host(1)));
        std::fs::write(dialler.dir.path().join("dies"), "").unwrap();
        eventually(|| dialler.ran() == 2).await;
        dialler.is_up().await;
    });
}

#[test]
fn a_bazhen_that_takes_a_while_to_start_again_is_tried_soon_though_nobody_needs_it() {
    let dialler = known(&stands_until_told("exit 0"));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        let refused = json!({ "v": 1, "refused": { "code": "not_running", "message": "m" } });
        dialler.does(&format!("echo 'bazhen-remote {refused}'; exit 3"));
        std::fs::write(dialler.dir.path().join("dies"), "").unwrap();
        eventually(|| dialler.ran() == 2).await;
        dialler.is_held(AwayHeld::NotRunning).await;
        let due = dialler.f.shared.lines.due(&host(1), false).unwrap();
        assert!(due < Instant::now() + Duration::from_secs(5), "{due:?}");
    });
}

/// What is known of a computer that is dialled, on a clock that stands still but for what a test
/// lets pass.
struct Known(Lines);

impl Known {
    fn new() -> Self {
        let lines = Lines::default();
        lines.dials_these(&[host(1)]);
        Self(lines)
    }

    /// A try that came to nothing, or whose line stood for `stood` seconds, ends as `how`.
    async fn tries(&self, stood: Option<u64>, how: How) {
        let over = CancellationToken::new();
        assert!(self.0.tries(&host(1), &over));
        if let Some(stood) = stood {
            self.0.stood(&host(1));
            passes(stood).await;
        }
        self.0.tried(&host(1), (how, None), &over);
    }

    /// In how many seconds the next is due, with nobody needing it.
    fn due(&self) -> f64 {
        let due = self.0.due(&host(1), false).unwrap();
        due.saturating_duration_since(Instant::now()).as_secs_f64()
    }
}

async fn passes(seconds: u64) {
    tokio::time::advance(Duration::from_secs(seconds)).await;
}

const QUARTER: f64 = 900.0;

#[test]
fn a_wake_counts_once_and_only_for_a_line_that_ends_within_two_minutes_of_it() {
    crate::testing::paused().block_on(async {
        let (lost, known) = (How::Held(AwayHeld::Unreachable), Known::new());
        let over = CancellationToken::new();
        for (after, at_once) in [(119, true), (120, false)] {
            known.0.tries(&host(1), &over);
            known.0.stood(&host(1));
            known.0.woke();
            passes(after).await;
            known.0.tried(&host(1), (lost, None), &over);
            let is_due = known.due() < 0.1;
            let held = known.0.shown(&host(1)).unwrap().held;
            assert_eq!(
                (is_due, held == AwayHeld::Connecting),
                (at_once, at_once),
                "{after}"
            );
        }
        known.0.woke();
        known.tries(None, lost).await;
        assert!((known.due() - QUARTER).abs() < 1.0, "{}", known.due());
    });
}

#[test]
fn what_an_ssh_came_to_that_another_took_the_place_of_says_nothing_of_the_new_one() {
    crate::testing::paused().block_on(async {
        let (known, over) = (Known::new(), CancellationToken::new());
        assert!(known.0.tries(&host(1), &over));
        over.cancel();
        known.0.dials_anew(&host(1));
        let new = known.0.shown(&host(1));
        let refused = How::Held(AwayHeld::AnotherComputer);
        known.0.tried(&host(1), (refused, None), &over);
        assert!(!known.0.tries(&host(1), &over));
        assert_eq!((known.0.shown(&host(1)), known.due()), (new, 0.0));
        // Nor is one tried that this computer connects to no more.
        known.0.dials_these(&[]);
        assert!(!known.0.tries(&host(1), &CancellationToken::new()));
    });
}

#[test]
fn a_bazhen_that_ended_a_line_is_tried_soon_for_ten_minutes_while_none_runs_there() {
    crate::testing::paused().block_on(async {
        let (stopped, known) = (How::Held(AwayHeld::NotRunning), Known::new());
        known.tries(None, stopped).await;
        assert!(known.due() > 60.0, "one that never ended a line");
        known.tries(Some(60), How::Ended).await;
        for passed in [0, 300, 299] {
            passes(passed).await;
            known.tries(None, stopped).await;
            assert!(known.due() <= 60.0, "{passed}: {}", known.due());
        }
        passes(1).await;
        assert!(known.due() > 60.0, "{}", known.due());
        // One that can't be reached since is no Bazhen that starts again.
        known.tries(Some(60), How::Ended).await;
        known.tries(None, How::Held(AwayHeld::Unreachable)).await;
        known.tries(None, stopped).await;
        assert!(known.due() > 60.0, "{}", known.due());
    });
}

#[test]
fn a_line_that_ends_as_soon_as_it_stands_is_dialled_ever_later_until_one_stood_a_minute() {
    crate::testing::paused().block_on(async {
        let known = Known::new();
        let mut most = Vec::new();
        for stood in [0, 0, 0, 59, 60, 0] {
            known.tries(Some(stood), How::Ended).await;
            // Chance takes a quarter off at most.
            most.push(known.due());
        }
        let expected = [1.0, 2.0, 4.0, 8.0, 1.0, 2.0];
        for (due, most) in most.iter().zip(expected) {
            assert!((most * 0.75..=most).contains(due), "{due} of {most}");
        }
    });
}

#[test]
fn each_ssh_is_given_the_environment_as_it_is_then() {
    let dialler = known(NOT_LET_IN);
    *dialler.agent.lock().unwrap() = "";
    std::fs::remove_file(dialler.dir.path().join("agent")).unwrap();
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::NotLetIn).await;
        *dialler.agent.lock().unwrap() = "/new/agent";
        dialler.f.shared.lines.ask(&host(1), Ask::Again);
        eventually(|| dialler.ran() == 2).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
    });
    assert_eq!(dialler.lines("agent"), ["", "/new/agent"]);
}

#[test]
fn the_end_that_dials_says_nothing_before_it_was_greeted() {
    let f = daemon("pc");
    connect(&f, "mac", &host(1));
    let ended = scripted(&f, dialling(&host(1)), |mut far| async move {
        let early = tokio::time::timeout(Duration::from_millis(100), far.hear()).await;
        assert!(early.is_err(), "{early:?}");
        far.greet(&host(1), None);
        assert!(far.hear().await.greeting.is_some());
    });
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
}

#[test]
fn a_sender_is_told_once_that_its_message_waits_as_ssh_isnt_let_in_and_never_in_ssh_s_own_words() {
    let dialler = known(UNREACHABLE);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        let id = dialler.writes("hello").await;
        eventually(|| dialler.ran() >= 2).await;
        dialler.is_held(AwayHeld::Unreachable).await;
        assert_eq!(dialler.told(), Vec::<String>::new());
        dialler.an_hour_later();
        dialler.does(NOT_LET_IN);
        dialler.is_held(AwayHeld::NotLetIn).await;
        eventually(|| !dialler.told().is_empty()).await;
        let ran = dialler.ran();
        dialler.f.shared.lines.ask(&host(1), Ask::Again);
        eventually(|| dialler.ran() == ran + 1).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
        let shown = dialler.f.shared.lines.shown(&host(1)).unwrap();
        let said = "me@mac: Permission denied (publickey).";
        assert_eq!(shown.said.as_deref(), Some(said));
        let why = AwayHeld::NotLetIn.why(&name("mac"));
        assert!(!why.contains("publickey") && !why.contains("me@"), "{why}");
        let [told] = dialler.told().try_into().unwrap();
        let words = format!("Your message {id} to bob on the computer mac still waits here: {why}");
        assert!(told.contains(&words), "{told}");
    });
}

#[test]
fn a_new_message_has_no_ssh_tried_again_that_wasnt_let_in_within_the_minute() {
    let dialler = known(NOT_LET_IN);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::NotLetIn).await;
        dialler.writes("hello").await;
        assert_eq!(dialler.held(), Some(AwayHeld::NotLetIn));
        let due = dialler.f.shared.lines.due(&host(1), true).unwrap();
        assert!(due > Instant::now() + Duration::from_mins(14), "{due:?}");
    });
}

#[test]
fn as_the_daemon_stops_it_waits_for_no_ssh_and_leaves_none_behind() {
    let dialler = known(&stands(&host(1)));
    let stop = CancellationToken::new();
    let took = dialler.runtime.block_on(async {
        let follow = follow(
            dialler.f.shared.clone(),
            dialler.env(),
            Arc::new(|_| false),
            stop.clone(),
        );
        let stops = async {
            dialler.is_up().await;
            stop.cancel();
            Instant::now()
        };
        let ((), at) = tokio::join!(follow, stops);
        at.elapsed()
    });
    assert!(took < Duration::from_secs(1), "{took:?}");
    dialler
        .runtime
        .block_on(eventually(|| dialler.lines("over").len() == 2));
}

#[test]
fn tells_that_this_computer_slept_by_the_wall_s_clock_alone() {
    let clocks = [(5, 5), (5, 34), (5, 36), (3600, 3600), (5, 0)];
    assert_eq!(
        clocks.map(|(ours, walls)| dial::slept_for(ours, walls)),
        [false, false, true, false, false]
    );
}

#[test]
fn keeps_each_computer_it_didnt_let_in_once_until_it_is_let_in() {
    let f = daemon("pc");
    let turned = |id: u8, called: &str| begins(&f, Side::dialled(), &host(id), called);
    assert_eq!(turned(1, "mac"), Ok(()));
    for _ in 0..2 {
        assert_eq!(turned(2, "mac"), Err("name_taken".to_owned()));
    }
    let kept = || {
        let rows = f.shared.lines.turned_away();
        let row = |row: &TurnedAwayRow| (row.id.clone(), row.name.clone(), row.why);
        rows.iter().map(row).collect::<Vec<_>>()
    };
    let taken = bazhen_protocol::views::TurnedAway::NameTaken;
    assert_eq!(kept(), [(host(2), Some("mac".to_owned()), taken)]);
    assert_eq!(turned(2, "lab"), Ok(()));
    assert_eq!(kept(), []);
}
