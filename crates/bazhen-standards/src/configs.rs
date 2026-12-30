//! The configuration the Rust gates run under, pinned: each file is held to its pin here, so a
//! lint level, the toolchain or a gate's runner changes only in a commit that changes this file
//! too. And no copy beside the root's can loosen them, since cargo, clippy, rustfmt, nextest and
//! cargo-deny each read a config of the same name in a folder nearer the code.

use crate::finding::Finding;
use crate::tree::Tree;

/// Each pinned TOML file, its pin's name, and the pin. Compared as TOML values, so comments, key
/// order and layout don't count, and anything cargo or a gate would read differently does.
const PINNED_TOML: [(&str, &str, &str); 6] = [
    ("deny.toml", "DENY_CONFIG", DENY_CONFIG),
    ("rust-toolchain.toml", "TOOLCHAIN_CONFIG", TOOLCHAIN_CONFIG),
    ("clippy.toml", "CLIPPY_CONFIG", CLIPPY_CONFIG),
    (".cargo/config.toml", "CARGO_CONFIG", CARGO_CONFIG),
    (".cargo/mutants.toml", "MUTANTS_CONFIG", MUTANTS_CONFIG),
    (".config/nextest.toml", "NEXTEST_CONFIG", NEXTEST_CONFIG),
];

const DENY_CONFIG: &str = r#"
[graph]
all-features = true
targets = [
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-gnu",
  "x86_64-apple-darwin",
  "aarch64-apple-darwin",
]
[advisories]
yanked = "deny"
[licenses]
allow = ["Apache-2.0", "BSD-3-Clause", "MIT", "Unicode-3.0"]
include-dev = true
private = { ignore = true }
[bans]
multiple-versions = "deny"
wildcards = "deny"
allow-wildcard-paths = true
deny = [
  { crate = "sysinfo", reason = "Process::kill signals any pid; signal through a chokepoint" },
  { crate = "psutil", reason = "Process::kill signals any pid; signal through a chokepoint" },
  { crate = "heim", reason = "Process::kill signals any pid; signal through a chokepoint" },
  { crate = "kill_tree", reason = "kill_tree signals any pid's tree; signal through a chokepoint" },
  { crate = "pidfd", reason = "PidFd::from_pid holds any pid to signal; signal through a chokepoint" },
]
[sources]
unknown-registry = "deny"
unknown-git = "deny"
"#;

const TOOLCHAIN_CONFIG: &str = r#"
[toolchain]
channel = "1.100.0"
profile = "minimal"
components = ["rustfmt", "clippy", "rust-analyzer", "rust-src"]
"#;

const CLIPPY_CONFIG: &str = r#"
allow-unwrap-in-tests = true
allow-expect-in-tests = true
allow-panic-in-tests = true
allow-indexing-slicing-in-tests = true
max-struct-bools = 4
disallowed-methods = [
  { path = "rustix::fs::open", reason = "it sets no O_CLOEXEC; use std::fs::OpenOptions, which does" },
  { path = "rustix::fs::openat", reason = "it sets no O_CLOEXEC; use std::fs::OpenOptions, which does" },
  { path = "rustix::io::dup", reason = "the copy has no FD_CLOEXEC; use OwnedFd::try_clone, which sets it" },
  { path = "rustix::net::socket", reason = "it sets no SOCK_CLOEXEC; use std's sockets, which do", allow-invalid = true },
  { path = "rustix::net::socketpair", reason = "it sets SOCK_CLOEXEC only if asked; use UnixStream::pair, which does", allow-invalid = true },
  { path = "rustix::net::accept", reason = "it sets no SOCK_CLOEXEC; use UnixListener::accept, which does", allow-invalid = true },
  { path = "rustix::net::acceptfrom", reason = "it sets no SOCK_CLOEXEC; use UnixListener::accept, which does", allow-invalid = true },
  { path = "rustix::net::accept_with", reason = "it sets SOCK_CLOEXEC only if asked; use UnixListener::accept, which does", allow-invalid = true },
  { path = "rustix::net::acceptfrom_with", reason = "it sets SOCK_CLOEXEC only if asked; use UnixListener::accept, which does", allow-invalid = true },
  { path = "tokio::spawn", reason = "every task has an owner: spawn through a TaskTracker or a JoinSet" },
  { path = "tokio::task::spawn", reason = "every task has an owner: spawn through a TaskTracker or a JoinSet" },
  { path = "rustix::net::recvmsg", reason = "fds it receives have no FD_CLOEXEC unless asked; the holder receives none", allow-invalid = true },
]
disallowed-types = [
  { path = "axum::extract::Path", reason = "use routes::PathId, which refuses a path that isn't UTF-8 with the protocol's JSON error" },
]
"#;

