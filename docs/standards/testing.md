# Testing standards

A test is worth keeping when it would fail if the behaviour it names broke. Everything on this
page serves that rule, or keeps tests from hurting the machine and each other.

| Rule                                                                              | Enforced by                                                                     |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| A test that passes without the change it accompanies is rejected                  | CI on pull requests (`make test-falsify`)                                       |
| Each test falsify can't judge needs a `Control:` whose break falsify runs         | CI on pull requests (`make test-falsify`)                                       |
| A web test falsify can't judge needs no `Control:`, but must pass at HEAD         | CI on pull requests (`make test-falsify`)                                       |
| Small tests (`*.test.ts`) touch no files, sockets, processes or databases         | `make lint`                                                                     |
| No `.only`, `.skip`, assertion-free tests, or conditionals inside tests           | `make lint` (vitest rules)                                                      |
| Every source file with runtime code has a sibling test, or a named covering test  | `make check` (`scripts/check-standards.ts`)                                     |
| Test files type-check                                                             | `make typecheck` (`tsconfig.dev.json`)                                          |
| Tests that run the daemon and real agents start only on a disposable host         | api and e2e setup                                                               |
| Tests can't reach the user's tmux servers                                         | api and e2e setup                                                               |
| Test runs refuse to start when the machine is short of PTYs                       | api setup; the holder's binary tests                                            |
| Holder tests use only their own home, reach no tmux, and leave no holder running  | the holder's binary tests and their ledger                                      |
| A signal is sent only from a chokepoint that checks its target                    | `make check` (`scripts/check-standards.ts`; `crates/bazhen-standards` for Rust) |
| A test that may signal processes it didn't start runs only in a sandbox           | `make test-rust-all`; `require_sandbox()`                                       |
| Suites never synthesise CPU load on a shared machine                              | review; `--cpus` quota on each container                                        |
| Every test runs under a memory and time cap                                       | `make check`; vitest setup; cargo's runner                                      |
| Fakes over mocks; behaviour-named tests; no snapshots of terminal output          | review                                                                          |
| Behaviour tests are black-box: they reach the daemon only through public surfaces | review                                                                          |

Rust tests follow this page too, with the differences in `rust.md` § Tests: nextest, proptest,
insta for protocol frames, cargo-fuzz for every function that takes bytes from outside, and
falsify judging new tests by mutating the change instead of reverting it, with a `Control:`
trailer naming each test it can't judge.

## Sizes

Size is about what a test touches, and the file name declares it. The sizes follow _Software
Engineering at Google_.

| Size   | File                                              | May touch                              | Runs in                                            |
| ------ | ------------------------------------------------- | -------------------------------------- | -------------------------------------------------- |
| small  | `src/**/x.test.ts`                                | memory only                            | `make test`, in parallel, milliseconds             |
| small  | `scripts/*.test.ts`                               | memory only                            | `make test`                                        |
| small  | `tests/support/*.test.ts`                         | memory only                            | `make test`                                        |
| medium | `src/**/x.medium.test.ts`                         | temporary files, subprocesses, sockets | `make test-medium`                                 |
| medium | `scripts/*.medium.test.ts`                        | temporary files, git, subprocesses     | `make test-medium`                                 |
| medium | `tests/support/*.medium.test.ts`                  | temporary files                        | `make test-medium`                                 |
| medium | `scripts/*-bench.medium.test.ts`                  | the hook and CLI binaries, timed       | `make test-bench`                                  |
| medium | `crates/bazhen-holder/tests/binary/**`            | holders and real PTYs                  | `make test-real ARGS=holder`                       |
| medium | `crates/bazhen-stand-in-daemon/tests/chaos.rs`    | holders under a daemon's faults        | `make test-real ARGS=holder`                       |
| medium | `crates/bazhen-host-guard/tests/containment.rs`   | holders in real systemd scopes         | `make test-containment`, CI's containment job only |
| large  | `crates/bazhen-daemon-bin/tests/make_dev.rs`      | `make dev`'s daemon and vite, a pty    | `make test-real ARGS=api`                          |
| large  | `crates/bazhen-daemon-bin/tests/service.rs`       | the daemon as a real systemd service   | `make test-containment`, CI's containment job only |
| large  | `crates/bazhen-daemon-bin/tests/api`              | the daemon as a process, holders, CLI  | `make test-real ARGS=rust`                         |
| large  | `crates/bazhen-daemon-bin/tests/api/fleet.rs`     | 25 real agents on a daemon killed -9   | `make test-real ARGS=fleet`, never CI              |
| large  | `crates/bazhen-daemon-bin/tests/api/computers.rs` | another computer's Bazhen over ssh     | `make test-real ARGS=computers`                    |
| large  | `crates/bazhen-daemon-bin/tests/api/page.rs`      | a daemon that carries its page         | `make test-real ARGS=page`                         |
| large  | `tests/e2e/*.spec.ts` but the gallery's           | a daemon on holders, web, browser      | `make test-real ARGS=e2e`                          |
| large  | `tests/e2e/gallery.spec.ts`                       | web, a browser in the renderer         | `make test-gallery`                                |
| large  | `bazhen-soak smoke` (`crates/bazhen-soak`)        | a daemon on holders, for minutes       | `make test-real ARGS=soak`                         |

Rust tests take their size from the same rule, in the places `rust.md` § Tests names: a
`#[cfg(test)] mod tests` or a crate's `tests/` that touches memory, temporary files or its own
children runs in `make test-rust`; one that signals a process it didn't start is ignored there
and runs in `make test-real ARGS=rust` (§ Hermeticity).

`make check` runs the small and medium tests, the benchmarks' tests and the Rust tests that
signal nothing (`make test-rust`) on the host. None of them runs an agent or signals a process it
didn't start, and only one runs the daemon: `crates/bazhen-daemon-bin/tests/refusals.rs`, which
starts it on a home it must refuse, or only to check its config file, so it exits before it
serves. The Rust tests that start a holder, close a child or sweep the ledger do signal such
processes, as a closing holder signals its child's session, so they run only on a disposable host: `make test-real ARGS=holder` (the holder's
tests and the stand-in daemon's chaos tests, `make test-holder`) and `make test-real ARGS=rust`
(all of them but `make dev`'s, the real opencode's, the fleet, the two computers' and the carried page's, which have suites of their own), or CI. Either suite
takes `--test <name>,…` to run only the tests whose paths
contain a name, `make test-real ARGS='rust --test a_test'`; names no test has fail the run.
With both suites named, each takes every name, so names only one of them has tests for fail the
other with no tests to run: run such tests in their own suite. The api and e2e tests run the
daemon and real agents, so they run only on a disposable host too: the test container
(`make test-real`, which builds it from the worktree without mounting it) or a CI runner.
A disposable host carries a root-owned `/etc/bazhen-disposable-host`. The api tests check that
alone, and CI runs them on Linux and
macOS; for the e2e tests and `make dev`'s suite the host must also be Linux. Each refuses to
start anywhere else. Never create that file on a machine you work on. Inside a container or CI
they are the `make test-rust-all` and `make test-e2e` targets, `make test-make-dev` for the suite
of `make dev`, `make test-opencode` for the tests of the real opencode, `make test-fleet` for the
fleet, and `make test-api` for what CI's api job runs: `make dev`'s suite, the api tests of shell
integration, then the tests of the real opencode. That opencode is pinned in
`crates/bazhen/tests/opencode`, with a lockfile of its own outside the workspace, so only
`make test-opencode` and the test container's image download it.

`make test-real ARGS=computers` runs the tests that need a second computer. `tests/computers/other.sh
<user> <command>…`, as root, makes it: a user `other` with a home and a Bazhen of its own, reached by
ssh on 127.0.0.1 alone, with keys made for that run. It then runs the command, `make
test-computers`, as `<user>`, and any suite that needs two computers can start with it. The tests
move the other daemon's clock with libfaketime, so a pass runs out there in no time. Vitest then runs
`tests/computers/line.spec.ts`: the desktop app's own line to that computer, over real ssh, also as
the network goes dead, and the command it runs there in sh, bash, zsh and fish. CI's api job runs it
all too, also for a change to `apps/electron/src/remote/`.

`make test-real ARGS=page` tests the daemon that carries its page, as an installed one does.
`tests/page/owned-by-root.sh <user>`, as root, has `<user>` build the page, that daemon and the other
programs, puts them flat in a folder of root's, as an install has them, then has `<user>` run
`make test-page`: the daemon there, and one in a folder of its own, each with no checkout around it,
must serve the page as it was built. `crates/bazhen-daemon-bin/tests/api/page/install.rs` starts both
as a person does, and takes each program away in turn.
CI's api job runs it last, as it leaves that daemon where the other suites' release build was.

`make test-archive ARGS=<archive>` tries what `make release-archive` built, in containers of Ubuntu
22.04 and Fedora that hold the archive alone, as root and as a plain user, with no network.
`tests/archive/try.sh` unpacks it and uses it: the version, the page, a shell, a stand-in agent that
reports through its hook, `bazhen doctor`, the stop, and that nothing is left running. It runs by itself
on a disposable Mac. CI does both in `release.yml`, only for a change to the packaging and for a
release.

The install script (`install/install.sh`) is tried by `node tests/install/try.ts <folder> [<small disk>]`
on a host that exists to be thrown away, with the archives that `tests/update/two-versions.sh <folder>`
builds: with nothing there, over each kind of Bazhen, cut off after each of its bytes, with a release that
is damaged or missing, and on a full disk. A `curl` first on the PATH sends what is for GitHub to a server
of the test's own. `tests/install/other-linux.sh` runs it in containers of two systems that no release is
for. CI does both in `install.yml`, on five systems, only for a change to the script or to `bazhen install`.

`make test-desktop-files ARGS="<trial> <file>"`, the trial being `image`, `deb` or `refused`, tries
what `make desktop-files` built, on a host that exists to be thrown away: it installs the .deb as
root. `tests/packed/try.ts` opens the app as a desktop does, looks at its processes for Chromium's
sandbox, presses "Set up" through Chromium's own debugging port, and uses the Bazhen it set up. It
then quits the app, or removes the package, and sees that Bazhen runs on with nothing of the app's.
`refused` is for a system that keeps the sandbox from an AppImage. `tests/packed/desktop.sh` gives a
bare Ubuntu what it needs. CI does all three in `release.yml` too: the first two on Ubuntu 22.04, where
it builds, and the last two on 24.04. There it tries a release's own files; for a pull request
`make desktop-files-on-jammy` builds them in a container.

On a Mac `node tests/packed/try-mac.ts <.dmg>` does the same with the app out of the .dmg: copied to
Applications, opened, set up, used, quit and deleted. It uses the home of whoever is logged in, so it
too runs only on a host that exists to be thrown away. CI does it on macOS 26.

`tests/signed/try.sh` tries `scripts/sign-mac.sh` on a disposable Mac, with a certificate it makes for a
person who doesn't exist, a stand-in for Apple, and a few tiny programs in place of the app. It sees each
refusal, and after each run that the name is in nothing the script shows, that no program it started had a
secret in its environment, and that no keychain is left. `tests/signed/look.sh` looks at the signed .dmg.
Only a real certificate shows Apple's own check, and that a Mac opens the app. CI does this in
`mac-signing.yml`, only for a change to the signing. In `release.yml` the same look is taken at the real app,
and both trials above run on it once more: on a pull request signed by `tests/signed/made-up.sh`, which has
a Mac load what is of no team, and for a release by the real certificate.

`make test-real ARGS=desktop` drives the desktop window (`tests/desktop`) on an X server and a
Wayland compositor that draw to no screen, with Chromium's sandbox on. Its image is a stage of its
own, so it runs alone, and only when it is named.

The e2e, gallery and desktop suites take Playwright's arguments after a `--`, to run one spec or test with
no config edited: `make test-real ARGS='e2e -- fleet.spec.ts'`, `make test-real ARGS='e2e -- -g "a
test name"'`, `make test-real ARGS='gallery -- -g "a story"'`. test-real's own options go before
the `--`. With both suites named each gets the same arguments, and other suites named beside them
run whole. A filter that matches no test fails the run.

