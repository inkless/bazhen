//! The repository's tests that run a binary: every file that names one in the repository's
//! `target/`, and what it names, as falsify finds them; it builds the base's of those for a test
//! that reaches one. A file that spells a path into `target/` any other way fails here, rather
//! than leave a branch's test running the branch's own binary. Only TypeScript is read: a rail
//! (crates/bazhen-tools) that runs `target/release` binaries isn't followed, so a test that runs
//! one through `scripts/xtask.sh` needs a control.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bazhen_falsify::binaries::binaries_of;
use bazhen_falsify::calls::Reader as _;
use bazhen_falsify::served::{ANSWER_WAIT, Served};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const RUNS_BINARIES: [(&str, &[&str]); 6] = [
    (
        "scripts/engine-snapshot.medium.test.ts",
        &["release/bazhen-holder-replay"],
    ),
    ("scripts/soak.ts", &["release/bazhen-soak"]),
    (
        "tests/api/daemon.ts",
        &[
            "release-holder/bazhen-holder",
            "release/bazhen",
            "release/bazhen-daemon",
            "release/bazhen-hook",
        ],
    ),
    ("tests/api/dev.ts", &["release/bazhen-daemon"]),
    ("tests/e2e/playwright.config.ts", &["release/bazhen-daemon"]),
    ("tests/e2e/support/testkit.ts", &["release/bazhen-testkit"]),
];

/// Files whose paths into a target/ are data, not binaries they run: the corpus the gate writes
/// into its test's scratch repository, the corpus the generated zod is judged on, and the text of
/// scripts/xtask.sh that the standards check pins; the patterns falsify reads paths into
/// `target/` with; and those that name a `target` in a comment's prose or a test's fixture.
const MENTIONS_TARGET: [&str; 6] = [
    "apps/web/src/terminal/takeover.test.ts",
    "packages/host-guard/src/signal.ts",
    "packages/protocol/src/gen-protocol.medium.test.ts",
    "scripts/check-standards.ts",
    "scripts/falsify-read.ts",
    "scripts/xtask-gate.medium.test.ts",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn git_files(patterns: &[&str]) -> Result<Vec<String>> {
    let out = Command::new("git")
        .args(["ls-files", "-z", "--"])
        .args(patterns)
        .current_dir(root())
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into());
    }
    Ok(String::from_utf8(out.stdout)?
        .split('\0')
        .filter(|path| !path.is_empty() && root().join(path).exists())
        .map(str::to_owned)
        .collect())
}

/// The repository's TypeScript files, and their text.
fn files() -> Result<BTreeMap<String, String>> {
    git_files(&["*.ts", "*.tsx", "*.mts", "*.cts"])?
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(root().join(&path))?;
            Ok((path, text))
        })
        .collect()
}

/// The reader falsify reads files with.
fn reader() -> Result<Served> {
    let mut serve = Command::new("node");
    serve
        .arg(root().join("scripts/falsify-serve.ts"))
        .arg("--serve")
        .current_dir(root());
    Ok(Served::start(serve, ANSWER_WAIT)?)
}

/// The binaries a file names.
fn named(reader: &Served, path: &str, text: &str) -> Result<Vec<String>> {
    let mut named = reader.refs(path, text)?.binaries;
    named.sort();
    Ok(named)
}

const QUOTES: [char; 3] = ['"', '\'', '`'];

/// Whether `text` spells a path into `target/`, however a helper spells it: a quoted `target`, or
/// a string with `target` as a path segment that more path follows or a relative or interpolated
/// root precedes. An absolute path ending at `target`, as a `CARGO_TARGET_DIR`, isn't the
/// repository's. Comments and property names count too: a file that names a `target` as data is
/// listed above, so a helper falsify has never seen fails loud here.
fn mentions_target(text: &str) -> bool {
    text.match_indices("target").any(|(at, word)| {
        let before: Vec<char> = text
            .get(..at)
            .unwrap_or_default()
            .chars()
            .rev()
            .take(2)
            .collect();
        let after = text
            .get(at + word.len()..)
            .and_then(|rest| rest.chars().next());
        let quoted_before = before.first().is_some_and(|c| QUOTES.contains(c));
        let quoted_after = after.is_some_and(|c| QUOTES.contains(&c));
        let bare = quoted_before && quoted_after;
        let followed = after == Some('/') && (quoted_before || before.first() == Some(&'/'));
        let rooted = before.first() == Some(&'/')
            && before.get(1).is_some_and(|c| *c == '.' || *c == '}')
            && quoted_after;
        bare || followed || rooted
    })
}

#[test]
fn name_each_binary_where_falsify_finds_it() -> Result<()> {
    let reader = reader()?;
    let mut naming = BTreeMap::new();
    for (path, text) in &files()? {
        let binaries = named(&reader, path, text)?;
        if !binaries.is_empty() {
            naming.insert(path.clone(), binaries);
        }
    }
    let expected: BTreeMap<String, Vec<String>> = RUNS_BINARIES
        .iter()
        .map(|(path, bins)| {
            (
                (*path).to_owned(),
                bins.iter().map(|b| (*b).to_owned()).collect(),
            )
        })
        .collect();
    assert_eq!(naming, expected);
    Ok(())
}

