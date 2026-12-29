#!/bin/sh
# Run by dpkg, as root, once the package's files are gone: takes away what after-install.sh added. A
# Bazhen the app set up is the person's own, and runs on.
case "$1" in remove | purge) ;; *) exit 0 ;; esac
profile=/etc/apparmor.d/io.github.bazhen.app
[ -f "$profile" ] || exit 0

if apparmor_status --enabled >/dev/null 2>&1 && ! { command -v ischroot >/dev/null && ischroot; }; then
  apparmor_parser --remove "$profile" || true
fi
rm -f "$profile"
exit 0
