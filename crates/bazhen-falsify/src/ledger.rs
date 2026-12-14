//! What each shard of a sharded run leaves for the required check: a ledger, and the falsify that
//! wrote it. `falsify gather <half> <dir>` reads the ledgers of one half's shards and passes only
//! when every shard ran once, each judged the same commit with the same falsify, each passed, and
//! all of them computed the same assignment (`crate::shard::Assignment`) from their own listings.
//! A listing that differs on one runner would otherwise leave a test judged twice or nowhere, with
//! every shard green.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use bazhen_rails::Env;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::rust_half::{Unjudged, git};
use crate::shard::{Assignment, MAX_SHARDS, Shard};
use crate::spread::{Here, MutantShare, merged};
use crate::vitest_half::{BranchJudged, Judging};

/// The ledger's file, in the folder `--ledger` names.
pub const LEDGER_FILE: &str = "ledger.json";
/// The falsify that wrote the ledger, copied beside shard 1's: the half's gather runs it, and
/// fails without shard 1's ledger anyway.
pub const BINARY_FILE: &str = "falsify";

/// Which falsify judged: the branch's own, or the base's judging a branch that changes falsify.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Half {
    Head,
    Base,
}

impl Half {
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "head" => Some(Self::Head),
            "base" => Some(Self::Base),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Base => "base",
        }
    }
}

/// One shard's account of its run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub half: Half,
    pub shard: usize,
    pub of: usize,
    /// The commit judged.
    pub judged: String,
    /// The commit falsify was built from.
    pub falsify: String,
    /// The sha256 of `rustc -vV` in the tree falsify was built from, in hex: shards of one
    /// commit and toolchain judge alike, though a runner's linker may make another binary.
    pub toolchain: String,
    /// The code the shard exited with.
    pub code: u8,
    /// [`Assignment::text`].
    pub assignment: String,
    /// What the shard's mutants came to for each test they judge, when any do.
    pub mutants: Option<MutantShare>,
}

impl Ledger {
    /// The ledger of `shard`'s run, which judged `judged` and exited `code`, written by falsify
    /// built from `falsify` with the toolchain that hashes to `toolchain`.
    #[must_use]
    pub fn of(
        shard: Shard,
        (judged, falsify): (&str, &str),
        toolchain: &str,
        code: u8,
        assignment: &Assignment,
    ) -> Self {
        Self {
            half: if judged == falsify {
                Half::Head
            } else {
                Half::Base
            },
            shard: shard.index,
            of: shard.count,
            judged: judged.to_owned(),
            falsify: falsify.to_owned(),
            toolchain: toolchain.to_owned(),
            code,
            assignment: assignment.text(),
            mutants: None,
        }
    }

    /// The ledger of a base shard when the branch changes none of `compared`, falsify's files, so
    /// the base's falsify had nothing to judge: it passed, and its assignment is the files it
    /// compared, which every shard compares alike.
    #[must_use]
    pub fn unneeded(
        shard: Shard,
        (judged, base): (&str, &str),
        toolchain: &str,
        compared: &[String],
    ) -> Self {
        let lines = compared.iter().map(|file| format!("unchanged {file}"));
        Self::of(
            shard,
            (judged, base),
            toolchain,
            0,
            &Assignment::of_lines(lines),
        )
    }
}

/// The sha256 of `bytes`, in hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// The program running, as its bytes: on Linux by `/proc/self/exe`, which still reads once
/// `scripts/xtask.sh`'s link to it is removed.
///
/// # Errors
///
/// It can't be read.
pub fn own_binary() -> io::Result<Vec<u8>> {
    if cfg!(target_os = "linux") {
        fs::read("/proc/self/exe")
    } else {
        fs::read(std::env::current_exe()?)
    }
}

/// Writes `ledger` into `dir`, made if it isn't there, and for shard 1 `binary`, the falsify that
/// wrote it.
///
/// # Errors
///
/// Either couldn't be written.
pub fn write(dir: &Path, ledger: &Ledger, binary: &[u8]) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    if ledger.shard == 1 {
        fs::write(dir.join(BINARY_FILE), binary)?;
    }
    let json = serde_json::to_string_pretty(ledger).map_err(io::Error::other)?;
    fs::write(dir.join(LEDGER_FILE), json + "\n")
}

