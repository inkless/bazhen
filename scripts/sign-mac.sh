#!/bin/sh
# Signs the Mac's app, has Apple check it, and packs it in a .dmg that is signed and checked too:
#
#   scripts/sign-mac.sh <unsigned .dmg> <its SHA-256> <folder>
#
# The folder gets the signed .dmg. Where Apple takes longer than an hour, it exits with 75.
#
# This is all of ours that runs beside the certificate, so it uses nothing but macOS's own programs. What
# they say goes to a file and never to the log, as most of them name who the certificate is for: only
# `say` and `quote` below reach the log. It needs, in its environment, the five of SECRETS.
set +x -eu
SECRETS="CSC_LINK CSC_KEY_PASSWORD APPLE_API_KEY_P8 APPLE_API_KEY_ID APPLE_API_ISSUER"
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
xcrun=/usr/bin/xcrun

if [ "$#" -ne 3 ]; then
  echo "usage: scripts/sign-mac.sh <unsigned .dmg> <its SHA-256> <folder>" >&2
  exit 2
fi
unsigned=$1 due=$2 folder=$3
jit=$(cd "$(dirname "$0")/.." && pwd)/release/mac/jit.plist
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/sign-mac.XXXXXX")
keychain=$work/release.keychain-db
exec 3>&1 </dev/null >"$work/said" 2>&1

name='' team='' doing="starting" is_said='' is_done='' signed=0

# A sentence of this script's own.
say() {
  printf '%s\n' "$*" >&3
}
# What Apple wrote, cut short, and so that GitHub takes no line of it for a command. Not where it may have
# a part of the name: a part of one or two letters counts as a word of its own, as else it is in every
# line. With a letter in either that has no place in ASCII, a name can be written in many ways, so then
# no line is shown.
quote() {
  is_shown=yes
  line=$(printf '%s' "$1" | tr '\n' ' ')
  if printf '%s' "$name$line" | LC_ALL=C grep -q '[^ -~]'; then is_shown=; fi
  for part in $(printf '%s' "$name" | tr "'-" '  ') "$(printf '%s' "$name" | tr -d " '-")" "$team"; do
    case "$part" in
      ???*) how=-qiF ;;
      *) how=-qiwF ;;
    esac
    if printf '%s' "$line" | grep "$how" -e "$part"; then is_shown=; fi
  done
  if [ -n "$is_shown" ]; then
    say "  $(printf '%s' "$line" | cut -c 1-300 | sed 's/::/: :/g; s/::/: :/g; s/#/# /g')"
  else
    say "  (A line isn't shown, as it may name somebody.)"
  fi
}
stop() {
  say "$*"
  is_said=yes
  exit 1
}

closes_keychain() {
  if [ -e "$keychain" ]; then security delete-keychain "$keychain" || rm -f "$keychain"; fi
  rm -f "$work/certificate.p12" "$work/password"
}
finish() {
  code=$?
  # After a fault of the shell's own a Mac's sh comes here with 0.
  if [ "$code" -eq 0 ] && [ -z "$is_done" ]; then code=1; fi
  trap - EXIT
  set +e
  closes_keychain
  rm -f "$work/key.p8"
  if [ -d "$work/mount" ]; then hdiutil detach "$work/mount" -force; fi
  case "$code$is_said" in
    0 | 75 | *yes) ;;
    *) say "It stopped while $doing, with $code. What the tool said isn't shown here." ;;
  esac
  exit "$code"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM

# A tool may write to a terminal past every redirection.
if (: >/dev/tty) 2>/dev/null; then stop "It runs only where there is no terminal, as in a workflow."; fi

missing=
for one in $SECRETS; do
  eval "value=\${$one:-}"
  [ -n "$value" ] || missing="$missing $one"
