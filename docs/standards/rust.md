# Rust standards

Why the Rust rules exist. They add to `code.md` and `testing.md`, which apply to Rust as to
TypeScript wherever this page doesn't say otherwise. Where a check enforces a rule, its failure
says enough to fix the problem without this page. Read this page when a rule seems wrong, or when
a review asks for something no check covers.

| Rule                                                                                                                                    | Enforced by                                               |
| --------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Crates live only in `crates/<name>`, each taking the workspace lints                                                                    | `make check` (`crates/bazhen-standards`)                  |
| Every target is built and tested from where Cargo looks by default; no build script or proc macro of ours                               | `make check` (`crates/bazhen-standards`)                  |
| The lint levels, test allowances, `deny.toml` and the gate tasks are the ones below, with nothing beside them to loosen them            | `make check` (`crates/bazhen-standards`)                  |
| Clippy's pedantic group and the restriction lints below fail the build                                                                  | `make lint-rust` (`-D warnings`)                          |
| Every crate builds on its own with the features it declares: its tests and all, and its lib and bins without its dev-dependencies'      | `make lint-rust` (two passes per crate)                   |
| No named lint can be lowered by any attribute, however it is written                                                                    | the compiler (`forbid`)                                   |
| No lint is suppressed in source, except `unsafe_code` in an unsafe module; no code comes from a file the scan doesn't read              | `make check` (`crates/bazhen-standards`)                  |
| The gates run with no flag, alias, wrapper or runner from the caller                                                                    | `scripts/xtask.sh xtask gate`, which every gate task runs |
| Code is formatted by rustfmt's defaults                                                                                                 | `make format-check`                                       |
| No `unwrap`, `expect`, `panic!` or indexing that can panic outside tests; no `todo!`, `unimplemented!`, `unreachable!` or `dbg!` at all | `make lint-rust`                                          |
| No `print!` or `eprint!`: stdout and stderr may be the protocol                                                                         | `make lint-rust`                                          |
| Every `unsafe` block has a `SAFETY:` comment, one unsafe operation each                                                                 | `make lint-rust`                                          |
| Dependencies are pinned exactly in `[workspace.dependencies]`, and members take them from there                                         | `make check` (`crates/bazhen-standards`)                  |
| Dependencies have permitted licences, no advisory, one version each                                                                     | `make deny`                                               |
| Each fuzz crate's `Cargo.lock` is current with the crates it fuzzes                                                                     | `make deny`                                               |
| Tests run under nextest                                                                                                                 | `make test-rust`                                          |
| Every new Rust test fails on a mutant of the change, or under a control's break that falsify runs                                       | CI on pull requests (`make test-falsify`)                 |
| Library errors are typed with thiserror; long-running processes log with tracing                                                        | review                                                    |
| Every function that takes bytes from outside is fuzzed, or listed with why it is no decoder                                             | `make check` (`crates/bazhen-standards`)                  |
| Rust components are certified black-box, by suites that drive them from outside                                                         | review                                                    |
| Crates split by dependency weight and I/O boundary, not one per module                                                                  | review                                                    |
| No crate builds an async runtime, HTTP stack or SQLite unless `HEAVY_ALLOWED` lists it                                                  | `make check` (`crates/bazhen-standards`)                  |
| Rust signals only from the chokepoint for its role; an import that hides a `kill` counts as a raw call                                  | `make check` (`crates/bazhen-standards`)                  |
| No dependency that signals any pid through a method: the crates `deny.toml` bans (§ Signals)                                            | `make deny`                                               |
| A command line is parsed by clap's builder API: long flags only, nothing inferred                                                       | review; the api suites                                    |
| API message types are hand-written serde, with examples that cover every field, enum value and tagged branch of their schema            | `make check` (`crates/bazhen-xtask/src/schema`)           |
| A protocol type read from a JSON object refuses an array: `#[serde(remote = "<its name>")]` and `objects!`                              | `make check` (`crates/bazhen-standards`)                  |
| JSON from outside becomes a `serde_json::Value` only through `bazhen_json`                                                              | review                                                    |
| Async code owns every task, cancels through one token tree and never blocks the runtime                                                 | review                                                    |

## Layout

One Cargo workspace at the repository root: `Cargo.toml`, one `Cargo.lock` and one target
directory.
Every crate is a directory in `crates/`, named as its package is (`crates/bazhen-hook`). Each
member takes `edition`, `rust-version` and `publish` from `[workspace.package]`, so the edition
is 2024 everywhere and nothing is published by accident. The one other crate a crate may hold is
its fuzz crate, `crates/<name>/fuzz`, a workspace of its own because it builds on nightly
(§ Tests).

`rust-toolchain.toml` pins the compiler. rustup honours it on the host, in CI and in the test
container (`tests/real/Dockerfile`), so a lint that fires in CI fires locally too. Upgrading the
toolchain is a commit of its own: new lints arrive with it, and the commit fixes them.

Frontmatter, a `---` block after a byte order mark or shebang, is unstable (E0658) on the pinned
compiler. The rules refuse a file that has it, but only because syn rejects the `-` tokens it
lexes to, so no rule reads it as code. Once rustc skips it, it would hide code from the rules as
a shebang does. A bump of the toolchain, of syn or of proc-macro2 must check that
`names_a_file_with_frontmatter_unparsed_whether_or_not_a_shebang_precedes_it` still passes. If
frontmatter has stabilised, the bump teaches the reader in `bazhen-standards` and falsify's
`rust_code` to skip it, and changes that test to expect the file to parse.

Protocol types that more than one program speaks live in a crate of their own, not inside the
binary that first uses them, so every other speaker can depend on them directly.

## Crates

Split crates by dependency weight and I/O boundary, not one per module. Code gets a crate of its
own when:

- it takes a heavy dependency (an async runtime, an HTTP server, SQLite) that another program using
  its neighbours must not build;
- it separates logic from I/O, so the logic is tested with no socket, file or process;
- a second program uses it, as the CLI and the daemon both speak the API's messages;
- it is a boundary a check pins by path, as a signal chokepoint is;
- it is one subject of a crate too large for one compiler: `rustc` takes a whole crate at once,
  tests and all, and its memory grows with the lines (about 1 GiB for each 45,000 of the daemon's).

Otherwise it is a module. Each crate costs a public API at its seam (`unreachable_pub` leaves no
half-way), with `# Errors` docs and a typed error; a manifest the checks read; a fuzz crate if it
decodes; the orphan rule between it and its neighbours; and link time in every binary that
builds it.

**What starts on every call stays light.** The CLI and the hook start on every call an agent
makes, and a crate they share with the daemon passes on whatever it takes. So no member builds a
crate in `HEAVY_CRATES` (tokio, hyper, axum, rusqlite and the like) unless `HEAVY_ALLOWED` in
`standards/crates.toml` lists it, with why. `make check` follows each member's
dependencies, but not its dev-dependencies, which only its tests build, through `Cargo.lock`, and
names the chain that reaches one. A member that depends on a listed one reaches what that one
reaches, so it needs an entry of its own: the daemon's crates go there, and the CLI never does.

**A crate split from the daemon stays apart.** `CRATE_DEPS` in `standards/crates.toml` names each
workspace crate it takes, and each of `HEAVY_CRATES`, with the line it never crosses. `make check`
holds the manifest to exactly that, so code that needs more goes in a crate above it. An entry may
also name, in `taken_by`, the only crates that take it, their tests aside: `bazhen-away` and
`bazhen-plugins` are the daemon's alone; `bazhen-agents` the daemon's and `bazhen-away`'s;
`bazhen-access` theirs and `bazhen-agents`'; `bazhen-channel`, `bazhen-folders`, `bazhen-lent` and
`bazhen-terminals` the daemon's and `bazhen-agents`'; and `bazhen-config`, which holds the person's
environment, theirs and the daemon's program's alone. What only one of the crates that take another
may name of it, `NAMED_BY_ONE` lists: who may make a caller, which is the daemon alone. Another crate
names what it uses of `bazhen-access` one by one, never by a glob or a whole module that has such a
name.

**A crate stays small enough for one compiler.** Each crate has at most `CRATE_LINES_DEFAULT` lines of
Rust in its `src` directory, tests and all, unless `CRATE_LINES_MAX` gives it a number of its own or
none, with why; both are in `standards/crates.toml`. `make check` counts them, since a count is the
same on every machine and fails the change that adds the lines, where the memory they cost shakes
with the load and stops whoever builds next. Code past the limit goes in the crate whose subject it
is, or in a new one. A crate's own number falls with each part that leaves it, to what is left and
room for small changes. Where more can't be helped, the project's lead decides on a higher number or
an exception, not the change that needs it.

**The core knows no AI workflow.** The core serves terminals and harness sessions. Tasks, presets,
projects, delegation, prompts, pull requests and the notebook belong to the work layer, a crate
the core can't build. `CORE_CRATES` in `standards/crates.toml` lists the core, with why: the
daemon, the store, the protocol, the holder and every workspace crate they build. `OUTSIDE_CORE`
lists every other workspace member, with why, so each crate added or renamed is placed where
review sees it. A crate leaves `CORE_CRATES` only by leaving the workspace. A core crate may
depend only on crates `CORE_CRATES` lists. That covers a normal, build or dev dependency, an
optional one, one for a single target, and a renamed one, and every path dependency points into
`crates/`. So a new crate, the work layer's above all, is outside the core until a reviewed line
says otherwise. The workflow the core still holds is listed so it can only leave:

- `WORKFLOW_NAMED` lists, by crate, each name a core crate's product code defines that holds a
  `WORKFLOW_WORDS` word: a type, trait, variant, field, const, static, module, or a `use … as` or
  `extern crate … as` rename. A core file that doesn't parse fails the check.
- `WORKFLOW_TABLES` lists the core's tables, views and columns that do; bazhen-daemon-bin's test
  reads them from a database the core's migrations and the shipped layers' have run on, setting
  aside the tables a layer owns.

`make check` holds both lists to the merge base with main: they lose entries and never gain one,
and they end empty. A name that moves with its code from one core crate to another moves in the
list too, one gain for one loss. A crate that main doesn't have yet may keep a name that main lists
for a core crate its `taken_by` names, as a crate cut in two can leave fields of one name on both
sides. A renamed crate, several new ones at once and a taker new to the core pass by that too:
whoever reviews the line the list gains judges them. `WORKFLOW_FREE` takes an item whose name only
looks like workflow, such as a tokio `tasks` field, with why. It is keyed by the item (`Type.field`,
`Enum::Variant`), never by a word, and it may grow; the check prints each entry main doesn't hold,
for review. `WORKFLOW_RENAMED` exists for renames only: it lets a new name take the place of an old
one that main's list holds, one new name for one old. Once the rename is on main, its entry has
landed. It allows nothing then, and it passes while the table is the same as main's, so merging a
rename fails neither main nor the branches after it. The check prints it among the entries to drop.
A change that edits the table in any way (adds, changes or removes an entry) fails on each landed
entry until it drops them, so they go the next time anyone touches the table. A change that drops a
renamed name from `WORKFLOW_NAMED` drops its entry with it. Function names, locals, macro-made items
and the text of strings aren't read. A core field that means something to only one workflow becomes
a label or an event instead, which review checks.

The crates this gives, by what builds them:

- **What starts on every call.** `bazhen`, the CLI: a client of the daemon's API, which holds no
  logic of the daemon's. `bazhen-hook`, the hook client a harness runs for each hook.
  `bazhen-client`, std only: one HTTP/1.1 exchange over the daemon's Unix socket, finding the
  socket, deadlines. It has no serde, so the hook, which forwards bytes it never parses, can share
  it. `bazhen-protocol`, the API's messages as serde types, with no I/O. `bazhen-pid`, what the
  kernel says a process's session, group or socket peer is. `bazhen-json`, JSON read into a
  `serde_json::Value` whose keys are only keys, which the holder shares with the daemon and the CLI.
  `bazhen-service`, Bazhen as a systemd service of the person's account: the unit, what systemd is
  asked, and what the unit runs. It is a crate, as every program that stops and starts Bazhen goes by
  it, and since the CLI can't build `bazhen-config`, whose tests hold its record of a start to what
  the daemon reads. `bazhen-install`, Bazhen's own install: where it is, how `bazhen install` puts a
  version there, and who installed the Bazhen that runs. It is a crate, as the CLI changes what the
  daemon reads.
- **What runs in an opencode agent's terminal.** `bazhen-opencode`, which `bazhen opencode` runs: a
  server of the agent's own, and opencode's screen on it. It is a crate, not a module of the CLI,
  so the rule that names a harness only in its adapters' crates holds for it. It builds no async
  or web library: it asks its server over loopback with `bazhen-client`'s framing.
- **The daemon.** `bazhen-daemon`, the binary, which wires the rest together under tokio and serves
  the API with axum. `bazhen-config`, what the person has set and what of it is in force:
  `config.toml`, the environment agents and shells are given, the keys and the launchers. It knows
  no caller, no database and no HTTP. `bazhen-access`, the connections to the daemon and whether they
  may be made: who a caller is, callers' processes, paired devices, passes and agents' tokens. It
  knows no route, no terminal and no agent's life. `bazhen-answers`, how a request is answered that is
  refused or fails, and the id a route reads from its path, for each crate that serves routes, or
  whose errors a route answers with as they are. It knows no caller, no route and no database. `bazhen-secret`, how the daemon makes a token, what it keeps of
  one and how it compares two, for each crate of the daemon's that keeps or compares one.
  `bazhen-channel`, the connection to a harness's own server, for a harness that runs one. It knows no
  agent, no task and no terminal. `bazhen-lent`, the tools lent to agents whose session is on another
  computer's opencode server, over a socket the daemon opens there: it finds whose session a call is
  from, and knows no route, no database and no task. `bazhen-terminals`, the terminals and shells: the holder each runs
  on, its live views, and the budget they share. It knows no route, no caller and no agent's life.
  `bazhen-folders`, the folder whose files the daemon serves: what is in it, listed and read, and the
  part of it each project's agents may use. It knows no route, no caller, no database and no agent's
  life. `bazhen-plugins`, the plugins a person confirmed: how their folders are read, and the daemon's
  own copies that run. It knows no route, no caller, no terminal and no agent. `bazhen-agents`, the
  agents and what serves them: how one is launched, watched, started again and closed, its hooks,
  mail and channel, the worktree it works in, and what waits for the human. It is told who called a
  route, and never decides who may. `bazhen-away`, the messages between the agents of two computers:
  the lines to other computers, dialled over ssh or taken, and what is said on them. It dials only
  what the human connected, and lets one that dials in, past the socket's own guard, in by its name.
  `bazhen-core`, what Bazhen decides about agents, mail, tasks and presets,
  without I/O. `bazhen-store`, the home's SQLite database and the thread that writes it. `bazhen-harness`, the harness adapters,
  one crate until their dependencies differ. `bazhen-runtime-holder`, the daemon's side of its
  holder terminals. `bazhen-host-guard`, its signals and process identity (§ Signals).
  `bazhen-peer`, who is at the other end of a connection to the socket. `bazhen-fs-trust`, whether
  a path is the user's alone to change. `bazhen-page-marks`, the decisions an agent marked in a page,
  which the work layer asks it for: logic without I/O, apart so that its fuzz target builds the HTML
  parser and none of the daemon. `bazhen-worktrees`, the git worktrees agents work in, by a
  git its caller runs.
- **The holder.** `bazhen-holder`, the process that holds one terminal's PTY and child.
  `bazhen-holder-engine`, its terminal emulator and the history scrolled off it.
  `bazhen-holder-proto`, the wire protocol it speaks to the daemon and to the CLI's
  `attach --direct`.
- **The daemon and the holder both.** `bazhen-malloc`, the glibc malloc setting each makes at
  start, so a process that lives for days hands its big freed buffers back to the kernel.
  `bazhen-panic`, the panic hook each sets at start, as the CLI, the hook and `bazhen-peer` do too
  (§ Panics).
- **Tests and tooling.** `bazhen-test-signal`, the one way the Rust tests send a signal.
  `bazhen-stand-in-daemon`, the daemon's holder side as a process a chaos test can kill.
  `bazhen-xtask`, the repository's own commands: the gates and the schema. `bazhen-falsify`, the
  falsify rail, which judges a branch's TypeScript and Rust tests: its own crate, so the gates'
  xtask doesn't build what falsify will. `bazhen-rails`, what every program `scripts/xtask.sh` builds shares.
  `bazhen-tools`, the bench rails: one package with two bins (`bench-engine`, `bench-hook`) that
  `scripts/xtask.sh` builds and runs.
  `bazhen-standards`, the standards check's rail for Rust: it checks Rust source, the manifests,
  the `Makefile`, the workflows and the lists under `standards/`. It is its own crate, so the
  parsers it reads the repository with aren't built by the gates' xtask.
  `scripts/check-standards.ts` and `scripts/signal-paths.ts` check TypeScript and JavaScript, CSS
  and HTML, and `make check` runs both rails first. The other checks and scripts in `scripts/` are
  moving into these rails one by one; until each moves, the TypeScript one is the check.

`HEAVY_ALLOWED` lists the daemon, its settings, the store, the host guard, the holder runtime, the stand-in
daemon and `bazhen-tools`.

wezterm's `wezterm cli` and zellij's client are thin clients of a server over a Unix socket, and
atuin splits its client, server, shared types and daemon the same way.

## API Guidelines

Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/checklist.html). The
crates are not published, but they are read by agents that know the guidelines, and a crate that
follows them is cheap to split out later. Microsoft's
[Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines) are a second reference
where those are silent; where either differs from this page, this page holds. The items reviews
check most:

