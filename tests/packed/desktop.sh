#!/bin/sh
# Gives a throwaway Ubuntu what a desktop has and tests/packed/try.ts needs, and marks it disposable.
# Never for a computer somebody works on.
set -eu
if [ "${GITHUB_ACTIONS-}" != true ] && [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/packed/desktop.sh is for a host that exists to be thrown away." >&2
  exit 2
fi
sudo apt-get update
# Its name since Ubuntu 24.04, and before.
sound=libasound2t64
apt-cache show "$sound" >/dev/null 2>&1 || sound=libasound2
sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  dbus fuse3 openbox wmctrl x11-utils xvfb zenity \
  "$sound" libgbm1 libgtk-3-0 libnotify4 libnss3 xdg-utils
sudo touch /etc/bazhen-disposable-host