done
[ -z "$missing" ] || stop "Not there:$missing. Nothing was signed, and Apple wasn't asked."
# Whoever pasted them may have pasted the end of a line too, which `$()` takes off.
certificate=$CSC_LINK password=$(printf '%s' "$CSC_KEY_PASSWORD") key=$APPLE_API_KEY_P8
key_id=$(printf '%s' "$APPLE_API_KEY_ID") issuer=$(printf '%s' "$APPLE_API_ISSUER")
# No program that is started below gets them.
unset value CSC_LINK CSC_KEY_PASSWORD APPLE_API_KEY_P8 APPLE_API_KEY_ID APPLE_API_ISSUER

doing="looking at the .dmg"
is=$(shasum -a 256 "$unsigned" | cut -d ' ' -f 1)
[ "$is" = "$due" ] || stop "The .dmg isn't the one that was handed over: it has $is, not $due."

doing="reading the certificate"
unpacks_certificate() {
  printf '%s' "$password" >"$work/password"
  printf '%s' "$certificate" | base64 --decode >"$work/certificate.p12"
}
unpacks_certificate
openssl pkcs12 -in "$work/certificate.p12" -clcerts -nokeys -passin "file:$work/password" \
  -out "$work/certificate.pem" || stop "CSC_KEY_PASSWORD doesn't open what is in CSC_LINK."
closes_keychain
of_certificate() {
  openssl x509 -in "$work/certificate.pem" -noout "$@"
}
subject=$(of_certificate -subject -nameopt multiline,utf8,-esc_msb | sed -n 's/^ *commonName *= //p')
case "$subject" in
  "Developer ID Application: "*" ("*")") ;;
  *) stop "The certificate isn't one for a Developer ID Application." ;;
