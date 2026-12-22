#!/bin/sh
# `scripts/xtask.sh <rail> [args…]`: builds the rail's program where no cargo config can reach it,
# and runs it with no runner in the way. A runner set for the host's triple, in the environment or
# a parent directory's cargo config, outranks the one an alias names, so `cargo run` could start
# something else and pass with no gate run. And a config's linker, [env], `paths` or source
# replacement could build another program before any check ran. cargo reads configs from the
# directory it runs in and those above it, and from its home. So this builds from `/`, refusing if
# it has a cargo config, with a cargo home of its own that has none, and with no variable from the
# caller but the few that `env -i` below keeps. It builds the rail's workspace crates afresh each
# run, so no binary or library forged earlier is taken for a built one, then runs the one binary
# cargo names, naming the root. The rail's arguments reach only that binary, never cargo.
set -u
refuse() {
  echo "scripts/xtask.sh: $*" >&2
  exit 1
}
[ "$#" -gt 0 ] || refuse "name a rail. The rails: bench-engine, bench-hook, build-notify, capped, falsify, gallery, holder-mutants, standards, test-real, xtask."
# Each rail's package, its binary, and the workspace members its build links: the package and those
# in its normal and build dependencies, on every platform. A test holds each list to cargo's. A rail
# builds in cargo's `dev` profile unless it names another, which its clean must name too.
profile=
case $1 in
  bench-engine)
    package=bazhen-tools
    bin="bench-engine"
    members="bazhen-tools bazhen-pid bazhen-rails"
    ;;
  bench-hook)
    package=bazhen-tools
    bin="bench-hook"
    members="bazhen-tools bazhen-pid bazhen-rails"
    ;;
  build-notify)
    package=bazhen-tools
    bin="build-notify"
    members="bazhen-tools bazhen-pid bazhen-rails"
    ;;
  capped)
    package=bazhen-capped
    bin=bazhen-capped
    members="bazhen-capped bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  falsify)
    package=bazhen-falsify
    bin=bazhen-falsify
    members="bazhen-falsify bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  gallery)
    package=bazhen-test-real
    bin=bazhen-gallery
    members="bazhen-test-real bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  holder-mutants)
    package=bazhen-falsify
    bin="holder-mutants"
    members="bazhen-falsify bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  standards)
    package=bazhen-standards
    bin=bazhen-standards
    members="bazhen-standards bazhen-rails"
    profile=standards
    ;;
  test-real)
    package=bazhen-test-real
    bin=bazhen-test-real
    members="bazhen-test-real bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  xtask)
    package=bazhen-xtask
    bin=bazhen-xtask
    members="bazhen-xtask bazhen-rails"
    ;;
  *) refuse "$1 is no rail. The rails: bench-engine, bench-hook, build-notify, capped, falsify, gallery, holder-mutants, standards, test-real, xtask." ;;