- **Naming** (C-CASE, C-CONV, C-GETTER): `as_`, `to_` and `into_` say what a conversion costs;
  getters have no `get_` prefix.
- **Common traits** (C-COMMON-TRAITS, C-DEBUG): public types derive `Debug`, and `Clone`,
  `PartialEq`, `Eq` and `Default` where they make sense. `missing_debug_implementations` is
  denied, because a type that can't be printed makes every test failure that holds it opaque.
- **Errors** (C-GOOD-ERR): error types implement `std::error::Error` and `Display`, and are
  meaningful to a caller, never `()` or `String`.
- **Documentation** (C-FAILURE): a public function says when it errors (`# Errors`) and panics
  (`# Panics`). Pedantic's `missing_errors_doc` and `missing_panics_doc` hold it to that.
- **Type safety** (C-NEWTYPE, C-CUSTOM-TYPE): a terminal id, an offset or a size is a newtype or
  an enum, not a bare `u64` or `bool` argument.

## Lints

`[workspace.lints]` in `Cargo.toml` holds every lint level, and every crate inherits it with
`[lints] workspace = true`. Clippy's `pedantic` group is denied, and `make lint-rust` runs
clippy with `-D warnings`, so any finding fails. Every lint named on its own below is `forbid`, not
`deny`: no `#[allow]` or `#[expect]` can lower a forbidden lint, whether it is written out, built by
a macro or brought in by `include!`, so the compiler itself refuses the suppression (E0453). Of
rustc's own lints, `unsafe_code` is denied (§ Unsafe), and these are forbidden:

- `unsafe_op_in_unsafe_fn`: an `unsafe fn`'s body is not one big unsafe block, so each unsafe
  call in it still gets its own block and proof;
- `missing_debug_implementations` (§ API Guidelines);
- `unreachable_pub`: in a binary, or in a module its crate doesn't export, `pub` claims an API
  that doesn't exist; `pub(crate)` says what is true;
- `rust_2018_idioms`: no elided lifetimes in paths, no `extern crate`.

On top of pedantic:

- `unwrap_used`, `expect_used` and `panic`: a panic in a process that holds terminals takes them
  down with it. Product code returns an error, or handles the case. `clippy.toml` allows all
  three in `#[test]` functions and `#[cfg(test)]` items, where a panic is how a test fails; a
  helper in a crate's `tests/` directory outside those returns a `Result` instead.
- `indexing_slicing` and `string_slice`: `x[i]` and `&s[a..b]` panic on input the code didn't
  expect, and in a decoder that input is whatever the peer sent. Use `get`, `split_at_checked`
  or a pattern, and handle the `None`. `clippy.toml` allows indexing in tests.
- `print_stdout` and `print_stderr`: a program's stdout may be its protocol, as the hook's is,
  so output goes through an explicit writer, and diagnostics through `tracing`.
- `todo`, `unimplemented`, `unreachable` and `dbg_macro`: unfinished code doesn't merge, and an
  `unreachable!()` is a panic the types didn't rule out.
- `allow_attributes` and `allow_attributes_without_reason`: when the workspace's allow-list
  doesn't cover a case, the fix is in the code. AGENTS.md's rule holds: a failing check is fixed
  in the code, never by a suppression.

