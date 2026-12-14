//! The mutants of a sharded run, spread over its shards. Each shard tries its share of the cut
//! against every test the mutants judge, and keeps what each test came to there. Gather merges
//! them: a test some shard's mutant killed is killed by the cut's first mutant to kill it, which
//! is the one a run without shards would have credited, since that run tries the same cut in
//! turn.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::rust_half::{counted, seconds, span};

/// What one shard's mutants came to for a test the mutants judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "was")]
pub enum Here {
    /// The cut's mutant `index`, named `by`, killed it.
    Killed { index: usize, by: String },
    /// It passed unmutated, and none of this shard's mutants killed it.
    Survived,
    /// A port, not the mutants, judged it, as every shard finds.
    Settled,
    /// It didn't pass unmutated here, so no mutant ran against it; `why` is its verdict's note.
    NotRun { why: String },
}

/// What a shard's mutant runs came to, from which a test none killed is told why.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub diff_empty: bool,
    /// How many mutants the listing has.
    pub listed: usize,
    /// The listing goes on past the cut.
    pub rest: bool,
    pub max_mutants: usize,
    /// The listing's mutants up to the last one the shard tried.
    pub tried: usize,
    pub past_deadline: bool,
    pub deadline_ms: u64,
    /// The mutants whose runs hit their limit.
    pub timed_out: Vec<String>,
    /// The limit on each run under a mutant, in ms.
    pub run_ms: u64,
}

impl Facts {
    /// Why no mutant failed a test that passed unmutated, when the source changed and has
    /// mutants: the deadline, the cap, or neither.
    #[must_use]
    pub fn unkilled(&self) -> String {
        let hit_cap = match self.timed_out.len() {
            0 => String::new(),
            n => format!(
                ", and the runs of {} hit their {} s limit",
                counted(n, "mutant"),
                seconds(self.run_ms)
            ),
        };
        if self.past_deadline {
            format!(
                "no mutant failed it on an assertion before the Rust half's {} deadline, after {} \
                 of the change's {}{hit_cap}",
                span(Duration::from_millis(self.deadline_ms)),
                self.tried,
                counted(self.listed, "mutant"),
            )
        } else if self.rest {
            format!(
                "no mutant failed it on an assertion within the first {}{hit_cap}",
                self.max_mutants
            )
        } else {
            format!("no mutant of the change failed it on an assertion{hit_cap}")
        }
    }

    /// Why no mutant failed a test that passed unmutated, as a run without shards says it.
    fn why_unkilled(&self) -> String {
        if self.diff_empty {
            "no Rust source changed".to_owned()
        } else if self.listed == 0 {
            "the change has no code to mutate".to_owned()
        } else {
            self.unkilled()
        }
    }

    /// The shards' facts as one run's: past the deadline if any shard was, as far through the
    /// listing as the furthest, and every mutant whose runs hit their limit.
    fn merged<'a>(all: impl Iterator<Item = &'a Self>) -> Self {
        let mut merged = Self::default();
        let mut timed_out = BTreeSet::new();
        for f in all {
            merged = Self {
                tried: merged.tried.max(f.tried),
                past_deadline: merged.past_deadline || f.past_deadline,
                run_ms: merged.run_ms.max(f.run_ms),
                timed_out: Vec::new(),
                ..f.clone()
            };
            timed_out.extend(f.timed_out.iter().cloned());
        }
        merged.timed_out = timed_out.into_iter().collect();
        merged
    }
}

/// A shard's account of the tests the mutants judge, by key, and of its mutant runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantShare {
    pub records: BTreeMap<String, Here>,
    pub facts: Facts,
}