/// cargo's target runner, which caps every test binary, and the `xtask` alias.
const CARGO_CONFIG: &str = r#"
[target.'cfg(all())']
runner = ["scripts/capped-runner.sh", "--test-binary", "--"]
[alias]
xtask = [
  "run",
  "--quiet",
  "--locked",
  "--package",
  "bazhen-xtask",
  "--config",
  "target.'cfg(all())'.runner=['env']",
  "--config",
  "build.rustc-wrapper=''",
  "--config",
  "build.rustc-workspace-wrapper=''",
  "--config",
  "build.rustc='rustc'",
  "--",
]
"#;

/// cargo-mutants' test tool: nextest runs no doctests, which rustdoc starts without the runner.
const MUTANTS_CONFIG: &str = r#"
test_tool = "nextest"
"#;

/// nextest's one config. It sets no profile key that chooses which tests run but the filters
/// that keep capped's namespace tests to a profile of their own, host-guard's containment tests
/// and capped's scope tests to another, `make dev`'s tests to a third, the real opencode's to a
/// fourth and the fleet's to a fifth, and runs the chaos
/// cases, each flooding holders, and `make dev`'s, each building into the one target, one at a
/// time. The make-dev profile prints what a passing test wrote, so a run that passes still shows
/// how long a build before `make dev` took, and the fleet profile what the fleet cost.
/// The default profile writes each test's time to `junit.xml`, which CI keeps from every leg.
const NEXTEST_CONFIG: &str = r#"
[test-groups]
xtask-builds = { max-threads = 4 }
chaos = { max-threads = 1 }
make-dev = { max-threads = 1 }
computers = { max-threads = 1 }
port-6226 = { max-threads = 1 }
[[profile.default.overrides]]
filter = "binary_id(bazhen-xtask::wrapper)"
test-group = "xtask-builds"
[[profile.default.overrides]]
filter = "binary_id(bazhen-falsify::rail)"
test-group = "xtask-builds"
[[profile.default.overrides]]
filter = "binary_id(bazhen-stand-in-daemon::chaos)"
test-group = "chaos"
[[profile.default.overrides]]
filter = "binary_id(bazhen-daemon-bin::api) & test(/^port::/)"
test-group = "port-6226"
[profile.default]
default-filter = "not (binary_id(bazhen-capped::namespace) | binary_id(bazhen-capped::scope) | binary_id(bazhen-host-guard::containment) | binary_id(bazhen-daemon-bin::make_dev) | binary_id(bazhen-daemon-bin::service) | binary_id(bazhen::opencode) | (binary_id(bazhen-daemon-bin::api) & test(/^(computers|fleet|opencode|page)::/)))"
[profile.default.junit]
path = "junit.xml"
[profile.namespace]
default-filter = "binary_id(bazhen-capped::namespace)"
[profile.containment]
default-filter = "binary_id(bazhen-host-guard::containment) | binary_id(bazhen-capped::scope) | binary_id(bazhen-daemon-bin::service)"

