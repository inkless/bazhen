#!/bin/sh
# A stand-in for a launcher's command, run in a test's own folder: it says where the server is as the
# test wrote it there, or fails with the words the test wrote.
cd "$1" || exit 1
echo asked >>asked
if [ -e alone ] && ! mkdir connecting 2>/dev/null; then
  echo 'another one is connecting' >&2
  exit 1
fi
if [ -e slow ]; then
  echo 'signing in' >&2
  sleep 0.5
fi
rmdir connecting 2>/dev/null
[ -e words ] && cat words >&2
[ -e fails ] && exit 1
cat found
