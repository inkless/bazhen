#!/bin/sh
# Installs Bazhen on Linux or a Mac, for whoever runs it. It asks nothing, needs no password, and does this:
#
#   1. looks whether a release runs on this computer, and whether a Bazhen is here already;
#   2. gets Bazhen's newest release for it from GitHub, and compares it with the checksum there;
#   3. unpacks it into a folder in your home folder, runs `bazhen install` from there, and removes the folder.
#
# `bazhen install` puts Bazhen into ~/.local/share/bazhen-versions, with a link at ~/.local/bin/bazhen. Nothing
# outside your home folder is written, and none of your shell's startup files. From then on `bazhen update`
# keeps it up to date. It is all in one function, called in the last line: half of this file does nothing.

main() {
  set -eu
  releases=https://github.com/inkless/bazhen/releases
  own=${HOME-}/.local/share/bazhen-versions/current/bazhen

  fail() {
    printf '%s\n' "$@" >&2
    exit 1
  }

  # Bazhen's own rule: agents don't install or update it.
  if [ -n "${BAZHEN_AGENT_ID-}${CLAUDECODE-}${CODEX_THREAD_ID-}${OPENCODE_TERMINAL-}${AI_AGENT-}" ]; then
    fail "Only the person can do that: ask them." "Are you the person? Type it in a terminal of your own."
  fi
  if [ "$(id -u)" = 0 ]; then
    fail "Bazhen belongs to one account and never needs root. Run this as yourself, without sudo."
  fi
  case ${HOME-} in
    /*) [ -d "$HOME" ] || fail "Your home folder, $HOME, isn't there." ;;
    *) fail "HOME doesn't name your home folder." ;;
  esac

  case "$(uname -s) $(uname -m)" in
    "Linux x86_64") system=x86_64-unknown-linux-gnu ;;
    "Linux aarch64") system=aarch64-unknown-linux-gnu ;;
    "Darwin arm64") system=aarch64-apple-darwin ;;
    "Darwin x86_64")
      # What a Mac with Apple silicon says too, in a terminal that runs under Rosetta.
      [ "$(sysctl -n hw.optional.arm64 2>/dev/null || :)" = 1 ] ||
        fail "Bazhen needs a Mac with Apple silicon, and this one has an Intel processor."
      system=aarch64-apple-darwin
      ;;
    *) fail "There is no release of Bazhen for this kind of computer: $(uname -s) $(uname -m)." ;;
  esac
  case $system in
    *-linux-*)
      command -v getconf >/dev/null ||
        fail "This can't tell which C library this Linux has, as getconf isn't here. Install it, then run this again."
      # "glibc 2.35". Another C library has no such answer.
      libc=$(getconf GNU_LIBC_VERSION 2>/dev/null || :)
      case $libc in
        "glibc 2."*) ;;
        *) fail "Bazhen needs a Linux with glibc, which this one doesn't have." ;;
      esac
      minor=${libc#glibc 2.}
      # As scripts/program-needs.ts holds each release to.
      [ "${minor%%.*}" -ge 34 ] ||
        fail "Bazhen needs glibc 2.34 or newer, as Ubuntu 22.04 and Debian 12 have it. This system has $libc."
      # A 32-bit system may run on a 64-bit kernel, as on some Raspberry Pis.
      [ "$(getconf LONG_BIT)" = 64 ] || fail "Bazhen needs a 64-bit system, and this one has 32 bits."
      ;;
  esac

  for tool in curl tar gzip; do
    command -v "$tool" >/dev/null || fail "This needs $tool, which isn't here. Install it, then run this again."
  done
  if command -v sha256sum >/dev/null; then
    sha256() { sha256sum; }
  elif command -v shasum >/dev/null; then
    sha256() { shasum -a 256; }
  else
    fail "This needs sha256sum or shasum, and neither is here. Install one, then run this again."
  fi

  # A Bazhen that somebody else installed stays, and is kept up to date their way.
  if [ ! -e "$own" ]; then
    on_path=$(command -v bazhen || :)
    for there in "$on_path" "$HOME/.local/bin/bazhen" "$HOME/.cargo/bin/bazhen" \
      /opt/homebrew/bin/bazhen /home/linuxbrew/.linuxbrew/bin/bazhen; do
      if [ ! -x "$there" ] || [ -d "$there" ]; then continue; fi
      leads_to=$(readlink -f "$there" 2>/dev/null || printf '%s' "$there")
      case $leads_to in
        */target/*/bazhen)
          fail "The Bazhen here is built from its source, in ${leads_to%/target/*}. Nothing was installed." \
            "To go from that to a release:" \
            "  https://github.com/inkless/bazhen/blob/main/docs/upgrades.md#from-a-build-of-your-own-to-a-release"
          ;;
      esac
      case $there in
        "$on_path") name=bazhen ;;
        *" "*) name="'$there'" ;;
        *) name=$there ;;
      esac
      fail "There is a Bazhen here already, $there. Nothing was installed." "To update it: $name update"
    done
  fi

  # `get <path> <most bytes> <most seconds>` prints a file of a release. Only https counts, also where GitHub
  # sends the request on, and nothing of your own curl settings is sent (-q).
  unset SSLKEYLOGFILE QLOGDIR
  get() {
    code=0
    curl -q --fail --silent --show-error --location --max-redirs 3 --proto =https --proto-redir =https \
      --globoff --connect-timeout 15 --speed-limit 1 --speed-time 60 --max-filesize "$2" --max-time "$3" \
      --user-agent Bazhen --header Accept: --url "$releases/$1" || code=$?
    case $code in
      0) ;;
      23) fail "Bazhen can't be written to $HOME: is the disk full? Nothing was changed." ;;
      *) fail "$releases/$1 couldn't be got. Nothing was changed." ;;
    esac
  }

  latest=$(get latest/download/latest.json 16384 60)
  version=$(printf '%s\n' "$latest" | LC_ALL=C tr '{' ',' | LC_ALL=C tr ',' '\n' |
    LC_ALL=C sed -n 's/^[[:space:]]*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)"[[:space:]}]*$/\1/p' |
    head -n 1)
  # A version becomes a part of addresses and of paths.
  is_release() {
    printf '%s\n' "$1" | LC_ALL=C grep -Eq '^[0-9]{1,5}(\.[0-9]{1,5}){2}(-beta\.[0-9]{1,5})?$'
  }
  is_release "$version" || fail "The newest release doesn't say its version. Nothing was changed."

  # What to type for the Bazhen this installs: its name, where a terminal finds it by that.
  typed() {
    found=$(readlink -f "$(command -v bazhen || :)" 2>/dev/null || :)
    if [ -n "$found" ] && [ "$found" = "$(readlink -f "$own")" ]; then
      printf bazhen
    else
      printf '%s' "~${own#"$HOME"}"
    fi
  }

  # Installed by this or by the desktop app before, and whole: else its own `install` fails.
  if [ -e "$own" ] && "$own" install --no-command </dev/null >/dev/null 2>&1; then
    has=$("$own" --version </dev/null)
    if [ "$has" = "bazhen $version" ]; then
      "$own" install </dev/null
    elif [ -t 1 ] && (: </dev/tty) 2>/dev/null; then
      # It asks before it restarts Bazhen, and this script is what comes in on stdin.
      "$own" update </dev/tty
    else
      printf '%s\n' "Bazhen ${has#bazhen } is here, and the newest release is $version." \
        "To update it: $(typed) update"
    fi
    return
  fi
  # What is damaged is got again as the version it is: an older one couldn't open its database, and a newer
  # one is for `bazhen update`, which asks.
  here=$(readlink "${own%/*}" || :)
  if [ -n "$here" ]; then
    is_release "$here" ||
      fail "The Bazhen here, $here, can't be used, and is no release that could be got again. Nothing was changed."
    version=$here
  fi

  folder=bazhen-$version-$system
  sums=$(get "download/v$version/SHA256SUMS" 16384 60) ||
    fail "The files of Bazhen $version can't be got from GitHub. Try again later."
  sum=$(printf '%s\n' "$sums" | LC_ALL=C sed -n "s/^\([0-9a-f]\{64\}\)  $folder\.tar\.gz\$/\1/p")
  [ -n "$sum" ] ||
    fail "The release of Bazhen $version doesn't say what $folder.tar.gz has to be. Nothing was changed."

  # In the home folder, as some systems run nothing from /tmp, or keep it small. Not a hidden one, which a curl
  # installed by snap can't write to.
  work=
  trap '[ -z "$work" ] || rm -rf "$work"' EXIT
  trap 'exit 1' HUP INT PIPE TERM
  work=$(mktemp -d "$HOME/bazhen-install.XXXXXX" 2>/dev/null) ||
    fail "Your home folder, $HOME, can't be written. Nothing was changed."

  printf '%s\n' "Getting Bazhen $version."
  get "download/v$version/$folder.tar.gz" 209715200 900 >"$work/archive"
  got=$(sha256 <"$work/archive")
  [ "${got%% *}" = "$sum" ] ||
    fail "$folder.tar.gz came damaged: it isn't what the release says it is. Nothing was changed."
  tar -xzf "$work/archive" -C "$work" "$folder" || fail "Bazhen couldn't be unpacked. Nothing was changed."
  rm "$work/archive"
  new=$work/$folder/bazhen
  says=$("$new" --version </dev/null 2>&1 || :)
  [ "$says" = "bazhen $version" ] ||
    fail "Bazhen $version doesn't run on this computer. Nothing was changed." "$says"

  # It says where it is, what to add to the PATH if that is needed, and how to start it.
  "$new" install </dev/null
  if [ -z "$here" ] && [ -d /run/systemd/system ]; then
    printf '%s\n' "To start Bazhen with this computer: $(typed) service install"
  fi
}

main
