//! `--shard k/n`: one of `n` runs of falsify that between them judge each of the branch's new Rust
//! tests once, each verdict as a run without `--shard` reaches it.
//!
//! A test's verdict depends only on runs of that test: the breaks its `Control:` lines name, and
//! the mutants, which run in a fixed order whatever tests wait on them. So tests that share a
//! break go to one shard together, and the tests the mutants judge go to shard 1, which alone runs
//! the mutants, the TypeScript half and what falsify says of the branch as a whole. The other
//! groups go, most breaks first, to the shard with the fewest breaks so far.

use std::collections::{BTreeMap, BTreeSet};

use crate::ledger::sha256_hex;

/// Shards one run is split into, at most.
pub const MAX_SHARDS: usize = 8;

/// The shard a run judges: the `index`th of `count`, counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shard {
    pub index: usize,
    pub count: usize,
}

impl Shard {
    /// `k/n`, with 1 <= k <= n <= [`MAX_SHARDS`].
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (index, count) = text.split_once('/')?;
        let number = |s: &str| {
            (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse::<usize>().ok())
                .flatten()
        };
        let (index, count) = (number(index)?, number(count)?);
        (1 <= index && index <= count && count <= MAX_SHARDS).then_some(Self { index, count })
    }

    /// Whether this is the shard that judges the branch as a whole.
    #[must_use]
    pub fn is_first(self) -> bool {
        self.index == 1
    }
}

/// The shard, from 1, that judges each of `tests`, by key, where `breaks` holds the keys each
/// break judges. Every shard computes the same assignment from the same branch.
#[must_use]
pub fn assign(
    tests: &[String],
    breaks: &[BTreeSet<String>],
    count: usize,
) -> BTreeMap<String, usize> {
    let count = count.max(1);
    // Tests that share a break, merged: each group with how many breaks it runs.
    let mut groups: Vec<(BTreeSet<String>, usize)> = Vec::new();
    for judged in breaks {
        let mut merged = (judged.clone(), 1);
        groups.retain(|(keys, runs)| {
            if keys.is_disjoint(judged) {
                return true;
            }
            merged.0.extend(keys.iter().cloned());
            merged.1 += runs;
            false
        });
        groups.push(merged);
    }
    groups.sort_by(|(a, a_runs), (b, b_runs)| {
        b_runs.cmp(a_runs).then_with(|| a.first().cmp(&b.first()))
    });
    // Each shard's breaks so far, by shard from 1; the least loaded is the first of the least.
    let mut load: Vec<(usize, usize)> = (1..=count).map(|shard| (0, shard)).collect();
    let mut shard_of = BTreeMap::new();
    for (keys, runs) in groups {
        let Some(least) = load.iter_mut().min() else {
            break;
        };
        least.0 += runs;
        let shard = least.1;
        for key in keys {
            shard_of.insert(key, shard);
        }
    }
    for test in tests {
        shard_of.entry(test.clone()).or_insert(1);
    }
    shard_of.retain(|key, _| tests.contains(key));
    shard_of
}

/// What every shard of a run computes from its own listings and must agree on: each new Rust
/// test's shard and whether breaks or the mutants judge it, and each new test the default filter
/// leaves out. One line each, sorted, so the same listings give the same text in any order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assignment {
    lines: BTreeSet<String>,
}

impl Assignment {
    /// The assignment of `shard_of`, where `by_breaks` holds the tests a break judges, and of the
    /// `skipped` tests.
    #[must_use]
    pub fn of(
        shard_of: &BTreeMap<String, usize>,
        by_breaks: &BTreeSet<String>,
        skipped: &[String],
    ) -> Self {
        let tests = shard_of.iter().map(|(key, shard)| {
            let by = if by_breaks.contains(key) {
                "breaks"
            } else {
                "mutants"
            };
            format!("test {shard} {by} {key}")
        });
        let skipped = skipped.iter().map(|key| format!("skipped {key}"));
        Self {
            lines: tests.chain(skipped).collect(),
        }
    }

    /// One line each of `lines`, as the cut's mutants give theirs.
    #[must_use]
    pub fn of_lines(lines: impl IntoIterator<Item = String>) -> Self {
        Self {
            lines: lines.into_iter().collect(),
        }
    }

