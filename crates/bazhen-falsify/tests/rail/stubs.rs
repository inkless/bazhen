//! The stub tools on a fixture's PATH.

/// `pnpm`: install, and vitest's listing and run, each logging what it saw.
pub(crate) const STUB_PNPM: &str = r#"#!/bin/sh
{
  echo "ARGS: $*"
  env | grep '^GIT_'
  echo "PWD: $(pwd)"
  echo "SOURCE: $(cat "${STUB_SOURCE:-packages/a/src/x.ts}")"
  echo "TEST: $(cat "${STUB_TEST:-packages/a/src/x.test.ts}")"
  for also in ${STUB_ALSO:-}; do echo "ALSO $also: $(cat "$also")"; done
} >> "$STUB_LOG"
case "$1" in
  install)
    if [ "${STUB_FAIL_INSTALL:-}" = 1 ]; then
      for arg in "$@"; do mode="$arg"; done
      i=1
      while [ $i -le 25 ]; do echo "pnpm $mode line $i" >&2; i=$((i + 1)); done
      exit 1
    fi
    if [ "${STUB_FAIL_OFFLINE:-}" = 1 ]; then
      for arg in "$@"; do [ "$arg" = --offline ] && exit 1; done
    fi
    mkdir -p node_modules/.pnpm
    # As pnpm does: the dependencies' builds run with the install unless scripts are ignored.
    case " $* " in *" --ignore-scripts "*) ;; *) : > .stub-deps-built ;; esac
    exit 0
    ;;
  rebuild)
    if [ "${STUB_FAIL_REBUILD:-}" = 1 ]; then
      echo "ERR_PNPM_IGNORED_BUILDS Ignored build scripts: stub-dep@1.0.0"
      exit 1
    fi
    : > .stub-deps-built
    exit 0
    ;;
  exec)
    if [ "$3" = list ]; then
      if [ "${STUB_FAIL_LIST:-}" = 1 ]; then
        echo "Error: stub config failed to load" >&2
        exit 1
      fi
      for arg in "$@"; do
        case "$arg" in --json=*) listing="${arg#--json=}" ;; esac
      done
      printf '[' > "$listing"
      sep=""
      for arg in "$@"; do
        case "$arg" in
          *.test.ts)
            project=unit
            case "$arg" in tests/api/*) project=api ;; esac
            printf '%s{"file":"%s/%s","projectName":"%s"}' "$sep" "$(pwd)" "$arg" "$project" >> "$listing"
            sep=","
            # As when two projects' include patterns both match a file.
            if [ -n "${STUB_ALSO_PROJECT:-}" ]; then
              printf ',{"file":"%s/%s","projectName":"%s"}' "$(pwd)" "$arg" "$STUB_ALSO_PROJECT" >> "$listing"
            fi
            ;;
        esac
      done
      printf ']' >> "$listing"
      exit 0
    fi
    echo "VITEST: $*" >> "$STUB_LOG"
    ran_said=""
    for bin in target/*/*; do
      if [ -f "$bin" ] && [ -x "$bin" ]; then
        said="$("$bin")"
        echo "RAN $bin: $said" >> "$STUB_LOG"
        ran_said="$ran_said$said
"
      fi
    done
    # A test that reads STUB_READS, as one reads a file `cargo xtask schema` generates: what it read
    # joins what the binaries said, and while the file is missing it fails as it loads.
    missing=""
    if [ -n "${STUB_READS:-}" ]; then
      if [ -f "$STUB_READS" ]; then
        read_said="$(cat "$STUB_READS")"
        echo "READ $STUB_READS: $read_said" >> "$STUB_LOG"
        ran_said="$ran_said$read_said
