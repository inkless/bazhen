#!/bin/sh
# Run by dpkg, as root, once the package's files are there. All it does is have AppArmor let the app,
# and nothing else, have Chromium's sandbox.
[ "$1" = configure ] || exit 0
carried=/opt/Bazhen/resources/apparmor-profile
profile=/etc/apparmor.d/io.github.bazhen.app

apparmor_status --enabled >/dev/null 2>&1 || exit 0
# An AppArmor from before such profiles, as Ubuntu 22.04's, can't read it, and needs none.
apparmor_parser --skip-kernel-load --skip-cache "$carried" >/dev/null 2>&1 || exit 0
cp "$carried" "$profile"
chmod 644 "$profile"
# In a folder that is made into a system's image, the AppArmor that runs is another's.
if command -v ischroot >/dev/null && ischroot; then exit 0; fi
apparmor_parser --replace --write-cache --skip-read-cache "$profile" ||
  echo "AppArmor didn't take $profile, so Bazhen's window may not open." >&2
exit 0