[[profile.containment.overrides]]
filter = "binary_id(bazhen-daemon-bin::service)"
threads-required = "num-test-threads"
[profile.make-dev]
default-filter = "binary_id(bazhen-daemon-bin::make_dev)"
success-output = "final"
[[profile.make-dev.overrides]]
filter = "binary_id(bazhen-daemon-bin::make_dev)"
test-group = "make-dev"
[profile.opencode]
test-threads = 8
default-filter = "binary_id(bazhen::opencode) | (binary_id(bazhen-daemon-bin::api) & test(/^opencode::/))"
[profile.fleet]
default-filter = "binary_id(bazhen-daemon-bin::api) & test(/^fleet::/)"
success-output = "final"
[profile.computers]
default-filter = "binary_id(bazhen-daemon-bin::api) & test(/^computers::/) & not test(/^computers::there::/)"
[[profile.computers.overrides]]
filter = "all()"
test-group = "computers"
[profile.page]
default-filter = "binary_id(bazhen-daemon-bin::api) & test(/^page::/)"
"#;

const XTASK_SCRIPT: &str = "scripts/xtask.sh";

/// `scripts/xtask.sh`, which every rail and Rust gate runs through, less its comments and blank
/// lines: it builds the rail where no cargo config or caller's variable reaches the build, and
/// runs it itself, so no target runner stands in for it.
const XTASK_WRAPPER: &str = r#"
#!/bin/sh
set -u
refuse() {
  echo "scripts/xtask.sh: $*" >&2
  exit 1
}
[ "$#" -gt 0 ] || refuse "name a rail. The rails: bench-engine, bench-hook, capped, falsify, gallery, holder-mutants, standards, test-real, xtask."
profile=
case $1 in
  bench-engine)
    package=bazhen-tools
    bin="bench-engine"
    members="bazhen-tools bazhen-pid bazhen-rails"
    ;;
  bench-hook)
    package=bazhen-tools
    bin="bench-hook"
    members="bazhen-tools bazhen-pid bazhen-rails"
    ;;
  capped)
    package=bazhen-capped
    bin=bazhen-capped
    members="bazhen-capped bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  falsify)
    package=bazhen-falsify
    bin=bazhen-falsify
    members="bazhen-falsify bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  gallery)
    package=bazhen-test-real
    bin=bazhen-gallery
    members="bazhen-test-real bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  holder-mutants)
    package=bazhen-falsify
    bin="holder-mutants"
    members="bazhen-falsify bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  standards)
    package=bazhen-standards
    bin=bazhen-standards
    members="bazhen-standards bazhen-rails"
    profile=standards
    ;;
  test-real)
    package=bazhen-test-real
    bin=bazhen-test-real
    members="bazhen-test-real bazhen-cgroup bazhen-holder bazhen-holder-engine bazhen-holder-proto bazhen-host-guard bazhen-json bazhen-malloc bazhen-panic bazhen-pid bazhen-rails"
    ;;
  xtask)
    package=bazhen-xtask
    bin=bazhen-xtask
    members="bazhen-xtask bazhen-rails"
    ;;
  *) refuse "$1 is no rail. The rails: bench-engine, bench-hook, capped, falsify, gallery, holder-mutants, standards, test-real, xtask." ;;
