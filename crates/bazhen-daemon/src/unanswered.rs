//! The holders of ended terminals that can't be read or spoken to, as the sweeps that end them
//! track them. One is ended only on a look at least `UNANSWERED_FOR` after the look that first saw
//! it so, with none between that saw it answer or go, so a holder only slow to answer, as one
//! throttled under load, isn't ended for one missed hello.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a holder must go unanswered, from the look that first saw it so: a minute, the period
/// of the shells' sweep nothing asked for.
pub(crate) const UNANSWERED_FOR: Duration = Duration::from_mins(1);

/// What a look at an unanswering holder makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// It is seen unanswering for the first time.
    First,
    /// It has gone unanswered for less than `UNANSWERED_FOR`.
    Waiting,
    /// It has gone unanswered for `UNANSWERED_FOR`: it may be ended.
    Due,
}

/// Each unanswering holder by its terminal, with when it was first seen so and what was last said
/// of it.
#[derive(Debug, Default)]
pub(crate) struct Unanswered {
    since: HashMap<String, Instant>,
    said: HashMap<String, String>,
}

impl Unanswered {
    /// Looks at `id`'s holder, seen unanswering now.
    pub(crate) fn look(&mut self, id: &str) -> Look {
        match self.since.get(id) {
            None => {
                self.since.insert(id.to_owned(), Instant::now());
                Look::First
            }
            Some(since) if since.elapsed() < UNANSWERED_FOR => Look::Waiting,
            Some(_) => Look::Due,
        }
    }

    /// Starts `id`'s wait again from now, as after a try to end it that failed: it is tried
    /// again only once it has gone `UNANSWERED_FOR` unanswered since.
    pub(crate) fn defer(&mut self, id: &str) {
        if let Some(since) = self.since.get_mut(id) {
            *since = Instant::now();
        }
    }

    /// Forgets each holder `listed` doesn't name as unanswering still.
    pub(crate) fn retain(&mut self, listed: impl Fn(&str) -> bool) {
        self.since.retain(|id, _| listed(id));
        self.said.retain(|id, _| listed(id));
    }

    /// Forgets `id`'s holder: it answers, has gone or was ended, or its terminal isn't ended.
    pub(crate) fn forget(&mut self, id: &str) {
        self.since.remove(id);
        self.said.remove(id);
    }

    /// Whether `said` is new of `id`'s holder: what was said of it last isn't said again.
    pub(crate) fn says(&mut self, id: &str, said: &str) -> bool {
        if self.said.get(id).is_some_and(|last| last == said) {
            return false;
        }
        self.said.insert(id.to_owned(), said.to_owned());
        true
    }

    /// Moves every holder's first look `by` into the past, as if that long had gone by since.
    #[cfg(test)]
    pub(crate) fn backdate(&mut self, by: Duration) {
        for since in self.since.values_mut() {
            *since = since.checked_sub(by).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_holder_due_only_once_it_has_gone_unanswered_long_enough_since_first_seen_or_deferred()
     {
        let mut unanswered = Unanswered::default();
        let first = unanswered.look("a");
        let soon = unanswered.look("a");
        unanswered.backdate(UNANSWERED_FOR.checked_sub(Duration::from_secs(1)).unwrap());
        let nearly = unanswered.look("a");
        unanswered.backdate(Duration::from_secs(1));
        let then = unanswered.look("a");
        unanswered.defer("a");
        let deferred = unanswered.look("a");
        unanswered.backdate(UNANSWERED_FOR);
        let retried = unanswered.look("a");
        unanswered.forget("a");
        let again = unanswered.look("a");
        assert_eq!(
            [first, soon, nearly, then, deferred, retried, again],
            [
                Look::First,
                Look::Waiting,
                Look::Waiting,
                Look::Due,
                Look::Waiting,
                Look::Due,
                Look::First
            ]
        );
    }

    #[test]
    fn forgets_a_holder_no_longer_listed_and_says_each_thing_of_it_once() {
        let mut unanswered = Unanswered::default();
        unanswered.look("a");
        unanswered.look("b");
        let said = [
            unanswered.says("a", "x"),
            unanswered.says("a", "x"),
            unanswered.says("a", "y"),
        ];
        unanswered.retain(|id| id == "b");
        assert_eq!(
            (said, unanswered.look("a"), unanswered.says("a", "y")),
            ([true, false, true], Look::First, true)
        );
    }
}
