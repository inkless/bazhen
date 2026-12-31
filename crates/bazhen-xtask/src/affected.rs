//! Which of CI's test jobs a pull request's change can affect: `cargo xtask affected`. Any event
//! but a pull request, and any change it can't place, runs everything; so does a change to what
//! every job builds or runs with (the lockfiles, the toolchain, CI, the Makefile, scripts, the
//! standards, xtask, the fuzz crates) or to a member's manifest, as cargo unifies the features
//! of a dependency members share. A change only to crates runs the Rust tests of each crate
//! that can see it: every crate whose build changes with it, through a cargo dependency or a
//! binary its code runs (`RUNS`), and every crate whose tests use one of those, through a
//! dev-dependency or a binary they run (`TESTED_WITH`); with the tests that read every file of
//! the repository (`READERS`). api and e2e run when a crate they build changed. A change to
//! the web clients or the design runs, of Rust, only the tests that read it: `READERS`, and
//! those `WEB_READ_BY` names; and e2e. api runs too when it changes what `make dev` starts; the
//! gallery job, which draws the clients' and the design's stories, runs for a change to them, or
//! to a crate the rail and the cap that run them build on. A change to the browser suite,
//! `tests/e2e`, runs e2e, the gallery too unless it is to a spec the gallery doesn't run, and of
//! Rust only `READERS`. A change to the desktop window or its suite, `apps/electron` and
//! `tests/desktop`, runs that suite, and of Rust only `READERS`.
//! A crate's fuzz crate is built when a member its manifest names by path is one whose build
//! changes. A script under `scripts/` runs only what `SCRIPTS` says reaches it, beside the jobs
//! every pull request runs; one it doesn't place runs everything. A change to the Makefile runs
//! no job `select` gates when each target it changes is one of `CHECK_ONLY_TARGETS`, and
//! everything when it changes any other target, or anything outside a target.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::cli::Exit;
use crate::gate::{Env, Host};

/// Files whose change runs everything: each is read by every build, or by CI itself, or is built
/// into a crate from a folder of prose. The
/// Makefile is too, but a change to it is told by the targets it changes (`CHECK_ONLY_TARGETS`).
const FULL_FILES: [&str; 10] = [
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    "clippy.toml",
    "deny.toml",
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    ".nvmrc",
    ".npmrc",
];

/// Folders whose change runs everything. xtask is a crate, but it builds and runs every gate. A
/// script is placed by `SCRIPTS` instead.
const FULL_DIRS: [&str; 7] = [
    ".cargo/",
    ".config/",
    ".github/",
    "standards/",
    "crates/bazhen-xtask/",
    // The CLI writes them: `bazhen plugins example` and `bazhen skills example`. The tests of each run
    // it.
    "docs/examples/plugins/",
    "docs/examples/skills/",
];

/// Prose: no build, server or browser reads it, but the readers in `READERS` may. The agents'
/// skills are read by agents and by the standards gate, which `check` runs on every change.
const DOCS_DIRS: [&str; 3] = ["docs/", "site/", ".agents/skills/"];

/// The web client, its design system, the design, and the scripts `make tokens` writes the
/// client's tokens from the design with, by the prefixes of their paths: no crate builds on,
/// embeds or lists them, so of Rust only the readers that read them, and those `WEB_READ_BY`
/// names, run for them. e2e drives the client. Kept so by
/// `names_every_crate_source_that_reads_the_web_client_or_the_design`.
const WEB_PATHS: [&str; 6] = [
    "apps/web/",
    "design/",
    "packages/web-ui/",
    "scripts/token-source.",
    "scripts/tokens.",
    "scripts/tokens-web.",
];

fn in_web(path: &str) -> bool {
    WEB_PATHS.iter().any(|p| path.starts_with(p))
}

/// `(path, crate)`: a file, or a folder ending in `/`, of `WEB_PATHS` the crate's tests read.
const WEB_READ_BY: [(&str, &str); 4] = [
    // `looks_for_the_bundle_where_the_web_clients_build_leaves_it`, in src/web.rs.
    ("apps/web/vite.config.ts", "bazhen-daemon"),
    ("apps/web/index.html", "bazhen-daemon"),
    // `imports_into_vites_config_only_what_runs_api_when_it_changes`, below.
    ("apps/web/vite.config.ts", "bazhen-xtask::bin/bazhen-xtask"),
    (VITE_CONFIG_IMPORTS, "bazhen-xtask::bin/bazhen-xtask"),
];

/// `(path, crate)`: a page of `docs/` the crate's tests hold to its code, but those of `READERS`.
const DOCS_READ_BY: [(&str, &str); 4] = [
    // `src/config/documented.rs`: the examples of config.toml.
    ("docs/configuration.md", "bazhen-config"),
    ("docs/keys.md", "bazhen-config"),
    ("docs/opencode-elsewhere.md", "bazhen-config"),
    // `the_docs_name_each_prompt_file_and_what_it_can_use`, in src/tests.rs.
    ("docs/presets.md", "bazhen-work-config"),
];

/// Whether `path` is of what `make dev`, which `make test-make-dev` runs, starts vite with: its
/// config, its package and the rest outside `src/`, and the module of `src/` the config imports.
fn starts_dev_server(path: &str) -> bool {
    path == VITE_CONFIG_IMPORTS
        || path
            .strip_prefix("apps/web/")
            .is_some_and(|rest| !rest.starts_with("src/"))
}

/// The one module of the web app's `src/` its vite config imports.
const VITE_CONFIG_IMPORTS: &str = "apps/web/src/dev/gallery.ts";

/// What a script reaches beyond the jobs every pull request runs, `check` and falsify, and the
/// readers of `READERS`: the crates whose tests run or read it, and whether e2e, the gallery,
/// whose stories run in e2e's folder, and the desktop window's suite do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reach {
    pub(crate) crates: &'static [&'static str],
    pub(crate) e2e: bool,
    pub(crate) gallery: bool,
    pub(crate) desktop: bool,
}

/// Run only by what `check` runs: its vitest suites, its standards, lints and generated files,
/// or by nothing CI runs on a pull request.
const CHECK: Reach = Reach {
    crates: &[],
    e2e: false,
    gallery: false,
    desktop: false,
};
/// Run or read by falsify's own tests, or imported by a script they read, as well as by `check`.
const FALSIFY: Reach = Reach {
    crates: &["bazhen-falsify"],
    e2e: false,
    gallery: false,
    desktop: false,
};
/// Imported by the browser suite, or of it.
const E2E: Reach = Reach {
    crates: &[],
    e2e: true,
    gallery: true,
    desktop: false,
};
/// A spec of the browser suite the gallery doesn't run.
const E2E_SPEC: Reach = Reach {
    crates: &[],
    e2e: true,
    gallery: false,
    desktop: false,
};

/// The desktop window or its suite, which nothing else runs.
const DESKTOP: Reach = Reach {
    crates: &[],
    e2e: false,
    gallery: false,
    desktop: true,
};

/// The desktop window and its suite.
const DESKTOP_DIRS: [&str; 2] = ["apps/electron/", "tests/desktop/"];
/// The desktop window's line to another computer, which the suite on two computers drives over real
/// ssh (`tests/computers/line.spec.ts`), a step of CI's api job.
const DESKTOP_LINE: &str = "apps/electron/src/remote/";

/// The browser suite, its gallery and their baselines: run by e2e and the gallery, and of Rust
/// read only by `READERS`. Not of `WEB_PATHS`, as the scan for pins must read the suite's
/// package, which pins Playwright. Kept so by `names_every_crate_source_that_reads_the_browser_suite`.
const E2E_SUITE: &str = "tests/e2e/";

/// Whether `path` is a spec of the browser suite but the gallery's, the one its config runs. Kept
/// so by `keeps_every_file_the_gallery_loads_from_naming_another_spec`.
fn spec_beside_the_gallery(path: &str) -> bool {
    path.strip_prefix(E2E_SUITE).is_some_and(|name| {
        !name.contains('/') && name.ends_with(".spec.ts") && name != "gallery.spec.ts"
    })
}

/// `(path, reach)`: each script under `scripts/` that runs less than everything, by its path, or
/// a folder's, ending `/`. One not here runs everything, as `xtask.sh` and `capped-runner.sh`
/// do, which every job runs through; but a test of vitest's in `scripts/` itself
/// (`vitest_test`), which only `check` runs, reaches `CHECK` unless it is here. The check of the
/// page a release carries (`page-check.ts`) isn't, nor what it imports: the api job runs it. The token
/// scripts are of `WEB_PATHS`. Kept so by `places_each_script_by_what_reads_it`.
pub(crate) const SCRIPTS: [(&str, Reach); 27] = [
    ("scripts/check-standards.ts", FALSIFY),
    ("scripts/e2e-job-limits.ts", CHECK),
    ("scripts/e2e-shards.ts", E2E),
    ("scripts/e2e-time-limit.ts", E2E),
    ("scripts/engine-snapshot.medium.test.ts", CHECK),
    (
        "scripts/engine-snapshot/",
        Reach {
            crates: &["bazhen-tools"],
            e2e: false,
            gallery: false,
            desktop: false,
        },
    ),
    ("scripts/falsify-read.ts", FALSIFY),
    ("scripts/falsify-reporter.fixtures/", CHECK),
    ("scripts/falsify-reporter.ts", FALSIFY),
    ("scripts/falsify-serve.ts", FALSIFY),
    ("scripts/fonts.ts", CHECK),
    ("scripts/icons.ts", CHECK),
    ("scripts/lint-config.medium.test.ts", FALSIFY),
    ("scripts/lint-config.ts", FALSIFY),
    ("scripts/lint-plugin.ts", FALSIFY),
    ("scripts/lint-shell.sh", CHECK),
    ("scripts/number-fixtures.test.ts", FALSIFY),
    ("scripts/number-fixtures.ts", FALSIFY),
    ("scripts/protocol-schema.ts", FALSIFY),
    ("scripts/rerun-unacquired.ts", CHECK),
    ("scripts/site-check.ts", CHECK),
    ("scripts/standards-corpus-cases.ts", FALSIFY),
    ("scripts/standards-corpus.test.ts", FALSIFY),
    ("scripts/standards-corpus.ts", FALSIFY),
    ("scripts/standards-walk.ts", CHECK),
    ("scripts/terminal-font.ts", CHECK),
    ("scripts/test-calls.ts", FALSIFY),
];

/// Whether `path` is a test vitest's projects take from `scripts/` itself, not a folder in it:
/// `scripts/*.test.ts`, the medium ones among them.
fn vitest_test(path: &str) -> bool {
    path.strip_prefix("scripts/")
        .is_some_and(|name| !name.contains('/') && name.ends_with(".test.ts"))
}

/// What the script at `path` reaches, `None` when `SCRIPTS` doesn't place it and it is no test
/// of vitest's.
fn script(path: &str) -> Option<Reach> {
    let listed = SCRIPTS.iter().find(|(at, _)| {
        if at.ends_with('/') {
            path.starts_with(at)
        } else {
            path == *at
        }
    });
    match listed {
        Some((_, reach)) => Some(*reach),
        None => vitest_test(path).then_some(CHECK),
    }
}

/// The Makefile's targets no job `select` gates runs, through `$(MAKE)`, a prerequisite or
/// `scripts/check.sh`, and that no crate, test suite, action or script names to make: a change to
/// them alone needs only the jobs every pull request runs. Kept so by
/// `holds_each_check_only_target_out_of_every_gated_job`.
pub(crate) const CHECK_ONLY_TARGETS: [&str; 25] = [
    "check-ts",
    "coverage-rust",
    "coverage-ts",
    "font-terminal",
    "fonts",
    "fonts-verify",
    "format",
    "format-check",
    "format-rust",
    "gate-fmt",
    "help",
    "icons",
    "icons-check",
    "icons-verify",
    "lint",
    "lint-config",
    "lint-config-check",
    "lint-shell",
    "rust-schema",
    "schema",
    "schema-check",
    "standards",
    "test-medium",
    "tokens-check",
    "web-preview",
];

/// What a change to the Makefile changed: the targets whose lines it changed, added or removed,
/// or why it can't be told.
pub(crate) type MakefileChange = Result<BTreeSet<String>, String>;

/// A Makefile's lines outside any target, and each target's lines by its name.
type Blocks = (Vec<String>, BTreeMap<String, Vec<String>>);

/// The Makefile `text` read as make reads it, a line continued with `\` joined to the next: its
/// lines outside any target, in order, and each target's own lines, its `.PHONY` line, rule and
/// recipe, by its name. make passes over comments and blank lines, so they are left out.
///
/// # Errors
///
/// A conditional or a `define`, which can hide a rule or a recipe line from a reading line by
/// line, a rule naming more than one target or a pattern, or a recipe line before any rule.
fn makefile_blocks(text: &str) -> Result<Blocks, String> {
    let mut joined: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        if open {
            if let Some(last) = joined.last_mut() {
                last.push('\n');
                last.push_str(line);
            }
        } else {
            joined.push(line.to_owned());
        }
        // make continues a line that ends in an odd count of backslashes: an even count is
        // backslashes escaped.
        open = line.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
    }
    let (mut outside, mut targets) = (Vec::new(), BTreeMap::<String, Vec<String>>::new());
    let mut current: Option<String> = None;
    for line in joined {
        if line.starts_with('\t') {
            let Some(name) = &current else {
                return Err("has a recipe line before any rule".to_owned());
            };
            targets.entry(name.clone()).or_default().push(line);
            continue;
        }
        let bare = line.trim_start();
        if bare.is_empty() || bare.starts_with('#') {
            continue;
        }
        let word = bare.split_whitespace().next().unwrap_or_default();
        if matches!(
            word,
            "define" | "endef" | "ifeq" | "ifneq" | "ifdef" | "ifndef" | "else" | "endif"
        ) {
            return Err(format!("has `{word}`, which this reading can't follow"));
        }
        let rule = line
            .split_once(':')
            .filter(|(_, rest)| !rest.starts_with('=') && !rest.starts_with(":="))
            .map(|(names, _)| names.trim());
        match rule {
            Some(".PHONY") => {
                let named = line.split_once(':').map_or("", |(_, rest)| rest.trim());
                if named.split_whitespace().count() == 1 {
                    targets
                        .entry(named.to_owned())
                        .or_default()
                        .push(line.clone());
                    current = None;
                } else {
                    outside.push(line);
                    current = None;
                }
            }
            Some(names) if !names.contains('=') => {
                if names.starts_with('.') {
                    outside.push(line);
                    current = None;
                    continue;
                }
                if names.contains(char::is_whitespace) || names.contains(['%', '$']) {
                    return Err(format!(
                        "has a rule for `{names}`, which this reading can't place"
                    ));
                }
                targets
                    .entry(names.to_owned())
                    .or_default()
                    .push(line.clone());
                current = Some(names.to_owned());
            }
            _ => {
                outside.push(line);
                current = None;
            }
        }
    }
    Ok((outside, targets))
}

/// The targets whose lines differ between the Makefile at the merge base, `base`, and at HEAD,
/// `head`, a target only one has among them.
///
/// # Errors
///
/// Either can't be read as `makefile_blocks` reads one, they differ outside any target, or a
/// target they change has a `$` outside its recipe.
pub(crate) fn makefile_change(base: &str, head: &str) -> MakefileChange {
    let (base_outside, base_targets) =
        makefile_blocks(base).map_err(|why| format!("at the base {why}"))?;
    let (head_outside, head_targets) = makefile_blocks(head)?;
    if base_outside != head_outside {
        return Err("changes a line outside any target".to_owned());
    }
    let changed: BTreeSet<String> = base_targets
        .keys()
        .chain(head_targets.keys())
        .filter(|name| base_targets.get(*name) != head_targets.get(*name))
        .cloned()
        .collect();
    // make expands a rule line as it reads the Makefile, for whatever target it then makes: an
    // `$(eval)` or `$(shell)` there reaches past the target it is written on.
    for name in &changed {
        let lines = base_targets
            .get(name)
            .into_iter()
            .chain(head_targets.get(name))
            .flatten();
        if lines
            .filter(|line| !line.starts_with('\t'))
            .any(|line| line.contains('$'))
        {
            return Err(format!(
                "changes a rule line of {name}, which make expands as it reads"
            ));
        }
    }
    Ok(changed)
}

/// A test binary that reads files across the repository, outside its crate's folder. It starts no
/// binary of another crate: a run of these alone builds them and nothing else (`gate`).
pub(crate) struct Reader {
    /// `<crate>::<binary>`: the test binary of `crates/<crate>/tests/<binary>.rs`, which lists
    /// the repository's files.
    pub(crate) binary: &'static str,
    /// Whether a change to the path can change what it finds.
    pub(crate) reads: fn(&str) -> bool,
}

pub(crate) const READERS: [Reader; 4] = [
    // Every tracked file but the web's, which installs no tool, for a tool named at a version
    // other than its pin. Its scan skips `WEB_PATHS`, held to them by
    // `skips_in_the_scan_for_pins_what_the_web_holds`.
    Reader {
        binary: "bazhen-xtask::pins",
        reads: |path| !in_web(path),
    },
    // Every TypeScript file, for paths into target/.
    Reader {
        binary: "bazhen-falsify::census",
        reads: is_typescript,
    },
    // Every crate's Rust source, for what the tables here say the crates read and run, and the
    // Makefile, the scripts but the web's and the e2e suite, for what they make and import: the
    // guards that hold them so are this crate's unit tests, which a test binary can't reach.
    Reader {
        binary: "bazhen-xtask::bin/bazhen-xtask",
        reads: |path| {
            (path.starts_with("crates/") && extension(path) == "rs")
                || path == "Makefile"
                || (path.starts_with("scripts/") && !in_web(path))
                || path.starts_with(E2E_SUITE)
        },
    },
    // The pages of docs/ itself, which it holds the list and the text of `bazhen docs` to.
    Reader {
        binary: "bazhen::docs",
        reads: |path| {
            extension(path) == "md"
                && path
                    .strip_prefix("docs/")
                    .is_some_and(|page| !page.contains('/'))
        },
    },
];

/// Sources that list the repository's files but that no test runs over this repository, each
/// with why. Kept, with `READERS`, to every source that runs `git ls-files`.
#[cfg(test)]
const NOT_READERS: [(&str, &str); 8] = [
    (
        "crates/bazhen-standards/src/tree.rs",
        "lists the tree the standards run over; its test lists a scratch repository",
    ),
    (
        "crates/bazhen-test-real/src/context.rs",
        "copies a worktree's untracked files into a container, only when make test-real runs",
    ),
    (
        "crates/bazhen-xtask/tests/wrapper.rs",
        "copies every crate into a workspace whose xtask it builds and formats: what it builds is \
         what cargo selects xtask's tests for, rustfmt's verdict on the copy is `check`'s, and a \
         member's manifest, which cargo reads to build in the copy, runs everything",
    ),
    (
        "crates/bazhen-falsify/src/rust_half.rs",
        "reads the sources of the branch falsify judges; its tests judge throwaway repositories",
    ),
    (
        "crates/bazhen-falsify/src/rust_half/records.rs",
        "reads the sources of the branch whose records it checks; its tests check throwaway \
         repositories",
    ),
    (
        "crates/bazhen-worktrees/src/included.rs",
        "lists a user's repository as an agent starts in it; its tests list throwaway repositories",
    ),
    (
        "crates/bazhen-worktrees/src/diff.rs",
        "lists the new files of a user's checkout; its tests list throwaway repositories",
    ),
    (
        "crates/bazhen-worktrees/src/gone.rs",
        "lists a user's worktree before it is taken away; its tests list throwaway repositories",
    ),
];

