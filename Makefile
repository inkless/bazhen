# The repository's commands: `make <target>`, and `make help` lists the ones a person runs, from
# the `##` after each. A target's own command takes what `ARGS` holds as more words, which its
# shell reads as it would typed after the command, quotes included and nothing expanded by make:
# `make test-real ARGS=rust`, `make test-file ARGS='tests/x.test.ts -t "a name"'`.
#
# Written for GNU Make 3.81, the one macOS ships: no .ONESHELL, --output-sync or $(file ...).
# Every target is .PHONY, so each runs afresh: cargo and vitest keep caches of their own, and a
# target make took as up to date would check nothing. A target's deps run first, in its recipe, a
# `$(MAKE) <dep>` line each: in order under `make -j` too, given no ARGS, and only printed by
# `make -n`, which runs every line that names $(MAKE). Then its own command, a line per program,
# each `exec`ed, after a `cd` at most: make's child is then the program itself, so a SIGTERM to
# make, which make passes to its children alone, reaches it and leaves nothing running.
# Only `dev` runs two at once, its servers, which never exit. `check` and `test-api` have no deps:
# their steps are the words of their one command, which scripts/check.sh runs as makes of their
# own, so a red step doesn't end the recipe and hide the steps after it. That script stands between
# make and the step, so a step keeps running if only make is signalled, and Ctrl-C still reaches
# the whole group.
# A step that starts tests runs under the `capped` rail, `scripts/xtask.sh capped`. crates/bazhen-standards/src/make.rs holds
# all of this, and the gates and `check` to their pinned commands. Nothing of node_modules is on a
# recipe's PATH, so a package's tool is named by its path.

# ARGS reaches the named target's own command alone: neither a dep's make nor one a script starts
# sees it, from the command line or the environment. $(MAKE) is this make, not a MAKE the
# environment sets.
MAKE := $(MAKE_COMMAND)
MAKEFLAGS += --no-print-directory
MAKEOVERRIDES :=
unexport ARGS

.PHONY: help
help: ## This menu
	@exec awk -F ':.*## ' 'BEGIN { print "make <target> [ARGS=\"<its arguments>\"]\n" } /^[a-z][a-z0-9-]*:.*## / { printf "  %-22s %s\n", $$1, $$2 }' Makefile

.PHONY: check
check: ## Every gate, in order, all run though one is red: what CI runs and a pull request must pass
	exec scripts/check.sh standards tokens-check schema-check rust-schema-check lint format-check typecheck lint-rust deny test-rust test test-medium test-bench -- $(value ARGS)

# What it runs is crates/bazhen-xtask/src/check_pr.rs's to say, from the selection `affected` prints.
.PHONY: check-pr
check-pr: ## The gates CI would run for this branch's change, less those needing a sandbox: ARGS="--base <ref>" for a stacked branch
	exec scripts/xtask.sh xtask check-pr $(value ARGS)

# check less test-rust, in the halves CI runs as steps of their own: CI runs test-rust-all in its
# place, the same nextest run with the ignored tests too. crates/bazhen-standards/src/make.rs
# (CHECK_HALVES) holds the three to check's steps.
.PHONY: check-ts
check-ts: ## check's standards, schema, TypeScript and formatting gates, and its vitest suites
	$(MAKE) standards
	$(MAKE) tokens-check
	$(MAKE) schema-check
	$(MAKE) lint
	$(MAKE) format-check
	$(MAKE) typecheck
	$(MAKE) test
	$(MAKE) test-medium
	$(MAKE) test-bench

.PHONY: check-rust
check-rust: ## check's Rust gates but its tests: clippy, cargo-deny and the Rust schema
	$(MAKE) rust-schema-check
	$(MAKE) lint-rust
	$(MAKE) deny

.PHONY: standards
standards:
	$(MAKE) install
	exec node --disable-warning=ExperimentalWarning scripts/check-standards.ts $(value ARGS)
	exec scripts/xtask.sh standards $(value ARGS)

.PHONY: tokens-check
tokens-check:
	$(MAKE) install
	exec node scripts/tokens.ts --check $(value ARGS)

