# The only place the real suites run besides CI: a Linux host that exists to be thrown away.
# Nothing of the host is mounted, so no signal or agent in here can reach the host's own
# processes. Built by `make test-real` (crates/bazhen-test-real), which passes the pins below from
# the repository.

# Each build is also given BZ_TEST_REAL_RUN, unique to the run, which names the run in the working
# containers a dying build leaves, so test-real can remove them. Don't declare it: a declared ARG
# is part of the cache key of every RUN after it, so every run would rebuild the image.
ARG NODE_VERSION
# rustup, not Debian's cargo, which is older and ignores rust-toolchain.toml; rustup installs the
# toolchain that file pins.
ARG RUSTUP_VERSION=1.27.1-3+b1

# The cargo tools falsify runs, at the versions crates/bazhen-xtask/rust-tools.json pins, built from source with
# their lockfiles. A stage of their own, so only a toolchain or version change rebuilds them.
FROM node:${NODE_VERSION}-trixie AS rust-tools
ARG RUSTUP_VERSION
ARG NEXTEST_VERSION
ARG CARGO_MUTANTS_VERSION
RUN apt-get update \
  && apt-get install -y --no-install-recommends "rustup=${RUSTUP_VERSION}" \
  && rm -rf /var/lib/apt/lists/*
COPY rust-toolchain.toml /tmp/rust-tools/
RUN cd /tmp/rust-tools \
  && rustup show \
  && cargo install --locked --root /rust-tools \
    "cargo-nextest@${NEXTEST_VERSION}" "cargo-mutants@${CARGO_MUTANTS_VERSION}"

FROM node:${NODE_VERSION}-trixie

ARG PNPM_VERSION
ARG PLAYWRIGHT_VERSION
# What the shell-terminal suite runs in a shell, pinned. Debian drops a package's old
# version from trixie when it ships a new one, a security update included, and apt then fails the
# build: refresh a pin from `apt-cache madison <package>` in a node:<NODE_VERSION>-trixie container.
ARG NEOVIM_VERSION=0.10.4-8+deb13u1
ARG LESS_VERSION=668-1
ARG MAN_DB_VERSION=2.13.1-1
ARG HTOP_VERSION=3.4.1-5
ARG RUSTUP_VERSION
# fish 4 draws its prompts after it leaves canonical mode, unlike 3.x, which the shell-integration
# suite's slow-prompt case is there for.
ARG FISH_VERSION=4.0.2-1
# ss, which the soak names the process at the other end of the daemon's sockets with.
ARG IPROUTE2_VERSION=6.15.0-1
# A UTF-8 locale, as CI runners and login sessions set.
ENV HUSKY=0 CI=1 LANG=C.UTF-8

# fish and zsh are login shells agents.shell = "login" is tested against; neovim, less, man-db and
# htop are what the shell-terminal suite runs in a shell, as a person would.
# man-db would rebuild its index on install, which nothing here reads.
RUN echo "man-db man-db/auto-update boolean false" | debconf-set-selections \
  && apt-get update \
  && apt-get install -y --no-install-recommends "fish=${FISH_VERSION}" zsh \
    "neovim=${NEOVIM_VERSION}" "less=${LESS_VERSION}" "man-db=${MAN_DB_VERSION}" \
    "htop=${HTOP_VERSION}" "rustup=${RUSTUP_VERSION}" "iproute2=${IPROUTE2_VERSION}" \
  && npx -y "playwright@${PLAYWRIGHT_VERSION}" install-deps chromium \
  && rm -rf /var/lib/apt/lists/* \
  && npm install -g "pnpm@${PNPM_VERSION}" \
  && touch /etc/bazhen-disposable-host

# Onto the PATH every user and suite has, where a cargo install as root would not be.
COPY --from=rust-tools /rust-tools/bin/cargo-nextest /rust-tools/bin/cargo-mutants /usr/local/bin/

USER node
WORKDIR /home/node/bazhen

RUN npx -y "playwright@${PLAYWRIGHT_VERSION}" install chromium

# The store from the lockfile alone, so a source change reuses it.
COPY --chown=node pnpm-lock.yaml pnpm-workspace.yaml .npmrc ./
RUN pnpm fetch

# The suites build the hook client (crates/bazhen-hook) with cargo, in containers with no network,
# so the pinned toolchain is installed here, and the crates fetched, before the rest of the tree,
# which changes on every run. rustup keeps the toolchain in ~/.rustup, where it looks by default:
# the suites start processes with only an allowlisted environment, which has no RUSTUP_HOME.
COPY --chown=node rust-toolchain.toml ./
RUN rustup show && cargo --version
COPY --chown=node Cargo.toml Cargo.lock ./
COPY --chown=node crates crates
RUN cargo fetch --locked
COPY --chown=node . .
RUN pnpm install --offline --frozen-lockfile
# Each suite's container runs its Makefile target with the image's own GNU Make, which the node
# image carries; the build proves it does.
RUN make --version > /dev/null
# Every suite's make target runs under capped. Each call of the rail cleans capped's own crates and
# builds them again; built here, through its usage path, which starts nothing, the image holds what
# they build on, so a suite's call builds only those. Its usage line, and any error cargo gives,
# go to the build's log.
RUN scripts/xtask.sh capped > /dev/null; test -x target/xtask/debug/bazhen-capped
# Falsify lists the Rust tests at the merge base, and judges a branch that changes falsify with
# the base's falsify too: both need what the base's lockfiles name, which HEAD's may not. They
# are fetched from a throwaway worktree of the merge base, which falsify judges against, while the
# build still has a network.
ARG BASE_REF
RUN git worktree add --quiet --detach /tmp/base "$(git merge-base "${BASE_REF}" HEAD)" \
  && (cd /tmp/base && cargo fetch --locked && pnpm fetch) \
  && git worktree remove --force /tmp/base