**A function's length is checked twice.** Pedantic's `too_many_lines` fails a body of more than 100
lines of code, but clippy counts by reading source text, and a `/*` inside a string literal looks
to it like the start of a block comment, so it stops counting there and passes a function of any
length. The standards check counts the same lines from tokens, which tell a string from a comment
as rustc does, and fails past the limit `clippy.toml` sets (`too-many-lines-threshold`, else
clippy's 100): split the function into steps with names of their own.

**Each crate is linted alone too.** `make lint-rust` lints the workspace with every feature,
then each crate on its own, the crates named by `cargo metadata` so a new crate is covered with no
list to keep: `cargo clippy -p <crate> --all-targets`, and `cargo clippy -p <crate>`, which builds
only its lib and bins. The workspace pass unifies features across every crate, so a crate that uses
a dependency's feature it never declared builds there, because a neighbour enabled it, and fails
only when built alone, as `cargo test -p <crate>` does. A `-p` build resolves features for that
crate only, so the first pass fails on it. The first pass still gives the crate's lib and bins the
features its own dev-dependencies turn on (tokio's `test-util` in the daemon's), so the second pass,
which doesn't build its tests, is the one that fails on code outside `cfg(test)` that needs one of
them, as `cargo build -p <crate> --release` would.

**The groups are guarded by the scan, not by forbid.** A forbidden group (`pedantic`,
`rust_2018_idioms`) only warns when an attribute lowers one of its lints, which `-D warnings`
doesn't catch, and the derives of crates such as serde and thiserror emit allows that rustc means
to make errors under one. So the groups stay `deny`, and `crates/bazhen-standards` is what keeps
their lints, `unsafe_code` and rustc's default lints from being suppressed. It reads Rust source
as rustc's tokens, so comments, strings and raw identifiers are what rustc takes them for and a
macro's body is read too, and fails on a file under `crates/` that syn can't parse, and on:

- any attribute that allows or expects a lint, at any depth (`cfg_attr` included), but an unsafe
  module's own `#![expect(unsafe_code, reason = "...")]`;
- any `#` that doesn't begin an attribute written out in full, and any attribute holding a macro
  variable: a macro could otherwise build a suppression from tokens no scan reads;
- `include!`, however it is reached, and `#[path]`: each brings in code from somewhere the scan
  doesn't read;
- `macro_rules!` outside a module listed in `MACRO_MODULES`: clippy doesn't lint inside a
  macro's expansion, so a macro of ours wrapping `.unwrap()` hides it from `unwrap_used`. A module
  joins the list once a review has read its macros;
- `#[ignore]` and `#[should_panic]`, which skip a test or pass it when it fails, and any
  attribute naming `clippy` (`#[clippy::msrv]`), which changes how it lints. The one `#[ignore]`
  allowed is `#[ignore = "signals processes; runs in make test-real ARGS=rust"]`, exactly, on a
  test that may signal processes it didn't start, and only on one whose body starts with
  `bazhen_test_signal::require_sandbox().unwrap();`: the host skips it, and
  `make test-rust-all` runs it on a disposable host (`testing.md` § Hermeticity);
- a `cfg` or `cfg_attr` predicate other than those in `CFG_ALLOWED` (`test`; `feature`, for
  the holder's `sandbox-tripwire`, the protocol crates' `schema`, bazhen-host-guard's `holders`
  and the daemon's `testing` and `packed-page`; and `target_os`), or
  `not` around one: code compiled only in a release build, on another OS, under a feature or
  outside tests is code the gates never build, so no lint or test reads it. A predicate joins
  the list with why the gates build it. A key that takes a value is held to the values in
  `CFG_VALUES` (`target_os` to `linux` and `macos`, `feature` to `holders`, `packed-page`,
  `sandbox-tripwire`, `schema` and `testing`),
  and a new `target_os` value joins only with a CI job in the same pull request that runs
  `make lint-rust` and `make test-rust` on that OS, as the holder's `linux.rs` and `macos.rs` have
  (on macOS, the gates and tests legs of `rust-macos`, in `.github/workflows/macos.yml`, run them);
- a test harness of a member's own (`harness = false`), which could run nothing.

The targets themselves are read from Cargo, not from the manifests' text, so no spelling of a
manifest can say one thing to the check and another to Cargo. `cargo metadata` must report every
crate in `crates/` as a member of the workspace, and every target of each a library, binary,
test, bench or example, at the place Cargo looks for it by default, run by the tests and needing
no feature, with a target for every file at such a place. A build script (`build.rs`, or a
`build` key) or a proc macro of ours fails, as does a build dependency: a build script can hand
the compiler flags and environment no gate sees. Every dependency is an exact version or a crate
of ours in `crates/`. No two crates name a library, binary or example alike: Cargo builds both to
one path, warning and no more, so `cargo run` could run the other crate's.

**When a dependency's macro trips a forbidden lint.** An attribute or derive macro from another
crate that emits an allow of a forbidden lint fails with E0453. `#[tokio::main]` and
`#[tokio::test]` allow `clippy::expect_used`; clap's derive allows the whole `clippy::restriction`
group, which fails once for every forbidden lint in it. Use the crate's macro-free form instead:
clap's builder API, and a runtime built with `tokio::runtime::Builder` in `main` and in a test
helper. Only when a crate has none, lower the one lint it trips to `deny` in `Cargo.toml` and in
`WORKSPACE_LINTS`, in a commit that names the macro; the scan still guards it. Try a new macro
under the workspace lints before taking its crate on.

**The configuration is pinned too.** `crates/bazhen-standards/src/manifests.rs` holds
`[workspace.lints]` and the root manifest's other tables as `WORKSPACE_LINTS` and `ROOT_TABLES`,
compared as TOML, and `crates/bazhen-standards/src/make.rs` the gate targets in the `Makefile` as `RUST_GATE_TARGETS`.
`crates/bazhen-standards/src/configs.rs` holds
`rust-toolchain.toml`, `clippy.toml`, `deny.toml`, the root `.cargo/config.toml` (the capping test
runner, which caps what `cargo run` and `cargo bench` start too), `.cargo/mutants.toml`,
`.config/nextest.toml` and `scripts/xtask.sh` as `TOOLCHAIN_CONFIG`, `CLIPPY_CONFIG`,
`DENY_CONFIG`, `CARGO_CONFIG`, `MUTANTS_CONFIG`, `NEXTEST_CONFIG` and `XTASK_WRAPPER`, compared as
TOML values (the script by its lines less comments). Each fails when a file differs, so a lint
level, the toolchain or a gate changes only in a commit that changes the check and this page with
it. The root manifest holds no other table (a patch, an excluded crate, a profile § Build profiles
doesn't list; the dev settings, `debug = "line-tables-only"` and `bazhen-client` at opt-level 3, are
pinned for the reasons § Build profiles and `ROOT_TABLES` give), and a workspace dependency is an
exact version or a path to
`crates/<name>`. The checks also fail on anything that would loosen them from beside: cargo config in any
other `.cargo` directory, whose `rustflags` can turn lints off; a second `clippy.toml` or
`deny.toml`; another nextest config, whose profiles can filter tests out; a `rustfmt.toml`; a second
toolchain file; a crate outside `crates/`; Rust source outside a crate there; and any file but those
in `RUST_FLAG_EXEMPT` that names a flag or variable able to switch lints off (`RUSTFLAGS`,
`--cap-lints`, a rustc wrapper, a cargo alias).

**The gates run in a clean environment.** `--cap-lints allow` switches every lint off, forbidden
ones included, whether it arrives through `RUSTFLAGS`, a cargo config in any parent directory, or an
argument, and a cargo alias can replace `cargo clippy` with a command that passes. So each gate
task runs `scripts/xtask.sh xtask gate`, which builds xtask (`crates/bazhen-xtask/src/gate.rs`) and
runs the binary itself, naming the repository it is in as the root. `cargo xtask` would start xtask
through a target runner, and a runner set for the host's triple outranks the one the alias names:
it could stand in for xtask, or start it with another root and `PATH`, and pass with no gate run.
cargo uses no runner to build. And xtask can only check the configs once it runs, after cargo has
built it under them: a config's linker, `[env]`, `paths` or source replacement could build
another xtask that passes. So the script builds xtask where no cargo config reaches it:

- from `/`, since cargo reads configs from the folder it runs in and those above it, refusing if
  `/.cargo` has a cargo config, named `config` or `config.toml`. Only root can write there, where
  a temporary folder could sit under a symlink, or in `/tmp`, where any user can plant one;
- with a cargo home of its own, in `cargo-homes` in its build folder, which shares the caller's
  downloads and has no config. There is one for each place the downloads are, named for it, so its
  links are only made, never replaced: runs side by side make them at once, and replacing one
  would take it from under another run's build;
- with no variable from the caller but `PATH`, `HOME` and `RUSTUP_HOME`, so no `CARGO_*`, `RUSTC*`
  or `RUSTFLAGS` reaches it, and with the toolchain `rust-toolchain.toml` pins.

The script's first argument names a rail, one of the programs it lists, and it builds and runs
nothing else; the rest go to that program alone. It builds into a folder of its own, xtask in the
target directory, apart from the gates' builds, and runs the one executable cargo names. It removes
the build of each workspace crate the rail links before it builds (for xtask, `bazhen-xtask` and
`bazhen-rails`), so no binary or library put in their place is taken for a built one; that costs
about a second. A test holds each rail's list to the workspace members cargo says it depends on.
The run that cleans keeps a copy of the binary it built and a record of what it built it from:
each file in the members' folders but what a fuzzer writes there, the workspace's manifest and
lock, the toolchain's pin, the checkout's cargo config, the script, and the toolchain as `cargo -V`
and `rustc -vV` name it. It reads them before its build and again once it has linked, and keeps
nothing if they changed. A later run with the same inputs builds without a clean, and runs the
copy only if what cargo built is that copy byte for byte. Anything else, or a build that fails,
cleans as before, even after a clean a run ahead of it made. The copy is the gate: what runs is a
build made after a clean. The record keeps it from being one of other sources, and a test holds
each member's build to reading files only from its own folder, fuzzer output aside, so the record
sees every change. It takes no shared compiler cache, so its first build
in a checkout costs a few seconds. The registry dependencies it built stay built: a library forged
in that folder by something else that builds there would outlive the run, and `cargo clean`
removes it.

Runs in one checkout share that folder, so one run's clean can remove the binary another has just
built. The script therefore runs a hard link to it, made in a folder of the run's own beside
the build, and the program removes that link and folder when it starts (`bazhen-rails`, only when
the link is the very file it runs). A run cleans only once, before its first build: if the binary
is gone before the link is made, it builds again without a clean, twice at most, so two runs can't
take each other's builds in turn, and refuses once other runs' cleans have removed it three times.
If the link can't be made, it refuses rather than run cargo's path, so the build directory must be
on a filesystem that allows hard links. A run's folder left behind, named for its rail's binary and
holding its link and nothing else, is removed a day later by that rail's next run. Tests hold each side of the gap open,
with a `cargo` or `ln` on `PATH` that waits.

`crates/bazhen-standards` pins the script's text. xtask holds the
gate's command, calls the subcommand's own binary (`cargo-clippy`, not `cargo clippy`), refuses
any option after the gate but `--partition` and `--select` (`make test-rust ARGS='<name>'` may
name tests),
removes the variables that change flags, tools or the test runner, sets `CARGO_ENCODED_RUSTFLAGS` empty (which outranks
every other source of rustflags), and overrides any configured compiler or wrapper.

`test-namespace` is `test` in nextest's `namespace` profile, which runs only
`crates/bazhen-capped/tests/namespace.rs`, the tests every other profile leaves out
(`.config/nextest.toml`): they run capped in PID namespaces of their own, which only CI's Linux
runner makes. Like `test-all`, it refuses to run off a sandbox. `test-containment` is `test-all` in
nextest's `containment` profile, which runs only `crates/bazhen-host-guard/tests/containment.rs`,
`crates/bazhen-capped/tests/scope.rs` and `crates/bazhen-daemon-bin/tests/service.rs`, also left out
of every other profile: their tests start holders in scopes of a systemd user manager and Bazhen as
its service, which only CI's containment job gives, and are ignored as signalling processes, as
every test that starts a holder is. It builds the programs those tests start, the holder with its
`sandbox-tripwire` on, then only those three test binaries (`-p bazhen-host-guard -p bazhen-capped
-p bazhen-daemon-bin -p bazhen-holder --test containment --test scope --test service`, the holder
selected so its `sandbox-tripwire` is on). It refuses to run off a sandbox too. `test-make-dev` is
`test-all` in nextest's `make-dev` profile, which runs only the daemon's `make_dev` test binary,
left out of every other profile, and builds only that binary (`-p bazhen-daemon-bin -p
bazhen-holder --test make_dev`, the holder selected so its `sandbox-tripwire` is on), not the
whole workspace: its tests run `make dev`, whose release daemon only
`make test-make-dev` builds before it runs them. It refuses to run off a sandbox too. `test-opencode` is
`test-all` in nextest's `opencode` profile, which runs only the CLI's `opencode` test binary, left
out of every other profile, and builds only that binary (`-p bazhen --test opencode`): its tests run
the real opencode, which only `make test-opencode` installs. It refuses to run off a sandbox too. `test-fleet` is
`test-all` in nextest's `fleet` profile, which runs only the api tests' `fleet` module, left out of
every other profile, and builds only the api tests (`-p bazhen-daemon-bin -p bazhen-holder --test api`, the
holder selected as for `test-make-dev`): its 25 agents run on the release builds
`make test-fleet` makes first. It refuses to run off a sandbox too. `test-computers` is the same in
the `computers` profile, for the api tests' `computers` module, which reaches another computer that
only `tests/computers/other.sh` makes. It refuses to run off a sandbox too. `test-page` is the same in
the `page` profile, for the api tests' `page` module, which runs a daemon that carries its page, in
places only `tests/page/owned-by-root.sh` makes. It refuses to run off a sandbox too. `test-holder` is
`test-all` built for the packages `bazhen-holder` and `bazhen-stand-in-daemon` alone: the
holder's tests, its binary's among them, and the chaos tests (`make test-holder`, which
`make test-real ARGS=holder` runs). It refuses to run off a sandbox as `test-all` does.

`test-all`, `test-namespace`, `test-containment`, `test-make-dev`, `test-opencode`, `test-fleet`, `test-computers`, `test-page` and `test-holder` pass
`--no-fail-fast`, so a run
reports every failing test, not the first: they run only in a sandbox, CI's runner or `make
test-real`, where a run backs `Control:` trailers or a check rather than someone watching it. `CI`,
set and non-empty, is the one variable that changes a gate's arguments: `test` then passes it too.
It only widens the run, so it can't make a gate pass. A local `make test-rust` stops at the first
failure.

`--partition <k>/<n>`, given to `test`, `test-all`, `test-namespace`, `test-containment`,
`test-make-dev`, `test-opencode`, `test-fleet`, `test-computers`, `test-page` or `test-holder`, runs the `k`th of `n` slices of the tests:
nextest's `--partition slice:<k>/<n>`, every `n`th test of the run, counted across all its test
binaries. It narrows the run, so CI runs every slice of
`test-all` side by side, each a leg of the check `rust (linux)` or `rust (macos)` (in CI's runs,
`macos / rust (macos)`; bare in a run of `.github/workflows/macos.yml` alone) that passes only
when all of them did, and between them they run each test once
(`crates/bazhen-standards/src/workflows.rs` checks that a job's legs name each slice once). xtask takes it only as two numbers
with `1 <= k <= n`, and writes the argument nextest gets itself.

`--select <crate>[::<test binary>],...`, given to `test` or `test-all`, narrows the run to those
crates' tests and those test binaries', before any partition slices it: nextest's
`-E 'package(=<crate>) | binary_id(=<crate>::<binary>)'`, with `--no-tests=pass`, as a slice of a
narrowed run may hold none. A name nextest matches to nothing fails the run. When every name is one
of the test binaries that only read the repository's files (`READERS` in `affected.rs`), as for a
change to the web client or the docs, the run builds those (`-p <crate> --test <binary>`) and not
the workspace; any other test may start another crate's binary, which the workspace's build makes. xtask takes only
crate and binary names, and writes the filterset itself; the other test gates refuse it, as their
profiles or filtersets choose their tests already. On a pull request, CI's `select` job names
them: `make affected` (`crates/bazhen-xtask/src/affected.rs`) prints the tests a change can
affect, and whether `api` and `e2e` build anything it changed. A change to what every job builds
or runs with (the lockfiles, the toolchain, `.github/`, `scripts/`, `standards/`, the Makefile,
xtask), or to any path outside a crate and the docs, runs everything; so does every run but a
pull request's. Cargo can't show that one crate's code or tests run another's binary or read its
files: `RUNS` and `TESTED_WITH` there declare it, and a test holds them to what the sources show.

Every gate, fmt and deny too, refuses to run under a cargo config that sets what it can't override:

- a test runner, a `rustdoc` or a linker;
- `[env]`, which can hand clippy its flags or put another `cargo-fmt` first on `PATH`;
- a profile, which can turn off overflow checks and debug assertions in the tests;
- an `include` of another file;
- `paths` or a source's `replace-with`, which swap a dependency's code without changing
  `Cargo.lock`, so `--locked` doesn't catch them.

That covers each config outside the repository, in a parent directory or the cargo home. It also
covers a file named `config`, with no extension, beside the repository's `.cargo/config.toml`,
tracked or not, whatever it sets: cargo reads that in place of the pinned `.cargo/config.toml`, and
only warns. A config is parsed as TOML and its keys
read as cargo reads them, so no quoting or escaping hides one, and a config that doesn't parse is
refused. A global `RUSTFLAGS` or a wrapper such as sccache is ignored by the gates, not an error.

**What the gates defend against.** The configs, environment and tools a developer's machine
gathers by accident or from elsewhere: a global `RUSTFLAGS`, a cross-compiling runner in a parent
directory, an alias, a config another project left behind. None of these makes a gate pass with
less checked. What is left to trust is what the script starts with: `sh`, the tools on `PATH`
(`cargo`, the linker `cc`), and the rustup toolchain. They don't defend against a local user who
sets out to defeat them, who can rewrite those or the script itself. CI runs the same gates on a
clean runner, and that run decides.

**Every fd is close-on-exec.** `clippy.toml` disallows the rustix calls that make an fd without
`O_CLOEXEC` (`rustix::fs::open`, `rustix::fs::openat`, `rustix::io::dup`): a child would inherit
it, and the PTY holder takes any fd without the flag for one it inherited, and closes it. std's
`OpenOptions` and `try_clone` set the flag; a crate that turns on another rustix module that makes
fds (`pipe`, `net`) adds its flag-less calls to the list in the same commit. The `rustix::net`
entries set `allow-invalid = true`: the per-crate lint builds a crate whose rustix has no `net`
feature, where the path doesn't resolve and clippy would warn; wherever it resolves, the ban holds.
A new entry for a module not every crate enables does the same. `rustix::net::socket_with` is the one
flag-taking call left off the list: std opens no netlink socket, so it is the way to open one. The
standards check holds every call of it to `SocketFlags::CLOEXEC`, written in the call among
`SocketFlags` constants joined by `|`, and refuses a `use` that renames it or a mention that
doesn't call it (`crates/bazhen-standards/src/socket_flags.rs`).

On macOS std's pipes and socket pairs, and mio's accepted connections, get the flag in a second
call, so a child that another thread starts in between keeps a copy, and whoever reads to the end of
one waits for as long as that child runs. Every child the daemon starts there therefore marks what
isn't its own before it execs (`apart` in `crates/bazhen-host-guard/src/group.rs`): a lock around
each start would leave out the connections, and have every start wait behind one that hangs. The
opencode starter, which starts few children, starts them one at a time, and makes its pairs in the
same turn (`crates/bazhen-opencode/src/children.rs`).

**The allow-list** is in `[workspace.lints.clippy]` only, one line each, with its reason beside
it. It holds `must_use_candidate`, which fires on nearly every pure function; `#[must_use]` goes
where ignoring the value is a bug. A lint joins the list only once it has fired on real code, its
fix made the code worse, and the commit says so. A lint with a threshold is tuned in `clippy.toml`
rather than allowed: `max-struct-bools = 4` lets a wire message (an agent) hold the four booleans
its protocol defines, and still flags a fifth.

## Formatting

rustfmt with its defaults: no `rustfmt.toml`. `make format` applies it,
`make format-check` checks it, and the pre-commit hook formats staged `.rs` files. Defaults
mean no style is ever up for discussion in a review.

## Unsafe

`unsafe_code` is denied everywhere. A crate that needs FFI, as one that opens PTYs and manages
process groups does, keeps its `unsafe` in **one named module** where it can. It may split the
`unsafe` into more, by platform (a cfg'd `linux.rs` and `macos.rs`) or by a separate FFI concern
(the PTY child's pre-exec in `pty.rs`); `unsafe` for a concern that has a module goes there, and
a new file is for a new concern. Every unsafe module:

- is listed in `UNSAFE_MODULES` in `standards/crates.toml`, with why it needs `unsafe`;
- sets `#![expect(unsafe_code, reason = "...")]`, the only suppression the check accepts, and
  only in a listed file; put it first in the module, where a reader looks for it;
- is not a crate root and declares no child module, inline or in a file, so the `expect` covers
  that one file; tests of its safe API go in its parent module;
- exposes a safe API, so no caller writes `unsafe`;
- has a `// SAFETY:` comment on every `unsafe` block, saying which invariant makes it sound
  (`undocumented_unsafe_blocks`), and one unsafe operation per block
  (`multiple_unsafe_ops_per_block`), so each proof covers exactly one call.

A workspace `forbid` can't be relaxed for one module, which is why the lint is `deny` and the
check makes it a forbid everywhere else. Prefer a safe crate (`rustix`, `nix`) over writing the
FFI by hand; the module then shrinks to what no such crate covers.

## Errors

- **Libraries define typed errors with `thiserror`.** One error enum per seam, with the fields a
  caller needs to decide what to do, as `code.md` § Errors asks of TypeScript. Wrap a lower
  error with `#[source]` or `#[from]`, so the cause stays inspectable.
- **Binaries may collect errors at the top**, in `main`, into one exit path. Not `anyhow` in a
  library: it erases the type a caller would match on.
- **Never swallow an error.** `let _ =` or `.ok()` on a `Result` is allowed only where the
  failure is really harmless, with a comment saying why. A crate whose whole contract is to fail
  silently says so once, at its top, instead of at every call: the hook's crate doc says that on
  any failure it exits 0 with no output, so the harness carries on as it would without Bazhen.
- **Decoders return errors, never panic, on any input.** Bytes from a socket are input.

## Panics

Each product binary's `main` sets `bazhen_panic::log_panics` as its first statement. Rust's
default hook prints a panic's whole message to stderr. `unwrap`, `expect` on a `Result` and
`assert_eq!` format whatever they held into that message, and a log or an agent reads each
product binary's stderr. The hook tells where a panic happened, always. A message that is a
literal from the source is told as it is, and one formatted at run time only by its length.
The standards check refuses a binary's `main` that doesn't start with it. A binary may keep the
default hook only from `PANIC_HOOK_EXEMPT` in `standards/crates.toml`, with why: tooling whose
panic only a developer reads.

In a build that unwinds, as the dev and test profiles do, a task's `JoinError` carries the
task's panic message in its `Display` and its `Debug`, which the hook never sees. The release
profile aborts on a panic, so this is defence in depth. A product crate tells such an error by
kind alone, from `is_panic()` (`bazhen-daemon`'s `joined`, and `bazhen-runtime-holder`'s
`how_it_ended`, which keeps a copy so the crate gains no dependency), and never formats it into a
log, an error or a response.

## Logging

Long-running processes log with `tracing`: structured fields (`terminal_id = %id`), not
formatted strings, and spans around each connection or terminal. Never `println!` or `eprintln!`
for diagnostics: stdout and stderr may be the protocol. A short-lived client such as the hook,
whose output the harness reads, logs nothing.

**No type that holds content derives `Debug`.** Content is text a person, an agent or a terminal
program wrote that Bazhen carries: prompts, briefs, notes, mail, summaries, hook and RPC JSON,
terminal output, screens and keystrokes. `{:?}` of a derived `Debug` prints all of it, in a log
line or an error's text. A product binary's panic hook tells a formatted message only by its
length (§ Panics), but a panic in a test or a tool prints it whole, and the hook can't help a
value that reaches a log or an error first. Such a type writes its own `Debug`, with a `///` line
saying why: content shows
as its length under the field's own name (`body: 41`), JSON as its kind and size or
`<withheld>`, and every other field as the derive showed it.

The standards check (`content_debug.rs`) fails on a type that derives `Debug`, plainly or under a
`cfg_attr`, with a field that is content by either of two tests:

- **Its type** holds bytes or JSON (`Vec<u8>`, `[u8]`, `[u8; N]`, `VecDeque<u8>`, `Bytes`,
  `RawValue`, `serde_json::Value`, by its path, a `use` of it, a rename, a glob or a type alias),
  whatever the field is called.
- **Its name** holds a word of the rule's vocabulary (`body`, `prompt`, `text`, `output`, `out`,
  `words`, …), or its plural (`bodies`), and its type holds text (`String`, `str`, `OsString`,
  `OsStr`, `CString`, `CStr`, `char`) or a tuple struct of the workspace that derives `Debug` over
  text (`brief: Bounded`, where `Bounded(String)` derives it). A tuple field is named by its
  variant or its struct. A name ending in `id`, `hash` or `home` names something of content and not
  content.

A field that isn't content is listed in `NOT_CONTENT` (`standards/content.toml`) with why, and a
crate of tools that carry no user content in `EXEMPT_CRATES`. An entry no flagged field matches
fails, so the list can't go stale.

The check reads names and types, so it has limits:

- A `String` of content under a name outside the vocabulary gets through. `message` and `title`
  are left out on purpose: a message is mostly an error's text, and a title is a name. So is a
  lone `word`: `words` is in the vocabulary as it is, since one word names an identifier as often
  as text (`LabelWord`).
- It doesn't read a hand-written `Debug`, so a type that writes one and prints content is
  unseen, and so is a field of that type.
- A type is known by its name: one its own crate names, or else any crate's of that name, since
  the check doesn't follow a `use` to the crate it names. So a content-named field whose type is
  a tuple struct over text from another crate gets through when its own crate names a type the
  same: `brief: Bounded` reads its crate's `Bounded`, not the one it imports.
- A struct with named fields, or an enum, is read at its own definition, so only a tuple struct
  is followed into a field.

These are redacted by hand for those limits, and a change to them is checked by review:

- `ToolKey.key` in `crates/bazhen-harness/src/report.rs`, a tool call's whole input;
- `Question.key` in `crates/bazhen-harness/src/codex/approvals.rs`, an elicitation's message;
- `Js` in `crates/bazhen-harness/src/js.rs`, a hook's or a server's JSON;
- `Out.message` in `crates/bazhen-daemon/src/events.rs`, a websocket frame;
- `ServerError.message` in `crates/bazhen-channel/src/rpc.rs`, which may quote a
  request's params.

## Signals

`testing.md` § Hermeticity holds the rule and what the scan reads. In Rust, a signal goes through
the chokepoint for its role, which each failure of `make check` names:

- the holder's: `crates/bazhen-holder/src/guard.rs`;
- tests': the `bazhen-test-signal` crate, a dev-dependency only;
- everything else's: `crates/bazhen-host-guard/src/lib.rs`, listed in `SIGNAL_CHOKEPOINTS` in
  `standards/signals.toml`. It checks that its target is one of its own:
  never 0, ±1 or any pid ≤ 1, never itself, any of its ancestors or its own group, and a group
  only while the kernel says it holds the leader unreaped. A new way to signal goes into that
  crate, with its rules re-proved there: a holder's, once one is signalled from here, also checks
  that the holder's command and start time match, on Linux on a process a pidfd already holds.

The host-guard crate's file joins `PRODUCT_CHOKEPOINTS` in `standards/signals.toml` too, which
`make check` requires of every Rust chokepoint outside the tests' crate: its product code is
exempt, and its own tests send through `bazhen-test-signal` like any others. A caller names it as
`bazhen_host_guard`. Nothing tells falsify which code signals: it reverts and mutates any code,
a caller of a chokepoint included, and judges only in a sandbox (`testing.md` § Falsification).

`Child::kill`, std's or tokio's, needs no chokepoint on a child the code started, while that child
is unreaped and is reaped only through that `Child`: until then its pid can't be reused. A
process inherits an ignored SIGCHLD across `exec`, and on Linux that has the kernel reap the child
behind its `Child`, as `SA_NOCLDWAIT` does once a process sets it. macOS reaps so only for an
ignore or `SA_NOCLDWAIT` the process set itself, since its `exec` clears the flag it reaps by, but
the rule holds there too. So every binary that can run a `Child`'s `kill()` or
`start_kill()`, or start one with `kill_on_drop` not handed `false`, from its product code, its own or its crate's or a crate it depends on, calls
`keep_exited_children` in its `fn main`, which `make check` reads; an example is held as a
binary is. Cargo's targets are at its default places, which `make check` holds them to, so it
finds each. A fuzz target isn't read: cargo-fuzz builds it in a workspace of its own, never as
a binary of ours, and one that kills a `Child` would need its own `keep_exited_children`. A `use`
that names `libc` or a `signal` module and imports `kill`, a glob or a rename, at any depth of its
groups, counts as a raw call, since it hides the `kill` the scan reads for. So does any
`pub use` of either, which would let another file import one through a path of ours. `raise` is
read as `kill` is, by a libc or `signal` module's path or a `use` that brings it in, since other
code names functions `raise`; `pthread_kill` and `pthread_sigqueue` count wherever they are
named. So do `ptrace` and `SYS_ptrace`, since every ptrace request controls the tracee and
`PTRACE_KILL`, `PTRACE_CONT` and others deliver a signal; a path through a `ptrace` module, as
`nix::sys::ptrace::kill`, is a call by that path. And so do the `ioctl` requests that signal a
terminal's foreground process group, which in a holder is every job the user runs: `TIOCSIG`,
`TIOCNOTTY` (from a session leader) and `TIOCVHANGUP`, with `vhangup` and `SYS_vhangup`, which
hang up a terminal as `TIOCVHANGUP` does, and `SYS_ioctl`, whose request a syscall's arguments
hide. A `syscall` counts unless its first argument is a `SYS_*` name by libc's path, since a number, or a
constant of the file's own, says nothing of what it makes, and so does `syscall` taken as a
value, unless the file binds a local, a parameter or a field by that name. An `ioctl` is read the
same way by its request, its second argument, which may be cast by `as`: a number, or rustix's
`ioctl` and its opcode, would send `TIOCSIG` by no name. A `use` that renames `syscall` or
`ioctl` counts too, from whatever crate, since the call is then made by a name the scan doesn't
read. nix's `ioctl_*!` macros count, as they
build a request from numbers, but for a `_bad` one handed a name by libc's path. An `extern`
block that declares `kill`, `raise`, `syscall` or `ioctl`, a `link_name` naming a raw function, a `dlsym`
or `dlvsym` handed one's name, and any `asm!`, or `asm` renamed by a `use`, count too: each
reaches a signal by a symbol or an instruction, which carries no name the scan reads. A kill by a
command line is read in the strings the code joins too, `concat!`, a `+` chain, an array's
`concat` or `join` and `format!` with a string argument, or a binding to one alone captured or
handed by name, as one string; in a program's name
handed to a start through `OsStr::new`, `Path::new`, `PathBuf::from` and the like; and in a
`let`, `const` or `static` holding one, when a start in the same file is handed its name, or a
path ending in it such as `Self::NAME`. And in
the text `include_str!` or `include_bytes!` brings into product code, read as a string written
where the macro is: its path a string relative to the file, or `concat!` of strings, opening
with `env!("CARGO_MANIFEST_DIR")` or not, that being the folder of the nearest `Cargo.toml` above
the file. An include whose path is anything else, an absolute one included, or whose file the
tree doesn't hold, is a finding, as text the scan can't read. A test's includes aren't read: a test's data is for its own
assertions. The
crates
known so far whose methods signal any pid, or hold one to signal (`sysinfo`, `psutil`, `heim`,
`kill_tree`, `pidfd`), are banned in `deny.toml`: a method call is text the scan can't tell from a child's own `kill`.

A chokepoint's product code is exempt only where it calls a raw function by its path. One it
imports, declares as a function (as an `extern` block does), or takes as a value (a `const`
holding it, say), fails, since the file's tests reach that name through `super::` with nothing in
sight the scan reads; a syscall number counts as called only as `syscall`'s first argument, and
a terminal's request only as an `ioctl`'s. Its tests take no glob `use` and name no bare `kill`, a method's
`.kill()` aside, so they reach nothing the product code imports. And no manifest takes `libc` or
`nix` under another name (`package = "libc"`), which the scan, reading their kills by the crate's
name, wouldn't read; a `package` it can't read as a plain string fails too.

## Command-line programs

A program agents run, as the `bazhen` CLI is, starts on every call, and the agents' permission
rules match its command line. So:

- **Parse with clap's builder API** (`clap::Command` and `Arg`), with default features off and
  `std`, `help`, `usage` and `error-context` on. Not clap's derive, which no crate here can compile
  (§ Lints), and not a parser of our own: each verb declares its options once, so its usage and
  what it refuses can't drift from what it parses. lexopt is the fallback if clap's output can't
  be made to fit. It is smaller, but every usage line and per-verb check is then written by hand.
  Either costs about a tenth of a millisecond a call.
- **Every spelling is exact.** Long flags only: no `short`, `alias` or `visible_alias`, and none of
  the `infer_*` settings, which accept a prefix (`--tit` for `--title`). clap adds `-h`, `--help`,
  `-V` and `--version` unless told not to (`disable_help_flag`, `disable_version_flag`), so a CLI
  turns off the short forms always. Bazhen's turns off the long ones too, and has a `--help` of its
  own, which prints the usage of the command's namespace alone, for an agent to read.
  A permission rule that matches `--brief-file` must see `--brief-file`. clap's defaults already
  refuse a prefix and a positional that starts with `-`, and accept `--opt=value`, options among
  positionals, and a global option after the verb.
- **Exit codes are one enum,** each a contract a caller branches on: 0 done, 1 failed, 2 usage,
  3 the daemon isn't running.
- **stdout is the answer and stderr the diagnostics,** each through an explicit writer. Output is
  plain lines a model reads, with no colour and nothing that changes when stdout isn't a terminal.
  A closed stdout (a pipe into `head`) ends the program quietly, not with an error.
- **No async runtime and no daemon dependency** (§ Crates). A call is one blocking exchange over
  the socket; `attach` holds one blocking WebSocket to the daemon instead, or with `--direct`
  speaks the holder's wire to the terminal's holder.

The CLI's gate is black-box (§ Tests, Black-box first): `crates/bazhen/tests/cli` runs the built
binary as a process and holds its verbs, output and exit codes against a fake daemon on its
socket, and `crates/bazhen-daemon-bin/tests/api` runs it against the real one. Neither reaches inside
the CLI, so they certify its behaviour, not its code. Where jj, uv and ruff snapshot a CLI's
output, those suites assert it line by line here.

## Protocol types

The daemon's API is defined by the Rust types in `crates/bazhen-protocol`, and `make schema`
(xtask's `crates/bazhen-xtask/src/schema`) publishes their JSON Schema to
`packages/protocol/schema/`, and writes the web's zod and constants from it into
`packages/protocol/src/gen/`.
`packages/protocol/src/gen-protocol.medium.test.ts` holds the zod to the API fixtures and to the
planted corpus, each case of which the schema's own keywords judge, and the corpus holds the
daemon's edge to the same schema, but for the cases `KNOWN_MISMATCHES` lists. The message types
are hand-written serde. An object that isn't strict accepts fields it doesn't know, so only a
strict one gets `#[serde(deny_unknown_fields)]`, and a field with a default may be missing.
serde's derive reads a struct with named fields from an array of its fields as well, and a
tagged enum, internally or adjacently, from its tag and fields in an array, at any depth, though
the schema says object. So each such type is derived with `#[serde(remote = "<its name>")]` and
named in its module's `crate::object::objects!` call, whose impls read it only through
`object::Object`, which refuses the array (`crates/bazhen-protocol/src/object.rs`). An enum with
fields and no tag can't be guarded so: its fields go in a struct of their own. The remote derive
gives the type an inherent `deserialize` of its own, which takes the array, and a path names it
before the trait's: so code reads such a type only through serde's trait, as a field of its type
or `<Grant as Deserialize>::deserialize`, never `Grant::deserialize`, `deserialize_with =
"Grant::deserialize"` or `with = "Grant"`.

The API fixtures, `packages/protocol/fixtures/api/`, are written by `make schema` from
`crates/bazhen-protocol/examples/emit_api_fixtures.rs`. Their inputs are written by hand, in
`crates/bazhen-protocol/examples/api_inputs/`: a file per message, each a list of examples
`{ "name", "wire" }`, the wire kept as written, a lone surrogate's escape and all, and
`crates/bazhen-protocol/examples/api_inputs/checks.json`, the inputs of each check. The example
adds what the Rust type reads each wire as (`parsed`), and each check's verdict.
`crates/bazhen-protocol/tests/fixtures.rs` decodes each and encodes it back to what was committed,
and `packages/protocol/src/gen-protocol.medium.test.ts` holds the generated zod to the same. The
schema's `--check` fails on a message `schema::add_messages` lists with no file of inputs, and
when a message's examples leave out a place its published schema holds
(`crates/bazhen-xtask/src/schema/coverage.rs`): each property present, each optional one absent,
each nullable one null, each object of named fields sent one no version defines, each value of an
enum and each branch of a tagged union. So every reader is tried on each. A schema keyword the
check can't read (`allOf`, `prefixItems`, `additionalProperties: false` and the like) fails it
rather than passing over its places: teach the check the keyword first.

- **To add a message**, add its type to `schema::add_messages`, and to `MESSAGES` in both
  `emit_api_fixtures.rs` and `crates/bazhen-protocol/tests/fixtures.rs`. Give it a file of inputs:
  an example, and one that adds a field no version defines (`"fieldFromANewerDaemon": { "any":
  [1] }`) to each object that takes one, named for the example it extends with `, with a field no
  version defines in each of its objects`. Run `make schema`, and add an example for each place
  the schema's `--check` names.
- **To change a message**, change its type and run `make schema`. A new field, enum value or
  branch, or a new object, fails `make check` until an example holds it. Review the diff of
  `packages/protocol/fixtures/api/`: a changed `parsed` is a change to what the wire reads as.
- **To add an example**, append it to the message's file of inputs, under a name no other of its
  examples has, and run `make schema`. An input to a check goes in its list in
  `crates/bazhen-protocol/examples/api_inputs/checks.json`.

`make schema` also measures how many cells the holder's engine gives each character
(`crates/bazhen-holder-engine/examples/emit_widths.rs`) and writes it to `packages/protocol/widths/`.
The web's terminal takes its widths from there, so the cursor on the page stays where the holder's
is, and `scripts/terminal-widths.medium.test.ts` holds xterm.js to them. After an upgrade of
alacritty or `unicode-width`, run `make schema` and commit what changes.

The protocol id is the hash of `packages/protocol/schema/`, and no file holds it: a committed one
would be a line every change to the protocol rewrites, so any two of them would conflict.
`protocol_id()` in `crates/bazhen-protocol/src/id.rs` hashes the files that
`crates/bazhen-protocol/src/id/files.rs` lists, which `make schema` writes and which changes only
when a message is added or removed. `protocolId()` in `scripts/vite-plugins.ts` hashes the folder
when the page is built. `make check` holds the list to the schema, and a test in `crates/bazhen`
hashes the folder itself, so neither side drifts. A listed file that is gone stops every Rust build,
`make schema`'s own too: restore it from git, or drop its entry from the list, and run `make schema`
again. The CLI compares the id with the daemon's
`protocolId`, and calls one that differs another build.

Two changes to the protocol can each be right alone, merge without a conflict and be wrong together,
as when one puts a type in a new message and the other changes that type. `make rust-schema-check`
fails on the two together, not on either branch by itself. CI runs it on a pull request merged with
main as main was when the run started, and nothing makes a branch catch up before it merges, so two
that were both green can still turn main red. **Before you merge a change to the protocol,** merge it
with today's main in a scratch clone and run `make rust-schema-check` there, unless main's protocol
hasn't changed since its CI run started. Nothing enforces this step.

A `serde_json::Value` read from JSON from outside, whole or as a field, goes through `bazhen_json`:
`from_slice` for bytes and `#[serde(deserialize_with = "bazhen_json::value")]` for a field. With the
`raw_value` feature, which axum turns on, `serde_json`'s own `Value` reads an object whose first key
is `$serde_json::private::RawValue` as that key's string parsed again as JSON; a map `serde_json`
writes sorts its keys, `$` before any letter, so a user's key of that name comes back first. No lint
can tell a `Value` read from a typed one, so review holds this.

The Rust types are the source, and the schema and the web's types are generated from them, as
Oxide's dropshot and progenitor do. The other way was tried: typify, on every schema, fails on the
event and agent-reference unions, names each nested type by where it sits because the schemas
inline them, and writes `#![allow]`s the scan refuses.

## Async and the daemon

Only code that serves many connections at once is async, and only the daemon's crates take an
async runtime (§ Crates). A crate the CLI or the hook shares stays blocking.

- **tokio, multi-threaded, built in `main`** with `tokio::runtime::Builder`, and in tests by a
  helper (§ Lints says why not its macros). A test of the daemon runs its futures on
  `bazhen_daemon::testing::Runtime`, which `try_runtime()` and `try_paused()` give and any tokio
  runtime turns into: tokio's own `block_on` is compiled again for each future it is given, and
  the tests give it over a thousand (§ Build profiles).
- **Every task has an owner.** A `TaskTracker` or a `JoinSet` holds each spawned task, and
  shutdown waits for them: a task nothing awaits loses its error. Once tokio is a dependency,
  `clippy.toml` disallows `tokio::spawn` and `tokio::task::spawn`, so a spawn goes through one.
- **Cancellation is one tree.** One `CancellationToken` from shutdown, a child per connection,
  terminal and agent, and every loop selects on its own. A `select!` branch holds only a
  cancel-safe future; one that isn't (a read into a buffer it owns) runs in a task of its own.
- **Every external wait has a deadline,** as the hook's do: `tokio::time::timeout` around a
  socket, a child or a peer.
- **Nothing blocks the runtime.** SQLite, file reads and anything else that blocks run on a thread
  of their own or in `spawn_blocking`, and no std lock is held across an `.await` (clippy's
  `await_holding_lock`).
- **HTTP:** axum on hyper, on a tokio `UnixListener` for the socket and a TCP listener for the
  web. Every route has a body limit, the protocol's error shape is made in one place, and
  WebSockets go through axum's.
- **SQLite:** rusqlite with SQLite bundled, so the version is the lockfile's, not the host's. WAL,
  `STRICT` tables, and a database file of mode 0600. One thread owns the connection that writes;
  readers open their own. Migrations are a named set the database records as applied. A layer's
  SQL runs through the store's gate, a SQLite authorizer holding each statement, its migrations'
  too, to what the layer owns, every index included; around each of its migrations the store
  reads `sqlite_master` before and after, refusing an object the migration made, dropped or whose
  SQL it changed that the layer doesn't own, as a rename to another owner's name, which the
  authorizer sees by its old name alone, and a foreign key acting across owners, which no
  authorizer sees. A layer owns no name a core migration makes but a table it lists in `adopts`,
  which the store checks as its own case: no core table may act on a change to its rows, and none
  that proves or answers a caller may be adopted. The gate holds only while rusqlite is built
  without `cache`, `functions` and `load_extension`, which `make check` checks in Cargo's resolve.
- **Logging:** § Logging, with a span per connection, terminal and agent, and no token, device
  secret or brief in a field.
- **The daemon serves only what it has.** A `/v1` path it has no route for answers 404: a surface
  it doesn't have is closed, never open.

### Databases an older daemon wrote

`crates/bazhen-store` runs every migration a Bazhen daemon has shipped, byte for byte and in its
order, held to the store golden (`packages/protocol/fixtures/store/`), so a database any earlier
daemon wrote opens. A migration after the golden's has an upgrade test of its own in Rust,
appended to `crates/bazhen-store/src/migrations/tests.rs` and never changed once it is on main
(testing.md § Writing the test, Migrations), and the store refuses a database whose recorded
migrations it doesn't know.

A layer's migrations, run after the core's, are held the same way: `HOMES` in
`crates/bazhen-standards/src/migrations.rs` lists the store and each layer crate, starting with
`crates/bazhen-work`, and a new layer joins with a line there. Each of its migrations is a SQL
file in the layer crate's own migrations folder, listed in its migrations.rs and never changed once
it is on main, and its migrations' tests.rs is append-only. Its file is narrower than the store's: it takes
`Migration` from bazhen_store, defines `MIGRATIONS` alone, and writes each entry out whole, with
no code to run. Each layer migration has an upgrade test of its own in that file, which calls
`upgrades_through("<its name>")`. No other product code builds or renames a `Migration`: outside
the store's crate and each listed migrations.rs, the check refuses `Migration { … }`,
`Migration as` and a `type` alias of it, so a migration can't ship where no rule holds it.

What a layer shipped is also held by value, whatever source builds it:
`crates/bazhen-daemon-bin/shipped.jsonl` records each migration (layer, name, SQL) and event type
(layer, name, entity) the layers in the binary's `LAYERS` have shipped, one JSON line each. A test
of that crate fails on an entry the build changed or no longer has, and on one the build has that
the file lacks, printing the line to append. So a layer that shipped a migration or event type
can't leave `LAYERS`; one that shipped neither, only attention or wait kinds, has no line and can.
The standards check holds the file append-only against main, as `APPENDED` in
standards/tests.toml lists it: main's copy must be where it starts, byte for byte, and the list
only gains entries, so the file can't move to be held to nothing.

An event type needs no migration, so a database a later daemon wrote, with event types this
build doesn't know, opens. The stream sends such an event with its type's name and a payload of
`{}`, its stored payload unread, and goes on past it; the web client reads the state again, as on
any event. A known type stored about another entity than its own, or a payload that isn't a JSON
object, still fails the stream with 1011.

## Build profiles

The root `Cargo.toml` holds the profiles, and `ROOT_TABLES` in
`crates/bazhen-standards/src/manifests.rs` pins them.

- **`dev`**, which `test` inherits, keeps line tables, not full debuginfo
  (`debug = "line-tables-only"`): a panic's backtrace still names each frame's function, file and
  line, though in optimized code, such as bazhen-client's opt-level 3 build, an inlined frame may
  fold into its caller; a debugger sees no locals. The test gates' build is the largest a gate
  makes, and its peak is mostly the LLVM codegen of bazhen-daemon's unit tests. When line tables
  came in, in test-real's container at 8 jobs, they peaked at 3.7-4.0 GiB where full debuginfo
  peaked at 4.1-5.4, and built in 42-51 s against 55-72: two or three runs of each, so a clear
  shift, not a proven bound. The crate has grown by two fifths since. `testing::Runtime` (§ Async
  and the daemon) took a clean build's peak from 5.0-5.1 GiB back to 3.9-4.4, and that of building
  again after ten commits from 5.4-5.8 to 4.9-5.1, of a 6 GiB cap (`MAX_BUILD_JOBS` in
  `crates/bazhen-xtask/src/gate.rs`). The setting is in `dev`, not a `test` profile of its own:
  `test` applies to every crate `cargo test` builds, dependencies too, so a `test` that differs from
  `dev` makes `cargo build` (`make build-holder`, the holder the containment tests start) and the
  tests build each crate twice.
- **`standards`** is `dev` at opt-level 1, for the standards checker alone: only
  `scripts/xtask.sh standards` builds with it. The checker parses every source of the repository on
  one core: 70 s unoptimized, 14 s so. Its first run in a checkout, build included, takes about
  26 s at 4 jobs, as it shares no dependency with the other rails' `dev` builds. An opt-level in
  `dev` instead would slow every crate's first build to speed up one tool.
- **`release`** builds the binaries `make build-*` builds: the ones `make dev` runs, and the ones
  the api, e2e, test-real and falsify suites run. nextest's own test binaries build the `dev`
  profile. `release` uses thin LTO over 16 codegen units, so cross-crate inlining happens with
  every core at work. Measured on a developer machine, a one-line edit in `bazhen-store` rebuilt
  the daemon in 19 s, against 79 s under full LTO over one codegen unit. The daemon binary is
  about a quarter larger than under full LTO.
- **`release-holder`** is `release` with `panic = "unwind"`, because the holder catches a panic in
  its engine (§ Panics).
- **`dist`** is for a binary shipped to users: full LTO over one codegen unit, the smallest
  build and the fastest to run. Its whole-program link runs on one core and grows with every
  crate the daemon links, so only `make release-archive` builds it: at 4 jobs the three programs
  took 304 s, against 215 s in `release`, and the archive is 7% smaller. It aborts on a panic, as
  `release` does, so the holder never ships from it: the holder always ships from
  `release-holder`. A holder built to abort only warns at start that a panic will end it.

## Dependencies

- **Pin exactly in `[workspace.dependencies]`** (`proptest = { version = "=1.12.0" }`) and take
  it in a member with `{ workspace = true }`, so one version serves the whole workspace; a crate
  of ours goes there as a `path`. The standards check fails on anything else. Disable default
  features you don't use. Upgrade one foundational crate per commit: one most of a crate's code
  is written against, such as serde, the async runtime or rustix, whose upgrade can change
  behaviour everywhere at once.
- **`make deny`** runs cargo-deny with `deny.toml`. It fails on a licence outside the
  allow-list (dev-dependencies included), an advisory or a yanked crate, two versions of one crate,
  a wildcard version, or a source other than crates.io. It reads the dependency tree for the triples
  Bazhen is built for, Linux and macOS on x86_64 and aarch64 (`[graph] targets`): a crate only
  Windows builds, such as alacritty_terminal's `windows-sys`, is neither checked nor a second
  version. A new licence joins the allow-list in the commit that needs it, naming the crate:
  Unicode-3.0 is there for `unicode-ident`, which `serde_derive` and `thiserror-impl` build on. A
  crate that brings a second version of one already in the tree (`syn`, say) aligns the versions
  rather than relaxing `multiple-versions`. Then it resolves each fuzz crate
  (`crates/*/fuzz`), a workspace of its own whose `Cargo.lock` names the crate it fuzzes by path,
  with `cargo metadata --locked`, and fails on a lockfile that a change to that crate's
  dependencies left stale. `cargo update --workspace --manifest-path crates/<crate>/fuzz/Cargo.toml`
  brings one up to date, changing no version it needn't.
- **An advisory fails `make check` on every branch the day it is published,** main included,
  with no code change. That is deliberate: the fix is to upgrade the crate, or, when the advisory
  can't reach our use of it, to list its id in `deny.toml`'s `[advisories] ignore` with the
  reason.
- **Prefer the standard library** in a binary on a hot path. The hook runs on every tool call, so it
  takes no serde, async runtime or HTTP stack: rustix and `bazhen-pid` for what std can't read of a
  process, and `bazhen-client` for the socket.

## Tests

`testing.md` holds for Rust: sizes, hermeticity, behaviour names, fakes over mocks, no sleeps.
What differs:

- **Run with nextest** (`make test-rust`), which runs each test in its own process, so one
  test's panic or leaked state can't reach another. nextest doesn't run doctests, so an example in
  a doc comment is documentation, not a test; the first library crate with one adds
  `cargo test --doc` to `test-rust`. Unit tests sit in a `#[cfg(test)] mod tests`
  at the bottom of the file they test; tests of a crate's public API go in its `tests/`.
- **Property tests with proptest** for every decoder and state machine: a round trip through
  the encoder, and the decoder's answer for every malformed input, such as every truncation
  (`crates/bazhen-hook/src/lib.rs`, `mod properties`).
  - **A pull request tests the change, not the draw.** xtask's gates (`gate_env` in
    `crates/bazhen-rails`) fix `PROPTEST_RNG_SEED` for every gate and for falsify, and drop
    `PROPTEST_CASES`, so each `proptest!` block runs the case count its code gives (proptest's
    256 where it gives none). A run sees the cases the last one saw, so a property that fails on
    a pull request failed because of what changed. Changing the seed changes every property's
    cases at once: do it on purpose, never to get past a failure.
  - **New cases are drawn nightly**, by the `properties` job in `.github/workflows/fuzz.yml`,
    round after round on random seeds that it prints. A red run fails with the commit and the
    command that replay it, and GitHub emails it to whoever last edited the job's `cron` line.
    No issue is filed. A failure comes back with its fix as a named test of the shrunk case, plus
    the `cc` line proptest wrote, committed to the crate's `proptest-regressions/<file>.txt`.
    proptest replays every line in that file for every property in the source file, before its
    own cases. Don't commit a line a mutant produced.
- **Snapshots with insta, for protocol frames only.** An encoder's output is a contract other
  languages read, so a reviewed snapshot of it is the right assertion. insta joins
  `[workspace.dependencies]` with the first crate that needs it. The holder protocol, which
  TypeScript speaks too, is pinned instead by fixtures, frame by frame: bazhen-holder-proto's
  `emit_fixtures` example writes its current version's, which the TypeScript codec must match,
  and each older version's stay as its peers sent them, which the crate must still read. Those
  are pinned by hash in `FROZEN_HOLDER_FIXTURES`, and `make check` holds every file under them to
  the merge base with main, so an edit, removal or a file added there fails it, even one that
  changes its pin in the same commit: `crates/bazhen-holder-proto/tests/fixtures.rs` reads `packages/protocol/fixtures/holder/`.
  This is the one exception
  to `testing.md`'s "no snapshots of terminal output": screen contents are still asserted byte by
  byte.
- **A cargo-fuzz target for every decoder.** Bytes a peer sends are whatever it sends, so every
  function in a crate's `src` directory that takes bytes from outside, whatever its name or
  visibility, is taken for a decoder. It takes them by a parameter (a byte slice or buffer, a reader
  of any kind, stdin, a child's output, a WebSocket), or by reading them in its body
  (`.read(&mut buf)`, `std::fs::read`, `rustix::io::read`, `recv`, a `BufReader`,
  `io::stdin().lock()`, a closure's read included). A socket, a file or an fd in a signature isn't bytes: holding one is not
  reading it, so a function that only binds, borrows or sets one up needs no entry. A struct or enum
  of the same crate that carries bytes (a byte field, a parameter bounded by a byte trait, or a
  field of such a type; an enum by its variants' fields, not their names), or one of another
  crate that this crate brings in (by a `use` or a path, through the crate, a module of it, an
  alias for either or another crate's re-export, the crate under its package name or a name a
  manifest gives it), is a byte type too: a function taking one
  is a decoder, as is a method of it taking `self` that can reach the bytes, as a stateful frame
  reader reads through `self`. A method reaches them when its body uses a field holding them
  (`self.buf`, `let b = &self.buf;`, a closure or a helper given it), uses `self` other than by a
  field (handed on, matched, destructured), calls a method of its own that reaches them, or calls
  one with no body in the file. One that only reads the type's other fields, as a getter of an id
  does, isn't a decoder. Every method taking `self` counts when no field pins the bytes: on an enum,
  a struct whose bytes come by a type parameter bounded by a byte trait (`struct R<T: Read>`), and
  in an impl bounded by one (`impl<R: Read> Reader<R>`). A method taking another value of its own
  type (`other: &Self`) is a decoder too. A byte field `pub` to other crates fails unless it is
  listed in `PUBLIC_BYTE_FIELDS` with why its bytes aren't from outside: another crate reads it
  where the rule doesn't look. So does a struct, or an enum's variant, whose fields the rule can't
  split, since it can't tell which hold bytes. A variant's fields are public wherever its enum is,
  so a function whose pattern binds a field of a variant holding bytes takes them, however it got
  the value: a match arm, an or-pattern, a guard, `if let`, `let … else` (typed too), `matches!`,
  a `for`, a closure's parameter, a `select!` arm, a destructuring assignment, nested in a tuple,
  slice or `Some(…)`, with generic arguments (`Msg::<T>::Raw`), or a value holding the variant
  whole by `r @ Reply::Data { .. }` or `r @ Some(Reply::Data { .. })`. One that matches with
  `{ .. }` or binds only other fields doesn't, nor does one that builds the variant, compares it
  in a guard, indexes by it or hands it on: the function it is handed to takes the enum in its
  signature.
  `make check` fails until each is listed in `FUZZED_DECODERS` (`standards/decoders.toml`) with the
  fuzz target that calls it, or in `NOT_DECODERS` with why it isn't one: an encoder, a function that
  reads bytes only to hand them to a fuzzed decoder, one reached only through a fuzzed decoder. A
  module compiled only under test (`#[cfg(test)] mod name;`, and the modules inside it) isn't read.
  A method is listed with its type (`lib.rs::Reader::next_frame`). A stale entry, an entry with no
  reason, a type alias of a byte type and a `use … as` renaming one fail too (`as _`, which brings a
  trait's methods into scope, is fine), as does a `use` bringing in a variant that carries bytes by
  its own name (`use Reply::*`), which a pattern could then name bare, and a manifest whose
  `package` name isn't a plain string, since the rule couldn't tell which crate it names.
  - **Text is not taken for bytes**, because most functions taking `&str` parse text the program
    made itself. A decoder of a text protocol whose input doesn't pass through a fuzzed byte
    decoder first is listed in `FUZZED_DECODERS` by hand, with its own target, and review checks
    for it: `shell_report::micros` takes the `$EPOCHREALTIME` a shell passes as an argument, so
    `crates/bazhen-hook/fuzz/fuzz_targets/shell_report.rs` drives it.
  - **The rule is a reviewer's net, not a proof.** It reads signatures and the names of reads in a
    body, so it can't see a function a macro generates. Nor can it read an impl or a function
    written in a macro call's arguments, which syn leaves as tokens, so it names each one, and fails
    until it is written outside the call. Nor can it see a read through a wrapper whose method isn't
    named as a read (a `next_message()`), or a trait's default method reading through a method the
    trait requires (`fn kind(&self) -> u8 { self.raw()[0] }`). A read is a method given something
    to read into, so a channel's `recv()`, an iterator's `peek()` and `OpenOptions::read(true)`
    aren't reads, and neither is a bare call to a function of the same file, which is read where it
    is defined. It finds a pattern on a byte variant by the enum's name, so it can't see one written
    through an alias of the enum the rule fails anyway, a qualified path (`<Msg>::Raw(b)`), or a
    macro of the crate's own that takes the pattern apart. And a type parameter with no bound
    (`enum E<T> { Data(T) }`, `struct S<T> { b: T }`) carries bytes only where it is used as
    `E<Vec<u8>>`, so the type isn't a carrier: a function taking `E<Vec<u8>>` is found by its
    signature, but one that matches a value it got by a call isn't. Review checks those by hand. Two looser edges are known, and review covers them too: a
    target that names a type and calls `.decode(` on a value counts as driving that type's `decode`,
    so the reviewer checks the value is of the listed type; and a method that only measures or
    clears a byte field (`self.buf.len()`, `self.buf.clear()`) uses it, so it counts as a decoder
    and needs a `NOT_DECODERS` entry with its reason. That is expected, not noise.
  - **A call on a field of a carrier reaches its bytes unless the rule can name the method rustc
    calls.** It clears `self.runtime.size()` only when every struct the field may be (behind at
    most `&`, std's `Arc`, `Rc` or `Box`) has an inherent `size` whose signature carries no bytes,
    under every cfg and for every instance. An impl with a bound or a `where` clause
    (`impl<O: Output> Holder<O>`), or one for a single instance (`impl Runtime<Fast>`), doesn't
    count. Nothing else may answer the call either: no `Deref`, no trait impl for the type or for
    every type that may answer that name, no trait a `use` in the file may bring in from another
    crate, and no attribute on the type but the compiler's own and std's derives, so a serde or
    thiserror derive counts against it. Any macro, anywhere in the workspace, that is neither
    std's nor listed in `FOREIGN_MACROS` may write an impl the rule can't read, and so may an
    attribute that is neither the compiler's own nor a derive's helper. A call of one of the
    workspace's own macros counts too, since its body may assemble an impl from the tokens it is
    handed. Any of these makes every such call reach. `FOREIGN_MACROS` holds each macro to the
    crates whose source a review read: the version, from crates.io, with the checksum Cargo.lock
    had. It fails when the lock takes another version or source, or another checksum, and when a
    manifest renames one of those crates or takes another under its name, until someone reads the
    expansion again. What the rule still takes on trust: a listed macro by its path, a derive's
    helper (`serde`, `error`, `from`, `source`, `backtrace`, `default`) by its name, and a derive
    to write impls only for the type it is on. It reads a struct as written when it decides
    whether the struct carries bytes at all, so it can't see an attribute macro adding a byte
    field. An impl's head is read with its brackets counted, so an array (`where [u8; 4]: Sized`,
    `[u8; 8 >> 1]`) or a const block (`Gate<{ N > 1 }>`) in it is read too; a head it still can't
    read, its brackets unbalanced, fails the check with its file and line. A nightly
    `default impl` or `const impl` isn't read at all.
  - The targets live in `crates/<name>/fuzz/fuzz_targets/<target>.rs` (cargo-fuzz's layout),
    with seed inputs in `fuzz/seeds/<target>/`. The fuzz crate is a workspace of its own, its
    dependencies pinned exactly. A target asserts what must hold of every input, not only
    that nothing panics: `crates/bazhen-hook/fuzz/fuzz_targets/parse_reply.rs` checks that a
    reply `parse_reply` accepts is one the reader saw end where it does.
  - A crate with a decoder needs a library target, because a fuzz crate can call only a
    library. The decoder is `pub` there; the binary, if any, is a `main` that calls the
    library, as `crates/bazhen-hook/src/main.rs` is.
  - `.github/workflows/fuzz.yml` runs every target nightly, and for a minute on a push to main that
    changes the Rust, side by side, each crate with its own build cache. It doesn't run on a pull
    request. A pull request builds, and doesn't run, the targets of the crates its change can
    break: `make affected` names each crate whose fuzz crate builds on a crate the change rebuilds,
    by the path dependencies of its fuzz manifest, and CI's `rust (linux, fuzz)` builds them with
    `make fuzz-build`, which checks each fuzz lockfile first and goes on past a crate that fails;
    `rust (linux)` fails with it. A push fuzzes every crate, not only those its
    change reaches (its `paths` filter decides whether the workflow runs at all), in a few jobs of
    several crates each, `PUSH_JOBS` in the workflow, balanced by their measured minutes, and saves
    neither builds nor corpora. Nightly, ten minutes a target, a crate's targets are split across
    jobs of at most `TARGETS_PER_JOB` (3), so that none outlasts its timeout, and on main a `build`
    job builds each crate once, before its target jobs restore it. On main, a `corpus` job saves
    each crate's corpus once its target jobs have all passed, each target's minimised first by
    libFuzzer's merge, since libFuzzer deletes no file it added. It fails, rather than saving nothing,
    when every target job passed but a crate's marks are missing, so a lost mark is seen. The `fuzz`
    check passes when every fuzz job did. The fuzz jobs alone build on nightly, because libFuzzer's
    instrumentation needs it, pinned with cargo-fuzz's version in `.github/fuzz.env`, which the
    `fuzz-setup` action installs and `make fuzz-build` reads; everything else builds on the pinned
    toolchain. Its `properties` job runs the property tests (above), not the targets. To build a
    crate's targets as a pull request does, `make fuzz-build ARGS="--crates <crate>"`. To run a
    target locally, install that nightly and `cargo install --locked cargo-fuzz@0.13.2` once, then
    run, from the crate's directory as the `fuzz` workflow does, `../../scripts/xtask.sh capped
    --memory 4G --time 30m -- cargo +nightly-2026-11-01 fuzz run <target> -- -rss_limit_mb=2048
    -max_total_time=600`. `make capped` can't take its place: it runs from the root, where
    cargo-fuzz finds no `fuzz` directory. cargo-fuzz starts its target without cargo's test runner,
    so the cap and libFuzzer's own limits are given by hand.
- **A target of tests that doesn't compile at the base is listed one commit back, at most
  three.** Falsify lists the tests at the base and at HEAD. When main itself doesn't compile,
  HEAD doesn't list either, so every branch is refused there, but the one that repairs main. For
  that one, falsify reads which targets cargo couldn't compile, lists every other target at the
  base, and lists only those at the newest of the base's first-parent ancestors where they
  compile, at most three back, saying which. No test is told the base's by its name: every test
  of such a target new since that ancestor is judged, so the fallback never judges fewer tests.
  It refuses, as when the base doesn't list, when cargo's output names no such target, a library
  itself, or anything else; when no ancestor within three compiles the target; when the commits
  from that ancestor to the base delete a `fn`, a `mod` or a test attribute in the target's
  package, or add or delete a `cfg` attribute, a `#[path]` or an `include!` there, as they could
  take away a test the branch adds back; and, saying so, when the Rust half's time runs out. What
  that misses: a test taken away by editing a macro's list of cases, by code outside the
  package's folder, or by a build script that generates tests.
- **Falsify judges Rust tests by mutating the change, not by reverting it.** A Rust unit test
  lives in the file it tests, so reverting the source would revert the test, and a test of a new
  function wouldn't compile without it. When a branch touches `crates/` or the Cargo files,
  `make test-falsify` has nextest list the tests at the base and at HEAD, so it finds every new
  test however it is declared (`#[test]`, proptest, a macro of the crate's own). A new test the
  default profile's `default-filter` (`.config/nextest.toml`) leaves out is SKIPPED: no run of
  that profile runs it, so falsify neither runs nor judges it. That isn't a pass, and it doesn't
  fail the check. It then has
  cargo-mutants list the mutants of the code the branch changed, and runs the new tests against
  them, one mutant at a time, in a throwaway worktree. A test that passes unmutated, fails
  twice under one mutant by panicking in test code, and passes again once the mutant is undone,
  is KILLED, and the mutant is printed beside it as its control. In test code means every place
  the failure names from its first panic report on (from the first `panicked`, wherever it
  starts: the default hook's `thread '…' panicked at`, or a product binary's `panicked at` on
  its stderr or `panicked location=` in its log; its site, its message and all that follows)
  is an item under a bare
  `#[cfg(test)]`, a file of a module declared by a bare `#[cfg(test)] mod name;`, directly on
  the declaration, with no other attribute (and of the modules inside it, which inherit its
  cfg), or a file in the crate's `tests/`, and isn't a
  line that calls a product `#[track_caller]` function: the test's assertion, or an `unwrap` in
  it, but not a crash, a timeout, a panic in product code, the standard library or a dependency,
  or a failure on state an earlier run left. A panic in a test-support module compiled only under
  test is the test's own, as one in a helper inside a test module is, and so is a line calling
  that module's own `#[track_caller]` helper; a failure that also names a line of product code
  still isn't, nor is a test that caught a product panic, or ran a binary that panicked, and
  then asserted, since that panic was reported first. What the test printed before its first
  report isn't read: it tells of the test's progress, as falsify's own lines do in a test that
  judges a branch in its process, not of where it failed. So a test that asserts on falsify's
  own output names no place in its failure message: `assert!` with a fixed message, not
  `assert_eq!` on text that names a mutant's place. A `panicked` in an inner run's output
  starts a report too, of either shape, and so does falsify's indented quote of it (after "the
  end of what it printed"): reading starts at that `panicked`, so a case whose inner run
  printed one before the case asserted is refused, as what follows names the fixture's places.
  Keep test
  modules at the top level of the file, as rustfmt lays them out: falsify ends a test item at the
  next line that starts at column 0. Each new test may run 120 s unmutated, and under a mutant
  four times as long as it took unmutated, from 10 s to 120 s, so a mutant that hangs it ends it
  and the limit scales with the machine. Each run under a mutant may take half again as long as
  the unmutated run, build included, from 5 to 15 min. A test a mutant ran out of time never
  counts as killed, so a limit can turn a kill into a control asked for, never the reverse. The
  run starts no more mutants once every new test is killed, after 100, or once 75 min have passed
  since the Rust half started, which leaves the vitest half its time; the mutant then running
  finishes and counts. Mutants run one changed file's at a time in turn, so the cap reaches every
  file the branch changed, however many mutants the first has. Any other
  new test is INVALID: one that fails or runs out of time unmutated, one no mutant killed, or one
  a branch with no Rust source change can't be mutated for.
- **An INVALID Rust test needs a control falsify runs.** Break the code by hand, watch the test
  fail on its assertion, and commit the break as a ` ```diff ` block in a commit message on the
  branch, with a line naming the test by the full path nextest lists:
  `Control: shell_report::tests::reads_epochrealtime_at_any_precision_in_microseconds: drop the
  fraction -> left: Some(1794743826000000), right: Some(1794743826284789)`. Commit it with
  `--cleanup=verbatim`, so git keeps the block's blank lines. A commit may name several tests
  its break fails; a test its `Control:` lines name is judged by those breaks and no mutant.
  Before any test runs, falsify refuses a break that doesn't apply to HEAD, that does more than
  modify text, that changes no code (a literal's text is code; comments and layout aren't), that
  adds a `#[track_caller]`, in a `cfg_attr` or not (a panic in the function would name the
  test's line, as though the test asserted it), or that changes a file `cargo build -p <the
  test's crate>` doesn't compile (from the dep-info of that build, with the crate's features but
  those only a dev-dependency turns on, so a dev-dependency's crate and anything else only tests
  compile is out), a build script, the file of a module declared
  under `#[cfg(test)]` or a feature only a dev-dependency turns on (as rustc finds it, `#[path]`
  included, and the files of the modules declared inside it), or a line compiled only for tests:
  under `#[cfg(test)]` at any depth, or under such a feature, at HEAD or as the break writes it
  (`#[cfg(not(test))]` code is the product's). A line an `if`, `while` or `match` holds whose
  condition has a `cfg!(…)` naming `test` or such a feature counts as test code too: the whole
  `if`, its condition, its blocks and every `else if` and `else`, whatever `&&`, `||`, `!` or
  `not(…)` joins the `cfg!` to, since one of its blocks runs only under that cfg, or which one
  can't be told. A `cfg!` anywhere else counts its own lines, and a `#[cfg_attr(test, …)]` isn't
  test code. Falsify reads no further than the source shows: a value a `cfg!` leaves in a
  binding, or a function only a block a `cfg!` decides calls, such as a tripwire a sandbox
  feature turns on, reads as product code, so don't control a test by breaking one.
  A break may also change a shell script at the top of `scripts/` (`scripts/<name>.sh`) that a
  string literal names, as `"xtask.sh"` or `"scripts/xtask.sh"`, in a Rust source of the test's
  crate that `cargo build -p` compiles, so a wrapper test can be controlled by breaking the
  script it pins. A whole file counts: one only tests compile, as under `tests/`, opens no script,
  though a test module inside a compiled file does. Not one that `.cargo/config.toml` names, as
  cargo's runner that starts every test binary falsify runs, nor one `standards/signals.toml`
  names, both as HEAD has them; and a change to a script's whole-line `#` comments alone, its
  `#!` line aside, changes no code. Then, after the unmutated run and before any mutant, it applies
  each break at HEAD: the test must fail under it twice on an assertion of its own and pass again
  once it is undone, and is then CONTROLLED, with the break's commit printed beside it. A break that
  doesn't hold, a `Control:` commit with no block, or a break the 75 min deadline left unrun leaves
  the test INVALID, with why. At most 20 commits may carry a Rust control's break, each run up to
  three times; give the controls of tests that break the same code one commit. A test whose name
  can't be run alone, or that shares its name in its crate, the base's tests included, takes neither
  a mutant nor a control: falsify asks to rename it. A `Control:` line naming a Rust test the branch
  doesn't add names no new test, and fails falsify.
  A Rust test that replaces a TypeScript test file needs neither a mutant nor a control: the commit that deletes the
  file and adds the Rust tests says so with one trailer per deleted file, naming it by its path in
  the repository: `Port: tests/cli/tasks.test.ts`. Each new test of an integration test file under `crates/<crate>/tests/` that commit adds, and no later commit changes, that passes unmutated is PORTED, which counts as killed; one that fails unmutated is still INVALID. A commit that also changes a crate's `crates/<crate>/src/` ports nothing: its tests are judged as any new test is. A `Port:` line naming anything but a `*.test.ts` file its own commit deletes, and HEAD doesn't have, fails the check before any test runs. A test moved to another crate or module with its source unchanged is named by a `Moved: <old target> › <old path> -> <new target> › <new path>` line, a side naming a test or a module of them, and is MOVED, which counts as killed, when it passes unmutated and its `fn` item is the base's byte for byte apart from its own indentation (`testing.md` § Controls for INVALID tests). Each test process runs under the cargo runner's
  memory cap (`testing.md` § Memory and time caps), and a mutant whose run had one killed there is
  listed INVALID with that reason, as one that ran out of time is. Install cargo-mutants once:
  `cargo install --locked cargo-mutants@27.1.0`; the `make test-real` image carries it, and
  cargo-nextest, at the versions `crates/bazhen-xtask/rust-tools.json` pins.

**Black-box first.** A Rust component is certified by the suites that drive it from outside, as
`testing.md` § Black-box behaviour tests describes: `crates/bazhen-daemon-bin/tests/api` delivers
mail to real harness CLIs through the hook, and a program that holds terminals gets a contract
suite that drives it over its socket. Rust's own tests pin the internals; a behaviour a user or the daemon
can observe gets its test in those suites, so they keep certifying it if the other side is
rewritten.
