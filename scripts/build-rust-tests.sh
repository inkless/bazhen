#!/bin/sh
# `make build-rust-tests`: builds what `make test-rust-all` runs, in two parts, for a machine whose
# memory holds bazhen-daemon's own tests and nothing beside them: first all but those, on the jobs the
# caller gives, then those alone, on one job. It fails where the second part builds anything else, as
# the two then no longer fit together, and most of the build may have run on one job.
set -eu
cd "$(dirname "$0")/.."

# As the gate gives them to cargo (crates/bazhen-xtask/src/gate.rs): even an empty wrapper makes the
# workspace's crates another build, which the gate would then make again.
set -- --all-features --locked --config 'build.rustc-wrapper=""' \
  --config 'build.rustc-workspace-wrapper=""' --config 'build.rustc="rustc"' "$@"

cargo test --no-run --workspace --exclude bazhen-daemon "$@"

said=$(mktemp)
trap 'rm -f "$said"' EXIT
CARGO_BUILD_JOBS=1 cargo test --no-run --workspace "$@" 2>"$said" || {
  cat "$said" >&2
  exit 1
}
cat "$said" >&2
built=$(sed -n 's/^ *Compiling \([^ ]*\) .*/\1/p' "$said" | grep -vx bazhen-daemon || true)
if [ -n "$built" ]; then
  echo "make build-rust-tests: the second part is to build bazhen-daemon's tests alone, and built too:" "$built" >&2
  exit 1
fi
