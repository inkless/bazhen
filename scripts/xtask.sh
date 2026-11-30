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
[ "$#" -gt 0 ] || refuse "name a rail. The rails: xtask."
# Each rail's package, its binary, and the workspace members its build links: the package and those
# in its normal and build dependencies, on every platform. A test holds each list to cargo's.
case $1 in
  xtask)
    package=bazhen-xtask
    bin=bazhen-xtask
    members="bazhen-xtask bazhen-rails"
    ;;
  *) refuse "$1 is no rail. The rails: xtask." ;;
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
own_home=$build/cargo-home
for name in config config.toml; do
  if [ -e "/.cargo/$name" ] || [ -L "/.cargo/$name" ]; then
    refuse "cargo would read /.cargo/$name while it builds $bin. Remove it."
  fi
done
# The downloads of the caller's cargo home, and no config. It stays where it is between runs, so
# cargo finds the dependencies where it built them and doesn't build them again.
mkdir -p -- "$cargo_home/registry" "$cargo_home/git" "$own_home" || exit 1
for name in registry git; do
  ln -sfn -- "$cargo_home/$name" "$own_home/$name" || exit 1
done
for name in config config.toml; do
  if [ -e "$own_home/$name" ] || [ -L "$own_home/$name" ]; then
    refuse "the build's own cargo home has a $name."
  fi
done
# cargo, from `/`, with no variable from the caller but these, and with Cargo.lock as it is.
isolated() {
  (cd / && env -i PATH="${PATH:-}" HOME="$home" RUSTUP_HOME="$rustup_home" \
    RUSTUP_TOOLCHAIN="$toolchain" CARGO_HOME="$own_home" CARGO_TARGET_DIR="$build" \
    cargo "$@" --quiet --locked --manifest-path "$root/Cargo.toml")
}
clean() {
  set --
  for member in $members; do
    set -- "$@" --package "$member"
  done
  isolated clean "$@"
}
clean || refuse "cargo couldn't remove the $bin it built before."
built=$(isolated build --package "$package" --bin "$bin" --message-format=json-render-diagnostics) ||
  refuse "cargo couldn't build $bin."
# The one executable the build made; a path JSON would escape isn't taken.
exes=$(printf '%s\n' "$built" | sed -n 's/.*"executable":"\([^"\\]*\)".*/\1/p')
[ "$(printf '%s\n' "$exes" | grep -c .)" = 1 ] ||
  refuse "cargo named no single executable for $bin this can run."
exe=$exes
[ -x "$exe" ] || refuse "cargo named $exe for $bin, which isn't an executable."
unset CARGO_MANIFEST_DIR
BAZHEN_RAIL_ROOT=$root
export BAZHEN_RAIL_ROOT
exec "$exe" "$@"
