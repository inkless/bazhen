#!/bin/sh
# A stand-in for opencode's program, run through a link in a test's own folder. It leaves there what
# it was asked, and its server is the one whose port the test wrote there.
cd "$(dirname "$0")" || exit 1
if [ "$1" = --version ]; then
  [ -e hangs ] && exec sleep 30
  cat version 2>/dev/null || echo 2.6.6
  exit
fi
if [ "$1" != serve ]; then
  echo "$* $OPENCODE_PASSWORD" >>shown
  echo "${OPENCODE_CONFIG_CONTENT-none}" >shown-settings
  # No longer than a minute, so that none is left for good by a test that was killed.
  n=0
  while [ -e stays ] && [ $n -lt 1200 ]; do
    n=$((n + 1))
    sleep 0.05
  done
  exit 7
fi
if [ -e broken ]; then
  echo 'no room for a database' >&2
  exit 1
fi
# Two servers starting at once is what the starter's lock prevents. The shell itself makes the file, as
# Ubuntu 26.04's `mkdir` ends well for both of two that make one folder at once.
(set -C && : >starting) || touch clashed
sleep 0.1
echo "$* $OPENCODE_PASSWORD" >>served
echo "${OPENCODE_CONFIG_CONTENT-none}" >served-settings
if [ -e silent ]; then
  # It is slow to end, and may be at work on the database until then.
  cat >/dev/null
  sleep 0.2
  rm -f starting
  exit
fi
rm -f starting
echo "{\"url\":\"http://127.0.0.1:$(cat port)\"}"
cat >/dev/null
touch ended
