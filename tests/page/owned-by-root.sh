#!/bin/sh
# Builds a daemon that carries its page, puts it with the other programs in a folder root owns, as a
# package does, and runs its tests: `tests/page/owned-by-root.sh <user>`, as root, which builds and
# tests as <user>. The tests find the folder in BZ_ROOTS_PROGRAMS.
set -eu

if [ "$(id -u)" -ne 0 ] || [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/page/owned-by-root.sh installs programs as root, so it runs only on a host that exists to be thrown away: make test-real ARGS=page. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
if [ "$#" -ne 1 ]; then
  echo "usage: tests/page/owned-by-root.sh <user>" >&2
  exit 2
fi
me=$1
home=$(getent passwd "$me" | cut -d: -f6)
programs=/opt/bazhen-page

as_me() {
  runuser -u "$me" -- env HOME="$home" USER="$me" LOGNAME="$me" "$@"
}

as_me make page-programs
install -D -o root -g root -t "$programs/target/release" \
  target/release/bazhen target/release/bazhen-daemon target/release/bazhen-hook
install -D -o root -g root -t "$programs/target/release-holder" target/release-holder/bazhen-holder
as_me BZ_ROOTS_PROGRAMS="$programs" make test-page
