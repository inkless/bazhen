//! The status lines an agent's TUI reports, handled one at a time for each agent: the status line
//! redraws often, so while one report is being handled only the newest given meanwhile waits.

use std::collections::HashMap;
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use bazhen_protocol::ids::AgentId;

/// For each agent whose report is being handled, the newest report given since, which is handled
/// after it. One it replaces is never handled.
#[derive(Debug)]
pub(crate) struct Lines<T> {
    handling: StdMutex<HashMap<AgentId, Option<T>>>,
}

impl<T> Default for Lines<T> {
    fn default() -> Self {
        Self {
            handling: StdMutex::default(),
        }
    }
}

impl<T> Lines<T> {
    fn handling(&self) -> MutexGuard<'_, HashMap<AgentId, Option<T>>> {
        self.handling.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands on `line`, the agent's newest report. When none of the agent's is being handled, the
    /// caller handles it, and each given after it, through the [`Handling`] answered. Otherwise
    /// the handling going on takes it next, in place of any given before it.
    pub(crate) fn hand(&self, agent: &AgentId, line: T) -> Option<Handling<'_, T>> {
        let mut handling = self.handling();
        if let Some(next) = handling.get_mut(agent) {
            if next.replace(line).is_some() {
                tracing::debug!(
                    "dropped a status line of agent {agent}: a newer one came before it was handled"
                );
            }
            return None;
        }
        handling.insert(agent.clone(), None);
        Some(Handling {
            lines: self,
            agent: agent.clone(),
            first: Some(line),
            going: true,
        })
    }

    /// Whether a report of the agent's waits to be handled, and `which` picks it.
    #[cfg(test)]
    pub(crate) fn waiting(&self, agent: &AgentId, which: impl Fn(&T) -> bool) -> bool {
        self.handling()
            .get(agent)
            .and_then(Option::as_ref)
            .is_some_and(which)
    }

    /// Whether a report of the agent's is being handled.
    #[cfg(test)]
    pub(crate) fn handles(&self, agent: &AgentId) -> bool {
        self.handling().contains_key(agent)
    }
}

/// The handling of an agent's reports, which yields each in turn and ends once none is left.
#[derive(Debug)]
pub(crate) struct Handling<'a, T> {
    lines: &'a Lines<T>,
    agent: AgentId,
    /// The report that started the handling, which no later one replaces.
    first: Option<T>,
    going: bool,
}

impl<T> Iterator for Handling<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        if let Some(first) = self.first.take() {
            return Some(first);
        }
        if !self.going {
            return None;
        }
        let mut handling = self.lines.handling();
        let next = handling.get_mut(&self.agent).and_then(Option::take);
        if next.is_none() {
            handling.remove(&self.agent);
            self.going = false;
        }
        next
    }
}

impl<T> Drop for Handling<'_, T> {
    /// A handling that ends before its reports do, as one that panics, leaves the next report to
    /// be handled by whoever gives it.
    fn drop(&mut self) {
        if self.going {
            self.lines.handling().remove(&self.agent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(n: u8) -> AgentId {
        AgentId::mint(1, [n; 16])
    }

    #[test]
    fn handles_one_report_of_an_agent_at_a_time_and_only_the_newest_given_meanwhile() {
        let lines = Lines::default();
        let mut first = lines.hand(&agent(1), 1).unwrap();
        let given = [2, 3, 4].map(|line| lines.hand(&agent(1), line).is_none());
        let other = lines.hand(&agent(2), 9).map(Iterator::collect::<Vec<_>>);
        let handled = [first.next(), first.next(), first.next()];
        assert_eq!(
            (given, other, handled, lines.handles(&agent(1))),
            ([true; 3], Some(vec![9]), [Some(1), Some(4), None], false)
        );
    }

    #[test]
    fn lets_a_report_given_once_the_handling_has_ended_start_its_own() {
        let lines = Lines::default();
        let ended: Vec<_> = lines.hand(&agent(1), 1).unwrap().collect();
        let after: Vec<_> = lines.hand(&agent(1), 2).unwrap().collect();
        assert_eq!((ended, after), (vec![1], vec![2]));
    }

    #[test]
    fn lets_the_next_report_start_its_own_handling_once_one_is_dropped_before_its_end() {
        let lines = Lines::default();
        let mut cut = lines.hand(&agent(1), 1).unwrap();
        assert!(lines.hand(&agent(1), 2).is_none());
        assert_eq!(cut.next(), Some(1));
        drop(cut);
        let next: Option<Vec<_>> = lines.hand(&agent(1), 3).map(Iterator::collect);
        assert_eq!(next, Some(vec![3]));
    }
}
