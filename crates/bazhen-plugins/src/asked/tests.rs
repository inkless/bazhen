use std::time::Duration;

use super::*;
use crate::testing::runtime;

fn wanted(plugin: &str, of: &str) -> Wanted {
    Wanted {
        plugin: plugin.to_owned(),
        fingerprint: format!("{plugin}-1"),
        part: "page",
        of: of.to_owned(),
    }
}

fn run(problem: Option<&str>) -> PluginRun {
    PluginRun {
        at: "2026-07-01T04:25:00.000Z".to_owned(),
        problem: problem.map(str::to_owned),
    }
}

/// All that is asked for now.
fn all(asks: &Asks) -> Vec<Asked> {
    let next = async || tokio::time::timeout(Duration::ZERO, asks.next()).await.ok();
    runtime().block_on(async {
        let mut all = Vec::new();
        while let Some(asked) = next().await {
            all.push(asked);
        }
        all
    })
}

#[test]
fn a_page_asked_for_twice_is_in_the_queue_once() {
    let asks = Asks::default();
    let (one, other) = (wanted("p", "one"), wanted("p", "other"));
    let ways = [&one, &other, &one].map(|wanted| asks.ask(wanted, |_| true).is_under_way);
    let queued = all(&asks);
    // Taken from the queue, it still runs.
    asks.ask(&one, |_| true);
    let while_it_runs = all(&asks);
    asks.ended(&one, Some(run(None)));
    asks.ask(&one, |_| true);
    assert_eq!(ways, [true; 3]);
    assert_eq!(
        (queued, while_it_runs, all(&asks)),
        (
            vec![Asked::Run(one.clone()), Asked::Run(other)],
            vec![],
            vec![Asked::Run(one)]
        )
    );
}

#[test]
fn one_that_isn_t_due_isn_t_asked_for_and_says_how_the_last_ended() {
    let asks = Asks::default();
    let page = wanted("p", "one");
    let before = asks.ask(&page, |last| last.is_some());
    asks.ask(&page, |_| true);
    all(&asks);
    asks.ended(&page, Some(run(Some("it exited with 1"))));
    let after = asks.ask(&page, |last| last.is_none());
    let failed = |stands: &Stands| stands.last.as_ref()?.run.problem.clone();
    assert_eq!(before, Stands::default());
    assert_eq!(
        (after.is_under_way, failed(&after), all(&asks)),
        (false, Some("it exited with 1".to_owned()), vec![])
    );
    assert_eq!(asks.stands(&page), after);
}

#[test]
fn a_page_that_failed_is_said_though_another_went_well_since() {
    let asks = Asks::default();
    let (one, other, elses) = (wanted("p", "one"), wanted("p", "other"), wanted("q", "it"));
    let anew = Wanted {
        fingerprint: "p-2".to_owned(),
        ..wanted("p", "other")
    };
    for page in [&one, &other, &elses] {
        asks.ask(page, |_| true);
    }
    let said = |page, problem| asks.ended(page, Some(run(problem))).unwrap().problem;
    let failed = Some("one: it exited with 1".to_owned());
    assert_eq!(said(&one, Some("it exited with 1")), failed);
    assert_eq!(said(&other, None), failed);
    assert_eq!(said(&elses, None), None, "another plugin's");
    asks.ask(&anew, |_| true);
    assert_eq!(said(&anew, None), None, "of what was confirmed before");
    asks.ask(&one, |_| true);
    assert_eq!(said(&one, None), None);
}

#[test]
fn a_first_run_is_one_until_a_new_one_is_asked_for() {
    let asks = Asks::default();
    let page = wanted("p", "one");
    let is_first = || asks.stands(&page).is_first;
    asks.ask_first(&page);
    asks.ask(&page, |_| false);
    let before = is_first();
    asks.ask(&page, |_| true);
    // Asked for by both, it is what the second wants.
    asks.ask_first(&page);
    assert_eq!((before, is_first()), (true, false));
    assert_eq!(all(&asks), [Asked::Run(page.clone())]);
    asks.ended(&page, None);
    asks.ask_first(&page);
    asks.ended(&page, None);
    assert_eq!(asks.stands(&page), Stands::default());
}

#[test]
fn a_new_confirming_forgets_how_the_runs_before_it_ended() {
    let asks = Asks::default();
    let (ended, running, elses) = (wanted("p", "a"), wanted("p", "b"), wanted("q", "c"));
    for page in [&ended, &running, &elses] {
        asks.ask(page, |_| true);
        asks.ended(page, Some(run(Some("it exited with 1"))));
    }
    asks.ask(&running, |_| true);
    asks.confirmed("p");
    let stands = [&ended, &running, &elses].map(|page| {
        let stands = asks.stands(page);
        (stands.is_under_way, stands.last.is_some())
    });
    assert_eq!(stands, [(false, false), (true, false), (false, true)]);
}

#[test]
fn a_run_nobody_wants_any_more_ends_unsaid() {
    let asks = Asks::default();
    let page = wanted("p", "one");
    asks.ask(&page, |_| true);
    assert_eq!(asks.ended(&page, None), None);
    assert_eq!(asks.stands(&page), Stands::default());
}
