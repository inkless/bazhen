//! The mutants a run tries, and each shard's share of them. A run without shards tries the
//! listing in turn until `max_mutants` have applied, so the cut is the first `max_mutants` that
//! apply. Every shard walks the same listing with the same check, without building or running
//! anything, so each finds the same cut, and the shards between them try it once.

use crate::mutants::Mutant;
use crate::shard::Shard;

use super::Unjudged;

/// A mutant of the cut: its index in the cut, from 0, its place in the listing, and it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cut<'a> {
    pub(super) index: usize,
    pub(super) place: usize,
    pub(super) mutant: &'a Mutant,
}

/// The mutants the run tries.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Cuts<'a> {
    /// The first `max_mutants` that apply, in turn.
    pub(super) applied: Vec<Cut<'a>>,
    /// Those before the cut's end that don't apply, each with its place in the listing.
    pub(super) unapplied: Vec<(usize, &'a Mutant)>,
    /// The listing goes on past the cut.
    pub(super) rest: bool,
}

impl<'a> Cuts<'a> {
    /// The cut of `mutants`, as `applies` finds each.
    ///
    /// # Errors
    ///
    /// `applies` couldn't tell.
    pub(super) fn of(
        mutants: &'a [Mutant],
        max_mutants: usize,
        applies: &mut dyn FnMut(&Mutant) -> Result<bool, Unjudged>,
    ) -> Result<Self, Unjudged> {
        let mut cuts = Cuts::default();
        for (place, mutant) in mutants.iter().enumerate() {
            if cuts.applied.len() == max_mutants {
                cuts.rest = true;
                break;
            }
            if applies(mutant)? {
                cuts.applied.push(Cut {
                    index: cuts.applied.len(),
                    place,
                    mutant,
                });
            } else {
                cuts.unapplied.push((place, mutant));
            }
        }
        Ok(cuts)
    }

    /// `shard`'s mutants: those whose index in the cut is the shard's less one, modulo the count.
    /// So each shard has the first mutants of every file. All of them without a shard.
    pub(super) fn share(&self, shard: Option<Shard>) -> Vec<Cut<'a>> {
        let Some(shard) = shard else {
            return self.applied.clone();
        };
        self.applied
            .iter()
            .filter(|cut| cut.index % shard.count.max(1) + 1 == shard.index)
            .copied()
            .collect()
    }

    /// One line per mutant of the cut, naming the shard that tries it, for the assignment.
    pub(super) fn lines(&self, count: usize) -> Vec<String> {
        self.applied
            .iter()
            .map(|cut| {
                format!(
                    "mutant {} {} {}",
                    cut.index,
                    cut.index % count.max(1) + 1,
                    cut.mutant.name
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(names: &[&str]) -> Vec<Mutant> {
        names
            .iter()
            .map(|name| Mutant {
                name: (*name).to_owned(),
                file: "f.rs".to_owned(),
                patch: String::new(),
            })
            .collect()
    }

    fn names(cuts: &[Cut<'_>]) -> Vec<String> {
        cuts.iter().map(|c| c.mutant.name.clone()).collect()
    }

    #[test]
    fn cuts_at_the_first_max_that_apply_skipping_those_that_dont_as_a_serial_run_does()
    -> Result<(), Unjudged> {
        let mutants = listed(&["a", "x1", "b", "c", "x2", "d", "e"]);
        let mut checked = Vec::new();
        let cuts = Cuts::of(&mutants, 3, &mut |m| {
            checked.push(m.name.clone());
            Ok(!m.name.starts_with('x'))
        })?;
        assert_eq!(names(&cuts.applied), ["a", "b", "c"]);
        assert_eq!(
            cuts.applied
                .iter()
                .map(|c| (c.index, c.place))
                .collect::<Vec<_>>(),
            [(0, 0), (1, 2), (2, 3)]
        );
        assert_eq!(
            cuts.unapplied
                .iter()
                .map(|(p, m)| (*p, m.name.as_str()))
                .collect::<Vec<_>>(),
            [(1, "x1")]
        );
        assert!(cuts.rest);
        // It checks no mutant past the cut, as a serial run stops at its cap.
        assert_eq!(checked, ["a", "x1", "b", "c"]);
        let all = Cuts::of(&mutants, 10, &mut |m| Ok(!m.name.starts_with('x')))?;
        assert_eq!(names(&all.applied), ["a", "b", "c", "d", "e"]);
        assert!(!all.rest);
        Ok(())
    }

    #[test]
    fn spreads_the_cut_by_index_so_each_shard_has_every_file_s_first_mutants()
    -> Result<(), Unjudged> {
        let mutants = listed(&["a", "x", "b", "c", "d", "e", "f", "g"]);
        let cuts = Cuts::of(&mutants, 100, &mut |m| Ok(m.name != "x"))?;
        let shard = |s: &str| names(&cuts.share(Shard::parse(s)));
        assert_eq!(shard("1/3"), ["a", "d", "g"]);
        assert_eq!(shard("2/3"), ["b", "e"]);
        assert_eq!(shard("3/3"), ["c", "f"]);
        assert_eq!(
            names(&cuts.share(None)),
            ["a", "b", "c", "d", "e", "f", "g"]
        );
        assert_eq!(
            cuts.lines(3)[..3],
            ["mutant 0 1 a", "mutant 1 2 b", "mutant 2 3 c"]
        );
        Ok(())
    }
}