esac
shift
root=$(cd -- "$(dirname -- "$0")/.." && pwd -P) || exit 1
toolchain=$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' "$root/rust-toolchain.toml")
[ -n "$toolchain" ] || refuse "rust-toolchain.toml names no channel this can read."
home=${HOME:-}
case $home in /*) ;; *) refuse "HOME names no full path." ;; esac
cargo_home=${CARGO_HOME:-$home/.cargo}
case $cargo_home in /*) ;; *) refuse "CARGO_HOME names no full path." ;; esac
rustup_home=${RUSTUP_HOME:-$home/.rustup}
build=$root/target/xtask
for name in config config.toml; do
  if [ -e "/.cargo/$name" ] || [ -L "/.cargo/$name" ]; then
    refuse "cargo would read /.cargo/$name while it builds $bin. Remove it."
  fi
done
mkdir -p -- "$cargo_home/registry" "$cargo_home/git" || exit 1
registry=$(cd -P -- "$cargo_home/registry" && pwd -P) || exit 1
git=$(cd -P -- "$cargo_home/git" && pwd -P) || exit 1
own_home=$build/cargo-homes/$(printf '%s\n%s\n' "$registry" "$git" | cksum | cut -d ' ' -f 1)
mkdir -p -- "$own_home" || exit 1
own_link() {
  [ "$(readlink -- "$own_home/$1")" = "$2" ] && return
  ln -sn -- "$2" "$own_home/$1" 2>/dev/null
  [ "$(readlink -- "$own_home/$1")" = "$2" ] ||
    refuse "couldn't make $own_home/$1 a link to $2, the downloads its cargo home is named for."
}
own_link registry "$registry"
own_link git "$git"
for name in config config.toml; do
  if [ -e "$own_home/$name" ] || [ -L "$own_home/$name" ]; then
    refuse "the build's own cargo home has a $name."
  fi
done
bare() {
  (cd / && env -i PATH="${PATH:-}" HOME="$home" RUSTUP_HOME="$rustup_home" \
    RUSTUP_TOOLCHAIN="$toolchain" CARGO_HOME="$own_home" CARGO_TARGET_DIR="$build" "$@")
}
isolated() {
  bare cargo "$@" --quiet --locked --manifest-path "$root/Cargo.toml"
}
clean() {
  set --
  for member in $members; do
    set -- "$@" --package "$member"
  done
  isolated clean ${profile:+--profile "$profile"} "$@"
}
runs=$build/runs
mkdir -p -- "$runs" || exit 1
[ -d "$runs" ] && [ ! -L "$runs" ] || refuse "$runs is no folder of its own."
find -P "$runs" -mindepth 1 -maxdepth 1 -type d -name "$bin.*" -mmin +1440 -exec sh -c '
  bin=$1
  shift
  for old do
    held=$(ls -A -- "$old" 2>/dev/null)
    if [ -z "$held" ] || [ "$held" = "$bin" ]; then
      [ -z "$held" ] || rm -f -- "$old/$held" 2>/dev/null
      rmdir -- "$old" 2>/dev/null && continue
    fi
    [ -e "$old" ] || [ -L "$old" ] || continue
    echo "scripts/xtask.sh: left $old, a day old, which holds more than a run'\''s link." >&2
  done' sh "$bin" {} + || echo "scripts/xtask.sh: couldn't sweep $runs." >&2
run=$(mktemp -d "$runs/$bin.XXXXXX") || refuse "couldn't make a folder in $runs."
link=$run/$bin
lock=$build/lock
lock_wait=${BAZHEN_XTASK_LOCK_WAIT:-600}
case $lock_wait in '' | *[!0-9]*) refuse "BAZHEN_XTASK_LOCK_WAIT names no whole number of seconds." ;; esac
holds_lock=0
alive() {
  ps -p "$1" >/dev/null 2>&1
  case $? in
    0) return 0 ;;
    1) return 1 ;;
    *) refuse "couldn't ask ps whether pid $1, which holds $lock, is running." ;;
  esac
}
take_over() {
  ln -sn -- "$$" "$lock.taking" 2>/dev/null || return 1
  if [ "$(readlink -- "$lock.taking" 2>/dev/null)" != "$$" ]; then
    rm -f -- "$lock.taking/$$"
    return 1
  fi
  [ "$(readlink -- "$lock" 2>/dev/null)" = "$1" ] && rm -f -- "$lock"
  rm -f -- "$lock.taking"
}
release() {
  [ "$holds_lock" = 1 ] || return 0
  holds_lock=0
  [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && rm -f -- "$lock"
}
not_a_lock() {
  refuse "$lock is no symlink, so no run's lock. Remove it."
}
acquire() {
  ticks=0
  last=
  misses=0
  while :; do
    if [ -e "$lock" ] && [ ! -L "$lock" ]; then
      not_a_lock
    fi
    if made=$(ln -sn -- "$$" "$lock" 2>&1); then
      [ "$(readlink -- "$lock" 2>/dev/null)" = "$$" ] && break
      rm -f -- "$lock/$$"
      not_a_lock
    fi
    if ! holder=$(readlink -- "$lock" 2>/dev/null); then
      misses=$((misses + 1))
      [ "$misses" -lt 3 ] || refuse "couldn't make $lock: $made"
      continue
    fi
    misses=0
    case $holder in
      '' | *[!0-9]*) refuse "$lock names no pid but \"$holder\". Remove it." ;;
    esac
    if { [ "$holder" = "$$" ] || ! alive "$holder"; } && take_over "$holder"; then
      continue
    fi
    if [ "$holder" != "$last" ]; then
      last=$holder
      ticks=0
    fi
    if [ "$ticks" -ge $((lock_wait * 5)) ]; then
      refuse "waited $lock_wait s for pid $holder to build in $build and let go of $lock." \
        "If no scripts/xtask.sh run is building there, remove $lock and $lock.taking."
    fi
    sleep 0.2
    ticks=$((ticks + 1))
  done
  holds_lock=1
}
cleans=$build/cleans-$bin
cleans_so_far() {
  if [ ! -e "$cleans.$1" ] && [ ! -L "$cleans.$1" ]; then
    echo 0
    return
  fi
  n=$(cat -- "$cleans.$1" 2>/dev/null) || n=
  case $n in '' | *[!0-9]* | ??????????* | 0?*) n= ;; esac
  echo "$n"
}
count_clean() {
  if ! { printf '%s\n' "$2" >"$cleans.$1.$$" && mv -f -- "$cleans.$1.$$" "$cleans.$1"; }; then
    refuse "couldn't count a clean in $cleans.$1."
  fi
}
began=$(cleans_so_far started)
trap 'release; rm -f -- "$link"; rmdir -- "$run"' EXIT
cargo_build() {
  isolated build ${profile:+--profile "$profile"} --package "$package" --bin "$bin" --message-format=json-render-diagnostics
}
named_exe() {
  exes=$(printf '%s\n' "$built" | sed -n 's/.*"executable":"\([^"\\]*\)".*/\1/p')
  [ "$(printf '%s\n' "$exes" | grep -c .)" = 1 ] || return 1
  exe=$exes
}
inputs() {
  set --
  for member in $members; do
    set -- "$@" "crates/$member"
  done
  for name in config config.toml; do
    if [ -e "$root/.cargo/$name" ] || [ -L "$root/.cargo/$name" ]; then
      set -- "$@" ".cargo/$name"
    fi
  done
  set -- "$@" Cargo.toml Cargo.lock rust-toolchain.toml scripts/xtask.sh \(
  or=
  for member in $members; do
    for output in target corpus artifacts coverage; do
      set -- "$@" ${or:+"$or"} -path "crates/$member/fuzz/$output"
      or=-o
    done
  done
  files=$(cd -- "$root" && find "$@" \) -prune -o ! -type d -exec cksum {} +) || return 1
  versions=$(bare cargo -V && bare rustc -vV) || return 1
  printf '%s\n' "$files" | LC_ALL=C sort
  printf '%s\n' "$versions"
}
trusted=$build/trusted-$bin
inputs=$(inputs) || inputs=
acquire
reused=0
tried=0
if [ -n "$inputs" ] && [ "$(cat -- "$trusted.inputs" 2>/dev/null)" = "$inputs" ]; then
  if built=$(cargo_build 2>/dev/null) && named_exe && ln -P -- "$trusted" "$link" 2>/dev/null &&
    cmp -s "$exe" "$link"; then
    reused=1
  else
    tried=1
    rm -f -- "$link" || refuse "couldn't remove $link to build $bin after a clean."
  fi
