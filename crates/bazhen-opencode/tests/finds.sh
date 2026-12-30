#!/bin/sh
# A stand-in for a launcher's command, run in a test's own folder: it says where the server is as the
# test wrote it there, or fails with the words the test wrote.
cd "$1" || exit 1
echo asked >>asked
# The shell itself makes the file, and only where there is none. A `mkdir` can't tell who was first:
# Ubuntu 26.04's ends well for both of two that make one folder at once.
if [ -e alone ] && ! (set -C && : >connecting) 2>/dev/null; then
  echo 'another one is connecting' >&2
  touch refused
  exit 1
fi
if [ -e holds ]; then
  echo 'signing in' >&2
  # Until another has asked too, and was refused where only one may connect. The test's folder goes
  # when the test ends, and this with it, or after a minute where the test was killed.
  n=0
  while [ -e "$1/holds" ] && [ $n -lt 1200 ]; do
    n=$((n + 1))
    if [ -e alone ]; then
      [ -e refused ] && break
    elif [ "$(wc -l <asked)" -gt 1 ]; then
      break
    fi
    sleep 0.05
  done
fi
rm -f connecting
[ -e words ] && cat words >&2
[ -e fails ] && exit 1
cat found
if [ -e next ]; then mv next found; fi
