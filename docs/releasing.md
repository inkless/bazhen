# Making a release

This is for whoever releases Bazhen. A tag on main has `.github/workflows/release.yml` build every file,
try it on each system it is for, sign the Mac's, and lay it all in a draft. Nothing stands under Releases until its reviewer
publishes that draft. But the run's own files can be downloaded by anybody signed in to GitHub, for a week
after each was made, the signed ones too, also where the draft is never made or is refused.

What the files are, and what an older Bazhen reads of them: [Updating](upgrades.md#the-file-a-release-is-found-by).

## Prepare it

Between releases main carries the number to come with `-dev`, as `0.2.0-dev`. A pull request makes it a
release's:

```sh
make release-version ARGS=0.2.0    # or 0.2.0-beta.1
```

This writes the number everywhere it stands. Beside it, write `release/notes/0.2.0.md`. Its first list is
what every Bazhen shows of the version: one to five lines of plain text, 200 characters each at most. All of
it is the text of the release on GitHub.

Merge it, and wait until every check of that commit on main is green, the Mac's too. If a later merge
cancelled one, press "Re-run" on that run: a new run beside it doesn't count for it.

## Tag it

```sh
git tag v0.2.0 <commit>
git push origin v0.2.0
```

The run "Release" begins. It stops before it builds where:

- the version differs between the files it stands in, still has `-dev`, or isn't the tag's;
- the notes are missing, or their first list isn't of that form;
- the commit isn't on main, or a check that main requires didn't pass on it;
- the version is out already.

Then it builds the files and tries them.

## Let it go on

The run waits twice for the reviewer of the environment `release`: on the run's page, **Review deployments**.

1. **The signing.** The run signs the Mac's app and has Apple check it, which takes minutes, and tries the
   signed files. It stops if a file is missing, one is too many, or an installed Bazhen couldn't read
   `latest.json`. The run's summary shows the commit, the text, every hash, and when the Mac's certificate
   ends. Then it proves on GitHub where each file was built, and makes the draft with all of them. Look at
   it under Releases, and try a file. Do this within a week of the build: the files are kept that long, and
   after it the whole run has to be made again.
2. **The release.** The run looks once more that the draft has exactly the files that were built, and that
   the tag is still on their commit. _(Planned: it then publishes the draft. Today it only looks.)_

A full version becomes the latest, unless a newer one is out. A beta does too until there is a full version;
from then on it is marked as a pre-release, and no Bazhen tells of it.

To see that a file is from here: `gh attestation verify <file> --repo inkless/bazhen`.

Afterwards a pull request sets the next number: `make release-version ARGS=0.2.1-dev`.

## When it stops

- **By chance,** as when a download failed: "Re-run failed jobs". A half-made draft is thrown away and made
  anew.
- **Because Apple is slow:** after an hour the job `sign` ends and says so. Nothing is wrong. "Re-run failed
  jobs" later, which waits for the reviewer again: it goes on with the same file and the same question.
- **Because Apple says no:** the job's log has its reasons. Mend them as any fault.
- **By a fault,** or if you don't like the draft: first reject the waiting run, or cancel it, as the next one
  waits until it has ended. Mend it on main, delete the draft and the tag, and set the tag on the new commit.
- **Once a version is published, its tag never moves and its files never change.** A fault in it is mended in
  the next version. People go back as [Updating](upgrades.md#go-back-to-an-older-build) says.

## Try the packaging without a release

A pull request that touches the packaging builds and tries all the files too, signs the Mac's with a
certificate made in the run, and keeps only a list of them. By hand:

```sh
gh workflow run release.yml --ref <branch>
```

Started by hand on a tag `vet-<anything>` on main, it also signs the Mac's files with the real certificate
and has Apple check them, once the reviewer lets it. That has to be within a day of the build, as its files
are kept no longer. It makes no draft, and deletes every file at its end, also where Apple is slow: a later
start then builds and asks anew.
