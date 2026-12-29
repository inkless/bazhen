//! What each agent spent on each day, worked out from the running totals its harness's sessions
//! report. A total is counted from the session's last one, whichever agent has the session, so no
//! spend is counted twice; where a total can't tell new spend from old, nothing is counted.
//!
//! A cost keeps its agent's id, name and harness alone. What else is asked of it, as the project it
//! was spent in, is read from the agent's own row: whoever removes agents from the store loses that
//! for all they spent.

use bazhen_core::cost::{Spend, Spent};
use bazhen_protocol::ids::AgentId;
use jiff::civil::Date;
use rusqlite::{OptionalExtension, Row};

use crate::Writer;
use crate::events::int;

/// The least rise in dollars worth a write, a cent: a status line reports many times a turn. A
/// smaller one is counted with a later report.
const LEAST_USD_MICROS: u64 = 10_000;

/// The process a session's total came from: a respawn gives the terminal its next generation, and
/// a relaunch the agent another terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    terminal: String,
    generation: i64,
}

/// What a session last reported.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    process: Process,
    last: Spend,
    highest: Spend,
    /// Whether `last` is lower than an earlier process's total, and no total has been higher
    /// since. The next higher one may be the earlier process's, restored late.
    fell: bool,
}

impl Mark {
    /// The session's first total on record.
    fn first(process: Process, total: Spend) -> Self {
        Self {
            process,
            last: total,
            highest: total,
            fell: false,
        }
    }

    /// The mark once `process` reports `total`, and what that counts; none when it changes
    /// nothing worth a write.
    fn after(&self, process: Process, total: Spend) -> Option<(Self, Spend)> {
        let same_process = self.process == process;
        if size(total) < size(self.last) {
            // A lower total from the same process came late.
            return (!same_process).then(|| {
                let fallen = Self {
                    process,
                    last: total,
                    highest: self.highest,
                    fell: true,
                };
                (fallen, Spend::default())
            });
        }
        let rise = less(total, self.last);
        let small = rise.usd_micros < LEAST_USD_MICROS
            && Spend {
                usd_micros: 0,
                ..rise
            } == Spend::default();
        if same_process && small && !(self.fell && size(rise) > 0) {
            return None;
        }
        let counted = if size(total) >= size(self.highest) {
            less(total, self.highest)
        } else if self.fell || !same_process {
            // Below the highest, a new process's total may be an older one it restored.
            Spend::default()
        } else {
            // Once a process has reported a total above the last one on record, an older total it
            // then restores is counted again here. None has been seen to.
            rise
        };
        let mark = Self {
            process,
            last: total,
            highest: most(self.highest, total),
            fell: self.fell && size(rise) == 0,
        };
        Some((mark, counted))
    }
}

/// `spend` as one number to order two totals of a session by: a harness reports either dollars or
/// tokens.
fn size(spend: Spend) -> u64 {
    spend
        .usd_micros
        .saturating_add(spend.input_tokens)
        .saturating_add(spend.output_tokens)
}

fn each(a: Spend, b: Spend, of: impl Fn(u64, u64) -> u64) -> Spend {
    Spend {
        usd_micros: of(a.usd_micros, b.usd_micros),
        input_tokens: of(a.input_tokens, b.input_tokens),
        cached_input_tokens: of(a.cached_input_tokens, b.cached_input_tokens),
        cache_write_input_tokens: of(a.cache_write_input_tokens, b.cache_write_input_tokens),
        output_tokens: of(a.output_tokens, b.output_tokens),
    }
}

fn less(total: Spend, before: Spend) -> Spend {
    each(total, before, u64::saturating_sub)
}

fn most(a: Spend, b: Spend) -> Spend {
    each(a, b, u64::max)
}

/// The five columns of a spend from `row`, the first at `at`.
pub(crate) fn spend(row: &Row<'_>, at: usize) -> rusqlite::Result<Spend> {
    let column = |n: usize| {
        let value: i64 = row.get(at + n)?;
        u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(at + n, value))
    };
    Ok(Spend {
        usd_micros: column(0)?,
        input_tokens: column(1)?,
        cached_input_tokens: column(2)?,
        cache_write_input_tokens: column(3)?,
        output_tokens: column(4)?,
    })
}

struct Spender {
    name: Option<String>,
    harness: String,
    /// The model its launch named.
    model: Option<String>,
    process: Process,
}