"
      else
        echo "MISSING $STUB_READS" >> "$STUB_LOG"
        missing=1
      fi
    fi
    if [ "${STUB_HANG_VITEST:-}" = 1 ]; then
      # What falsify's reporter records of a run stopped while its second test ran, mid-write.
      if [ "${STUB_RECORD:-}" = 1 ]; then
        file="$(pwd)/packages/a/src/x.test.ts"
        printf '{"kind":"collected","file":"%s","tests":[{"id":"c","title":"caps"},{"id":"h","title":"hangs"}]}\n' "$file" >> "$BZ_FALSIFY_RESULTS_FILE"
        printf '{"kind":"result","file":"%s","id":"c","status":"failed","failureMessages":["AssertionError: expected 1 to be 2"]}\n' "$file" >> "$BZ_FALSIFY_RESULTS_FILE"
        printf '{"kind":"result","file":"%s","id":"h","status":"pass' "$file" >> "$BZ_FALSIFY_RESULTS_FILE"
      fi
      trap 'echo TERMED >> "$STUB_LOG"' TERM
      echo "HANGING $$" >> "$STUB_LOG"
      echo "stub vitest: still running" >&2
      i=0
      while [ $i -lt 20 ]; do sleep 1; i=$((i + 1)); done
    fi
    # A test that starts falsify again, in the worktree falsify is running it in: STUB_FALSIFY is
    # the command, in words.
    if [ "${STUB_NEST:-0}" -gt 0 ]; then
      STUB_NEST=$((STUB_NEST - 1)) $STUB_FALSIFY --base "$STUB_BASE" >> "$STUB_LOG" 2>&1
      echo "NESTED EXIT $?" >> "$STUB_LOG"
    fi
    for arg in "$@"; do
      case "$arg" in --outputFile=*) out="${arg#--outputFile=}" ;; esac
    done
    if [ -n "${STUB_VITEST_EXIT:-}" ]; then
      i=1
      while [ $i -le 25 ]; do echo "stub vitest line $i" >&2; i=$((i + 1)); done
      echo "stub vitest: 1 project failed to start"
      printf 'Error: \033[31mglobal setup failed\033[39m\r\n' >&2
      exit "$STUB_VITEST_EXIT"
    fi
    if [ -n "${STUB_ALSO_PROJECT:-}" ]; then
      case " $* " in *" --project $STUB_ALSO_PROJECT "*) echo "stub vitest: done"; exit 0 ;; esac
    fi
    case "${STUB_VITEST_REPORT:-}" in
      none) echo "stub vitest: done"; exit 0 ;;
      garbage) echo "not json" > "$out"; exit 0 ;;
      wrong) echo '{"results":[]}' > "$out"; exit 0 ;;
      dir) mkdir "$out"; exit 0 ;;
    esac
    # Each file the run names, with STUB_EACH; else only the one test file the case judges.
    files="${STUB_TEST:-packages/a/src/x.test.ts}"
    if [ "${STUB_EACH:-}" = 1 ]; then
      files=""
      for arg in "$@"; do
        case "$arg" in *.test.ts) files="$files $arg" ;; esac
      done
    fi
    # A test fails, whatever the source, while a dependency's build it needs hasn't run.
    status="$STUB_STATUS"
    failure="${STUB_FAILURE:-}"
    if [ ! -e .stub-deps-built ]; then
      status=failed
      failure="Error: stub-dep is not built"
    fi
    messages=""
    [ -n "$failure" ] && messages="\"$failure\""
    printf '{"testResults":[' > "$out"
    sep=""
    for file in $files; do
      st="$status"
      msg="$messages"
      # A test of a symbol the source lacks: while a file under packages/ holds STUB_LOAD_IF, each
      # file run throws as it loads.
      if [ -n "$missing" ]; then
        printf '%s{"name":"%s/%s","status":"failed","message":"Error: Cannot find module %s","assertionResults":[]}' "$sep" "$(pwd)" "$file" "$STUB_READS" >> "$out"
        sep=","
        continue
      fi
      if [ -n "${STUB_LOAD_IF:-}" ] && grep -rqsF -- "$STUB_LOAD_IF" packages; then
        printf '%s{"name":"%s/%s","status":"failed","message":"SyntaxError: no export named w","assertionResults":[]}' "$sep" "$(pwd)" "$file" >> "$out"
        sep=","
        continue
      fi
      # A break: while a file under packages/ holds STUB_FAIL_IF, or what a binary under target/
      # said holds STUB_FAIL_IF_RAN, each of STUB_FAIL_FILES (else each file run) fails, on an assertion at
      # its own frame or with STUB_FAIL_AS, or, with STUB_FAIL_LOAD, by a throw as it loads.
      if { [ -n "${STUB_FAIL_IF:-}" ] && grep -rqsF -- "$STUB_FAIL_IF" packages; } ||
        { [ -n "${STUB_FAIL_IF_RAN:-}" ] && printf '%s' "$ran_said" | grep -qF -- "$STUB_FAIL_IF_RAN"; }; then
        case " ${STUB_FAIL_FILES:-$file} " in
          *" $file "*)
            if [ "${STUB_FAIL_LOAD:-}" = 1 ]; then
              printf '%s{"name":"%s/%s","status":"failed","message":"Error: boom as it loaded","assertionResults":[]}' "$sep" "$(pwd)" "$file" >> "$out"
              sep=","
              continue
            fi
            st=failed
            msg="\"${STUB_FAIL_AS:-AssertionError: expected 2 to be 3\n    at $file:3:5}\""
            ;;
        esac
      fi
      # With STUB_CASES, the test is written with .each: that many cases, "<STUB_TITLE> <n>",
      # each placed on STUB_CASE_LINE when the run asks vitest to place them, and case
      # STUB_PASSING_CASE passing whatever the source.
      if [ -n "${STUB_CASES:-}" ]; then
        placed=""
        case " $* " in
          *" --includeTaskLocation "*) placed=",\"location\":{\"line\":$STUB_CASE_LINE,\"column\":3}" ;;
        esac
        printf '%s{"name":"%s/%s","status":"failed","assertionResults":[' "$sep" "$(pwd)" "$file" >> "$out"
        n=1
        while [ "$n" -le "$STUB_CASES" ]; do
          [ "$n" -gt 1 ] && printf ',' >> "$out"
          if [ "$n" = "${STUB_PASSING_CASE:-}" ]; then
            printf '{"title":"%s %s","status":"passed","failureMessages":[]%s}' "${STUB_TITLE:-caps}" "$n" "$placed" >> "$out"
          else
            printf '{"title":"%s %s","status":"%s","failureMessages":[%s]%s}' "${STUB_TITLE:-caps}" "$n" "$st" "$msg" "$placed" >> "$out"
          fi
          n=$((n + 1))
        done
        printf ']}' >> "$out"
        sep=","
        continue
      fi
      printf '%s{"name":"%s/%s","status":"failed","assertionResults":[{"title":"%s","status":"%s","failureMessages":[%s]}]}' "$sep" "$(pwd)" "$file" "${STUB_TITLE:-caps}" "$st" "$msg" >> "$out"
      sep=","
    done
    printf ']}' >> "$out"
    exit 0
    ;;