.PHONY: tokens
tokens: ## Write each colour's hex in design/tokens/, and the web's stylesheet and colours from it
	exec node scripts/tokens.ts $(value ARGS)

.PHONY: schema-check
schema-check:
	$(MAKE) install
	exec node scripts/protocol-schema.ts --check $(value ARGS)

# The Rust protocol's published schema, the list of its files and the web's zod first, then the fixtures.
.PHONY: schema
schema: ## Regenerate the protocol's schema and fixtures
	$(MAKE) rust-schema
	exec node scripts/protocol-schema.ts $(value ARGS)

.PHONY: rust-schema
rust-schema:
	exec scripts/xtask.sh xtask schema $(value ARGS)

.PHONY: rust-schema-check
rust-schema-check: ## Check the published schema and generated protocol are current; writes target/protocol-shadow
	exec scripts/xtask.sh xtask schema --check $(value ARGS)

# For CI: on a pull request, ARGS="--event pull_request --base origin/<base branch>".
.PHONY: affected
affected: ## Print which test jobs a change can affect, as GitHub Actions outputs
	exec scripts/xtask.sh xtask affected $(value ARGS)

# For CI's checks that stand for a job select may skip: ARGS="--job=<result> --select=<result>
# --runs=<select's output for the job>".
.PHONY: job-passed
job-passed: ## Pass when a CI job passed, or was skipped by a select that said it needn't run
	exec scripts/xtask.sh xtask job-passed $(value ARGS)

.PHONY: dev
dev: ## The daemon and the web app's dev server, until Ctrl-C
	$(MAKE) -j2 daemon-dev web-app-dev

.PHONY: bazhen
bazhen: ## The CLI, built first: ARGS='<noun> <verb>'
	$(MAKE) build-cli
	$(MAKE) build-daemon
	$(MAKE) build-holder-release
	exec target/release/bazhen $(value ARGS)

.PHONY: install
install: ## The dependencies the lockfile records, and the git hooks
	exec pnpm install --frozen-lockfile $(value ARGS)

.PHONY: build
build: ## The hook, daemon, CLI, holder, types and web client, the dependencies installed first
	$(MAKE) install
	$(MAKE) build-hook
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	$(MAKE) typecheck
	$(MAKE) web-build

.PHONY: typecheck
typecheck: ## Type-check sources, tests and scripts
	$(MAKE) install
	exec node_modules/.bin/tsc -b $(value ARGS)

.PHONY: lint
lint: ## oxlint, type-aware, its generated config and icons checked first
	$(MAKE) install
	$(MAKE) lint-config-check
	$(MAKE) icons-check
	exec node_modules/.bin/oxlint --type-aware --deny-warnings --report-unused-disable-directives-severity=error $(value ARGS)

.PHONY: lint-config-check
lint-config-check:
	exec node scripts/lint-config.ts --check $(value ARGS)

.PHONY: lint-config
lint-config: ## Regenerate .oxlintrc.json
	exec node scripts/lint-config.ts $(value ARGS)

.PHONY: icons-check
icons-check:
	exec node scripts/icons.ts --check $(value ARGS)

.PHONY: icons
icons: ## Regenerate the web's icons from design/icons
	exec node scripts/icons.ts $(value ARGS)

.PHONY: icons-verify
icons-verify: ## Check design/icons against the pinned Lucide release (needs the network)
	exec node scripts/icons.ts --verify $(value ARGS)

.PHONY: lint-shell
lint-shell: ## shellcheck over every tracked shell script
	exec scripts/lint-shell.sh $(value ARGS)

.PHONY: format
format: ## Format everything, Rust included
	$(MAKE) format-rust
	exec node_modules/.bin/oxfmt $(value ARGS)

.PHONY: format-rust
format-rust:
	exec cargo fmt --all $(value ARGS)

.PHONY: format-check
format-check: ## Check the formatting, Rust included
	$(MAKE) install
	$(MAKE) gate-fmt
	exec node_modules/.bin/oxfmt --check $(value ARGS)

.PHONY: gate-fmt
gate-fmt:
	exec scripts/xtask.sh xtask gate fmt $(value ARGS)

