#!/bin/sh
# `scripts/capped-runner.sh --test-binary [--memory <n>M] -- <binary> [args…]`: cargo's target
# runner, which starts each test binary under bazhen-capped and never builds it while a run encloses
# it. A run of capped hands its command `BZ_CAPPED_RUN=pid:start:dev:ino`. This finds that pid among
# its own ancestors, matches its start, so a reused pid isn't taken for the run, opens the binary
# the process runs and matches its device and inode, so a bash, make or nextest the mark names
# never runs a test's argv, checks the start again, and runs that very binary through the
# descriptor it opened, which capped closes first. A mark that fails a check refuses: a gate always
# runs inside capped, so nothing falls back for it.
#
# With no mark, a hand-typed `cargo test`, `cargo run`, nextest or an IDE, it runs the capped the
# `capped` rail built last when no source it is built from is newer, and otherwise builds it through
# the rail. Inside a cargo-mutants copy it refuses: a copy never builds the cap that judges it.
#
# macOS has no /proc: there the walk asks ps, and the binary is the path the run named in
# `BZ_CAPPED_EXE`, checked by device and inode and then run by path, so a swap between the check and
# the exec isn't caught.
set -u
refuse() {
  echo "scripts/capped-runner.sh: $*" >&2
  exit 1
}
digits() {
  case $1 in '' | *[!0-9]*) return 1 ;; esac
}
root=$(cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
os=$(uname -s)

if [ -z "${BZ_CAPPED_RUN+set}" ]; then
  [ -z "${INSIDE_MUTANTS:-}" ] ||
    refuse "a cargo-mutants copy never builds its own cap: run cargo mutants under scripts/xtask.sh capped."
  built=$root/target/xtask/debug/bazhen-capped
  # What the rail builds it from: the workspace's manifest and lockfile, the toolchain, the rail
  # itself and the crates it builds. The rail builds from / with a cargo home of its own, so no
  # .cargo/config.toml reaches the build.
  if [ -x "$built" ] && [ -z "$(find "$root/Cargo.toml" "$root/Cargo.lock" \
    "$root/rust-toolchain.toml" "$root/scripts/xtask.sh" \
    "$root/crates/bazhen-capped" "$root/crates/bazhen-holder" "$root/crates/bazhen-holder-engine" \
    "$root/crates/bazhen-holder-proto" "$root/crates/bazhen-host-guard" "$root/crates/bazhen-json" \
    "$root/crates/bazhen-malloc" "$root/crates/bazhen-panic" "$root/crates/bazhen-pid" \
    "$root/crates/bazhen-rails" -name target -prune -o -newer "$built" -print | head -n 1)" ]; then
    exec "$built" "$@"
  fi
  exec "$root/scripts/xtask.sh" capped "$@"
fi

mark=$BZ_CAPPED_RUN
case $mark in
  *:*:*:*:*) refuse "BZ_CAPPED_RUN=$BZ_CAPPED_RUN is no mark of a run." ;;
  *:*:*:*) ;;
  *) refuse "BZ_CAPPED_RUN=$BZ_CAPPED_RUN is no mark of a run." ;;
esac
pid=${mark%%:*}
mark=${mark#*:}
start=${mark%%:*}
mark=${mark#*:}
dev=${mark%%:*}
ino=${mark#*:}
digits "$pid" && [ "$pid" -gt 1 ] && digits "$dev" && digits "$ino" && [ -n "$start" ] ||
  refuse "BZ_CAPPED_RUN=$BZ_CAPPED_RUN is no mark of a run."

if [ "$os" = Darwin ]; then
  parent() {
    ps -o ppid= -p "$1" 2>/dev/null | tr -d ' '
  }
  start_of() {
    LC_ALL=C ps -o lstart= -p "$1" 2>/dev/null | tr -s ' :' '__' | sed 's/^_//; s/_$//'
  }
else
  # Field n of /proc/<pid>/stat, counted as the kernel counts them. The name, field 2, may hold
  # anything; after its last `)` come a space and the rest, each followed by one space.
  field() {
    line=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
    printf '%s\n' "${line##*)}" | cut -d ' ' -f "$(($2 - 1))"
  }
  parent() {
    field "$1" 4
  }
  start_of() {
    field "$1" 22
  }
  digits "$start" || refuse "BZ_CAPPED_RUN=$BZ_CAPPED_RUN is no mark of a run."
fi

ancestor=$PPID
depth=0
while [ "$ancestor" != "$pid" ]; do
  depth=$((depth + 1))
  digits "$ancestor" && [ "$ancestor" -gt 1 ] && [ "$depth" -le 64 ] ||
    refuse "no ancestor is the run BZ_CAPPED_RUN=$BZ_CAPPED_RUN names."
  ancestor=$(parent "$ancestor")
done
[ "$(start_of "$pid")" = "$start" ] ||
  refuse "process $pid isn't the run BZ_CAPPED_RUN=$BZ_CAPPED_RUN names: it started at another time."

if [ "$os" = Darwin ]; then
  exe=${BZ_CAPPED_EXE:-}
  [ -n "$exe" ] && [ "$(stat -f %d:%i "$exe" 2>/dev/null)" = "$dev:$ino" ] ||
    refuse "BZ_CAPPED_EXE=$exe isn't the binary BZ_CAPPED_RUN=$BZ_CAPPED_RUN names."
  [ "$(start_of "$pid")" = "$start" ] || refuse "the run BZ_CAPPED_RUN=$BZ_CAPPED_RUN names has ended."
  exec "$exe" "$@"
fi

# A descriptor this shell has no use for already, so the test binary's own come through as they were.
fd=
for free in 9 8 7 6 5 4 3; do
  if [ ! -e "/proc/$$/fd/$free" ] && [ ! -L "/proc/$$/fd/$free" ]; then
    fd=$free
    break
  fi
done
[ -n "$fd" ] || refuse "no descriptor from 3 to 9 is free to open the run's binary through."
eval "exec $fd<\"/proc/\$pid/exe\"" || refuse "couldn't open the binary of process $pid."
[ "$(stat -L -c %d:%i "/proc/self/fd/$fd")" = "$dev:$ino" ] ||
  refuse "process $pid doesn't run the binary BZ_CAPPED_RUN=$BZ_CAPPED_RUN names."
[ "$(start_of "$pid")" = "$start" ] || refuse "the run BZ_CAPPED_RUN=$BZ_CAPPED_RUN names has ended."
exec "/proc/self/fd/$fd" --exe-fd "$fd" "$@"
