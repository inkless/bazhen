//! Which of CI's test jobs a pull request's change can affect: `cargo xtask affected`. Any event
//! but a pull request, and any change it can't place, runs everything; so does a change to what
//! every job builds or runs with (the lockfiles, the toolchain, CI, the Makefile, scripts, the
//! standards, xtask, the fuzz crates) or to a member's manifest, as cargo unifies the features
//! of a dependency members share. A change only to crates runs the Rust tests of each crate
//! that can see it: every crate whose build changes with it, through a cargo dependency or a
//! binary its code runs (`RUNS`), and every crate whose tests use one of those, through a
//! dev-dependency or a binary they run (`TESTED_WITH`); with the tests that read every file of
//! the repository (`READERS`). api and e2e run when a crate they build changed. A change to
//! the web client or the design runs e2e, and of Rust only the tests that read it: `READERS`,
//! and those `WEB_READ_BY` names. api runs too when it changes what `make dev` starts;
//! the gallery job, which draws the client's stories, runs for a change to the client or the design.
//! A crate's fuzz crate is built when a member its manifest names by path is one whose build
//! changes.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::cli::Exit;
use crate::gate::{Env, Host};

/// Files whose change runs everything: each is read by every build, or by CI itself.
const FULL_FILES: [&str; 11] = [
    "Cargo.lock",
    "Cargo.toml",
    "rust-toolchain.toml",
    "clippy.toml",
    "deny.toml",
    "Makefile",
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    ".nvmrc",
    ".npmrc",
];

/// Folders whose change runs everything. xtask is a crate, but it builds and runs every gate.
const FULL_DIRS: [&str; 6] = [
    ".cargo/",
    ".config/",
    ".github/",
    "scripts/",
    "standards/",
    "crates/bazhen-xtask/",
];

/// Prose: no build, server or browser reads it, but the readers in `READERS` may. The agents'
/// skills are read by agents and by the standards gate, which `check` runs on every change.
const DOCS_DIRS: [&str; 3] = ["docs/", "site/", ".agents/skills/"];

/// The web client, the design, and the scripts `make tokens` writes the client's tokens from the
/// design with, by the prefixes of their paths: no crate builds on, embeds or lists them, so of
/// Rust only the readers that read them, and those `WEB_READ_BY` names, run for them. e2e drives
/// the client. Kept so by `names_every_crate_source_that_reads_the_web_client_or_the_design`.
const WEB_PATHS: [&str; 5] = [
    "apps/web/",
    "design/",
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
    // `finds_every_module_vites_config_imports_of_the_client_under_src_dev`, below.
    ("apps/web/vite.config.ts", "bazhen-xtask::bin/bazhen-xtask"),
    ("apps/web/src/dev/", "bazhen-xtask::bin/bazhen-xtask"),
];

/// Whether `path` is of what `make dev`, which `make test-api` runs, starts vite with: its
/// config, the modules the config imports (`src/dev/`), its package and the rest outside `src/`.
fn starts_dev_server(path: &str) -> bool {
    path.strip_prefix("apps/web/")
        .is_some_and(|rest| !rest.starts_with("src/") || rest.starts_with("src/dev/"))
}

/// A test binary that reads files across the repository, outside its crate's folder.
pub(crate) struct Reader {
    /// `<crate>::<binary>`: the test binary of `crates/<crate>/tests/<binary>.rs`, which lists
    /// the repository's files.
    pub(crate) binary: &'static str,
    /// Whether a change to the path can change what it finds.
    pub(crate) reads: fn(&str) -> bool,
}

pub(crate) const READERS: [Reader; 3] = [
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
    // Every crate's Rust source, for what the tables here say the crates read and run: the
    // guards that hold them so are this crate's unit tests, which a test binary can't reach.
    Reader {
        binary: "bazhen-xtask::bin/bazhen-xtask",
        reads: |path| path.starts_with("crates/") && extension(path) == "rs",
    },
];

/// Sources that list the repository's files but that no test runs over this repository, each
/// with why. Kept, with `READERS`, to every source that runs `git ls-files`.
#[cfg(test)]
const NOT_READERS: [(&str, &str); 4] = [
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
];

