# Contributing

For people and agents. The rules are in [AGENTS.md](../AGENTS.md), and why they exist in
[the standards](standards/): [code](standards/code.md), [testing](standards/testing.md),
[review](standards/review.md), [web UI](standards/ui.md) and [Rust](standards/rust.md).

## Set up

Beside [what building Bazhen needs](../README.md#what-you-need), once per machine:

```sh
cargo install --locked cargo-nextest@0.9.152 cargo-deny@0.20.2 cargo-mutants@27.1.0
```

- `make coverage-rust` also needs `cargo install --locked cargo-llvm-cov@0.9.4` and
  `rustup component add llvm-tools`.
- `make test-real` runs the tests that start daemons and agents, in a container: Docker, or Podman with its
  `docker` shim.
- `.nvmrc`, `package.json` and `rust-toolchain.toml` pin Node.js, pnpm and Rust. rustup installs its
  toolchain on first use. GNU Make 3.81, which macOS ships, is enough.

Then, in the checkout:

```sh
pnpm install --frozen-lockfile  # the dependencies, and the git hooks
make check-pr                   # the checks CI would run for this branch's change
```

## Commands

Every command is a make target, and `make help` lists them. `make <target> ARGS='<args>'` passes arguments
on. The ones you need daily:

| Command                         | Does                                                                                                 |
| ------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `make dev`                      | Bazhen at `http://127.0.0.1:7900`, and the web dev server at `http://127.0.0.1:7901`                 |
| `make build`                    | Everything `bazhen start` runs                                                                       |
| `make check-pr`                 | What CI would run for your change, less what needs a container. Before a pull request                |
| `make check`                    | Every check CI runs on a workstation                                                                 |
| `make test-real ARGS='<suite>'` | The tests that need a container: `api`, `e2e`, `holder`, `rust`. Never run those on your own machine |
| `make test-falsify`             | Proves that the branch's new tests can fail, in a container only. CI runs it on pull requests        |

`BAZHEN_WEB_PORT` names the web dev server's port, whose pages may then act. `make dev` sets it to 7901.

## Find your way

| Where                                                 | What                                                                               |
| ----------------------------------------------------- | ---------------------------------------------------------------------------------- |
| `crates/bazhen-daemon`, `crates/bazhen-daemon-bin`    | The daemon: settings, HTTP API, database; its program, and the tests that start it |
| `crates/bazhen`                                       | `bazhen`, the command, a client of the daemon's socket                             |
| `crates/bazhen-work`                                  | Tasks, presets and messages                                                        |
| `crates/bazhen-harness`, `crates/bazhen-opencode`     | Claude Code, Codex and opencode                                                    |
| `crates/bazhen-holder`, `crates/bazhen-holder-engine` | The process that keeps one terminal, and its screen and history                    |
| `crates/bazhen-hook`                                  | What harnesses' hooks run                                                          |
| `apps/web`, `packages/web-ui`                         | The page, and its design system                                                    |
| `apps/electron`                                       | The desktop app                                                                    |
| `packages/protocol`                                   | Types and schemas the page and the daemon share                                    |
| `tests/e2e`, `tests/desktop`                          | Browser and desktop tests                                                          |

Each crate says at the top of its `lib.rs` or `main.rs` what it is for. How it fits together:
[The app's architecture](app-architecture.md), [The terminal holder](holder.md) and
[How Bazhen tells an agent from you](who-is-calling.md).

`bazhen start` finds the rest of Bazhen from where the program is. So link to `target/release/bazhen`
rather than copy it: a copy outside the checkout is taken for an install, which has all its programs in
one folder ([Where the programs are](app-architecture.md#6-the-desktop-app)). A `CARGO_TARGET_DIR`
elsewhere leaves the daemon without its page, which it finds three levels up. `bazhen doctor` warns when agents find no `bazhen` on their `PATH`, or another build's.

## When the pinned Codex moves

Two things to look at in its source, which no test sees by itself:

- **Copying.** Bazhen sets `HC_TERMINAL_ID=bazhen` for Codex's screen: while it is set, Codex sends what you
  copy to its terminal as well as to its machine's clipboard. Check that
  `tui/src/terminal_capabilities.rs` still reads it. To see it, drag over text in Codex on a machine with a
  display, without `SSH_CONNECTION`, `SSH_CLIENT` and `SSH_TTY`: its output then has the copy as
  `ESC ]52;c;`.
- **Tools.** An agent's permission mode picks its tools (`tools_for` in
  `crates/bazhen-protocol/src/tools.rs`), and `/permissions` doesn't change them. That is safe while no
  preset of Codex's gives what Bazhen calls `readOnly`: `never` asking, in a read-only sandbox. The presets
  are listed in the test `a_thread_gets_the_read_row_only_from_settings_no_tui_preset_gives`.
