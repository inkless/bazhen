# The only place the real suites run besides CI: a Linux host that exists to be thrown away.
# Nothing of the host is mounted, so no signal or agent in here can reach the host's own
# processes. Built by `make test-real` (crates/bazhen-test-real), which passes the pins below from
# the repository.

# Each build is also given BZ_TEST_REAL_RUN, unique to the run, which names the run in the working
# containers a dying build leaves, so test-real can remove them. Don't declare it: a declared ARG
# is part of the cache key of every RUN after it, so every run would rebuild the image.
# node:<.nvmrc>-trixie by its index digest, from tests/real/node-image.
ARG NODE_IMAGE
# rustup, not Debian's cargo, which is older and ignores rust-toolchain.toml; rustup installs the
# toolchain that file pins.
ARG RUSTUP_VERSION=1.27.1-3+b1

# The node image, with every later apt call reading the Debian archive as it stood at one moment,
# from snapshot.debian.org alone, rather than trixie on the day a layer is built, so the libraries
# and fonts Chromium draws with can't change under the gallery's baselines. The moment is a
# literal, not a build argument, so no caller can move it. A snapshot's Release files expire within
# days, so their expiry isn't checked; their signatures still are. By design the image gets no
# security update until the moment moves: it is a test image, and its suites run with no network.
# An index that can't be fetched fails the build rather than leaving apt on the ones it could.
#
# Move the moment in one change with the baselines `make gallery-baselines` redraws, and with the
# node image's digest (tests/real/node-image) when that moves too. The build refuses a moment
# earlier than the one the node image's Debian was made from, which its debian.sources records.
FROM ${NODE_IMAGE} AS debian
RUN snapshot=20261214T000000Z \
  && sources=/etc/apt/sources.list.d/debian.sources \
  && keyring=/usr/share/keyrings/debian-archive-keyring.pgp \
  && base=$(sed -n \
    's|^# http://snapshot\.debian\.org/archive/debian/\([0-9]\{8\}T[0-9]\{6\}Z\)$|\1|p' \
    "$sources") \
  && if [ -z "$base" ]; then \
    echo "$sources has no '# http://snapshot.debian.org/archive/debian/<YYYYMMDDTHHMMSSZ>'" \
      "line naming the snapshot the node image's Debian was made from, so the snapshot here" \
      "can't be checked against it" >&2; \
    exit 1; fi \
  && if ! printf '%s\n' "$base" "$snapshot" | sort -C; then \
    echo "the Debian snapshot $snapshot is earlier than the node image's, $base:" \
      "move it to $base or later" >&2; \
    exit 1; fi \
  && printf '%s\n' \
    'Types: deb' \
    "URIs: https://snapshot.debian.org/archive/debian/$snapshot" \
    'Suites: trixie trixie-updates' \
    'Components: main' \
    "Signed-By: $keyring" \
    '' \
    'Types: deb' \
    "URIs: https://snapshot.debian.org/archive/debian-security/$snapshot" \
    'Suites: trixie-security' \
    'Components: main' \
    "Signed-By: $keyring" \
    > "$sources" \
  && printf '%s\n' \
    'Acquire::Check-Valid-Until "false";' \
    'Acquire::Retries "5";' \
    'APT::Update::Error-Mode "any";' \
    > /etc/apt/apt.conf.d/50snapshot