fi
cleaned=0
if [ "$reused" = 0 ]; then
  started=$(cleans_so_far started)
  ended=$(cleans_so_far ended)
  if [ "$tried" = 0 ] && [ -n "$began" ] && [ -n "$started" ] && [ -n "$ended" ] &&
    [ "$ended" -gt "$began" ] && [ "$ended" -le "$started" ]; then
    : # Built on the clean a run ahead of this one made, which that run records.
  else
    inputs=$(inputs) || inputs=
    rm -f -- "$trusted" "$trusted".* || refuse "couldn't remove $trusted, the last cleaned build's copy."
    rm -f -- "$cleans.started."* "$cleans.ended."*
    case $started in '' | 999999999) started=0 ;; esac
    next=$((started + 1))
    count_clean started "$next"
    clean || refuse "cargo couldn't remove the $bin it built before."
    count_clean ended "$next"
    cleaned=1
  fi
  for attempt in 1 2 3; do
    built=$(cargo_build) || refuse "cargo couldn't build $bin."
    named_exe || refuse "cargo named no single executable for $bin this can run."
    ln -P -- "$exe" "$link" 2>/dev/null && break
    [ "$attempt" = 3 ] || continue
    if [ ! -e "$exe" ] && [ ! -L "$exe" ]; then
      refuse "couldn't link $exe, which cargo named for $bin: other runs' cleans removed it, three times."
    fi
    refuse "couldn't hard-link $exe, which cargo named for $bin, into $run." \
      "Runs need target/ on a filesystem that allows hard links."
  done
