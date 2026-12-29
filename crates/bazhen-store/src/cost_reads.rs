//! What each agent spent over some days, as `costs` counted it, read for whoever shows it.

use std::collections::HashMap;

use bazhen_core::cost::Spend;
use bazhen_protocol::agents::{AgentState, HarnessId};
use bazhen_protocol::ids::AgentId;
use jiff::Timestamp;
use jiff::civil::Date;
use rusqlite::Row;
use rusqlite::types::Type;
use serde::de::DeserializeOwned;

use crate::agents::word;
use crate::costs::spend;
use crate::events::Reads;

/// An agent that was there on some of the days asked for, or spent something on one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCosts {
    pub id: AgentId,
    pub name: Option<String>,
    pub harness: HarnessId,
    /// None for an agent removed from the store, of which only what it spent is left.
    pub state: Option<AgentState>,
    /// What it spent on each day it spent anything, the oldest first.
    pub days: Vec<(Date, Spend)>,
    /// Whether it worked, and its harness never said what it spent.
    pub untold: bool,
}

/// Each agent that could work at `?1` or later, or spent something from the day `?2` to `?3`.
const AGENTS: &str = "SELECT a.id, a.name, a.harness, a.state,
       NOT EXISTS (SELECT 1 FROM agent_costs WHERE agent_id = a.id)
         AND NOT EXISTS (SELECT 1 FROM session_totals
           WHERE harness = a.harness AND session = json_extract(a.external_ref, '$.id'))
         AND EXISTS (SELECT 1 FROM events
           WHERE entity_type = 'agent' AND entity_id = a.id AND type = 'agent.activity'
             AND json_extract(payload, '$.value') = 'working')
     FROM agent_sessions a
     WHERE a.state NOT IN ('exited', 'lost', 'closed', 'failed')
       OR (SELECT ts FROM events
           WHERE id = coalesce(a.state_changed_event_id, a.updated_event_id)) >= ?1
       OR EXISTS (SELECT 1 FROM agent_costs WHERE agent_id = a.id AND day BETWEEN ?2 AND ?3)
     ORDER BY a.created_event_id";

/// What each agent spent on each day from `?1` to `?2`, with every model.
const COSTS: &str = "SELECT agent_id, max(agent_name), harness, day,
       coalesce(sum(usd_micros), 0), coalesce(sum(input_tokens), 0),
       coalesce(sum(cached_input_tokens), 0), coalesce(sum(cache_write_input_tokens), 0),
       coalesce(sum(output_tokens), 0)
     FROM agent_costs WHERE day BETWEEN ?1 AND ?2 GROUP BY agent_id, day ORDER BY agent_id, day";

/// The column `at` of `row`, a stored word, as the protocol's type for it.
fn stored<T: DeserializeOwned>(row: &Row<'_>, at: usize) -> rusqlite::Result<T> {
    word(row.get(at)?)
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, Box::new(err)))
}

fn day(row: &Row<'_>, at: usize) -> rusqlite::Result<Date> {
    row.get::<_, String>(at)?
        .parse()
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(at, Type::Text, Box::new(err)))
}

