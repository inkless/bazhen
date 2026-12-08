#!/bin/sh
# `make check`'s runner: `scripts/check.sh <step>… -- <ARGS>` runs each step as `make <step>`, in
# order, and runs the next one whether the last was green or red, so one red gate doesn't hide what
# the rest find. It ends with the steps that were red, and fails if any was. The steps are the
# Makefile's `check` line, which crates/bazhen-standards/src/make.rs holds to the gates CI runs.
set -u

total=0
for word in "$@"; do
  [ "$word" = -- ] && break
  total=$((total + 1))
done
if [ "$total" -eq "$#" ] || [ "$#" -gt $((total + 1)) ]; then
  echo "make check takes no ARGS, as it runs every gate: pass them to one gate, 'make <gate> ARGS=…'." >&2
  exit 2
fi

red=
count=0
index=0
while [ "$index" -lt "$total" ]; do
  step=$1
  shift
  index=$((index + 1))
  echo "==> make $step"
  # A fresh MAKEFLAGS: make's -j jobserver doesn't reach this script, and the gates run in order.
  if MAKEFLAGS=--no-print-directory make "$step"; then
    echo "==> $step: ok"
  else
    echo "==> $step: red (exit $?)"
    red="$red $step"
    count=$((count + 1))
  fi
done

if [ "$count" -eq 0 ]; then
  echo "make check: all $total gates passed"
  exit 0
fi
echo "make check: $count of $total gates red:$red"
exit 1