fi
if [ "$cleaned" = 1 ] && [ -n "$inputs" ] && [ "$(inputs)" = "$inputs" ]; then
  if ! { new=$(mktemp "$trusted.new.XXXXXX") && cp -p -- "$link" "$new" && mv -f -- "$new" "$trusted" &&
    new=$(mktemp "$trusted.inputs.new.XXXXXX") && printf '%s\n' "$inputs" >"$new" &&
    mv -f -- "$new" "$trusted.inputs"; }; then
    rm -f -- "$trusted" "$trusted".*
    refuse "couldn't keep a copy of the $bin it built, and its inputs, in $trusted."
  fi
fi
release
[ -x "$link" ] || refuse "cargo named $exe for $bin, which isn't an executable."
unset CARGO_MANIFEST_DIR
BAZHEN_RAIL_ROOT=$root
BAZHEN_RAIL_LINK=$link
export BAZHEN_RAIL_ROOT BAZHEN_RAIL_LINK
exec "$link" "$@"
"#;

/// Why the gates' configuration differs from its pins, or is loosened by a copy beside it.
pub fn failures(tree: &dyn Tree) -> Vec<Finding> {
    let mut out: Vec<Finding> = tree
        .paths()
        .iter()
        .filter_map(|path| extra_copy(path))
        .collect();
    for (file, name, pin) in PINNED_TOML {
        out.extend(pinned_toml(tree, file, name, pin));
    }
    out.extend(pinned_script(tree));
    out
}

fn extra_copy(path: &str) -> Option<Finding> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let in_folder = |folder: &str, names: &[&str]| {
        names.iter().any(|name| {
            path == format!("{folder}/{name}") || path.ends_with(&format!("/{folder}/{name}"))
        })
    };
    let why = if in_folder(".cargo", &["config", "config.toml"]) && path != ".cargo/config.toml" {
        "cargo config can pass flags that turn lints off; the root .cargo/config.toml is the only one."
    } else if matches!(base, "clippy.toml" | ".clippy.toml") && path != "clippy.toml" {
        "clippy reads only the root clippy.toml here."
    } else if matches!(base, "rustfmt.toml" | ".rustfmt.toml") {
        "rustfmt runs with its defaults (docs/standards/rust.md § Formatting)."
    } else if matches!(base, "rust-toolchain" | "rust-toolchain.toml")
        && path != "rust-toolchain.toml"
    {
        "the root rust-toolchain.toml is the one toolchain pin."
    } else if in_folder(".config", &["nextest.toml"]) && path != ".config/nextest.toml" {
        "nextest reads only the root .config/nextest.toml, NEXTEST_CONFIG."
    } else if matches!(base, "deny.toml" | ".deny.toml") && path != "deny.toml" {
        "cargo-deny reads only the root deny.toml here."
    } else {
        return None;
    };
    Some(Finding::new("configs.extra-copy", path, why))
}

fn missing(file: &str) -> Finding {
    Finding::new(
        "configs.missing",
        file,
        "is missing; the Rust gates need it.",
    )
}

fn differs(file: &str, name: &str) -> Finding {
    Finding::new(
        "configs.differs",
        file,
        format!("differs from {name} in crates/bazhen-standards/src/configs.rs."),
    )
}

