#!/bin/sh
# What the AppImage starts. Bazhen's window never opens without Chromium's sandbox, which needs user
# namespaces. A system may keep those to installed apps, as Ubuntu does since 23.10, and then this says
# so to whoever started it by a double click.
here=$(dirname "$(readlink -f "$0")")
app=$here/bazhen-desktop

looks_refused() {
  [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ] ||
    ! unshare --user --map-root-user true 2>/dev/null
}
looks_refused || exec "$app" "$@"

# It may be allowed all the same, by a profile of the person's own for this app. Only the app can
# tell: without its sandbox Chromium ends itself by a signal, before any window.
started=$(date +%s)
"$app" "$@"
ended=$?
if [ "$ended" -lt 128 ] || [ $(($(date +%s) - started)) -gt 10 ]; then exit "$ended"; fi

address=github.com/inkless/bazhen/releases
link=$address
if command -v dpkg >/dev/null; then
  title="This computer needs the .deb"
  before="Bazhen keeps its window in a sandbox, and this system allows that only to an installed app. Install Bazhen's .deb in place of this AppImage: "
  after=". Nothing you have in Bazhen is lost."
else
  title="This system doesn't allow Bazhen's sandbox"
  before="Bazhen doesn't open without it."
  link='' address='' after=''
fi
printf '%s\n%s\n' "$title" "$before$address$after" >&2
if command -v zenity >/dev/null; then
  [ -z "$link" ] || link="<a href=\"https://$address\">$address</a>"
  zenity --error --title=Bazhen --width=420 --text="<b>$title</b>

$before$link$after"
elif command -v kdialog >/dev/null; then
  kdialog --title Bazhen --error "$title

$before$address$after"
elif command -v notify-send >/dev/null; then
  notify-send --app-name=Bazhen --urgency=critical "$title" "$before$address$after"
elif command -v xmessage >/dev/null; then
  xmessage -center "$title

$before$address$after"
fi
exit 1