The image's fish is 4.0.2 and CI's runner has fish 3.7.0, so `make test-real ARGS='api --fish 3'`
runs the whole api suite with the image's other fish, a 3.7.0 built beside it, first on the PATH,
to repeat a failure only fish 3 has. It prints that fish's version first and stops if it isn't
fish 3.

An api test runs on holders. The e2e suite starts one daemon, on holders, as a
Playwright project named for its runtime, and every spec runs on it. Every agent is a real Claude Code, so the `test`
that `tests/e2e/page.ts` exports closes the agents a test opened when it ends, and every one left
on its daemon when its worker stops. Each run's containers
have no network and get a CPU quota of half the machine (`BZ_TEST_CPUS` overrides it), because a
suite that starts a busy process per core would otherwise take every core from the agents working on
the same machine. They run in `bazhen-tests.slice`, so the slice's cap holds every run's containers
together, and each gets a memory cap of half the machine, with no swap beyond it (`BZ_TEST_MEMORY`,
in GiB, overrides it), so a runaway dies in its container. A probe container checks they land there
first, which they do under rootless Podman, or rootless Docker with the systemd cgroup driver, under
a user systemd. Where they can't, as under rootful Docker or Docker Desktop, the run refuses to
start, except on a disposable host, which no other run shares: there each container gets a quarter
of the machine. A run removes its containers, image and build context on every exit it sees, Ctrl-C,
SIGTERM and SIGHUP included, and gives each cleanup command 30 seconds. Under a systemd scope one
stop arrives more than once, so a signal within 2 seconds of the first is a copy of it and changes
nothing; a later signal abandons the cleanup, and so does a stopped run's cleanup that runs past 40
seconds, under the 50 capped gives a stopped run before it kills it. A run that abandons its cleanup
says what it left. What a run killed outright or abandoned left, the next run on the same machine
removes: it
sweeps the stopped containers, images and contexts whose owning process is gone, and an image only
once no container uses it. It also force-removes the working containers an interrupted Podman build
leaves in storage, which each build tags with its run through an undeclared `BZ_TEST_REAL_RUN`
build argument. A run's host is named by its hostname, its machine and its PID namespace, so a run
in another namespace under the same hostname, such as a devcontainer driving this host's Podman,
is never taken for a gone one. Runs from before that naming labelled their images and containers
with the hostname alone, and the sweep no longer takes them: list them once with
`docker image ls --filter label=org.bazhen.test-real.host=$(uname -n)` and
`docker ps --all --filter label=org.bazhen.test-real.host=$(uname -n)`, and remove each with
`docker rm` or `docker image rm` once you know no run of yours is using it. Docker's build cache keeps the layers, so repeat runs are fast;
BuildKit's garbage collection bounds it, and `docker builder prune` reclaims it on a machine of your
own. Under Podman, where `docker` is the podman-docker shim, nothing bounds the cache;
`podman image prune` reclaims it on a machine of your own.

The image is built on the node image `tests/real/node-image` pins by its index digest, which must
be the `-trixie` tag of `.nvmrc`'s version, so a tag moved to another build changes no image.
Every apt call in it reads Debian as it stood at one moment, the snapshot the Dockerfile's
`debian` stage names, so a layer rebuilt after the cache drops it installs the same packages, and
the gallery's renderer draws the same. Move that moment, and the node image's digest with it when
it moves, in one change that also redraws the gallery's baselines. The build refuses a moment
earlier than the node image's own Debian, and a node image that doesn't record one.
The gallery's tests, its screenshots, axe and the stories' behaviour, run in the image's renderer,
the one the baselines are made in, and need none of test-real's sandbox: no daemon, holder or agent,
so nothing in them signals a host's process, only the stories' build, its server and Chromium, with
no network. So `make test-gallery` runs the gallery rail (`scripts/xtask.sh gallery`,
`crates/bazhen-test-real/src/renderer.rs`), which builds the Dockerfile's `gallery` stage and runs
`make test-gallery-in-renderer` in it through a plain docker, on any Docker host. It looks for no
slice: Docker Desktop and rootful Docker put containers outside it, so its container gets a cap of
its own instead, half the machine's memory and at most 6 GiB, test-real's share of the CPUs, and a
tasks limit, which keep one run from taking the machine, though gallery runs side by side are held
to no total; CI's gallery job runs the same rail on the stage it builds, with every core of its
runner. Its tests run two at a time, each worker with a browser of its own. `ARGS='--platform
linux/amd64'` builds and runs it for that platform on an Arm Mac. `make test-real ARGS=gallery` runs
them too; a run that doesn't name it doesn't, and e2e's config leaves the file out. The screenshot
tests are tagged `@renderer`, and each refuses to run where the renderer's marker is missing. Only
the stories of `packages/web-ui` have baselines, in light at 1280 px (`ui.md`). An `apps/web` story,
a screen's among them, has none, by the owner's rule: axe and the check that each story draws with
no error are what hold it. A baseline is compared to the pixel, by any amount of colour, and a
missing one fails rather than being written. The rail brings the run's report back beside the spec,
into a `gallery-report` folder git ignores. `make gallery-baselines` has them write every baseline
afresh, and once they pass the rail copies the baselines, the `-snapshots` folder beside
`tests/e2e/gallery.spec.ts`, out of the container into the worktree in place of those there; a story
that is gone takes its baselines with it, as the test that holds the baselines to the stories
deletes them while redrawing. A filter or shard after `--` (`ARGS='-- -g <story>'`) redraws only the
stories it runs: the image holds the worktree's baselines and Playwright writes only those it draws,
so the rest come back as they were, and a gone story's too unless the run includes that test. With
no filter every test of the gallery runs, too many for two workers under the 15 minute cap on the run
inside the renderer. So redraw the whole set with `make gallery-baselines ARGS='-- -g baseline'`,
which runs the tests that have a picture and that one, in about 2 minutes on an amd64 host once the
image is built. On an Arm host, `ARGS='--platform linux/amd64'` draws them under emulation, slowly:
redraw only the changed stories there. The baselines and the report are the only paths it copies out
of a container, and test-real copies none. `scripts/xtask.sh test-real --pins` prints the image's
build arguments, a `NAME=VALUE` line each, and looks at nothing else of the machine, so CI's gallery
job builds on the pins a run would.

**Remove every scratch Docker image and container you build,** by its own tag or name, when you
are done with it. Several agents share one Docker host, so never prune, and never remove an image
you did not build: another run may be using it.

Write the smallest test that can fail for the right reason. E2E tests cover only wiring that
crosses processes; a behaviour that a medium test can reach belongs in a medium test.

## Black-box behaviour tests

Behaviour tests are written against the daemon's public surfaces, never its internals, so a
suite holds the daemon to its behaviour whatever language either is written in.

- **The black-box suite is a test binary of its own,** `crates/bazhen-daemon-bin/tests/api`. It uses
  none of the daemon's own code: the wire's types from `bazhen-protocol`, `bazhen-holder-proto` and
  `bazhen-client`, `bazhen-holder-engine` as the screen a terminal's output draws, and
  `bazhen-test-signal` and `bazhen-testkit` to signal and close what it started. It starts the daemon as a separate process, and drives it only over its socket, HTTP,
  the event stream and the CLI. A behaviour a user or an agent can observe gets its test there.
- Its `support` starts the daemon and holder cargo built for the tests, copied under a temporary
  home as `make build` lays them out, and runs the real harness CLIs pinned in its `package.json`.
  No agent reaches a real model, and the daemon never sees the developer's own credentials: its
  environment is built from a short allowlist. It sends any signal through `bazhen-test-signal`,
  to the daemon it started, and closes the holders a test left by their own protocol. Each test
  that starts a daemon is ignored as signalling processes, so it runs in
  `make test-real ARGS=rust` or CI, never on the host.
- **Unit and medium tests may be internal.** They import the packages they test, and
  would be rewritten with the code.
- **The release daemon runs the rest.** The e2e config, the soak, the fleet and `make dev`'s suite in
  `crates/bazhen-daemon-bin/tests/make_dev.rs` start the daemon's release build, which their make targets build first with
  `make build-daemon`, and `bazhen start` starts the `bazhen-daemon` beside the CLI.
- **The fleet's limits were measured in its container**, 8 CPUs and 12 GiB with nothing else building:
  on a busier or smaller machine its times say little.
- **The e2e suite's process work is `bazhen-testkit`'s** (`crates/bazhen-testkit`), which
  `make build-testkit` builds: the sandbox gate, starting each web server with exactly the
  environment the config built, and the teardown that stops the daemons and closes the holders they
  left by the holder's own protocol, which the Rust api suite's harness shares. What drives the
  browser or works with data stays TypeScript; `tests/e2e/support/testkit.ts` is the one module
  that starts a process, and `tests/e2e/env.ts` the one e2e module that reads or writes the environment.
- `crates/bazhen/tests/cli` is the CLI's own, held to the same rule: it runs the `bazhen` binary
  cargo builds for it against a fake daemon on the socket the CLI looks for, and asserts what the
  CLI sent, printed and exited with. It starts no holder and signals no process but a CLI it
  started and is ending, so it runs on the host, in `make test-rust`.

## Falsification

Every new test must be shown to fail without the code it covers. A gallery story is the exception,
with the tests `tests/e2e/gallery.spec.ts` makes of every story: a new or changed story needs no control, by hand or as a
`Control:` line. That is a standing rule, and it covers stories alone. The behaviour tests written
out in that spec, such as a menu's arrow keys, still need a control, by hand, as falsify reads tests
only from `*.test.ts` files. Unit and logic tests, a screen's among them, are judged as below, where
a web test needs no `Control:` line.