esac
exit 1
"#;

/// `cargo-nextest`: lists the tests in the tree's rust-tests.txt (and bin-tests.txt, and
/// port-tests.txt as crate x's test binary `port`, and target-tests.txt, `package binary test` a
/// line, as that package's test binary) and runs them, failing each on the line of
/// kills.txt whose marker the Rust source holds.
pub(crate) const STUB_NEXTEST: &str = r#"#!/bin/sh
echo "NEXTEST: $*" >> "$STUB_LOG"
[ "${STUB_NEXTEST_FAIL:-}" = 1 ] && exit 1
[ -e nextest-fails ] && exit 1
# A test the default filter leaves out: one left-out-tests.txt names, or an #[ignore]d one
# ignored-left-out-tests.txt names.
ignored_left_out() { [ -e ignored-left-out-tests.txt ] && grep -qxF "$1" ignored-left-out-tests.txt; }
left_out() {
  { [ -e left-out-tests.txt ] && grep -qxF "$1" left-out-tests.txt; } || ignored_left_out "$1"
}
all_run() { case "$args" in *"--run-ignored all "*) return 0 ;; esac; return 1; }
# Whether the arguments select the target `$1` (package) `$2` (lib, bin or test) `$3` (name): the
# workspace but the packages it excludes, or a package, with its targets named or all of them.
args="$* "
selects() {
  case "$args" in
    *--workspace*) case "$args" in *"--exclude $1 "*) return 1 ;; esac; return 0 ;;
    *"--package $1 "*)
      case "$args" in *--lib*|*--bin\ *|*--test\ *) ;; *) return 0 ;; esac
      case "$2" in
        lib) case "$args" in *--lib*) return 0 ;; esac ;;
        *) case "$args" in *"--$2 $3 "*) return 0 ;; esac ;;
      esac
      return 1 ;;
  esac
  return 1
}
# A target that doesn't compile, `package kind name` in nextest-breaks: a listing that selects it
# fails as cargo says.
if [ "$2" = list ] && [ -e nextest-breaks ]; then
  read -r package kind name < nextest-breaks
  if selects "$package" "$kind" "$name"; then
    echo "error[E0308]: mismatched types" >&2
    echo "error: could not compile \`$package\` ($kind \"$name\") due to 1 previous error" >&2
    exit 101
  fi