/// What the shards' mutants came to together, each a line as falsify says a verdict, and whether
/// any of them fails the run. `shares` is each shard's, by its number; shard 1 owns every test
/// the mutants judge, and has already told and failed on any verdict but theirs.
#[must_use]
pub fn merged(shares: &BTreeMap<usize, &MutantShare>) -> (Vec<String>, bool) {
    let facts = Facts::merged(shares.values().map(|s| &s.facts));
    let tests: BTreeSet<&String> = shares.values().flat_map(|s| s.records.keys()).collect();
    let mut lines = Vec::new();
    let mut failed = false;
    for key in tests {
        let here = |shard: &usize| shares.get(shard).and_then(|s| s.records.get(key));
        let killed = shares
            .keys()
            .filter_map(|shard| match here(shard)? {
                Here::Killed { index, by } => Some((*index, by)),
                _ => None,
            })
            .min();
        let not_run = shares.keys().find_map(|shard| match here(shard)? {
            Here::NotRun { why } => Some((*shard, why)),
            _ => None,
        });
        let settled = shares
            .keys()
            .any(|shard| matches!(here(shard), Some(Here::Settled)));
        let (word, note) = match (killed, not_run) {
            (Some((_, by)), _) => ("KILLED", format!(" (by {by})")),
            _ if settled => continue,
            (None, Some((shard, why))) => ("INVALID", format!(" (on shard {shard}:{why})")),
            (None, None) => (
                "INVALID",
                format!(" (Rust: {}; needs a control)", facts.why_unkilled()),
            ),
        };
        failed |= word == "INVALID";
        lines.push(format!("  {word:<8} {key}{note}"));
    }
    (lines, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(records: &[(&str, Here)], facts: Facts) -> MutantShare {
        MutantShare {
            records: records
                .iter()
                .map(|(k, h)| ((*k).to_owned(), h.clone()))
                .collect(),
            facts,
        }
    }

    fn killed(index: usize, by: &str) -> Here {
        Here::Killed {
            index,
            by: by.to_owned(),
        }
    }

    fn facts() -> Facts {
        Facts {
            listed: 9,
            max_mutants: 100,
            deadline_ms: 3_600_000,
            run_ms: 60_000,
            ..Facts::default()
        }
    }

    #[test]
    fn credits_a_test_to_the_cut_s_first_mutant_to_kill_it_on_any_shard() {
        let one = share(
            &[
                ("t a", Here::Survived),
                ("t b", killed(3, "m3")),
                ("t c", Here::Settled),
            ],
            facts(),
        );
        let two = share(
            &[
                ("t a", killed(4, "m4")),
                ("t b", killed(1, "m1")),
                ("t c", Here::Settled),
            ],
            facts(),
        );
        let three = share(
            &[
                ("t a", killed(2, "m2")),
                ("t b", Here::Survived),
                ("t c", Here::Settled),
            ],
            facts(),
        );
        let shares = BTreeMap::from([(1, &one), (2, &two), (3, &three)]);
        assert_eq!(
            merged(&shares),
            (
                vec![
                    "  KILLED   t a (by m2)".to_owned(),
                    "  KILLED   t b (by m1)".to_owned(),
                ],
                false
            )
        );
    }

    #[test]
    fn fails_a_test_no_shard_killed_with_why_from_every_shard_s_runs() {
        let mut late = facts();
        late.past_deadline = true;
        late.tried = 7;
        late.timed_out = vec!["m5".to_owned()];
        let one = share(&[("t a", Here::Survived)], facts());
        let two = share(&[("t a", Here::Survived)], late);
        let (lines, failed) = merged(&BTreeMap::from([(1, &one), (2, &two)]));
        assert!(failed);
        assert_eq!(
            lines,
            [
                "  INVALID  t a (Rust: no mutant failed it on an assertion before the Rust half's \
              60 min deadline, after 7 of the change's 9 mutants, and the runs of 1 mutant hit \
              their 60 s limit; needs a control)"
            ]
        );
        let mut capped = facts();
        capped.rest = true;
        let three = share(&[("t a", Here::Survived)], capped);
        assert_eq!(
            merged(&BTreeMap::from([(1, &one), (3, &three)])).0,
            [
                "  INVALID  t a (Rust: no mutant failed it on an assertion within the first 100; \
              needs a control)"
            ]
        );
    }

    #[test]
    fn fails_a_test_a_shard_couldn_t_run_naming_the_shard_unless_a_mutant_killed_it() {
        let why = " (Rust: fails or doesn't run unmutated; needs a control)".to_owned();
        let one = share(&[("t a", Here::Survived), ("t b", Here::Survived)], facts());
        let two = share(
            &[
                ("t a", Here::NotRun { why: why.clone() }),
                ("t b", Here::NotRun { why }),
            ],
            facts(),
        );
        let three = share(
            &[("t a", Here::Survived), ("t b", killed(0, "m0"))],
            facts(),
        );
        let (lines, failed) = merged(&BTreeMap::from([(1, &one), (2, &two), (3, &three)]));
        assert!(failed);
        assert_eq!(
            lines,
            [
                "  INVALID  t a (on shard 2: (Rust: fails or doesn't run unmutated; needs a \
                 control))",
                "  KILLED   t b (by m0)",
            ]
        );
    }
}
