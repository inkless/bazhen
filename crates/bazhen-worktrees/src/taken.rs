//! Whether a main branch took in all of a branch, by commits of its own.

use std::collections::{HashMap, HashSet};

use super::{ASK, Error, Git, failed};

/// How many commits of the main branch are looked at for one that took in all of a branch.
const LOOKED_AT: usize = 1000;

/// How many files' versions git is asked at once, whose answer stays well below what it may print.
const VERSIONS: usize = 10_000;

/// A file as a commit has it: its path, and the id of its content.
type Version = (String, String);

/// The versions of a branch's files that lack what the branch changed in them, so no commit with
/// one of them took the branch in.
///
/// The merge of a file is told by its three versions alone where the branch, the commit and the
/// one base they have all have it, as nothing was then renamed from it or to it. So only such
/// files count, and only in commits after that base. With `merge.renormalize` it is told by the
/// commit's `.gitattributes` too, so then nothing is known.
#[derive(Debug, Default)]
struct Lacking {
    /// The files the branch changed.
    files: Vec<String>,
    versions: HashSet<Version>,
    /// The main branch's commits after the base.
    after: HashSet<String>,
}

impl Git {
    /// Whether a commit of `all` that `part` doesn't have holds every change `part` makes, as one
    /// does that a pull request was squashed into. A later one may change the same lines again, so
    /// each is asked, but for those known to lack a change by a merge that failed before.
    ///
    /// Only a merge that leaves a commit as it is says yes: what is known beside only spares some.
    pub(crate) async fn took_in(&self, shared: &str, all: &str, part: &str) -> Result<bool, Error> {
        let args = ["merge-base", "--all", all, part];
        let bases = self.output(shared, &args, "", ASK).await?;
        let mut bases = bases.stdout.lines();
        let Some(base) = bases.next() else {
            // They have nothing in common.
            return Ok(false);
        };
        let args = ["diff-tree", "-r", "--name-only", "--no-renames", "-z"];
        let files = [&args[..], &[base, part]].concat();
        let files = self.git(shared, &files, ASK).await?;
        // The list of files for `rev-list` has one a line.
        if files.is_empty() || files.contains('\n') {
            return Ok(false);
        }
        let files = files.trim_end_matches('\0').replace('\0', "\n");
        let asked = format!("{all}\n^{base}\n--\n{files}\n");
        let most = format!("--max-count={LOOKED_AT}");
        let args = ["--literal-pathspecs", "rev-list", &most, "--stdin"];
        let found = self.output(shared, &args, &asked, ASK).await?;
        if found.code != Some(0) {
            return Err(failed(&args[1..], found.stderr.trim_end().to_owned()));
        }
        let found: Vec<_> = found.stdout.lines().collect();
        let mut lacking = match bases.next() {
            None if !found.is_empty() => self.lacking(shared, all, base, part).await,
            _ => Lacking::default(),
        };
        let at_once = VERSIONS / lacking.files.len().max(1);
        for commits in found.chunks(at_once.max(1)) {
            let versions = self.versions(shared, commits, &lacking).await;
            for commit in commits {
                let has = versions.get(commit).map_or(&[][..], Vec::as_slice);
                if has.iter().any(|version| lacking.versions.contains(version)) {
                    continue;
                }
                let args = ["merge-tree", "--write-tree", commit, part];
                let merged = self.output(shared, &args, "", ASK).await?;
                let tree = format!("{commit}^{{tree}}");
                let into = merged.stdout.lines().next().unwrap_or_default();
                if merged.code == Some(0) {
                    let tree = ["rev-parse", "--verify", &tree];
                    if self.git(shared, &tree, ASK).await? == into {
                        return Ok(true);
                    }
                }
                // With 1 it has conflicts, and the tree has them too.
                if matches!(merged.code, Some(0 | 1)) && !has.is_empty() {
                    let changed = self.changed_from(shared, &tree, into).await;
                    let changed = changed.into_iter().filter(|version| has.contains(version));
                    lacking.versions.extend(changed);
                }
            }
        }
        Ok(false)
    }

    /// What is known before any merge: a file that is as it was at `base`, the only one `all` and
    /// `part` have, lacks what `part` changed in it. Nothing is known where git doesn't say.
    async fn lacking(&self, shared: &str, all: &str, base: &str, part: &str) -> Lacking {
        let asked = ["config", "--type=bool", "--get", "merge.renormalize"];
        let set = self.output(shared, &asked, "", ASK).await;
        // With 1 it isn't set.
        let off = set.is_ok_and(|set| set.code == Some(1) || set.stdout == "false\n");
        if !off {
            return Lacking::default();
        }
        let changed = self.changed_from(shared, base, part).await;
        if changed.is_empty() {
            return Lacking::default();
        }
        let between = format!("{base}..{all}");
        let after = ["rev-list", "--ancestry-path", &between, "--"];
        let after = self.git(shared, &after, ASK).await.unwrap_or_default();
        Lacking {
            files: changed.iter().map(|(file, _)| file.clone()).collect(),
            versions: changed.into_iter().collect(),
            after: after.lines().map(str::to_owned).collect(),
        }
    }

    /// The files both `from` and `to` have with another content, as `from` has them, but for those
    /// whose names aren't text, which can't be told from others here.
    async fn changed_from(&self, shared: &str, from: &str, to: &str) -> Vec<Version> {
        let args = [
            "diff-tree",
            "-r",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--diff-filter=M",
            "-z",
            from,
            to,
        ];
        let changed = self.git(shared, &args, ASK).await.unwrap_or_default();
        let mut parts = changed.split_terminator('\0');
        // As `:100644 100644 <from's id> <to's id> M`, then the path.
        std::iter::from_fn(|| Some((parts.next()?, parts.next()?)))
            .filter(|(_, file)| !file.contains(char::REPLACEMENT_CHARACTER))
            .filter_map(|(said, file)| {
                let mut ids = said.split(' ').skip(2);
                let (was, is) = (ids.next()?, ids.next()?);
                (was != is).then(|| (file.to_owned(), was.to_owned()))
            })
            .collect()
    }

    /// The versions that those of `commits` after the base have of the files in `lacking`.
    async fn versions<'a>(
        &self,
        shared: &str,
        commits: &[&'a str],
        lacking: &Lacking,
    ) -> HashMap<&'a str, Vec<Version>> {
        let after = commits
            .iter()
            .filter(|commit| lacking.after.contains(**commit));
        let asked: Vec<_> = after
            .flat_map(|commit| lacking.files.iter().map(move |file| (*commit, file)))
            .collect();
        let mut versions: HashMap<_, Vec<_>> = HashMap::new();
        if asked.is_empty() {
            return versions;
        }
        let lines = asked
            .iter()
            .flat_map(|(commit, file)| [commit, ":", file, "\0"]);
        let input: String = lines.collect();
        let args = [
            "cat-file",
            "-z",
            "--batch-check=%(objecttype) %(objectname)",
        ];
        let Ok(said) = self.output(shared, &args, &input, ASK).await else {
            return versions;
        };
        for ((commit, file), said) in asked.into_iter().zip(said.stdout.lines()) {
            if let Some(id) = said.strip_prefix("blob ") {
                let version = (file.clone(), id.to_owned());
                versions.entry(commit).or_default().push(version);
            }
        }
        versions
    }
}
