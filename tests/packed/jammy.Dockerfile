# Ubuntu 22.04 with what builds the desktop app's files, for a computer that runs another system: a
# release for Linux is built on the oldest it is for.
FROM docker.io/library/ubuntu:22.04
# The user's name is no word that a library's own paths may have: scripts/builder-traces.ts looks for it.
ARG NODE_VERSION
ARG PNPM_VERSION
ARG RUSTUP_VERSION=1.28.2
ENV HUSKY=0 CI=1 LANG=C.UTF-8
RUN apt-get update \
  && apt-get install -y --no-install-recommends build-essential ca-certificates curl file git xz-utils \
  && rm -rf /var/lib/apt/lists/* \
  && useradd --create-home bz-builds
RUN arch=$(uname -m | sed 's/x86_64/x64/; s/aarch64/arm64/') \
  && node=node-v$NODE_VERSION-linux-$arch.tar.xz \
  && cd /tmp \
  && curl -fsSLO "https://nodejs.org/dist/v$NODE_VERSION/$node" \
  && curl -fsSL "https://nodejs.org/dist/v$NODE_VERSION/SHASUMS256.txt" | grep " $node\$" | sha256sum -c \
  && tar -xJf "$node" -C /usr/local --strip-components=1 \
  && rm "$node" \
  && npm install -g "pnpm@$PNPM_VERSION"
USER bz-builds
RUN cd /tmp \
  && at=https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$(uname -m)-unknown-linux-gnu \
  && curl -fsSLO "$at/rustup-init" \
  && curl -fsSL "$at/rustup-init.sha256" | sed 's/ \*.*/  rustup-init/' | sha256sum -c \
  && sh -c 'chmod +x rustup-init && ./rustup-init -y --profile minimal --default-toolchain none' \
  && rm rustup-init
ENV PATH=/home/bz-builds/.cargo/bin:/usr/local/bin:/usr/bin:/bin
WORKDIR /home/bz-builds