impl Writer<'_> {
    /// Counts what `agent`'s harness says its session `session` has spent so far, adding what is
    /// new to the agent's `day` and the model in use: the one `spent` names, else its launch's.
    /// Answers whether it wrote anything; an agent the store doesn't
    /// have, or one on no terminal, counts nothing.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn count_spent(
        &self,
        agent: &AgentId,
        session: &str,
        spent: &Spent,
        day: Date,
    ) -> rusqlite::Result<bool> {
        let Some(spender) = self.spender(agent)? else {
            return Ok(false);
        };
        let before = self.mark(&spender.harness, session)?;
        let process = spender.process.clone();
        let after = match before {
            None => Some((Mark::first(process, spent.total), spent.fresh)),
            Some(mark) => mark.after(process, spent.total),
        };
        let Some((mark, counted)) = after else {
            return Ok(false);
        };
        self.set_mark(&spender.harness, session, &mark)?;
        if counted != Spend::default() {
            let model = spent.model.as_deref().or(spender.model.as_deref());
            self.add_cost(agent, &spender, model.unwrap_or_default(), counted, day)?;
        }
        Ok(true)
    }

    fn spender(&self, agent: &AgentId) -> rusqlite::Result<Option<Spender>> {
        self.tx
            .query_row(
                "SELECT a.name, a.harness, t.id, t.generation, a.model FROM agent_sessions a
                 JOIN terminals t ON t.id = a.terminal_id WHERE a.id = ?",
                [agent.as_str()],
                |row| {
                    Ok(Spender {
                        name: row.get(0)?,
                        harness: row.get(1)?,
                        process: Process {
                            terminal: row.get(2)?,
                            generation: row.get(3)?,
                        },
                        model: row.get(4)?,
                    })
                },
            )
            .optional()
    }

    fn mark(&self, harness: &str, session: &str) -> rusqlite::Result<Option<Mark>> {
        self.tx
            .query_row(
                "SELECT terminal_id, generation, fell,
                   usd_micros, input_tokens, cached_input_tokens, cache_write_input_tokens,
                   output_tokens,
                   highest_usd_micros, highest_input_tokens, highest_cached_input_tokens,
                   highest_cache_write_input_tokens, highest_output_tokens
                 FROM session_totals WHERE harness = ? AND session = ?",
                [harness, session],
                |row| {
                    Ok(Mark {
                        process: Process {
                            terminal: row.get(0)?,
                            generation: row.get(1)?,
                        },
                        fell: row.get(2)?,
                        last: spend(row, 3)?,
                        highest: spend(row, 8)?,
                    })
                },
            )
            .optional()
    }

    fn set_mark(&self, harness: &str, session: &str, mark: &Mark) -> rusqlite::Result<()> {
        let Mark {
            process,
            last,
            highest,
            fell,
        } = mark;
        self.tx.execute(
            "INSERT OR REPLACE INTO session_totals
               (harness, session, terminal_id, generation, fell,
                usd_micros, input_tokens, cached_input_tokens, cache_write_input_tokens,
                output_tokens,
                highest_usd_micros, highest_input_tokens, highest_cached_input_tokens,
                highest_cache_write_input_tokens, highest_output_tokens)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (
                harness,
                session,
                &process.terminal,
                process.generation,
                fell,
                int(last.usd_micros)?,
                int(last.input_tokens)?,
                int(last.cached_input_tokens)?,
                int(last.cache_write_input_tokens)?,
                int(last.output_tokens)?,
                int(highest.usd_micros)?,
                int(highest.input_tokens)?,
                int(highest.cached_input_tokens)?,
                int(highest.cache_write_input_tokens)?,
                int(highest.output_tokens)?,
            ),
        )?;
        Ok(())
    }

    fn add_cost(
        &self,
        agent: &AgentId,
        spender: &Spender,
        model: &str,
        counted: Spend,
        day: Date,
    ) -> rusqlite::Result<()> {
        let dollars = (counted.usd_micros > 0)
            .then(|| int(counted.usd_micros))
            .transpose()?;
        let tokens = |n: u64| dollars.is_none().then(|| int(n)).transpose();
        self.tx.execute(
            "INSERT INTO agent_costs
               (agent_id, agent_name, harness, day, model,
                usd_micros, input_tokens, cached_input_tokens, cache_write_input_tokens,
                output_tokens)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (agent_id, day, model) DO UPDATE SET
               agent_name = excluded.agent_name,
               usd_micros = usd_micros + excluded.usd_micros,
               input_tokens = input_tokens + excluded.input_tokens,
               cached_input_tokens = cached_input_tokens + excluded.cached_input_tokens,
               cache_write_input_tokens = cache_write_input_tokens
                 + excluded.cache_write_input_tokens,
               output_tokens = output_tokens + excluded.output_tokens",
            (
                agent.as_str(),
                &spender.name,
                &spender.harness,
                day.to_string(),
                model,
                dollars,
                tokens(counted.input_tokens)?,
                tokens(counted.cached_input_tokens)?,
                tokens(counted.cache_write_input_tokens)?,
                tokens(counted.output_tokens)?,
            ),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bazhen_core::cost::{Spend, Spent};
    use bazhen_protocol::ids::AgentId;
    use jiff::civil::{Date, date};

    use crate::Store;
    use crate::testing::TempDir;

    const CLAUDE: &str = "agent_0190000000007000800000000000000a";
    const OTHER: &str = "agent_0190000000007000800000000000000b";
    const CODEX: &str = "agent_0190000000007000800000000000000c";
    const DAY: Date = date(2026, 12, 23);

    /// A store with two Claude Code agents and a Codex one, each on a terminal of its own.
    fn store(dir: &TempDir) -> Store {
        let store = Store::open(&dir.db("costs.db")).unwrap();
        store
            .db
            .execute_batch(
                "INSERT INTO events (id, host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT 1, id, '2026-12-01T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_1', 'local', 1);",
            )
            .unwrap();
        for (agent, name, harness) in [
            (CLAUDE, "p-1", "claude-code"),
            (OTHER, "p-2", "claude-code"),
            (CODEX, "p-3", "codex"),
        ] {
            store
                .db
                .execute(
                    "INSERT INTO terminals (id, host_id, state, generation, kind, created_event_id,
                       updated_event_id)
                     SELECT 'term_' || ?, id, 'running', 0, 'agent', 1, 1 FROM host",
                    [name],
                )
                .unwrap();
            store
                .db
                .execute(
                    "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       name, terminal_id, created_event_id, updated_event_id)
                     VALUES (?1, 'env_1', ?2, 'p', '/', 'running', ?3, 'term_' || ?3, 1, 1)",
                    [agent, harness, name],
                )
                .unwrap();
        }
        store
    }

    fn respawn(store: &Store) {
        store
            .db
            .execute_batch("UPDATE terminals SET generation = generation + 1")
            .unwrap();
    }

    fn usd(usd_micros: u64) -> Spend {
        Spend {
            usd_micros,
            ..Spend::default()
        }
    }

    fn tokens(input_tokens: u64, cached_input_tokens: u64, output_tokens: u64) -> Spend {
        Spend {
            usd_micros: 0,
            input_tokens,
            cached_input_tokens,
            output_tokens,
            ..Spend::default()
        }
    }

    fn count(store: &mut Store, agent: &str, session: &str, spent: &Spent, day: Date) -> bool {
        let agent = AgentId::parse(agent).unwrap();
        store
            .write(|w| w.count_spent(&agent, session, spent, day))
            .unwrap()
    }

    /// Whether `total` dollars of the session `s-1` of the agent `CLAUDE` wrote anything.
    fn dollars(store: &mut Store, total: u64) -> bool {
        let spent = Spent {
            total: usd(total),
            ..Spent::default()
        };
        count(store, CLAUDE, "s-1", &spent, DAY)
    }

    /// Each row, its columns apart by a space, a NULL as `-`.
    fn costs(store: &Store) -> Vec<String> {
        store
            .db
            .prepare(
                "SELECT concat_ws(' ', agent_name, harness, day, ifnull(usd_micros, '-'),
                   ifnull(input_tokens, '-'), ifnull(cached_input_tokens, '-'),
                   ifnull(output_tokens, '-'))
                 FROM agent_costs ORDER BY agent_name, day",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn counts_each_rise_of_a_sessions_dollars_from_its_first_total_and_a_repeat_as_nothing() {
        let dir = TempDir::new("costs-rises");
        let mut store = store(&dir);
        let wrote = [1_000_000, 1_500_000, 1_500_000, 1_800_000].map(|t| dollars(&mut store, t));
        assert_eq!(
            (wrote, costs(&store)),
            (
                [true, true, false, true],
                vec!["p-1 claude-code 2026-12-23 800000 - - -".to_owned()]
            )
        );
    }

    #[test]
    fn leaves_a_rise_under_a_cent_for_a_later_report_to_count_with_its_own() {
        let dir = TempDir::new("costs-cent");
        let mut store = store(&dir);
        let wrote = [0, 9_999, 10_000].map(|t| dollars(&mut store, t));
        assert_eq!(
            (wrote, costs(&store)),
            (
                [true, false, true],
                vec!["p-1 claude-code 2026-12-23 10000 - - -".to_owned()]
            )
        );
    }

    #[test]
    fn takes_a_lower_total_from_the_same_process_as_one_that_came_late() {
        let dir = TempDir::new("costs-late");
        let mut store = store(&dir);
        let wrote = [0, 5_000_000, 3_000_000, 6_000_000].map(|t| dollars(&mut store, t));
        assert_eq!(
            (wrote, costs(&store)),
            (
                [true, true, false, true],
                vec!["p-1 claude-code 2026-12-23 6000000 - - -".to_owned()]
            )
        );
    }

    /// The dollars counted once a session at $5 is resumed in a new process that reports `totals`.
    fn resumed_reporting(totals: &[u64]) -> Vec<String> {
        let dir = TempDir::new("costs-resumed");
        let mut store = store(&dir);
        dollars(&mut store, 0);
        dollars(&mut store, 5_000_000);
        respawn(&store);
        for total in totals {
            dollars(&mut store, *total);
        }
        costs(&store)
    }

    #[test]
    fn counts_a_total_that_falls_in_a_new_process_and_comes_back_only_once() {
        let five = vec!["p-1 claude-code 2026-12-23 5000000 - - -".to_owned()];
        assert_eq!(
            [
                resumed_reporting(&[0, 5_000_000]),
                resumed_reporting(&[0, 3_000_000]),
                resumed_reporting(&[0, 140, 5_000_000]),
                resumed_reporting(&[5_000_000]),
            ],
            [five.clone(), five.clone(), five.clone(), five]
        );
    }

    #[test]
    fn counts_what_a_reset_session_spends_after_its_first_rise_and_above_its_highest_total() {
        assert_eq!(
            [
                resumed_reporting(&[0, 1_000_000, 1_500_000]),
                resumed_reporting(&[0, 5_250_000]),
            ],
            [
                vec!["p-1 claude-code 2026-12-23 5500000 - - -".to_owned()],
                vec!["p-1 claude-code 2026-12-23 5250000 - - -".to_owned()],
            ]
        );
    }

    #[test]
    fn counts_nothing_of_an_older_total_a_new_process_restores_above_the_last_one() {
        let dir = TempDir::new("costs-restored");
        let mut store = store(&dir);
        for totals in [&[0, 5_000_000][..], &[0, 500_000, 1_000_000], &[3_000_000]] {
            for total in totals {
                dollars(&mut store, *total);
            }
            respawn(&store);
        }
        assert_eq!(costs(&store), ["p-1 claude-code 2026-12-23 5500000 - - -"]);
    }

    #[test]
    fn counts_a_session_that_moves_to_another_agent_from_where_the_first_left_it() {
        let dir = TempDir::new("costs-moved");
        let mut store = store(&dir);
        dollars(&mut store, 0);
        dollars(&mut store, 2_000_000);
        let spent = Spent {
            total: usd(2_500_000),
            ..Spent::default()
        };
        count(&mut store, OTHER, "s-1", &spent, DAY);
        assert_eq!(
            costs(&store),
            [
                "p-1 claude-code 2026-12-23 2000000 - - -",
                "p-2 claude-code 2026-12-23 500000 - - -",
            ]
        );
    }

    #[test]
    fn counts_only_what_is_new_of_a_threads_first_tokens_then_each_rise_on_the_day_it_comes() {
        let dir = TempDir::new("costs-tokens");
        let mut store = store(&dir);
        let next = DAY.tomorrow().unwrap();
        for (total, fresh, day) in [
            (tokens(50, 20, 25), tokens(10, 4, 5), DAY),
            (tokens(60, 25, 30), tokens(10, 5, 5), DAY),
            (tokens(61, 25, 30), tokens(1, 0, 0), next),
        ] {
            let spent = Spent {
                model: None,
                total,
                fresh,
            };
            count(&mut store, CODEX, "t-1", &spent, day);
        }
        assert_eq!(
            costs(&store),
            [
                "p-3 codex 2026-12-23 - 20 9 10",
                "p-3 codex 2026-12-24 - 1 0 0",
            ]
        );
    }

    #[test]
    fn adds_up_the_tokens_a_day_wrote_to_the_cache() {
        let dir = TempDir::new("costs-cache-writes");
        let mut store = store(&dir);
        for (total, fresh) in [(4, 4), (7, 3), (12, 5)] {
            let wrote = |cache_write_input_tokens| Spend {
                cache_write_input_tokens,
                ..tokens(10 * total, 0, 0)
            };
            let spent = Spent {
                model: None,
                total: wrote(total),
                fresh: wrote(fresh),
            };
            count(&mut store, CODEX, "t-1", &spent, DAY);
        }
        assert_eq!(by_model(&store), ["[] - 120 12"]);
    }

    /// Each row's model, dollars, input tokens and tokens written to the cache, as `costs` gives
    /// them, the model in brackets.
    fn by_model(store: &Store) -> Vec<String> {
        store
            .db
            .prepare(
                "SELECT concat_ws(' ', '[' || model || ']', ifnull(usd_micros, '-'),
                   ifnull(input_tokens, '-'), ifnull(cache_write_input_tokens, '-'))
                 FROM agent_costs ORDER BY agent_name, model",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn counts_each_rise_to_the_model_its_report_names_else_the_launchs_else_to_none() {
        let dir = TempDir::new("costs-models");
        let mut store = store(&dir);
        let name = |store: &Store, agent: &str, model: &str| {
            store
                .db
                .execute(
                    "UPDATE agent_sessions SET model = ? WHERE id = ?",
                    [model, agent],
                )
                .unwrap();
        };
        name(&store, CLAUDE, "opus");
        for (model, total) in [("a", 0), ("a", 100_000), ("b", 300_000), ("a", 700_000)] {
            let spent = Spent {
                model: Some(model.to_owned()),
                total: usd(total),
                fresh: Spend::default(),
            };
            count(&mut store, CLAUDE, "s-1", &spent, DAY);
        }
        let wrote = |input_tokens, cache_write_input_tokens| Spend {
            input_tokens,
            cache_write_input_tokens,
            ..Spend::default()
        };
        for (total, fresh) in [(wrote(10, 4), wrote(10, 4)), (wrote(12, 5), wrote(2, 1))] {
            let spent = Spent {
                model: None,
                total,
                fresh,
            };
            count(&mut store, CODEX, "t-1", &spent, DAY);
            name(&store, CODEX, "gpt");
        }
        assert_eq!(
            by_model(&store),
            [
                "[a] 500000 - -",
                "[b] 200000 - -",
                "[] - 10 4",
                "[gpt] - 2 1",
            ]
        );
    }

    #[test]
    fn counts_nothing_for_an_agent_the_store_doesnt_have() {
        let dir = TempDir::new("costs-stranger");
        let mut store = store(&dir);
        let spent = Spent {
            model: None,
            total: tokens(10, 0, 5),
            fresh: tokens(10, 0, 5),
        };
        let stranger = "agent_0190000000007000800000000000000d";
        assert_eq!(
            (
                count(&mut store, stranger, "t-1", &spent, DAY),
                costs(&store)
            ),
            (false, vec![])
        );
    }

    mod properties {
        use proptest::prelude::*;

        use super::super::{LEAST_USD_MICROS, Mark, Process, size};
        use super::usd;

        proptest! {
            #[test]
            fn never_counts_more_than_its_totals_rose_nor_a_return_to_the_highest_twice(
                reports in prop::collection::vec((0_i64..3, 0_u64..200_000), 1..40),
            ) {
                let process = |generation| Process { terminal: "t".to_owned(), generation };
                let mut reports = reports.into_iter();
                let (generation, first) = reports.next().unwrap();
                let mut mark = Mark::first(process(generation), usd(first));
                let (mut before, mut rose, mut highest) = (first, 0, first);
                let mut last = generation;
                for (generation, total) in reports {
                    let moved = std::mem::replace(&mut last, generation) != generation;
                    let counted = mark.after(process(generation), usd(total)).map(|(next, counted)| {
                        mark = next;
                        size(counted)
                    });
                    let counted = counted.unwrap_or_default();
                    rose += total.saturating_sub(before);
                    prop_assert!(counted <= rose, "{counted} of {rose}");
                    rose -= counted;
                    if moved || total >= highest {
                        // Less than a cent of what rose before may still be uncounted.
                        let new = total.saturating_sub(highest);
                        prop_assert!(counted < new + LEAST_USD_MICROS);
                    }
                    before = total;
                    highest = highest.max(total);
                }
            }
        }
    }
}
