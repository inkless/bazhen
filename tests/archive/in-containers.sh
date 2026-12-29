#!/bin/sh
# `make test-archive ARGS=<archive>`: tries a release's archive (tests/archive/try.sh) on the oldest
# Linux it is for and on another kind, by root and by a plain user, each in a container of its own with
# no network and nothing of this computer mounted.
set -eu
cd "$(dirname "$0")"
if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
  echo "usage: make test-archive ARGS=<archive's absolute path>" >&2
  exit 2
fi
context=$(mktemp -d)
trap 'rm -r "$context"' EXIT
trap 'exit 1' HUP INT TERM
cp try.sh Dockerfile "$1" "$context"

for system in docker.io/library/ubuntu:22.04 docker.io/library/fedora:44; do
  image=bazhen-archive-$(basename "$system" | tr : -)
  # Without the cache: to look for one, podman reads every image of the computer, and fails where
  # another run is just deleting one.
  docker build --quiet --no-cache --build-arg "SYSTEM=$system" --tag "$image" "$context" >/dev/null
  for user in person root; do
    echo "== $system, as $user"
    docker run --rm --init --network none --memory 2g --pids-limit 512 --user "$user" \
      --name "bz-archive-$$-$(basename "$system" | tr : -)-$user" "$image" \
      /bin/sh -c "/try.sh /archive/*.tar.gz"
  done
  docker rmi "$image" >/dev/null
done
