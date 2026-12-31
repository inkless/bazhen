//! The status lines an agent's TUI reports, handled one at a time for each agent: the status line
//! redraws often, so while one report is being handled only the newest given meanwhile waits. A
//! report is numbered as it comes, and one handed on after a report that came later is dropped,
//! since who sent each is read in its own time: the older report would overwrite the newer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex as StdMutex, MutexGuard, PoisonError};

use bazhen_protocol::ids::AgentId;

/// The agents' status lines as they are handed on.
#[derive(Debug)]
pub(crate) struct Lines<T> {
    state: StdMutex<State<T>>,
    /// The number the next report to come takes.
    next: AtomicU64,
}

#[derive(Debug)]
struct State<T> {
    /// For each agent whose report is being handled, the newest report given since, which is
    /// handled after it. One it replaces is never handled.
    handling: HashMap<AgentId, Option<T>>,
    /// For each agent, the number of the latest-come report of its handed on, until it closes.
    newest: HashMap<AgentId, u64>,
}

impl<T> Default for Lines<T> {
    fn default() -> Self {
        Self {
            state: StdMutex::new(State {
                handling: HashMap::new(),
                newest: HashMap::new(),
            }),
            next: AtomicU64::new(0),
        }
    }
}

impl<T> Lines<T> {
    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Numbers a report as it comes, before anything about it is read.
    pub(crate) fn came(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Hands on `line`, the agent's report numbered `came`. One that came before a report of the
    /// agent's already handed on is dropped. Otherwise, when none of the agent's is being
    /// handled, the caller handles it, and each given after it, through the [`Handling`]
    /// answered; and when one is, the handling going on takes it next, in place of any given
    /// before it.
    pub(crate) fn hand(&self, agent: &AgentId, came: u64, line: T) -> Option<Handling<'_, T>> {
        let mut state = self.state();
        let newest = state.newest.entry(agent.clone()).or_insert(came);
        if came < *newest {
            tracing::debug!(
                "dropped a status line of agent {agent}: one that came after it was handed on first"
            );
            return None;
        }
        *newest = came;
        let handling = &mut state.handling;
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

    /// Forgets the agent, which has closed.
    pub(crate) fn forget(&self, agent: &AgentId) {
        self.state().newest.remove(agent);
    }

    /// Whether a report of the agent's waits to be handled, and `which` picks it.
    #[cfg(test)]
    pub(crate) fn waiting(&self, agent: &AgentId, which: impl Fn(&T) -> bool) -> bool {
        self.state()
            .handling
            .get(agent)
            .and_then(Option::as_ref)
            .is_some_and(which)
    }

    /// Whether a report of the agent's is being handled.
    #[cfg(test)]
    pub(crate) fn handles(&self, agent: &AgentId) -> bool {
        self.state().handling.contains_key(agent)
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
        let handling = &mut self.lines.state().handling;
        let next = handling.get_mut(&self.agent).and_then(Option::take);
        if next.is_none() {
            handling.remove(&self.agent);
            self.going = false;
        }
        next
    }
}

impl<T> Drop for Handling<'_, T> {
    /// A handling that ends before its reports do, as one that panics, drops the report waiting,
    /// if one is, and leaves the next report to be handled by whoever gives it.
    fn drop(&mut self) {
        if self.going {
            self.lines.state().handling.remove(&self.agent);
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
        let mut first = lines.hand(&agent(1), 1, 1).unwrap();
        let given = [2, 3, 4].map(|line| lines.hand(&agent(1), line, line).is_none());
        let other = lines.hand(&agent(2), 9, 9).map(Iterator::collect::<Vec<_>>);
        let handled = [first.next(), first.next(), first.next()];
        assert_eq!(
            (given, other, handled, lines.handles(&agent(1))),
            ([true; 3], Some(vec![9]), [Some(1), Some(4), None], false)
        );
    }

    #[test]
    fn lets_a_report_given_once_the_handling_has_ended_start_its_own() {
        let lines = Lines::default();
        let ended: Vec<_> = lines.hand(&agent(1), 1, 1).unwrap().collect();
        let after: Vec<_> = lines.hand(&agent(1), 2, 2).unwrap().collect();
        assert_eq!((ended, after), (vec![1], vec![2]));
    }

    #[test]
    fn lets_the_next_report_start_its_own_handling_once_one_is_dropped_before_its_end() {
        let lines = Lines::default();
        let mut cut = lines.hand(&agent(1), 1, 1).unwrap();
        assert!(lines.hand(&agent(1), 2, 2).is_none());
        assert_eq!(cut.next(), Some(1));
        drop(cut);
        let next: Option<Vec<_>> = lines.hand(&agent(1), 3, 3).map(Iterator::collect);
        assert_eq!(next, Some(vec![3]));
    }

    #[test]
    fn drops_a_report_handed_on_after_one_of_the_agents_that_came_later() {
        let lines = Lines::default();
        let (older, newer) = (lines.came(), lines.came());
        let handled: Option<Vec<_>> = lines.hand(&agent(1), newer, "12%").map(Iterator::collect);
        let late = lines.hand(&agent(1), older, "10%").is_none();
        let mut going = lines.hand(&agent(1), lines.came(), "13%").unwrap();
        let meanwhile = lines.hand(&agent(1), older, "10%").is_none();
        let rest: Vec<_> = going.by_ref().collect();
        assert_eq!(
            (handled, late, meanwhile, rest),
            (Some(vec!["12%"]), true, true, vec!["13%"])
        );
    }

    #[test]
    fn takes_any_report_of_an_agent_it_has_forgotten() {
        let lines = Lines::default();
        let (older, newer) = (lines.came(), lines.came());
        lines.hand(&agent(1), newer, 2).unwrap().for_each(drop);
        lines.forget(&agent(1));
        let after: Option<Vec<_>> = lines.hand(&agent(1), older, 1).map(Iterator::collect);
        assert_eq!(after, Some(vec![1]));
    }
}