esac
shift
root=$(cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
toolchain=$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' "$root/rust-toolchain.toml")
[ -n "$toolchain" ] || refuse "rust-toolchain.toml names no channel this can read."
home=${HOME:-}
case $home in /*) ;; *) refuse "HOME names no full path." ;; esac
cargo_home=${CARGO_HOME:-$home/.cargo}
case $cargo_home in /*) ;; *) refuse "CARGO_HOME names no full path." ;; esac
rustup_home=${RUSTUP_HOME:-$home/.rustup}
build=$root/target/xtask
for name in config config.toml; do
  if [ -e "/.cargo/$name" ] || [ -L "/.cargo/$name" ]; then
    refuse "cargo would read /.cargo/$name while it builds $bin. Remove it."
  fi
done
# The downloads of the caller's cargo home, and no config: a home for each place the downloads
# are, named for it, so its links never change. Runs side by side make the same links, and
# replacing one would take it from under another run's build; macOS's `ln -f` would also fail
# when two runs replace it at once. The home stays where it is between runs, so cargo finds the
# dependencies where it built them and doesn't build them again. cargo's fingerprints hold the
# path it read each dependency from, so a checkout that switches between download places
# rebuilds the dependencies at each switch.
mkdir -p -- "$cargo_home/registry" "$cargo_home/git" || exit 1
registry=$(cd -P -- "$cargo_home/registry" && pwd -P) || exit 1
git=$(cd -P -- "$cargo_home/git" && pwd -P) || exit 1
own_home=$build/cargo-homes/$(printf '%s\n%s\n' "$registry" "$git" | cksum | cut -d ' ' -f 1)
mkdir -p -- "$own_home" || exit 1
# Whether ln made the link or another run did first, what counts is the link it leaves.
own_link() {
  [ "$(readlink -- "$own_home/$1")" = "$2" ] && return
  ln -sn -- "$2" "$own_home/$1" 2>/dev/null
  [ "$(readlink -- "$own_home/$1")" = "$2" ] ||
    refuse "couldn't make $own_home/$1 a link to $2, the downloads its cargo home is named for."
}
own_link registry "$registry"
own_link git "$git"
for name in config config.toml; do
  if [ -e "$own_home/$name" ] || [ -L "$own_home/$name" ]; then
    refuse "the build's own cargo home has a $name."
  fi
done
# A command from `/`, with no variable from the caller but these.
bare() {
  (cd / && env -i PATH="${PATH:-}" HOME="$home" RUSTUP_HOME="$rustup_home" \
    RUSTUP_TOOLCHAIN="$toolchain" CARGO_HOME="$own_home" CARGO_TARGET_DIR="$build" "$@")
}
# cargo, run so, with Cargo.lock as it is.
isolated() {
  bare cargo "$@" --quiet --locked --manifest-path "$root/Cargo.toml"
}
clean() {
  set --
  for member in $members; do
    set -- "$@" --package "$member"
  done
  isolated clean ${profile:+--profile "$profile"} "$@"
}
# Each run starts its own hard link to what cargo built, in a folder of its own: another run's
# clean can remove cargo's path between this build and the exec, but not the file a link holds.
# The program removes its link when it starts; a run's folder left behind goes a day later.
runs=$build/runs
mkdir -p -- "$runs" || exit 1
[ -d "$runs" ] && [ ! -L "$runs" ] || refuse "$runs is no folder of its own."
# A run's folder is named for its link, `<bin>.XXXXXX`, and holds that link and nothing else. This
# rail's sweep takes only its own; one holding anything else isn't only a run's: it is left whole,
# with a warning, and the run goes on.
find -P "$runs" -mindepth 1 -maxdepth 1 -type d -name "$bin.*" -mmin +1440 -exec sh -c '
  bin=$1
  shift
  for old do
    held=$(ls -A -- "$old" 2>/dev/null)
    if [ -z "$held" ] || [ "$held" = "$bin" ]; then
      [ -z "$held" ] || rm -f -- "$old/$held" 2>/dev/null
      rmdir -- "$old" 2>/dev/null && continue
    fi
    # Gone already, under another sweep.
    [ -e "$old" ] || [ -L "$old" ] || continue
    echo "scripts/xtask.sh: left $old, a day old, which holds more than a run'\''s link." >&2
  done' sh "$bin" {} + || echo "scripts/xtask.sh: couldn't sweep $runs." >&2
run=$(mktemp -d "$runs/$bin.XXXXXX") || refuse "couldn't make a folder in $runs."
link=$run/$bin
# One run at a time cleans, builds and links in $build. A clean waits for cargo's lock, but not
# for the link the run that held it makes next, so a clean queued behind a build landed between
# that build and its link, at every handoff, and a run with others starting behind it lost its
# build three times. The lock is a symlink naming its holder's pid, made in one step, so it never
# names no one. A holder ended by any signal, SIGKILL too, leaves it; a run that finds its pid
# gone (`ps -p`, which sends no signal) takes it over. A pid in another PID namespace looks gone
# from here, so the lock is only for runs in the same one; the builds again below still cover the
# rest. A run waits $lock_wait seconds at most for each holder in turn, set by
# BAZHEN_XTASK_LOCK_WAIT, without a word, so what a rail's steps print stays theirs. Two limits are
# left as they are. A gone holder's pid that a long-lived process now has keeps its lock alive: the
# runs waiting on it refuse in time, naming the files to remove. And a holder that ends just as a
# run finds it gone can have its pid taken by a new run that makes the lock before the first run
# takes the old one over, which then removes the new run's lock: a span of a few milliseconds that
# needs the pid reused within it.
lock=$build/lock
lock_wait=${BAZHEN_XTASK_LOCK_WAIT:-600}
case $lock_wait in '' | *[!0-9]*) refuse "BAZHEN_XTASK_LOCK_WAIT names no whole number of seconds." ;; esac
holds_lock=0
# Whether pid $1 is a process here: ps exits 1 when it isn't, and anything else is no answer.
alive() {
  ps -p "$1" >/dev/null 2>&1
  case $? in
    0) return 0 ;;
    1) return 1 ;;
    *) refuse "couldn't ask ps whether pid $1, which holds $lock, is running." ;;
  esac
}
# Takes over the lock of $1, whose pid is gone. Two runs that both found it gone take turns under
# a second lock, and each removes the lock only if it still names $1, so the second can't remove
# the lock a third run made after the first took $1's over. A run ended in that short span leaves
# the second lock, and the runs waiting refuse in time, naming both.
take_over() {
  ln -sn -- "$$" "$lock.taking" 2>/dev/null || return 1
  # A folder in its place holds the link instead, and the turn is no one's.
  if [ "$(readlink -- "$lock.taking" 2>/dev/null)" != "$$" ]; then
    rm -f -- "$lock.taking/$$"
    return 1
  fi
  [ "$(readlink -- "$lock" 2>/dev/null)" = "$1" ] && rm -f -- "$lock"
  rm -f -- "$lock.taking"
}
release() {
  [ "$holds_lock" = 1 ] || return 0
  holds_lock=0
  [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && rm -f -- "$lock"
}
# Anything but a symlink in the lock's place is no run's lock, and `ln -sn` would make its link
# inside a folder there and take that for the lock.
not_a_lock() {
  refuse "$lock is no symlink, so no run's lock. Remove it."
}
acquire() {
  ticks=0
  last=
  misses=0
  while :; do
    if [ -e "$lock" ] && [ ! -L "$lock" ]; then
      not_a_lock
    fi
    if made=$(ln -sn -- "$$" "$lock" 2>&1); then
      # A folder made in its place since it looked holds the link instead.
      [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && break
      rm -f -- "$lock/$$"
      not_a_lock
    fi
    # No lock is there: its holder let go since ln looked, or ln failed for a reason of its own,
    # which trying again a few times at once tells apart.
    if ! holder=$(readlink -- "$lock" 2>/dev/null); then
      misses=$((misses + 1))
      [ "$misses" -lt 3 ] || refuse "couldn't make $lock: $made"
      continue
    fi
    misses=0
    case $holder in
      '' | *[!0-9]*) refuse "$lock names no pid but \"$holder\". Remove it." ;;
    esac
    # A lock naming this run's own pid is a gone run's whose pid this run now has.
    if { [ "$holder" = "$$" ] || ! alive "$holder"; } && take_over "$holder"; then
      continue
    fi
    # Each holder in turn has the whole wait: a run queued behind others waits for each.
    if [ "$holder" != "$last" ]; then
      last=$holder
      ticks=0
    fi
    if [ "$ticks" -ge $((lock_wait * 5)) ]; then
      refuse "waited $lock_wait s for pid $holder to build in $build and let go of $lock." \
        "If no scripts/xtask.sh run is building there, remove $lock and $lock.taking."
    fi
    sleep 0.2
    ticks=$((ticks + 1))
  done
  holds_lock=1
}
# The cleans of this rail's members, counted under the lock as each starts and as each ends. A
# run that holds the lock and finds a clean ended that started after it began builds on that one,
# as it would on its own: what it links is still built after a clean that started after it did.
# So runs queued at the lock together share one clean and one build, as they did before it, and
# a clean ended early, by a signal or a failure, is counted as none. Only counts that make sense
# skip a clean: each read as 1 to 9 digits, and no more cleans ended than started. A count file
# that is anything else, planted or torn, makes the run clean. Across PID namespaces the lock
# orders nothing, so runs there can lose each other's counts, and one could build on a clean
# that started before it began.
cleans=$build/cleans-$bin
# The count in $cleans.$1: 0 when there is no file, nothing when it holds no count of 1 to 9
# digits, without a leading 0, which the shell's arithmetic would read as octal.
cleans_so_far() {
  if [ ! -e "$cleans.$1" ] && [ ! -L "$cleans.$1" ]; then
    echo 0
    return
  fi
  n=$(cat -- "$cleans.$1" 2>/dev/null) || n=
  case $n in '' | *[!0-9]* | ??????????* | 0?*) n= ;; esac
  echo "$n"
}
count_clean() {
  if ! { printf '%s\n' "$2" >"$cleans.$1.$$" && mv -f -- "$cleans.$1.$$" "$cleans.$1"; }; then
    refuse "couldn't count a clean in $cleans.$1."
  fi
}
began=$(cleans_so_far started)
# A run refused here leaves nothing; exec runs no trap.
trap 'release; rm -f -- "$link"; rmdir -- "$run"' EXIT
cargo_build() {
  isolated build ${profile:+--profile "$profile"} --package "$package" --bin "$bin" --message-format=json-render-diagnostics
}
# The one executable the build in $built made; a path JSON would escape isn't taken.
named_exe() {
  exes=$(printf '%s\n' "$built" | sed -n 's/.*"executable":"\([^"\\]*\)".*/\1/p')
  [ "$(printf '%s\n' "$exes" | grep -c .)" = 1 ] || return 1
  exe=$exes
}
# What the rail is built from: each file of its members, the workspace's manifest and lock, the
# toolchain's pin, the checkout's cargo config and this script, by CRC and size, and the toolchain
# as cargo and rustc name it. Nothing when any of it can't be read. A member's build reads no file
# outside its own folder, nor any a fuzzer writes there, which this leaves out; a test holds each
# to that.
inputs() {
  set --
  for member in $members; do
    set -- "$@" "crates/$member"
  done
  for name in config config.toml; do
    if [ -e "$root/.cargo/$name" ] || [ -L "$root/.cargo/$name" ]; then
      set -- "$@" ".cargo/$name"
    fi
  done
  set -- "$@" Cargo.toml Cargo.lock rust-toolchain.toml scripts/xtask.sh \(
  or=
  for member in $members; do
    for output in target corpus artifacts coverage; do
      set -- "$@" ${or:+"$or"} -path "crates/$member/fuzz/$output"
      or=-o
    done
  done
  files=$(cd -- "$root" && find "$@" \) -prune -o ! -type d -exec cksum {} +) || return 1
  versions=$(bare cargo -V && bare rustc -vV) || return 1
  printf '%s\n' "$files" | LC_ALL=C sort
  printf '%s\n' "$versions"
}
# The last run that cleaned and built under the lock leaves a copy of what it ran, and the inputs it
# was built from, read before its build and again once it has linked, so a source edited in between
# leaves no record. A run whose inputs are those builds without a clean and runs the copy, linked to
# it, only if what cargo built is that copy byte for byte: then it is a build made after a clean, of
# these inputs, whatever cargo's own records claim. The copy is no link, which a file written in
# cargo's path would change too. Anything else makes the run clean, even after a clean a run ahead
# of it made: a copy or record missing or torn, inputs that can't be read, or a build that fails,
# as one linking a library written in cargo's path does. Such a build says nothing: the clean build
# after it says it again if it still holds. A run that cleans removes both first, so one ended
# before it records its own leaves nothing to build on.
trusted=$build/trusted-$bin
# Read before the lock, so a run that reuses holds it only to build, link and compare. The lock
# never kept the sources still, so a read under it could already be stale by the build; reading
# first stretches that to the wait. Reuse still takes a build after the read that matches the copy
# byte for byte: an edit made while a run waits is built, or, when cargo's records miss it,
# rebuilt after a clean by the next run, whose read differs from the record. A run that cleans
# reads again under the lock before it does, and records that read, so an edit made while it
# waited and undone with its old time before the read after linking leaves no record either.
inputs=$(inputs) || inputs=
acquire
reused=0
tried=0
if [ -n "$inputs" ] && [ "$(cat -- "$trusted.inputs" 2>/dev/null)" = "$inputs" ]; then
  if built=$(cargo_build 2>/dev/null) && named_exe && ln -P -- "$trusted" "$link" 2>/dev/null &&
    cmp -s "$exe" "$link"; then
    reused=1
  else
    tried=1
    rm -f -- "$link" || refuse "couldn't remove $link to build $bin after a clean."
  fi
