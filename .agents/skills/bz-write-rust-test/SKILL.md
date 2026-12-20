---
name: bz-write-rust-test
description: Writes a test for Bazhen's Rust crates in this repository (crates/*) and proves it can fail, with a unit test, a proptest property, or an insta snapshot of a protocol frame. Use when changing Bazhen's source in this repository under crates/, to add behaviour or fix a bug, before writing the implementation. Not for TypeScript (bz-write-unit-test), and not for operating a running Bazhen.
---

# Write a Rust test for Bazhen's source

**Gate: no new behaviour without a test that fails first, for the right reason.** Falsify can't
revert a Rust test's source without reverting the test, so it runs each new test against mutants
of the code the branch changed instead. CI fails the pull request until each new test is either
KILLED by one of those mutants or CONTROLLED by a break you recorded in a commit, which falsify
runs.

## Steps

1. **Pick the kind from what the code does** (`docs/standards/rust.md` § Tests):
   - one behaviour of private code: a `#[test]` in the file's `#[cfg(test)] mod tests`;
   - a crate's public API: a file in the crate's `tests/`;
   - a decoder or a state machine: a proptest property, beside the unit tests;
   - an encoder's frame, which other languages read: an insta snapshot. insta isn't a dependency
     yet: add it to `[workspace.dependencies]` first (`docs/standards/rust.md` § Dependencies).
2. **Name the behaviour, not the function,** as a sentence in snake case:
   `refuses_every_reply_cut_short`, not `test_parse_reply`.
3. **Copy the nearest exemplar:**
   - plain behaviour: `splits_stdout_from_stderr_by_byte_count` in `crates/bazhen-hook/src/lib.rs`;
   - a table of bad inputs: `refuses_malformed_replies`, beside it;
   - properties: its `mod properties`, a strategy per input and `prop_assert_eq!` in the body;
   - a socket pair, no daemon: `daemon_wrote` and the `read_response` tests in
     `crates/bazhen-client/src/framing.rs`.
4. **Run it and watch it fail:** `make test-rust ARGS='<name>'`. It must fail on an
   assertion. A compile error proves nothing.
5. Implement until it passes, then run `make check`.
6. **Commit, then run `make test-real ARGS=falsify`.** Each new test it reports KILLED has its control:
   the mutant printed beside it. For each one it reports INVALID, break the code the test names
   (swap a comparison, drop a check, return a constant), run the test, see it fail on its assertion,
   and restore the code. Commit that break as a ` ```diff ` block, as `git diff` prints it, with
   a line naming the test by the path nextest lists (falsify prints the line to fill in), with
   `git commit --cleanup=verbatim` so the block keeps its blank lines:
   `Control: <module::path::test_name>: <what you broke> -> <how the test failed>`.
   Falsify applies the break, and the test must fail twice on its assertion, then pass once it is
   undone. Break product code the crate builds outside its tests, or a script at the top of
   `scripts/` that code names (not cargo's runner), never a `#[cfg(test)]` item,
   a block a `cfg!(test)` decides, a test-only module, a module behind a dev-only feature, a
   dev-dependency or a build script, and add no `#[track_caller]`: falsify refuses those. Nor a
   function only a `cfg!`-gated block calls, which falsify can't tell from product code. A
   `Control:` line takes its test out of the mutants, so a bare one with no ` ```diff ` block,
   as branches from before falsify ran Rust breaks carry, leaves the test INVALID: add the block,
   or drop the line.
   A commit that ports a TypeScript test file to Rust deletes the file and names it instead, one
   `Port: <path of the deleted file>` line each: the new tests of the `crates/<crate>/tests/` files
   it adds that pass unmutated are PORTED and need no control, unless the commit also changes
   `crates/<crate>/src/` or a later commit changes those files.
   A test moved to another crate or module with its source unchanged is named in a commit message
   instead, by test or by module, as falsify prints a Rust test:
   `Moved: bazhen-store › store::tests -> bazhen-work › store::tests`. Each test it covers that
   passes unmutated, its `fn` item the base's byte for byte apart from its own indentation, is
   MOVED and needs no control; falsify prints why for any other (`docs/standards/testing.md` § Controls for
   INVALID tests). A renamed test is new.

## Checklist

- [ ] Each test name states one behaviour.
- [ ] I watched each new test fail on an assertion, and each one falsify didn't kill with a
      mutant has a control commit whose break falsify runs and the test fails under.
- [ ] A behaviour the daemon or a user can observe also has its test in the black-box suite
      (`crates/bazhen-daemon-bin/tests/api`), which drives the binary from outside.
- [ ] `make check` passes.

## Gotchas

- **`unwrap` and `expect` are fine in tests, not in the code they test.** `clippy.toml` allows
  them in `#[test]` functions and `#[cfg(test)]` items only. A helper in a crate's `tests/`
  directory outside those fails `make lint-rust`, so it returns a `Result`.
- **No `#[allow]` to quiet a lint, in tests either.** The standards check rejects it. Fix the code.
- **A mutant leaves a `proptest-regressions` file.** Delete it after a control; commit one only
  when it records a real bug the property found.
- **Don't wait with `sleep`.** Bound the wait instead, as the socket tests do with a read timeout,
  so a hang fails fast with what it saw.
- **nextest runs each test in its own process,** so a test can't lean on state another left.
- **A test that starts the holder, closes a child or sweeps the ledger signals processes it
  didn't start,** so it is `#[ignore = "signals processes; runs in make test-real ARGS=rust"]`
  and its first line is `bazhen_test_signal::require_sandbox().unwrap();`; `make check`
  requires both. Run it with `make test-real ARGS=rust`, never on the host, and send any signal
  through `bazhen_test_signal`.
- **Never snapshot screen contents.** insta is for protocol frames only; assert the bytes that
  matter.

## Rationalizations

| Thought                                     | Answer                                                                   |
| ------------------------------------------- | ------------------------------------------------------------------------ |
| "The types make it obviously correct"       | The types don't check the framing. Then the test is cheap                |
| "No mutant killed it, but it's fine"        | Then nothing yet shows it can fail. Break the code by hand and see       |
| "A property test is overkill for a parser"  | Parsers are where the panics are. One strategy finds what ten cases miss |
| "I'll `#[ignore]` it for now"               | Fix it or delete it                                                      |
| "The `Control:` trailer for one covers all" | Each unkilled test needs a line naming it, under a break that fails it   |
