#!/bin/sh
# Puts the release builds where the other computer runs Bazhen from. `make test-computers` runs it
# once it has built them, under tests/computers/other.sh, which gives BZ_OTHER_PROGRAMS.
set -eu

to=${BZ_OTHER_PROGRAMS:?run under tests/computers/other.sh}
install -D -t "$to/release" target/release/bazhen target/release/bazhen-daemon target/release/bazhen-hook
install -D -t "$to/release-holder" target/release-holder/bazhen-holder
