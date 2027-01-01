#!/bin/sh
# Makes a certificate for somebody who doesn't exist, as Keychain Access exports one, in base64:
# `tests/signed/certificate.sh <file> <name> <team> <password> <openssl> <option>...`, on a Mac.
set -eu
to=$1 subject="/CN=Developer ID Application: $2 ($3)/OU=$3/O=$2/C=US" password=$4 openssl=$5
shift 5
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/certificate.XXXXXX")
cat >"$work/config" <<'END'
[req]
distinguished_name = whose
[whose]
[signs]
basicConstraints = critical, CA:false
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
END
"$openssl" req -x509 -newkey rsa:2048 -nodes -utf8 -subj "$subject" -keyout "$work/key" \
  -out "$work/cert" -config "$work/config" -extensions signs "$@" 2>"$work/said"
/usr/bin/openssl pkcs12 -export -inkey "$work/key" -in "$work/cert" -passout "pass:$password" -out "$work/p12"
base64 -i "$work/p12" >"$to"
rm -r "$work"