fi
if [ -f crates/x/src/lib.rs ] && grep -Fq "harnesses, // broken" crates/x/src/lib.rs; then exit 1; fi
if [ "$2" = run ]; then
  [ "${NEXTEST_EXPERIMENTAL_LIBTEST_JSON:-}" = 1 ] || exit 101
  # A run that ends before any test starts, saying why on stderr, as a rail or capped that stops.
  if [ "${STUB_RUN_FAILS:-}" = 1 ]; then echo "stub nextest: couldn't start the run" >&2; exit 1; fi
  if [ "${STUB_MUTATED_RUN_FAILS:-}" = 1 ] && grep -q MUTATED crates/x/src/lib.rs; then
    echo "stub nextest: couldn't start the run under the mutant" >&2
    exit 1
  fi
  # A run with the mutant undone after one under it, as the recheck of a kill is, that ends so.
  if grep -q MUTATED crates/x/src/lib.rs; then
    : > "$STUB_LOG.mutated"
  elif [ "${STUB_UNDONE_RUN_FAILS:-}" = 1 ] && [ -e "$STUB_LOG.mutated" ]; then
    echo "stub nextest: couldn't start the run with the mutant undone" >&2
    exit 1
  fi
  # As a build of only some crates fails where the workspace's, unifying more features, builds.
  case "$*" in *--package*) [ "${STUB_NARROW_BUILD_FAILS:-}" = 1 ] && exit 101 ;; esac
  echo "RUN IN: $(pwd)" >> "$STUB_LOG"
  echo "RUN: $(tr '\n' ' ' < crates/x/src/lib.rs)" >> "$STUB_LOG"
  previous=""
  for arg in "$@"; do
    [ "$previous" = --tool-config-file ] && echo "PROFILE: $(tr '\n' ' ' < "${arg#falsify:}")" >> "$STUB_LOG"
    previous="$arg"
  done
  hang=""
  if grep -q MUTATED crates/x/src/lib.rs; then hang="${STUB_HANG:-}"; else hang="${STUB_HANG_UNMUTATED:-}"; fi
  # As capped's runner names a test process a memory cap killed.
  if grep -q MUTATED crates/x/src/lib.rs && [ "${STUB_MEMORY_KILL:-}" = 1 ]; then echo hook >> "$BZ_CAPPED_KILLS"; fi
  # As a test's holder does: a process in a session of its own, which outlives the test, under a
  # mutant or, as a leak of the test's own, without one. Without job control it leads no group, so
  # setsid keeps its pid and $! names it.
  if grep -q MUTATED crates/x/src/lib.rs; then session="${STUB_SESSION:-}"; else session="${STUB_SESSION_UNMUTATED:-}"; fi
  if [ -n "$session" ]; then
    setsid sleep "$session" > /dev/null 2>&1 &
    echo "SESSION $!" >> "$STUB_LOG"
  fi
  if [ "$hang" = 1 ]; then
    # Trapped before HANGING is logged: a test signals as soon as it reads HANGING, and a SIGTERM
    # that lands first would end the stub without TERMED.
    [ "${STUB_STUBBORN:-}" = 1 ] && trap 'echo TERMED >> "$STUB_LOG"' TERM
    echo "HANGING $$" >> "$STUB_LOG"
    if [ "${STUB_STUBBORN:-}" = 1 ]; then
      # Outlasts SIGTERM, so falsify waits out its grace before SIGKILL.
      i=0
      while [ $i -lt 20 ]; do sleep 1; i=$((i + 1)); done
    fi
    sleep "${STUB_HANG_SECS:-60}"
  fi
  # Each test with its binary: the library's, then an integration test binary's, x::port.
  { sed 's/^/hook::hook /' rust-tests.txt; [ -e port-tests.txt ] && sed 's/^/x::port /' port-tests.txt
    [ -e target-tests.txt ] && sed 's/^\([^ ]*\) /\1::/' target-tests.txt; } |
  while read -r id name; do
    case "$*" in *"test(=$name)"*) ;; *) continue ;; esac
    # As the default filter, which the falsify profile inherits, leaves the test out of the run.
    left_out "$name" && continue
    at=""
    if [ -e kills.txt ]; then
      while IFS='|' read -r marker test location; do
        if [ "$test" = "$name" ] && grep -q "$marker" crates/x/src/lib.rs; then at="$location"; fi
      done < kills.txt
    fi
    # A test that reads the protocol's shadow, as the edge's tests read its corpus: what it read,
    # and a failure on its assertion where none was written.
    if [ "$name" = "${STUB_READS_SHADOW:-}" ]; then
      if [ -e target/protocol-shadow/corpus.json ]; then
        echo "SHADOW READ: $(tr '\n' ' ' < target/protocol-shadow/corpus.json)" >> "$STUB_LOG"
      else
        at="crates/x/src/lib.rs:13:9"
      fi
    fi
    # A test that fails only in the workspace's build, as one a crate's narrower features pass.
    case "$*" in *--workspace*) [ "$name" = "${STUB_WIDE_FAILS:-}" ] && at="crates/x/src/lib.rs:13:9" ;; esac
    printf '{"type":"test","event":"started","name":"%s$%s"}\n' "$id" "$name"
    # A backtrace lists the product frames a panic passed through.
    if [ -n "$at" ] && [ -n "${RUST_BACKTRACE:-}" ]; then at="$at, at crates/x/src/lib.rs:5:5"; fi
    # A test that leaves state behind passes once, then fails on what it left.
    if [ "${STUB_LEFTOVER:-}" = 1 ]; then
      if [ -e "$STUB_LOG.state" ]; then at="crates/x/src/lib.rs:13:9"; else : > "$STUB_LOG.state"; fi
    fi
    # A flaky test fails once, then passes.
    if [ -n "$at" ] && [ "${STUB_FLAKY:-}" = 1 ]; then
      if [ -e "$STUB_LOG.flaked" ]; then at=""; else : > "$STUB_LOG.flaked"; fi
    fi
    # As nextest reports a test it ended at its time limit.
    if [ "$name" = "${STUB_SLOW_UNMUTATED:-}" ] && ! grep -q MUTATED crates/x/src/lib.rs; then
      printf '{"type":"test","event":"failed","name":"%s$%s","reason":"time limit exceeded"}\n' "$id" "$name"
    elif [ -n "$at" ]; then
      printf '{"type":"test","event":"failed","name":"%s$%s","stdout":"panicked at %s: assertion failed"}\n' "$id" "$name" "$at"
    elif [ "$name" = "${STUB_TOOK_TEST:-}" ]; then
      # As nextest says how long a test took.
      printf '{"type":"test","event":"ok","name":"%s$%s","exec_time":%s}\n' "$id" "$name" "$STUB_TOOK"
    else
      printf '{"type":"test","event":"ok","name":"%s$%s"}\n' "$id" "$name"
    fi
  done
  exit 0