.PHONY: lint-rust
lint-rust: ## clippy's gate over the workspace and each crate alone
	exec scripts/xtask.sh capped --memory 4G --time 30m -- scripts/xtask.sh xtask gate lint $(value ARGS)

.PHONY: deny
deny: ## cargo-deny's gate, and every fuzz crate's Cargo.lock current
	exec scripts/xtask.sh xtask gate deny $(value ARGS)

.PHONY: fuzz-build
fuzz-build: ## Build the fuzz targets of the crates named, as Fuzz builds them: ARGS="--crates <crate,…|all>"
	exec scripts/xtask.sh capped --memory 4G --time 30m -- scripts/xtask.sh xtask fuzz-build $(value ARGS)

.PHONY: test-rust
test-rust: ## The Rust tests, less those that signal processes
	$(MAKE) install
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test $(value ARGS)

.PHONY: test-rust-all
test-rust-all: ## The Rust tests, those that signal processes too: a sandbox only
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test-all $(value ARGS)

# For CI's small Macs, before test-rust-all, which then finds all of it built.
.PHONY: build-rust-tests
build-rust-tests: ## Builds the Rust tests, the daemon's last and alone, so that the build stays small
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/build-rust-tests.sh $(value ARGS)

.PHONY: coverage-rust
coverage-rust: ## Which code the Rust tests run, less those that signal processes, in target/coverage/rust: on demand, no gate
	$(MAKE) install
	exec scripts/xtask.sh capped --memory 6G --time 60m -- scripts/xtask.sh xtask gate coverage $(value ARGS)

.PHONY: test-capped-namespace
test-capped-namespace: ## capped in PID namespaces of its own: CI's Linux runner only
	exec scripts/xtask.sh capped --memory 6G --time 10m -- scripts/xtask.sh xtask gate test-namespace $(value ARGS)

.PHONY: test
test: ## The small tests
	$(MAKE) install
	exec scripts/xtask.sh capped --memory 4G --time 10m -- node_modules/.bin/vitest run --project unit $(value ARGS)

.PHONY: test-medium
test-medium: ## The medium tests, their binaries built first
	$(MAKE) install
	$(MAKE) build-hook
	$(MAKE) build-engine
	$(MAKE) rust-schema-check
	exec scripts/xtask.sh capped --memory 8G --time 20m -- node_modules/.bin/vitest run --project medium $(value ARGS)

.PHONY: coverage-ts
coverage-ts: ## Which lines the small and medium tests run, in coverage/ts: on demand, no gate
	$(MAKE) build-hook
	$(MAKE) build-engine
	$(MAKE) rust-schema-check
	exec scripts/xtask.sh capped --memory 8G --time 30m -- node_modules/.bin/vitest run --project unit --project medium --coverage.enabled $(value ARGS)

.PHONY: test-bench
test-bench: ## The benchmarks' tests
	$(MAKE) build-hook
	$(MAKE) build-cli
	exec scripts/xtask.sh capped --memory 4G --time 10m -- scripts/xtask.sh bench-hook --check $(value ARGS)

.PHONY: test-file
test-file: ## vitest on the files and filters in ARGS
	exec scripts/xtask.sh capped --memory 8G --time 20m -- node_modules/.bin/vitest run $(value ARGS)

.PHONY: test-holder
test-holder: ## The holder's Rust tests and the stand-in daemon's chaos tests: a sandbox only
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test-holder $(value ARGS)

.PHONY: test-containment
test-containment: ## Holders and capped in real systemd scopes: CI's containment job only
	exec scripts/xtask.sh capped --memory 6G --time 20m -- scripts/xtask.sh xtask gate test-containment $(value ARGS)

# CI's api job runs this, and so does test-real's api suite: the shell-integration tests run after
# a red make dev suite all the same, as they test something else.
.PHONY: test-api
test-api: ## CI's api job: make dev's suite, the shell-integration tests and opencode's, red if any is, no ARGS: a sandbox only
	exec scripts/check.sh test-make-dev test-shell-integration test-opencode -- $(value ARGS)

