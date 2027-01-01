#!/bin/sh
# Signs the finished .dmg of a pull request as a release's is, with a certificate made here for a person
# who doesn't exist, and asks nobody about it: `tests/signed/made-up.sh <unsigned .dmg> <folder>`.
#
# A Mac knows no team by such a certificate, and lets a program with the hardened runtime load only what
# is of its own team. So here each program of the app may load others too. In a release none may, and
# look.sh refuses one that does.
set -eu
cd "$(dirname "$0")/../.."
if [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/signed/made-up.sh changes the keychains it finds, so it runs only on a Mac that is thrown away. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
[ "$#" -eq 2 ] || { echo "usage: tests/signed/made-up.sh <unsigned .dmg> <folder>" >&2; exit 2; }
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/made-up.XXXXXX")
tests/signed/certificate.sh "$work/certificate" "Zoë Quarrystone" MADEUP4242 made-up /usr/bin/openssl -days 30

mkdir -p "$work/scripts" "$work/release"
cp -R release/mac "$work/release/mac"
may_load='com\.apple\.security\.cs\.disable-library-validation'
plutil -create xml1 "$work/release/mac/load.plist"
for plist in "$work/release/mac"/*.plist; do plutil -insert "$may_load" -bool true "$plist"; done
cat >"$work/otherwise" <<'END'
s|^      \*) signs "\$bundle" --options runtime ;;$|      *.app) signs "$bundle" --options runtime --entitlements "${jit%/*}/load.plist" ;;\
&|
END
sed -f "$work/otherwise" -e "s|^xcrun=.*|xcrun=$PWD/tests/signed/xcrun.sh|" scripts/sign-mac.sh >"$work/scripts/sign-mac.sh"
[ "$(diff scripts/sign-mac.sh "$work/scripts/sign-mac.sh" | grep -c '^>')" = 2 ]
chmod +x "$work/scripts/sign-mac.sh"

echo yes >"$work/says"
echo "Not signed for people: this has no certificate of Apple's, so one is made here."
CSC_LINK=$(cat "$work/certificate") CSC_KEY_PASSWORD=made-up APPLE_API_KEY_P8=k APPLE_API_KEY_ID=i \
  APPLE_API_ISSUER=i APPLE_SAYS="$work/says" APPLE_HEARD="$work/heard" \
  "$work/scripts/sign-mac.sh" "$1" "$(shasum -a 256 "$1" | cut -d ' ' -f 1)" "$2"
