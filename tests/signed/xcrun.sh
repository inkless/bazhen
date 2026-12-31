#!/bin/sh
# Stands in for Apple in tests/signed/try.sh: takes what scripts/sign-mac.sh asks of `xcrun`, and answers
# as $APPLE_SAYS has it: yes, no or later. A no has $APPLE_WRITES among its reasons. $APPLE_HEARD gets each question, and what else was handed over.
set -eu
echo "$*" >>"$APPLE_HEARD"
env >>"$APPLE_HEARD.env"
says=$(cat "$APPLE_SAYS")
case "$1 $2" in
  "stapler "*) ;;
  "notarytool submit") echo '{"id": "00000000-0000-4000-8000-000000000001"}' ;;
  "notarytool wait") [ "$says" != later ] ;;
  "notarytool info")
    case "$says" in
      yes) echo '{"status": "Accepted"}' ;;
      later) echo '{"status": "In Progress"}' ;;
      *) echo '{"status": "Invalid"}' ;;
    esac
    ;;
  "notarytool log")
    [ ! -e "$4" ] || exit 1
    echo '{"issues": [
      {"path": "Bazhen.app/one", "message": "The signature of the binary is invalid."},
      {"path": "Bazhen.app/two", "message": "'"$APPLE_WRITES"'"},
      {"path": "Bazhen.app/three", "message": ":::error::This is no command, ###[error]nor is this."}]}' >"$4"
    ;;
esac
