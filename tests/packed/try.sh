#!/bin/sh
# `make test-desktop-files ARGS="<trial> <file>"`: tests/packed/try.ts on a display of its own, with a
# window manager, by which it closes windows as a person does. The display ends with the
# last of its windows.
set -eu
cd "$(dirname "$0")/../.."
if [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/packed/try.sh installs the app and starts Bazhen, so it runs only on a host that exists to be thrown away. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
work=$(mktemp -d)
Xvfb -displayfd 3 -screen 0 1280x900x24 -nolisten tcp -terminate 3>"$work/display" >"$work/x.log" 2>&1 &
# Waits until the file $1 holds something; what the program that writes it said is in $2.
written() {
  tries=0
  until [ -s "$1" ]; do
    tries=$((tries + 1))
    [ "$tries" -lt 100 ] || { echo "try.sh: nothing in $1 after 10 seconds" >&2; cat "$2" >&2; exit 1; }
    sleep 0.1
  done
}
written "$work/display" "$work/x.log"
DISPLAY=:$(cat "$work/display")
export DISPLAY
# It says itself that it is there: a program that asked the display and went, before openbox came,
# would be the display's last, and end it.
openbox --startup "sh -c 'echo yes >$work/managed'" >"$work/openbox.log" 2>&1 &
written "$work/managed" "$work/openbox.log"
status=0
node tests/packed/try.ts "$@" || status=$?
# After a failure the app may be open still, and its display with it: the host goes with both.
[ "$status" -eq 0 ] || exit "$status"
openbox --exit
wait
