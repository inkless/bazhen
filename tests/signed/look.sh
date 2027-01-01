#!/bin/sh
# Looks at what scripts/sign-mac.sh made: `tests/signed/look.sh <.dmg>`, on a Mac. With `--by-apple`
# also at what only a real certificate gives: Apple's tickets, and that a Mac lets the app start. With
# `--made-up` the app is to have what made-up.sh adds. As there, the tools' own words go to a file, since
# they name who the certificate is for.
set -eu
by_apple='' more=''
case "${1:-}" in
  --by-apple) by_apple=yes ;;
  --made-up) more=com.apple.security.cs.disable-library-validation ;;
  *) set -- "" "$@" ;;
esac
shift
[ "$#" -eq 1 ] || { echo "usage: tests/signed/look.sh [--by-apple | --made-up] <.dmg>" >&2; exit 2; }
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/look.XXXXXX")
exec 3>&1 >"$work/said" 2>&1
mount=$work/mount is_done=
finish() {
  code=$?
  # After a fault of the shell's own a Mac's sh comes here with 0.
  if [ "$code" -eq 0 ] && [ -z "$is_done" ]; then
    echo "FAILED: it stopped halfway" >&3
    code=1
  fi
  hdiutil detach "$mount" -force || true
  exit "$code"
}
trap finish EXIT
fail() {
  echo "FAILED: $*" >&3
  exit 1
}
ok() {
  echo "ok: $*" >&3
}

mkdir "$mount"
hdiutil attach "$1" -readonly -nobrowse -noautoopen -mountpoint "$mount" || fail "the .dmg doesn't open"
app=$mount/Bazhen.app
[ "$(readlink "$mount/Applications")" = /Applications ] || fail "the .dmg has no link to Applications"
is_trial=
if [ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" = dev.bazhen.trial ]; then is_trial=yes; fi
[ -z "$is_trial" ] || [ -s "$mount/.look" ] || fail "the .dmg has lost its window's look"
codesign --verify --strict "$1" || fail "the .dmg's signature doesn't hold"
codesign --verify --deep --strict "$app" || fail "the app's signature doesn't hold"
ok "the .dmg opens, and both signatures hold"

find "$app" -type f >"$work/files"
count=0
while IFS= read -r file; do
  case "$(file -b "$file")" in Mach-O*) ;; *) continue ;; esac
  at=${file#"$mount/"}
  codesign --verify --strict "$file" || fail "$at: its signature doesn't hold"
  codesign -d -vvv "$file" >"$work/one" 2>&1 || fail "$at isn't signed"
  grep -q '^Authority=Developer ID Application: ' "$work/one" || fail "$at isn't signed by the certificate"
  grep -q '^CodeDirectory .*flags=[^ ]*(.*runtime.*)' "$work/one" || fail "$at has no hardened runtime"
  grep -q '^Timestamp=' "$work/one" || fail "$at has no timestamp"
  codesign -d --entitlements - --xml "$file" >"$work/entitled" || fail "$at: its entitlements can't be read"
  has=$(grep -o '<key>[^<]*</key>' "$work/entitled" | sed 's/<[^>]*>//g' | sort | xargs)
  case "$at" in
    Bazhen.app/Contents/MacOS/*) due="com.apple.security.cs.allow-jit com.apple.security.device.audio-input" ;;
    *" (Renderer).app/"* | *" (GPU).app/"*) due=com.apple.security.cs.allow-jit ;;
    *) due= ;;
  esac
  # Each program that loads Electron's framework.
  case "$at" in *.app/Contents/MacOS/*) due=$(echo "$due" "$more" | xargs -n 1 | sort | xargs) ;; esac
  [ "$has" = "$due" ] || fail "$at is entitled to ${has:-nothing}, not to ${due:-nothing}"
  sed -n 's/^TeamIdentifier=//p' "$work/one" >>"$work/teams"
  count=$((count + 1))
done <"$work/files"
[ "$count" -ge 8 ] || fail "there are only $count programs"
[ "$(sort -u "$work/teams" | wc -l)" -eq 1 ] || fail "they aren't all of one team"
ok "$count programs have the signature, hardened runtime, a timestamp and what they may do, and no more"

if [ -z "$by_apple" ]; then
  is_done=yes
  exit 0
fi
if grep -q "not set" "$work/teams"; then fail "they are of no team"; fi
for one in "$1" "$app"; do
  xcrun stapler validate "$one" || fail "${one##*/} has no ticket of Apple's"
done
ok "Apple's ticket is on both"
# Where Gatekeeper is off it lets everything pass, and names no source.
spctl --assess --type open --context context:primary-signature -vv "$1" >"$work/dmg" 2>&1 || fail "a Mac refuses the .dmg"
spctl --assess --type execute -vv "$app" >"$work/app" 2>&1 || fail "a Mac refuses the app"
for one in dmg app; do
  grep -q '^source=Notarized Developer ID$' "$work/$one" || fail "a Mac doesn't know the $one as checked by Apple"
done
ok "a Mac takes both as checked by Apple"
# A program by itself can carry no ticket, so a Mac asks Apple.
for one in bazhen bazhen-daemon bazhen-holder bazhen-hook; do
  codesign --verify --check-notarization -R=notarized "$app/Contents/Resources/bazhen/$one" ||
    fail "Apple doesn't know $one"
done
ok "Apple knows each of Bazhen's programs"
if [ -z "$is_trial" ]; then
  is_done=yes
  exit 0
fi
said=$("$app/Contents/MacOS/Bazhen") || fail "the app's program doesn't start"
[ "$said" = loaded ] || fail "the app's program doesn't load its framework"
ok "the app starts, and loads its own framework"
is_done=yes