#[test]
fn reach_the_daemon_s_binaries_through_the_daemon_an_api_test_spawns() -> Result<()> {
    let files = files()?;
    let read = |path: &str| files.get(path).cloned();
    let reader = reader()?;
    let mut reached = binaries_of(
        "tests/api/lifecycle.test.ts",
        &read,
        &BTreeMap::new(),
        &reader,
    )?
    .reached;
    reached.sort();
    assert_eq!(
        reached,
        [
            "release-holder/bazhen-holder",
            "release/bazhen",
            "release/bazhen-daemon",
            "release/bazhen-hook",
        ]
    );
    Ok(())
}

#[test]
fn name_binaries_the_workspace_s_crates_declare() -> Result<()> {
    let reader = reader()?;
    let mut declared = Vec::new();
    for manifest in git_files(&["crates/*/Cargo.toml"])? {
        declared.extend(reader.manifest_names(&fs::read_to_string(root().join(manifest))?)?);
    }
    let undeclared: Vec<&str> = RUNS_BINARIES
        .iter()
        .flat_map(|(_, bins)| bins.iter())
        .filter_map(|b| b.split_once('/').map(|(_, name)| name))
        .filter(|name| !declared.iter().any(|d| d == name))
        .collect();
    assert_eq!(undeclared, Vec::<&str>::new());
    Ok(())
}

#[test]
fn reach_a_binary_however_a_test_s_helper_spells_its_path_or_fail_here() {
    let spellings = [
        r#"join(repo, "target", "release", name)"#,
        r#"join(repo, "target")"#,
        r#""target/" + profile"#,
        "`${root}/target/${profile}/bazhen`",
        "`target/${profile}/bazhen`",
        r#""./target""#,
        r#""../../target""#,
        "`${root}/target`",
        "resolve(root, `target`)",
        r#"new URL("target", root)"#,
        r#"join(dirname(fileURLToPath(new URL(".", import.meta.url))), "..", "target")"#,
        r#"join(a(b(c(d(e(f()))))), "target")"#,
        "join(\n  root,\n  \"target\",\n  profile,\n)",
        r#"[root, "target", profile].join("/")"#,
        r#""target" + sep"#,
        r#"sep + "target""#,
        r#"joinPath(root, "target")"#,
        r#"repoPath("target", "release", "bazhen")"#,
        r#"fromRoot("target")"#,
        r#"const rel = ["target", "release"];"#,
        r#"join(root, ")", "target")"#,
        r#"join(root, f(")"), "target")"#,
        r#"join(root, /\)/.source, "target")"#,
        "join(\n  root, // step 1)\n  \"target\",\n)",
        r#"[root, "]", "target"].join("/")"#,
        r#"process.env.CARGO_TARGET_DIR ?? "target""#,
        r#"process.env.CARGO_TARGET_DIR || "target""#,
        r#"const dir = "target";"#,
        r#"{ cwd: "target" }"#,
        r#"join(root, cond ? "target" : "out")"#,
        r#"[join(root, "target", "release", "bazhen")].includes(bin)"#,
        r#"const u = "http://x"; join(root, `target`)"#,
        r#"for (const d of ["target"]) rmSync(join(root, d));"#,
        r#"return ["target"];"#,
        r#"yield ["target"]"#,
        r#"await ["target"]"#,
        "/* x */ const p = join(root, `target`)",
        " * join(root, `target`)",
        r#"/* a */ const g = "src/**/*.ts"; join(root, `target`)"#,
        "const g = \"src/**/*.ts\";\nclass A {\n  *paths() { yield join(root, `target`) }\n}",
        "const g = \"src/**/*.ts\";\nconst n = 2\n  * join(root, `target`).length",
        "const s = `/*`;\n * join(root, `target`)",
        "/** doc */\n * join(root, `target`)",
        r#"export default ["target"];"#,
        "'/repo/target/release/bazhen-hook'",
        // A quoted `target` that isn't a path counts too: a file that has one is listed above.
        r#"Object.defineProperty(event, "target", { value: target })"#,
        r#"Reflect.get(event, "target")"#,
        r#"case "target":"#,
        r#"{ "target": node }"#,
        "/** Whether `target` has a getter. */",
        "// `target`, a pid or a negated pgid",
    ];
    let missed: Vec<&str> = spellings
        .into_iter()
        .filter(|s| !mentions_target(s))
        .collect();
    assert_eq!(missed, Vec::<&str>::new());
}

#[test]
fn read_no_unquoted_property_or_absolute_target_dir_as_a_path() {
    let spellings = [
        "event.target",
        "e.target/2",
        r#"CARGO_TARGET_DIR: "/tmp/target""#,
        "`/tmp/target`",
        r#""targets/x""#,
        r#""a-target""#,
    ];
    let read: Vec<&str> = spellings
        .into_iter()
        .filter(|s| mentions_target(s))
        .collect();
    assert_eq!(read, Vec::<&str>::new());
}

#[test]
fn mention_a_target_path_nowhere_else() -> Result<()> {
    let mentions: Vec<String> = files()?
        .into_iter()
        .filter(|(path, text)| {
            mentions_target(text) && !RUNS_BINARIES.iter().any(|(p, _)| p == path)
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(mentions, MENTIONS_TARGET);
    Ok(())
}
