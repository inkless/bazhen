#!/bin/sh
# A stand-in for opencode's program, run through a link in a test's own folder. It leaves there what
# it was asked, and its server is the one whose port the test wrote there.
cd "$(dirname "$0")" || exit 1
if [ "$1" != serve ]; then
  echo "$* $OPENCODE_PASSWORD" >>shown
  exit 7
fi
if [ -e broken ]; then
  echo 'no room for a database' >&2
  exit 1
fi
# Two servers starting at once is what the starter's lock prevents.
mkdir starting || touch clashed
sleep 0.1
rmdir starting
echo "$* $OPENCODE_PASSWORD" >>served
echo "{\"url\":\"http://127.0.0.1:$(cat port)\"}"
cat >/dev/null
touch ended
