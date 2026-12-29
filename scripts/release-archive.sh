#!/bin/sh
# `make release-archive`, after the web build, with any arguments for cargo: builds a release's four
# programs for the system it runs on, checks what a release has to pass, and puts them in one archive,
# in target/archive/. It stops at the first thing that is wrong. A release for Linux is built on Ubuntu
# 22.04, the oldest it is for.
set -eu
cd "$(dirname "$0")/.."
# The programs are taken from there below, so never from an older build.
export CARGO_TARGET_DIR="$PWD/target"

# Before the builds, which take minutes.
node scripts/holder-major.ts
system=$(rustc -vV | sed -n 's/^host: //p')

# The programs name source files in their messages: without the folders of whoever builds them, which
# are nobody's business, and would make each computer's programs differ. In place of any flags of the
# caller's own.
sysroot=$(rustc --print sysroot)
separator=$(printf '\037')
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PWD=/bazhen"
CARGO_ENCODED_RUSTFLAGS="$CARGO_ENCODED_RUSTFLAGS$separator--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
CARGO_ENCODED_RUSTFLAGS="$CARGO_ENCODED_RUSTFLAGS$separator--remap-path-prefix=$sysroot=/rust"
export CARGO_ENCODED_RUSTFLAGS

scripts/build-daemon-packed.sh --profile dist "$@"
cargo build --profile release-holder --quiet --locked -p bazhen-holder "$@"

set -- target/dist/bazhen target/dist/bazhen-daemon target/release-holder/bazhen-holder target/dist/bazhen-hook
case "$system" in
  *-linux-*) node scripts/program-needs.ts "$@" ;;
  *) for program in "$@"; do echo "$program: $(otool -l "$program" | grep -m 1 minos)"; done ;;
esac

licences=target/licences.txt
node scripts/licences.ts "$system" target/dist/bazhen-daemon "$licences"
# One archive at a time, so nobody tries an older one.
archive=target/archive
rm -rf "$archive"
mkdir -p "$archive"
node scripts/release-archive.ts "$PWD/$archive" "$system" "$licences" "$@"
node scripts/builder-traces.ts "$archive"
