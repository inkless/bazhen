#!/bin/sh
# Starts a real sshd on a Mac that exists to be thrown away, for the tests of what `ssh -L` carries
# to the daemon (crates/bazhen-daemon-bin/tests/api/forwarded.rs):
# `tests/computers/mac-sshd.sh <user>`, as root. It listens on 127.0.0.1 alone and lets <user> in,
# by a key made for this run. Started by root, it is laid out as Remote Login's is: a process of
# root's for each login, and under it one of the user's, which opens what is forwarded. launchd,
# which starts Remote Login's, has no part here.
#
# It prints the file ssh is given with -F, which then reads no other configuration. Its host is
# `here`.
#
# Nothing here ends sshd: it stops with the runner it was started on.
set -eu

if [ "$(uname)" != Darwin ] || [ "$(id -u)" -ne 0 ] || [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/computers/mac-sshd.sh starts sshd, so it runs only as root on a Mac that exists to be thrown away, as CI's are. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
if [ "$#" -ne 1 ]; then
  echo "usage: tests/computers/mac-sshd.sh <user>" >&2
  exit 2
fi
me=$1
# One free a moment ago, as the system gives it.
port=$(perl -MIO::Socket::INET -e 'print IO::Socket::INET->new(Listen => 1, LocalAddr => "127.0.0.1")->sockport')
mine=$(mktemp -d /tmp/bazhen-sshd.XXXXXX)

for key in login host; do
  ssh-keygen -q -t ed25519 -N '' -C "$key" -f "$mine/$key"
done
# StrictModes takes no keys from under /tmp, which anyone may write to.
cat > "$mine/sshd_config" <<EOT
ListenAddress 127.0.0.1
Port $port
HostKey $mine/host
AuthorizedKeysFile $mine/login.pub
StrictModes no
PidFile none
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
AllowUsers $me
EOT
printf '[127.0.0.1]:%s %s\n' "$port" "$(cat "$mine/host.pub")" > "$mine/known_hosts"
cat > "$mine/config" <<EOT
Host here
  HostName 127.0.0.1
  Port $port
  User $me
  IdentityFile $mine/login
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile $mine/known_hosts
  GlobalKnownHostsFile /dev/null
  StrictHostKeyChecking yes
  BatchMode yes
EOT
chown -R "$me" "$mine"
# sshd reads its own as root.
chown root "$mine/host"

/usr/sbin/sshd -D -e -f "$mine/sshd_config" < /dev/null > "$mine/sshd.log" 2>&1 &

tries=0
until said=$(sudo -u "$me" ssh -F "$mine/config" here true 2>&1); do
  tries=$((tries + 1))
  if [ "$tries" -ge 50 ]; then
    echo "sshd doesn't let $me in:" >&2
    echo "$said" >&2
    cat "$mine/sshd.log" >&2
    exit 1
  fi
  sleep 0.2
done
echo "$mine/config"
