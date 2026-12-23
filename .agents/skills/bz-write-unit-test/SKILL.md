---
name: bz-write-unit-test
description: Writes a small or medium test for Bazhen's own source in this repository (packages/*/src, apps/*/src) and proves it can fail. Use when changing Bazhen's source in this repository in a way that needs no holder, daemon or real PTYs, to add behaviour or fix a bug, before writing the implementation. Not for the suites that run only through make test-real, and not for operating a running Bazhen.
---

# Write a unit test for Bazhen's source

**Gate: no new behaviour without a test that fails first, for the right reason.** CI's falsify
check rejects a pull request whose new test passes without your change.

## Steps

1. **Pick the size from what the test touches** (`docs/standards/testing.md` § Sizes):
   - memory only: `src/<dir>/<module>.test.ts`;
   - temporary files: `src/<dir>/<module>.medium.test.ts`.
2. **Name the behaviour, not the function.** For example, "starts over once a view is attached
   again".
3. **Copy the nearest exemplar:**
   - plain behaviour: `apps/web/src/terminal/presence.test.ts`;
   - a property: `packages/protocol/src/holder-frame.property.test.ts`, which uses fast-check;
   - temporary files: `scripts/falsify-read.medium.test.ts`.
4. **Run it and watch it fail:** `make test-file ARGS='<path> -t "<name>"'`. It must fail on an
   assertion. A failure to import or compile proves nothing.
5. Implement until it passes, then run `make check`.
6. **Commit, then run `make test-real ARGS=falsify` before pushing.** It reruns the branch's new tests
   against the source at the branch's base, as CI does on the pull request:
   - **SURVIVED** — the test doesn't depend on your change. Fix the assertion. If it guards
     behaviour the base already has, keep it with a checked break instead
     (`docs/standards/testing.md` § Falsification): commit, with `--allow-empty
     --cleanup=verbatim`, a message holding the break as a ` ```diff ` block against HEAD
     and the line `Guard: <file> › <title>: <what the break does>`. Falsify applies the break
     and prints the test GUARDED only if it fails on its own assertion inside its project's
     `testTimeout` (vitest's 5 s default for the unit and medium projects), not on a timeout or a
     thrown error.
   - **UNJUDGED** (a new web test, under `apps/web/` or `packages/web-ui/`, of a brand-new
     function, say) — the check passes, and the test needs no `Control:` line. Break the code it
     names by hand, watch it fail on its assertion, and restore the code. Do it above all for a
     test that something does nothing, or of an order, of history or of focus. A web test that is
     INVALID doesn't pass at HEAD: fix it.
   - **INVALID** (a brand-new function, in any other test) — commit, the same way, a break of the code the test
     imports and the line falsify prints for it,
     `Control: <file> › <title>: <what you broke> -> <how the test failed>`. Falsify applies the
     break and prints the test CONTROLLED only if it passes at HEAD and fails under the break on
     its own assertion. A test that runs a Rust binary still takes the line alone: break the
     code by hand, confirm the test fails on its assertion, restore it, and record the line.

## Checklist

- [ ] The file name matches the size, and lint is clean.
- [ ] Each test name states one behaviour.
- [ ] I watched it fail on an assertion before the implementation existed, or under a break: recorded
      as a control, or by hand for a web test.
- [ ] `make check` passes.

## Gotchas

- **`node:fs`, `node:os` or `node:child_process` in a `*.test.ts` fails lint.**
  Rename the file `*.medium.test.ts`; don't work around the rule.
- **Lint rejects `if`, `&&` and `??` inside a test body.** Split the cases into separate
  tests, or move the logic into a helper at module scope, as the property test does.
- **No mocks of code we own.** Use a fake object built from the real interface. No fake
  timers: pass time
  and IDs in.
- **A source file with runtime code needs a sibling test.** `make check` names any that lack
  one.
- **A guard's break may change only the reverted source the test imports directly, and must change
  its code.** Falsify refuses a break of the test, of anything in a folder named testing
  or a `*fixture*` file, of a file the test never loads,
  or of comments and layout alone. A break that slows code down must fail the test's bound in
  seconds: a timeout is no verdict.

## Rationalizations

| Thought                                      | Answer                                                             |
| -------------------------------------------- | ------------------------------------------------------------------ |
| "It's obviously correct, a test is overkill" | Then the test is cheap. Falsify decides whether it is load-bearing |
| "I'll write the test after the code"         | Then you never see it fail, so you don't know it can               |
| "I'll `.skip` it for now"                    | Lint fails on `.skip`. Fix it or delete it                         |
| "A mock is quicker"                          | A mock tests your assumptions about the code, not the code         |
| "The falsify check is wrong here"            | Record a control with a trailer. Never use `--no-verify`           |
| "It's UNJUDGED, so it's fine"                | Falsify saw it pass, never fail. Break the code by hand            |
| "It guards old behaviour, so it can't fail"  | Then write the break that makes it fail, as a `Guard:` commit      |