    /// This assignment with `other`'s lines too, if there is one.
    #[must_use]
    pub fn joined(mut self, other: Option<Self>) -> Self {
        self.lines.extend(other.into_iter().flat_map(|o| o.lines));
        self
    }

    /// The assignment a ledger wrote as [`Assignment::text`].
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        Self {
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.lines.iter().fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        })
    }

    /// The sha256 of [`Assignment::text`], in hex.
    #[must_use]
    pub fn digest(&self) -> String {
        sha256_hex(self.text().as_bytes())
    }

    /// The new tests the mutants judge.
    pub fn by_mutants(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().filter_map(|line| {
            let mut words = line.splitn(4, ' ');
            let judged = words.next() == Some("test") && words.nth(1) == Some("mutants");
            judged.then(|| words.next()).flatten()
        })
    }

    /// The cut's mutants, by index: the shard that tries each, and its name.
    #[must_use]
    pub fn mutants(&self) -> BTreeMap<usize, (usize, &str)> {
        self.lines
            .iter()
            .filter_map(|line| {
                let mut words = line.splitn(4, ' ');
                if words.next() != Some("mutant") {
                    return None;
                }
                let index = words.next()?.parse().ok()?;
                let shard = words.next()?.parse().ok()?;
                Some((index, (shard, words.next()?)))
            })
            .collect()
    }

    /// The lines of this assignment `other` lacks.
    pub fn lacking_in<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = &'a str> {
        self.lines.difference(&other.lines).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(words: &[&str]) -> BTreeSet<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn tests(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn reads_k_of_n_with_k_from_one_to_n() {
        let shard = |index, count| Some(Shard { index, count });
        assert_eq!(Shard::parse("1/3"), shard(1, 3));
        assert_eq!(Shard::parse("3/3"), shard(3, 3));
        assert_eq!(Shard::parse("1/1"), shard(1, 1));
        assert_eq!(Shard::parse("8/8"), shard(8, 8));
        for bad in [
            "0/3", "4/3", "1/9", "1/0", "/3", "1/", "13", "a/3", "1/3x", "+1/3", " 1/3", "",
        ] {
            assert_eq!(Shard::parse(bad), None, "{bad:?}");
        }
        assert!(Shard::parse("1/2").is_some_and(Shard::is_first));
        assert!(!Shard::parse("2/2").is_some_and(Shard::is_first));
    }

    #[test]
    fn puts_tests_that_share_a_break_on_one_shard_and_the_mutants_tests_on_the_first() {
        let all = tests(&["a", "b", "c", "d", "m"]);
        // a and b share the first break, b and c the second: one group of three tests.
        let breaks = [keys(&["a", "b"]), keys(&["b", "c"]), keys(&["d"])];
        let shard_of = assign(&all, &breaks, 3);
        assert_eq!(shard_of["a"], shard_of["b"]);
        assert_eq!(shard_of["b"], shard_of["c"]);
        assert_ne!(shard_of["a"], shard_of["d"]);
        assert_eq!(shard_of["m"], 1);
        assert_eq!(shard_of.len(), all.len());
    }

    #[test]
    fn gives_each_group_most_breaks_first_to_the_shard_with_fewest_breaks_ties_to_the_lower() {
        let all = tests(&["p", "q", "r", "s", "t"]);
        let breaks = [
            keys(&["p"]),
            keys(&["q"]),
            keys(&["q"]),
            keys(&["r"]),
            keys(&["s"]),
            keys(&["t"]),
        ];
        // q runs two breaks and goes first, to shard 1; p, r, s and t one each, by key: p to 2,
        // r to 3, s to 2 and t to 3, where shard 1's two breaks make it the fullest.
        let shard_of = assign(&all, &breaks, 3);
        assert_eq!(
            shard_of,
            [("p", 2), ("q", 1), ("r", 3), ("s", 2), ("t", 3)]
                .map(|(k, v)| (k.to_owned(), v))
                .into()
        );
        // One shard takes everything.
        assert!(assign(&all, &breaks, 1).values().all(|&s| s == 1));
    }

    #[test]
    fn names_only_the_tests_it_was_given() {
        let shard_of = assign(&tests(&["a"]), &[keys(&["a", "gone"])], 2);
        assert_eq!(shard_of, [("a".to_owned(), 1)].into());
    }
}