- **Revert check.** CI runs it on every pull request, and you run `make test-real ARGS=falsify`
  before pushing. It takes the branch's new tests and runs them against the source as it was at the
  branch's merge base with main (origin/main when there is a remote), in a throwaway
  worktree. The falsify rail (`crates/bazhen-falsify`) judges both the TypeScript and the Rust
  tests. The source is every file the branch changed under `apps/*/src` or `packages/*/src`, its
  TypeScript under `scripts/`, the lists under `standards/` and the root `Makefile`, tests aside;
  a test that names `"Makefile"` is related to it. The scripts falsify runs
  (`scripts/falsify-reporter.ts`, `scripts/falsify-serve.ts` and what it imports) are reverted
  like any other script: the copies that run are your checkout's, so only the tests see the
  base's. A script's committed
  output is reverted with it (`.oxlintrc.json` with `scripts/lint-config.ts`; the protocol's
  schema and fixtures with their sources), listed in `GENERATED` in
  `crates/bazhen-falsify/src/changes.rs`, and the list of schema files the Rust crates hash with them.
  A test that runs a Rust binary finds it in the repository's target folder. When a judged test,
  or anything its imports (relative, or a workspace package's exports) or the source paths it
  names lead to, names one (`target/<profile>/<name>`, as the e2e config and
  `scripts/engine-snapshot.medium.test.ts` do), the branch's
  Rust changes are reverted too. Each binary reached that the base has is then built there with
  `cargo build --quiet --locked --profile <profile> -p <package> --bin <name>` and copied to the
  worktree's own target folder, so the test runs the base's binaries, built with HEAD's
  toolchain and `.cargo` config. It is related to a reverted file that a
  binary named by the test, or by a file it imports directly, was built from, as cargo lists them,
  or to that binary's crates' manifests; a change to the workspace's manifest or lockfile alone
  needs a control. A test that fails while it reaches a binary the base doesn't build is INVALID.
  Binaries that won't build fail the check, naming cargo's error. A new helper that names a binary
  goes in `RUNS_BINARIES` in `crates/bazhen-falsify/tests/census.rs`, which fails until it does. A rail
  run through `scripts/xtask.sh` isn't followed to the binaries it runs, so a TypeScript test that
  runs one (`bench-hook`, `bench-engine`) needs a control. The
  judged tests run once per vitest project, as each project's make target runs them. A branch
  that changes falsify,
  anything it runs, or how it is run is judged by the base's falsify too, in CI and in
  `make test-real ARGS=falsify` (`make test-falsify-base`, `scripts/xtask.sh falsify --by-base`,
  which runs only in a sandbox), so its new tests also need what that falsify asks for, usually a
  `Control:` line. The files it watches are what the base's falsify and the branch's list with
  `--harness`, and how CI and the container run falsify; a base whose falsify isn't the rail is
  refused, so rebase onto one that is. Only committed work counts. Each test comes out as one of:
  - **KILLED** — it failed. Good.
  - **SURVIVED** — it passed without the change, so it can't detect the change. The check
    fails. Only a test that directly imports a reverted file, runs one it names with
    `new URL("<file>", import.meta.url)`, or runs a binary built from one, can survive.
  - **GUARDED** — it survived, but it guards behaviour the base already has, and a `Guard:` on
    the branch broke that behaviour and watched it fail (below). Good.
  - **INVALID** — no verdict: it couldn't load, timed out, was skipped, its title couldn't be
    read, falsify found no result of it (below), or it passed but imports no reverted file, so it
    is unrelated to the source change (a characterization or property test of existing code); a branch that adds
    tests without a source change also lands here. So does every test that hadn't finished when
    its vitest run left no report: falsify says why (it hit falsify's 300 s cap on one run,
    exited with a code or signal, or wrote no usable report) on each one's line, and prints the
    end of what vitest printed. The run's tests that had finished are judged from what
    falsify's own reporter (`scripts/falsify-reporter.ts`, loaded from beside falsify, not from
    the worktree) recorded as each ended, just as the run's report would have judged them.
    Every test of a brand-new function is INVALID, because the function doesn't exist before
    the change.
  - **CONTROLLED** — it was INVALID, and fails under every break a `Control:` commit gives it
    (below). Good.
  - **UNJUDGED** — a web test that would be INVALID, and passes at HEAD (below). The check passes.

  Falsify runs vitest with `includeTaskLocation`, which places each result on the line of the call
  that made it, and finds a test's results by its calls: those placed on the lines from a call's
  `it` or `test` to the `(` that takes its title, for every call at HEAD with the test's title.
  So every case of a test written with `.each` or `.for`, whose titles vitest fills in from its
  placeholders, counts, as does every copy of a test a `describe.each` repeats. A test is KILLED
  only when every case fails, INVALID when any has no pass or fail, even if another passed, and
  SURVIVED otherwise; at HEAD every case must pass, and under a guard's or a control's break
  every case must fail on an assertion of its own, the reason naming a case that passed. When
  vitest places none of a test's results on its calls, its result is the one its file has under
  its title that vitest placed nowhere, and it has none when there are several. Two tests whose
  calls share a line share their results too, so begin each test call on a line of its own.

  A test is new when its title is: the branch's copy of the file has more tests with that title
  than the base's, counted over the whole file whatever `describe` each is in. So a test removed
  and a different one added under the same title isn't judged. Falsify reads the test calls in
  both copies (`scripts/test-calls.ts`, on TypeScript's scanner), so where git's diff aligns lines
  and how the formatter lays a call out don't matter: `it.runIf(c)(` with its title on the next
  line is read like `it(`. A string that reads like a test call isn't one. A test that moved, or
  became `async`, isn't new. A test whose body changes under its title is not read as new either,
  so a rewritten test gets its control by hand, in prose in the commit body: a `Control:` line
  naming it would name no new test, and fail falsify. A test whose title isn't a literal is
  counted by the expression that makes it, and a file either copy of which can't be read counts as
  having a new test whose title couldn't be read. So does every changed test file whose path at
  the base or at HEAD isn't `.ts`, `.mts` or `.cts`, as when git pairs a `.tsx` or `.jsx` base with
  it: falsify can't read JSX, which would otherwise read as regexes and strings that could hide or
  fake a test call. Falsify doesn't see a test called through another name
  (`const t = test.extend(…)`), a computed member (`it["skip"]`), a ternary (`c ? it(…) : …`) or
  an empty last call (`it.each(rows)()`), so a test written that way gets its control by hand.

- **Web tests need no `Control:`.** A web test is one in a file under `apps/web/` or
  `packages/web-ui/`, whatever it imports. Falsify still reverts the change under it, so one that
  SURVIVED still fails the check until it is fixed or a `Guard:` holds. One reverting gives no
  verdict runs at HEAD instead. If every case passes there it is UNJUDGED, and the check passes; if
  not, it stays INVALID with the reason, and the check fails. One whose title falsify can't read
  isn't run there, and fails the check until it has a literal title. Falsify counts the UNJUDGED
  tests at the end, and names those it never saw fail without the change, each with why: a test that
  passed and imports nothing the branch changed, one that hadn't finished when its run ended, one
  that was skipped or has no result in a file that loaded, and every one on a branch with no source
  change to revert. A test whose file doesn't load without the change, as a new file's usually
  doesn't, isn't named there, only counted.

  So an UNJUDGED test is yours to check. Break the code it names by hand, watch it fail on its
  assertion, and restore the code; there is nothing to record. Do it above all for a test that
  something does nothing, or of an order, of history or of focus: such a test often passes with the
  code it covers gone. A `Control:` line for a web test is ignored: falsify prints the line and goes
  on, and still runs the break for any other line in its commit. A `Control:` line that names a spec
  under `tests/e2e/` isn't a web test's, and fails the check as one naming no new test, since
  falsify never judges those specs.

- **Controls for INVALID tests.** For any test but a web one, break the code the test exercises:
  swap a comparison, delete a branch, or return a constant. Write the break as a guard's is written (below), a commit on the
  branch whose message holds ` ```diff ` blocks against HEAD, with a line naming each test it
  breaks, by its file and title as falsify prints them:
  `Control: <file> › <title>: <what you broke> -> <how the test failed>`. Falsify checks the break
  before any test runs as it checks a guard's, except that it may change source at HEAD, changed
  by the branch or not, that the test file reaches in one step: source it imports by a relative
  path, and any TypeScript or JavaScript file it imports by a relative path wherever it lives, so
  a test that imports an app's `vite.config.ts` may break it; source it names with
  `new URL(…, import.meta.url)`; any source
  under a workspace package it imports (importing `@bazhen/protocol` makes all of
  `packages/protocol/src/` breakable, and nothing else in that folder); every
  `standards/*.toml` list, when it imports a script that reads them; the root `Makefile`,
  when it names it; and, for a test that runs a Rust binary it or a file it imports names, the
  Rust that binary is built from at HEAD, its crates' sources and manifests as cargo's record of
  the build lists them. So a test of a new function breaks that function and a characterization
  test breaks the code it pins. It may not change a test file (`<name>.test.<ext>` or
  `<name>.spec.<ext>`, for any TypeScript or JavaScript extension), test support, or any other
  file that isn't source (`package.json`, a vitest config the test doesn't import). Then the test
  runs at HEAD, where it must pass, and under each break that names it, where it must fail on an
  assertion of its own, as a GUARDED test must; it is then CONTROLLED, printed with the assertion
  that failed. Anything else leaves it INVALID with the reason, and falsify fails, printing the
  line each test still needs. A branch with no source change to revert is checked the same way,
  in a worktree at HEAD. A test that runs a Rust binary runs HEAD's there: before HEAD's run,
  falsify removes every binary it built for the revert run, then builds each binary the tests
  whose breaks run reach, once, and keeps a copy. So only HEAD's binaries are in the worktree,
  and a test that runs one HEAD doesn't build, or one only a test whose breaks don't run reaches,
  fails rather than run the base's. A break that changes the Rust any of HEAD's binaries is built
  from rebuilds them all before its run, with the packages and binaries HEAD's build named, so
  cargo unifies each crate's features as it did there and no run sees one binary built under the
  break beside another built without it; HEAD's copies are put back after, so the next break
  runs against HEAD's binaries again. A break that doesn't build leaves a control's tests
  INVALID and a guard's SURVIVED, its reason giving cargo's first error. A break of Rust none of
  the binaries the test names is built from at HEAD is refused before any run, and leaves them
  the same way, its reason naming the file. A release build links with LTO, so at most 5
  commits, guards' and controls' together, may carry a break that changes a file under `crates/`
  and names a test that reaches a binary; a commit's lines may name several tests, so name each
  test one break fails in that break's commit. At most 30 commits may carry a control's break,
  and a commit carries `Control:` or `Guard:` lines, not both. A `Control:` or `Guard:` naming
  no new test fails the check, a Rust test's included; one naming a test falsify judged without
  it (KILLED, SURVIVED or GUARDED) is printed as unused, since the base's falsify may still need
  it on a branch that changes falsify. `make check-pr` finds a line that names no new test, and most
  breaks that can't run, before a push (`make falsify-records`): it runs no test, so only falsify
  shows that a break fails its test. The `-> <how the test failed>` part is yours; falsify
  prints what it saw. A test whose title falsify couldn't read has no result to check: give it a
  literal title. A line names a test written with `.each` or `.for` by its title as written,
  placeholders and all, never by one case's title, and the names of the `describe` blocks around
  it, if it gives them, as written too; one line controls every case:
  `Control: <file> › <describe %s> › <title %s>: <what you broke> -> <how every case failed>`.

  The corpus's new cases are still matched by name alone when the base's corpus can't be read,
  and their break doesn't run: falsify checks that a `Control:` names them, prints why beside
  them (`controlled by name: …`, or `needs a control: …` while none does), and the reviewer
  checks that the break recorded really is one. For those, break the code by hand, confirm every
  case fails on an assertion of its own, restore it, and record the line; the commit may hold the
  break as a block.

  Only the part before a trailer's last `->` names a test, and it names at most one: it starts with the test's
  path and `›`, then any `describe` names each followed by `›` and holding no `: `, then the exact title,
  followed by `: ` or by that last `->`. Of the titles that fit, the longest is the one named.
  So `caps` is not named by `caps twice` or `big caps`, `parse: keys` names that test and not
  `parse`, and a title may hold `->` or `:`. A test whose title falsify couldn't read
  (`<unparsed test in FILE>`) is named by a trailer that starts with its file and names none of
  the file's other new tests; falsify counts a file's unreadable tests as one. A Rust
  test falsify didn't kill with a mutant of the change needs a control of its own: a commit
  whose message holds a ` ```diff ` block breaking code the test's crate compiles outside its
  tests, or a script at the top of `scripts/` that code names, and a line whose subject starts
  with the test's full path as nextest lists it:
  `Control: <module::path::test_name>: <what you broke> -> <how the test failed>`. Falsify runs
  the break, as `rust.md` § Tests describes. A test a `Control:` line names takes no mutant, so
  a bare `Control:` line for a Rust test in a commit with no ` ```diff ` block, as branches
  written before falsify ran Rust breaks have, leaves the test INVALID even where a mutant would
  have killed it: add the block, or drop the line. A break only counts code it changes directly:
  a function reachable only from a block a `cfg!` naming `test` or a dev-only feature decides,
  such as a tripwire a sandbox feature calls, reads as product code, so don't control a test
  by breaking one. A Rust test that replaces a TypeScript test file needs neither a mutant nor a control: the commit that deletes the
  file and adds the Rust tests says so with one trailer per deleted file, naming it by its path in
  the repository: `Port: tests/cli/tasks.test.ts`. Each new test of an integration test file under `crates/<crate>/tests/` that commit adds, and no later commit changes, that passes unmutated is PORTED, which counts as killed; one that fails unmutated is still INVALID. A commit that also changes a crate's `crates/<crate>/src/` ports nothing: its tests are judged as any new test is. A `Port:` line naming anything but a `*.test.ts` file its own commit deletes, and HEAD doesn't have, fails the check before any test runs.

  A Rust test moved to another crate, target or module with its source unchanged isn't new either. Say so in a commit message on the branch, one line per test or module: `Moved: <old target> › <old path> -> <new target> › <new path>`, each side as falsify prints a Rust test (`bazhen-store › store::tests::reads_back`). A side may name a module instead (`Moved: bazhen-store › store::tests -> bazhen-work › store::tests`): the line then covers each new test under the new module whose path below it names a base test under the old one, so a module of tests moves in one line. A test at a target's top level is under no module, so it takes a line of its own. Falsify prints how many tests each line moves, for the reviewer to check against the diff, and how many more it covers that the default filter leaves out, which no run judges. A test a line covers is MOVED, which counts as killed, when it passes unmutated at HEAD and all of these hold:
  - the base lists the old test and HEAD doesn't, so a copy left behind isn't a move, and no line names that old test for another new test, or another old test for this one;
  - its `fn` item, from its first attribute (doc comments included) to its closing brace, is written out once on each side, found by its module path from the target's root: the package's library (`crates/<crate>/src/lib.rs`, or its `[lib]` path), `crates/<crate>/src/main.rs` and each `[[bin]]` path, or `crates/<crate>/tests/<name>.rs` or `crates/<crate>/tests/<name>/main.rs` for an integration test target (a binary found only under `crates/<crate>/src/bin/` isn't read, so its tests are judged as new), following `mod <module> { … }` and `mod <module>;` to `<module>.rs` or `<module>/mod.rs`;
  - no module from the root down to the test at HEAD brings in a stand-in for a check, since a moved test that passes under a stand-in `assert_eq!` or `panic!` checks nothing. The checks are the standard library's macros named `assert…` or `debug_assert…`, and `panic`, `unreachable`, `todo` and `unimplemented`. A module brings one in when one of its items is a `macro_rules!` of a check's name, or a `use` binding one (as the name it imports or as a rename), a raw identifier such as `r#assert_eq` counting as the name it spells, or when an `extern crate` or a `mod` in it carries `#[macro_use]`, written alone or inside a `cfg_attr`. A glob import isn't read: a stand-in it brought would be ambiguous with the prelude's, which doesn't compile;
  - the two items are byte-identical apart from the item's own indentation: the whitespace before the item's first line is taken from the start of each later line that starts in code, so a module rustfmt re-indents at another depth still counts. Nothing else is normalized: inner whitespace, comments and line endings must match, and a line that starts inside a string literal or a block comment is compared as written.

  A test falsify can't find so (under a module with a `path` attribute, made by a macro such as `proptest!`, in a file that doesn't parse, or in an integration test target of a crate whose manifest declares its test targets), below a module that brings in a stand-in for a check, or whose source differs is judged as any new test is, printed with its line and why. A line that isn't written as above, covers no new test, or covers none whose old name the base lists fails the check before any test runs. A renamed Rust test, one under a new `fn` name, takes no trailer: it is new. Passing at HEAD doesn't show a moved test can still fail where it now lives: `use super::*` and the helpers it calls may resolve to other code there, which the reviewer checks (`review.md` § Tests). On a branch that changes falsify, the base's falsify may not read `Moved:`, so a moved test there may also need a real control. Never bypass a hook with `--no-verify`.

- **Guards for SURVIVED tests.** A test that pins behaviour the base already has, such as a scan
  that must stay linear in time, passes on the base, so it is SURVIVED and fails the check. It may
  still land as a regression guard, but only with a break that falsify itself applies and sees the
  test fail under. Nothing marks a test as a guard without one. Write the break as a commit on the
  branch (`git commit --allow-empty --cleanup=verbatim`) whose message holds one or more fenced
  blocks, each a line that is exactly ` ```diff `, a diff against HEAD as `git diff` prints
  it, and a closing ` ``` `, and a line naming the test as a `Control:` does:
  `Guard: <file> › <title>: <what the break does>`. A commit's blocks together are its break, and
  every `Guard:` line in it shares that break; a different break goes in a commit of its own. A
  test named by several `Guard:` lines must fail under each.

  Before any test runs, falsify refuses a break that creates, deletes, renames or copies a file,
  changes a mode or is binary, that changes a file other than the reverted source the test imports
  directly (the files that made it SURVIVED), or that changes anything in a folder named testing (as
  `crates/bazhen-daemon/src/testing/`) or a file whose name holds `fixture`, so the break is of
  the code, not of what the test feeds it. It refuses a break that leaves every file it changes with
  the tokens it has at HEAD, so a comment or a reflow can't stand in for a break under a flaky test.
  It refuses a break that doesn't apply to HEAD, a test written with `.fails`, whose result a break
  would invert, and more than ten commits that carry a guard's break. Each break is applied to a
  scratch index, never the checkout's, and a break that leaves a file signalling is refused
  outside a sandbox, as a signalling revert is. After the revert run, in the same worktree, the
  guarded tests run once at HEAD, where each must pass; then each break is applied to HEAD alone
  and the tests it guards run, the worktree going back to HEAD after each. A test is GUARDED only
  when it fails under every break that names it on an `AssertionError` (chai's or
  `node:assert`'s) whose first frame outside node_modules is in the test file. A pass, a
  timeout, a missing result, a throw as the file loads, a `TypeError`, or an assertion a helper
  throws leaves it SURVIVED, printed with the reason.
  So a break must fail the test well inside the project's `testTimeout` (vitest's 5 s default for
  the unit project, 30 s for the medium one): a guard on a scan's time bound needs an input that breaks the bound
  in seconds, not one that makes the backtracking scan run out the clock. A GUARDED test is printed
  with each break's commit and the first line of the assertion that failed, which the reviewer reads
  with the break (`review.md` § Tests). A test that runs a Rust binary, as every api test does,
  runs HEAD's under its guards, built and rebuilt as for a control (above), and its guard may
  break the reverted Rust that binary is built from; a guard's break that doesn't build leaves
  its tests SURVIVED. A `Guard:` naming no new TypeScript test, or one that didn't survive, fails
  the check. Rust tests take no `Guard:`: they are judged by mutants, and are never SURVIVED.

  Git's default message cleanup strips the space a blank context line starts with. Falsify reads an
  empty line inside a hunk as blank context, and of the empty lines before a closing fence keeps as
  context those the last hunk's header says it lacks. Cleanup also collapses consecutive blank
  lines, which nothing can undo, so a break that doesn't apply to HEAD says to commit with
  `--cleanup=verbatim` if that is why. It first prints what `git apply` said, a file and a line
  (`patch failed: path:line`), and that all of a commit's ` ```diff ` blocks apply as one
  patch: a block that fails refuses them all, and hunks of two blocks that overlap conflict. That is `git apply`'s exit 1; any other failure of it is git's own, and ends the run saying what git said.

  The names are the limit of the support-code rule. A guard or a control may not break a file in a
  folder named `testing`, a file or folder whose name holds `fixture`, or a file in a folder named
  `support` unless the test is in that same folder, as a test of the support is. Test support named
  otherwise, that the branch also changed or that the test imports by a relative path, can be
  broken, and the reviewer catches it by reading the break. So put test support in a folder named
  testing, as `crates/bazhen-daemon/src/testing/` is, or support, as `tests/support/` is, or in a
  file whose name holds `fixture`.

- **Renamed and moved tests.** A test given a truer title, or moved to another test file, and
  nothing else isn't new. Read by title in its file, it looks new, and passing on the base it
  would come out SURVIVED, which no control clears, or INVALID, which needs one. Say so in a
  commit message on the branch, one line per test, naming each side as a `Control:` does, by its
  file and its title as the source spells it, with no `describe` names:
  `Renamed: <old file> › <old title> -> <new file> › <new title>`. The old file is its path at
  the base, the new file its path at HEAD; for a rename in place, both are the same file, and in
  a file git sees as renamed, they are its two paths. Falsify prints the test as RENAMED and
  leaves it out, but only when all of these hold:
  - the old file is, exactly as written, the base path of a `*.test.ts` file the branch changed,
    deleted or renamed: no other spelling of the path, no file outside the diff, and no file
    whose path at the base or at HEAD isn't `.ts`, since falsify can't read its tests;
  - the old title is exactly one test in the old file at the base and none in it at HEAD, so a
    copy left behind isn't a move;
  - no other trailer that holds names the same old test for another new test. A base test moves
    to one place at most, so a trailer per copy refuses every one of them;
  - the new title is exactly one test in the new file at HEAD and none in it at the base, and the
    new file's path is `.ts`, `.mts` or `.cts` on both sides;
  - the test's call, from `it` or `test` to its closing parenthesis, is the base's token for
    token with only the title changed. Its quotes, layout, comments and trailing commas may
    change, so it can move into or out of a `describe`.

  Falsify compares only that call. A test moved into a `describe` runs under its hooks, and one
  moved to another file runs under that file's imports, helpers and hooks, so the same tokens can
  name different things. The reviewer checks that they still mean what they did
  (`review.md` § Tests).

  Any other change to the test (its body, its options, `it` to `it.skip`, or a different test
  under the old title's trailer) is judged as new, as it would be without the trailer. So is a
  test in a file any copy of which can't be read. A trailer that doesn't apply is printed with
  the rule it broke, and one naming no file, `Renamed: <old title> -> <new title>`, says so. A
  SURVIVED or INVALID test that is a lost base test, moved or under a new title, is printed with
  the trailer it needs, in place of the control an INVALID test would otherwise ask for. A
  renamed `describe` never made a test look new. A corpus case takes no trailer: falsify finds one
  whose only change is a path by itself (§ The standards corpus's cases). Rust tests take no
  `Renamed:` trailer: a renamed one is judged by mutants and can take a `Control:`, and one moved
  unchanged to another crate or module takes a `Moved:` line (§ Controls for INVALID tests). On a
  branch that changes falsify, the base's falsify reads the trailer as the base spells it, so a
  renamed or moved test there may also need a real control.

- **The standards corpus's cases.** The standards check's cases are data:
  `standards/corpus/<family>.toml`, each case an input tree and the findings the check gives for
  it, read by `scripts/standards-corpus-cases.ts`. A finding is keyed by its rule, its file, and
  its line, or the item it names where the check names one (`path::Type::fn`), and holds the TS
  check's exact text. Each file's `[rules]` table declares its family's rule ids
  (`<family>.<what>`), each with a pattern over the TS check's message. The pattern is the TS
  runner's adapter only: `scripts/standards-corpus.ts` runs each case through the TS check and
  keys every message by the one rule whose pattern finds it, failing when none or two do, or
  when the case's family is unknown. Another implementation of the check emits the ids itself.
  A case whose family reads a list live (`standards/signals.toml`'s `ALLOWED_SIGNALS`, say) must
  name it in `uses`, and the runner fails a `uses` its file doesn't define at its top level.

  Their tests are those of `scripts/standards-corpus.test.ts`, one per case, titled by the case's
  `name`, which is unique over the corpus. A case is data, not a test call, so falsify reads the
  cases from both copies of the corpus whenever the branch changes a file under
  `standards/corpus/`. A case is new when the base has no case of its name, or when what it
  checks differs from the base's case of that name: its family, its args, files and findings,
  and the patterns of its findings' rules. Its files count as what they are after the base, drops
  and edits are applied, but only those that differ from its file's `[base.files]` and those its
  findings name. So a change to the base counts only for the cases whose files it changes or
  whose findings name the file, not for every case that shares the base. Its `from` doesn't
  count, and an edit counts the same as the whole file it makes, but moving a file between the
  case and the base, or removing from the base a file the case drops, can make it new though it
  checks the same tree. Nor does `uses`: the runner checks it against the lists its family reads
  but never feeds the lists to the check, so naming another list changes nothing the case
  checks, and a family that comes to read a list can have its cases name it without each
  counting as new. Nor is a case whose one change is one path renamed throughout, if the base's
  check passes it. Falsify finds the rename from the two copies of the case, so it takes no
  trailer. It pairs a path of the base's case, its base's tree included, that HEAD's lacks with
  one HEAD's has that the base's lacks, less the segments they end in alike: a case's
  old/src/a.ts and new/src/a.ts give old and new. A move up a level leaves one side empty, so it
  is always judged new. The rename holds when the base's case, renamed, is HEAD's exactly, its
  base's tree included, and the base's case names the new path nowhere. Renamed are the paths of
  its tree and its findings, and, in its bodies, its findings' texts and its args' values, each
  place that names the path as a path: followed by `/`, or standing whole if it has more than one
  segment or is one of its files with an extension, a relative path's `./` or `../` before it
  included. A path of one segment is otherwise a word, and a word is never renamed, nor are its
  family, its rules and the names of its args. Any other change with the rename, even one character,
  leaves the case new. A renamed case runs in the reverted worktree, as a moved one does, even on a
  branch with no source change to revert. If the base's check passes it, falsify prints it as
  RENAMED with its two paths. If not, the branch changed how the check treats the new path, and the
  case is judged as any new test is. A new case runs in the reverted worktree and is judged as any
  new test is: KILLED, SURVIVED (a `Guard:`) or INVALID (a `Control:` naming
  `scripts/standards-corpus.test.ts › <name>`). The runner's tests are its cases alone, never the
  calls in its source, so a change to how the runner runs a case, with no change to the corpus, is
  judged by nothing new: it must come with a change to `scripts/standards-corpus.faults.test.ts`
  that shows the new behaviour. The corpus sits below `standards/` on purpose, so it stays HEAD's
  while falsify reverts `standards/*.toml`. A HEAD corpus that can't be read fails falsify; a base
  one that can't counts as one new test whose title couldn't be read.

  A new case whose `from` (`<test file> › <test title>`) names a test the branch removed is
  MOVED: the test is exactly one in its file at the base and none in it at HEAD, in a test file
  the branch changed, as a `Renamed:` trailer's old side must be. The test must also name the
  case's inputs, as string literals: one of its input paths and each finding's file, in its own
  call, in a helper it reaches, or in its file's code outside every other test; for a case with no
  findings, an input path in its own call or a helper it reaches. A helper is a `const`, `let`,
  `var` or `function` declared outside every test call, and a test reaches it when its call names
  it, or a helper it reaches does. A name is looked up by its text in the innermost `{…}` that
  declares it, not by what it binds, so a parameter of the same name doesn't hide a helper. A test
  call inside a helper is that test's alone. A helper that every test reaching any helper reaches,
  when two or more do, is setup in all but name, and isn't counted. A template names a path when
  its `${…}` all fall in the path's file name, each standing for one character or more (`` `crates/h/src/t${n}.rs` ``,
  not `` `crates/${c}/src/a.rs` ``). An object's key written without quotes (`{ Makefile: … }`)
  is a string literal of its text, since the formatter drops the quotes a key doesn't need; a
  parameter's name before its type isn't. A finding in a file the test never names (the
  `standards/signals.toml` a message starts with, say) is tied instead by its whole text as a
  string literal in the test's own call. A string of the case's args (not an arg's own name) in
  the test's own call or a helper it reaches ties it too, so a family that takes no files can
  move. Several cases may name one test, which made several calls. A moved case isn't
  left out on trust: it runs at the base too, even on a branch with no source change to revert,
  and must pass there, since the base's check passing it is what shows it is the test it names.
  Falsify prints it as MOVED, or fails, saying the moved case doesn't match its old test at the
  base, with the base's failure. A case whose `from` doesn't hold is judged as new, and falsify
  says why.

  That tie only shows a case has something to do with its test: a helper many tests reach lets a
  case claim any of them, and a case passing at the base shows only that the check gives what it
  records. So a branch that moves tests into the corpus also shows each move: a script run at the
  base records every call each removed test makes to the check, and finds, for each moved case,
  a call of its `from` test with the same resolved input (every path the test passed, with what
  the test's reader gives for it, read or not), the same args and the same findings. The pull
  request carries its report (`N moved cases from M tests: N equal a recorded call of their test,
  0 differ`), and review samples moved cases against the tests they replace.

**A test that fails only by timing out is weak.** Assert the thing you care about first, then
wait, so a failure prints the value you expected.

`make test-falsify ARGS='--base <ref>'` judges the branch against another base. It runs the falsify
rail, `scripts/xtask.sh falsify` (`crates/bazhen-falsify`), which judges only in a sandbox: CI, or
`make test-real ARGS=falsify`. Elsewhere it refuses before it reads the branch. Hand-made mutants
of a test that runs only on a disposable host run in the container too. The image carries
cargo-nextest and cargo-mutants at the versions `crates/bazhen-xtask/rust-tools.json` pins, and
fetches what the base's lockfiles name as well as HEAD's, so a branch touching the Rust workspace
is judged there with no network, the base's falsify included. When falsify can't install a
worktree's dependencies, it prints the end of what pnpm said.

Some tests read the protocol's shadow, the corpus and schema in the build's `protocol-shadow`
folder (`SHADOW` in `crates/bazhen-falsify/src/binaries.rs`), which only
`make rust-schema-check` writes, as `make test-medium` runs it before vitest. Each half writes it
in its own worktree before the tests that read it run. The vitest half writes it when a judged
test, or anything it reaches, names a file there by URL: from the base's Rust for the revert run,
and from HEAD's for HEAD's run and the breaks. The Rust half writes HEAD's once, after it installs
the Node dependencies and before the unmutated run, when a source file of any crate the new tests
build with names the folder, `protocol-shadow`, however it joins it to the rest of the path.
Every run then reads that one, under a break or a mutant too, so a mutant of what the shadow is
built from is caught against HEAD's shadow. The step builds xtask afresh, through
`scripts/xtask.sh` into a target folder of the worktree's own, so each worktree that runs it pays
that build, up to 900 seconds with the corpus.
If the step fails, falsify stops with the end of what it said and gives no verdict.

`--shard <k>/<n>` judges one share of the branch's new Rust tests, which is how CI splits
falsify (head) into three legs (`crates/bazhen-falsify/src/shard.rs`). Tests that share a
control's break go to one shard together. Shard 1 also judges the TypeScript and reports the
findings about the branch as a whole, such as a `Control:` line that names no new test. Local
runs and `make test-real` don't shard. Each CI shard first asks `make falsify-judges-rust` whether
HEAD's falsify would judge the branch's Rust, and installs cargo-nextest, cargo-mutants and the
shells, which only the Rust half runs, only when it prints `rust=true`. A shard that skipped them
and then needs one fails with the tool missing.

The mutants are spread over the shards instead (`crates/bazhen-falsify/src/rust_half/cut.rs`).
Every run, sharded or not, first finds the cut: the first 100 mutants of the listing, in turn,
that apply. It finds them by applying each one and restoring the file, before anything builds. A
run without shards tries the whole cut in turn. Shard k tries mutant i of the cut when i mod n is
k - 1, so each shard has every file's first mutants. Each shard tries its mutants against every
test the mutants judge. A test killed on any shard is KILLED by the cut's first mutant to kill
it, the one a run without shards would credit. Shard 1 owns those tests and reports what the
mutants don't decide, such as a test that fails unmutated. A test that survives a shard's mutants
fails no shard: gather decides it (`crates/bazhen-falsify/src/spread.rs`). Breaks and mutants
judge each test by runs of that test alone, so the shards together reach the verdicts a run
without `--shard` does. A shard can only be stricter. It may reach a mutant before its deadline
that the run without shards would have reached after it, and a test that doesn't run unmutated
on any shard is INVALID.

Each shard lists the tests on a runner of its own, so a listing that differs on one runner could
leave a test judged twice or nowhere with every leg green. With `--ledger <dir>`, a shard writes
the assignment it computed into a ledger (`crates/bazhen-falsify/src/ledger.rs`). The ledger
records which shard judges each new Rust test, and whether breaks or the mutants judge it. It also
holds the commit judged, falsify's commit, the sha256 of `rustc -vV` and the shard's exit code.
The toolchain stands in for the binary's own hash: a rerun leg can land on a newer runner image
whose linker makes another binary of the same source. Shard 1 leaves its falsify binary beside
its ledger. The required `falsify` check then runs that binary as `falsify gather head <dir>`,
which fails unless:

- every shard left exactly one ledger, and there are any: none found says the artifacts may have
  expired (they are kept 7 days) and every leg must be re-run. A shard the matrix ran twice
  leaves one ledger, so the matrix running each shard once is the standards check's;
- all the ledgers are of one commit, one falsify and one toolchain;
- every shard passed;
- every shard's assignment is shard 1's, the cut's mutants included. Where one differs, gather
  names the shard and prints the lines that differ;
- every test the mutants judge is KILLED by some shard's mutant.

For each test the mutants judge, the ledger records what the shard's mutants came to: killed here
(with the mutant's index in the cut), survived, settled by a port, or not run because it failed
unmutated here. Gather merges these records and prints each test's verdict. A test no shard's
mutant killed is INVALID, with the reason a run without shards would give.

The standards check requires each falsify shard leg's step that passes `--shard` to pass
`--ledger` too. It requires the required `falsify` job, or a job that `falsify` needs and checks
the result of, to gather each sharded half, in a way that can't pass without gather passing: the
step runs falsify's binary as `<path>/falsify gather <half>` with no `||`, `;` or `&` after it,
the step has no `if:` of its own, and neither the step nor the job sets `continue-on-error`.

Falsify reverts and mutates code that signals processes, which is why the rail judges only in a
sandbox. The rail also runs the Rust tests ignored as signalling, which a plain nextest run skips.
Stryker-style mutation scores are not a gate, because their cost and equivalent mutants make the
number meaningless.

The holder's whole crate is swept by `make test-real ARGS='mutants --group <signal|lifecycle|rest>
[--shard k/n]'` (`scripts/xtask.sh holder-mutants`), a tool for finding untested code, not a check.
The groups go most valuable first: code that signals, then binding the socket and the server's
close and drop paths, then the rest. A fourth group, `macos`, holds the files only macOS compiles;
the sweep refuses it elsewhere, since every mutant of code that isn't compiled would read as
missed. Groups go by file, so a `#[cfg(target_os = "macos")]` item in a file Linux also compiles
stays in that file's group and reads as missed on Linux: such a survivor is classed by reading it
against the tests the legs of `rust-macos` (`.github/workflows/macos.yml`) run.
The sweep drives falsify's runner, one mutant at a time in the tree as it is: it applies the
mutant, runs the holder's own tests, then, only for a mutant they miss, the stand-in daemon's chaos
tests, so one only they catch isn't counted missed, and puts the file back byte for byte. Each run
of nextest, the unmutated one first, goes through `capped --own-scope`, so what a run leaves
running is counted on that mutant's line and stopped with its run. A holder in a session of its own
is among that only where capped runs in a systemd scope, as on CI's runners; in the test container
it is stopped when the sweep's own capped ends, and fails the sweep there. A run with no failing test that nextest didn't end as a pass, or one in which a test
was killed at its memory cap, never counts as passing: the mutant reads `aborted`, as tests the run
didn't finish would otherwise read as surviving. The unmutated run must pass, finish and leave
nothing running, or the sweep refuses before any mutant. A survivor gets a test that kills it, or a
note saying why it changes nothing.
Survivors a sweep read and found to change nothing are listed in `EQUIVALENTS`
(`crates/bazhen-falsify/src/holder_mutants.rs`), each with its reason, and every group leaves them
out, so a re-sweep doesn't triage them again. Each is matched by function and mutation, not line,
and, where those can't tell two mutants apart, by column and by text on the mutant's line. Each holds
the count of mutants it was classed for, and a different count refuses the sweep, so code that
moves can't leave one excluding a mutant nobody read. `make check-mutants-holder` lists the
mutants and checks the equivalents without building anything, and CI's `rust (linux, gates)` leg
runs it on every push.
`--only <regex>` narrows a group to the mutants whose names it matches, to see new tests kill them:
each one caught is printed with the tests that failed on it and where they panicked, what the
tests' `Control:` trailers name. The regex is Rust's, checked by `make test-real` before an image
is built, but without Unicode's classes: `[0-9]`, not `\d`, which the sweep refuses. The sweep refuses to start anywhere but a sandbox, since a mutant of the holder can
signal any pid it computes. CI's `Holder mutants` workflow runs a group by hand, never on a push.

The chaos suite, `crates/bazhen-stand-in-daemon/tests/chaos.rs`, deals holders the faults of a
daemon's machine through a stand-in daemon, a process of its own running the daemon's
`HolderRuntime` (`crates/bazhen-stand-in-daemon`): killed with -9 under floods, stopped with SIGSTOP, a holder
killed, sockets deleted, out of descriptors. Its waits are for events, never for time to pass,
and each also stops once what it waits for can't happen, so a fault fails on the assertion it
breaks rather than on a timeout. Its floods are `seq` output, so every byte at every offset is
known and each attach is checked whole.

## The holder soak

The chaos suite proves each fault once, for seconds. The soak proves that hours of ordinary load
and repeated faults leave no slow leak, no lost line and no dead terminal.

`bazhen-soak run` (`crates/bazhen-soak`) runs a real daemon on holders under this load: 25
terminals, as 15 agent-stream replays, 5 floods, 3 idle shells, a shell that echoes, and a Claude
Code agent on the fake model. Every shell runs `bazhen-soak worker`, which prints numbered marker
lines and probes its terminal with CPR and DA. The churn kills the daemon with -9 and restarts it every
10 minutes. It attaches a view every 5 s, closes an idle shell and opens another every minute, and
makes the agent exit and respawns it every 5 minutes. Two terminals stay viewed throughout, and a
keystroke a second is timed through one of them until it echoes, on a thread and a runtime of
its own, so nothing else the driver does delays its timing. The driver samples every 30 s:
the daemon, every holder over its own protocol (so also while the daemon is down), the terminals'
states and the machine's PTYs. Every 2½ minutes it holds the churn and takes a settled sample,
whose counts must be back at their baselines.

Its judge turns the records into a verdict per criterion. The crate's
`judge` module gives the criteria, and its `event` module the contract the driver keeps. Nothing passes for want of data, and what only a
longer run can judge is `unmeasured`, which fails the gate. A run writes everything to its
directory as it happens, so one cut short keeps its evidence: the driver's records, each
worker's, the driver's log, and the verdict as JSON and as text. `make soak ARGS='--judge <dir>'`
judges a directory again.

The gate's restarts mean each daemon life lasts 10 minutes, so its daemon-memory criterion shows
only that nothing grows across restarts. The **long-life profile** (`make soak ARGS='--profile
long-life'`) is the gate's without them: one daemon for the whole run. Its daemon-memory criterion
fits that daemon's RSS over the window, and again over its last 6 hours, against the same bar: a
leak that starts late barely moves a day's robust slope. It also fails if the daemon went down,
went unread or changed pid. Its echo criterion also holds each measured hour to the bar, since a
heap that ages slows its later hours first. A daemon that dies ends the run there, with the death
recorded; the churn steps it failed and the short window fail churn and duration beside it.
Probes aren't required while the daemon is down, since it never is.

Daemon memory rarely grows by one large allocation held for good, and a slope can't say what it
was. So each sample also lists the daemon's anonymous mappings of 4 MiB or more that aren't an arena
heap or a stack. With the mmap threshold pinned, each one is a single allocation. The driver records
each one once, at most 64 a daemon life, and daemon-memory names the largest. With `--mapping-heads <dir>` it also copies each
one's first 512 bytes into that directory, which is enough to tell VT text, JSON or a frame apart. It
reads them as the daemon's parent, under yama's default ptrace scope. The bytes can hold what the daemon
was handling, so the soak refuses a directory that is the run's or inside it. `make soak-vm` passes it
on the VM, and `collect` leaves the bytes there. CI's soak doesn't pass it.

It runs three ways:

- **`make test-real ARGS=soak`** runs `bazhen-soak smoke` in the container: the smoke profile,
  the same load with the churn compressed, for minutes. It is a subcommand, not a test binary,
  so neither the Rust suite nor falsify runs it; the functions that check its verdicts have tests
  of their own. A clean run must pass every criterion but the slopes, which only
  hours show. Then a run with two faults injected must fail on the criteria they break and no
  others: a holder closed behind the daemon's back, and a worker that reads its probe replies late.
  It takes about half an hour.
- **CI's `Holder soak` workflow** runs `make soak ARGS='--hours <h>'` on hosted Linux and macOS
  runners, marked disposable. That is at most 4 measured hours after the warm-up hour, since a
  hosted job is cut off at 6. It runs only when the owner starts it, never on a push, and an
  agent never dispatches it. The run's directory is uploaded as an artifact.
- **The long run**, 72 h, uses `make soak ARGS='--hours 72'` on a Linux host
  of its own. **That host is a VM, or a machine used for nothing else, never the owner's daily
  machine:** the run's holders signal every process in their sessions, and a wrong pid there ends
  work that matters.
  The long-life profile's runs, `make soak ARGS='--profile long-life --hours 24'` or longer, go on
  the same kind of host.

### Runbook: a long run on a VM

On a Linux x86_64 host with KVM, `make soak-vm` (`scripts/soak-vm.sh`) runs the steps below in
a libvirt VM it creates. `setup` installs libvirt once (with sudo, after asking); `create [--commit
<sha>]` makes an Ubuntu 24.04 VM and provisions it at the commit, `main` by default; `start
[--profile gate|long-life] [--hours 24]` marks the VM disposable and starts the run; `status`
shows it; `collect` copies the run's directory and log to `~/bazhen-soak-results`; `destroy`
deletes the VM after asking.
Everything that marks the VM or starts the soak runs over ssh only after the far end proves it is
the VM `create` made: its hostname, a machine-id that isn't the host's, and an instance token
`create` gave it. It refuses a VM it didn't create or one a soak has already run on. Every VM it
makes is named `bazhen-soak`, so while another VM of that name exists it can neither use it nor
create its own: remove that one with whatever made it. Without libvirt, follow the steps by
hand:

1. Create a Linux VM used for nothing else: 4 vCPUs, 8 GiB of memory and 30 GB of disk are
   enough. Keep its host from sleeping for the run's length.
2. In the VM, install git, a C toolchain, Node at the version `.nvmrc` pins, pnpm at the
   version `packageManager` in `package.json` pins (`npm install -g pnpm@<version>`: Node 25 and
   later ship no corepack), and rustup. Clone the repository at the commit under test, and run
   `pnpm install --frozen-lockfile`. The C toolchain brings GNU Make, which runs the soak.
3. Mark the VM disposable, in the VM and nowhere else: `sudo touch /etc/bazhen-disposable-host`.
   The soak refuses to start without the root-owned marker.
4. Start the run so it outlives the login session:
   `nohup make soak ARGS='--hours 24 --out ~/soak-24h' > ~/soak-24h.log 2>&1 &`. It warms up for an
   hour, measures for 24, then prints the verdict and exits 0 on a pass.
5. Collect the run's directory (`~/soak-24h`) and log from the VM, for example with `scp -r`. The
   verdict is in its verdict.txt, failures first; the driver's and the workers' records beside it
   hold the evidence for each fault it names. An orphan names a pid that outlived its terminal's
   close. Before chasing one, check that it isn't a zombie waiting to be reaped, `Z` in the third
   field of `/proc/<pid>/stat`, which is alive to a signal-0 probe but holds nothing.
6. Throw the VM away, or roll it back to a snapshot taken before step 3. Do so after a run that
   was stopped or crashed too: a driver killed mid-run leaves its daemon and holders
   behind.

A failed criterion is a bug to fix, not a run to repeat until it passes. The fix is proven by a
test where one can show it, and by the next long run.

## Memory and time caps

A test that runs away with memory takes more than its own run. Past the machine's memory the
kernel's OOM killer picks a victim, and systemd may then stop the whole scope the victim lived in,
terminals and agents included. So every test runs under a memory cap and a time cap, in a cgroup
of its own, and a runaway dies alone.

- **Scripts.** A Makefile step that starts tests runs as
  `scripts/xtask.sh capped --memory <n>G --time <n>m -- <command>`, its caps beside its command:
  the `capped` rail, which builds `crates/bazhen-capped` as the other rails build theirs.
  `make check` fails a step without one, or with a cap above 24 GiB or 120 min. Run anything
  else that runs tests by hand as `make capped ARGS='<command>'` (8 GiB, 120 min): `cargo mutants`,
  `cargo test`, a one-off script.
- **Test binaries.** `.cargo/config.toml` makes `scripts/capped-runner.sh --test-binary` cargo's
  target runner, so cargo test and nextest start every test process through it. Inside a capped
  run, one whose mark the runner checks against a live ancestor, it runs the test under capped
  as it is, held by that run's cap. Outside one each test process gets a 4 GiB cap of its own from
  the capped the rail built last, or builds it through the rail. In a cargo-mutants copy it
  refuses: run `cargo mutants` under `make capped`. Where systemd can't cap, the runner
  watches its test in a process group it started, since nextest gives each test a group of its own
  that a run's watchdog can't reach. cargo-mutants runs its tests with nextest
  (`.cargo/mutants.toml`), because rustdoc starts doctests without the runner.
- **vitest** refuses to start outside a capped run. Its setup asks `capped --enclosed`, through
  `scripts/capped-runner.sh`, which inside a run starts that run's own capped. Under systemd that
  reads the run's scope from the kernel, so setting the variable a watched run hands its children
  doesn't count; it counts only where systemd can't cap, and only when it names an ancestor.
- **How a run is capped.** Where a systemd user manager enforces caps (systemd 254 or later, with
  the memory controller delegated: a probe reads the caps back from inside a scope, and splits it as
  a run's is split), each run is a scope in `bazhen-tests.slice`, with no swap. Past its cap the
  kernel kills only the scope's biggest process, and the run goes on to report it. The scope splits
  in two before its command runs: a cgroup named runner holds the command and all it starts, and one
  named tests holds each test binary, capped `RUNNER_ROOM` (512 MiB, at most a quarter of the run's
  cap) below the scope (`crates/bazhen-capped/src/leaves.rs`). Past the tests' cap the kernel kills
  only in the tests' cgroup, which every test binary of the run shares: it may take a test running
  beside the one that grew, but never the runner. A killed process's pages stay charged a moment
  after it has gone, and in one cgroup they took the next process to charge a page, often the
  runner, as a second kill. A capped command inside a capped scope runs in that scope, under its
  cap, unless it passes `--own-scope`: then it gets a scope of its own beside that one, and stopping
  that scope as the run ends ends everything in it, a process in a session of its own included. Its
  cap is held to 90% of the enclosing one, but adds to it rather than counting within it, so only
  the slice holds the two together: it is for a run the enclosing command waits on. falsify runs
  each run of the Rust tests so, since a test ended at its time limit dies before its holders are
  stopped; it fails on what a run with no mutant left, unless a test of that run was ended so. The
  slice holds all capped runs together to half the machine. GitHub's ubuntu-latest runners have
  such a user manager, so CI's jobs there run in scopes. A run also marks itself, and so all it
  starts, for the kernel to end first where the whole machine runs out of memory
  (`crates/bazhen-capped/src/first.rs`, Linux alone): a build is run again, an agent or an editor
  is not. `make lint-rust` and `make build-daemon` run no tests and are capped for that, and to
  count under the slice's cap. Elsewhere (macOS, containers, older
  systemd) a watchdog sums the anonymous memory of the run's process tree, and past the cap kills
  the whole run. A run prints its peak, and the cap that fired, if one did:
  `capped: peak 1.2 GiB of 8 GiB`.
- **What a run's counts miss.** Four known limits, left as they are:
  - The leftover count reads `/proc` leniently: an entry it can't read counts as no leftover. On a
    host mounted with `hidepid=1` or `2`, another user's process in the run's group (one that went
    through `sudo`, say) goes uncounted. A strict count can't tell a hidden process from one that
    exited, and would fail every run on such a host.
  - The memory watchdog, which caps a run where no scope does, walks only down from the command.
    A process in the run's group whose parent exits is re-parented away from that walk, so its
    memory isn't counted against the cap. The group's kill still reaches it.
  - A process whose leader thread has exited while other threads run has no `RssAnon` in its
    leader's `status`, so the watchdog counts its memory as zero.
  - A run inside a capped scope counts every OOM kill the scope's `memory.events` counted while it
    ran, since the kernel's count names no process. So it counts a kill of a process it didn't
    start, such as a parallel run's in the same scope, too. A plain run fails on it; a test binary
    ends as its test did, and a run with `--memory-kills-counted` isn't failed by it.
- **A run fails when a cap fired,** even when its command passed: a process in it was killed at its
  memory cap, it reached its time cap, or its command left processes running in the run's own scope
  or process group half a second after it, which the run counts and stops. On Linux, on the host (or
  in a sandbox that sets `BZ_CAPPED_TEST_HOST_MODE=1`), a run is a child subreaper, so what its
  command orphans (a `setsid` or double-forked daemon, a `systemd-run --scope`) comes to it, and is
  reaped once it exits. What still runs outside the scope or group then has escaped: the run names
  each with its pid and fails, and on the host stops none of them, since nothing proves a pid still
  names what the run started. The daemons the whole user shares are left out by identity, never by
  name alone (`SHARED_DAEMONS`, `crates/bazhen-capped/src/shared.rs`): podman's pause process by its
  `pause.pid`, and gpg's agent, key store and fetcher by their own home or sockets. A run that can't
  prove it adopts orphans (a tracer above it, another namespace's `/proc`) fails, and is no
  subreaper. A sandbox run in a scope or below an owner, and a test binary, are no subreapers and
  count no escapee: their orphans go to the scope, the owner or the run around them. A mutation task
  counts its tests' memory kills as outcomes, so it passes `--memory-kills-counted`, and a memory
  kill alone doesn't fail it. `make check` refuses the flag on any target but those in
  `COUNTED_KILLS_TARGETS` (`standards/tests.toml`), and requires it on those. A test binary ends as it did, and its
  runner, which reads its status, has the say.
- **A Linux sandbox run is covered, or its command never starts.** In a sandbox (a root-owned
  `/etc/bazhen-disposable-host`, without `BZ_CAPPED_TEST_HOST_MODE=1`) a run starts its command only
  where something will stop what escapes it. Either a systemd scope holds it: its own, by its own
  probe, or a capped one its cgroup puts it in, as on CI. Or a capped above it owns the PID
  namespace, as in the test container, where `make test-real` sets `BZ_CAPPED_OWNS_PID_NAMESPACE=1`
  for each suite's command. That capped claims the namespace only once it has proved it owns it: a
  PID namespace not the host's, its own `/proc`, which hides no process; a container's init as pid 1
  (`INITS`, `crates/bazhen-capped/src/cover.rs`), whose only child is on the run's own line of
  parents, so the namespace ends when the run does; and no other capped running, by every `/proc`
  entry read, any it can't read failing the claim. It then hands its command `BZ_CAPPED_OWNER`, its
  pid, start and binary, which covers every capped below it, and no capped passes the claim on. A
  run with neither fails at once: a watchdog alone stops nothing that escapes. The owner is a child
  subreaper, so what escapes any run below it comes to it. When its command ends it kills each
  escapee through `signal_child`, which signals only a child it hasn't reaped, so one that can't be
  another process, then what each kill orphans to it, for a bounded time, and fails. It names each
  it killed, each that ended before it could, and each that still runs, and says why of each kill
  refused and each list of its children it couldn't read. What it leaves, a daemon the user shares,
  ends with the namespace when its init does. `crates/bazhen-capped/tests/namespace.rs` makes such
  namespaces, which only CI's Linux runner can, through a copy of `unshare` given the capability, in
  `make test-capped-namespace`; nextest's `namespace` profile runs it, and every other run leaves it
  out. The test container can't make one: it may not mount a `/proc`.
- **A cap is a ceiling, not a budget.** A script's cap is about twice its measured peak, and at
  least 4 GiB. A test that needs more than that is the bug, not the cap.
- **A build's job count is bounded, not left to the core count.** cargo builds a job per core, and
  a rustc runs an LLVM codegen unit per job it holds, so the peak of a build grows with the machine
  while its cap stays put. A test gate builds on at most `MAX_BUILD_JOBS` jobs unless its caller sets
  `CARGO_BUILD_JOBS` or a cargo config sets `build.jobs` (`crates/bazhen-xtask/src/gate.rs`, which
  keeps the measured peaks). Raise the bound only on a new measurement under the cap.
- **A control that tests a cap runs under one,** like any other test.

## Hermeticity

A test owns everything it touches and leaves nothing behind.

- **The host.** The daemon and real agents run only in the container or CI (above). A global setup
  runs no build or compile step: a step that fails there makes vitest run teardown on a half-made
  setup.
- **Paths.** Medium and api runs get a temporary `BAZHEN_HOME`. Unit runs point
  it at a path that doesn't exist. A Rust test builds the paths it needs from a temporary
  directory of its own; one that starts a binary clears the child's environment and gives it
  `HOME` and `BAZHEN_HOME` there (`crates/bazhen-daemon-bin/tests/refusals.rs`). Never read or write
  the real Bazhen directories.
- **tmux.** Bazhen runs no tmux, but an agent or a shell under test may. Each api and e2e run
  gets its own `TMUX_TMPDIR` and runs outside any tmux client (`TMUX` unset), so a tmux command
  anything in it runs can't reach the user's own servers.
- **Holders.** The holder's binary tests (`crates/bazhen-holder/tests/binary`) run on a disposable
  host, each holder under a home of its test's own in `/tmp`, so the longest holder socket path fits
  the 103 bytes a Unix socket allows on macOS. A holder's child gets the test's `PATH`, and `HOME`
  and `TMUX_TMPDIR` in that home, so a program that reads its config or runs `tmux` never reaches
  the user's. Each holder starts under a CPU-time limit and is recorded in a ledger with its start
  time and its owning test process's; a guard kills it when its test ends, and a later run sweeps
  it if its owner died first, killing nothing whose start time and command no longer match. A test
  fails, naming the count, when the PTYs it needs would take the machine past the tests' cutoff.
- **Signals.** A signal to a wrong pid ends someone else's work, and one to -1 every process the
  user owns. Raw signal calls (`process.kill`, `process._kill` or `process.abort` however it is
  reached: directly, by a default or namespace import or a re-export, through a variable declared or
  assigned as `process`, or computed, in code or in a template's `${…}`; `process` itself passed on, by
  `export *` of its module, a re-export of its default, or an export of it or of a name bound to
  it; a member
  named `kill` on anything, as text can't tell a `ChildProcess` from another object; a
  `timeout`, `killSignal` or `signal` option to a `child_process` start, which Node enforces with
  a kill, and any options to one that aren't written out in the call, as a
  variable, a spread of the options or the arguments, or a computed or quoted key could hold
  one; a start, or `child_process` itself, reached any way but a call by the name it's imported
  as or as a member of a static `import … from` of it, as `.call`, `Reflect.apply`, an alias, a
  seam object, `require` or `import()` reach one with options no rule reads; Rust's `kill_process`,
  `kill_process_group`, `kill_current_process_group`, `pidfd_send_signal`, `libc::kill`,
  `libc::killpg`, `tgkill` and `tkill`, `pthread_kill` and `pthread_sigqueue`, `kill` and `raise`
  by a libc or `signal` module's path, a `use` naming `libc` or a `signal` module that imports
  `kill`, `raise`, a glob or a rename at any depth of its groups, any `pub use` of either,
  `sigqueue` and the kill syscalls, any `ptrace` or `SYS_ptrace`, `TIOCSIG`, `TIOCNOTTY` and
  `TIOCVHANGUP`, `vhangup` and `SYS_vhangup`, `SYS_ioctl`, a `syscall` by any number but a
  `SYS_*` name by libc's path or taken as a value, an `ioctl` by any request but a name by libc's
  path or taken as a value, a `use` that renames `syscall` or `ioctl` from any crate, nix's `ioctl_*!` macros but a `_bad` one handed such a
  name, an `extern` block's `kill`, `raise`, `syscall` or `ioctl`, a `link_name` of a raw
  function, a `dlsym` or `dlvsym` of one, any `asm!` or renamed `asm`, a renamed `extern crate` of libc or nix, and libc or nix renamed in a manifest; in a
  Rust chokepoint, any of them imported or taken as
  a value rather than called, or declared as a function (a syscall number only as `syscall`'s
  first argument, `TIOCSIG`, `TIOCNOTTY` and `TIOCVHANGUP` only as an `ioctl`'s request), and in its
  tests a glob `use` or a bare `kill`), and a process started to
  send one (`kill`, `pkill`, `killall`, `killall5` or `skill` run directly, through a launcher
  such as `env`, `sudo` or `timeout`, or by a shell, `xargs kill`, `systemctl kill`, `loginctl
  terminate-user` and the like, and `fuser -k`; in Rust, its name or command line joined from
  strings by `concat!`, `+`, an array's `concat` or `join` or `format!`, handed through a
  conversion such as `OsStr::new` or `PathBuf::from`, or by a `let`, `const` or `static` the
  file starts by its name, or in text product code brings in with `include_str!` or
  `include_bytes!` too), appear only in the chokepoints
  `standards/signals.toml` lists, and `make check` names any other. Every Rust signal outside
  the holder and the tests goes through `crates/bazhen-host-guard/src/lib.rs`: the daemon's, the
  holder runtime's and the stand-in daemon's (`rust.md` § Signals). TypeScript sends none, and
  an API whose `kill` sends no signal of its own is named for what it does. Rust tests use the
  `bazhen-test-signal` crate, a dev-dependency only, which refuses the same and checks a holder's
  start time and command once a pidfd pins it. The holder itself sends only from
  `crates/bazhen-holder/src/guard.rs`, which holds each process by a pidfd (an exit watch on
  macOS) and refuses 0, ±1 and any number ≤ 1, the holder, its group, its session and its
  ancestors, a leader that isn't the holder's own unreaped child, and any process outside that
  leader's session. In a test build it also refuses to send off a disposable host (its
  `sandbox-tripwire` feature), and a test build of the holder refuses to start there, with exit
  code 9. The one process
  started to send a signal is `systemctl --user kill` or `stop` of capped's own scope
  (`crates/bazhen-capped/src/run.rs`). It is allowed only at the calls `ALLOWED_SIGNALS` names,
  each with its reason and how many times it appears. Another signal in the same file still counts,
  and so does a copy of an allowed call, and an entry whose call has gone. A
  file listed only for its fixtures, text that names kills and runs none, has the kills on its
  command lines allowed, but not one passed to a call named like a start (`spawn…`, `exec…`,
  `fork`, `run…`, `output`), nor `child_process` loaded by `require`, `import()` or a re-export,
  nor a `child_process` start called in the fixture's text, which could run a kill it holds; any
  other signal in it still counts. The
  check is defence in depth: it reads text, so the
  chokepoints' own refusals are what stop a stray signal. In TypeScript a quote that closes no
  string on its line, or that sits between two letters or digits, is read as code, so an
  apostrophe in JSX text hides nothing past its line. On a command line it is a best-effort
  heuristic that fails closed where it reads one. It takes a literal's own escapes, then reads
  words as the shell does: a quoted or escaped part joins the text it touches (`k''ill` is
  `kill`), `$'…'` means what its escapes spell, and a backslash-newline continues the line. It
  reads as a command line too the text inside each quote and substitution, each word with a
  quoted part, and each here-string. A kill program counts wherever it follows a launcher,
  whatever that launcher's options, or `time` or `coproc`, or wherever an argument follows it,
  and so does a program word built by a substitution where the line names a kill. A `kill`
  passes only when, past at most one signal spec and a `--`, and less its redirections with
  their targets and any comment, each operand is `$$`, `$!` or a plain `$var`, never a
  substitution. In TypeScript every substitution in a template, `${…}`, and whatever `+` joins to
  a string, counts as an unknown target, so no `kill` in a line with one passes. A line naming a
  kill that leaves a substitution open counts. One that leaves a
  quote open, as a prose apostrophe does, counts if either reading of that quote is a kill. It
  accepts these gaps: a kill program held in a constant or a shell variable, or printed by a
  substitution whose line doesn't name it; a plain `$var` operand, whatever it holds; a launcher
  not on its list, or a kill program handed to one in a later statement; operands `xargs`
  appends; `eval`, whose arguments join into a line the check never reads whole; process
  substitution, `<(…)`; an apostrophe in a heredoc body, which reads as a quote; a literal's
  `\x` and `\u` escapes; in TypeScript, `Reflect.get`, `require` and dynamic
  imports of `process`; `require()` of `child_process`, a start renamed by destructuring
  (`const { spawn: s } = cp`) or re-exported, and a start's options built in a variable or
  spread rather than written at the call; `kill` destructured in a parameter (`({ kill }) =>`);
  in TypeScript, an identifier spelled
  with a `\u` escape (the lint rule reads it) and a computed key built from parts
  (`process['ki' + 'll']`); JSX text that quotes code on one line (`<p>'{x}'</p>`), or whose
  quotes pair across lines so that a later pair holds code; code oxfmt wouldn't leave, such as a
  quote straight after a word (`return'x'`), a space before a postfix `!`, `++` or `--`, or none
  before a prefix one; a `/` read as division or a regular expression where only the syntax tree
  can tell; other unusual Rust `use` forms; and a method that signals by pid, which
  `deny.toml` keeps out only by banning the crates known so far to have one (`rust.md` § Signals).
  It fails closed on a module that is only named `signal`: a glob or rename of tokio's counts, so
  import its items by name. A Rust test that may signal processes it didn't start is
  `#[ignore = "signals processes; runs in make test-real ARGS=rust"]` and starts with
  `bazhen_test_signal::require_sandbox().unwrap();`, both of which `make check` requires, so
  the host skips it and `make test-rust-all` runs it only on a host carrying a root-owned
  `/etc/bazhen-disposable-host`: the test container or a CI runner. A PID namespace doesn't count:
  Flatpak terminals, devcontainers, LXD and WSL2 are workstations in one. A test of a guard asserts
  on what the guard returns, sends `SIGCONT`, or signals only a child it started, so a guard a
  mutant breaks still harms nothing.
- **What a test starts ends with it, whether it passes or panics.** A sandbox run fails on any
  process its command left running (§ Memory and time caps), and a mutant run's tests fail by
  design, so a helper a failing test leaves fails the run though the mutant was caught. A kill at
  the test's end doesn't do it: a panic skips it. A child the test holds blocks on a piped stdin
  (`sh -c 'read _'`), which closes as the test drops the `Child`. In a holder's terminal, a
  process the hangup can't end (one in a group of its own, out of the foreground, or ignoring
  `SIGHUP`) reads the terminal, which ends with the holder, or loops for 30 s at most while a file
  in the test's `Scratch` or `Home` exists (`HUP_IGNORING_GRANDCHILD` in
  `crates/bazhen-holder/tests/process.rs`).
- **PTYs are a machine-wide resource.** macOS has 511, and a leak starves every terminal on the
  machine. The holder's tests refuse to take it above 420 in use (`require_ptys()` in
  `crates/bazhen-holder/tests/binary/main.rs`).
  A holder change that opens PTYs needs a lifecycle test that repeats the operation and asserts
  the holder's PTY count returns to its baseline (`ptys_held()` in
  `crates/bazhen-holder/tests/binary/socket/respawn.rs`). Linux uses the same fraction of
  `/proc/sys/kernel/pty/max`;
  `BZ_PTY_CUTOFF` exists only for machines with a different PTY limit, never to get a leaky run
  through.
- **Ports.** Use free ports, never fixed ones, because parallel worktrees run the same suites.
- **CPU.** A test or probe never synthesises CPU load (busy loops, stress tools) on a shared
  machine, because every agent on it slows down with you. A comparison that needs load runs on a
  CI runner: rerun the pull request's CI job that runs the suite, for example `api`. The per-suite
  `--cpus` quota (`BZ_TEST_CPUS`) is a backstop, not permission.
- **Untracked files run.** `make test-real` copies untracked, non-ignored files from the
  worktree into the image, so an uncommitted test file runs as part of the suite. Remove probes
  before you run it.

## Writing the test

- **Name the behaviour,** for example "refuses malformed replies", not "parse works".
- **Prefer real objects and fakes to mocks.** Build inputs with a small builder. A test whose setup
  is longer than its assertion is testing the mocks.
- **Inject time and randomness,** as `Id::mint` in `crates/bazhen-protocol/src/ids.rs` takes
  both, instead of faking timers.
- **Poll with `expect.poll`,** which fails with the last value it saw. Never `sleep` to wait for
  something.
- **Write property tests for state tables.** Generate random event sequences with fast-check and
  assert invariants (`packages/protocol/src/holder-frame.property.test.ts`). Keep the walk and the
  predicates at module scope, and only `fc.assert` inside the test. Every run draws from one fixed
  seed (`tests/support/fast-check-seed.ts`), which every vitest project loads, so a failure on a
  pull request is the change's. The nightly `properties` job in `.github/workflows/fuzz.yml` draws
  new cases with a random `FC_SEED` it prints, and a red run names the commit and the command that
  replay it. A failure it finds comes back as a test of fast-check's counterexample.
- **Migrations.** Each is a file in `crates/bazhen-store/src/migrations/`, named `YYYY-MM-DD-slug`
  for the day it was written, and appended to `MIGRATIONS`. A database runs every migration it
  hasn't recorded, in list order and in one transaction, so one never ends that transaction, and
  sets no pragma SQLite ignores inside one, as `foreign_keys`. One may build only on migrations that
  were on main when it was written; two written in parallel must not depend on each other, and when
  their appends conflict, keep both. A migration on main is never edited, renamed or removed.
  `make check` holds those in the Rust store's list, `MIGRATIONS` in
  `crates/bazhen-store/src/migrations.rs`, against the merge base with main: each name is listed once, with its SQL from its own file in
  `crates/bazhen-store/src/migrations/`; each file on main there but `tests.rs` is unchanged byte
  for byte, the migrations on main keep their order, each entry on main keeps its text, and so does the code its `run` calls and `sql`'s, each
  item of it (a `format!` capture among them) defined once and calling only items of the file, std's
  or rusqlite's; and the list starts with `NUMBERED_MIGRATIONS`, which never changes. So the check
  reads the file as Rust does, it has no `macro_rules!`, `impl`, `trait` or `mod` but its
  out-of-line tests, no attribute, `use` or macro but the few the check allows, one definition of
  each list, no raw identifier and no name that isn't ASCII; and no other file of the crate
  implements a type it defines, declares or brings in a macro, uses `include!`, or points a module
  at another file with `path`, nor does its manifest give a target a `path`. A construct the file
  doesn't use yet (`vec!`, `params!`, `#[allow]`, a helper `impl`) needs an edit to the check's
  allowlists in `crates/bazhen-standards/src/migrations.rs`, which goes to the reviewer.
  `crates/bazhen-store/src/commute.rs` runs each named migration after all the others, as
  a database that missed it would, and requires a fresh database's schema, compared by each table's
  columns, keys and checks and each index, trigger and view, not by column order, so two that don't
  commute fail it. One that builds on an older migration is listed with it in that file's
  `BUILDS_ON`, and runs after it there too; an entry whose migration runs without the older one
  fails. The formatter skips the directory, so a formatter upgrade can't rewrite a shipped
  migration. The store golden, `packages/protocol/fixtures/store/`, is the TypeScript daemon's
  recorded history: the migrations it ran, the schema and pragmas they left, what its migration with
  code made of a database's rows, and the event log it wrote, frozen when the Rust daemon took over.
  Nothing writes it any more, `make schema` included, and it is never edited: `make check` holds
  both its files to the merge base with main byte for byte, so an edit, removal or rename fails it,
  as does a base without them. `crates/bazhen-store/src/fixture.rs` holds the Rust store to it
  through the golden's last migration only, and names those migrations in `IN_THE_GOLDEN`, which
  must equal what the golden records. A migration after them is tested natively in Rust, by a test
  in `crates/bazhen-store/src/migrations/tests.rs` that calls
  `crate::fixture::upgrades_through("<its name>")`: that opens a database at the migration before
  it, upgrades it through it, and asserts it records each migration through it, missed none and has
  a fresh database's schema there; the test asserts what else the migration should do, on the store
  it returns. The migration's entry in `PAST_THE_GOLDEN` names the test, and
  `each_migration_past_the_golden_names_an_upgrade_test_of_its_own` fails for a migration past the
  golden that the table doesn't list in order, or whose test isn't `#[test]` alone, takes arguments,
  returns other than a `Result`, or doesn't call `upgrades_through` with that name as a statement of
  its own body, outside any block, closure, comment or string. It reads the file as text, so it
  holds the test's shape; review holds the rest. `tests.rs` is append-only, and `make check`
  holds it so against the merge base with main: main's items stay its first, in order, token for
  token (a reflow or a comment passes), and its inner attributes don't change, so a shipped test
  is never edited, moved or removed, and `migrations.rs` keeps the `#[cfg(test)] mod tests;` that
  compiles them. One exception: a later migration can make a shipped test impossible, as one that
  opens a store through every migration to see what an early one left. `REOPENED` in the check names
  such a test, that migration and why, and the test's body, no more of it and with no `impl` or
  `trait` in it, may then differ from main's until the migration is on main; from then on it is held
  as it stands. Change only how it opens the store, through the migration it is about, and keep its
  rows and assertions. A line there goes to the reviewer, and one that names no `#[test]` of main's,
  or a migration not listed, fails. Each item after main's is a `fn`, `const`, `struct` or `use` of named items, with
  no attribute but `#[test]` (doc comments aside) and no `impl` or `trait` anywhere in it, and
  binds no name main's items use, a `self` import or a capture in any macro's string among them,
  since one could rebind what a shipped test resolves an unchanged name to. An
  `impl`, a macro, a glob `use` or another attribute fails: one a new test needs is an edit to
  the check's allowlist in `crates/bazhen-standards/src/migrations.rs`, which goes to the
  reviewer.
- **A layer's migrations.** Each crate outside the core with migrations of its own, run after the
  core's, is one of `HOMES` in `crates/bazhen-standards/src/migrations.rs`, starting with
  `crates/bazhen-work`; a layer joins with a line there, which goes to the reviewer. `make check`
  holds the layer crate's migrations.rs, its migrations folder and the tests.rs in it as it holds
  the store's above, with a list of its own in place of `REOPENED` (the work layer's is
  `WORK_REOPENED`) and no `NUMBERED_MIGRATIONS`, and a layer main has none of has shipped nothing.
  Its file is narrower: its one `use` is `use bazhen_store::Migration;`, it has no attribute but
  the test module's, calls no macro but `include_str!`, and defines `MIGRATIONS` alone, each entry
  written out whole as `Migration { name: "<name>", sql: include_str!("migrations/<name>.sql"),
  run: None }`, its fields in that order, so it has no code to run; a layer migration that needs
  some is an edit to the check, which goes to the reviewer. Once a layer lists a migration, its
  file has `#[cfg(test)] mod tests;`, and its `tests.rs`, with no inner attribute, has an upgrade
  test through each: a `fn` with `#[test]` alone, taking nothing, with a statement of its own body,
  or a `let`'s value, calling `upgrades_through("<name>")` by any path, outside any block, closure
  or macro. The layer writes that helper; review holds what it and the test assert.
- **Frozen fixtures.** `frozen_fixtures` in `crates/bazhen-standards/src/frozen.rs` lists the
  fixtures nothing writes, each a file or a folder: the store golden above; what the TypeScript
  daemon's code recorded, case by case, in `packages/protocol/fixtures/core/`,
  `packages/protocol/fixtures/agents/`, `packages/protocol/fixtures/codex/`,
  `packages/protocol/fixtures/details/` and `packages/protocol/fixtures/config/`, frozen when the
  Rust daemon took over, for the Rust tests that hold the Rust code to them; and each older holder
  version's fixtures (`docs/standards/rust.md`). `make schema` leaves them as they are, and
  `make check` holds them to the merge base with main: an edit, removal or rename of a file there
  fails, as does a file added under a frozen folder or a merge base that lacks a frozen path, and
  each failure says why the fixture is frozen. A change of behaviour is tested in Rust, beside the
  frozen record, never by editing it. The check has no override: changing a frozen fixture means
  changing `frozen_fixtures` in the same change, which goes to the reviewer and says why in the
  commit, as any change to a check does.
- **No snapshots of terminal output.** Assert the specific bytes or screen content that matter.
- **Flaky tests are bugs.** There are no retries. Fix the race, or delete the test and record why.