fi
cleaned=0
if [ "$reused" = 0 ]; then
  # Any other run builds after a clean that started after it did, its own or one a run ahead of it
  # made while it waited, so what it links was built after that clean. A clean outside the lock,
  # from a run in another PID namespace or a `cargo clean` by hand, can still land before this
  # run's link is made. Then this builds again, twice at most, and without a clean, which would
  # take that run's build in turn.
  started=$(cleans_so_far started)
  ended=$(cleans_so_far ended)
  if [ "$tried" = 0 ] && [ -n "$began" ] && [ -n "$started" ] && [ -n "$ended" ] &&
    [ "$ended" -gt "$began" ] && [ "$ended" -le "$started" ]; then
    : # Built on the clean a run ahead of this one made, which that run records.
  else
    inputs=$(inputs) || inputs=
    rm -f -- "$trusted" "$trusted".* || refuse "couldn't remove $trusted, the last cleaned build's copy."
    # A count only the lock's holder writes: any half-written one is a run's ended mid-way.
    rm -f -- "$cleans.started."* "$cleans.ended."*
    case $started in '' | 999999999) started=0 ;; esac
    next=$((started + 1))
    count_clean started "$next"
    clean || refuse "cargo couldn't remove the $bin it built before."
    count_clean ended "$next"
    cleaned=1
  fi
  for attempt in 1 2 3; do
    built=$(cargo_build) || refuse "cargo couldn't build $bin."
    named_exe || refuse "cargo named no single executable for $bin this can run."
    ln -P -- "$exe" "$link" 2>/dev/null && break
    # Another run's clean can remove the file just before this link and its build make it again
    # before this looks, so a failed link builds again; only the last says why it failed.
    [ "$attempt" = 3 ] || continue
    if [ ! -e "$exe" ] && [ ! -L "$exe" ]; then
      refuse "couldn't link $exe, which cargo named for $bin: other runs' cleans removed it, three times."
    fi
    refuse "couldn't hard-link $exe, which cargo named for $bin, into $run." \
      "Runs need target/ on a filesystem that allows hard links."
  done
fi
if [ "$cleaned" = 1 ] && [ -n "$inputs" ] && [ "$(inputs)" = "$inputs" ]; then
  # Each written under a name of its own, which runs in other PID namespaces can't share.
  if ! { new=$(mktemp "$trusted.new.XXXXXX") && cp -p -- "$link" "$new" && mv -f -- "$new" "$trusted" &&
    new=$(mktemp "$trusted.inputs.new.XXXXXX") && printf '%s\n' "$inputs" >"$new" &&
    mv -f -- "$new" "$trusted.inputs"; }; then
    rm -f -- "$trusted" "$trusted".*
    refuse "couldn't keep a copy of the $bin it built, and its inputs, in $trusted."
  fi
fi
release
[ -x "$link" ] || refuse "cargo named $exe for $bin, which isn't an executable."
unset CARGO_MANIFEST_DIR
BAZHEN_RAIL_ROOT=$root
BAZHEN_RAIL_LINK=$link
export BAZHEN_RAIL_ROOT BAZHEN_RAIL_LINK
exec "$link" "$@"