/// What `make test-api` builds and runs the tests of.
const API_ROOTS: [&str; 4] = [
    "bazhen-daemon-bin",
    "bazhen",
    "bazhen-holder",
    "bazhen-hook",
];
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
pub(crate) const RUNS: [(&str, &str); 33] = [
    ("bazhen", "bazhen-daemon-bin"),
    ("bazhen-daemon", "bazhen"),
    ("bazhen-daemon", "bazhen-capped"),
    ("bazhen-daemon", "bazhen-hook"),
    ("bazhen-harness", "bazhen-daemon-bin"),
    ("bazhen-harness", "bazhen-hook"),
    ("bazhen-peer", "bazhen-capped"),
    ("bazhen-peer", "bazhen-hook"),
    ("bazhen-runtime-holder", "bazhen-daemon-bin"),
    ("bazhen-soak", "bazhen-daemon-bin"),
    ("bazhen-soak", "bazhen-hook"),
    ("bazhen-standards", "bazhen"),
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
    ("bazhen-standards", "bazhen-test-signal"),
    ("bazhen-standards", "bazhen-tools"),
    ("bazhen-standards", "bazhen-work"),
    ("bazhen-standards", "bazhen-work-config"),
    ("bazhen-standards", "bazhen-xtask"),
    ("bazhen-test-real", "bazhen-xtask"),
    ("bazhen-tools", "bazhen"),
    ("bazhen-tools", "bazhen-holder-engine"),
    ("bazhen-xtask", "bazhen-protocol"),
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
const NOT_EDGES: [(&str, &str, &str); 18] = [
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
        "bazhen-xtask",
        "bazhen",
        "a package in cargo metadata fixtures",
    ),
    (
        "bazhen-xtask",
        "bazhen-daemon-bin",
        "a package in cargo metadata fixtures",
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
];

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
    fn line(&self) -> String {
        match self {
            Self::All => "all".to_owned(),
            Self::Only(items) if items.is_empty() => "none".to_owned(),
            Self::Only(items) => items.iter().cloned().collect::<Vec<_>>().join(","),
        }
    }
}

/// What a change runs, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) rust: Rust,
    pub(crate) api: bool,
    pub(crate) e2e: bool,
    /// Whether the gallery job, which draws the client's stories, runs: for the client and the
    /// design, and for what runs everything.
    pub(crate) gallery: bool,
    /// Whether the Rust gates (clippy, cargo-deny, the schema, the holder's mutants and the
    /// namespace tests) run: only for what they read, a crate or what runs everything.
    pub(crate) gates: bool,
    /// The crates whose fuzz crate builds on a member the change rebuilds, named as members:
    /// a fuzz crate is a workspace of its own, which no other job builds.
    pub(crate) fuzz: Rust,
    pub(crate) why: String,
}

impl Selection {
    fn full(why: String) -> Self {
        Self {
            rust: Rust::All,
            api: true,
            e2e: true,
            gallery: true,
            gates: true,
            fuzz: Rust::All,
            why,
        }
    }