# make dev's suite: the daemon's make_dev tests, which run the release daemon built here first.
# nextest's make-dev profile runs them, and every other profile leaves them out.
.PHONY: test-make-dev
test-make-dev: ## make dev's suite: a sandbox only
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	exec scripts/xtask.sh capped --memory 6G --time 20m -- scripts/xtask.sh xtask gate test-make-dev $(value ARGS)

.PHONY: test-shell-integration
test-shell-integration: ## The daemon's shell-integration tests, of its api tests: a sandbox only
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test-all shell_integration $(value ARGS)

# The opencode that test-opencode runs, pinned by a lockfile of its own outside the workspace, so no
# other job downloads its 130 MB, nor finds it in the pnpm store that CI's jobs share: its store is in
# its own folder. test-real's image holds it already, and has no network to fetch it.
.PHONY: opencode-program
opencode-program:
	cd crates/bazhen/tests/opencode && exec pnpm install --ignore-workspace --ignore-scripts --frozen-lockfile --store-dir node_modules/.store $(value ARGS)

# nextest's opencode profile runs them, and every other profile leaves them out.
.PHONY: test-opencode
test-opencode: ## The tests of the real opencode, on a fake model: a sandbox only
	$(MAKE) opencode-program
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test-opencode $(value ARGS)

.PHONY: test-soak
test-soak: ## A clean smoke soak that must pass and a faulty one that must fail: a sandbox only
	$(MAKE) build-hook
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	$(MAKE) build-soak
	exec scripts/xtask.sh capped --memory 8G --time 60m -- target/release/bazhen-soak smoke $(value ARGS)

# Its builds end before the agents start, so the two don't share a memory peak.
.PHONY: test-fleet
test-fleet: ## 25 agents that message each other across a daemon killed with -9: a sandbox only
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	exec scripts/xtask.sh capped --memory 10G --time 30m -- scripts/xtask.sh xtask gate test-fleet $(value ARGS)

# What a suite on two computers runs under: `tests/computers/other.sh <user> <command>`, as root,
# makes the other computer and gives the command its two variables. Its Bazhen is these builds.
.PHONY: other-programs
other-programs:
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	exec tests/computers/programs.sh $(value ARGS)

# ARGS reach both of its suites, so they suit neither: with ARGS, run the one they are for.
.PHONY: test-computers
test-computers: ## Another computer's Bazhen over ssh, in tests/computers/other.sh: a sandbox only
	$(MAKE) other-programs
	$(MAKE) test-line
	exec scripts/xtask.sh capped --memory 6G --time 30m -- scripts/xtask.sh xtask gate test-computers $(value ARGS)

.PHONY: test-line
test-line: ## The desktop app's line to that computer, over ssh: a sandbox only, under tests/computers/other.sh
	exec scripts/xtask.sh capped --memory 4G --time 15m -- node_modules/.bin/vitest run --config tests/computers/vitest.config.ts $(value ARGS)

# What tests/page/owned-by-root.sh puts in place for test-page, and test-desktop in the app.
.PHONY: page-programs
page-programs:
	$(MAKE) build-daemon-packed
	$(MAKE) build-holder-release

# On the release builds, and in the folder of root's, that tests/page/owned-by-root.sh makes first.
.PHONY: test-page
test-page: ## The daemon that carries its page, under tests/page/owned-by-root.sh: a sandbox only
	exec scripts/xtask.sh capped --memory 6G --time 20m -- scripts/xtask.sh xtask gate test-page $(value ARGS)

.PHONY: test-real
test-real: ## The sandbox suites in a throwaway container: ARGS='[suite...] [--base <ref>] [--test <name>,...] [-- <playwright args>]'
	exec scripts/xtask.sh capped --memory 16G --time 120m -- scripts/xtask.sh test-real $(value ARGS)

# CI builds the image's stages with the same build arguments a run would.
.PHONY: image-pins
image-pins: ## Print the build arguments of test-real's image, one NAME=VALUE a line
	exec scripts/xtask.sh capped --memory 2G --time 10m -- scripts/xtask.sh test-real --pins $(value ARGS)

# Their 120m is the budget CI's falsify-half job timeout is derived from (.github/workflows/ci.yml):
# change them together.
.PHONY: test-falsify
test-falsify: ## Judge the branch's new tests against its base, in a sandbox only: ARGS='--base <ref>'
	exec scripts/xtask.sh capped --memory 8G --time 120m --memory-kills-counted -- scripts/xtask.sh falsify $(value ARGS)

