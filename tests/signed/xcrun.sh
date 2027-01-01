#!/bin/sh
# Stands in for Apple in tests/signed/try.sh: takes what scripts/sign-mac.sh asks of `xcrun`, and answers
# as $APPLE_SAYS has it: yes, no, later, later to the .dmg alone (app), or nothing at all (away). A no has $APPLE_WRITES among its reasons. $APPLE_HEARD gets each question, what else was handed
# over, and when it was asked for its answer.
set -eu
echo "$*" >>"$APPLE_HEARD"
env >>"$APPLE_HEARD.env"
says=$(cat "$APPLE_SAYS")
case "$1 $2" in
  "stapler "*) ;;
  "notarytool submit")
    case "$3" in *.dmg) which=2 ;; *) which=1 ;; esac
    echo '{"id": "00000000-0000-4000-8000-00000000000'"$which"'"}'
    ;;
  "notarytool info")
    date +%s >>"$APPLE_HEARD.times"
    case "$says-$3" in
      yes-* | app-*1) echo '{"status": "Accepted"}' ;;
      away-*) exit 1 ;;
      later-* | app-*) echo '{"status": "In Progress"}' ;;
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
