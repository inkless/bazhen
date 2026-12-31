#!/bin/sh
# Tries scripts/sign-mac.sh on a Mac without a certificate of Apple's: with one made here, for a person
# who doesn't exist, and with a stand-in for Apple. It sees each refusal, and that the name is in no
# output, whatever fails. `tests/signed/try.sh` takes nothing.
set -eu
cd "$(dirname "$0")/../.."
if [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/signed/try.sh changes the keychains it finds, so it runs only on a Mac that is thrown away. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/try-sign.XXXXXX")
fail() {
  echo "FAILED: $*" >&2
  exit 1
}
ok() {
  echo "ok: $*"
}

name="Zoë Quarrystone" team=MADEUP4242
password="six random words of a person" key=key-of-the-trial key_id=ID-OF-THE-KEY issuer=ISSUER-OF-THE-KEY
# `certificate <file> <name> <openssl> <option>...`: makes a .p12 as Keychain Access exports one, in base64.
certificate() {
  to=$1 subject="/CN=Developer ID Application: $2 ($team)/OU=$team/O=$2/C=US" openssl=$3
  shift 3
  "$openssl" req -x509 -newkey rsa:2048 -nodes -utf8 -subj "$subject" -keyout "$work/key" \
    -out "$work/cert" -config "$work/config" -extensions signs "$@" 2>"$work/openssl"
  /usr/bin/openssl pkcs12 -export -inkey "$work/key" -in "$work/cert" -passout "pass:$password" -out "$work/p12"
  base64 -i "$work/p12" >"$to"
}
cat >"$work/config" <<'END'
[req]
distinguished_name = whose
[whose]
[signs]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
END
certificate "$work/good" "$name" /usr/bin/openssl -days 365
certificate "$work/soon" "$name" /usr/bin/openssl -days 30
certificate "$work/ended" "$name" "$(brew --prefix openssl@3)/bin/openssl" \
  -not_before 20250101000000Z -not_after 20260101000000Z

# The stand-in for Apple takes any option. The real tool has to know those the script gives it.
for asked in submit wait info log; do
  xcrun notarytool "$asked" --help >"$work/help" 2>&1 || fail "notarytool has no $asked"
  for option in --key --key-id --issuer --output-format; do
    grep -qwF -e "$option" "$work/help" || fail "notarytool $asked doesn't know $option"
  done
  [ "$asked" != wait ] || grep -qwF -e --timeout "$work/help" || fail "notarytool wait doesn't know --timeout"
done
ok "the real notarytool knows what it is asked with"

tests/signed/stand-in.sh "$work/Bazhen-0.0.1-arm64.dmg"
dmg=$work/Bazhen-0.0.1-arm64.dmg
sum=$(shasum -a 256 "$dmg" | cut -d ' ' -f 1)

# The script asks the stand-in in place of Apple; all else in it is as a release has it.
mkdir -p "$work/tree/scripts" "$work/tree/release"
cp -R release/mac "$work/tree/release/mac"
sign=$work/tree/scripts/sign-mac.sh
sed "s|^xcrun=.*|xcrun=$PWD/tests/signed/xcrun.sh|" scripts/sign-mac.sh >"$sign"
[ "$(diff scripts/sign-mac.sh "$sign" | grep -c '^>')" = 1 ] || fail "the stand-in isn't in the script"
chmod +x "$sign"
export APPLE_SAYS="$work/says" APPLE_HEARD="$work/heard"

keychains() {
  security list-keychains -d user
}
before=$(keychains)

# What a log may not have: the name, its parts, the team, the name or the .p12 as base64, and the other
# secrets.
names_in() {
  LC_ALL=C grep -aiF -e Quarrystone -e "$team" -e "$(printf '%s' "$name" | base64)" \
    -e "$(head -c 40 "$work/good")" -e "$password" -e "$key" -e "$key_id" -e "$issuer" "$1" ||
    LC_ALL=C grep -aiE 'zo([^ -~]|e( |$))' "$1"
}

# `runs <exit> <what it says> [VAR=value]...`: the script, with the good secrets but for those given. It
# holds for each run: no name, no secret handed on, and no keychain left.
folder=$work/folder
runs() {
  due=$1 says=$2
  shift 2
  : >"$APPLE_HEARD"
  : >"$APPLE_HEARD.env"
  : >"$work/summary"
  touch "$work/started"
  code=0
  env CSC_LINK="$(cat "$work/good")" CSC_KEY_PASSWORD="$password" APPLE_API_KEY_P8="$key" \
    APPLE_API_KEY_ID="$key_id" APPLE_API_ISSUER="$issuer" \
    GITHUB_STEP_SUMMARY="$work/summary" "$@" \
    "$sign" "$dmg" "$sum" "$folder" >"$work/log" 2>&1 || code=$?
  # The log, the run's summary and the files' names are what anyone gets to see.
  if [ -e "$folder" ]; then find "$folder" >>"$work/summary"; fi
  for public in log summary; do
    if names_in "$work/$public" >/dev/null; then fail "the name or a secret is in the $public"; fi
  done
  sed 's/^/    /' "$work/log"
  # The certificate is made up, so what the tools said may be seen here.
  if [ "$code" -ne "$due" ]; then
    find "${RUNNER_TEMP:-/tmp}" -path '*/sign-mac.*/said' -newer "$work/started" -exec tail -n 40 {} + >&2
    fail "it ended with $code, not $due"
  fi
  grep -qF -e "$says" "$work/log" || fail "it doesn't say: $says"
  if grep -qF -e "$password" -e "$key" -e "$(head -c 40 "$work/good")" "$APPLE_HEARD.env"; then
    fail "a program it started had a secret in its environment"
  fi
  [ "$(keychains)" = "$before" ] || fail "a keychain is left: $(keychains)"
  left=$(find "${RUNNER_TEMP:-/tmp}"/sign-mac.* \( -name '*.keychain-db' -o -name '*.p12' -o -name password -o -name key.p8 \))
  [ -z "$left" ] || fail "a secret is left: $left"
}
asked_nothing() {
  [ ! -s "$APPLE_HEARD" ] || fail "Apple was asked: $(cat "$APPLE_HEARD")"
}
anew() {
  rm -rf "$folder"
}

echo yes >"$APPLE_SAYS"
for one in CSC_LINK CSC_KEY_PASSWORD APPLE_API_KEY_P8 APPLE_API_KEY_ID APPLE_API_ISSUER; do
  runs 1 "Not there: $one. Nothing was signed" "$one="
  asked_nothing
done
ok "a missing secret is named, and stops it"

good=$sum
sum=$(printf '%064d' 0)
runs 1 "isn't the one that was handed over"
asked_nothing
sum=$good
ok "another .dmg than the one handed over is refused"

anew
runs 1 "CSC_KEY_PASSWORD doesn't open" CSC_KEY_PASSWORD=another
runs 1 "certificate ended on Jan 1 2026" CSC_LINK="$(cat "$work/ended")"
asked_nothing
ok "a wrong password and an ended certificate are refused"

anew
echo later >"$APPLE_SAYS"
runs 75 "Make the new one before the next release" CSC_LINK="$(cat "$work/soon")"
grep -q "Apple hasn't answered about the app yet. Nothing is wrong. Its ticket will be under [0-9a-f]\{40\}\.$" "$work/log" ||
  fail "it doesn't say that it waited, and for what"
[ ! -e "$folder" ] || fail "it handed on something that Apple hasn't checked"
ok "a slow answer is no fault"

# `refused <name> <what Apple writes of it>`: a no, for a certificate with that name.
echo no >"$APPLE_SAYS"
refused() {
  certificate "$work/other" "$1" /usr/bin/openssl -days 365
  export APPLE_WRITES="$2"
  anew
  runs 1 "A line isn't shown, as it may name somebody." CSC_LINK="$(cat "$work/other")"
  if grep -qF -e "$2" "$work/log"; then fail "it shows the name as Apple writes it: $2"; fi
}
refused "Zoë Müller" "Signed by Zoe Mueller."
refused "Eva Quarry-Stone" "Signed by Quarry Stone, E."
refused "Xi O'Wu" "Signed by xiowu."
refused "Eva A Quarrystone" "Signed by QUARRYSTONE."
grep -q "Bazhen.app/one: The signature of the binary is invalid." "$work/log" || fail "it hides a reason that names nobody"
grep -q "Bazhen.app/three: : : :error: :This" "$work/log" || fail "it doesn't show the third reason"
if grep -qE '::|##' "$work/log"; then fail "GitHub would take a line for a command"; fi
ok "a no is shown with its reasons, but not the one with the name"

anew
echo yes >"$APPLE_SAYS"
line_end="
"
runs 0 "Signed, and checked by Apple" CSC_KEY_PASSWORD="$password$line_end" APPLE_API_KEY_ID="$key_id$line_end"
grep -q -e "--key-id $key_id --issuer $issuer" "$APPLE_HEARD" || fail "the key's id came with the end of a line"
grep -q "^The Mac's certificate ends on " "$work/summary" || fail "the summary doesn't say when it ends"
tests/signed/look.sh "$folder/${dmg##*/}"
ok "signed whole"
cat >"$work/halfway" <<'END'
s/^count=0$/: "${nothing:?}"/
END
sed -f "$work/halfway" tests/signed/look.sh >"$work/look.sh"
if sh "$work/look.sh" "$folder/${dmg##*/}" >"$work/looked" 2>&1; then fail "a look that stopped halfway ends well"; fi
grep -q "FAILED: it stopped halfway" "$work/looked" || fail "it doesn't say that the look stopped: $(cat "$work/looked")"
ok "a look that stops halfway fails"

# `breaks_line`: puts the second line of its input for the first in the script.
cp "$sign" "$work/whole"
breaks_line() {
  IFS= read -r from
  IFS= read -r to
  FROM=$from TO=$to perl -pe 's/^\Q$ENV{FROM}\E$/$ENV{TO}/' "$work/whole" >"$sign"
  if cmp -s "$sign" "$work/whole"; then fail "nothing was broken: $from"; fi
  anew
}

# What look.sh is to catch, first in a copy of the app that is packed again.
looks() {
  what=$1 says=$2
  if tests/signed/look.sh "$3" >"$work/looked" 2>&1; then fail "$what: nobody noticed"; fi
  grep -qF -e "$says" "$work/looked" || fail "$what: $(cat "$work/looked")"
  if names_in "$work/looked" >/dev/null; then fail "$what: the name is in what look.sh says"; fi
  ok "$what: $(tail -n 1 "$work/looked")"
}
mkdir "$work/whole.dmg"
hdiutil attach -quiet "$folder/${dmg##*/}" -readonly -nobrowse -mountpoint "$work/whole.dmg"
ditto "$work/whole.dmg" "$work/volume"
hdiutil detach -quiet "$work/whole.dmg"
packs() {
  hdiutil create -quiet -volname Bazhen -fs APFS -srcfolder "$work/volume" -ov "$work/broken.dmg"
}
holder=$work/volume/Bazhen.app/Contents/Resources/bazhen/bazhen-holder
packs
looks "a .dmg without a signature" "the .dmg's signature doesn't hold" "$work/broken.dmg"
cp "$holder" "$work/holder"
printf 'x' | dd of="$holder" bs=1 seek=20000 conv=notrunc 2>/dev/null
packs
codesign --sign - "$work/broken.dmg"
looks "a program changed after signing" "the app's signature doesn't hold" "$work/broken.dmg"
cp "$work/holder" "$holder"
codesign --remove-signature "$holder"
packs
codesign --sign - "$work/broken.dmg"
looks "a program whose signature is gone" "the app's signature doesn't hold" "$work/broken.dmg"

# Then by a script that signs one kind of them otherwise.
breaks_line <<'END'
    signs "$1/Contents/Resources/bazhen/$program" --options runtime
    :
END
runs 0 "with 4 signatures"
looks "programs left as they were" "isn't signed by the certificate" "$folder/${dmg##*/}"
breaks_line <<'END'
    signs "$1/Contents/Resources/bazhen/$program" --options runtime
    signs "$1/Contents/Resources/bazhen/$program"
END
runs 0 "Signed, and checked"
looks "programs without the hardened runtime" "has no hardened runtime" "$folder/${dmg##*/}"
breaks_line <<'END'
    signs "$1/Contents/Resources/bazhen/$program" --options runtime
    signs "$1/Contents/Resources/bazhen/$program" --options runtime --timestamp=none
END
runs 0 "Signed, and checked"
looks "programs without a timestamp" "has no timestamp" "$folder/${dmg##*/}"
breaks_line <<'END'
    signs "$1/Contents/Resources/bazhen/$program" --options runtime
    signs "$1/Contents/Resources/bazhen/$program" --options runtime --entitlements "$jit"
END
runs 0 "Signed, and checked"
looks "programs that may do too much" "is entitled to com.apple.security.cs.allow-jit, not to nothing" "$folder/${dmg##*/}"

# Ends nobody planned for, each with the name in what is said of it.
breaks_line <<'END'
  hdiutil create -volname Bazhen -fs APFS -format UDZO -srcfolder "$work/volume" -ov "$dmg"
  codesign -d -vvv "$app"; false
END
runs 1 "It stopped while making the .dmg, with 1."
breaks_line <<'END'
  signs "$1" --options runtime --entitlements "$jit"
  signs "$1" --options nonsense
END
runs 1 "codesign didn't sign"
breaks_line <<'END'
doing="packing the app"
doing="packing the app"; : "${nothing:?$subject}"
END
runs 1 "It stopped while packing the app"
ok "whatever fails halfway, no keychain is left, and none of the tools' words is shown"

# A tool can write to a terminal in spite of all that, so there may be none.
cp "$work/whole" "$sign"
script -q "$work/typed" "$sign" "$dmg" "$sum" "$folder" </dev/null >"$work/log" 2>&1 || true
grep -q "only where there is no terminal" "$work/typed" || fail "it runs in a terminal"
ok "it doesn't run in a terminal"

# That the look for the name finds one: each way to write it, and a tool's words let into the log.
for one in "$name" "by zoë q" "by Zoë" "by Zoe" "QUARRYSTONE" "($team)" "$(printf '%s' "$name" | base64)" \
  "$(head -c 60 "$work/good")" "$password" "$key" "$key_id" "$issuer"; do
  echo "x $one" >"$work/log"
  names_in "$work/log" >/dev/null || fail "this isn't found in a log: $one"
done
breaks_line <<'END'
exec 3>&1 </dev/null >"$work/said" 2>&1
exec 3>&1
END
cp "$sign" "$work/whole"
breaks_line <<'END'
doing="packing the app"
codesign -d -vvv "$app"
END
env CSC_LINK="$(cat "$work/good")" CSC_KEY_PASSWORD="$password" APPLE_API_KEY_P8="$key" \
  APPLE_API_KEY_ID="$key_id" APPLE_API_ISSUER="$issuer" "$sign" "$dmg" "$sum" "$folder" >"$work/log" 2>&1 || true
names_in "$work/log" >/dev/null || fail "the name isn't found where it is"
ok "a name or a secret in the log would be found"