fi
suite() {
  printf '"%s":{"package-name":"%s","binary-name":"%s","testcases":{' "$1" "${3:-hook}" "${4:-hook}"
  sep=""
  while read -r name; do
    if ! left_out "$name"; then
      matched='{"status":"matches"}'
    elif ignored_left_out "$name" && ! all_run; then
      # nextest gives the ignore as the reason ahead of the default filter.
      matched='{"status":"mismatch","reason":"ignored"}'
    else
      matched='{"status":"mismatch","reason":"default-filter"}'
    fi
    printf '%s"%s":{"filter-match":%s}' "$sep" "$name" "$matched"
    sep=","
  done < "$2"
  printf '}}'
}
# A listing that names targets, or with a target that doesn't compile, lists only those it selects.
listed() {
  case "$args" in *--exclude*|*--lib*|*--bin\ *|*--test\ *) selects "$@"; return ;; esac
  [ ! -e nextest-breaks ] || selects "$@"
}
printf '{"rust-suites":{'
sep=""
if listed hook lib hook; then suite hook rust-tests.txt; sep=","; fi
# The crate's binary, whose tests share the library's target.
if [ -e bin-tests.txt ] && listed hook bin hook; then printf '%s' "$sep"; suite hook::bin/hook bin-tests.txt; sep=","; fi
# An integration test binary of crate x, whose tests a Port: commit adds.
if [ -e port-tests.txt ] && listed x test port; then printf '%s' "$sep"; suite x::port port-tests.txt x port; sep=","; fi
# The integration test binaries target-tests.txt names, each its package's.
if [ -e target-tests.txt ]; then
  for target in $(cut -d' ' -f1,2 target-tests.txt | tr ' ' : | sort -u); do
    package="${target%%:*}"; binary="${target#*:}"
    if listed "$package" test "$binary"; then
      grep "^$package $binary " target-tests.txt | cut -d' ' -f3 > "$STUB_LOG.target"
      printf '%s' "$sep"; suite "$package::$binary" "$STUB_LOG.target" "$package" "$binary"; sep=","
    fi
  done