.PHONY: test-falsify-base
test-falsify-base: ## Judge a branch that changes falsify with the base's falsify: a sandbox only
	exec scripts/xtask.sh capped --memory 8G --time 120m --memory-kills-counted -- scripts/xtask.sh falsify --by-base $(value ARGS)

# For CI's falsify shards, which install what only falsify's Rust half runs when this says rust=true.
.PHONY: falsify-judges-rust
falsify-judges-rust: ## Print rust=true or rust=false: whether falsify would judge the branch's Rust. ARGS='--base <ref>'
	exec scripts/xtask.sh capped --memory 2G --time 10m -- scripts/xtask.sh falsify judges-rust $(value ARGS)

.PHONY: falsify-records
falsify-records: ## Check the branch's recorded guards and controls, running no test: ARGS='--base <ref>'
	exec scripts/xtask.sh capped --memory 2G --time 10m -- scripts/xtask.sh falsify records $(value ARGS)

.PHONY: test-mutants-holder
test-mutants-holder: ## Sweep the holder's mutants: ARGS='--group <g> [--shard k/n] [--only <regex>]', a sandbox only
	exec scripts/xtask.sh capped --memory 12G --time 115m --memory-kills-counted -- scripts/xtask.sh holder-mutants $(value ARGS)

.PHONY: check-mutants-holder
check-mutants-holder: ## List the holder's mutants and check the classified equivalents still hold
	exec scripts/xtask.sh capped --memory 4G --time 10m -- scripts/xtask.sh holder-mutants --check $(value ARGS)

.PHONY: soak
soak: ## The holder soak: ARGS='[--profile p] [--hours n] [--out dir]', a disposable host only
	$(MAKE) build-hook
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	$(MAKE) build-soak
	exec target/release/bazhen-soak run $(value ARGS)

.PHONY: soak-vm
soak-vm: ## The soak on a libvirt VM: ARGS='<command>', ARGS=help lists them
	exec scripts/soak-vm.sh $(value ARGS)

.PHONY: bench-engine
bench-engine: ## Replay recorded output through the holder's engine
	$(MAKE) build-engine
	exec scripts/xtask.sh capped --memory 4G --time 10m -- scripts/xtask.sh bench-engine $(value ARGS)

.PHONY: bench-hook
bench-hook: ## Time the hook client: ARGS='[client]'
	$(MAKE) build-hook
	$(MAKE) build-cli
	exec scripts/xtask.sh capped --memory 4G --time 10m -- scripts/xtask.sh bench-hook $(value ARGS)

.PHONY: capped
capped: ## Any command under a memory and time cap: ARGS='<command>'
	exec scripts/xtask.sh capped --memory 8G --time 120m -- $(value ARGS)

.PHONY: build-cli
build-cli: ## The CLI's release build
	exec cargo build --release --quiet --locked -p bazhen $(value ARGS)

# The hook client beside it, which the daemon installs for agents and shells to run.
.PHONY: build-daemon
build-daemon: ## The Rust daemon's release build
	exec scripts/xtask.sh capped --memory 6G --time 30m -- cargo build --release --quiet --locked -p bazhen-daemon-bin -p bazhen-hook $(value ARGS)

# The daemon as it is installed, its page in its own program: the web build, once it has passed the
# kill check (scripts/page-check.ts). It takes the place of build-daemon's until that runs again.
# The CLI is built with it, as both say the commit they were built from. No other build says it: each
# commit would link them again, which takes most of a minute.
.PHONY: build-daemon-packed
build-daemon-packed: ## The Rust daemon's release build with the web app in it, checked first, and the CLI
	$(MAKE) web-build
	exec scripts/build-daemon-packed.sh $(value ARGS)

.PHONY: release-version
release-version: ## Write Bazhen's version everywhere it stands: VERSION=0.2.0, 0.2.0-beta.1 or 0.2.1-dev
	exec node scripts/release-version.ts "$(VERSION)"

