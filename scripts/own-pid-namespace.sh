#!/usr/bin/env bash
# Runs its command in a PID namespace of its own, under tini as that namespace's pid 1, on a
# GitHub-hosted Linux runner, so whatever the command leaves running ends with the namespace. On
# macOS it runs the command as it is. Anywhere else it refuses: never on a host.
#
# The namespace comes from a copy of unshare that holds cap_sys_admin as a file capability, made
# once per job by the setup step. It runs as the runner's own user, so a cancel's signals reach
# it, and nothing below it holds a capability: tini's exec drops them.
set -euo pipefail

if [ "$(uname -s)" = Darwin ]; then
  exec "$@"
fi

refuse() {
  echo "own-pid-namespace: $1" >&2
  exit 2
}

[ "${GITHUB_ACTIONS:-}" = true ] || refuse "runs only in GitHub Actions"
[ "${CI:-}" = true ] || refuse "runs only in CI"
[ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] || refuse "runs only on a GitHub-hosted runner"
marker=/etc/bazhen-disposable-host
if [ -L "$marker" ] || [ ! -f "$marker" ] || [ "$(stat -c %u "$marker")" != 0 ]; then
  refuse "$marker is not a plain file root owns"
fi
unshare_copy="${RUNNER_TEMP:?}/bz-unshare"
[ -x "$unshare_copy" ] || refuse "$unshare_copy is missing: run the setup step first"

exec "$unshare_copy" --pid --fork --mount-proc --kill-child=SIGTERM tini -- "$@"