fi
printf '}}'
"#;

/// `cargo`: the binaries' build and `cargo metadata`; from `/`, as the capped rail runs it to
/// build capped, the real cargo.
pub(crate) const STUB_CARGO: &str = r#"#!/bin/sh
# Only the capped rail runs cargo from `/`: it builds the real capped, so the stub hands it the
# first cargo on PATH but its own, found here since the rail passes no variable of the test's on.
if [ "$(pwd)" = / ]; then
  self=$(cd "$(dirname "$0")" && pwd)
  IFS=:
  for dir in $PATH; do
    [ "$dir" != "$self" ] && [ -x "$dir/cargo" ] && exec "$dir/cargo" "$@"
  done
  echo "stub cargo: no cargo on PATH but this one" >&2
  exit 127
fi
echo "CARGO: $*" >> "$STUB_LOG"
if [ "$1" = build ]; then
  echo "BUILD: $* in $(pwd) to $CARGO_TARGET_DIR" >> "$STUB_LOG"
  failed() {
    echo "   Compiling bazhen v0.1.0" >&2
    echo "error[E0425]: cannot find value \`x\` in this scope" >&2
    i=1
    while [ $i -le 25 ]; do echo "  context line $i" >&2; i=$((i + 1)); done
    exit 101
  }
  # STUB_FAIL_BUILD fails every build before it writes anything; STUB_FAIL_BUILD_IF one while a
  # crate's main.rs holds it, once it wrote its binaries, as a cargo that built some does.
  [ "${STUB_FAIL_BUILD:-}" = 1 ] && failed
  # The Rust half's build of a test's crate, which tells it what that crate compiles outside its
  # tests: the library's artifact and its dep-info, naming STUB_DEP_INFO's files, else the
  # library's source.
  case "$*" in *"--message-format json"*)
    # With STUB_BUILD_NEEDS_TESTS=1, a crate whose feature `tripwire` leans on what only its tests
    # turn on in another crate: the build fails with that feature on. =2 fails it either way.
    case "${STUB_BUILD_NEEDS_TESTS:-} $*" in "1 "*--all-features*|"1 "*tripwire*|"2 "*)
      printf '{"reason":"compiler-message","message":{"level":"error","message":"unresolved import `y::testing`","code":{"code":"E0432"},"spans":[{"is_primary":true,"file_name":"crates/x/src/lib.rs","line_start":21}]}}\n'
      echo "error: could not compile \`hook\` (lib) due to 1 previous error" >&2
      exit 101 ;;
    esac
    deps="$CARGO_TARGET_DIR/debug/deps"
    mkdir -p "$deps"
    {
      printf '%s/libhook-1.rlib:' "$deps"
      for source in ${STUB_DEP_INFO:-crates/x/src/lib.rs}; do printf ' %s/%s' "$(pwd -P)" "$source"; done
      echo
    } > "$deps/hook-1.d"
    printf '{"reason":"compiler-artifact","target":{"kind":["lib"]},"filenames":["%s/libhook-1.rlib"]}\n' "$deps"
    exit 0 ;;
  esac
  partly=""
  if [ -n "${STUB_FAIL_BUILD_IF:-}" ] && cat crates/*/src/main.rs 2>/dev/null | grep -qF -- "$STUB_FAIL_BUILD_IF"; then
    partly=1
  fi
  # Cargo takes every folder under crates/ for a workspace member, and needs its manifest.
  for member in crates/*/; do
    [ -d "$member" ] || continue
    if [ ! -e "${member}Cargo.toml" ]; then
      echo "error: failed to load manifest for workspace member $member" >&2
      exit 101
    fi
  done
  folder=""
  previous=""
  for arg in "$@"; do
    [ "$previous" = --profile ] && folder="$arg"
    previous="$arg"
  done
  [ "$folder" = dev ] && folder=debug
  mkdir -p "$CARGO_TARGET_DIR/$folder"
  names=""
  previous=""
  for arg in "$@"; do
    [ "$previous" = --bin ] && names="$names $arg"
    previous="$arg"
  done
  for name in $names; do
    main="crates/$name/src/main.rs"
    bin="$CARGO_TARGET_DIR/$folder/$name"
    # A quoted here-document, so the binary says its main.rs as written, quotes and all.
    { echo '#!/bin/sh'; echo "cat <<'BUILT'"; printf 'BUILT FROM: %s\n' "$(cat "$main")"; echo BUILT; } > "$bin"
    chmod +x "$bin"
    if [ "${STUB_RELATIVE_DEPINFO:-}" = 1 ]; then
      printf '%s: %s\n' "$bin" "$main" > "$bin.d"
    elif [ "${STUB_NO_DEPINFO:-}" != 1 ]; then
      printf '%s: %s/%s\n' "$bin" "$(pwd)" "$main" > "$bin.d"
    fi
  done
  [ -n "$partly" ] && failed
  exit 0