# What people, Homebrew, npm and Cargo install from. Its programs take minutes to build, so only a
# release makes one. For Linux it is built on Ubuntu 22.04.
.PHONY: release-archive
release-archive: ## A release's four programs and their licences in one archive, for the system this runs on
	$(MAKE) web-build
	exec scripts/release-archive.sh $(value ARGS)

.PHONY: test-archive
test-archive: ## Tries a release's archive in containers of two Linux systems: ARGS=<archive>
	exec tests/archive/in-containers.sh $(value ARGS)

# Out of what release-archive made, which has to be there. For Linux on Ubuntu 22.04, as that one.
.PHONY: desktop-files
desktop-files: ## The desktop app as the files people download, with the release archive's programs in it
	$(MAKE) desktop-program
	$(MAKE) build-desktop
	exec node scripts/desktop-files.ts $(value ARGS)

.PHONY: desktop-files-on-jammy
desktop-files-on-jammy: ## Both of those, from what is committed, in a container of Ubuntu 22.04
	exec tests/packed/build-on-jammy.sh $(value ARGS)

.PHONY: test-desktop-files
test-desktop-files: ## Tries such a file on a throwaway host: ARGS="<image, deb or refused> <file>"
	exec tests/packed/try.sh $(value ARGS)

# The browser suite's process work: its sandbox gate, its servers' start, and its teardown.
.PHONY: build-testkit
build-testkit: ## The test kit's release build
	exec cargo build --release --quiet --locked -p bazhen-testkit $(value ARGS)

.PHONY: build-engine
build-engine: ## The holder engine's release build
	exec cargo build --release --quiet --locked -p bazhen-holder-engine $(value ARGS)

.PHONY: build-hook
build-hook: ## The hook client's release build
	exec cargo build --release --quiet --locked -p bazhen-hook $(value ARGS)

.PHONY: build-holder
build-holder: ## The holder's, its engine's and the chaos tests' stand-in daemon's debug builds
	exec cargo build --quiet --locked -p bazhen-holder -p bazhen-holder-engine -p bazhen-stand-in-daemon $(value ARGS)

.PHONY: build-holder-release
build-holder-release: ## The holder's release build, which unwinds on a panic
	exec cargo build --profile release-holder --quiet --locked -p bazhen-holder $(value ARGS)

.PHONY: build-soak
build-soak: ## The soak's release build: its driver, worker and judge
	exec cargo build --release --quiet --locked -p bazhen-soak $(value ARGS)

.PHONY: build-bins
build-bins: ## Every binary's debug build
	exec cargo build --quiet --locked $(value ARGS)

.PHONY: font-terminal
font-terminal: ## Regenerate the web terminal's bundled font
	exec node scripts/terminal-font.ts $(value ARGS)

.PHONY: fonts
fonts: ## Write design/fonts from the releases their font.json pins (needs the network)
	exec node scripts/fonts.ts $(value ARGS)

.PHONY: fonts-verify
fonts-verify: ## Check design/fonts against the pinned releases (needs the network)
	exec node scripts/fonts.ts --verify $(value ARGS)

# The daemon's release build, in the foreground, finding its holder, hook and web build from where
# it is. A change is picked up by running it again. It admits the pages of BAZHEN_WEB_PORT (6227),
# where web-app-dev serves the web app, and of no other dev server.
.PHONY: daemon-dev
daemon-dev: ## The daemon, in the foreground until Ctrl-C
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	exec env BAZHEN_WEB_PORT=$${BAZHEN_WEB_PORT:-6227} target/release/bazhen-daemon $(value ARGS) < /dev/null

# The daemon serves a build no one but its owner may write, whatever the umask made it.
.PHONY: web-build
web-build: ## The web app's build, in apps/web/dist
	cd apps/web && exec node_modules/.bin/vite build $(value ARGS)
	exec chmod -R g-w,o-w apps/web/dist

.PHONY: web-preview
web-preview: ## Serve the web app's build
	cd apps/web && exec node_modules/.bin/vite preview $(value ARGS)