/// `judged`'s code, once its ledger, and the falsify built from `rail_root` that wrote it, are
/// in the folder `judging` names, if it names one.
///
/// # Errors
///
/// falsify's commit, binary or toolchain can't be read, or the ledger can't be written.
pub fn keep(
    rail_root: &Path,
    env: &Env,
    judging: &Judging,
    judged: &BranchJudged,
) -> Result<u8, Unjudged> {
    let (Some(dir), Some(shard)) = (&judging.ledger, judging.shard) else {
        return Ok(judged.code);
    };
    let falsify = git(&["rev-parse", "HEAD"], rail_root, env)?;
    let binary = own_binary()?;
    let toolchain = toolchain_of(rail_root, env)?;
    let ledger = Ledger {
        mutants: judged.mutants.clone(),
        ..Ledger::of(
            shard,
            (&judged.head, falsify.trim_end()),
            &toolchain,
            judged.code,
            &judged.assignment,
        )
    };
    write(dir, &ledger, &binary)?;
    Ok(judged.code)
}

/// The sha256 of `rustc -vV` in `dir`, as its toolchain file picks it, in hex: a ledger's
/// toolchain.
///
/// # Errors
///
/// rustc couldn't run there.
pub fn toolchain_of(dir: &Path, env: &Env) -> Result<String, Unjudged> {
    let out = Command::new("rustc")
        .arg("-vV")
        .current_dir(dir)
        .env_clear()
        .envs(env.iter())
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(Unjudged::Refused(format!(
            "falsify: rustc -vV failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(sha256_hex(&out.stdout))
}

/// Reads the ledger in each folder in `dir`, by the folder's name.
///
/// # Errors
///
/// `dir` can't be listed, or a folder holds no ledger falsify can read, which it names. None, when
/// `dir` isn't there: no shard's artifact was found to download.
pub fn read_all(dir: &Path) -> Result<BTreeMap<String, Ledger>, String> {
    if !dir.exists() {
        return Ok(BTreeMap::new());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("falsify: gather can't list {}: {e}", dir.display()))?;
    let mut ledgers = BTreeMap::new();
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("falsify: gather can't list {}: {e}", dir.display()))?;
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let read = fs::read_to_string(entry.path().join(LEDGER_FILE))
            .map_err(|e| format!("falsify: {name} holds no ledger gather can read: {e}"))?;
        let ledger = serde_json::from_str(&read)
            .map_err(|e| format!("falsify: {name}'s ledger isn't one falsify wrote: {e}"))?;
        ledgers.insert(name, ledger);
    }
    Ok(ledgers)
}

/// What gathering one half's ledgers came to: the code to exit with, and what to say.
#[derive(Debug, PartialEq, Eq)]
pub struct Gathered {
    pub code: u8,
    pub said: Vec<String>,
}

/// Judges `half`'s ledgers, by the folder each came from: one ledger of each shard of the run,
/// all of the half, of one commit, one falsify and one toolchain, each passing, and all with
/// shard 1's assignment. A shard the matrix ran twice leaves one ledger, the artifact's later
/// upload: that the matrix runs each shard once is the standards check's, not gather's.
#[must_use]
pub fn gather(half: Half, ledgers: &BTreeMap<String, Ledger>) -> Gathered {
    if ledgers.is_empty() {
        return failed(vec![no_ledgers(half)]);
    }
    let mut wrong = Vec::new();
    let Some(first) = ledgers.values().find(|l| l.shard == 1) else {
        return failed(vec![format!(
            "falsify: no ledger of the {}'s shard 1 among {}",
            half.word(),
            counted_ledgers(ledgers.len())
        )]);
    };
    let of = first.of;
    if !(1..=MAX_SHARDS).contains(&of) {
        wrong.push(format!("falsify: shard 1's ledger names {of} shards"));
    }
    for (name, l) in ledgers {
        let who = format!("{name} (shard {}/{})", l.shard, l.of);
        if l.half != half {
            wrong.push(format!(
                "falsify: {who} is the {}'s, not the {}'s",
                l.half.word(),
                half.word()
            ));
        }
        if l.of != of {
            wrong.push(format!(
                "falsify: {who} names {} shards, shard 1 {of}",
                l.of
            ));
        }
        if l.judged != first.judged || l.falsify != first.falsify {
            wrong.push(format!(
                "falsify: {who} judged {} with the falsify of {}, shard 1 {} with that of {}: a \
                 ledger of another commit or attempt",
                short(&l.judged),
                short(&l.falsify),
                short(&first.judged),
                short(&first.falsify)
            ));
        }
        if l.toolchain != first.toolchain {
            wrong.push(format!(
                "falsify: {who} was built with another Rust toolchain than shard 1's"
            ));
        }
        if l.code != 0 {
            wrong.push(format!("falsify: {who} exited {}", l.code));
        }
    }
    for shard in 1..=of {
        let n = ledgers.values().filter(|l| l.shard == shard).count();
        if n != 1 {
            wrong.push(format!(
                "falsify: {} of shard {shard}/{of}: each shard must leave one",
                counted_ledgers(n)
            ));
        }
    }
    let expected = Assignment::from_text(&first.assignment);
    for (name, l) in ledgers.iter().filter(|(_, l)| l.shard != 1) {
        let theirs = Assignment::from_text(&l.assignment);
        if theirs == expected {
            continue;
        }
        let mut lines = vec![format!(
            "falsify: {name} (shard {}/{}) assigned the new Rust tests otherwise than shard 1, \
             from listings that differ:",
            l.shard, l.of
        )];
        lines.extend(
            theirs
                .lacking_in(&expected)
                .map(|line| format!("  + {line}")),
        );
        lines.extend(
            expected
                .lacking_in(&theirs)
                .map(|line| format!("  - {line}")),
        );
        wrong.push(lines.join("\n"));
    }
    if !wrong.is_empty() {
        return failed(wrong);
    }
    let agree = format!(
        "falsify: the {}'s {of} shards agree on the assignment {} of {}",
        half.word(),
        expected.digest().get(..12).unwrap_or_default(),
        short(&first.judged)
    );
    with_mutants(agree, &expected, ledgers)
}

/// `said`, and the verdicts of the tests the mutants judge, by every shard's mutants together:
/// failing if any is INVALID, if a shard says nothing of one `assigned` to the mutants, as each
/// shard tries its mutants against all of them, or if a shard credits a kill to a mutant that
/// `assigned` doesn't give it by that name.
fn with_mutants(
    agree: String,
    assigned: &Assignment,
    ledgers: &BTreeMap<String, Ledger>,
) -> Gathered {
    let unrecorded: Vec<String> = ledgers
        .iter()
        .flat_map(|(name, l)| {
            assigned
                .by_mutants()
                .filter(|key| {
                    !l.mutants
                        .as_ref()
                        .is_some_and(|m| m.records.contains_key(*key))
                })
                .map(move |key| {
                    format!(
                        "falsify: {name} (shard {}/{}) records nothing its mutants came to for \
                         {key}, which the mutants judge",
                        l.shard, l.of
                    )
                })
        })
        .collect();
    let cut = &assigned.mutants();
    let misrecorded = ledgers.iter().flat_map(|(name, l)| {
        let records = l.mutants.iter().flat_map(|m| &m.records);
        records.filter_map(move |(key, here)| {
            let Here::Killed { index, by } = here else {
                return None;
            };
            let given = cut.get(index);
            (given != Some(&(l.shard, by.as_str()))).then(|| {
                let given = given.map_or_else(
                    || "no mutant of the cut".to_owned(),
                    |(shard, named)| format!("mutant {index}, {named}, of shard {shard}"),
                );
                format!(
                    "falsify: {name} (shard {}/{}) credits {key}'s kill to mutant {index}, {by}, \
                     where the assignment has {given}",
                    l.shard, l.of
                )
            })
        })
    });
    let wrong: Vec<String> = unrecorded.into_iter().chain(misrecorded).collect();
    if !wrong.is_empty() {
        return failed(wrong);
    }
    let mut said = vec![agree];
    let shares: BTreeMap<usize, &MutantShare> = ledgers
        .values()
        .filter_map(|l| Some((l.shard, l.mutants.as_ref()?)))
        .collect();
    if shares.values().all(|s| s.records.is_empty()) {
        return Gathered { code: 0, said };
    }
    let (lines, invalid) = merged(&shares);
    said.push(format!(
        "falsify: the tests the mutants judge, by the {} shards' mutants together:",
        shares.len()
    ));
    said.extend(lines);
    Gathered {
        code: u8::from(invalid),
        said,
    }
}

/// What gather says when it finds no ledger of `half` at all.
fn no_ledgers(half: Half) -> String {
    format!(
        "falsify: no ledger of the {}'s shards: the shards' artifacts may have expired, as they \
         are kept 7 days. Re-run all of falsify's legs, not only this check.",
        half.word()
    )
}

fn failed(said: Vec<String>) -> Gathered {
    Gathered { code: 1, said }
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

fn counted_ledgers(n: usize) -> String {
    match n {
        1 => "1 ledger".to_owned(),
        n => format!("{n} ledgers"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// A change to one ledger, which gather must refuse.
    type ChangeLedger = fn(&mut Ledger);

    use super::*;

    const TOOLCHAIN: &str = "t1";

    /// The assignment of `tests`, each to its shard, judged by breaks.
    fn assignment(tests: &[(&str, usize)]) -> Assignment {
        let shard_of = tests.iter().map(|(k, s)| ((*k).to_owned(), *s)).collect();
        let by_breaks = tests.iter().map(|(k, _)| (*k).to_owned()).collect();
        Assignment::of(&shard_of, &by_breaks, &[])
    }

    /// The assignment of `tests`, each to shard 1, judged by the mutants.
    fn by_mutants(tests: &[&str]) -> Assignment {
        let shard_of = tests.iter().map(|k| ((*k).to_owned(), 1)).collect();
        Assignment::of(&shard_of, &BTreeSet::new(), &[])
    }

    /// The cut of `listed` mutants `m<index>`, spread over `of` shards as `rust_half::cut` spreads
    /// it.
    fn cut(of: usize, listed: usize) -> Assignment {
        Assignment::of_lines((0..listed).map(|i| format!("mutant {i} {} m{i}", i % of + 1)))
    }

    fn killed(index: usize, by: &str) -> Here {
        Here::Killed {
            index,
            by: by.to_owned(),
        }
    }

    fn ledgers(of: usize, assigned: &Assignment) -> BTreeMap<String, Ledger> {
        (1..=of)
            .map(|k| {
                let shard = Shard {
                    index: k,
                    count: of,
                };
                let l = Ledger::of(shard, ("c1", "c1"), TOOLCHAIN, 0, assigned);
                (format!("falsify-head-{k}"), l)
            })
            .collect()
    }

    fn said(g: &Gathered) -> String {
        g.said.join("\n")
    }

    #[test]
    fn passes_shards_that_each_ran_once_and_agree() {
        let assigned = assignment(&[("a", 1), ("b", 2)]);
        let g = gather(Half::Head, &ledgers(3, &assigned));
        assert_eq!(g.code, 0, "{}", said(&g));
        let digest = assigned.digest();
        let prefix = digest.get(..12).unwrap_or_default();
        assert!(
            !prefix.is_empty() && said(&g).contains(prefix),
            "{}",
            said(&g)
        );
    }

    #[test]
    fn names_each_shard_whose_listing_dropped_or_added_a_test() {
        let mut all = ledgers(3, &assignment(&[("a", 1), ("b", 2)]));
        let dropped = assignment(&[("a", 1)]).text();
        let added = assignment(&[("a", 1), ("b", 2), ("c", 3)]).text();
        all.get_mut("falsify-head-2").unwrap().assignment = dropped;
        all.get_mut("falsify-head-3").unwrap().assignment = added;
        let g = gather(Half::Head, &all);
        assert_eq!(g.code, 1);
        assert_eq!(
            g.said,
            [
                "falsify: falsify-head-2 (shard 2/3) assigned the new Rust tests otherwise than \
              shard 1, from listings that differ:\n  - test 2 breaks b",
                "falsify: falsify-head-3 (shard 3/3) assigned the new Rust tests otherwise than \
              shard 1, from listings that differ:\n  + test 3 breaks c"
            ]
        );
    }

    #[test]
    fn gathers_the_mutants_verdicts_and_fails_a_test_no_shard_s_mutant_killed() {
        use crate::spread::Facts;
        let assigned = by_mutants(&["t a", "t b"]).joined(Some(cut(2, 4)));
        let mut all = ledgers(2, &assigned);
        let share = |a: Here, b: Here| MutantShare {
            records: [("t a".to_owned(), a), ("t b".to_owned(), b)].into(),
            facts: Facts {
                listed: 4,
                max_mutants: 100,
                ..Facts::default()
            },
        };
        all.get_mut("falsify-head-1").unwrap().mutants =
            Some(share(Here::Survived, killed(2, "m2")));
        all.get_mut("falsify-head-2").unwrap().mutants =
            Some(share(killed(1, "m1"), Here::Survived));
        let g = gather(Half::Head, &all);
        assert_eq!(
            (g.code, &g.said[1..]),
            (
                0,
                &[
                    "falsify: the tests the mutants judge, by the 2 shards' mutants together:"
                        .to_owned(),
                    "  KILLED   t a (by m1)".to_owned(),
                    "  KILLED   t b (by m2)".to_owned(),
                ][..]
            )
        );
        all.get_mut("falsify-head-1").unwrap().mutants =
            Some(share(Here::Survived, Here::Survived));
        let g = gather(Half::Head, &all);
        assert_eq!(g.code, 1);
        assert_eq!(
            g.said.last().map(String::as_str),
            Some(
                "  INVALID  t b (Rust: no mutant of the change failed it on an assertion; needs a \
                 control)"
            )
        );
    }

    #[test]
    fn fails_a_test_the_mutants_judge_that_a_shard_records_nothing_of() {
        use crate::spread::Facts;
        let assigned = by_mutants(&["t a", "t b"]).joined(Some(cut(3, 1)));
        let share = |records: &[&str]| MutantShare {
            records: records
                .iter()
                .map(|k| ((*k).to_owned(), Here::Survived))
                .collect(),
            facts: Facts::default(),
        };
        let mut all = ledgers(3, &assigned);
        for l in all.values_mut() {
            l.mutants = Some(share(&["t a", "t b"]));
        }
        all.get_mut("falsify-head-1").unwrap().mutants = Some(MutantShare {
            records: ["t a", "t b"]
                .map(|k| (k.to_owned(), killed(0, "m0")))
                .into(),
            facts: Facts::default(),
        });
        assert_eq!(gather(Half::Head, &all).code, 0);
        // One shard that left `t b` out, one with no share, and `t b` in no ledger at all.
        all.get_mut("falsify-head-2").unwrap().mutants = Some(share(&["t a"]));
        all.get_mut("falsify-head-3").unwrap().mutants = None;
        let g = gather(Half::Head, &all);
        assert_eq!(
            (g.code, g.said),
            (
                1,
                vec![
                    "falsify: falsify-head-2 (shard 2/3) records nothing its mutants came to for \
                     t b, which the mutants judge"
                        .to_owned(),
                    "falsify: falsify-head-3 (shard 3/3) records nothing its mutants came to for \
                     t a, which the mutants judge"
                        .to_owned(),
                    "falsify: falsify-head-3 (shard 3/3) records nothing its mutants came to for \
                     t b, which the mutants judge"
                        .to_owned(),
                ]
            )
        );
        for l in all.values_mut() {
            l.mutants = Some(share(&["t a"]));
        }
        assert_eq!(gather(Half::Head, &all).code, 1);
    }

    #[test]
    fn fails_a_kill_credited_to_a_mutant_the_assignment_gives_another_shard_or_name() {
        use crate::spread::Facts;
        let assigned = by_mutants(&["t a"]).joined(Some(cut(2, 3)));
        let with = |one: Here, two: Here| {
            let mut all = ledgers(2, &assigned);
            for (name, here) in [("falsify-head-1", one), ("falsify-head-2", two)] {
                all.get_mut(name).unwrap().mutants = Some(MutantShare {
                    records: [("t a".to_owned(), here)].into(),
                    facts: Facts::default(),
                });
            }
            gather(Half::Head, &all)
        };
        assert_eq!(with(killed(2, "m2"), killed(1, "m1")).code, 0);
        for (one, two, why) in [
            (
                killed(1, "m1"),
                Here::Survived,
                "falsify: falsify-head-1 (shard 1/2) credits t a's kill to mutant 1, m1, where \
                 the assignment has mutant 1, m1, of shard 2",
            ),
            (
                killed(2, "m0"),
                Here::Survived,
                "falsify: falsify-head-1 (shard 1/2) credits t a's kill to mutant 2, m0, where \
                 the assignment has mutant 2, m2, of shard 1",
            ),
            (
                Here::Survived,
                killed(5, "m5"),
                "falsify: falsify-head-2 (shard 2/2) credits t a's kill to mutant 5, m5, where \
                 the assignment has no mutant of the cut",
            ),
        ] {
            let g = with(one, two);
            assert_eq!((g.code, g.said), (1, vec![why.to_owned()]), "{why}");
        }
    }

    #[test]
    fn fails_a_shard_missing_twice_or_of_another_count() {
        let assigned = assignment(&[("a", 1)]);
        let mut missing = ledgers(3, &assigned);
        missing.remove("falsify-head-3");
        assert!(said(&gather(Half::Head, &missing)).contains("0 ledgers of shard 3/3"));
        let mut twice = ledgers(3, &assigned);
        let copy = twice["falsify-head-2"].clone();
        twice.insert("again".to_owned(), copy);
        assert!(said(&gather(Half::Head, &twice)).contains("2 ledgers of shard 2/3"));
        let mut other = ledgers(3, &assigned);
        other.get_mut("falsify-head-3").unwrap().of = 4;
        assert!(said(&gather(Half::Head, &other)).contains("names 4 shards, shard 1 3"));
        let mut no_first = ledgers(2, &assigned);
        no_first.remove("falsify-head-1");
        assert_eq!(gather(Half::Head, &no_first).code, 1);
    }

    #[test]
    fn fails_a_ledger_of_another_commit_falsify_half_or_failing_run() {
        let assigned = assignment(&[("a", 1)]);
        let cases: [(&str, ChangeLedger); 5] = [
            ("of another commit or attempt", |l| {
                l.judged = "c0".to_owned();
            }),
            ("of another commit or attempt", |l| {
                l.falsify = "c0".to_owned();
            }),
            ("another Rust toolchain than shard 1's", |l| {
                l.toolchain = "t0".to_owned();
            }),
            ("is the base's, not the head's", |l| l.half = Half::Base),
            ("exited 1", |l| l.code = 1),
        ];
        for (why, change) in cases {
            let mut all = ledgers(2, &assigned);
            change(all.get_mut("falsify-head-2").unwrap());
            let g = gather(Half::Head, &all);
            assert_eq!(g.code, 1, "{why}");
            assert!(said(&g).contains(why), "{why}: {}", said(&g));
        }
        assert_eq!(gather(Half::Base, &ledgers(2, &assigned)).code, 1);
    }

    #[test]
    fn says_ledgers_found_nowhere_may_have_expired_and_every_leg_must_rerun() {
        let dir = std::env::temp_dir().join(format!("falsify-no-ledgers-{}", std::process::id()));
        let g = gather(Half::Head, &read_all(&dir).unwrap());
        assert_eq!(
            (g.code, g.said),
            (
                1,
                vec![
                    "falsify: no ledger of the head's shards: the shards' artifacts may have \
                     expired, as they are kept 7 days. Re-run all of falsify's legs, not only \
                     this check."
                        .to_owned()
                ]
            )
        );
    }

    #[test]
    fn calls_a_ledger_the_base_s_when_another_falsify_judged() {
        let shard = Shard { index: 1, count: 1 };
        let assigned = Assignment::default();
        assert_eq!(
            Ledger::of(shard, ("c1", "c1"), "b", 0, &assigned).half,
            Half::Head
        );
        assert_eq!(
            Ledger::of(shard, ("c1", "c0"), "b", 0, &assigned).half,
            Half::Base
        );
    }

    #[test]
    fn passes_a_base_s_shards_that_compared_the_same_files_and_judged_nothing() {
        let files = ["a/".to_owned(), "b.ts".to_owned()];
        let unneeded = |k, compared: &[String]| {
            let shard = Shard { index: k, count: 3 };
            let l = Ledger::unneeded(shard, ("c1", "c0"), TOOLCHAIN, compared);
            (format!("falsify-base-{k}"), l)
        };
        let all: BTreeMap<_, _> = (1..=3).map(|k| unneeded(k, &files)).collect();
        let g = gather(Half::Base, &all);
        assert_eq!(g.code, 0, "{}", said(&g));
        let mut other = all.clone();
        other.extend([unneeded(3, &files[..1])]);
        let g = gather(Half::Base, &other);
        assert_eq!(g.code, 1, "{}", said(&g));
        assert!(said(&g).contains("  - unchanged b.ts"), "{}", said(&g));
    }

    #[test]
    fn writes_ledgers_that_read_back_as_written_and_the_falsify_beside_shard_1_s() -> io::Result<()>
    {
        let dir = std::env::temp_dir().join(format!("falsify-ledger-{}", std::process::id()));
        let assigned = assignment(&[("a", 2)]);
        let legs = [1, 2].map(|k| {
            let ledger = Ledger::of(
                Shard { index: k, count: 2 },
                ("c1", "c1"),
                "b",
                0,
                &assigned,
            );
            (format!("falsify-head-{k}"), ledger)
        });
        for (name, ledger) in &legs {
            write(&dir.join(name), ledger, b"elf")?;
        }
        let binaries = legs
            .each_ref()
            .map(|(name, _)| fs::read(dir.join(name).join(BINARY_FILE)).ok());
        let read = read_all(&dir);
        fs::remove_dir_all(&dir)?;
        assert_eq!(read, Ok(legs.into_iter().collect()));
        assert_eq!(binaries, [Some(b"elf".to_vec()), None]);
        Ok(())
    }

    #[test]
    fn hashes_as_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
