use bazhen_protocol::views::PluginRun;

use super::*;

const MINUTE: Duration = Duration::from_mins(1);

/// Whether a page opened at `now` is due, made `age` before, and its last run ended `ended` before,
/// well or not.
fn due(age: Option<Duration>, ended: Option<(Duration, bool)>) -> bool {
    let (time, now) = (SystemTime::now(), Instant::now() + 60 * MINUTE);
    let looked = Looked {
        made: Ok(age.map(|age| time - age)),
        at: now,
    };
    let last = ended.map(|(ago, well)| Ended {
        run: PluginRun {
            at: "2026-07-01T04:25:00.000Z".to_owned(),
            problem: (!well).then(|| "it exited with 1".to_owned()),
        },
        when: now - ago,
    });
    is_due(&looked, (time, now), last.as_ref())
}

#[test]
fn an_opened_page_is_due_once_it_is_over_ten_minutes_old_or_isn_t_there() {
    assert!(due(None, None));
    assert!(!due(Some(10 * MINUTE), None));
    assert!(due(Some(10 * MINUTE + Duration::from_millis(1)), None));
    // Another took the file away, or put an older one there, since it was made.
    assert!(due(None, Some((MINUTE, true))));
}

#[test]
fn a_failed_page_waits_ten_minutes() {
    for age in [None, Some(60 * MINUTE)] {
        assert!(!due(age, Some((9 * MINUTE, false))), "{age:?}");
        assert!(due(age, Some((10 * MINUTE, false))), "{age:?}");
    }
}

#[test]
fn a_time_in_the_future_is_old() {
    let (time, now) = (SystemTime::now(), Instant::now());
    let looked = Looked {
        made: Ok(Some(time + MINUTE)),
        at: now,
    };
    assert!(is_due(&looked, (time, now), None));
}

#[test]
fn a_page_that_can_t_be_looked_at_isn_t_replaced_as_it_is_opened() {
    let (time, now) = (SystemTime::now(), Instant::now());
    let looked = Looked {
        made: Err(()),
        at: now,
    };
    assert!(!is_due(&looked, (time, now), None));
}

/// The second device looked at the page as it was before the run that the first one asked for ended.
#[test]
fn a_run_that_ended_since_a_page_was_looked_at_is_the_one_that_was_asked_for() {
    assert!(!due(Some(60 * MINUTE), Some((Duration::ZERO, true))));
    assert!(due(Some(60 * MINUTE), Some((MINUTE, true))));
}