# On BAZHEN_WEB_PORT (6227), whose pages daemon-dev's daemon admits. On no terminal's input: vite
# would read keys from it, as shortcuts that stop or restart the server.
.PHONY: web-app-dev
web-app-dev: ## The web app's dev server
	cd apps/web && exec node_modules/.bin/vite $(value ARGS) < /dev/null

# The gallery's own build, kept out of apps/web/dist: the app's build is for the daemon to serve to
# other machines, and a dev page must not ship in it.
.PHONY: gallery-build
gallery-build: ## The gallery's build, in apps/web/dist-gallery
	cd apps/web && exec node_modules/.bin/vite build --mode gallery $(value ARGS)

# On BAZHEN_GALLERY_PORT (6228), on loopback only. On no terminal's input, as web-app-dev is.
.PHONY: gallery-preview
gallery-preview: ## Build the gallery, then serve it on 127.0.0.1 (default port 6228)
	$(MAKE) gallery-build
	cd apps/web && exec node_modules/.bin/vite preview --mode gallery $(value ARGS) < /dev/null

# The browser suite, run in its folder, where playwright.config.ts is.
.PHONY: test-e2e
test-e2e: ## The browser suite: a sandbox only
	$(MAKE) build-hook
	$(MAKE) build-daemon
	$(MAKE) build-cli
	$(MAKE) build-holder-release
	$(MAKE) build-testkit
	cd tests/e2e && exec ../../scripts/xtask.sh capped --memory 10G --time 30m -- node_modules/.bin/playwright test $(value ARGS)

# Electron's npm package holds no program. Its own script downloads the one the package's checksums
# name, unless it is there already.
.PHONY: desktop-program
desktop-program: ## Download the Electron program apps/electron runs on
	cd apps/electron && exec node node_modules/electron/install.js $(value ARGS)

.PHONY: build-desktop
build-desktop: ## Build the desktop window, apps/electron
	exec node_modules/.bin/tsc -b apps/electron $(value ARGS)

.PHONY: desktop-app
desktop-app: ## Install the desktop window as an app, for you alone, on Linux or a Mac
	$(MAKE) desktop-program
	$(MAKE) build-desktop
	exec node apps/electron/dist/install/main.js install $(value ARGS)

.PHONY: desktop-app-remove
desktop-app-remove: ## Take that app away again
	$(MAKE) build-desktop
	exec node apps/electron/dist/install/main.js remove $(value ARGS)

# Its windows open on an X server and a Wayland compositor that playwright.config.ts starts. Some of
# its tests have the app set up a Bazhen with its page in it, which page-programs builds.
.PHONY: test-desktop
test-desktop: ## The desktop window's suite: a sandbox only
	$(MAKE) build-desktop
	$(MAKE) page-programs
	cd tests/desktop && exec ../../scripts/xtask.sh capped --memory 4G --time 15m -- node_modules/.bin/playwright test $(value ARGS)

# The gallery's stories, in the renderer their baselines were drawn in (tests/e2e/gallery.config.ts
# refuses any other), the gallery stage of tests/real/Dockerfile: the gallery rail builds it and
# runs test-gallery-in-renderer in it, through a plain docker on any host, as CI's gallery job does,
# and brings the run's report back beside the spec, in gallery-report. ARGS takes the rail's options,
# `--platform <os/arch>` (linux/amd64 on an Arm Mac) and `--image <image built from the stage>`,
# then `--` and Playwright's.
.PHONY: test-gallery
test-gallery: ## The gallery's stories in their renderer, which docker builds and runs on any host
	exec scripts/xtask.sh capped --memory 2G --time 120m -- scripts/xtask.sh gallery $(value ARGS)

.PHONY: gallery-baselines
gallery-baselines: ## Redraw the gallery's baselines in their renderer, into tests/e2e, on any Docker host
	exec scripts/xtask.sh capped --memory 2G --time 120m -- scripts/xtask.sh gallery --update $(value ARGS)

# What the rail, and test-real's gallery suite, run inside the renderer.
.PHONY: test-gallery-in-renderer
test-gallery-in-renderer: ## The gallery's stories where make runs: the renderer alone
	cd tests/e2e && exec ../../scripts/xtask.sh capped --memory 4G --time 15m -- node_modules/.bin/playwright test -c gallery.config.ts $(value ARGS)