/// What `make test-api` builds and runs the tests of.
const API_ROOTS: [&str; 4] = [
    "bazhen-daemon-bin",
    "bazhen",
    "bazhen-holder",
    "bazhen-hook",
];
/// What `make test-gallery` builds: the gallery rail, which CI's gallery job alone runs on a real
/// docker, and the cap the rail and the renderer run under. The gallery runs for what these build
/// on alone, not for `RUNS`: they run no daemon, and all the rail takes of xtask, the tools' pins,
/// runs everything. Kept so by `leaves_out_of_the_gallery_no_crate_its_rail_runs_but_xtask`.
const GALLERY_ROOTS: [&str; 2] = ["bazhen-capped", "bazhen-test-real"];
/// What `make test-e2e` builds.
const E2E_ROOTS: [&str; 5] = [
    "bazhen-daemon-bin",
    "bazhen-hook",
    "bazhen-peer",
    "bazhen-holder",
    "bazhen-testkit",
];

/// `(a, b)`: a's own code, in `src/` or `build.rs`, runs b's binary or reads b's files, which no
/// cargo dependency shows; so what a builds changes with b. With `TESTED_WITH` and `NOT_EDGES`,
/// kept to what the sources show by `names_each_edge_its_sources_show`.
pub(crate) const RUNS: [(&str, &str); 40] = [
    ("bazhen", "bazhen-agents"),
    ("bazhen", "bazhen-daemon-bin"),
    ("bazhen", "bazhen-work-config"),
    ("bazhen-agents", "bazhen"),
    ("bazhen-agents", "bazhen-capped"),
    ("bazhen-daemon", "bazhen"),
    ("bazhen-daemon", "bazhen-hook"),
    ("bazhen-falsify", "bazhen-capped"),
    ("bazhen-harness", "bazhen-daemon-bin"),
    ("bazhen-harness", "bazhen-hook"),
    ("bazhen-peer", "bazhen-capped"),
    ("bazhen-peer", "bazhen-hook"),
    ("bazhen-runtime-holder", "bazhen-daemon-bin"),
    ("bazhen-soak", "bazhen-daemon-bin"),
    ("bazhen-soak", "bazhen-hook"),
    ("bazhen-standards", "bazhen"),
    ("bazhen-standards", "bazhen-config"),
    ("bazhen-standards", "bazhen-core"),
    ("bazhen-standards", "bazhen-daemon"),
    ("bazhen-standards", "bazhen-daemon-bin"),
    ("bazhen-standards", "bazhen-falsify"),
    ("bazhen-standards", "bazhen-harness"),
    ("bazhen-standards", "bazhen-holder"),
    ("bazhen-standards", "bazhen-holder-engine"),
    ("bazhen-standards", "bazhen-holder-proto"),
    ("bazhen-standards", "bazhen-hook"),
    ("bazhen-standards", "bazhen-peer"),
    ("bazhen-standards", "bazhen-protocol"),
    ("bazhen-standards", "bazhen-store"),
    ("bazhen-standards", "bazhen-terminals"),
    ("bazhen-standards", "bazhen-test-signal"),
    ("bazhen-standards", "bazhen-tools"),
    ("bazhen-standards", "bazhen-work"),
    ("bazhen-standards", "bazhen-work-config"),
    ("bazhen-standards", "bazhen-xtask"),
    ("bazhen-test-real", "bazhen-xtask"),
    ("bazhen-tools", "bazhen"),
    ("bazhen-tools", "bazhen-holder-engine"),
    ("bazhen-xtask", "bazhen-protocol"),
    ("bazhen-xtask", "bazhen-work"),
];

/// `(a, b)`: only a's tests, examples or benches run b's binary or read b's files. What a builds
/// doesn't change with b, so no crate that runs a's binary need run its tests again.
pub(crate) const TESTED_WITH: [(&str, &str); 8] = [
    ("bazhen-capped", "bazhen"),
    ("bazhen-daemon-bin", "bazhen"),
    ("bazhen-daemon-bin", "bazhen-hook"),
    ("bazhen-hook", "bazhen"),
    ("bazhen-soak", "bazhen"),
    ("bazhen-stand-in-daemon", "bazhen"),
    ("bazhen-test-real", "bazhen"),
    ("bazhen-test-signal", "bazhen"),
];

/// Pairs the source scan finds that are no edge, each with why: the name is data, and a never
/// runs or reads b.
#[cfg(test)]
const NOT_EDGES: [(&str, &str, &str); 36] = [
    (
        "bazhen-access",
        "bazhen",
        "a site that serves the daemon, in its tests, and the command its refusals name",
    ),
    ("bazhen-client", "bazhen-daemon-bin", LAYOUT_PATHS),
    ("bazhen-client", "bazhen-holder", LAYOUT_PATHS),
    ("bazhen-client", "bazhen-hook", LAYOUT_PATHS),
    (
        "bazhen-config",
        "bazhen",
        "the folder of a home, in its tests' throwaway homes",
    ),
    ("bazhen-falsify", "bazhen", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-daemon-bin", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-hook", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-peer", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-protocol", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-stand-in-daemon", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-test-real", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-work-config", FALSIFY_FIXTURES),
    ("bazhen-falsify", "bazhen-xtask", FALSIFY_FIXTURES),
    (
        "bazhen-daemon",
        "bazhen-daemon-bin",
        "the binary it is built into, which its tests stand in for",
    ),
    ("bazhen-harness", "bazhen", "the client name it gives codex"),
    ("bazhen-install", "bazhen", INSTALLED_FILES),
    ("bazhen-install", "bazhen-daemon-bin", INSTALLED_FILES),
    ("bazhen-install", "bazhen-holder", INSTALLED_FILES),
    ("bazhen-install", "bazhen-hook", INSTALLED_FILES),
    (
        "bazhen",
        "bazhen-hook",
        "a file its tests of an install write themselves",
    ),
    (
        "bazhen-lent",
        "bazhen",
        "the name the lent tools go by in a session",
    ),
    (
        "bazhen-opencode",
        "bazhen",
        "the name its entry among a session's instructions goes by",
    ),
    (
        "bazhen-holder",
        "bazhen",
        "a process's argv in its tests' process tables",
    ),
    (
        "bazhen-peer",
        "bazhen",
        "a process's argv in its tests' process tables",
    ),
    (
        "bazhen-protocol",
        "bazhen",
        "a name its tests check against the name rules",
    ),
    (
        "bazhen-terminals",
        "bazhen",
        "the name its tests keep a copy of their own program under",
    ),
    (
        "bazhen-xtask",
        "bazhen",
        "a package in cargo metadata fixtures",
    ),
    (
        "bazhen-xtask",
        "bazhen-capped",
        "a package test-containment selects for cargo",
    ),
    (
        "bazhen-xtask",
        "bazhen-daemon-bin",
        "a package in cargo metadata fixtures",
    ),
    (
        "bazhen-xtask",
        "bazhen-holder",
        "a package the test gates select for cargo, so its features are on, and test-containment \
         has cargo build",
    ),
    (
        "bazhen-xtask",
        "bazhen-hook",
        "a package test-containment has cargo build",
    ),
    (
        "bazhen-xtask",
        "bazhen-stand-in-daemon",
        "a package test-holder selects for cargo",
    ),
    (
        "bazhen-xtask",
        "bazhen-standards",
        "the file its message says to edit",
    ),
    (
        "bazhen-xtask",
        "bazhen-tools",
        "a binary's name in the wrapper's fixtures",
    ),
    (
        "bazhen-work-config",
        "bazhen",
        "the name of the prompt that holds Bazhen's text, and of its placeholder",
    ),
];

/// Why `bazhen-install` names the programs.
#[cfg(test)]
const INSTALLED_FILES: &str =
    "a file it copies from the folder it is told of, which its tests write themselves";

#[cfg(test)]
const LAYOUT_PATHS: &str =
    "a file name it makes a path of, in a checkout or an install: it runs none";

#[cfg(test)]
const FALSIFY_FIXTURES: &str = "fixture trees, stub tool output and listings: its rail tests \
                                judge throwaway repositories";

fn extension(path: &str) -> String {
    std::path::Path::new(path)
        .extension()
        .map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase())
}

fn is_typescript(path: &str) -> bool {
    ["ts", "tsx", "mts", "cts"].contains(&extension(path).as_str())
}

/// A workspace member: its folder from the repository's root, ending `/`, the members it builds
/// on (normal and build dependencies), those only its tests use (dev-dependencies), its
/// binaries' names, and, when it has a fuzz crate (`<dir>fuzz/`), the members that crate builds
/// on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Member {
    pub(crate) dir: String,
    pub(crate) links: BTreeSet<String>,
    pub(crate) dev: BTreeSet<String>,
    pub(crate) bins: Vec<String>,
    pub(crate) fuzz: Option<BTreeSet<String>>,
}

/// The workspace's members, by name.
pub(crate) type Graph = BTreeMap<String, Member>;

/// The members `cargo metadata --no-deps --format-version 1` printed as `json`. A member's own
/// dependencies on the workspace are path dependencies, so `--no-deps` names them all.
pub(crate) fn graph(json: &str) -> Result<Graph, String> {
    let metadata: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let root = metadata
        .get("workspace_root")
        .and_then(Value::as_str)
        .ok_or("no workspace_root")?;
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("no `packages` list")?;
    let str_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut members = Graph::new();
    for package in packages {
        let name = str_of(package, "name").ok_or("a package with no name")?;
        let dir = str_of(package, "manifest_path")
            .and_then(|m| {
                let rel = m.strip_prefix(root)?.strip_prefix('/')?;
                Some(format!("{}/", rel.strip_suffix("/Cargo.toml")?))
            })
            .ok_or_else(|| format!("{name}'s manifest is not a Cargo.toml under {root}"))?;
        let list = |key: &str| package.get(key).and_then(Value::as_array).cloned();
        let deps = list("dependencies").unwrap_or_default();
        let named = |dev: bool| -> BTreeSet<String> {
            deps.iter()
                .filter(|d| (d.get("kind").and_then(Value::as_str) == Some("dev")) == dev)
                .filter_map(|d| str_of(d, "name"))
                .collect()
        };
        let (links, dev) = (named(false), named(true));
        let bins = list("targets")
            .unwrap_or_default()
            .iter()
            .filter(|t| {
                t.get("kind")
                    .and_then(Value::as_array)
                    .is_some_and(|k| k.iter().any(|k| k == "bin"))
            })
            .filter_map(|t| str_of(t, "name"))
            .collect();
        members.insert(
            name,
            Member {
                dir,
                links,
                dev,
                bins,
                fuzz: None,
            },
        );
    }
    if members.is_empty() {
        return Err("no crate".to_owned());
    }
    let known: BTreeSet<String> = members.keys().cloned().collect();
    for member in members.values_mut() {
        member.links.retain(|d| known.contains(d));
        member.dev.retain(|d| known.contains(d));
    }
    Ok(members)
}

/// The Rust tests a run takes, or the fuzz crates it builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Rust {
    All,
    /// These crates', and of tests these test binaries' (`<crate>::<binary>`); none when empty.
    Only(BTreeSet<String>),
}

impl Rust {
    /// As a step's output: `all`, `none`, or the names joined by `,`.
    pub(crate) fn line(&self) -> String {
        match self {
            Self::All => "all".to_owned(),
            Self::Only(items) if items.is_empty() => "none".to_owned(),
            Self::Only(items) => items.iter().cloned().collect::<Vec<_>>().join(","),
        }
    }
}

/// Which suites that draw in a pinned container run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Drawn {
    /// Whether the gallery job, which draws the client's stories, runs: for the client and the
    /// design, the browser suite's files but its other specs, the crates the rail and the cap that
    /// run it build on, and for what runs everything.
    pub(crate) gallery: bool,
    /// Whether the desktop window's suite runs: for the window, the suite, and for what runs
    /// everything.
    pub(crate) desktop: bool,
}

/// What a change runs, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) rust: Rust,
    pub(crate) api: bool,
    pub(crate) e2e: bool,
    pub(crate) drawn: Drawn,
    /// Whether the Rust gates (clippy, cargo-deny, the schema, the holder's mutants and the
    /// namespace tests) run: only for what they read, a crate or what runs everything.
    pub(crate) gates: bool,
    /// The crates whose fuzz crate builds on a member the change rebuilds, named as members:
    /// a fuzz crate is a workspace of its own, which no other job builds.
    pub(crate) fuzz: Rust,
    pub(crate) why: String,
}

impl Selection {
    pub(crate) fn full(why: String) -> Self {
        Self {
            rust: Rust::All,
            api: true,
            e2e: true,
            drawn: Drawn {
                gallery: true,
                desktop: true,
            },
            gates: true,
            fuzz: Rust::All,
            why,
        }
    }

    /// The selection as the `name=value` lines a step writes to `$GITHUB_OUTPUT`.
    pub(crate) fn lines(&self) -> String {
        format!(
            "rust={}\napi={}\ne2e={}\ngallery={}\ndesktop={}\ngates={}\nfuzz={}\n",
            self.rust.line(),
            self.api,
            self.e2e,
            self.drawn.gallery,
            self.drawn.desktop,
            self.gates,
            self.fuzz.line()
        )
    }
}

/// Where a changed path belongs.
#[derive(Debug, PartialEq, Eq)]
enum Place<'g> {
    /// Read by every job, or not known: everything runs.
    Everything(&'static str),
    Docs,
    Web,
    /// A script, the browser suite or the desktop window, by what reaches it.
    Reaches(Reach),
    Crate(&'g str),
}

fn place<'g>(path: &str, graph: &'g Graph) -> Place<'g> {
    if path.starts_with("crates/") && path.contains("/fuzz/") {
        return Place::Everything("a fuzz crate");
    }
    if in_web(path) {
        return Place::Web;
    }
    if spec_beside_the_gallery(path) {
        return Place::Reaches(E2E_SPEC);
    }
    if path.starts_with(E2E_SUITE) {
        return Place::Reaches(E2E);
    }
    if DESKTOP_DIRS.iter().any(|d| path.starts_with(d)) {
        return Place::Reaches(DESKTOP);
    }
    if path.starts_with("scripts/") {
        return script(path).map_or(
            Place::Everything("a script nothing here places"),
            Place::Reaches,
        );
    }
    if FULL_FILES.contains(&path) || FULL_DIRS.iter().any(|d| path.starts_with(d)) {
        return Place::Everything("what every job builds or runs with");
    }
    // A dependency or feature one member's manifest names changes how every member that shares
    // the dependency builds, as `cargo test --workspace` unifies its features: no closure over
    // the members shows which.
    if graph
        .values()
        .any(|m| path == format!("{}Cargo.toml", m.dir))
    {
        return Place::Everything("a member's manifest");
    }
    if let Some((name, _)) = graph.iter().find(|(_, m)| path.starts_with(&m.dir)) {
        return Place::Crate(name);
    }
    let top_level_prose =
        !path.contains('/') && (extension(path) == "md" || path.starts_with("LICENSE-"));
    let prose = top_level_prose || DOCS_DIRS.iter().any(|d| path.starts_with(d));
    if prose && !is_typescript(path) {
        return Place::Docs;
    }
    Place::Everything("nothing that narrows it")
}

/// `changed`, and every member whose build changes with one of them: through what it builds on,
/// or a binary `runs` says it runs.
fn rebuilt(graph: &Graph, changed: &BTreeSet<&str>, runs: &[(&str, &str)]) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = changed.iter().map(|s| (*s).to_owned()).collect();
    loop {
        let more: Vec<String> = graph
            .iter()
            .filter(|(name, _)| !found.contains(*name))
            .filter(|(name, member)| {
                member.links.iter().any(|d| found.contains(d))
                    || runs.iter().any(|(a, b)| a == name && found.contains(*b))
            })
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// A crate the tables here name that is no member of `graph`.
fn unmembered(graph: &Graph) -> Option<&'static str> {
    API_ROOTS
        .iter()
        .chain(&E2E_ROOTS)
        .chain(&GALLERY_ROOTS)
        .chain(RUNS.iter().chain(&TESTED_WITH).flat_map(|(a, b)| [a, b]))
        .chain(READERS.iter().map(|r| &r.binary))
        .chain(WEB_READ_BY.iter().chain(&DOCS_READ_BY).map(|(_, c)| c))
        .chain(SCRIPTS.iter().flat_map(|(_, r)| r.crates))
        .map(|name| name.split("::").next().unwrap_or(name))
        .find(|name| !graph.contains_key(*name))
}

/// Why a change to the Makefile runs everything: it wasn't read, can't be told, or changes a
/// target not in `CHECK_ONLY_TARGETS`. `None` when it changes only those.
fn makefile_unplaced(makefile: Option<&MakefileChange>) -> Option<String> {
    match makefile {
        None => Some("Makefile is changed in a way not read".to_owned()),
        Some(Err(why)) => Some(format!("Makefile {why}")),
        Some(Ok(targets)) => targets
            .iter()
            .find(|t| !CHECK_ONLY_TARGETS.contains(&t.as_str()))
            .map(|t| format!("Makefile changes {t}, which a gated job may run")),
    }
}

/// What a change of `changed` on an `event` runs, with what it changed of the Makefile, when it
/// changed the Makefile and that was read.
pub(crate) fn select(
    event: &str,
    changed: &[String],
    graph: &Graph,
    makefile: Option<&MakefileChange>,
) -> Selection {
    if event != "pull_request" {
        return Selection::full(format!("everything runs on a {event}"));
    }
    if let Some(name) = unmembered(graph) {
        return Selection::full(format!(
            "{name} is named here but is no crate of the workspace"
        ));
    }
    let mut crates: BTreeSet<&str> = BTreeSet::new();
    let (mut web, mut dev_server) = (false, false);
    let mut reached: Vec<Reach> = Vec::new();
    for path in changed {
        if path == "Makefile" {
            if let Some(why) = makefile_unplaced(makefile) {
                return Selection::full(why);
            }
            continue;
        }
        match place(path, graph) {
            Place::Everything(what) => {
                return Selection::full(format!("{path} is {what}"));
            }
            Place::Docs => {}
            Place::Web => {
                // Every web path runs the browser suites. Leaving one out again, as the old
                // UNBROWSED list did, needs back the check that kept such a list true.
                web = true;
                dev_server |= starts_dev_server(path);
            }
            Place::Reaches(reach) => reached.push(reach),
            Place::Crate(name) => {
                crates.insert(name);
            }
        }
    }
    let built = rebuilt(graph, &crates, &RUNS);
    let linked = rebuilt(graph, &crates, &[]);
    let mut rust = built.clone();
    rust.extend(
        graph
            .iter()
            .filter(|(_, member)| member.dev.iter().any(|d| built.contains(d)))
            .map(|(name, _)| name.clone()),
    );
    rust.extend(
        TESTED_WITH
            .iter()
            .filter(|(_, b)| built.contains(*b))
            .map(|(a, _)| (*a).to_owned()),
    );
    rust.extend(
        WEB_READ_BY
            .iter()
            .chain(&DOCS_READ_BY)
            .filter(|(read, _)| changed.iter().any(|p| p == read || p.starts_with(read)))
            .map(|(_, krate)| (*krate).to_owned()),
    );
    rust.extend(
        reached
            .iter()
            .flat_map(|r| r.crates)
            .map(|krate| (*krate).to_owned()),
    );
    for reader in READERS {
        let in_crate = reader
            .binary
            .split("::")
            .next()
            .is_some_and(|c| rust.contains(c));
        if !in_crate && changed.iter().any(|p| (reader.reads)(p)) {
            rust.insert(reader.binary.to_owned());
        }
    }
    let meets = |roots: &[&str], built: &BTreeSet<String>| roots.iter().any(|r| built.contains(*r));
    let why = if crates.is_empty() {
        "no crate changed".to_owned()
    } else {
        format!(
            "the crates changed: {}",
            crates.iter().copied().collect::<Vec<_>>().join(", ")
        )
    };
    Selection {
        rust: Rust::Only(rust),
        api: dev_server
            || meets(&API_ROOTS, &built)
            || changed.iter().any(|p| p.starts_with(DESKTOP_LINE)),
        e2e: web || reached.iter().any(|r| r.e2e) || meets(&E2E_ROOTS, &built),
        drawn: Drawn {
            gallery: web || reached.iter().any(|r| r.gallery) || meets(&GALLERY_ROOTS, &linked),
            desktop: reached.iter().any(|r| r.desktop),
        },
        gates: !crates.is_empty(),
        fuzz: Rust::Only(fuzzed(graph, &built)),
        why,
    }
}

