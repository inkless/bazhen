#!/bin/sh
# Builds two releases from this checkout's last commit, for tests/update/try.ts: 0.1.0, and 0.2.0,
# whose database has a table more and whose daemon crashes once a file `crash` is beside it, or ends
# with an error right after it changed the database where a file `fails` is.
# `tests/update/two-versions.sh <folder> [one]` puts their archives there, with `one` 0.1.0's alone.
# They are built from a copy of the checkout, in target/two-versions/, so nothing here changes. They are
# optimized as `release` is, not as what ships, which takes far longer.
set -eu
mkdir -p "$1"
to=$(cd "$1" && pwd)
cd "$(dirname "$0")/../.."
here=$PWD
source=$here/target/two-versions
make web-build

rm -rf "$source/checkout"
git clone --quiet . "$source/checkout"
cd "$source/checkout"
git config user.name Trial
git config user.email trial@example.invalid
git config commit.gpgsign false
ln -s "$here/node_modules" node_modules
cp "$here/apps/web/dist.pack" apps/web/dist.pack
export CARGO_TARGET_DIR="$source/target"
system=$(rustc -vV | sed -n 's/^host: //p')

build() {
  sed -i.before "s/^version = \"[^\"]*\"\$/version = \"$1\"/" Cargo.toml
  grep -q "^version = \"$1\"\$" Cargo.toml
  cargo update --quiet --workspace
  git commit --quiet --no-verify --all --message "$1"
  scripts/build-daemon-packed.sh
  cargo build --profile release-holder --quiet --locked -p bazhen-holder
  built=$CARGO_TARGET_DIR/release
  node scripts/licences.ts "$system" "$built/bazhen-daemon" "$source/licences.txt"
  node scripts/release-archive.ts "$to" "$system" "$source/licences.txt" "$built/bazhen" \
    "$built/bazhen-daemon" "$CARGO_TARGET_DIR/release-holder/bazhen-holder" "$built/bazhen-hook"
}

build 0.1.0
[ "${2-}" != one ] || exit 0
node - crates/bazhen-store/src/migrations.rs crates/bazhen-daemon-bin/src/main.rs \
  crates/bazhen-store/src/lib.rs <<'JS'
const { readFileSync, writeFileSync } = require("node:fs");
const file = process.argv[2];
const text = readFileSync(file, "utf8");
const start = text.indexOf("pub const MIGRATIONS: ");
const end = text.indexOf("\n];", start);
if (start < 0 || end < 0) throw new Error(`${file} has no list of migrations`);
const more = '\n    sql("2999-01-01-trial", "CREATE TABLE trial (id INTEGER PRIMARY KEY) STRICT;"),';
writeFileSync(file, text.slice(0, end) + more + text.slice(end));

const program = process.argv[3];
const main = readFileSync(program, "utf8");
const begins = "fn main() -> std::process::ExitCode {\n";
if (!main.includes(begins)) throw new Error(`${program} has no main`);
const crashes = `    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if std::env::current_exe().is_ok_and(|own| own.with_file_name("crash").exists()) {
            std::process::abort();
        }
    });
`;
writeFileSync(program, main.replace(begins, begins + crashes));

const store = process.argv[4];
const opens = readFileSync(store, "utf8");
const changed = "            copies::keep_newest(&store.db, path, &copy);\n";
if (opens.split(changed).length !== 2) throw new Error(`${store} changes no database`);
const fails = `            if std::env::current_exe().is_ok_and(|own| own.with_file_name("fails").exists()) {
                eprintln!("broken on purpose, after the database was changed");
                std::process::exit(1);
            }
`;
writeFileSync(store, opens.replace(changed, () => changed + fails));
JS
build 0.2.0
