#!/bin/sh
# `make build-daemon-packed`, after the web build: checks the packed page, puts the bytes it checked
# where the daemon's `packed-page` feature takes them in, and builds the daemon, its hook client and
# the CLI, which says the same commit in its version as the daemon. The file is empty in the
# repository, and is again when this ends, however it ends.
set -eu
cd "$(dirname "$0")/.."
page=crates/bazhen-daemon/page.pack
# Before the page is put there: git keeps that file, and would call the checkout changed.
BAZHEN_COMMIT=$(scripts/commit.sh)
export BAZHEN_COMMIT

empty() {
  : >"$page"
}
trap empty EXIT
trap 'exit 1' HUP INT TERM

node scripts/page-check.ts apps/web/dist.pack "$page"
cargo build --release --quiet --locked -p bazhen-daemon-bin -p bazhen-hook -p bazhen \
  --features bazhen-daemon-bin/packed-page "$@"