/// The crates of `graph` whose fuzz crate builds on one of `built`.
fn fuzzed(graph: &Graph, built: &BTreeSet<String>) -> BTreeSet<String> {
    graph
        .iter()
        .filter(|(_, m)| {
            m.fuzz
                .as_ref()
                .is_some_and(|links| links.iter().any(|l| built.contains(l)))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

const METADATA: [&str; 5] = [
    "cargo",
    "metadata",
    "--no-deps",
    "--format-version=1",
    "--locked",
];

/// `cargo metadata` of one fuzz crate, given its manifest by `--manifest-path`.
const FUZZ_METADATA: [&str; 4] = ["cargo", "metadata", "--no-deps", "--format-version=1"];

/// Gives each member of `graph` that has a fuzz crate the members it builds on. A fuzz crate is a
/// workspace of its own, so the workspace's metadata, printed as `json`, doesn't name it: its
/// manifest is looked for in each member's folder, and its own metadata read.
fn read_fuzz_crates(
    json: &str,
    graph: &mut Graph,
    env: &Env,
    host: &mut impl Host,
) -> Result<(), String> {
    let metadata: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let root = metadata
        .get("workspace_root")
        .and_then(Value::as_str)
        .ok_or("no workspace_root")?;
    let dirs: BTreeMap<String, String> = graph
        .iter()
        .map(|(name, m)| {
            (
                format!("{root}/{}", m.dir.trim_end_matches('/')),
                name.clone(),
            )
        })
        .collect();
    for member in graph.values_mut() {
        let manifest = format!("{root}/{}fuzz/Cargo.toml", member.dir);
        if host.read(Path::new(&manifest))?.is_none() {
            continue;
        }
        let argv = [&FUZZ_METADATA[..], &["--manifest-path", &manifest]].concat();
        let json = host
            .output(&argv, env)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("cargo metadata of {manifest} failed"))?;
        let links = fuzz_links(&json, &dirs).map_err(|why| format!("{manifest}: {why}"))?;
        member.fuzz = Some(links);
    }
    Ok(())
}

/// The members the fuzz crate `cargo metadata --no-deps` printed as `json` builds on: its path
/// dependencies, by `dirs`, the members' folders. A path dependency that is no member is an
/// error, not passed over, since no change to it would then build the fuzz crate.
fn fuzz_links(json: &str, dirs: &BTreeMap<String, String>) -> Result<BTreeSet<String>, String> {
    let metadata: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let deps = metadata
        .get("packages")
        .and_then(Value::as_array)
        .and_then(|packages| match packages.as_slice() {
            [package] => package.get("dependencies").and_then(Value::as_array),
            _ => None,
        })
        .ok_or("not one package with a `dependencies` list")?;
    let mut links = BTreeSet::new();
    for path in deps
        .iter()
        .filter_map(|d| d.get("path").and_then(Value::as_str))
    {
        let member = dirs
            .get(path.trim_end_matches('/'))
            .ok_or_else(|| format!("{path} is no member of the workspace"))?;
        links.insert(member.clone());
    }
    if links.is_empty() {
        return Err("it builds on no member of the workspace".to_owned());
    }
    Ok(links)
}

/// Whether a check that stands for a job `select` may skip passes on the job's result, `job`: it
/// passed, or it was skipped when `select`, the select job's result, succeeded and its output for
/// the job, `runs`, said it needn't run. A skipped required job counts as passed, so a skip any
/// other way, as by an `if: false`, must fail the check.
pub(crate) fn job_passed(job: &str, select: &str, runs: &str) -> bool {
    job == "success" || (job == "skipped" && select == "success" && runs == "false")
}

/// `job_passed`'s verdict as an exit, with what it judged on `err`.
pub(crate) fn run_job_passed(job: &str, select: &str, runs: &str, err: &mut impl Write) -> Exit {
    let passed = job_passed(job, select, runs);
    let _ = writeln!(
        err,
        "job: {job}; select: {select}, runs {runs:?}: {}",
        if passed { "passed" } else { "failed" }
    );
    if passed { Exit::Done } else { Exit::Failed }
}

/// What the change from HEAD's merge base with `base` runs as a pull request, or why it can't be
/// told.
pub(crate) fn of_pull_request(
    base: &str,
    env: &Env,
    host: &mut impl Host,
) -> Result<Selection, String> {
    let (merge_base, changed) = changed(base, env, host)?;
    let makefile = changed
        .iter()
        .any(|p| p == "Makefile")
        .then(|| makefile_at(&merge_base, env, host));
    let json = host
        .output(&METADATA, env)
        .map_err(|e| e.to_string())?
        .ok_or("cargo metadata failed")?;
    let mut graph = graph(&json)?;
    read_fuzz_crates(&json, &mut graph, env, host)?;
    Ok(select("pull_request", &changed, &graph, makefile.as_ref()))
}

/// Prints what a change on `event` runs, as `$GITHUB_OUTPUT` lines on `out` and why on `err`: on a
/// pull request, the change from its merge base with `base` to HEAD.
pub(crate) fn run(
    event: &str,
    base: Option<&str>,
    env: &Env,
    host: &mut impl Host,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Exit {
    let selection = if event == "pull_request" {
        let Some(base) = base else {
            let _ = writeln!(err, "affected: a pull request's change needs --base <ref>");
            return Exit::Usage;
        };
        match of_pull_request(base, env, host) {
            Ok(selection) => selection,
            Err(why) => {
                let _ = writeln!(err, "affected: {why}");
                return Exit::Failed;
            }
        }
    } else {
        select(event, &[], &Graph::new(), None)
    };
    let _ = writeln!(err, "affected: {}", selection.why);
    let _ = write!(out, "{}", selection.lines());
    Exit::Done
}

/// What a change to the Makefile from `merge_base` to HEAD changed: a Makefile missing from
/// either, or one git can't show, can't be told.
fn makefile_at(merge_base: &str, env: &Env, host: &mut impl Host) -> MakefileChange {
    let mut show = |at: &str| {
        let spec = format!("{at}:Makefile");
        host.output(&["git", "show", &spec], env)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("can't be shown at {at}"))
    };
    let base = show(merge_base)?;
    let head = show("HEAD")?;
    makefile_change(&base, &head)
}

/// The merge base of `base` and HEAD, and the paths changed from it to HEAD, a rename as both its
/// paths.
fn changed(base: &str, env: &Env, host: &mut impl Host) -> Result<(String, Vec<String>), String> {
    let mut git = |argv: &[&str]| {
        host.output(argv, env)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{} failed", argv.join(" ")))
    };
    let merge_base = git(&["git", "merge-base", base, "HEAD"])?.trim().to_owned();
    let diff = git(&[
        "git",
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        &merge_base,
        "HEAD",
    ])?;
    let paths = diff
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    Ok((merge_base, paths))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::*;
    use crate::gate::{Status, exited};

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|d| (*d).to_owned()).collect()
    }

    fn member(name: &str, links: &[&str], bins: &[&str]) -> (String, Member) {
        tester(name, links, &[], bins)
    }

    fn tester(name: &str, links: &[&str], dev: &[&str], bins: &[&str]) -> (String, Member) {
        (
            name.to_owned(),
            Member {
                dir: format!("crates/{name}/"),
                links: names(links),
                dev: names(dev),
                bins: bins.iter().map(|b| (*b).to_owned()).collect(),
                fuzz: None,
            },
        )
    }

    /// Every crate the tables name, depending on nothing but the daemon on the protocol and its
    /// binary on the daemon, and a leaf with one crate that builds on it and one whose tests use
    /// it. The leaf, its user and its tester have fuzz crates on themselves, and the hook one on
    /// itself and the leaf.
    fn graph_of_names() -> Graph {
        let named = API_ROOTS
            .iter()
            .chain(&E2E_ROOTS)
            .chain(&GALLERY_ROOTS)
            .chain(RUNS.iter().chain(&TESTED_WITH).flat_map(|(a, b)| [a, b]))
            .chain(READERS.iter().map(|r| &r.binary))
            .chain(WEB_READ_BY.iter().chain(&DOCS_READ_BY).map(|(_, c)| c))
            .chain(SCRIPTS.iter().flat_map(|(_, r)| r.crates))
            .map(|n| n.split("::").next().unwrap());
        let mut graph: Graph = named.map(|n| member(n, &[], &[])).collect();
        graph.extend([
            member("bazhen-daemon", &["bazhen-protocol"], &[]),
            member("bazhen-daemon-bin", &["bazhen-daemon"], &["bazhen-daemon"]),
            member("bazhen-leaf", &[], &[]),
            member("bazhen-leaf-user", &["bazhen-leaf"], &[]),
            tester("bazhen-leaf-tester", &[], &["bazhen-leaf-user"], &[]),
            tester("bazhen-hook-tester", &[], &["bazhen-hook"], &[]),
        ]);
        for (name, links) in [
            ("bazhen-leaf", &["bazhen-leaf"][..]),
            ("bazhen-leaf-user", &["bazhen-leaf-user"]),
            ("bazhen-leaf-tester", &["bazhen-leaf-tester"]),
            ("bazhen-hook", &["bazhen-hook", "bazhen-leaf"]),
        ] {
            graph.get_mut(name).unwrap().fuzz = Some(names(links));
        }
        graph
    }

    fn on_pr(paths: &[&str]) -> Selection {
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        select("pull_request", &paths, &graph_of_names(), None)
    }

    fn only(items: &[&str]) -> Rust {
        Rust::Only(items.iter().map(|i| (*i).to_owned()).collect())
    }

    #[test]
    fn runs_everything_on_any_event_but_a_pull_request() {
        for event in ["push", "merge_group", "workflow_dispatch", "schedule"] {
            let paths = ["docs/a.md".to_owned()];
            assert_eq!(
                select(event, &paths, &graph_of_names(), None).rust,
                Rust::All,
                "{event}"
            );
        }
        assert_ne!(on_pr(&["docs/a.md"]).rust, Rust::All);
    }

    #[test]
    fn runs_everything_for_what_every_job_builds_or_runs_with_or_what_it_cant_place() {
        // Each row's control differs from it in one part and narrows.
        for (full, control) in [
            ("Cargo.lock", "crates/bazhen-leaf/Cargo.lock"),
            ("Cargo.toml", "docs/Cargo.toml"),
            (
                "crates/bazhen-leaf/Cargo.toml",
                "crates/bazhen-leaf/tests/fixture/Cargo.toml",
            ),
            ("rust-toolchain.toml", "docs/rust-toolchain.md"),
            ("Makefile", "docs/Makefile.md"),
            ("pnpm-lock.yaml", "docs/pnpm-lock.md"),
            ("package.json", "crates/bazhen-leaf/package.json"),
            (".github/workflows/ci.yml", "docs/workflows/ci.md"),
            (".github/workflows/macos.yml", "docs/workflows/macos.md"),
            (
                ".cargo/config.toml",
                "crates/bazhen-leaf/.cargo/config.toml",
            ),
            (".config/nextest.toml", "docs/nextest.md"),
            ("scripts/xtask.sh", "crates/bazhen-leaf/scripts/xtask.sh"),
            ("scripts/token-sources.ts", "scripts/token-source.ts"),
            ("scripts/tokens-ios.ts", "scripts/tokens-web.test.ts"),
            ("standards/decoders.toml", "docs/standards/code.md"),
            (
                "crates/bazhen-xtask/src/gate.rs",
                "crates/bazhen-leaf/src/gate.rs",
            ),
            (
                "crates/bazhen-leaf/fuzz/src/a.rs",
                "crates/bazhen-leaf/src/fuzz.rs",
            ),
            (
                "crates/bazhen-leafy/src/lib.rs",
                "crates/bazhen-leaf/src/lib.rs",
            ),
            ("apps/webx/src/a.tsx", "apps/web/src/a.tsx"),
            ("apps/other/a.swift", "design/a.svg"),
            ("packages/protocol/src/a.ts", "docs/a.md"),
            ("tests/other/a.spec.ts", "tests/e2e/a.spec.ts"),
            ("docs/a.ts", "docs/a.md"),
            ("docs/examples/plugins/a/b.sh", "docs/examples/b.sh"),
            ("docs/examples/skills/a/SKILL.md", "docs/examples/SKILL.md"),
            ("site/a.MTS", "site/a.html"),
            ("sub/README.md", "README.md"),
            ("LICENSE", "LICENSE-MIT"),
            (".agents/other/SKILL.md", ".agents/skills/a/SKILL.md"),
        ] {
            let selection = on_pr(&["docs/b.md", full]);
            assert_eq!(selection.rust, Rust::All, "{full}");
            assert!(selection.api && selection.e2e && selection.gates, "{full}");
            assert!(selection.why.starts_with(full), "{full}: {}", selection.why);
            assert_ne!(on_pr(&["docs/b.md", control]).rust, Rust::All, "{control}");
        }
    }

    #[test]
    fn runs_only_the_whole_repositorys_readers_for_prose() {
        for docs in [
            &["docs/standards/code.md"][..],
            &["site/index.html", "README.md", "AGENTS.md"],
            &["LICENSE-MIT", "docs/a.PNG"],
            &[
                ".agents/skills/bz-a/SKILL.md",
                ".agents/skills/bz-a/notes/b.md",
            ],
        ] {
            let selection = on_pr(docs);
            assert_eq!(
                (selection.rust, selection.api, selection.e2e),
                (only(&["bazhen-xtask::pins"]), false, false),
                "{docs:?}"
            );
        }
    }

    #[test]
    fn runs_the_test_of_what_bazhen_docs_prints_for_a_page_of_the_docs_alone() {
        let runs = |path: &str| match on_pr(&[path]).rust {
            Rust::All => panic!("{path} narrows"),
            Rust::Only(items) => items.contains("bazhen::docs"),
        };
        assert!(runs("docs/a.md"));
        for path in [
            "docs/a.png",
            "docs/standards/a.md",
            "site/a.md",
            "README.md",
        ] {
            assert!(!runs(path), "{path}");
        }
    }

    #[test]
    fn runs_the_tests_of_the_crate_a_page_is_held_to_for_that_page_alone() {
        let run = |path: &str| match on_pr(&[path]).rust {
            Rust::All => panic!("{path} narrows"),
            Rust::Only(items) => ["bazhen-config", "bazhen-work-config"]
                .into_iter()
                .filter(|krate| items.contains(*krate))
                .collect::<Vec<_>>(),
        };
        let pages = [
            "configuration",
            "keys",
            "opencode-elsewhere",
            "presets",
            "a",
        ];
        assert_eq!(
            pages.map(|page| run(&format!("docs/{page}.md"))),
            [
                vec!["bazhen-config"],
                vec!["bazhen-config"],
                vec!["bazhen-config"],
                vec!["bazhen-work-config"],
                vec![]
            ]
        );
    }

    #[test]
    fn runs_e2e_and_of_rust_only_the_readers_for_the_web_client_or_the_design() {
        // Each row's control differs from it in one part: docs, which runs no e2e.
        for (web, rust, control) in [
            (
                &["apps/web/src/a.tsx"][..],
                &["bazhen-falsify::census"][..],
                &["docs/a.md"][..],
            ),
            (
                &["apps/web/src/b/c.css", "apps/web/src/a.svg"],
                &[],
                &["docs/b/c.css", "docs/a.svg"],
            ),
            (&["design/a.svg"], &[], &["site/a.svg"]),
            (
                &["design/tokens.json", "docs/a.md"],
                &["bazhen-xtask::pins", "bazhen::docs"],
                &["docs/tokens.json", "docs/a.md"],
            ),
            (
                &[
                    "packages/web-ui/src/tokens.generated.css",
                    "packages/web-ui/src/tokens.generated.json",
                    "design/tokens/base.tokens.json",
                ],
                &[],
                &["docs/a.css", "docs/a.json"],
            ),
            (
                &[
                    "scripts/tokens.ts",
                    "scripts/tokens-web.ts",
                    "scripts/token-source.test.ts",
                    "scripts/tokens.medium.test.ts",
                ],
                &["bazhen-falsify::census"],
                &["docs/a.md"],
            ),
        ] {
            let selection = on_pr(web);
            assert_eq!(
                (
                    selection.rust,
                    selection.api,
                    selection.e2e,
                    selection.gates
                ),
                (only(rust), false, true, false),
                "{web:?}"
            );
            assert!(!on_pr(control).e2e, "{control:?}");
        }
    }

    #[test]
    fn runs_e2e_the_gallery_and_of_rust_only_the_readers_for_the_browser_suite() {
        let readers = ["bazhen-xtask::bin/bazhen-xtask", "bazhen-xtask::pins"];
        let with_census = [readers[0], readers[1], "bazhen-falsify::census"];
        for (suite, rust) in [
            (
                "tests/e2e/gallery.spec.ts-snapshots/button--busy--dark-1280.png",
                &readers[..],
            ),
            ("tests/e2e/package.json", &readers),
            ("tests/e2e/gallery.spec.ts", &with_census),
            ("tests/e2e/gallery.config.ts", &with_census),
            ("tests/e2e/support/testkit.ts", &with_census),
        ] {
            let selection = on_pr(&[suite]);
            assert_eq!(
                (
                    &selection.rust,
                    selection.api,
                    selection.e2e,
                    selection.drawn.gallery,
                    selection.gates,
                    &selection.fuzz
                ),
                (&only(rust), false, true, true, false, &only(&[])),
                "{suite}"
            );
            // Control: a crate changed beside the suite runs as it would alone, with the readers.
            let leaf = on_pr(&["crates/bazhen-leaf/src/lib.rs"]);
            let beside = on_pr(&[suite, "crates/bazhen-leaf/src/lib.rs"]);
            let Rust::Only(mut both) = leaf.rust else {
                panic!("a crate runs everything")
            };
            both.extend(rust.iter().map(|r| (*r).to_owned()));
            assert_eq!(
                (
                    beside.rust,
                    beside.api,
                    beside.e2e,
                    beside.drawn.gallery,
                    beside.gates,
                    beside.fuzz
                ),
                (Rust::Only(both), leaf.api, true, true, true, leaf.fuzz),
                "{suite}"
            );
        }
    }

    #[test]
    fn runs_no_rust_shard_gate_or_fuzz_beyond_the_readers_for_a_web_change_with_its_baselines() {
        let selection = on_pr(&[
            "apps/web/src/app.css",
            "apps/web/src/ui/Button.tsx",
            "apps/web/src/ui/Button.test.ts",
            "docs/standards/ui.md",
            "tests/e2e/terminal-layout.spec.ts",
            "tests/e2e/gallery.spec.ts-snapshots/button--busy--dark-1280.png",
        ]);
        assert_eq!(
            (
                selection.rust,
                selection.api,
                selection.e2e,
                selection.drawn.gallery,
                selection.gates,
                selection.fuzz
            ),
            (
                only(&[
                    "bazhen-falsify::census",
                    "bazhen-xtask::bin/bazhen-xtask",
                    "bazhen-xtask::pins"
                ]),
                false,
                true,
                true,
                false,
                only(&[])
            )
        );
    }

    #[test]
    fn runs_the_tests_that_read_a_web_file_and_api_for_what_make_dev_starts_vite_with() {
        // The config, and the one module under `src/` it imports.
        let config = on_pr(&["apps/web/vite.config.ts"]);
        assert_eq!(
            (config.rust, config.api),
            (
                only(&[
                    "bazhen-daemon",
                    "bazhen-falsify::census",
                    "bazhen-xtask::bin/bazhen-xtask"
                ]),
                true
            )
        );
        let imported = on_pr(&["apps/web/src/dev/gallery.ts"]);
        assert_eq!(
            (imported.rust, imported.api),
            (
                only(&["bazhen-falsify::census", "bazhen-xtask::bin/bazhen-xtask"]),
                true
            )
        );
        let page = on_pr(&["apps/web/index.html"]);
        assert_eq!((page.rust, page.api), (only(&["bazhen-daemon"]), true));
        assert!(on_pr(&["apps/web/package.json"]).api);
        // Controls: the client's own source, a file of the same name elsewhere in it, and others
        // under `src/dev/`, which the config doesn't import.
        for path in [
            "apps/web/src/loopback.ts",
            "apps/web/src/vite.config.ts",
            "apps/web/src/dev/loopback.ts",
            "apps/web/src/dev/gallery.test.ts",
        ] {
            let selection = on_pr(&[path]);
            assert_eq!(
                (selection.rust, selection.api),
                (only(&["bazhen-falsify::census"]), false),
                "{path}"
            );
        }
    }

    #[test]
    fn runs_census_e2e_and_the_gallery_for_a_change_to_the_web_apps_source() {
        let selection = on_pr(&[
            "apps/web/src/client/client.ts",
            "apps/web/src/client/client.test.ts",
        ]);
        assert_eq!(
            (
                selection.rust,
                selection.api,
                selection.e2e,
                selection.drawn.gallery,
                selection.gates,
                selection.fuzz
            ),
            (
                only(&["bazhen-falsify::census"]),
                false,
                true,
                true,
                false,
                only(&[])
            )
        );
        // Control: prose beside it draws nothing.
        assert!(!on_pr(&["docs/app-architecture.md"]).drawn.gallery);
    }

    #[test]
    fn runs_a_crate_changed_with_the_new_app_as_it_would_alone_and_the_browser_suites() {
        let leaf = ["crates/bazhen-leaf/src/lib.rs"];
        let alone = on_pr(&leaf);
        let with_app = on_pr(&[leaf[0], "apps/web/src/app.css"]);
        assert_eq!(
            (
                &with_app.rust,
                with_app.api,
                with_app.e2e,
                with_app.drawn.gallery,
                with_app.gates
            ),
            (&alone.rust, alone.api, true, true, true)
        );
        // Control: the crate alone runs neither browser suite.
        assert_eq!((alone.e2e, alone.drawn.gallery), (false, false));
    }

    #[test]
    fn runs_a_crate_changed_with_the_web_client_as_it_would_alone() {
        let leaf = ["crates/bazhen-leaf/src/lib.rs"];
        let alone = on_pr(&leaf);
        let with_web = on_pr(&[leaf[0], "apps/web/src/a.css", "design/a.svg"]);
        assert_eq!(
            (&with_web.rust, with_web.api, with_web.e2e, with_web.gates),
            (&alone.rust, false, true, true)
        );
        // Control: the crate is what runs Rust, and what runs the gates.
        assert_ne!(on_pr(&["apps/web/src/a.css"]).rust, alone.rust);
        assert!(!on_pr(&["apps/web/src/a.css"]).gates);
    }

    #[test]
    fn draws_the_gallery_for_the_client_and_the_design_and_for_what_runs_everything() {
        for path in [
            "packages/web-ui/src/Button.tsx",
            "design/a.svg",
            "scripts/tokens.ts",
        ] {
            assert!(on_pr(&[path]).drawn.gallery, "{path}");
        }
        for path in [
            "tests/real/Dockerfile",
            "tests/e2e/gallery.config.ts",
            "Makefile",
            "crates/bazhen-test-real/src/renderer.rs",
        ] {
            assert!(on_pr(&[path]).drawn.gallery, "{path}");
        }
        assert!(select("push", &[], &Graph::new(), None).drawn.gallery);
        // Control: what draws nothing of the client doesn't run it.
        for path in ["crates/bazhen-daemon/src/lib.rs", "docs/a.md"] {
            assert!(!on_pr(&[path]).drawn.gallery, "{path}");
        }
    }

    #[test]
    fn runs_e2e_and_no_gallery_for_a_browser_spec_but_the_gallerys_own() {
        for (path, gallery) in [
            ("tests/e2e/terminal-layout.spec.ts", false),
            ("tests/e2e/gallery.spec.ts", true),
            ("tests/e2e/gallery.config.ts", true),
            ("tests/e2e/stories.ts", true),
            ("tests/e2e/support/a.spec.ts", true),
        ] {
            let selection = on_pr(&[path]);
            assert_eq!(
                (selection.e2e, selection.drawn.gallery),
                (true, gallery),
                "{path}"
            );
        }
        // Control: what draws the gallery does so beside another spec.
        let beside = on_pr(&["tests/e2e/terminal-layout.spec.ts", "design/a.svg"]);
        assert!(beside.drawn.gallery);
    }

    #[test]
    fn keeps_every_file_the_gallery_loads_from_naming_another_spec() {
        let files = tracked(&["tests/e2e", "apps", "packages"]);
        let beside: Vec<&str> = files
            .iter()
            .filter(|f| spec_beside_the_gallery(f))
            .filter_map(|f| f.strip_prefix(E2E_SUITE)?.strip_suffix(".ts"))
            .collect();
        assert!(beside.len() > 10, "{beside:?}");
        let read = |file: &str| fs::read_to_string(root().join(file)).unwrap();
        assert!(read("tests/e2e/gallery.config.ts").contains("testMatch: \"gallery.spec.ts\""));
        let naming: Vec<&String> = files
            .iter()
            .filter(|f| is_typescript(f) && !spec_beside_the_gallery(f))
            .filter(|f| {
                let text = read(f);
                text.lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .any(|l| beside.iter().any(|spec| l.contains(spec)))
            })
            .collect();
        assert_eq!(naming, [] as [&String; 0]);
    }

    #[test]
    fn draws_the_gallery_for_the_crates_its_rail_and_its_cap_build_on_and_no_other() {
        let (_, graph) = workspace();
        let draws = |krate: &str| {
            let changed = [format!("crates/{krate}/src/lib.rs")];
            select("pull_request", &changed, &graph, None).drawn.gallery
        };
        for krate in [
            "bazhen-test-real",
            "bazhen-capped",
            "bazhen-rails",
            "bazhen-cgroup",
            "bazhen-xtask",
        ] {
            assert!(draws(krate), "{krate}");
        }
        for krate in [
            "bazhen",
            "bazhen-daemon",
            "bazhen-protocol",
            "bazhen-store",
            "bazhen-work",
        ] {
            assert!(!draws(krate), "{krate}");
        }
    }

    #[test]
    fn leaves_out_of_the_gallery_no_crate_its_rail_runs_but_xtask() {
        let (_, graph) = workspace();
        let builds_on =
            |root: &str, krate: &str| rebuilt(&graph, &BTreeSet::from([krate]), &[]).contains(root);
        let drawn = |krate: &str| GALLERY_ROOTS.iter().any(|root| builds_on(root, krate));
        let left_out: Vec<_> = RUNS.iter().filter(|(a, b)| drawn(a) && !drawn(b)).collect();
        // A change to xtask runs everything, so the gallery with it.
        assert_eq!(left_out, [&("bazhen-test-real", "bazhen-xtask")]);
        let changed = ["crates/bazhen-xtask/src/pins.rs".to_owned()];
        assert!(select("pull_request", &changed, &graph, None).drawn.gallery);
    }

    #[test]
    fn runs_a_changed_crate_and_every_crate_that_depends_on_it() {
        let leaf = on_pr(&["crates/bazhen-leaf/src/lib.rs"]);
        assert_eq!(
            (leaf.rust, leaf.api, leaf.e2e),
            (
                only(&[
                    "bazhen-leaf",
                    "bazhen-leaf-tester",
                    "bazhen-leaf-user",
                    "bazhen-xtask::bin/bazhen-xtask",
                    "bazhen-xtask::pins"
                ]),
                false,
                false
            )
        );
        let user = on_pr(&["crates/bazhen-leaf-user/src/lib.rs"]);
        assert_eq!(
            user.rust,
            only(&[
                "bazhen-leaf-tester",
                "bazhen-leaf-user",
                "bazhen-xtask::bin/bazhen-xtask",
                "bazhen-xtask::pins"
            ])
        );
        let tester = on_pr(&["crates/bazhen-leaf-tester/src/lib.rs"]);
        assert_eq!(
            tester.rust,
            only(&[
                "bazhen-leaf-tester",
                "bazhen-xtask::bin/bazhen-xtask",
                "bazhen-xtask::pins"
            ])
        );
    }

    #[test]
    fn runs_the_crates_whose_code_runs_a_changed_crate_and_what_depends_on_them() {
        let Rust::Only(hook) = on_pr(&["crates/bazhen-hook/src/lib.rs"]).rust else {
            panic!("narrows");
        };
        // The daemon runs the hook; the CLI runs the daemon; the tools run the CLI.
        for a in ["bazhen-daemon", "bazhen", "bazhen-tools"] {
            assert!(hook.contains(a), "{a}");
        }
        assert!(!hook.contains("bazhen-leaf"));
    }

    #[test]
    fn runs_the_crates_whose_tests_use_a_changed_build_but_not_what_uses_theirs() {
        let Rust::Only(cli) = on_pr(&["crates/bazhen/src/main.rs"]).rust else {
            panic!("narrows");
        };
        // The hook's tests run the CLI, but the hook builds the same.
        assert!(cli.contains("bazhen-hook"));
        assert!(!cli.contains("bazhen-hook-tester"));
        let Rust::Only(hook) = on_pr(&["crates/bazhen-hook/src/lib.rs"]).rust else {
            panic!("narrows");
        };
        assert!(hook.contains("bazhen-hook-tester"));
    }

    #[test]
    fn runs_api_and_e2e_when_what_they_build_depends_on_a_changed_crate() {
        for changed in [
            "crates/bazhen-protocol/src/lib.rs",
            "crates/bazhen-daemon/src/lib.rs",
            "crates/bazhen-daemon-bin/src/main.rs",
        ] {
            let selection = on_pr(&[changed]);
            assert!(selection.api && selection.e2e, "{changed}");
        }
        let testkit = on_pr(&["crates/bazhen-testkit/src/lib.rs"]);
        assert!(!testkit.api && testkit.e2e);
        // Its tests run the daemon, but it is built into neither.
        let core = on_pr(&["crates/bazhen-core/src/lib.rs"]);
        assert!(!core.api && !core.e2e);
        let leaf = on_pr(&["crates/bazhen-leaf/src/lib.rs"]);
        assert!(!leaf.api && !leaf.e2e);
    }

    #[test]
    fn runs_a_reader_by_its_binary_only_when_its_crate_doesnt_run_whole() {
        assert_eq!(
            on_pr(&["crates/bazhen-leaf/web/a.ts"]).rust,
            only(&[
                "bazhen-falsify::census",
                "bazhen-leaf",
                "bazhen-leaf-tester",
                "bazhen-leaf-user",
                "bazhen-xtask::pins"
            ])
        );
        // xtask's unit tests, whose guards read every crate's Rust source, run for any of it.
        for rust in [
            "crates/bazhen-leaf/src/y.rs",
            "crates/bazhen-leaf/tests/a/b.rs",
        ] {
            let Rust::Only(selected) = on_pr(&[rust]).rust else {
                panic!("narrows");
            };
            assert!(
                selected.contains("bazhen-xtask::bin/bazhen-xtask"),
                "{rust}"
            );
        }
        // Controls: the crate's other files, and Rust outside the crates.
        for other in [
            "crates/bazhen-leaf/web/a.ts",
            "crates/bazhen-leaf/src/y.rs.md",
        ] {
            let Rust::Only(selected) = on_pr(&[other]).rust else {
                panic!("narrows");
            };
            assert!(
                !selected.contains("bazhen-xtask::bin/bazhen-xtask"),
                "{other}"
            );
        }
        assert_eq!(on_pr(&["docs/a.rs"]).rust, only(&["bazhen-xtask::pins"]));
        let Rust::Only(falsify) = on_pr(&["crates/bazhen-falsify/web/a.ts"]).rust else {
            panic!("narrows");
        };
        assert!(falsify.contains("bazhen-falsify"));
        assert!(!falsify.contains("bazhen-falsify::census"));
    }

    #[test]
    fn runs_everything_when_a_crate_named_here_is_no_member() {
        let mut graph = graph_of_names();
        graph.remove("bazhen-testkit");
        let paths = ["docs/a.md".to_owned()];
        let selection = select("pull_request", &paths, &graph, None);
        assert_eq!(selection.rust, Rust::All);
        assert!(
            selection.why.contains("bazhen-testkit"),
            "{}",
            selection.why
        );
    }

    #[test]
    fn runs_the_desktop_windows_suite_for_the_window_and_the_suite_alone() {
        for path in ["apps/electron/src/main.ts", "tests/desktop/window.spec.ts"] {
            let selection = on_pr(&[path]);
            assert_eq!(
                (
                    selection.drawn.desktop,
                    selection.api,
                    selection.e2e,
                    selection.drawn.gallery
                ),
                (true, false, false, false),
                "{path}"
            );
        }
        for path in ["apps/web/src/main.tsx", "tests/e2e/page.ts", "docs/a.md"] {
            assert!(!on_pr(&[path]).drawn.desktop, "{path}");
        }
    }

    #[test]
    fn runs_the_two_computers_suite_for_the_windows_line_to_another_and_the_suite_itself() {
        for path in [
            "apps/electron/src/remote/line.ts",
            "tests/computers/line.spec.ts",
        ] {
            assert!(on_pr(&[path]).api, "{path}");
        }
        assert!(on_pr(&["apps/electron/src/remote/line.ts"]).drawn.desktop);
    }

    #[test]
    fn writes_the_selection_as_output_lines() {
        assert_eq!(
            on_pr(&["crates/bazhen-leaf/src/lib.rs"]).lines(),
            "rust=bazhen-leaf,bazhen-leaf-tester,bazhen-leaf-user,bazhen-xtask::bin/bazhen-xtask,\
             bazhen-xtask::pins\n\
             api=false\ne2e=false\ngallery=false\ndesktop=false\ngates=true\n\
             fuzz=bazhen-hook,bazhen-leaf,bazhen-leaf-user\n"
        );
        assert_eq!(
            on_pr(&["Makefile"]).lines(),
            "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
        );
        let none = Selection {
            rust: only(&[]),
            api: false,
            e2e: false,
            drawn: Drawn {
                gallery: false,
                desktop: false,
            },
            gates: false,
            fuzz: only(&[]),
            why: String::new(),
        };
        assert_eq!(
            none.lines(),
            "rust=none\napi=false\ne2e=false\ngallery=false\ndesktop=false\ngates=false\nfuzz=none\n"
        );
        // CI reads each key by name, and a key missing reads as empty.
        for paths in [
            &[][..],
            &["docs/a.md"],
            &["crates/bazhen-leaf/src/lib.rs"],
            &["crates/bazhen-daemon/src/lib.rs"],
            &["apps/web/src/a.tsx"],
        ] {
            let lines = on_pr(paths).lines();
            let keys: Vec<&str> = lines
                .lines()
                .map(|line| line.split_once('=').map_or("", |(key, _)| key))
                .collect();
            assert_eq!(
                keys,
                ["rust", "api", "e2e", "gallery", "desktop", "gates", "fuzz"],
                "{paths:?}"
            );
        }
        let pushed = select("push", &[], &Graph::new(), None).lines();
        assert_eq!(
            pushed,
            "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
        );
    }

    #[test]
    fn builds_the_fuzz_crates_that_build_on_what_the_change_rebuilds() {
        // The leaf's own, its user's, which builds on it, and the hook's, whose manifest names the
        // leaf beside the hook; not its tester's, whose tests alone use the leaf's user.
        assert_eq!(
            on_pr(&["crates/bazhen-leaf/src/lib.rs"]).fuzz,
            only(&["bazhen-hook", "bazhen-leaf", "bazhen-leaf-user"])
        );
        assert_eq!(
            on_pr(&["crates/bazhen-leaf-user/src/lib.rs"]).fuzz,
            only(&["bazhen-leaf-user"])
        );
        assert_eq!(
            on_pr(&["crates/bazhen-hook/src/lib.rs"]).fuzz,
            only(&["bazhen-hook"])
        );
        for paths in [
            &[][..],
            &["docs/a.md"],
            &["apps/web/src/a.tsx"],
            &["crates/bazhen-daemon/src/lib.rs"],
        ] {
            assert_eq!(on_pr(paths).fuzz, only(&[]), "{paths:?}");
        }
        for paths in [
            &["Makefile"][..],
            &["crates/bazhen-leaf/fuzz/fuzz_targets/a.rs"],
            &[".github/workflows/ci.yml"],
        ] {
            assert_eq!(on_pr(paths).fuzz, Rust::All, "{paths:?}");
        }
        assert_eq!(select("push", &[], &Graph::new(), None).fuzz, Rust::All);
    }

    #[test]
    fn reads_what_a_fuzz_crate_builds_on_from_its_path_dependencies() {
        let dirs: BTreeMap<String, String> = [("/r/crates/a", "a"), ("/r/crates/b", "b")]
            .map(|(dir, name)| (dir.to_owned(), name.to_owned()))
            .into();
        let of = |deps: &str| {
            fuzz_links(
                &format!(r#"{{"packages": [{{"name": "a-fuzz", "dependencies": [{deps}]}}]}}"#),
                &dirs,
            )
        };
        assert_eq!(
            of(
                r#"{"name": "a", "path": "/r/crates/a"}, {"name": "b", "path": "/r/crates/b/"},
                  {"name": "libfuzzer-sys", "path": null}"#
            ),
            Ok(names(&["a", "b"]))
        );
        assert_eq!(
            of(r#"{"name": "a", "path": "/r/crates/a"}, {"name": "libfuzzer-sys"}"#),
            Ok(names(&["a"]))
        );
        let outside = of(r#"{"name": "a", "path": "/r/crates/a"}, {"name": "x", "path": "/r/x"}"#);
        assert!(outside.unwrap_err().contains("/r/x"));
        assert!(of(r#"{"name": "libfuzzer-sys", "path": null}"#).is_err());
        assert!(fuzz_links(r#"{"packages": []}"#, &dirs).is_err());
    }

    #[test]
    fn reads_the_fuzz_crate_of_each_member_that_has_one() {
        let json = r#"{"workspace_root": "/r", "packages": [
            {"name": "a", "manifest_path": "/r/crates/a/Cargo.toml", "dependencies": [],
             "targets": []},
            {"name": "b", "manifest_path": "/r/crates/b/Cargo.toml", "dependencies": [],
             "targets": []}]}"#;
        let fuzz_metadata = "cargo metadata --no-deps --format-version=1 \
                             --manifest-path /r/crates/a/fuzz/Cargo.toml";
        let mut graph = graph(json).unwrap();
        let mut host = Answers(
            vec![
                ("read /r/crates/a/fuzz/Cargo.toml", Some("[package]")),
                (
                    fuzz_metadata,
                    Some(
                        r#"{"packages": [{"name": "a-fuzz", "dependencies": [
                            {"name": "a", "path": "/r/crates/a"},
                            {"name": "b", "path": "/r/crates/b"}]}]}"#,
                    ),
                ),
            ],
            Vec::new(),
        );
        read_fuzz_crates(json, &mut graph, &Env::new(), &mut host).unwrap();
        assert_eq!(graph["a"].fuzz, Some(names(&["a", "b"])));
        assert_eq!(graph["b"].fuzz, None);
        assert_eq!(host.1, [fuzz_metadata]);
        // A fuzz crate whose metadata fails fails the selection, and CI then runs everything.
        host.0.pop();
        let failed = read_fuzz_crates(json, &mut graph, &Env::new(), &mut host).unwrap_err();
        assert!(failed.contains("/r/crates/a/fuzz/Cargo.toml"), "{failed}");
    }

    #[test]
    fn reads_members_their_member_dependencies_and_binaries_from_cargo_metadata() {
        let json = r#"{"workspace_root": "/r", "packages": [
            {"name": "a", "manifest_path": "/r/crates/a/Cargo.toml",
             "dependencies": [{"name": "b", "kind": "dev"}, {"name": "serde", "kind": null}],
             "targets": [{"name": "a", "kind": ["lib"]}, {"name": "a-cli", "kind": ["bin"]}]},
            {"name": "b", "manifest_path": "/r/crates/b/Cargo.toml",
             "dependencies": [], "targets": []}
        ]}"#;
        assert_eq!(
            graph(json),
            Ok(Graph::from([
                tester("a", &[], &["b"], &["a-cli"]),
                member("b", &[], &[]),
            ]))
        );
        let outside = json.replace("/r/crates/b/", "/elsewhere/b/");
        assert!(graph(&outside).unwrap_err().contains("b's manifest"));
    }

    /// The module specifiers `text` imports or re-exports, in any quotes: `from`, `import(`,
    /// `import '…'` and `require(`.
    fn specifiers(text: &str) -> Vec<&str> {
        let mut found = Vec::new();
        for keyword in ["from", "import", "require"] {
            for (at, _) in text.match_indices(keyword) {
                let Some(rest) = text.get(at + keyword.len()..) else {
                    continue;
                };
                let rest = rest.trim_start();
                let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
                let Some(quote) = rest
                    .chars()
                    .next()
                    .filter(|c| matches!(c, '"' | '\'' | '`'))
                else {
                    continue;
                };
                if let Some((spec, _)) = rest.strip_prefix(quote).and_then(|r| r.split_once(quote))
                {
                    found.push(spec);
                }
            }
        }
        found
    }

    /// What in `text` reads a file without importing it, which a specifier wouldn't show.
    fn file_reads(text: &str) -> Vec<&'static str> {
        let fs = ["fs", "node:fs", "fs/promises", "node:fs/promises"];
        let modules = specifiers(text)
            .into_iter()
            .filter(|s| fs.contains(s))
            .map(|_| "fs");
        [
            "readFile",
            "readdir",
            "opendir",
            "createReadStream",
            "new URL(",
            "import.meta.glob",
            "import.meta.url",
        ]
        .into_iter()
        .filter(|read| text.contains(read))
        .chain(modules)
        .chain(dynamic(text).then_some("import("))
        .collect()
    }

    /// Whether `text` imports what no literal names: `import(` and no quote.
    fn dynamic(text: &str) -> bool {
        text.match_indices("import").any(|(at, found)| {
            text.get(at + found.len()..)
                .unwrap_or_default()
                .trim_start()
                .strip_prefix('(')
                .is_some_and(|rest| !rest.trim_start().starts_with(['"', '\'', '`']))
        })
    }

    /// Whether the config's relative `spec` is a script of `scripts/` itself that nothing here
    /// places, so a change to it runs everything, api included.
    fn runs_everything(spec: &str) -> bool {
        spec.strip_prefix("../../scripts/").is_some_and(|name| {
            !name.contains('/')
                && matches!(
                    place(&format!("scripts/{name}"), &graph_of_names()),
                    Place::Everything(_)
                )
        })
    }

    // A module of `src/` the config imports that `starts_dev_server` doesn't take, or one such a
    // module imports, would start vite with a file whose change runs no api. The dev servers'
    // shared plugins are scripts nothing places, which run everything.
    #[test]
    fn imports_into_vites_config_only_what_runs_api_when_it_changes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let config = fs::read_to_string(root.join("apps/web/vite.config.ts")).unwrap();
        let relative: Vec<&str> = specifiers(&config)
            .into_iter()
            .filter(|s| s.starts_with('.'))
            .collect();
        assert_ne!(relative, [] as [&str; 0]);
        assert_eq!(file_reads(&config), [] as [&str; 0], "vite.config.ts");
        for spec in relative {
            let Some(own) = spec.strip_prefix("./") else {
                assert!(runs_everything(spec), "vite.config.ts imports {spec}");
                continue;
            };
            let module = format!("apps/web/{own}");
            assert!(starts_dev_server(&module), "vite.config.ts imports {spec}");
            let text = fs::read_to_string(root.join(&module)).unwrap();
            assert_eq!(specifiers(&text), [] as [&str; 0], "{module}");
            assert_eq!(file_reads(&text), [] as [&str; 0], "{module}");
        }
        // Controls: each way to read a file without an import specifier, and one import.
        for read in [
            "fs.readFileSync(\"./x\")",
            "await readFile(p)",
            "readdirSync(\"src\")",
            "createReadStream(p)",
            "new URL(\"./x\", base)",
            "const here = import.meta.url;",
            "import.meta.glob(\"./*.ts\")",
            "import { stat } from \"node:fs\";",
            "import fs from 'fs/promises';",
            "const m = await import(name);",
            "const m = await import ( x );",
        ] {
            assert_ne!(file_reads(read), [] as [&str; 0], "{read}");
        }
        assert_eq!(
            file_reads("import { a } from \"./src/dev/a.ts\";"),
            [] as [&str; 0]
        );
        assert!(runs_everything("../../scripts/vite-plugins.ts"));
        // Controls: a script something places, a test of vitest's, one in a folder of its own,
        // and the client's own modules, which run no api.
        for spec in [
            "../../scripts/icons.ts",
            "../../scripts/vite-loopback.test.ts",
            "../../scripts/engine-snapshot/a.ts",
            "./src/dev/gallery.ts",
            "./src/app.tsx",
            "../web/src/dev/gallery.ts",
        ] {
            assert!(!runs_everything(spec), "{spec}");
        }
        let text = "import a from '../a';\nexport * from \"./../b\";\nconst c = import(\"../c\");\n\
                    import `../d`;\nconst e = require( '../e' );\nimport { f } from \"./f.ts\";\n";
        assert_eq!(
            specifiers(text),
            ["../a", "./../b", "./f.ts", "../c", "../d", "../e"]
        );
    }

    /// Where a crate's source may name `apps/web`, `packages/web-ui`, `design/` or
    /// `"apps"`: `(file, what the line holds, why)`. Each reads nothing of `WEB_PATHS` that
    /// `WEB_READ_BY` doesn't name.
    const WEB_MENTIONS: [(&str, &str, &str); 40] = [
        (
            "crates/bazhen-daemon-bin/tests/api/page.rs",
            "join(\"../../apps/web/dist\")",
            "the build the suite makes first, and its pack, in the one job that runs it: of a change \
             to the client alone, scripts/web-build.medium.test.ts holds the packing, on every \
             change, and the e2e job checks the page it builds for kills",
        ),
        (
            "crates/bazhen-daemon-bin/tests/api/page.rs",
            "daemon.home.join(\"apps\").exists()",
            "a folder a test's own home must not have",
        ),
        (
            "crates/bazhen-harness/src/codex/one_answer.rs",
            "\"apps\",",
            "the name of a feature of Codex, which it is started without",
        ),
        (
            "crates/bazhen-holder-proto/src/terminal_colours.rs",
            "// Generated by `make tokens` from design/tokens/terminal/",
            "the header `make tokens` writes, naming its source: the file is committed and \
             drift-checked, so a change to the source changes it",
        ),
        (
            "crates/bazhen-terminals/src/terminals/palettes.rs",
            "// Generated by `make tokens` from design/tokens/",
            "the header `make tokens` writes, naming its source: the file is committed and \
             drift-checked, so a change to the source changes it",
        ),
        (
            "crates/bazhen-protocol/src/theme/colours.rs",
            "// Generated by `make tokens` from design/tokens/bazhen.resolver.json",
            "the header `make tokens` writes, naming its source: the file is committed and \
             drift-checked, so a change to the source changes it",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"apps/web/\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"design/\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"packages/web-ui/\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"scripts/token-source.\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"scripts/tokens.\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-standards/src/web_tools.rs",
            "\"scripts/tokens-web.\",",
            "what pins skips, where the standards refuse a tool named; its tests read none",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"apps/web/\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"design/\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"packages/web-ui/\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-falsify/src/binaries.rs",
            "`packages/web-ui/src/*`",
            "a doc comment's example of a package's exports: it reads none",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"scripts/token-source.\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"scripts/tokens.\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-xtask/tests/pins.rs",
            "\"scripts/tokens-web.\",",
            "what its scan skips, and reads none of",
        ),
        (
            "crates/bazhen-daemon/src/web.rs",
            "apps/web/dist",
            "the bundle served: a build output",
        ),
        (
            "crates/bazhen-daemon/src/web.rs",
            "dir.path().join(\"apps",
            "a checkout its tests make in a temp dir",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "\"apps/web/src/b/c.tsx\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "const WEB_FOLDERS: [&str; 2]",
            "where falsify takes a test for a web one, by its path: it reads none",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "/src/a.test.ts\",",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/src/guards.rs",
            "\"apps/web/src/x.test.ts\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/src/verdicts.rs",
            "\"apps/web/src/a.test.ts\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/src/vitest_half/guard_runs.rs",
            "\"apps/web/src/a.test.ts\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/src/vitest_half/records.rs",
            "\"apps/web/src/w.test.ts\"",
            "a path in the throwaway repository its tests make",
        ),
        (
            "crates/bazhen-falsify/tests/rail/vitest_web.rs",
            "\"packages/web-ui/src/w.",
            "a path in the throwaway repository its cases make",
        ),
        (
            "crates/bazhen-falsify/src/vitest_half.rs",
            "[\"apps\" | \"packages\", dir, \"package.json\"]",
            "the packages of the branch falsify judges, in falsify's own job",
        ),
        (
            "crates/bazhen-falsify/src/vitest_half.rs",
            "for group in [\"apps\", \"packages\"]",
            "the packages of the branch falsify judges, in falsify's own job",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "[\"apps/\", \"packages/\"]",
            "where falsify takes a changed path for source: it reads none",
        ),
        (
            "crates/bazhen-standards/src/capped.rs",
            "cd apps/web",
            "a Makefile line, as a fixture",
        ),
        (
            "crates/bazhen-standards/src/flags.rs",
            "\"apps/web/font.woff2\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-standards/src/make.rs",
            "chmod -R g-w,o-w apps/web/dist",
            "the Makefile's build line, and fixtures of it",
        ),
        (
            "crates/bazhen-standards/src/make.rs",
            "cd apps/web && exec vite build",
            "the Makefile's build line, and fixtures of it",
        ),
        (
            "crates/bazhen-standards/src/make.rs",
            "\"apps/web/makefile\"",
            "a path in a scratch tree",
        ),
        (
            "crates/bazhen-standards/src/make.rs",
            "\"apps/web/package.json\",",
            "a path in a scratch tree",
        ),
        (
            "crates/bazhen/tests/cli/doctor.rs",
            "/repo/apps/web/dist",
            "doctor's output, as a fixture",
        ),
        (
            "crates/bazhen-xtask/src/affected.rs",
            "",
            "this selection, and its tests WEB_READ_BY names",
        ),
    ];

    /// Includes that leave their crate: `(file, included, why)`, a folder ending in `/` for each
    /// file in it.
    const INCLUDES_OUT: [(&str, &str, &str); 10] = [
        (
            "crates/bazhen-client/src/lib.rs",
            "install/install.sh",
            "placed nowhere, so its change runs everything",
        ),
        (
            "crates/bazhen-protocol/src/id/files.rs",
            "packages/protocol/schema/",
            "a change to packages/ runs everything",
        ),
        (
            "crates/bazhen-protocol/src/keys.rs",
            "packages/protocol/fixtures/keys/chords.json",
            "a change to packages/ runs everything",
        ),
        (
            "crates/bazhen-standards/src/attributes.rs",
            "crates/bazhen-xtask/src/gate.rs",
            "xtask's change runs everything",
        ),
        (
            "crates/bazhen/src/attach.rs",
            "packages/protocol/fixtures/api/StateSnapshot.json",
            "a change to packages/ runs everything",
        ),
        (
            "crates/bazhen/src/plugins.rs",
            "docs/examples/plugins/",
            "of FULL_DIRS, so its change runs everything",
        ),
        (
            "crates/bazhen/src/skills.rs",
            "docs/examples/skills/",
            "of FULL_DIRS, so its change runs everything",
        ),
        (
            "crates/bazhen/src/docs.rs",
            "docs/",
            "only printed, and its reader in READERS runs the test that prints each page",
        ),
        (
            "crates/bazhen/src/docs.rs",
            "crates/bazhen-work-config/config/",
            "in RUNS, so its change runs every test of the CLI",
        ),
        (
            "crates/bazhen/src/docs.rs",
            "crates/bazhen-agents/config/",
            "in RUNS, so its change runs every test of the CLI",
        ),
    ];

    /// `path` with its `.` and `..` segments resolved, or `None` if it climbs above its start.
    fn normal(path: &str) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                other => parts.push(other),
            }
        }
        Some(parts.join("/"))
    }

    /// What `file`'s `include_str!`s and `include_bytes!`s outside its crate include, by their
    /// paths from the root; fixtures that only quote one, inside a string, are passed over.
    fn included_outside(file: &str, text: &str) -> Vec<String> {
        let dir = file.rsplit_once('/').map_or("", |(dir, _)| dir);
        let krate = file.split('/').take(2).collect::<Vec<_>>().join("/");
        let mut out = Vec::new();
        for (at, found) in text.match_indices("include_") {
            let rest = text.get(at + found.len()..).unwrap_or_default();
            let Some(args) = rest
                .strip_prefix("str!")
                .or_else(|| rest.strip_prefix("bytes!"))
                .and_then(|r| r.trim_start().strip_prefix('('))
            else {
                continue;
            };
            if args.trim_start().starts_with('\\') {
                continue;
            }
            let args = args.split_once(';').map_or(args, |(a, _)| a);
            let literals: Vec<&str> = args.split('"').skip(1).step_by(2).collect();
            let (base, path) = match literals.as_slice() {
                ["CARGO_MANIFEST_DIR", path, ..] => (krate.as_str(), *path),
                [path, ..] => (dir, *path),
                [] => continue,
            };
            let included = normal(&format!("{base}/{path}")).unwrap_or_else(|| path.to_owned());
            if !included.starts_with(&format!("{krate}/")) {
                out.push(included);
            }
        }
        out
    }

    /// The mentions of `WEB_PATHS`, or of `"apps"`, in `text` that `WEB_MENTIONS` doesn't hold
    /// for `file`, and its includes outside its crate that `INCLUDES_OUT` doesn't.
    fn unheld_reads(file: &str, text: &str) -> Vec<String> {
        let held = |line: &str| {
            WEB_MENTIONS
                .iter()
                .any(|(f, holds, _)| *f == file && line.contains(holds))
        };
        let mentions = text.lines().enumerate().filter(|(_, line)| {
            let named = ["apps/web", "design/", "packages/web-ui"]
                .iter()
                .any(|dir| {
                    line.match_indices(dir).any(|(at, _)| {
                        !line
                            .get(..at)
                            .unwrap_or_default()
                            .chars()
                            .next_back()
                            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    })
                });
            // A path ending at the apps folder, which one to the client can be joined onto, or at
            // the design, as `../../apps`; one into the design; or a token script's name, which
            // joins onto `scripts`.
            let literal = line.split('"').skip(1).step_by(2).any(|l| {
                let last = l.trim_end_matches('/').rsplit('/').next().unwrap_or(l);
                l.starts_with("design")
                    || matches!(last, "apps" | "design")
                    || WEB_PATHS
                        .iter()
                        .filter_map(|p| p.strip_prefix("scripts/"))
                        .any(|name| last.starts_with(name))
            });
            (named || literal) && !held(line)
        });
        let includes = included_outside(file, text).into_iter().filter(|i| {
            !INCLUDES_OUT.iter().any(|(f, inc, _)| {
                *f == file && (inc == i || inc.ends_with('/') && i.starts_with(inc))
            })
        });
        mentions
            .map(|(n, line)| format!("{file}:{}: {}", n + 1, line.trim()))
            .chain(includes.map(|i| format!("{file}: includes {i}")))
            .collect()
    }

    /// Every `.rs` file under `dir`, by its path from `root`.
    fn rust_sources(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_sources(root, &path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path.strip_prefix(root).unwrap();
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    /// The tracked symlinks `git ls-files -s` lists, which a scan of what crates read would read
    /// through to wherever they point.
    fn symlinks(staged: &str) -> Vec<&str> {
        staged
            .lines()
            .filter(|line| line.starts_with("120000 "))
            .filter_map(|line| line.split_once('\t').map(|(_, path)| path))
            .collect()
    }

    /// The paths of the `SKIPPED` array in `text`, the source of the scan for pins.
    fn skipped_by_pins(text: &str) -> Vec<&str> {
        listed(text, "SKIPPED")
    }

    /// The strings of the `&str` array const `name` in the Rust `text`.
    fn listed<'t>(text: &'t str, name: &str) -> Vec<&'t str> {
        let Some((_, rest)) = text.split_once(&format!("const {name}: [&str; ")) else {
            return Vec::new();
        };
        let list = rest.split_once("];").map_or(rest, |(list, _)| list);
        list.split('"').skip(1).step_by(2).collect()
    }

    // A change under `WEB_PATHS` doesn't run pins, so its scan must skip them, and nothing else.
    #[test]
    fn skips_in_the_scan_for_pins_what_the_web_holds() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pins = fs::read_to_string(root.join("tests/pins.rs")).unwrap();
        assert_eq!(skipped_by_pins(&pins), WEB_PATHS);
        // Controls: a list that skips one more, and a file with none.
        assert_eq!(
            skipped_by_pins("const SKIPPED: [&str; 2] = [\"apps/web/\", \"docs/\"];\nx(\"y\");"),
            ["apps/web/", "docs/"]
        );
        assert_eq!(
            skipped_by_pins("const TOOLS: [&str; 1] = [\"a\"];"),
            [] as [&str; 0]
        );
    }

    // pins skips `WEB_PATHS`, so the standards, which run on every change, refuse a tool named
    // there: their list must be the same one.
    #[test]
    fn holds_the_standards_check_of_tools_named_by_the_web_to_its_paths() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let standards = fs::read_to_string(root.join("bazhen-standards/src/web_tools.rs")).unwrap();
        assert_eq!(listed(&standards, "WEB_PATHS"), WEB_PATHS);
        // Controls: another const's list, and one of the name that isn't of `&str`.
        assert_eq!(
            listed("const A: [&str; 1] = [\"a\"];", "WEB_PATHS"),
            [] as [&str; 0]
        );
        assert_eq!(
            listed(
                "const WEB_PATHS: [&str; 1] = [\"a/\"];\nconst B: [&str; 1] = [\"b\"];",
                "WEB_PATHS"
            ),
            ["a/"]
        );
    }

    // `WEB_PATHS` runs no crate's tests but those `WEB_READ_BY` names: a crate that came to
    // include, list or read a file of them would have its tests skipped for the change.
    #[test]
    fn names_every_crate_source_that_reads_the_web_client_or_the_design() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        rust_sources(&root, &root.join("crates"), &mut files);
        assert!(files.len() > 100, "{}", files.len());
        let staged = Command::new("git")
            .args(["ls-files", "-s", "--", "crates"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(staged.status.success());
        let staged = String::from_utf8(staged.stdout).unwrap();
        assert!(staged.lines().count() > 100);
        assert_eq!(symlinks(&staged), [] as [&str; 0]);
        // Control: a link, beside a file and an executable.
        assert_eq!(
            symlinks(
                "100644 0a 0\tcrates/a/src/lib.rs\n120000 0b 0\tcrates/a/src/web.rs\n\
                 100755 0c 0\tcrates/a/run.sh\n"
            ),
            ["crates/a/src/web.rs"]
        );
        let unheld: Vec<String> = files
            .iter()
            .flat_map(|f| unheld_reads(f, &fs::read_to_string(root.join(f)).unwrap()))
            .collect();
        assert_eq!(unheld, [] as [String; 0]);
        // Controls: each way a crate could come to read them, and lines that only quote them.
        let file = "crates/bazhen-leaf/src/lib.rs";
        for read in [
            "const T: &str = include_str!(\"../../../design/tokens.json\");",
            "let p = root.join(\"apps/web/package.json\");",
            "let p = checkout.join(\"apps/web/dist\");",
            "let p = root.join(\"packages/web-ui/src/tokens.generated.css\");",
            "let p = root.join(\"apps\").join(\"web\");",
            "let p = root.join(\"apps/\").join(\"web\");",
            "let p = root.join(\"design\").join(\"x\");",
            "let p = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../apps\").join(\"web\");",
            "let p = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../design\").join(\"x\");",
            "let p = root.join(\"./apps/\");",
            "let p = root.join(\"scripts/tokens.ts\");",
            "let p = root.join(\"scripts\").join(\"token-source.ts\");",
            "let p = scripts.join(\"tokens-web.test.ts\");",
            "const B: &[u8] = include_bytes!(\"../../bazhen-other/a.bin\");",
            "const C: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../README.md\"));",
        ] {
            assert_ne!(unheld_reads(file, read), [] as [String; 0], "{read}");
        }
        for quoted in [
            "const T: &str = include_str!(\"../roles/a.md\");",
            "let fixture = \"include_str!(\\\"../../../x.sql\\\")\";",
            "let redesign/ = 1;",
            "let x = \"bazhen-design/a\";",
            "let t = root.join(format!(\"token-{id}\"));",
            "include_str!(\"migrations/2026-11-16-agent-tokens.sql\"),",
        ] {
            assert_eq!(unheld_reads(file, quoted), [] as [String; 0], "{quoted}");
        }
        assert_eq!(
            unheld_reads(
                "crates/bazhen-daemon/src/web.rs",
                "checkout.join(\"apps/web/dist\")"
            ),
            [] as [String; 0]
        );
        assert_eq!(
            unheld_reads(
                "crates/bazhen-daemon/src/web.rs",
                "root.join(\"apps/web/package.json\")"
            )
            .len(),
            1
        );
    }

    /// Where a crate's source may name the browser suite, `E2E_SUITE`: `(file, what the line
    /// holds, why)`, an empty hold standing for every line. Each reads nothing of the suite of
    /// this repository but as one of `READERS`.
    const E2E_MENTIONS: [(&str, &str, &str); 26] = [
        (
            "crates/bazhen-falsify/src/moved_targets.rs",
            "\"tests/e2e/x.rs\"",
            "a path in a fixture",
        ),
        (
            "crates/bazhen-falsify/tests/census.rs",
            "(\"tests/e2e/daemon-process.ts\"",
            "TypeScript the census reads, whose reader is in READERS",
        ),
        (
            "crates/bazhen-falsify/tests/census.rs",
            "(\"tests/e2e/support/testkit.ts\"",
            "TypeScript the census reads, whose reader is in READERS",
        ),
        (
            "crates/bazhen-test-real/src/args.rs",
            "=> \"e2e\"",
            "the e2e suite's name",
        ),
        (
            "crates/bazhen-test-real/src/args.rs",
            "(\"e2e\", \"test-e2e\")",
            "the e2e suite's make target",
        ),
        (
            "crates/bazhen-test-real/src/args.rs",
            "\"e2e\", \"",
            "a command line the parse's tests read",
        ),
        (
            "crates/bazhen-test-real/src/context.rs",
            "json(\"tests/e2e/package.json\")",
            "Playwright's pin, read from the tree it is given: make test-real's checkout, or a \
             test's scratch tree",
        ),
        (
            "crates/bazhen-test-real/src/context.rs",
            "tests/e2e's @playwright/test is not pinned",
            "a message",
        ),
        (
            "crates/bazhen-test-real/src/context.rs",
            "\"tests/e2e/package.json\",",
            "a scratch tree's pin",
        ),
        (
            "crates/bazhen-test-real/src/context.rs",
            "read_in(&tree, \"tests/e2e\")",
            "a scratch tree's folder",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "\"tests/e2e/gallery.spec.ts-snapshots\"",
            "the baselines' folder, which the gallery's rail copies when it runs",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "\"tests/e2e/gallery-report/",
            "where the rail brings its report back when it runs",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "/home/node/bazhen/",
            "a path in the renderer's container",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "(\"tests/e2e/gallery.spec.ts",
            "a scratch tree's file",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "\"tests/e2e/gallery.spec.ts-snapshots/gone.png\"",
            "a scratch tree's file",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "\"tests/e2e/gallery.spec.ts-snapshots/new.png\"",
            "a scratch tree's file",
        ),
        (
            "crates/bazhen-test-real/src/gallery.rs",
            "\"tests/e2e/gallery.spec.ts-snapshots.staged-7",
            "a scratch tree's staging folder",
        ),
        (
            "crates/bazhen-test-real/src/renderer.rs",
            "brought back no tests/e2e/gallery-report/test-results",
            "a message the rail prints",
        ),
        (
            "crates/bazhen-test-real/src/run.rs",
            "\"api\", \"e2e\", \"gallery\"",
            "the suites' names",
        ),
        (
            "crates/bazhen-test-real/tests/dry_run.rs",
            "\"tests/e2e/package.json\",",
            "a scratch tree's pin",
        ),
        (
            "crates/bazhen-test-real/tests/dry_run.rs",
            "(\"e2e\", \"make test-e2e\")",
            "the e2e suite's make target",
        ),
        (
            "crates/bazhen-test-real/tests/dry_run.rs",
            "tests/e2e's @playwright/test is not pinned",
            "a message",
        ),
        (
            "crates/bazhen-test-real/tests/dry_run.rs",
            "\"e2e\",",
            "a dry run's command line, or its suite's name",
        ),
        (
            "crates/bazhen-test-real/tests/signalled.rs",
            "\"tests/e2e/package.json\",",
            "a scratch tree's pin",
        ),
        (
            "crates/bazhen-xtask/src/affected.rs",
            "",
            "this selection, and its guards, which xtask's reader in READERS runs",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "\"tests/e2e/",
            "a fixture's path",
        ),
    ];

    /// The lines of `text` that name the browser suite: a path into it, or a literal that starts
    /// or ends at its folder, as `.join("e2e")` or `.join("e2e/a")` would.
    fn suite_mentions(text: &str) -> Vec<(usize, &str)> {
        let suite = E2E_SUITE.trim_end_matches('/');
        let folder = suite.rsplit('/').next().unwrap_or(suite);
        text.lines()
            .enumerate()
            .filter(|(_, line)| {
                let named = line.match_indices(suite).any(|(at, _)| {
                    !line
                        .get(..at)
                        .unwrap_or_default()
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                });
                let literal = line.split('"').skip(1).step_by(2).any(|l| {
                    let l = l.trim_start_matches("./").trim_end_matches('/');
                    l == folder
                        || l.starts_with(&format!("{folder}/"))
                        || l.ends_with(&format!("/{folder}"))
                });
                named || literal
            })
            .collect()
    }

    /// The mentions of the browser suite in `file`, of `text`, that `E2E_MENTIONS` doesn't hold.
    fn unheld_suite_mentions(file: &str, text: &str) -> Vec<String> {
        suite_mentions(text)
            .into_iter()
            .filter(|(_, line)| {
                !E2E_MENTIONS
                    .iter()
                    .any(|(f, holds, _)| *f == file && line.contains(holds))
            })
            .map(|(n, line)| format!("{file}:{}: {}", n + 1, line.trim()))
            .collect()
    }

    #[test]
    fn names_every_crate_source_that_reads_the_browser_suite() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        rust_sources(&root, &root.join("crates"), &mut files);
        assert!(files.len() > 100, "{}", files.len());
        let unheld: Vec<String> = files
            .iter()
            .flat_map(|f| unheld_suite_mentions(f, &fs::read_to_string(root.join(f)).unwrap()))
            .collect();
        assert_eq!(unheld, [] as [String; 0]);
        // Each row still holds a line, so none outlives its reason.
        for (file, holds, _) in E2E_MENTIONS {
            let text = fs::read_to_string(root.join(file)).unwrap();
            assert!(
                suite_mentions(&text)
                    .iter()
                    .any(|(_, line)| line.contains(holds)),
                "{file}: {holds}"
            );
        }
        // Controls: each way a crate could come to read it, and lines that only look like it.
        let file = "crates/bazhen-leaf/src/lib.rs";
        for read in [
            "let p = root.join(\"tests/e2e/package.json\");",
            "let p = root.join(\"tests\").join(\"e2e\");",
            "let p = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../tests/e2e/\");",
            "let p = root.join(\"./tests/e2e\");",
            "let p = root.join(\"tests\").join(\"e2e/package.json\");",
        ] {
            assert_ne!(
                unheld_suite_mentions(file, read),
                [] as [String; 0],
                "{read}"
            );
        }
        for quoted in [
            "let p = root.join(\"tests/real/Dockerfile\");",
            "let p = tree.join(\"real/e2e/package.json\");",
            "let x = \"contests/e2e.md\";",
            "let e2e = true;",
        ] {
            assert_eq!(
                unheld_suite_mentions(file, quoted),
                [] as [String; 0],
                "{quoted}"
            );
        }
        // Controls: a file the table holds is held only at its lines; a new read in it is not.
        assert_eq!(
            unheld_suite_mentions(
                "crates/bazhen-test-real/tests/dry_run.rs",
                "                \"tests/e2e/package.json\","
            ),
            [] as [String; 0]
        );
        assert_eq!(
            unheld_suite_mentions(
                "crates/bazhen-test-real/tests/dry_run.rs",
                "let pins = fs::read_to_string(repository().join(\"tests/e2e/package.json\"));"
            )
            .len(),
            1
        );
    }

    // A skipped required job counts as passed, so the check may take a job's skip only when
    // `select` itself said it needn't run: not when it was skipped some other way.
    #[test]
    fn passes_a_job_skipped_only_when_select_said_it_neednt_run() {
        for (job, select, runs, expected) in [
            // Controls: the job ran and passed, or select said it needn't.
            ("success", "success", "true", true),
            ("success", "success", "false", true),
            ("success", "skipped", "", true),
            ("skipped", "success", "false", true),
            // Skipped though select said it runs, as by an `if: false`.
            ("skipped", "success", "true", false),
            // Skipped with select failed, skipped or silent.
            ("skipped", "failure", "false", false),
            ("skipped", "skipped", "", false),
            ("skipped", "success", "", false),
            ("failure", "success", "false", false),
            ("cancelled", "success", "false", false),
        ] {
            assert_eq!(
                job_passed(job, select, runs),
                expected,
                "{job} {select} {runs}"
            );
        }
    }

    /// The workspace, as cargo shows it.
    fn workspace() -> (PathBuf, Graph) {
        let (root, json) = workspace_metadata();
        (root, graph(&json).unwrap())
    }

    /// The repository's root, and what `METADATA` prints there.
    fn workspace_metadata() -> (PathBuf, String) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = Command::new(env!("CARGO"))
            .args(&METADATA[1..])
            .arg("--offline")
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        (root, String::from_utf8(out.stdout).unwrap())
    }

    /// A host that reads files from disk and runs cargo, offline, in `self.0`.
    struct Disk(PathBuf);

    impl Host for Disk {
        fn sandboxed(&self) -> bool {
            false
        }
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            match fs::read_to_string(path) {
                Ok(text) => Ok(Some(text)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }
        fn run(&mut self, _: &[&str], _: &Env, _: bool) -> io::Result<Status> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> io::Result<Option<String>> {
            assert_eq!(argv[0], "cargo");
            let out = Command::new(env!("CARGO"))
                .args(&argv[1..])
                .arg("--offline")
                .current_dir(&self.0)
                .output()?;
            Ok(out
                .status
                .success()
                .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
        }
        fn write(&mut self, _: &Path, _: &str) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn finds_every_fuzz_crate_of_this_repository_and_what_each_builds_on() {
        let (root, json) = workspace_metadata();
        let mut graph = graph(&json).unwrap();
        read_fuzz_crates(&json, &mut graph, &Env::new(), &mut Disk(root.clone())).unwrap();
        let read: BTreeSet<&str> = graph
            .values()
            .filter(|m| m.fuzz.is_some())
            .map(|m| m.dir.as_str())
            .collect();
        let on_disk: BTreeSet<String> = fs::read_dir(root.join("crates"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| {
                root.join("crates")
                    .join(name)
                    .join("fuzz/Cargo.toml")
                    .exists()
            })
            .map(|name| format!("crates/{name}/"))
            .collect();
        assert!(!on_disk.is_empty());
        assert_eq!(read, on_disk.iter().map(String::as_str).collect());
        for (name, member) in &graph {
            if let Some(links) = &member.fuzz {
                assert!(links.contains(name), "{name}'s fuzz crate: {links:?}");
            }
        }
        // The host guard's fuzz crate names the cgroup crate beside it.
        let guard = graph["bazhen-host-guard"].fuzz.as_ref().unwrap();
        assert!(guard.contains("bazhen-cgroup"), "{guard:?}");
    }

    #[test]
    fn keeps_a_change_to_the_daemon_alone_from_running_falsifys_tests() {
        let (_, graph) = workspace();
        let changed = ["crates/bazhen-daemon/src/lib.rs".to_owned()];
        let daemon = select("pull_request", &changed, &graph, None);
        let Rust::Only(rust) = &daemon.rust else {
            panic!("narrows: {}", daemon.why);
        };
        assert!(rust.contains("bazhen-daemon") && daemon.api && daemon.e2e);
        assert!(!rust.contains("bazhen-falsify"), "{rust:?}");
        // The daemon's api tests run the CLI from beside the daemon's build.
        let cli = select(
            "pull_request",
            &["crates/bazhen/src/main.rs".to_owned()],
            &graph,
            None,
        );
        let Rust::Only(rust) = &cli.rust else {
            panic!("narrows: {}", cli.why);
        };
        assert!(rust.contains("bazhen-daemon") && cli.api, "{rust:?}");
        let docs = select("pull_request", &["docs/a.md".to_owned()], &graph, None);
        assert_eq!(docs.rust, only(&["bazhen-xtask::pins", "bazhen::docs"]));
        let manifest = ["crates/bazhen-daemon/Cargo.toml".to_owned()];
        assert_eq!(
            select("pull_request", &manifest, &graph, None).rust,
            Rust::All
        );
    }

    /// Where a member's sources name another's: its own code, or only its tests.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Named {
        Runs,
        TestedWith,
        Not,
    }

    /// `(a, b)` for every member `a` one of whose `.rs` sources, outside a `//` line, names a
    /// binary of `b` as a string or a `CARGO_BIN_EXE_` variable, or a path into `b`'s folder,
    /// when cargo doesn't already make `a` see `b`: `Runs` if one is in `src/` or `build.rs`.
    /// This file is skipped: its tables name every crate.
    fn scan(root: &Path, graph: &Graph) -> BTreeMap<(String, String), Named> {
        let mut found = BTreeMap::new();
        for (a, member) in graph {
            let mut cargo = BTreeSet::new();
            let mut next: Vec<&String> = member.links.iter().chain(&member.dev).collect();
            while let Some(dep) = next.pop() {
                if cargo.insert(dep.clone()) {
                    next.extend(graph.get(dep).into_iter().flat_map(|m| &m.links));
                }
            }
            let dir = root.join(&member.dir);
            let mut sources = Vec::new();
            for (sub, named) in [
                ("src", Named::Runs),
                ("tests", Named::TestedWith),
                ("examples", Named::TestedWith),
                ("benches", Named::TestedWith),
            ] {
                let mut files = Vec::new();
                rust_files(&dir.join(sub), &mut files);
                sources.extend(files.into_iter().map(|f| (f, named)));
            }
            sources.push((dir.join("build.rs"), Named::Runs));
            let this = root.join(file!());
            for (file, named) in sources {
                if file == this {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&file) else {
                    continue;
                };
                let lines: Vec<&str> = text
                    .lines()
                    .filter(|line| !line.trim_start().starts_with("//"))
                    .collect();
                for (b, used) in graph {
                    if b == a || cargo.contains(b) {
                        continue;
                    }
                    let folder = used.dir.trim_start_matches("crates/");
                    let names = |line: &&str| {
                        line.contains(&format!("crates/{folder}"))
                            || line.contains(&format!("../{folder}"))
                            || used.bins.iter().any(|bin| {
                                line.contains(&format!("\"{bin}\""))
                                    || line.contains(&format!("CARGO_BIN_EXE_{bin}"))
                            })
                    };
                    if lines.iter().any(names) {
                        let at = found.entry((a.clone(), b.clone())).or_insert(named);
                        *at = (*at).min(named);
                    }
                }
            }
        }
        found
    }

    fn rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, into);
            } else if path.extension().is_some_and(|e| e == "rs") {
                into.push(path);
            }
        }
    }

    fn declared() -> BTreeMap<(String, String), Named> {
        let mut declared = BTreeMap::new();
        let not: Vec<(&str, &str)> = NOT_EDGES.iter().map(|(a, b, _)| (*a, *b)).collect();
        let tables: [(&[(&str, &str)], Named); 3] = [
            (&RUNS, Named::Runs),
            (&TESTED_WITH, Named::TestedWith),
            (&not, Named::Not),
        ];
        for (table, named) in tables {
            for (a, b) in table {
                let earlier = declared.insert(((*a).to_owned(), (*b).to_owned()), named);
                assert_eq!(earlier, None, "({a}, {b}) is declared twice");
            }
        }
        declared
    }

    #[test]
    fn names_each_edge_its_sources_show() {
        type Edges = BTreeMap<(String, String), Named>;
        let (root, graph) = workspace();
        let declared = declared();
        let mut found = scan(&root, &graph);
        for (pair, named) in &mut found {
            if declared.get(pair) == Some(&Named::Not) {
                *named = Named::Not;
            }
        }
        let differ = |x: &Edges, y: &Edges| -> Vec<((String, String), Named)> {
            x.iter()
                .filter(|(pair, named)| y.get(*pair) != Some(*named))
                .map(|(pair, named)| (pair.clone(), *named))
                .collect()
        };
        assert_eq!(
            (differ(&found, &declared), differ(&declared, &found)),
            (vec![], vec![]),
            "(found but not so declared in RUNS, TESTED_WITH or NOT_EDGES, declared but not \
             so found)"
        );
    }

    /// Whether `<crate>::bin/<name>` is a test binary cargo builds: the unit tests of a binary
    /// crate's only target, its `src/main.rs`, or of its `src/bin/<name>.rs`. With a lib beside
    /// it, the guards could move into the lib and the binary run none of them.
    fn builds_bin_tests(root: &Path, krate: &str, name: &str) -> bool {
        let dir = root.join("crates").join(krate);
        let source = if name == krate {
            dir.join("src/main.rs")
        } else {
            dir.join("src/bin").join(format!("{name}.rs"))
        };
        source.is_file() && !dir.join("src/lib.rs").exists()
    }

    // nextest passes a selection whose binary is missing (`--no-tests=pass`), and the listing
    // guard below skips `bin/` readers: a misnamed one would run nothing and pass.
    #[test]
    fn names_by_each_bin_reader_a_test_binary_its_crate_builds() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bins: Vec<(&str, &str)> = READERS
            .iter()
            .filter_map(|r| {
                let (krate, binary) = r.binary.split_once("::")?;
                Some((krate, binary.strip_prefix("bin/")?))
            })
            .collect();
        assert_ne!(bins, [] as [(&str, &str); 0]);
        for (krate, name) in bins {
            assert!(builds_bin_tests(&root, krate, name), "{krate}::bin/{name}");
        }
        // Controls: a misnamed binary, and a binary crate with a lib beside its main.rs.
        assert!(!builds_bin_tests(&root, "bazhen-xtask", "bazhen-xtasks"));
        assert!(root.join("crates/bazhen-falsify/src/main.rs").is_file());
        assert!(!builds_bin_tests(&root, "bazhen-falsify", "bazhen-falsify"));
    }

    #[test]
    fn declares_every_source_that_lists_the_repositorys_files() {
        let (root, graph) = workspace();
        let mut listing = BTreeSet::new();
        for member in graph.values() {
            let mut files = Vec::new();
            rust_files(&root.join(&member.dir), &mut files);
            for file in files {
                let text = fs::read_to_string(&file).unwrap();
                let path = file
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                if text.contains("\"ls-files\"") && !path.starts_with("crates/bazhen-xtask/src/") {
                    listing.insert(path);
                }
            }
        }
        // A `bin/` reader is xtask's own unit tests, in src/, which the listing leaves out.
        let declared: BTreeSet<String> = READERS
            .iter()
            .filter_map(|r| {
                let (name, binary) = r.binary.split_once("::").unwrap();
                (!binary.starts_with("bin/")).then(|| format!("crates/{name}/tests/{binary}.rs"))
            })
            .chain(NOT_READERS.iter().map(|(f, _)| (*f).to_owned()))
            .collect();
        assert_eq!(listing, declared);
    }

    /// A host whose `git` and `cargo` print what `answers` holds for each command, by its words.
    struct Answers(Vec<(&'static str, Option<&'static str>)>, Vec<String>);

    impl Host for Answers {
        fn sandboxed(&self) -> bool {
            false
        }
        /// The text `answers` holds for `read <path>`, and none for a path it doesn't name.
        fn read(&self, path: &Path) -> Result<Option<String>, String> {
            let line = format!("read {}", path.display());
            let answer = self.0.iter().find(|(start, _)| line == *start);
            Ok(answer.and_then(|(_, text)| text.map(str::to_owned)))
        }
        fn run(&mut self, _: &[&str], _: &Env, _: bool) -> io::Result<Status> {
            Ok(exited(1))
        }
        fn output(&mut self, argv: &[&str], _: &Env) -> io::Result<Option<String>> {
            let line = argv.join(" ");
            self.1.push(line.clone());
            let answer = self.0.iter().find(|(start, _)| line.starts_with(start));
            Ok(answer.and_then(|(_, out)| out.map(str::to_owned)))
        }
        fn write(&mut self, _: &Path, _: &str) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
        fn remove(&mut self, _: &Path) -> io::Result<()> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    const METADATA_JSON: &str = r#"{"workspace_root": "/r", "packages": [
        {"name": "bazhen-leaf", "manifest_path": "/r/crates/bazhen-leaf/Cargo.toml",
         "dependencies": [], "targets": []}]}"#;

    fn ran(event: &str, base: Option<&str>, host: &mut Answers) -> (Exit, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let exit = run(event, base, &Env::new(), host, &mut out, &mut err);
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (exit, text(out), text(err))
    }

    #[test]
    fn diffs_head_against_its_merge_base_with_the_base_given() {
        let mut host = Answers(
            vec![
                ("git merge-base origin/main HEAD", Some("abc\n")),
                ("git diff", Some("docs/a.md\0crates/bazhen-leaf/x.rs\0")),
                ("cargo metadata", Some(METADATA_JSON)),
            ],
            Vec::new(),
        );
        let (exit, out, err) = ran("pull_request", Some("origin/main"), &mut host);
        assert_eq!(
            (exit, out.as_str()),
            (
                Exit::Done,
                "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
            )
        );
        // The tables name crates this one-crate workspace lacks.
        assert!(err.contains("is no crate of the workspace"), "{err}");
        assert_eq!(
            host.1[..2],
            [
                "git merge-base origin/main HEAD",
                "git diff --name-only --no-renames -z abc HEAD"
            ]
        );
        // The Makefile didn't change, so git shows it nowhere.
        assert!(
            !host.1.iter().any(|line| line.starts_with("git show")),
            "{:?}",
            host.1
        );
    }

    #[test]
    fn fails_without_printing_a_selection_when_it_cant_tell_the_change() {
        for failing in ["git merge-base", "git diff", "cargo metadata"] {
            let mut answers = vec![
                ("git merge-base", Some("abc")),
                ("git diff", Some("docs/a.md\0")),
                ("cargo metadata", Some(METADATA_JSON)),
            ];
            answers.retain(|(start, _)| *start != failing);
            let mut host = Answers(answers, Vec::new());
            let (exit, out, err) = ran("pull_request", Some("main"), &mut host);
            assert_eq!((exit, out.as_str()), (Exit::Failed, ""), "{failing}");
            assert!(err.contains("failed"), "{failing}: {err}");
        }
        let mut host = Answers(Vec::new(), Vec::new());
        assert_eq!(ran("pull_request", None, &mut host).0, Exit::Usage);
        let (exit, out, _) = ran("push", None, &mut host);
        assert_eq!(
            (exit, out.as_str()),
            (
                Exit::Done,
                "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
            )
        );
        assert_eq!(host.1, Vec::<String>::new());
    }

    #[test]
    fn places_a_script_by_its_row_and_a_test_of_vitests_in_scripts_by_default() {
        let tools = Reach {
            crates: &["bazhen-tools"],
            e2e: false,
            gallery: false,
            desktop: false,
        };
        for (path, reach) in [
            ("scripts/falsify-read.ts", Some(FALSIFY)),
            ("scripts/e2e-shards.ts", Some(E2E)),
            ("scripts/fonts.ts", Some(CHECK)),
            ("scripts/engine-snapshot/a/b.ts", Some(tools)),
            ("scripts/a.test.ts", Some(CHECK)),
            ("scripts/a.medium.test.ts", Some(CHECK)),
            // Controls: a file's row holds its path alone, a folder's what is under it, and the
            // default the tests in scripts/ itself.
            ("scripts/falsify-read.tsx", None),
            ("scripts/engine-snapshot.ts", None),
            ("scripts/a/b.test.ts", None),
            ("scripts/a.test.tsx", None),
            ("scripts/xtask.sh", None),
        ] {
            assert_eq!(script(path), reach, "{path}");
        }
    }

    #[test]
    fn runs_for_a_script_only_what_reaches_it_and_everything_for_one_it_cant_place() {
        let readers = ["bazhen-xtask::bin/bazhen-xtask", "bazhen-xtask::pins"];
        let with = |more: &[&str]| -> Rust {
            let mut all: Vec<&str> = readers.to_vec();
            all.extend(more);
            only(&all)
        };
        for (paths, rust, e2e) in [
            (&["scripts/lint-shell.sh"][..], with(&[]), false),
            (
                &["scripts/fonts.ts"],
                with(&["bazhen-falsify::census"]),
                false,
            ),
            (
                &["scripts/falsify-read.ts", "scripts/fonts.ts"],
                with(&["bazhen-falsify"]),
                false,
            ),
            (
                &["scripts/engine-snapshot/a.ts"],
                with(&["bazhen-falsify::census", "bazhen-tools"]),
                false,
            ),
            (
                &["scripts/e2e-shards.ts"],
                with(&["bazhen-falsify::census"]),
                true,
            ),
        ] {
            let selection = on_pr(paths);
            assert_eq!(
                (
                    selection.rust,
                    selection.api,
                    selection.e2e,
                    selection.drawn.gallery,
                    selection.gates
                ),
                (rust, false, e2e, e2e, false),
                "{paths:?}"
            );
        }
        let unplaced = on_pr(&["scripts/fonts.ts", "scripts/new.ts"]);
        assert_eq!(unplaced.rust, Rust::All);
        assert_eq!(
            unplaced.why,
            "scripts/new.ts is a script nothing here places"
        );
    }

    /// A Makefile of two targets, `lint` and `test-e2e`, and a variable.
    const MAKEFILE: &str = "\
SHELL := /bin/sh