# Playwright's Chromium and the libraries and fonts it draws with: the one renderer the gallery's
# screenshot baselines are made and compared in, by test-real's image, built on it, and by CI's
# gallery job, which builds the gallery stage below. The marker is how the gallery's config knows
# it runs here.
FROM debian AS browser
ARG PLAYWRIGHT_VERSION
ENV LANG=C.UTF-8
RUN apt-get update \
  && npx -y "playwright@${PLAYWRIGHT_VERSION}" install-deps chromium \
  && rm -rf /var/lib/apt/lists/* \
  && touch /etc/bazhen-gallery-renderer
USER node
RUN npx -y "playwright@${PLAYWRIGHT_VERSION}" install chromium
USER root

# The cargo tools falsify runs, at the versions crates/bazhen-xtask/rust-tools.json pins, built from source with
# their lockfiles. A stage of their own, so only a toolchain or version change rebuilds them.
FROM debian AS rust-tools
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

# fish 3.x, side by side with the final stage's fish 4: the version of Ubuntu 24.04's fish, which
# CI's api job runs the shell-integration tests on, so `make test-real ARGS='api --fish 3'` can
# repeat a failure only that fish has (crates/bazhen-test-real names the prefix). Debian has no 3.x
# since bookworm, so it is built from its release tarball, checked against the digest below before
# it is extracted: a different file fails the build. A stage of its own, so only a version change
# rebuilds it, which takes a minute or two. The binary links the system's libpcre2-32, which the
# final stage installs for it.
FROM debian AS fish3
ARG FISH3_VERSION=3.7.0
ARG FISH3_SHA256=df1b7378b714f0690b285ed9e4e58afe270ac98dbc9ca5839589c1afcca33ab1
RUN apt-get update \
  && apt-get install -y --no-install-recommends cmake g++ make libncurses-dev \
  && rm -rf /var/lib/apt/lists/*
RUN cd /tmp \
  && curl --fail --silent --show-error --location --retry 5 --output fish.tar.xz \
    "https://github.com/fish-shell/fish-shell/releases/download/${FISH3_VERSION}/fish-${FISH3_VERSION}.tar.xz" \
  && echo "${FISH3_SHA256}  fish.tar.xz" | sha256sum --check --strict - \
  && tar -xf fish.tar.xz \
  && cmake -S "fish-${FISH3_VERSION}" -B build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="/opt/fish-3" -DWITH_GETTEXT=OFF \
  && cmake --build build --parallel \
  && cmake --install build \
  && /opt/fish-3/bin/fish --version \
  && rm -rf /tmp/fish.tar.xz /tmp/build "/tmp/fish-${FISH3_VERSION}"

# What the gallery rail, on CI and on any host, runs `make test-gallery-in-renderer` in: the
# renderer, the repository's packages, and the toolchain capped, which every test target runs under,
# is built with; none of the suites' tools. Its layers are in the order test-real's are, so a source
# change rebuilds only the last.
FROM browser AS gallery
ARG PNPM_VERSION
ARG RUSTUP_VERSION
ENV HUSKY=0 CI=1
RUN apt-get update \
  && apt-get install -y --no-install-recommends "rustup=${RUSTUP_VERSION}" \
  && rm -rf /var/lib/apt/lists/* \
  && npm install -g "pnpm@${PNPM_VERSION}"
USER node
WORKDIR /home/node/bazhen
COPY --chown=node pnpm-lock.yaml pnpm-workspace.yaml .npmrc ./
RUN pnpm fetch
COPY --chown=node rust-toolchain.toml ./
RUN rustup show && cargo --version
COPY --chown=node Cargo.toml Cargo.lock ./
COPY --chown=node crates crates
RUN cargo fetch --locked
COPY --chown=node . .
RUN pnpm install --offline --frozen-lockfile
RUN scripts/xtask.sh capped > /dev/null; test -x target/xtask/debug/bazhen-capped

# What test-real's desktop suite runs in: Electron's libraries, an X server and a Wayland compositor
# that draw to no screen, and the packages. A stage of its own, so the other suites' image carries
# none of it. Electron's npm package holds no program: its install.js downloads the one its
# checksums name.
FROM debian AS desktop
ARG PNPM_VERSION
ARG RUSTUP_VERSION
ENV HUSKY=0 CI=1 LANG=C.UTF-8
RUN apt-get update \
  && apt-get install -y --no-install-recommends "rustup=${RUSTUP_VERSION}" \
    fonts-liberation libasound2t64 libgbm1 libgtk-3-0t64 libnss3 libxss1 libxtst6 sway xvfb \
  && rm -rf /var/lib/apt/lists/* \
  && npm install -g "pnpm@${PNPM_VERSION}" \
  && touch /etc/bazhen-disposable-host \
  && install -d -o node -g node -m 700 /run/user/1000
ENV XDG_RUNTIME_DIR=/run/user/1000
USER node
WORKDIR /home/node/bazhen
COPY --chown=node pnpm-lock.yaml pnpm-workspace.yaml .npmrc ./
RUN pnpm fetch
# The program, from the window's package alone, so a source change doesn't download it again.
COPY --chown=node package.json ./
COPY --chown=node apps/electron/package.json apps/electron/
RUN pnpm install --offline --frozen-lockfile --ignore-scripts --filter @bazhen/electron \
  && node apps/electron/node_modules/electron/install.js
COPY --chown=node rust-toolchain.toml ./
RUN rustup show && cargo --version
COPY --chown=node Cargo.toml Cargo.lock ./
COPY --chown=node crates crates
RUN cargo fetch --locked
COPY --chown=node . .
RUN pnpm install --offline --frozen-lockfile
RUN make desktop-program
RUN scripts/xtask.sh capped > /dev/null; test -x target/xtask/debug/bazhen-capped

# test-real's image, the last stage, so a build that names no target builds it.
FROM browser

ARG PNPM_VERSION
# What the shell-terminal suite runs in a shell, pinned: versions the debian stage's snapshot
# holds. When the snapshot moves past one, apt fails the build: refresh the pin from
# `apt-cache madison <package>` in a container of the debian stage.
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
# What the example plugin jira-links reads JSON with, which its tests run.
ARG JQ_VERSION=1.7.1-6+deb13u4
# The two computers' suite (tests/computers/other.sh): the other computer's sshd, and what moves
# its daemon's clock.
ARG OPENSSH_VERSION=1:10.0p1-7+deb13u4
ARG FAKETIME_VERSION=0.9.10+2024-06-05+gba9ed5b2-0.6
# A UTF-8 locale, as CI runners and login sessions set.
ENV HUSKY=0 CI=1 LANG=C.UTF-8

# fish and zsh are login shells agents.shell = "login" is tested against, libpcre2-32-0 the library
# of the fish 3 below; neovim, less, man-db and htop are what the shell-terminal suite runs in a
# shell, as a person would.
# man-db would rebuild its index on install, which nothing here reads.
RUN echo "man-db man-db/auto-update boolean false" | debconf-set-selections \
  && apt-get update \
  && apt-get install -y --no-install-recommends "fish=${FISH_VERSION}" zsh libpcre2-32-0 \
    "neovim=${NEOVIM_VERSION}" "less=${LESS_VERSION}" "man-db=${MAN_DB_VERSION}" \
    "htop=${HTOP_VERSION}" "rustup=${RUSTUP_VERSION}" "iproute2=${IPROUTE2_VERSION}" "jq=${JQ_VERSION}" \
    "openssh-client=${OPENSSH_VERSION}" "openssh-server=${OPENSSH_VERSION}" \
    "libfaketime=${FAKETIME_VERSION}" \
  && rm -rf /var/lib/apt/lists/* \
  && npm install -g "pnpm@${PNPM_VERSION}" \
  && touch /etc/bazhen-disposable-host

# fish 3, which `ARGS='api --fish 3'` puts first on the PATH; fish stays the one above.
COPY --from=fish3 /opt/fish-3 /opt/fish-3
RUN /opt/fish-3/bin/fish --version \
  && fish --version | grep -q '^fish, version 4\.'

# Onto the PATH every user and suite has, where a cargo install as root would not be.
COPY --from=rust-tools /rust-tools/bin/cargo-nextest /rust-tools/bin/cargo-mutants /usr/local/bin/

USER node
WORKDIR /home/node/bazhen

# The store from the lockfile alone, so a source change reuses it.
COPY --chown=node pnpm-lock.yaml pnpm-workspace.yaml .npmrc ./
RUN pnpm fetch

# The opencode that make test-opencode runs, from a lockfile of its own, by the command its make
# target runs, which then finds it here: a source change doesn't download its 130 MB again.
COPY --chown=node crates/bazhen/tests/opencode/package.json \
  crates/bazhen/tests/opencode/pnpm-lock.yaml crates/bazhen/tests/opencode/
RUN cd crates/bazhen/tests/opencode \
  && pnpm install --ignore-workspace --ignore-scripts --frozen-lockfile \
    --store-dir node_modules/.store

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
