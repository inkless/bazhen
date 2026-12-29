#!/bin/sh
# Tries a release's archive as a person who has just downloaded it: `tests/archive/try.sh <archive>`
# unpacks it in an empty folder, with a home of its own, and uses it. It needs nothing of a checkout,
# and beside the archive only sh, tar, and bash or curl.
set -eu

if [ ! -f /etc/bazhen-disposable-host ]; then
  echo "tests/archive/try.sh starts Bazhen, so it runs only on a host that exists to be thrown away: make test-archive. Never create /etc/bazhen-disposable-host on a machine you work on." >&2
  exit 2
fi
if [ "$#" -ne 1 ]; then
  echo "usage: tests/archive/try.sh <archive>" >&2
  exit 2
fi

# In /tmp, as a socket's path has little room, and a Mac's own TMPDIR is long.
work=$(mktemp -d /tmp/bz-try.XXXXXX)
work=$(cd "$work" && pwd -P)

fail() {
  echo "FAILED: $*" >&2
  exit 1
}
ok() {
  echo "ok: $*"
}
# Runs a command until it passes, for at most a minute.
within_a_minute() {
  tries=0
  until "$@"; do
    tries=$((tries + 1))
    [ "$tries" -lt 120 ] || return 1
    sleep 0.5
  done
}

mkdir "$work/unpacked" "$work/home" "$work/stand-in"
tar -xzf "$1" -C "$work/unpacked"
name=$(basename "$1" .tar.gz)
folder=$work/unpacked/$name
[ "$(ls "$work/unpacked")" = "$name" ] || fail "it holds $(ls "$work/unpacked"), not only $name"
files=$(cd "$folder" && for file in * .[!.]*; do if [ -e "$file" ]; then printf '%s ' "$file"; fi; done)
[ "$files" = "bazhen bazhen-daemon bazhen-holder bazhen-hook install.json licences.txt " ] ||
  fail "its folder holds $files"
ok "unpacked as $(id -un) on $(uname -sm)"

# What an agent runs in place of Claude Code: it reports through the hook, as Claude Code does.
cat >"$work/stand-in/claude" <<EOF
#!/bin/sh
case "\${1-}" in --version) echo "2.1.400 (Claude Code)"; exit 0 ;; esac
session= prev=
for arg; do [ "\$prev" = --session-id ] && session=\$arg; prev=\$arg; done
printf '{"session_id":"%s","prompt":"","prompt_id":"p-0"}' "\$session" |
  "$folder/bazhen-hook" UserPromptSubmit
echo "the stand-in runs"
exec sleep 600
EOF
chmod +x "$work/stand-in/claude"

# A person's own shell, started as they would have it, with nothing of the caller's Bazhen.
# The proxy is where nothing listens: a release's version would ask GitHub for a newer one.
nowhere=HTTPS_PROXY=http://127.0.0.1:9
cat >"$work/home/.bashrc" <<EOF
export $nowhere
PATH="$work/stand-in:$folder:\$PATH"
export PATH
echo "sum \$((40 + 2))"
EOF
cp "$work/home/.bashrc" "$work/home/.bash_profile"
cp "$work/home/.bashrc" "$work/home/.zshrc"
case "$(uname -s)" in Darwin) shell=/bin/zsh ;; *) shell=/bin/bash ;; esac
bz() {
  env -i "$nowhere" HOME="$work/home" USER="$(id -un)" LOGNAME="$(id -un)" SHELL="$shell" LANG=C.UTF-8 \
    TERM=xterm-256color PATH="$work/stand-in:$folder:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    bazhen "$@"
}

version=$(bz --version)
case "$name" in
  "bazhen-${version#bazhen }-"*) ok "$version, as the archive is named" ;;
  *) fail "it says '$version', and the archive is $name" ;;
esac

cd "$work/home"
bz start || fail "bazhen start"
page=$(bz status | sed -n 's/^page: //p')
[ -n "$page" ] || fail "bazhen status names no page: $(bz status)"
ok "started, with its page at $page"

# `get <host:port> <path>` for a system without curl.
cat >"$work/get" <<'EOF'
exec 3<>"/dev/tcp/${1%:*}/${1#*:}"
printf 'GET %s HTTP/1.1\r\nHost: %s\r\nConnection: close\r\n\r\n' "$2" "$1" >&3
IFS= read -r status <&3
case "$status" in
  *" 200 "*) ;;
  *)
    echo "$2: $status" >&2
    exit 1
    ;;
esac
while IFS= read -r line && [ "$line" != $'\r' ]; do :; done <&3
cat <&3
EOF
get() {
  if command -v curl >/dev/null; then
    curl --fail --silent --show-error "$page$1"
  else
    bash "$work/get" "${page#http://}" "$1"
  fi
}
get / >"$work/index.html" || fail "the page doesn't answer"
script=$(sed -n 's/.*src="\(\/assets\/[^"]*\.js\)".*/\1/p' "$work/index.html" | head -n 1)
[ -n "$script" ] || fail "the page names no script"
get "$script" >"$work/script.js" || fail "the page's script doesn't answer"
[ "$(wc -c <"$work/script.js")" -gt 100000 ] || fail "the page's script is cut short"
ok "the page and its script $script"

shows() {
  bz terminals screen "$1" 2>/dev/null | grep -q "$2"
}
id_in() {
  sed -n "s/.*\"$1\": *\"\([^\"]*\)\".*/\1/p" | head -n 1
}
bz shells open --json >"$work/shell.json" || fail "bazhen shells open"
shell_id=$(id_in terminalId <"$work/shell.json")
[ -n "$shell_id" ] || fail "no shell's id in $(cat "$work/shell.json")"
within_a_minute shows "$shell_id" "sum 42" || fail "the shell: $(bz terminals screen "$shell_id")"
ok "a shell"

bz agents launch claude-code --name tried || fail "bazhen agents launch"
within_a_minute shows tried "the stand-in runs" || fail "the agent: $(bz terminals screen tried)"
# Its row says so only once the hook has reported a prompt.
at_work() {
  bz agents list | grep "^tried " | grep -q "  working"
}
within_a_minute at_work || fail "the agent's report didn't arrive: $(bz agents list)"
ok "an agent, whose report arrived"

bz doctor >"$work/doctor" || fail "bazhen doctor: $(cat "$work/doctor")"
grep -q "^installed by: hand, from an archive, in $folder\$" "$work/doctor" ||
  fail "doctor doesn't say who installed it: $(cat "$work/doctor")"
# A container has no systemd to keep terminals apart, and none of these hosts has Codex.
if grep "warning:" "$work/doctor" | grep -v "warning: Codex \|warning: one terminal's "; then
  fail "doctor warns"
fi
ok "doctor finds nothing wrong"

bz agents close tried --confirm-busy || fail "bazhen agents close"
bz shells close "$shell_id" --confirm-busy || fail "bazhen shells close"
bz stop || fail "bazhen stop"
# What still runs from the folder, or from the copies in its home.
left() {
  if [ -d /proc/self ]; then
    for exe in /proc/[0-9]*/exe; do readlink "$exe" 2>/dev/null || true; done | grep "^$work/" || true
  else
    ps -axo command= | awk -v at="$work/" 'index($0, at) == 1'
  fi
}
nothing_left() {
  [ -z "$(left)" ]
}
within_a_minute nothing_left || fail "still running: $(left)"
ok "stopped, with nothing left running"
