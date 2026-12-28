//! When another computer is tried again, by how the last try or its line ended, whether somebody
//! needs it, and what was asked since. A try may wake a computer that sleeps, so one that fell silent
//! is left alone unless somebody needs it. No clock is read here.

use std::time::Duration;

use bazhen_protocol::mail::AwayHeld;

/// The most between two tries of a computer that somebody needs.
const SOON_MOST: Duration = Duration::from_mins(1);
/// Between two tries of one that nobody needs now, or that only the human can mend.
const LATER: Duration = Duration::from_mins(15);
/// How old the last try must be for a new message to count at once where only the human can mend
/// it: a server may lock out who fails often.
const MESSAGE_AFTER: Duration = Duration::from_mins(1);

/// How long after a Bazhen ended a line itself it counts as starting again, where none runs there: it
/// is tried soon until then, whoever needs it.
pub(crate) const STARTS_WITHIN: Duration = Duration::from_mins(10);
/// How long a line must have stood for the next tries to be counted anew: one that ends as soon as it
/// stands is no better than none.
pub(crate) const STANDS_LONG: Duration = Duration::from_mins(1);
/// How long after this computer woke a line it had may take to end, and be dialled at once: ssh needs
/// a while to see that it is dead.
pub(crate) const WAKES_WITHIN: Duration = Duration::from_mins(2);

/// How a try, or the line it made, ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// A line stood, and the other side ended it, as its Bazhen stopped or started again.
    Ended,
    /// The line the other computer dialled stands, and stays.
    ConnectedAlready,
    /// No line came of it, or the one that stood was lost, for this.
    Held(AwayHeld),
}

/// What asks for a try at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    /// This computer woke.
    Woke,
    /// An agent wrote to one of that computer's.
    Message,
    /// The human pressed Try again.
    Again,
}

/// How soon a computer is tried again with nobody asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pace {
    Soon,
    /// Soon where somebody needs it, else later.
    AsNeeded,
    /// Only the human can mend it, on this computer or that.
    Later,
    /// Not before the human has done what it takes here.
    Never,
}

fn pace(how: How) -> Pace {
    match how {
        How::Ended | How::Held(AwayHeld::Connecting) => Pace::Soon,
        How::ConnectedAlready | How::Held(AwayHeld::Unreachable | AwayHeld::NotRunning) => {
            Pace::AsNeeded
        }
        How::Held(
            AwayHeld::NoBazhen
            | AwayHeld::NoSsh
            | AwayHeld::NotLetIn
            | AwayHeld::HostUnknown
            | AwayHeld::OlderHere
            | AwayHeld::OlderThere
            | AwayHeld::NameTaken
            | AwayHeld::Refused,
        ) => Pace::Later,
        How::Held(AwayHeld::AnotherComputer | AwayHeld::NotConnected) => Pace::Never,
    }
}

/// How long after the last try ended the next is made; none where nothing but an [`Ask`] has it
/// tried again. `needed`: a message waits for that computer, or the human looks at Settings.
/// `failed`: how many tries in a row came to nothing. `chance`, from 0 to 1, keeps two computers
/// from trying in step.
pub(crate) fn next(how: How, needed: bool, failed: u32, chance: f64) -> Option<Duration> {
    let doubled = 2_u32.saturating_pow(failed.saturating_sub(1).min(16));
    let soon = Duration::from_secs(1)
        .saturating_mul(doubled)
        .min(SOON_MOST)
        .mul_f64(0.75 + 0.25 * chance.clamp(0.0, 1.0));
    match pace(how) {
        Pace::Soon => Some(soon),
        Pace::AsNeeded if needed => Some(soon),
        Pace::AsNeeded | Pace::Later => Some(LATER),
        Pace::Never => None,
    }
}