fn text(tree: &dyn Tree, file: &str) -> Result<String, Finding> {
    let bytes = tree.read(file).map_err(|error| {
        Finding::new(
            "configs.unreadable",
            file,
            format!("can't be read: {error}"),
        )
    })?;
    String::from_utf8(bytes).map_err(|_| Finding::new("configs.unreadable", file, "isn't UTF-8."))
}

fn pinned_toml(tree: &dyn Tree, file: &str, name: &str, pin: &str) -> Option<Finding> {
    if !tree.paths().contains(file) {
        return Some(missing(file));
    }
    let text = match text(tree, file) {
        Ok(text) => text,
        Err(finding) => return Some(finding),
    };
    let Ok(want) = pin.parse::<toml::Table>() else {
        return Some(Finding::new(
            "configs.differs",
            file,
            format!("{name} in crates/bazhen-standards/src/configs.rs isn't TOML."),
        ));
    };
    match text.parse::<toml::Table>() {
        Ok(got) if got == want => None,
        Ok(_) => Some(differs(file, name)),
        Err(error) => Some(Finding::new(
            "configs.differs",
            file,
            format!("isn't TOML, so it can't be {name}: {}", error.message()),
        )),
    }
}

/// A shell script's lines, less its comments and blank lines.
fn shell_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .filter(|line| {
            let code = line.trim_start();
            !code.is_empty() && (!code.starts_with('#') || code.starts_with("#!"))
        })
        .collect()
}

