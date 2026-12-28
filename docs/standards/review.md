# Review checklist

Use it on your own diff before pushing, and on anyone else's. The order follows Google's
code-review guide: design problems make everything after them moot. Skip what the tooling has
already checked (listed at the end).

1. **Design.** Does the change belong in this package (`code.md` § Boundaries)? Is there a
   simpler shape? Does it add a seam, a dependency or a protocol change that needs a reason in
   the commit message? Does a layer label the agents it launches only with ids and
   configuration names, a task's id or a preset's name, and never a person's words, not even as
   a slug? Every agent reads every agent's labels.
2. **Behaviour.** Does it do what the commit says? Look at the edge cases: an empty input, a
   process that exits immediately, the daemon restarting mid-operation, two clients at once.
3. **Complexity.** Could a reader new to the code follow it? Is anything built for a future need
   that isn't real yet?
4. **Tests.** A gallery story needs no control, and a web test needs no `Control:` line; every
   other test needs its control (`testing.md` § Falsification). For each web test falsify prints as
   UNJUDGED, nothing but its author's word and your reading says it can fail. Look first at those it
   lists as `nothing shows that these can fail`, and most of all one it prints as `passes without
   the change, and imports nothing it changed`: would the test fail with the behaviour it names gone? For each new test, ask _what change to the source would make this fail?_ Then
   check the falsify result says the same. For a CONTROLLED test, does its `Control:` commit's break
   undo the behaviour the test names, and does the assertion line falsify prints under it fail on that
   behaviour? Falsify lets a control's break change any source under a workspace package the test
   imports, any TypeScript or JavaScript file the test imports by a relative path wherever it lives
   (a config, say), every `standards/*.toml` list when it imports a script that reads them, and any
   Rust a binary the test runs is built from, so is the file it changes one the test's behaviour
   depends on, and not something that only feeds the test? For a test a `Control:` names by name
   alone (the corpus's cases when the base's corpus can't be read), would the break the line
   records fail that test on its assertion? For a GUARDED test, does its `Guard:` commit's break undo the behaviour the test
   names, in the code under test and not in support code that only feeds the test, and does the
   assertion line falsify prints under it fail on that behaviour? Falsify checks the break's paths
   by name only (`testing.md` § Falsification). Is each test the smallest size that can fail for
   the right reason (`testing.md` § Sizes)? Does each test falsify prints as RENAMED have a new
   title that says what its unchanged body does? For one that
   moved to another file or into a `describe`, do the names its body uses still mean what they did,
   through the new file's imports and helpers and the hooks it now runs under? Falsify compares only
   the test's call. It checks the rest of the trailer itself: the old file is, exactly as written,
   the base path of a `*.test.ts` file the branch changed, deleted or renamed, and a base test moves
   to one place at most (`testing.md` § Falsification). For each Rust test falsify prints as
   MOVED, do `use super::*`, the helpers its body calls and the items it names resolve, where it now
   lives, to the code they did, so it can still fail as it could, and does no attribute macro on a
   module above it rewrite it? Does the count each `Moved:` line moves match the tests the diff
   moves? Falsify compares only the test's `fn` item, and refuses a module on its path that brings
   in a stand-in for a check macro (`testing.md` § Controls for INVALID tests).
5. **Errors.** Are expected failures typed? Is anything swallowed? Are third-party errors
   wrapped at the seam?
6. **Names and comments.** Do names say what things are? Does every comment explain a _why_ the
   code can't?
7. **Rust** (`rust.md`). Is every `unsafe` in the one listed module, each block's `SAFETY:`
   comment a real proof of the invariant it names? Does a decoder return an error, never panic,
   on any input, and is a decoder the check can't see listed in `FUZZED_DECODERS` with a
   target: one of text from outside, a closure, one a macro generates, or a function that opens
   its own source (`io::stdin()` inside)? Are a library's errors typed with thiserror, and wrapped with their source? Is a
   new dependency pinned in `[workspace.dependencies]`, with a reason in the commit, and its
   default features trimmed? Does the mutant falsify prints beside a KILLED Rust test change
   the behaviour the test names? Does the break of each Rust test it reports
   CONTROLLED break the code the test names, not code beside it that also happens to fail it? When
   a break changes a `scripts/*.sh`, does the test run that script, directly or through what it
   starts? A file its crate compiles naming the script in a literal only makes the break
   eligible. Does a behaviour the daemon can observe have its test in the black-box suite too?
8. **Web** (`ui.md`). Does a key's path to the daemon stay free of other work, and does any
   task that can run over 50 ms yield? Does the page still avoid `eval`, HTML strings and
   script from another origin?
9. **Docs.** If behaviour, a command or a rule changed, are `AGENTS.md`, the README, its
   page in `docs/` or these standards updated in the same commit?

The commit body says why the change was made, and records any `Control:`, `Renamed:` and `Moved:` trailers.
A guard's or a control's break and its `Guard:` or `Control:` lines go in a commit of their own.

## Already checked by tooling

- **pre-commit** runs oxfmt and oxlint (with the `make lint` flags) on the staged files,
  through lint-staged.
- **CI** runs the full gate, `make check`, as its two halves: `make check-ts` (the standards
  check: sibling tests, agent context, skills, signal chokepoints; the protocol's number fixtures;
  lint, including the import matrix, the test rules and `any`; the format check; types for sources,
  tests and scripts; and the small and medium tests) and `make check-rust` (clippy, cargo-deny and
  the protocol schema's drift check, from the Rust types). In place of check's `make test-rust` it
  runs `make test-rust-all`, the same
  nextest run with the tests ignored as signalling processes too, the holder's tests and the
  stand-in daemon's chaos tests among them. That, and the other suites no workstation runs (the api
  and e2e suites; `make test-real` runs each in a container), run on its disposable runners. CI
  reports every failing Rust test, not the first. It runs on Linux, on the pinned Node. On macOS,
  `.github/workflows/macos.yml` runs the Rust gates (`make lint-rust`, `make test-rust-all`),
  called by CI on each push to main, nightly and when CI is started by hand, not on a pull request:
  a macOS-only break shows as main's red run. To check a branch on macOS before it merges, start
  that workflow alone, which runs no Linux job: `gh workflow run macos.yml --ref <branch>`. On each
  OS the Rust gates run in one job, beside Linux's `make check-ts`, and `make test-rust-all` in
  slices beside them, three on each OS (`ARGS='--partition 1/3'` and so on); the checks
  `rust (linux)` and `rust (macos)` pass when all of an OS's did. CI's runs name macOS's checks
  after the job that calls macos.yml, `macos / rust (macos)` and so on; a run of macos.yml alone
  names them bare. On a pull request, Linux's slices
  run only the Rust tests its change can affect, and `api` and `e2e` only when it changes what
  they build, as the `select` job names them (`make affected`); skipped, they pass. A leg GitHub never gives a runner
  is cancelled with "The job was not acquired by Runner"; `.github/workflows/rerun-unacquired.yml`
  reruns its run's failed jobs once, unless another job also failed on a runner. A change to the
  holder or its tests is checked with `make test-real ARGS=holder` (the holder's tests and the chaos
  tests, `make test-holder`) and `make test-real ARGS=rust`. On a pull request it also
  runs `make test-falsify` against the target branch; run `make test-real ARGS=falsify` before
  pushing.
- **`make check`'s Rust gates** run rustfmt's check, clippy with pedantic and the restriction
  lints, cargo-deny and nextest on the whole workspace, and the standards check rejects lint
  suppressions in `crates/`, a lint configuration other than the standard's, and a dependency
  not pinned in the workspace. Falsify runs each new Rust test against mutants of the code the
  branch changed, prints the mutant that killed it, and fails until a control's break, which it runs, fails
  each test none killed; item 7 checks the break is of the behaviour the test names.

The pre-commit hook is installed by `pnpm install` (husky); never skip it with `--no-verify`.
Run `make check-pr` yourself before opening a pull request, with your work committed: it runs what CI
would for the change, by the same selection (`make affected`), so a change to the web client runs
no clippy and only the Rust tests that read its files. It first checks the branch's `Control:` and
`Guard:` lines (`make falsify-records`), running no test: a line falsify is sure to refuse fails it,
and one only a run can settle is a warning. It names what it leaves to CI, but
not the workflows that start on a path of their own (`containment`, `fonts`, `icons`). For a
branch stacked on another, name that one: `make check-pr ARGS="--base origin/<branch>"`.
`make check` runs every gate whatever changed. Don't
spend review time on any of these. If one of them is wrong, fix the check.