    /// The selection as the `name=value` lines a step writes to `$GITHUB_OUTPUT`.
    pub(crate) fn lines(&self) -> String {
        format!(
            "rust={}\napi={}\ne2e={}\ngallery={}\ngates={}\nfuzz={}\n",
            self.rust.line(),
            self.api,
            self.e2e,
            self.gallery,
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
    Crate(&'g str),
}

fn place<'g>(path: &str, graph: &'g Graph) -> Place<'g> {
    if path.starts_with("crates/") && path.contains("/fuzz/") {
        return Place::Everything("a fuzz crate");
    }
    if in_web(path) {
        return Place::Web;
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
/// or a binary it runs.
fn rebuilt(graph: &Graph, changed: &BTreeSet<&str>) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = changed.iter().map(|s| (*s).to_owned()).collect();
    loop {
        let more: Vec<String> = graph
            .iter()
            .filter(|(name, _)| !found.contains(*name))
            .filter(|(name, member)| {
                member.links.iter().any(|d| found.contains(d))
                    || RUNS.iter().any(|(a, b)| a == name && found.contains(*b))
            })
            .map(|(name, _)| name.clone())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// What a change of `changed` on an `event` runs.
pub(crate) fn select(event: &str, changed: &[String], graph: &Graph) -> Selection {
    if event != "pull_request" {
        return Selection::full(format!("everything runs on a {event}"));
    }
    let named = API_ROOTS
        .iter()
        .chain(&E2E_ROOTS)
        .chain(RUNS.iter().chain(&TESTED_WITH).flat_map(|(a, b)| [a, b]))
        .chain(READERS.iter().map(|r| &r.binary))
        .chain(WEB_READ_BY.iter().map(|(_, c)| c))
        .map(|name| name.split("::").next().unwrap_or(name))
        .find(|name| !graph.contains_key(*name));
    if let Some(name) = named {
        return Selection::full(format!(
            "{name} is named here but is no crate of the workspace"
        ));
    }
    let mut crates: BTreeSet<&str> = BTreeSet::new();
    let (mut web, mut dev_server) = (false, false);
    for path in changed {
        match place(path, graph) {
            Place::Everything(what) => {
                return Selection::full(format!("{path} is {what}"));
            }
            Place::Docs => {}
            Place::Web => {
                web = true;
                dev_server |= starts_dev_server(path);
            }
            Place::Crate(name) => {
                crates.insert(name);
            }
        }
    }
    let built = rebuilt(graph, &crates);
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
            .filter(|(read, _)| changed.iter().any(|p| p == read || p.starts_with(read)))
            .map(|(_, krate)| (*krate).to_owned()),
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
    let fuzz = graph
        .iter()
        .filter(|(_, m)| {
            m.fuzz
                .as_ref()
                .is_some_and(|links| links.iter().any(|l| built.contains(l)))
        })
        .map(|(name, _)| name.clone())
        .collect();
    let meets = |roots: &[&str]| roots.iter().any(|r| built.contains(*r));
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
        api: dev_server || meets(&API_ROOTS),
        e2e: web || meets(&E2E_ROOTS),
        gallery: web,
        gates: !crates.is_empty(),
        fuzz: Rust::Only(fuzz),
        why,
    }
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
        match changed(base, env, host).and_then(|changed| {
            let json = host
                .output(&METADATA, env)
                .map_err(|e| e.to_string())?
                .ok_or("cargo metadata failed")?;
            let mut graph = graph(&json)?;
            read_fuzz_crates(&json, &mut graph, env, host)?;
            Ok(select(event, &changed, &graph))
        }) {
            Ok(selection) => selection,
            Err(why) => {
                let _ = writeln!(err, "affected: {why}");
                return Exit::Failed;
            }
        }
    } else {
        select(event, &[], &Graph::new())
    };
    let _ = writeln!(err, "affected: {}", selection.why);
    let _ = write!(out, "{}", selection.lines());
    Exit::Done
}

/// The paths changed from the merge base of `base` and HEAD to HEAD, a rename as both its paths.
fn changed(base: &str, env: &Env, host: &mut impl Host) -> Result<Vec<String>, String> {
    let mut git = |argv: &[&str]| {
        host.output(argv, env)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{} failed", argv.join(" ")))
    };
    let merge_base = git(&["git", "merge-base", base, "HEAD"])?;
    let diff = git(&[
        "git",
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        merge_base.trim(),
        "HEAD",
    ])?;
    Ok(diff
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect())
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
            .chain(RUNS.iter().chain(&TESTED_WITH).flat_map(|(a, b)| [a, b]))
            .chain(READERS.iter().map(|r| &r.binary))
            .chain(WEB_READ_BY.iter().map(|(_, c)| c))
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
        select("pull_request", &paths, &graph_of_names())
    }

    fn only(items: &[&str]) -> Rust {
        Rust::Only(items.iter().map(|i| (*i).to_owned()).collect())
    }

    #[test]
    fn runs_everything_on_any_event_but_a_pull_request() {
        for event in ["push", "merge_group", "workflow_dispatch", "schedule"] {
            let paths = ["docs/a.md".to_owned()];
            assert_eq!(
                select(event, &paths, &graph_of_names()).rust,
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
            ("apps/notify-mac/a.swift", "design/a.svg"),
            ("packages/protocol/src/a.ts", "docs/a.md"),
            ("tests/e2e/a.spec.ts", "docs/a.md"),
            ("docs/a.ts", "docs/a.md"),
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
                &["bazhen-xtask::pins"],
                &["docs/tokens.json", "docs/a.md"],
            ),
            (
                &[
                    "apps/web/src/ui/tokens.generated.css",
                    "apps/web/src/ui/tokens.generated.json",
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
    fn runs_the_tests_that_read_a_web_file_and_api_for_what_make_dev_starts_vite_with() {
        let config = on_pr(&["apps/web/vite.config.ts"]);
        assert_eq!(
            (config.rust, config.api),
            (
                only(&[
                    "bazhen-daemon",
                    "bazhen-falsify::census",
                    "bazhen-xtask::bin/bazhen-xtask",
                ]),
                true
            )
        );
        let page = on_pr(&["apps/web/index.html"]);
        assert_eq!((page.rust, page.api), (only(&["bazhen-daemon"]), true));
        let dev = on_pr(&["apps/web/src/dev/loopback.ts"]);
        assert_eq!(
            (dev.rust, dev.api),
            (
                only(&["bazhen-falsify::census", "bazhen-xtask::bin/bazhen-xtask"]),
                true
            )
        );
        assert!(on_pr(&["apps/web/package.json"]).api);
        // Controls: the client's own source, and a file of the same name elsewhere in it.
        for path in ["apps/web/src/loopback.ts", "apps/web/src/vite.config.ts"] {
            let selection = on_pr(&[path]);
            assert_eq!(
                (selection.rust, selection.api),
                (only(&["bazhen-falsify::census"]), false),
                "{path}"
            );
        }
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
            "apps/web/src/ui/Button.tsx",
            "design/a.svg",
            "scripts/tokens.ts",
        ] {
            assert!(on_pr(&[path]).gallery, "{path}");
        }
        for path in [
            "tests/real/Dockerfile",
            "tests/e2e/gallery.config.ts",
            "Makefile",
        ] {
            assert!(on_pr(&[path]).gallery, "{path}");
        }
        assert!(select("push", &[], &Graph::new()).gallery);
        // Control: what draws nothing of the client doesn't run it.
        for path in ["crates/bazhen-daemon/src/lib.rs", "docs/a.md"] {
            assert!(!on_pr(&[path]).gallery, "{path}");
        }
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
        let selection = select("pull_request", &paths, &graph);
        assert_eq!(selection.rust, Rust::All);
        assert!(
            selection.why.contains("bazhen-testkit"),
            "{}",
            selection.why
        );
    }

    #[test]
    fn writes_the_selection_as_output_lines() {
        assert_eq!(
            on_pr(&["crates/bazhen-leaf/src/lib.rs"]).lines(),
            "rust=bazhen-leaf,bazhen-leaf-tester,bazhen-leaf-user,bazhen-xtask::bin/bazhen-xtask,\
             bazhen-xtask::pins\n\
             api=false\ne2e=false\ngallery=false\ngates=true\n\
             fuzz=bazhen-hook,bazhen-leaf,bazhen-leaf-user\n"
        );
        assert_eq!(
            on_pr(&["Makefile"]).lines(),
            "rust=all\napi=true\ne2e=true\ngallery=true\ngates=true\nfuzz=all\n"
        );
        let none = Selection {
            rust: only(&[]),
            api: false,
            e2e: false,
            gallery: false,
            gates: false,
            fuzz: only(&[]),
            why: String::new(),
        };
        assert_eq!(
            none.lines(),
            "rust=none\napi=false\ne2e=false\ngallery=false\ngates=false\nfuzz=none\n"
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
                ["rust", "api", "e2e", "gallery", "gates", "fuzz"],
                "{paths:?}"
            );
        }
        let pushed = select("push", &[], &Graph::new()).lines();
        assert_eq!(
            pushed,
            "rust=all\napi=true\ne2e=true\ngallery=true\ngates=true\nfuzz=all\n"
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
        assert_eq!(select("push", &[], &Graph::new()).fuzz, Rust::All);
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

    /// Whether a relative `spec` stays where it starts, with no `..` segment.
    fn stays_below(spec: &str) -> bool {
        spec.starts_with("./") && !spec.split('/').any(|segment| segment == "..")
    }

    /// Whether the config's relative `spec` is a module of `src/dev/`, which runs api.
    fn under_dev(spec: &str) -> bool {
        stays_below(spec)
            && spec.strip_prefix("./").is_some_and(|rest| {
                rest.starts_with("src/dev/") && starts_dev_server(&format!("apps/web/{rest}"))
            })
    }

    // `starts_dev_server` takes the config's own modules for `src/dev/`'s: a relative import of
    // the config's elsewhere in `src/` would start vite with a module whose change runs no api.
    #[test]
    fn finds_every_module_vites_config_imports_of_the_client_under_src_dev() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let config = fs::read_to_string(root.join("apps/web/vite.config.ts")).unwrap();
        let relative: Vec<&str> = specifiers(&config)
            .into_iter()
            .filter(|s| s.starts_with('.'))
            .collect();
        assert_ne!(relative, [] as [&str; 0]);
        assert_eq!(file_reads(&config), [] as [&str; 0], "vite.config.ts");
        for spec in relative {
            assert!(under_dev(spec), "vite.config.ts imports {spec}");
        }
        for dev in fs::read_dir(root.join("apps/web/src/dev")).unwrap() {
            let path = dev.unwrap().path();
            let text = fs::read_to_string(&path).unwrap();
            for spec in specifiers(&text).into_iter().filter(|s| s.starts_with('.')) {
                assert!(stays_below(spec), "{} imports {spec}", path.display());
            }
            assert_eq!(file_reads(&text), [] as [&str; 0], "{}", path.display());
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
        // Controls: each way an import could leave src/dev/, and one that stays.
        assert!(under_dev("./src/dev/loopback.ts"));
        for spec in [
            "./src/app.tsx",
            "../web/src/dev/loopback.ts",
            "./src/dev/../App.tsx",
            "./src/dev/x/../../App.tsx",
        ] {
            assert!(!under_dev(spec), "{spec}");
        }
        let text = "import a from '../a';\nexport * from \"./../b\";\nconst c = import(\"../c\");\n\
                    import `../d`;\nconst e = require( '../e' );\nimport { f } from \"./f.ts\";\n";
        assert_eq!(
            specifiers(text),
            ["../a", "./../b", "./f.ts", "../c", "../d", "../e"]
        );
        let leaving: Vec<&str> = specifiers(text)
            .into_iter()
            .filter(|s| !stays_below(s))
            .collect();
        assert_eq!(leaving, ["../a", "./../b", "../c", "../d", "../e"]);
    }

    /// Where a crate's source may name `apps/web`, `design/` or `"apps"`: `(file, what the line
    /// holds, why)`. Each reads nothing of `WEB_PATHS` that `WEB_READ_BY` doesn't name.
    const WEB_MENTIONS: [(&str, &str, &str); 28] = [
        (
            "crates/bazhen-holder-proto/src/terminal_colours.rs",
            "// Generated by `make tokens` from design/tokens/terminal/",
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
            "crates/bazhen-daemon/src/notifier.rs",
            "dir.join(\"open/apps\")",
            "a checkout its tests make in a temp dir, for the notifier",
        ),
        (
            "crates/bazhen-falsify/src/changes.rs",
            "\"apps/web/src/b/c.tsx\"",
            "a fixture's path",
        ),
        (
            "crates/bazhen-falsify/tests/census.rs",
            "apps/web/src/terminal/takeover.test.ts",
            "census reads every TypeScript file: one of READERS",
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
            "crates/bazhen-tools/src/bin/build-notify/main.rs",
            "join(\"apps\").join(\"notify-mac\")",
            "the notifier app, which runs everything",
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

    /// Includes that leave their crate: `(file, included, why)`.
    const INCLUDES_OUT: [(&str, &str, &str); 3] = [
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
            let named = ["apps/web", "design/"].iter().any(|dir| {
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
            !INCLUDES_OUT
                .iter()
                .any(|(f, inc, _)| *f == file && inc == i)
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
        let daemon = select("pull_request", &changed, &graph);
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
        );
        let Rust::Only(rust) = &cli.rust else {
            panic!("narrows: {}", cli.why);
        };
        assert!(rust.contains("bazhen-daemon") && cli.api, "{rust:?}");
        let docs = select("pull_request", &["docs/a.md".to_owned()], &graph);
        assert_eq!(docs.rust, only(&["bazhen-xtask::pins"]));
        let manifest = ["crates/bazhen-daemon/Cargo.toml".to_owned()];
        assert_eq!(select("pull_request", &manifest, &graph).rust, Rust::All);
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
                "rust=all\napi=true\ne2e=true\ngallery=true\ngates=true\nfuzz=all\n"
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
                "rust=all\napi=true\ne2e=true\ngallery=true\ngates=true\nfuzz=all\n"
            )
        );
        assert_eq!(host.1, Vec::<String>::new());
    }
}