esac
team=${subject##*\(} team=${team%)}
name=${subject#*: } name=${name% \(*}
identity=$(of_certificate -fingerprint -sha1 | sed 's/.*=//; s/://g')
ends=$(of_certificate -enddate | sed 's/.*=//; s/ [0-9]*:[0-9:]* / /; s/ GMT//; s/  */ /g')
of_certificate -checkend 0 ||
  stop "The Mac's certificate ended on $ends. Make the new one first. Nothing was signed."
sentence="The Mac's certificate ends on $ends."
of_certificate -checkend $((45 * 24 * 60 * 60)) ||
  sentence="**$sentence Make the new one before the next release.**"
say "$sentence"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$sentence" >>"$GITHUB_STEP_SUMMARY"; fi

# A keychain of this run's own, which is there only while something is signed.
opens_keychain() {
  doing="putting the certificate in a keychain"
  own=$(openssl rand -hex 24)
  security create-keychain -p "$own" "$keychain"
  security set-keychain-settings "$keychain"
  security unlock-keychain -p "$own" "$keychain"
  unpacks_certificate
  security import "$work/certificate.p12" -k "$keychain" -f pkcs12 -P "$password" -T /usr/bin/codesign
  rm "$work/certificate.p12" "$work/password"
  # Else a window asks whether codesign may use the key.
  security set-key-partition-list -S apple-tool:,apple: -s -k "$own" "$keychain"
  security list-keychains -d user | xargs security list-keychains -d user -s "$keychain"
}

# `signs <path> <option of codesign>...`
signs() {
  path=$1
  shift
  doing="signing ${path#"$work/"}"
  # The time comes from a server of Apple's, which may not answer at once.
  for pause in 5 20 0; do
    if codesign --force --sign "$identity" --keychain "$keychain" --timestamp "$@" "$path"; then
      signed=$((signed + 1))
      return
    fi
    sleep "$pause"
  done
  stop "codesign didn't sign ${path#"$work/"}."
}

# From the inside out, as each signature covers what is in it.
signs_app() {
  for program in bazhen bazhen-daemon bazhen-holder bazhen-hook; do
    signs "$1/Contents/Resources/bazhen/$program" --options runtime
  done
  find "$1/Contents/Frameworks" -type f ! -path '*.app/Contents/MacOS/*' >"$work/files"
  while IFS= read -r file; do
    case "$file" in
      *.framework/Versions/*/*/*) ;;
      # The framework's own, which is signed with it.
      *.framework/Versions/*/*) continue ;;
    esac
    case "$(file -b "$file")" in Mach-O*) signs "$file" --options runtime ;; esac
  done <"$work/files"
  find "$1/Contents/Frameworks" -depth -type d \( -name '*.framework' -o -name '*.app' \) >"$work/bundles"
  while IFS= read -r bundle; do
    case "$bundle" in
      # Those that run a page's code.
      *" (Renderer).app" | *" (GPU).app") signs "$bundle" --options runtime --entitlements "$jit" ;;
      *) signs "$bundle" --options runtime ;;
    esac
  done <"$work/bundles"
  signs "$1" --options runtime --entitlements "$jit"
  doing="looking at the signatures"
  codesign --verify --deep --strict "$1"
}

notary() {
  "$xcrun" notarytool "$@" --key "$work/key.p8" --key-id "$key_id" --issuer "$issuer" \
    --output-format json
}
answer() {
  plutil -extract "$1" raw -o - "$work/answer"
}

# `asks <file> <app or .dmg> <what is signed in it>`: has Apple check the file, and waits for an hour.
asks() {
  doing="sending the $2 to Apple"
  if ! notary submit "$1" >"$work/answer"; then
    if grep -qi agreement "$work/said" "$work/answer"; then
      stop "Apple wants a new agreement accepted first, at developer.apple.com."
    fi
    stop "Apple didn't take the $2: look at the three APPLE_API_… and at Apple's system status."
  fi
  id=$(answer id | tr -cd '0-9a-f-')
  say "The $2 is with Apple, as $id."
  doing="waiting for Apple"
  notary wait "$id" --timeout 1h || true
  notary info "$id" >"$work/answer"
  case "$(answer status)" in
    Accepted) say "Apple said yes to the $2." ;;
    "In Progress")
      say "Apple hasn't answered about the $2 yet. Nothing is wrong. Its ticket will be under" \
        "$(codesign -d -vvv "$3" 2>&1 | sed -n 's/^CDHash=//p')."
      exit 75
      ;;
    *)
      notary log "$id" "$work/reasons"
      mv "$work/reasons" "$work/answer"
      say "Apple said no to the $2:"
      at=0
      while why=$(answer "issues.$at.message"); do
        quote "$(answer "issues.$at.path"): $why"
        at=$((at + 1))
      done
      stop "Mend that, and sign anew."
      ;;
  esac
}

staples() {
  doing="stapling Apple's ticket"
  for pause in 10 30 60 0; do
    if "$xcrun" stapler staple "$1" && "$xcrun" stapler validate "$1"; then return; fi
    sleep "$pause"
  done
  stop "Apple said yes, but its ticket isn't there yet. Try again later."
}

printf '%s\n' "$key" >"$work/key.p8"
doing="unpacking the .dmg"
# The window's look comes along, in the .dmg's hidden files.
mkdir "$work/mount"
hdiutil attach "$unsigned" -readonly -nobrowse -noautoopen -mountpoint "$work/mount"
ditto "$work/mount" "$work/volume"
hdiutil detach "$work/mount" -force
rmdir "$work/mount"
app=$work/volume/Bazhen.app

opens_keychain
signs_app "$app"
closes_keychain
say "The app is signed, with $signed signatures."
doing="packing the app"
ditto -c -k --keepParent "$app" "$work/app.zip"
asks "$work/app.zip" app "$app"
staples "$app"

doing="making the .dmg"
dmg=$work/$(basename "$unsigned")
makes_dmg() {
  hdiutil create -volname Bazhen -fs APFS -format UDZO -srcfolder "$work/volume" -ov "$dmg"
}
# It fails at times, while something else looks at the new disk.
makes_dmg || { sleep 10 && makes_dmg; }
opens_keychain
signs "$dmg"
closes_keychain
asks "$dmg" .dmg "$dmg"
staples "$dmg"
mkdir -p "$folder"
mv "$dmg" "$folder/"
say "Signed, and checked by Apple: ${dmg##*/}, $(shasum -a 256 "$folder/${dmg##*/}" | cut -d ' ' -f 1)"
is_done=yes