fn pinned_script(tree: &dyn Tree) -> Option<Finding> {
    if !tree.paths().contains(XTASK_SCRIPT) {
        return Some(missing(XTASK_SCRIPT));
    }
    match text(tree, XTASK_SCRIPT) {
        Ok(text) if shell_lines(&text) == shell_lines(XTASK_WRAPPER) => None,
        Ok(_) => Some(differs(XTASK_SCRIPT, "XTASK_WRAPPER")),
        Err(finding) => Some(finding),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::MemTree;

    fn pinned() -> MemTree {
        let mut tree: MemTree = PINNED_TOML
            .iter()
            .map(|(file, _, pin)| (*file, *pin))
            .collect();
        tree.insert(XTASK_SCRIPT, XTASK_WRAPPER);
        tree
    }

    fn found(tree: &MemTree) -> Vec<String> {
        failures(tree).iter().map(ToString::to_string).collect()
    }

    #[test]
    fn accepts_the_pins_however_they_are_commented_ordered_and_laid_out() {
        let mut tree = pinned();
        tree.insert(
            ".config/nextest.toml",
            format!(
                "# Why.\n\n{}",
                NEXTEST_CONFIG.replace("test-group = ", "test-group  =  ")
            ),
        );
        tree.insert(
            "rust-toolchain.toml",
            "[toolchain]\nprofile = \"minimal\" # why\nchannel = \"1.100.0\"\n\
             components = [\n  \"rustfmt\",\n  \"clippy\",\n  \"rust-analyzer\",\n  \"rust-src\",\n]\n",
        );
        tree.insert(
            XTASK_SCRIPT,
            format!(
                "{}\n\n  # and why\n",
                XTASK_WRAPPER.replace("\nset -u\n", "\n# Why.\nset -u\n")
            ),
        );
        assert_eq!(found(&tree), Vec::<String>::new());
    }

    #[test]
    fn refuses_each_pinned_file_that_differs_in_what_its_tool_reads() {
        for (file, name, pin) in PINNED_TOML {
            let mut tree = pinned();
            let (key, value) = pin.lines().find_map(|line| line.split_once(" = ")).unwrap();
            tree.insert(
                file,
                pin.replacen(&format!("{key} = {value}"), &format!("{key} = 0"), 1),
            );
            assert_eq!(
                found(&tree),
                [format!(
                    "{file}: differs from {name} in crates/bazhen-standards/src/configs.rs."
                )],
                "{file}"
            );
        }
    }

    #[test]
    fn refuses_a_pinned_file_with_a_table_more() {
        let mut tree = pinned();
        tree.insert(
            ".config/nextest.toml",
            format!("{NEXTEST_CONFIG}[profile.ci]\nfail-fast = false\n"),
        );
        tree.insert(
            ".cargo/mutants.toml",
            format!("{MUTANTS_CONFIG}additional_cargo_args = [\"--all-features\"]\n"),
        );
        assert_eq!(
            found(&tree)
                .iter()
                .map(|f| f.split(':').next().unwrap())
                .collect::<Vec<_>>(),
            [".cargo/mutants.toml", ".config/nextest.toml"]
        );
    }

    #[test]
    fn refuses_a_pinned_file_that_isnt_toml() {
        let mut tree = pinned();
        tree.insert(
            ".config/nextest.toml",
            format!("{NEXTEST_CONFIG}[profile.default]\ndefault-filter = \"none()\"\n"),
        );
        assert_eq!(found(&tree).len(), 1);
        assert!(
            found(&tree)[0]
                .starts_with(".config/nextest.toml: isn't TOML, so it can't be NEXTEST_CONFIG")
        );
    }

    #[test]
    fn refuses_each_pinned_file_missing() {
        for file in PINNED_TOML
            .iter()
            .map(|(file, _, _)| *file)
            .chain([XTASK_SCRIPT])
        {
            let mut tree = pinned();
            tree.remove(file);
            assert_eq!(
                found(&tree),
                [format!("{file}: is missing; the Rust gates need it.")]
            );
        }
    }

    #[test]
    fn refuses_a_gate_wrapper_that_differs_in_a_line_it_runs() {
        let mut tree = pinned();
        tree.insert(
            XTASK_SCRIPT,
            XTASK_WRAPPER.replace("exec \"$link\" \"$@\"", "exec cargo xtask \"$@\""),
        );
        assert_eq!(
            found(&tree),
            [
                "scripts/xtask.sh: differs from XTASK_WRAPPER in crates/bazhen-standards/src/configs.rs."
            ]
        );
    }

    #[test]
    fn refuses_a_gate_wrapper_with_a_line_more_or_its_shebang_changed() {
        for edit in [
            XTASK_WRAPPER.replace("set -u\n", "set -u\nexport RUSTFLAGS=\n"),
            XTASK_WRAPPER.replacen("#!/bin/sh", "#!/bin/bash", 1),
        ] {
            let mut tree = pinned();
            tree.insert(XTASK_SCRIPT, edit);
            assert_eq!(found(&tree).len(), 1);
        }
    }

    #[test]
    fn refuses_a_config_copy_beside_the_root_ones() {
        let mut tree = pinned();
        for path in [
            "crates/a/.cargo/config.toml",
            ".cargo/config",
            "crates/a/.cargo/config",
            "crates/a/clippy.toml",
            ".clippy.toml",
            "rustfmt.toml",
            "crates/a/.rustfmt.toml",
            "crates/a/rust-toolchain.toml",
            "rust-toolchain",
            "crates/bazhen-core/.config/nextest.toml",
            "crates/a/deny.toml",
            ".deny.toml",
        ] {
            tree.insert(path, "");
        }
        tree.insert("crates/a/cargo/config.toml", "");
        tree.insert("crates/a/notclippy.toml", "");
        tree.insert("crates/a/config/nextest.toml", "");
        let mut got = failures(&tree);
        got.sort();
        assert_eq!(
            got.iter()
                .map(|f| (f.file.as_str(), f.rule))
                .collect::<Vec<_>>(),
            [
                (".cargo/config", "configs.extra-copy"),
                (".clippy.toml", "configs.extra-copy"),
                (".deny.toml", "configs.extra-copy"),
                ("crates/a/.cargo/config", "configs.extra-copy"),
                ("crates/a/.cargo/config.toml", "configs.extra-copy"),
                ("crates/a/.rustfmt.toml", "configs.extra-copy"),
                ("crates/a/clippy.toml", "configs.extra-copy"),
                ("crates/a/deny.toml", "configs.extra-copy"),
                ("crates/a/rust-toolchain.toml", "configs.extra-copy"),
                (
                    "crates/bazhen-core/.config/nextest.toml",
                    "configs.extra-copy"
                ),
                ("rust-toolchain", "configs.extra-copy"),
                ("rustfmt.toml", "configs.extra-copy"),
            ]
        );
    }
}
