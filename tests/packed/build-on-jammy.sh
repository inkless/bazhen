#!/bin/sh
# `make desktop-files-on-jammy`: the release's archive and the desktop app's files, built in a
# container of Ubuntu 22.04 out of what is committed here, and put in target/desktop/ as a build on
# that system would have. For a computer that runs another system.
set -eu
cd "$(dirname "$0")/../.."
image=bazhen-desktop-build
name=bz-desktop-build-$$
# Without the cache: to look for one, podman reads every image of the computer, and fails where
# another run is just deleting one.
docker build --no-cache --build-arg "NODE_VERSION=$(cat .nvmrc)" \
  --build-arg "PNPM_VERSION=$(sed -n 's/.*"packageManager": "pnpm@\(.*\)".*/\1/p' package.json)" \
  --tag "$image" - <tests/packed/jammy.Dockerfile

work=$(mktemp -d)
trap 'docker rm "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
# With the history and the tags, which release-archive reads.
git bundle create --quiet "$work/bazhen.bundle" HEAD --tags
chmod -R a+rX "$work"
docker create --init --memory 12g --name "$name" --env CARGO_BUILD_JOBS "$image" sh -euc '
  git clone --quiet /tmp/bazhen.bundle checkout
  cd checkout
  rustup toolchain install
  pnpm install --frozen-lockfile
  make release-archive
  make desktop-files' >/dev/null
docker cp "$work/bazhen.bundle" "$name:/tmp/"
docker start --attach "$name"
rm -rf target/desktop
mkdir -p target
docker cp "$name:/home/bz-builds/checkout/target/desktop" target/desktop