/// Whether `ask` has a computer tried at once, whose last try ended so, that long `ago`.
pub(crate) fn heeds(how: How, ask: Ask, ago: Duration) -> bool {
    match (ask, pace(how)) {
        (Ask::Again, _) => true,
        (_, Pace::Never) => false,
        (Ask::Woke, _) | (Ask::Message, Pace::Soon | Pace::AsNeeded) => true,
        (Ask::Message, Pace::Later) => {
            // What either Bazhen refuses, a message changes nothing of.
            let is_sshs = matches!(
                how,
                How::Held(
                    AwayHeld::NoBazhen
                        | AwayHeld::NoSsh
                        | AwayHeld::NotLetIn
                        | AwayHeld::HostUnknown
                )
            );
            is_sshs && ago > MESSAGE_AFTER
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: [AwayHeld; 13] = [
        AwayHeld::Connecting,
        AwayHeld::Unreachable,
        AwayHeld::NotRunning,
        AwayHeld::NoBazhen,
        AwayHeld::NoSsh,
        AwayHeld::NotLetIn,
        AwayHeld::HostUnknown,
        AwayHeld::OlderHere,
        AwayHeld::OlderThere,
        AwayHeld::NameTaken,
        AwayHeld::Refused,
        AwayHeld::AnotherComputer,
        AwayHeld::NotConnected,
    ];
    const SOON: Option<Duration> = Some(Duration::from_secs(1));
    const QUARTER: Option<Duration> = Some(Duration::from_mins(15));

    #[test]
    fn a_computer_nobody_needs_is_left_alone_for_15_minutes_and_one_needed_is_tried_soon() {
        let after = |how, needed| next(how, needed, 1, 1.0);
        assert_eq!(
            [after(How::Ended, false), after(How::Ended, true)],
            [SOON, SOON]
        );
        for how in [
            How::ConnectedAlready,
            How::Held(AwayHeld::Unreachable),
            How::Held(AwayHeld::NotRunning),
        ] {
            assert_eq!(
                [after(how, false), after(how, true)],
                [QUARTER, SOON],
                "{how:?}"
            );
        }
    }

    #[test]
    fn what_only_the_human_can_mend_is_tried_every_15_minutes_whoever_needs_it() {
        for held in &HELD[3..11] {
            let after = |needed| next(How::Held(*held), needed, 1, 1.0);
            assert_eq!([after(false), after(true)], [QUARTER, QUARTER], "{held:?}");
        }
        for held in &HELD[11..] {
            assert_eq!(next(How::Held(*held), true, 1, 1.0), None, "{held:?}");
        }
    }

    #[test]
    fn soon_is_a_second_then_twice_as_long_each_time_to_a_minute_less_some_chance() {
        let after = |failed, chance| {
            let how = How::Held(AwayHeld::Unreachable);
            next(how, true, failed, chance).unwrap().as_secs_f64()
        };
        assert_eq!(
            [0, 1, 2, 3, 6, 7, 8, u32::MAX].map(|failed| after(failed, 1.0)),
            [1.0, 1.0, 2.0, 4.0, 32.0, 60.0, 60.0, 60.0]
        );
        assert_eq!([after(3, 0.0), after(9, 0.0)], [3.0, 45.0]);
    }

    #[test]
    fn try_again_always_tries_and_waking_wherever_a_try_could_help() {
        for held in HELD {
            let how = How::Held(held);
            let waits = matches!(held, AwayHeld::AnotherComputer | AwayHeld::NotConnected);
            assert!(heeds(how, Ask::Again, Duration::ZERO), "{held:?}");
            assert_eq!(heeds(how, Ask::Woke, Duration::ZERO), !waits, "{held:?}");
        }
    }

    #[test]
    fn a_message_has_it_tried_at_once_but_what_ssh_is_refused_at_most_once_a_minute() {
        let heeded =
            |how| [0, 60, 61].map(|ago| heeds(how, Ask::Message, Duration::from_secs(ago)));
        let mut expected = vec![[true; 3]; 3];
        expected.extend([[false, false, true]; 4]);
        expected.extend([[false; 3]; 6]);
        assert_eq!(HELD.map(|held| heeded(How::Held(held))).to_vec(), expected);
        assert_eq!(
            [How::Ended, How::ConnectedAlready].map(heeded),
            [[true; 3]; 2]
        );
    }
}
