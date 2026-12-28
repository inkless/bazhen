#!/bin/sh
# Makes a second computer inside a host that exists to be thrown away, and runs a command as the
# first one's person: `tests/computers/other.sh <user> <command>…`, as root. The other computer is
# the user `other`, with a home and a Bazhen of its own, reached by ssh on 127.0.0.1 alone, by keys
# made for this run. It is for `make test-computers`, and for any suite that needs two computers.
#
# The command finds, in its environment:
#   BZ_OTHER_SSH_CONFIG  what ssh is given with -F, which then reads no other configuration. It has
#                        two hosts: `other`, and `other-held`, whose key is held to one command.
#   BZ_OTHER_PROGRAMS    the directory the other computer runs Bazhen's programs from, which <user>
#                        may write: `release/` and `release-holder/`, as they stand in target/.
# Its Bazhen is configured for port 7911, named Mac, and lets nobody in unpaired. The command starts
# it, by `ssh -F "$BZ_OTHER_SSH_CONFIG" other bazhen start`.
#
# Nothing here ends sshd: it stops with the container, or the runner, it was started in.
set -eu

if [ "$(id -u)" -ne 0 ] || [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/computers/other.sh makes a user and starts sshd, so it runs only as root on a host that exists to be thrown away: make test-real ARGS=computers. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
if [ "$#" -lt 2 ]; then
  echo "usage: tests/computers/other.sh <user> <command>..." >&2
  exit 2
fi
me=$1
shift
port=2222
programs=/opt/bazhen-other
# Of the user's own, as ssh refuses a key others may read.
mine=$(mktemp -d /tmp/bazhen-other.XXXXXX)

useradd --create-home --shell /bin/bash other
# Unlocked, with no password that fits: sshd lets no locked account in, whatever its key.
usermod --password '*' other
install -d -o "$me" "$programs"

for key in free held host; do
  ssh-keygen -q -t ed25519 -N '' -C "$key" -f "$mine/$key"
done
install -d -o other -g other -m 700 /home/other/.ssh
{
  cat "$mine/free.pub"
  printf 'restrict,command="bazhen remote app" '
  cat "$mine/held.pub"
} > /home/other/.ssh/authorized_keys

# What a person's startup file may well do: print something, in the way of what ssh runs.
cat > /home/other/.bashrc <<EOF
echo "Welcome to the other computer"
PATH=$programs/release:\$PATH
EOF
install -d -o other -g other /home/other/.config /home/other/.config/bazhen
cat > /home/other/.config/bazhen/config.toml <<EOF
[daemon]
port = 7911

[web]
pairing = "always"

[computer]
name = "Mac"
EOF
chown -R other:other /home/other

cat > "$mine/sshd_config" <<EOF
ListenAddress 127.0.0.1
Port $port
HostKey $mine/host
PidFile none
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
AllowUsers other
EOF
mkdir -p /run/sshd
/usr/sbin/sshd -D -e -f "$mine/sshd_config" 2> "$mine/sshd.log" &

printf '[127.0.0.1]:%s %s\n' "$port" "$(cat "$mine/host.pub")" > "$mine/known_hosts"
host() {
  cat <<EOF
Host $1
  HostName 127.0.0.1
  Port $port
  User other
  IdentityFile $mine/$2
  IdentitiesOnly yes
  IdentityAgent none
  UserKnownHostsFile $mine/known_hosts
  GlobalKnownHostsFile /dev/null
  StrictHostKeyChecking yes
  BatchMode yes
EOF
}
{
  host other free
  host other-held held
} > "$mine/config"
chown -R "$me" "$mine"
# sshd reads its own as root.
chown root "$mine/host"

tries=0
until runuser -u "$me" -- ssh -F "$mine/config" other true > /dev/null 2>&1; do
  tries=$((tries + 1))
  if [ "$tries" -ge 50 ]; then
    echo "the other computer's sshd doesn't let $me in:" >&2
    cat "$mine/sshd.log" >&2
    exit 1
  fi
  sleep 0.2
done

home=$(getent passwd "$me" | cut -d: -f6)
status=0
runuser -u "$me" -- env HOME="$home" USER="$me" LOGNAME="$me" \
  BZ_OTHER_SSH_CONFIG="$mine/config" BZ_OTHER_PROGRAMS="$programs" "$@" || status=$?
[ "$status" -eq 0 ] || cat "$mine/sshd.log" >&2
exit "$status"