impl Reads<'_> {
    /// The agents there at `since` or later, which is when the day `first` began, and those that
    /// spent something from `first` to `last`: as launched, then those removed from the store.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a stored row that doesn't read as the protocol's.
    pub fn costs(
        self,
        since: Timestamp,
        first: Date,
        last: Date,
    ) -> rusqlite::Result<Vec<AgentCosts>> {
        let (first, last) = (first.to_string(), last.to_string());
        let mut agents = self
            .0
            .prepare(AGENTS)?
            .query_map((format!("{since:.3}"), &first, &last), |row| {
                Ok(AgentCosts {
                    id: stored(row, 0)?,
                    name: row.get(1)?,
                    harness: stored(row, 2)?,
                    state: Some(stored(row, 3)?),
                    days: Vec::new(),
                    untold: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut places: HashMap<AgentId, usize> = agents
            .iter()
            .enumerate()
            .map(|(at, agent)| (agent.id.clone(), at))
            .collect();
        let mut statement = self.0.prepare(COSTS)?;
        let mut rows = statement.query((&first, &last))?;
        while let Some(row) = rows.next()? {
            let id: AgentId = stored(row, 0)?;
            let at = *places.entry(id.clone()).or_insert(agents.len());
            if at == agents.len() {
                agents.push(AgentCosts {
                    id,
                    name: row.get(1)?,
                    harness: stored(row, 2)?,
                    state: None,
                    days: Vec::new(),
                    untold: false,
                });
            }
            if let Some(agent) = agents.get_mut(at) {
                agent.days.push((day(row, 3)?, spend(row, 4)?));
            }
        }
        Ok(agents)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Date, date};

    use crate::testing::TempDir;
    use crate::{AgentCosts, Store};

    const FIRST: Date = date(2026, 12, 22);
    const LAST: Date = date(2026, 12, 23);

    fn agent(n: u32) -> String {
        format!("agent_019000000000700080000000000000{n:02x}")
    }

    /// A store with no agent. Its event 1 is from before `FIRST`, its event 2 from `LAST`.
    fn store(dir: &TempDir) -> Store {
        let store = Store::open(&dir.db("cost-reads.db")).unwrap();
        store
            .db
            .execute_batch(
                "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT 1, id, '2026-12-21T23:59:59.999Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT 2, id, '2026-12-22T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);",
            )
            .unwrap();
        store
    }

    /// Puts the agent `n` in `store`, on the session `s-<n>`, its state last changed at `changed`.
    fn put(store: &Store, n: u32, state: &str, changed: u32) {
        store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
                   external_ref, created_event_id, updated_event_id, state_changed_event_id)
                 VALUES (?1, 'env_1', 'codex', 'p', '/', ?2, 'a-' || ?3,
                   json_object('kind', 'codex-thread', 'id', 's-' || ?3), 1, ?4, ?4)",
                (agent(n), state, n, changed),
            )
            .unwrap();
    }

    fn cost(store: &Store, n: u32, day: &str, model: &str, usd: Option<u32>, input: Option<u32>) {
        store
            .db
            .execute(
                "INSERT INTO agent_costs (agent_id, agent_name, harness, day, model, usd_micros,
                   input_tokens, cached_input_tokens, cache_write_input_tokens, output_tokens)
                 VALUES (?1, 'a-' || ?2, 'codex', ?3, ?4, ?5, ?6, ?6 / 2, ?6 / 4, ?6 / 8)",
                (agent(n), n, day, model, usd, input),
            )
            .unwrap();
    }

    fn worked(store: &Store, n: u32, activity: &str) {
        store
            .db
            .execute(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                 SELECT id, '2026-12-22T01:00:00.000Z', 'agent.activity', 'agent', ?1, 'system',
                   json_object('value', ?2) FROM host",
                (agent(n), activity),
            )
            .unwrap();
    }

    fn costs(store: &Store) -> Vec<AgentCosts> {
        let since = "2026-12-22T00:00:00Z".parse().unwrap();
        store.reads().costs(since, FIRST, LAST).unwrap()
    }

    #[test]
    fn reads_each_days_dollars_and_tokens_of_every_model_and_of_an_agent_removed() {
        let dir = TempDir::new("cost-reads-days");
        let store = store(&dir);
        put(&store, 1, "running", 2);
        cost(&store, 1, "2026-12-21", "m", Some(1), None);
        cost(&store, 1, "2026-12-22", "m", Some(10), None);
        cost(&store, 1, "2026-12-22", "n", Some(5), None);
        cost(&store, 1, "2026-12-22", "", None, Some(80));
        cost(&store, 1, "2026-12-23", "m", Some(20), None);
        cost(&store, 1, "2026-12-24", "m", Some(40), None);
        cost(&store, 2, "2026-12-23", "", None, Some(16));
        let read: Vec<_> = costs(&store)
            .into_iter()
            .map(|a| {
                let days: Vec<_> = a
                    .days
                    .iter()
                    .map(|(day, s)| {
                        let tokens = [
                            s.input_tokens,
                            s.cached_input_tokens,
                            s.cache_write_input_tokens,
                            s.output_tokens,
                        ];
                        (day.to_string(), s.usd_micros, tokens)
                    })
                    .collect();
                let state = a.state.map(bazhen_protocol::agents::AgentState::as_str);
                (a.name.unwrap(), state, days)
            })
            .collect();
        let day = |n: u32| format!("2026-12-{n}");
        assert_eq!(
            read,
            [
                (
                    "a-1".to_owned(),
                    Some("running"),
                    vec![(day(22), 15, [80, 40, 20, 10]), (day(23), 20, [0; 4])]
                ),
                ("a-2".to_owned(), None, vec![(day(23), 0, [16, 8, 4, 2])]),
            ]
        );
    }

    #[test]
    fn reads_the_agents_there_in_the_days_and_no_one_that_ended_before_unless_it_spent() {
        let dir = TempDir::new("cost-reads-there");
        let store = store(&dir);
        for (n, state, changed) in [
            (1, "running", 1),
            (2, "closed", 1),
            (3, "closed", 2),
            (4, "exited", 1),
            (5, "lost", 1),
            (6, "failed", 1),
            (7, "closed", 1),
        ] {
            put(&store, n, state, changed);
        }
        cost(&store, 7, "2026-12-22", "m", Some(1), None);
        let names: Vec<_> = costs(&store).into_iter().map(|a| a.name.unwrap()).collect();
        assert_eq!(names, ["a-1", "a-3", "a-7"]);
    }

    #[test]
    fn says_an_agents_spend_is_untold_only_where_it_worked_and_no_total_ever_came() {
        let dir = TempDir::new("cost-reads-untold");
        let store = store(&dir);
        for n in 1..=5 {
            put(&store, n, "running", 1);
        }
        for n in 1..=3 {
            worked(&store, n, "idle");
            worked(&store, n, "working");
        }
        worked(&store, 4, "idle");
        // A total of nothing, and a cost on another day: both were told.
        store
            .db
            .execute_batch(
                "INSERT INTO session_totals VALUES ('codex', 's-2', 't', 0, 0, 0, 0, 0, 0, 0,
                   0, 0, 0, 0, 0)",
            )
            .unwrap();
        cost(&store, 3, "2026-12-01", "m", Some(1), None);
        let untold: Vec<_> = costs(&store)
            .into_iter()
            .map(|a| (a.name.unwrap(), a.untold))
            .collect();
        let of = |n: u32, untold| (format!("a-{n}"), untold);
        assert_eq!(
            untold,
            [
                of(1, true),
                of(2, false),
                of(3, false),
                of(4, false),
                of(5, false)
            ]
        );
    }
}