# The lints.
.PHONY: lint
lint: ## Lint
\texec oxlint \\
\t  --deny-warnings

test-e2e: lint
\texec playwright test
";

    #[test]
    fn tells_the_targets_a_change_to_the_makefile_changes() {
        for (head, changed) in [
            (MAKEFILE.to_owned(), Ok(names(&[]))),
            (MAKEFILE.replace("# The lints.", "# Lints."), Ok(names(&[]))),
            (MAKEFILE.replace("\n\n", "\n\n\n"), Ok(names(&[]))),
            (
                MAKEFILE.replace("--deny-warnings", "--quiet"),
                Ok(names(&["lint"])),
            ),
            (
                MAKEFILE.replace("## Lint", "## Lints"),
                Ok(names(&["lint"])),
            ),
            (MAKEFILE.replace(".PHONY: lint\n", ""), Ok(names(&["lint"]))),
            (
                MAKEFILE.replace("test-e2e: lint", "test-e2e:"),
                Ok(names(&["test-e2e"])),
            ),
            (
                format!("{MAKEFILE}\nfonts:\n\texec node fonts.ts\n"),
                Ok(names(&["fonts"])),
            ),
            (
                MAKEFILE.replace("test-e2e: lint\n\texec playwright test\n", ""),
                Ok(names(&["test-e2e"])),
            ),
            (
                MAKEFILE.replace("--deny-warnings", "--quiet\n\texec tsc"),
                Ok(names(&["lint"])),
            ),
        ] {
            assert_eq!(makefile_change(MAKEFILE, &head), changed, "{head}");
        }
    }

    #[test]
    fn cant_tell_a_change_to_the_makefile_outside_a_target_or_one_it_cant_read_by_line() {
        // Each row's change, and whether the change back is refused for the base.
        let outside = Err("changes a line outside any target".to_owned());
        for (head, why, at_base) in [
            (
                MAKEFILE.replace("/bin/sh", "/bin/bash"),
                outside.clone(),
                false,
            ),
            (format!("export A = 1\n{MAKEFILE}"), outside.clone(), false),
            (
                MAKEFILE.replace(".PHONY: lint", ".PHONY: lint test-e2e"),
                outside.clone(),
                false,
            ),
            // Two backslashes end the line: the next is a variable, outside the recipe.
            (
                MAKEFILE.replace("--deny-warnings", "--deny-warnings \\\\\nA = 1"),
                outside,
                false,
            ),
            (
                format!("{MAKEFILE}ifeq ($(A),1)\nB := 2\nendif\n"),
                Err("has `ifeq`, which this reading can't follow".to_owned()),
                true,
            ),
            (
                format!("{MAKEFILE}define RUN\n\techo\nendef\n"),
                Err("has `define`, which this reading can't follow".to_owned()),
                true,
            ),
            (
                format!("\techo\n{MAKEFILE}"),
                Err("has a recipe line before any rule".to_owned()),
                true,
            ),
            (
                format!("{MAKEFILE}a b:\n\techo\n"),
                Err("has a rule for `a b`, which this reading can't place".to_owned()),
                true,
            ),
            (
                format!("{MAKEFILE}%.o:\n\techo\n"),
                Err("has a rule for `%.o`, which this reading can't place".to_owned()),
                true,
            ),
            (
                format!("{MAKEFILE}$(A):\n\techo\n"),
                Err("has a rule for `$(A)`, which this reading can't place".to_owned()),
                true,
            ),
        ] {
            assert_eq!(makefile_change(MAKEFILE, &head), why, "{head}");
            assert_eq!(
                makefile_change(&head, MAKEFILE).map_err(|e| e.starts_with("at the base ")),
                Err(at_base),
                "{head}"
            );
        }
        // make expands a rule line as it reads the Makefile, so a `$` on one is refused either way.
        let expanded = MAKEFILE.replace("lint: ## Lint", "lint: $(eval A := 1) ## Lint");
        for (base, head) in [(MAKEFILE, expanded.as_str()), (expanded.as_str(), MAKEFILE)] {
            assert_eq!(
                makefile_change(base, head),
                Err("changes a rule line of lint, which make expands as it reads".to_owned()),
                "{head}"
            );
        }
        // Control: a `$` in the recipe, which make expands only as it runs it.
        let recipe = MAKEFILE.replace("--deny-warnings", "$(ARGS)");
        assert_eq!(makefile_change(MAKEFILE, &recipe), Ok(names(&["lint"])));
    }

    #[test]
    fn runs_for_the_makefile_only_what_every_pull_request_runs_when_it_changes_check_only_targets()
    {
        let paths = ["Makefile".to_owned()];
        let at = |makefile: &MakefileChange| {
            select("pull_request", &paths, &graph_of_names(), Some(makefile))
        };
        // What changes beside it runs as it would alone.
        let beside = ["Makefile".to_owned(), "scripts/falsify-read.ts".to_owned()];
        let with_script = select(
            "pull_request",
            &beside,
            &graph_of_names(),
            Some(&Ok(names(&["lint"]))),
        );
        assert_eq!(with_script, on_pr(&["scripts/falsify-read.ts"]));
        for narrow in [Ok(names(&[])), Ok(names(&["lint", "check-ts"]))] {
            let selection = at(&narrow);
            assert_eq!(
                (
                    selection.rust,
                    selection.api,
                    selection.e2e,
                    selection.drawn.gallery,
                    selection.gates
                ),
                (
                    only(&["bazhen-xtask::bin/bazhen-xtask", "bazhen-xtask::pins"]),
                    false,
                    false,
                    false,
                    false
                ),
                "{narrow:?}"
            );
        }
        for (makefile, why) in [
            (
                Ok(names(&["lint", "test-e2e"])),
                "Makefile changes test-e2e, which a gated job may run",
            ),
            (
                Err("changes a line outside any target".to_owned()),
                "Makefile changes a line outside any target",
            ),
        ] {
            let selection = at(&makefile);
            assert_eq!((selection.rust, selection.why.as_str()), (Rust::All, why));
        }
        let unread = select("pull_request", &paths, &graph_of_names(), None);
        assert_eq!(
            (unread.rust, unread.why.as_str()),
            (Rust::All, "Makefile is changed in a way not read")
        );
    }

    /// Metadata of a workspace of every crate `graph_of_names` has, none with a fuzz crate.
    fn metadata_of_names() -> &'static str {
        let packages: Vec<String> = graph_of_names()
            .keys()
            .map(|name| {
                format!(
                    r#"{{"name": "{name}", "manifest_path": "/r/crates/{name}/Cargo.toml",
                       "dependencies": [], "targets": []}}"#
                )
            })
            .collect();
        format!(
            r#"{{"workspace_root": "/r", "packages": [{}]}}"#,
            packages.join(",")
        )
        .leak()
    }

    #[test]
    fn reads_the_makefile_at_the_merge_base_and_at_head_when_it_changed() {
        let lint: &'static str = MAKEFILE.replace("--deny-warnings", "--quiet").leak();
        let e2e: &'static str = MAKEFILE
            .replace("playwright test", "playwright test -x")
            .leak();
        let answers = |head: &'static str, shown: &[&str]| {
            let mut answers = vec![
                ("git merge-base", Some("abc\n")),
                ("git diff", Some("Makefile\0")),
                ("cargo metadata", Some(metadata_of_names())),
            ];
            answers.extend(
                [
                    ("git show abc:Makefile", Some(MAKEFILE)),
                    ("git show HEAD:Makefile", Some(head)),
                ]
                .into_iter()
                .filter(|(at, _)| shown.contains(at)),
            );
            Answers(answers, Vec::new())
        };
        let both = ["git show abc:Makefile", "git show HEAD:Makefile"];
        let mut host = answers(lint, &both);
        let (exit, out, _) = ran("pull_request", Some("main"), &mut host);
        assert_eq!(
            (exit, out.as_str()),
            (
                Exit::Done,
                "rust=bazhen-xtask::bin/bazhen-xtask,bazhen-xtask::pins\napi=false\ne2e=false\n\
                 gallery=false\ndesktop=false\ngates=false\nfuzz=none\n"
            )
        );
        assert_eq!(host.1[2..4], both);
        // Controls: a change to a target a gated job makes, and a Makefile git can't show at
        // either, run everything.
        let (_, out, err) = ran("pull_request", Some("main"), &mut answers(e2e, &both));
        assert_eq!(
            out,
            "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
        );
        assert!(err.contains("Makefile changes test-e2e"), "{err}");
        for (shown, at) in [(&both[1..], "abc"), (&both[..1], "HEAD")] {
            let mut host = answers(lint, shown);
            let (exit, out, err) = ran("pull_request", Some("main"), &mut host);
            assert_eq!(
                (exit, out.as_str()),
                (
                    Exit::Done,
                    "rust=all\napi=true\ne2e=true\ngallery=true\ndesktop=true\ngates=true\nfuzz=all\n"
                ),
                "{at}"
            );
            assert!(
                err.contains(&format!("Makefile can't be shown at {at}")),
                "{err}"
            );
        }
    }

    /// The repository's root.
    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The tracked files under `dirs`, by their paths from the root.
    fn tracked(dirs: &[&str]) -> Vec<String> {
        let out = Command::new("git")
            .arg("ls-files")
            .arg("--")
            .args(dirs)
            .current_dir(root())
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Whether `line` is only a comment, in Rust, TypeScript, shell, TOML or YAML.
    fn commented(line: &str) -> bool {
        let bare = line.trim_start();
        let starred = bare == "*" || bare.starts_with("* ") || bare.starts_with("*/");
        starred || ["//", "#", "/*"].iter().any(|c| bare.starts_with(c))
    }

    /// The targets `line` names to make, as `make <target>` or `"make", "<target>"`, its flags and
    /// variables passed over: a word that can't be a target's name is given as `?<word>`. A
    /// `make` right after a backtick quotes the command to a person, and runs nothing.
    fn made(line: &str) -> Vec<String> {
        // The flags of make's that take the next word as their argument.
        const VALUED: [&str; 6] = ["-C", "-f", "-I", "-j", "-l", "-o"];
        let mut out = Vec::new();
        for command in line
            .split("&&")
            .flat_map(|c| c.split("||"))
            .flat_map(|c| c.split('|'))
        {
            let first = command.split_whitespace().next().unwrap_or_default();
            if first == "echo" || first == "printf" {
                continue;
            }
            let words: Vec<&str> = command
                .split(|c: char| c.is_whitespace() || matches!(c, ',' | '[' | '(' | ')' | ';'))
                .filter(|w| !w.is_empty())
                .collect();
            for (at, word) in words.iter().enumerate() {
                if word.trim_matches('"') != "make" || word.starts_with('`') {
                    continue;
                }
                let mut rest = words[at + 1..]
                    .iter()
                    .map(|w| w.trim_matches(|c| matches!(c, '"' | '\'' | ')' | ']' | ';')));
                let mut next = None;
                while let Some(word) = rest.next() {
                    if VALUED.contains(&word) {
                        rest.next();
                    } else if !word.starts_with('-') && !word.contains('=') {
                        next = Some(word.trim_end_matches(['.', ':']));
                        break;
                    }
                }
                let Some(next) = next else { continue };
                let named = next.starts_with(|c: char| c.is_ascii_lowercase())
                    && next
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                out.push(if named {
                    next.to_owned()
                } else {
                    format!("?{next}")
                });
            }
        }
        out
    }

    /// The jobs of the workflow `text` that `select` gates, each with its lines: those whose `if`
    /// reads one of its outputs.
    fn gated_jobs(text: &str) -> Vec<(String, Vec<String>)> {
        let jobs = text.split_once("\njobs:\n").map_or("", |(_, jobs)| jobs);
        let mut out: Vec<(String, Vec<String>)> = Vec::new();
        for line in jobs.lines() {
            let name = line
                .strip_prefix("  ")
                .filter(|rest| !rest.starts_with(' ') && !rest.starts_with('#'))
                .and_then(|rest| rest.strip_suffix(':'));
            match name {
                Some(name) => out.push((name.to_owned(), Vec::new())),
                None => {
                    if let Some((_, lines)) = out.last_mut() {
                        lines.push(line.to_owned());
                    }
                }
            }
        }
        out.retain(|(_, lines)| {
            lines
                .iter()
                .any(|l| l.trim_start().starts_with("if:") && l.contains("needs.select.outputs."))
        });
        out
    }

    /// What each target of the Makefile `text` makes first: its prerequisites, each target a
    /// `$(MAKE)` line of its recipe names, and each step it passes `scripts/check.sh`.
    fn makes_first(text: &str) -> BTreeMap<String, BTreeSet<String>> {
        let (_, targets) = makefile_blocks(text).unwrap();
        targets
            .iter()
            .map(|(name, lines)| {
                let mut deps = BTreeSet::new();
                for line in lines {
                    if let Some(recipe) = line.strip_prefix('\t') {
                        if let Some((_, steps)) = recipe.split_once("scripts/check.sh ") {
                            let steps = steps.split(" -- ").next().unwrap_or_default();
                            deps.extend(steps.split_whitespace().map(str::to_owned));
                        }
                        for (at, _) in recipe.match_indices("$(MAKE)") {
                            let rest = recipe.get(at + "$(MAKE)".len()..).unwrap_or_default();
                            let words = rest.split([';', '&', '|']).next();
                            deps.extend(
                                words
                                    .unwrap_or_default()
                                    .split_whitespace()
                                    .filter(|w| !w.starts_with('-') && !w.contains('='))
                                    .map(str::to_owned),
                            );
                        }
                    } else if !line.starts_with(".PHONY") {
                        let after = line.split_once(':').map_or("", |(_, rest)| rest);
                        let after = after.split_once("##").map_or(after, |(deps, _)| deps);
                        let after = after.split_once(';').map_or(after, |(deps, _)| deps);
                        deps.extend(after.split_whitespace().map(str::to_owned));
                    }
                }
                (name.clone(), deps)
            })
            .collect()
    }

    /// Every target `roots` make, themselves among them, by `makes`.
    fn reached(
        roots: &BTreeSet<String>,
        makes: &BTreeMap<String, BTreeSet<String>>,
    ) -> BTreeSet<String> {
        let mut found = roots.clone();
        let mut queue: Vec<String> = roots.iter().cloned().collect();
        while let Some(next) = queue.pop() {
            for dep in makes.get(&next).into_iter().flatten() {
                if found.insert(dep.clone()) {
                    queue.push(dep.clone());
                }
            }
        }
        found
    }

    /// Whether `word`, given by `made`, is a target worked out as the program runs, which the
    /// scan can't read.
    fn worked_out(word: &str) -> bool {
        word.strip_prefix('?')
            .is_some_and(|w| w.starts_with(['$', '{', '<']))
    }

    /// This crate's unit tests, the ones here among them, as `READERS` and `WEB_READ_BY` name them.
    const HERE: &str = "bazhen-xtask::bin/bazhen-xtask";

    /// The tracked files the tests here read for the targets they make and the scripts they name.
    /// Of the web's, only those whose change runs these tests: what they found in another would
    /// show on main alone. A page makes no target, and its config, which imports scripts, is read.
    fn scanned() -> Vec<String> {
        let mut files = tracked(&["."]);
        files.retain(|file| {
            !in_web(file)
                || WEB_READ_BY
                    .iter()
                    .any(|(read, by)| *by == HERE && file.starts_with(read))
        });
        files
    }

    #[test]
    fn scans_of_the_web_only_the_files_whose_change_runs_the_scan() {
        let files = scanned();
        let unrun: Vec<&String> = files
            .iter()
            .filter(|file| in_web(file))
            .filter(|file| match on_pr(&[file.as_str()]).rust {
                Rust::Only(run) => !run.contains(HERE),
                Rust::All => false,
            })
            .collect();
        assert!(unrun.is_empty(), "{unrun:#?}");
        // Controls: the web's one file that imports scripts, and files beside the web's.
        for file in [
            "apps/web/vite.config.ts",
            "scripts/check.sh",
            "crates/bazhen-test-real/src/args.rs",
        ] {
            assert!(files.iter().any(|f| f == file), "{file} isn't read");
        }
    }

    /// The files the scan passes over, as text other code checks, which start no process: each
    /// Rust file here names no `Command`, which the test checks, and a `.toml` is data.
    const MAKE_AS_TEXT: [&str; 6] = [
        "crates/bazhen-standards/src/configs.rs",
        "crates/bazhen-standards/src/decoders_cases.toml",
        "crates/bazhen-standards/src/make.rs",
        "crates/bazhen-standards/src/names.rs",
        "crates/bazhen-standards/src/signalling_closure_cases.toml",
        "crates/bazhen-standards/src/workflows.rs",
    ];

    /// The files where the scan reads `make` before a word worked out as the program runs, each
    /// with why that makes no target the scan misses.
    const MAKE_UNREAD: [(&str, &str); 7] = [
        (
            "crates/bazhen-daemon/src/run.rs",
            "says it can't make a directory",
        ),
        (
            "crates/bazhen-holder-proto/examples/emit_fixtures.rs",
            "calls a closure named make",
        ),
        (
            "crates/bazhen-xtask/src/affected.rs",
            "says a gated job may make a target",
        ),
        (
            "crates/bazhen-xtask/src/cli.rs",
            "stubs make in a shell to test a step",
        ),
        (
            "scripts/check.sh",
            "makes the steps a Makefile line passes it, which `makes_first` reads from that line",
        ),
        ("scripts/xtask.sh", "says it can't make a link or a lock"),
        ("tests/e2e/gallery.spec.ts", "names what the stories make"),
    ];

    /// The files that make a target they work out as they run, from the targets they quote outside
    /// their tests, each with why.
    const MAKE_QUOTED: [(&str, &str); 1] = [(
        "crates/bazhen-test-real/src/args.rs",
        "makes each suite's target, which it quotes",
    )];

    /// Every target of the Makefile `text` that a gated job could make: those its steps name,
    /// those any file of `scanned` names to make, and what each of them makes in turn. A file in
    /// `MAKE_QUOTED` counts as making each target it quotes outside its tests; one that makes a target it works out
    /// and is in neither that nor `MAKE_UNREAD` fails the test. A script `SCRIPTS` places for the
    /// check job alone is passed over, as `places_each_script_by_what_reads_it` holds no gated job
    /// runs one.
    fn gated_reach(text: &str) -> BTreeSet<String> {
        let root = root();
        let makes = makes_first(text);
        let ci = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let mut roots = BTreeSet::new();
        for (job, lines) in gated_jobs(&ci) {
            let steps = lines.iter().filter(|line| {
                let bare = line.trim_start().trim_start_matches("- ");
                !commented(line) && !bare.starts_with("name:")
            });
            for target in steps.flat_map(|line| made(line)) {
                assert!(
                    makes.contains_key(&target),
                    "job {job} makes {target}, which no target of the Makefile is"
                );
                roots.insert(target);
            }
        }
        for file in scanned() {
            let skipped = file == "Makefile"
                || MAKE_AS_TEXT.contains(&file.as_str())
                || script(&file) == Some(CHECK)
                || extension(&file) == "md"
                || file.starts_with("docs/")
                || file.starts_with(".github/workflows/");
            let Ok(text) = fs::read_to_string(root.join(&file)) else {
                continue;
            };
            if skipped {
                if extension(&file) == "rs" && MAKE_AS_TEXT.contains(&file.as_str()) {
                    assert!(!text.contains("Command"), "{file} may start a process");
                }
                continue;
            }
            let named: Vec<String> = text
                .lines()
                .filter(|line| !commented(line))
                .flat_map(made)
                .collect();
            let quoted = MAKE_QUOTED.iter().any(|(path, _)| *path == file);
            if named.iter().any(|word| worked_out(word)) {
                assert!(
                    quoted || MAKE_UNREAD.iter().any(|(path, _)| *path == file),
                    "{file} makes a target it works out, which neither MAKE_UNREAD nor \
                     MAKE_QUOTED lists"
                );
            }
            if quoted {
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                roots.extend(
                    makes
                        .keys()
                        .filter(|target| {
                            ['"', '\'', '`']
                                .iter()
                                .any(|q| code.contains(&format!("{q}{target}{q}")))
                        })
                        .cloned(),
                );
            }
            roots.extend(named.into_iter().filter(|target| {
                let said = MAKE_SAID
                    .iter()
                    .any(|(at, t, _)| *at == file && t == target);
                makes.contains_key(target) && !said
            }));
        }
        reached(&roots, &makes)
    }

    #[test]
    fn holds_each_check_only_target_out_of_every_gated_job() {
        let makefile = fs::read_to_string(root().join("Makefile")).unwrap();
        let targets = makes_first(&makefile);
        let gated = gated_reach(&makefile);
        // Only ci.yml's gated steps make these, so a scan that read none of them fails.
        assert!(gated.contains("check-mutants-holder") && gated.contains("fuzz-build"));
        for target in CHECK_ONLY_TARGETS {
            assert!(
                targets.contains_key(target),
                "{target} is no target of the Makefile"
            );
            assert!(!gated.contains(target), "a gated job may make {target}");
        }
    }

    /// `(crate, script, why)`: a crate whose source names a script `SCRIPTS` places for less than
    /// the crate's tests, each with why its tests don't run or read it.
    const NAMED_NOT_READ: [(&str, &str, &str); 4] = [
        (
            "bazhen-falsify",
            "scripts/engine-snapshot.medium.test.ts",
            "its census lists it among the tests that run binaries, and runs for every \
             TypeScript file, as `READERS` says",
        ),
        (
            "bazhen-standards",
            "scripts/check-standards.test.ts",
            "its names rule passes over it in the tree the standards check reads",
        ),
        (
            "bazhen-standards",
            "scripts/check-standards.ts",
            "its names rule passes over it in the tree the standards check reads",
        ),
        (
            "bazhen-standards",
            "scripts/check.sh",
            "it holds the Makefile's check line to run it, and its tests name it in trees of \
             their own",
        ),
    ];

    /// `(file, target, why)`: a file that names a target to make in what it tells a person, which
    /// runs nothing.
    const MAKE_SAID: [(&str, &str, &str); 1] = [(
        "scripts/lint-plugin.ts",
        "icons",
        "tells a person to add an icon with it",
    )];

    /// Whether `text`, of the file at `from`, names the script at `path`: by its path, or by the
    /// path an import from a sibling under `scripts/` gives it.
    fn names_script(text: &str, from: &str, path: &str) -> bool {
        if text.contains(path) {
            return true;
        }
        let Some(name) = path
            .strip_prefix("scripts/")
            .filter(|_| from.starts_with("scripts/"))
        else {
            return false;
        };
        let stem = name.strip_suffix(".ts").unwrap_or(name);
        [name, stem].iter().any(|n| {
            ['"', '\'']
                .iter()
                .any(|q| text.contains(&format!("{q}./{n}{q}")))
        })
    }

    /// What reads the file at `file` when it names a script.
    enum ScriptReader {
        /// People, other workflows than the one `select` gates, `check`'s standards or its tools.
        Unread,
        /// Something `Reach` can't say.
        Unknown,
        /// The tests of these crates, and e2e if it is true.
        By(Vec<String>, bool),
    }

    fn script_reader(file: &str) -> ScriptReader {
        // Prose, CI, the standards' lists and the root's configs are read by people, by other
        // workflows than the one `select` gates, by `check`'s standards, or by its tools; the
        // Makefile's recipes are held by `run_by_gated_jobs`.
        let unread = extension(file) == "md"
            || [".agents/", ".github/", "docs/", "site/", "standards/"]
                .iter()
                .any(|dir| file.starts_with(dir))
            || !file.contains('/');
        // This file's tables and guards read every script, as xtask's reader in `READERS` says.
        // The web client's config is read by vite, which `make dev` and e2e run, and `Reach` can't
        // say api: a script it names runs everything.
        if unread {
            ScriptReader::Unread
        } else if file == "crates/bazhen-xtask/src/affected.rs" {
            ScriptReader::By(Vec::new(), false)
        } else if let Some(rest) = file.strip_prefix("crates/") {
            ScriptReader::By(
                vec![rest.split('/').next().unwrap_or_default().to_owned()],
                false,
            )
        } else if file.starts_with("apps/") {
            ScriptReader::Unknown
        } else if file.starts_with("tests/e2e/") {
            ScriptReader::By(Vec::new(), true)
        } else if let Some(reach) = script(file) {
            ScriptReader::By(
                reach.crates.iter().map(|k| (*k).to_owned()).collect(),
                reach.e2e,
            )
        } else {
            ScriptReader::Unknown
        }
    }

    /// Each script of `placed` the file at `file`, of `text`, names that what reads the file
    /// doesn't reach: a crate's tests, the e2e suite, or a script that imports it, which reaches
    /// what reads that script.
    fn misread(file: &str, text: &str, placed: &[(&String, Reach)]) -> Vec<String> {
        let text: String = text
            .lines()
            .filter(|line| !commented(line))
            .collect::<Vec<_>>()
            .join("\n");
        let reader = script_reader(file);
        let mut wrong = Vec::new();
        for (path, reach) in placed {
            let folder = SCRIPTS
                .iter()
                .map(|(at, _)| *at)
                .find(|at| at.ends_with('/') && path.starts_with(at))
                .map(|at| at.trim_end_matches('/'));
            let by_folder = folder.is_some_and(|folder| {
                ['"', '\'', '`', '/']
                    .iter()
                    .any(|q| text.contains(&format!("{folder}{q}")))
            });
            if path.as_str() == file || !(by_folder || names_script(&text, file, path)) {
                continue;
            }
            match &reader {
                ScriptReader::Unread => {}
                ScriptReader::Unknown => {
                    wrong.push(format!(
                        "{file} names {path}, and SCRIPTS can't say what runs it"
                    ));
                }
                ScriptReader::By(crates, e2e) => {
                    for krate in crates {
                        let excused = NAMED_NOT_READ
                            .iter()
                            .any(|(k, p, _)| k == krate && p == path);
                        if !reach.crates.contains(&krate.as_str()) && !excused {
                            wrong.push(format!("{file} names {path}, which {krate} doesn't reach"));
                        }
                    }
                    if *e2e && !reach.e2e {
                        wrong.push(format!("{file} names {path}, which e2e doesn't reach"));
                    }
                }
            }
        }
        wrong
    }

    /// Each script of `placed` a gated job runs, from its steps, an action's or a target's.
    fn run_by_gated_jobs(files: &[String], placed: &[(&String, Reach)]) -> Vec<String> {
        let root = root();
        let makefile = fs::read_to_string(root.join("Makefile")).unwrap();
        let gated = gated_reach(&makefile);
        let (_, targets) = makefile_blocks(&makefile).unwrap();
        let ci = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        // The actions run in gated jobs as their steps do.
        let actions = files
            .iter()
            .filter(|f| f.starts_with(".github/actions/"))
            .map(|file| {
                let text = fs::read_to_string(root.join(file)).unwrap_or_default();
                (
                    format!("action {file}"),
                    text.lines().map(str::to_owned).collect::<Vec<_>>(),
                )
            });
        let runs = gated_jobs(&ci)
            .into_iter()
            .map(|(job, lines)| (format!("job {job}"), lines))
            .chain(actions)
            .chain(
                targets
                    .into_iter()
                    .filter(|(target, _)| gated.contains(target))
                    .map(|(target, lines)| (format!("target {target}"), lines)),
            );
        let mut wrong = Vec::new();
        for (by, lines) in runs {
            for line in lines.iter().filter(|line| !commented(line)) {
                for (path, reach) in placed {
                    if line.contains(path.as_str()) {
                        wrong.push(format!("{by} runs {path} ({reach:?})"));
                    }
                }
            }
        }
        wrong
    }

    #[test]
    fn places_each_script_by_what_reads_it() {
        let root = root();
        let files = tracked(&["."]);
        let scripts: Vec<&String> = files.iter().filter(|f| f.starts_with("scripts/")).collect();
        let mut wrong = Vec::new();
        let entries: Vec<&str> = SCRIPTS.iter().map(|(at, _)| *at).collect();
        assert!(entries.is_sorted(), "SCRIPTS is out of order");
        for at in entries {
            let held = scripts
                .iter()
                .any(|f| *f == at || (at.ends_with('/') && f.starts_with(at)));
            if !held || in_web(at) {
                wrong.push(format!("{at} is no script SCRIPTS can place"));
            }
        }
        let placed: Vec<(&String, Reach)> = scripts
            .iter()
            .filter(|f| !in_web(f))
            .filter_map(|f| script(f).map(|reach| (*f, reach)))
            .collect();
        for file in scanned() {
            let Ok(text) = fs::read_to_string(root.join(&file)) else {
                continue;
            };
            wrong.extend(misread(&file, &text, &placed));
        }
        wrong.extend(run_by_gated_jobs(&files, &placed));
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
