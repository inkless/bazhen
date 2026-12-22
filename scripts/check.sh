#!/bin/sh
# The runner of `make check`, `make check-pr` and `make test-api`: `scripts/check.sh <step>… --
# <ARGS>` runs each step as `make <step>`, in order, and runs the next one whether the last was
# green or red, so one red step doesn't hide what the rest find. A step given as one word
# `<target> <its ARGS>`, as check-pr gives some, runs as `make <target> ARGS=<its ARGS>`. It ends
# with the steps that were red, and fails if any was. `check`'s steps are the gates CI runs, which
# crates/bazhen-standards/src/make.rs holds.
set -u

total=0
for word in "$@"; do
  [ "$word" = -- ] && break
  total=$((total + 1))
done
if [ "$total" -eq "$#" ] || [ "$#" -gt $((total + 1)) ]; then
  echo "This target takes no ARGS, as it runs each of its steps: pass them to one step, 'make <step> ARGS=…'." >&2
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
  target=${step%% *}
  own=${step#"$target"}
  own=${own# }
  if MAKEFLAGS=--no-print-directory make "$target" ${own:+"ARGS=$own"}; then
    echo "==> $step: ok"
  else
    echo "==> $step: red (exit $?)"
    red="$red $step"
    count=$((count + 1))
  fi
done

if [ "$count" -eq 0 ]; then
  echo "all $total steps passed"
  exit 0
fi
echo "$count of $total steps red:$red"
exit 1