fi
[ "$1" = metadata ] || exit 1
[ "${STUB_FAIL_METADATA:-}" = 1 ] && exit 101
# The Rust half's call, the one with every feature, hangs until it is stopped.
case "$*" in *--all-features*)
  if [ "${STUB_HANG_METADATA:-}" = 1 ]; then echo "HANGING $$" >> "$STUB_LOG"; sleep "${STUB_HANG_SECS:-60}"; fi ;;
esac
# A branch's own report, with the members and resolve graph the Rust half's build scope reads, and
# @PWD@ for the folder it is read in.
if [ -e metadata.json ]; then sed "s|@PWD@|$(pwd -P)|g" metadata.json; exit 0; fi
printf '{"packages":['
sep=""
for manifest in crates/*/Cargo.toml; do
  [ -e "$manifest" ] || continue
  crate="${manifest#crates/}"
  crate="${crate%%/*}"
  kind=lib
  [ -e "crates/$crate/src/main.rs" ] && kind=bin
  printf '%s{"name":"%s","targets":[{"name":"%s","kind":["%s"]}]}' "$sep" "$crate" "$crate" "$kind"
  sep=","
done
printf ']}'
"#;

/// `cargo-mutants`: lists mutants.json, only when given the branch's diff of its Rust source.
pub(crate) const STUB_MUTANTS: &str = r#"#!/bin/sh
echo "MUTANTS: $*" >> "$STUB_LOG"
[ "${STUB_MUTANTS_FAIL:-}" = 1 ] && exit 1
case "$*" in *--in-diff*) ;; *) exit 1 ;; esac
# Only the mutants of the change, and only when given the branch's diff of its Rust source.
for diff in "$@"; do :; done
if [ -e mutants.json ] && grep -q '^+fn b' "$diff"; then cat mutants.json; else echo "[]"; fi
"#;
