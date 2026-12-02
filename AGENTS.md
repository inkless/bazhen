# Bazhen

A local daemon that owns durable terminals, each held by a process of its own (`bazhen-holder`),
plus a web client.
TypeScript in a pnpm workspace, and Rust in a Cargo workspace (`crates/`).

## Rules

- A failing check is fixed in the code, never by a suppression comment, a lowered severity or
  `--no-verify`. If the check itself is wrong, change the check, and say why in the commit
- Run the make targets (`make help` lists them), not the tool binaries; the targets carry the
  flags the checks rely on
- Tests that run the daemon and real agents (api, e2e, and falsify of them) run only through
  `make test-real`, in a throwaway container, never on the host: the daemon's holders signal the
  sessions they close, and one wrong pid there ends every process you own. They refuse to start
  anywhere else
- Holder tests, and Rust tests that start a holder, close a child or sweep the ledger, signal
  processes they didn't start, so they run only through `make test-real ARGS=holder` and
  `make test-real ARGS=rust`, or CI, never on the host: one wrong pid there ends every process
  you own. They refuse to start anywhere else
- Nothing sends a signal but the chokepoints listed in `standards/signals.toml`, which check the
  target. A change to what that file or `scripts/signal-paths.ts` allows is the repository
  owner's to approve
- With parallel agents: stage files by name, never `git add -A`; don't use `git stash`;
  rebase, don't merge

## Standards

Why the rules and checks exist, and the checklist to review against: `docs/standards/code.md`,
`docs/standards/testing.md`, `docs/standards/review.md`; for web UI, `docs/standards/ui.md`; for
Rust, `docs/standards/rust.md`.
