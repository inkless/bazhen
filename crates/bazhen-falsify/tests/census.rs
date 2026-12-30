//! The repository's tests that run a binary: every file that names one in the repository's
//! `target/`, and what it names, as falsify finds them; it builds the base's of those for a test
//! that reaches one. Those that read the protocol's shadow likewise, for which it generates the
//! base's. A file that spells a path into `target/` any other way fails here, rather than leave a
//! branch's test running the branch's own binary, or reading a shadow that isn't there. Only TypeScript is read: a rail
//! (crates/bazhen-tools) that runs `target/release` binaries isn't followed, so a test that runs
//! one through `scripts/xtask.sh` needs a control.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bazhen_falsify::binaries::SHADOW;
use bazhen_falsify::calls::Reader as _;
use bazhen_falsify::changes::SHADOW_INPUTS;
use bazhen_falsify::served::{ANSWER_WAIT, Served};

type Result<T, E = Box<dyn Error>> = std::result::Result<T, E>;

const RUNS_BINARIES: [(&str, &[&str]); 5] = [
    (
        "scripts/engine-snapshot.medium.test.ts",
        &["release/bazhen-holder-replay"],
    ),
    (
        "tests/desktop/real.spec.ts",
        &[
            "release-holder/bazhen-holder",
            "release/bazhen",
            "release/bazhen-daemon",
            "release/bazhen-hook",
        ],
    ),
    ("tests/desktop/setup.spec.ts", &["release/bazhen"]),
    ("tests/e2e/daemon-process.ts", &["release/bazhen-daemon"]),
    ("tests/e2e/support/testkit.ts", &["release/bazhen-testkit"]),
];

/// The files that read the protocol's shadow by a URL into it.
const READS_SHADOW: [&str; 1] = ["packages/protocol/src/gen-protocol.medium.test.ts"];

/// Files whose paths into a target/ are data, not binaries they run or a shadow they read: the
/// folders the desktop app's files are packed from and into, the patterns falsify reads paths into
/// `target/` with, and those that name a `target` in a comment's prose or a test's fixture.
const MENTIONS_TARGET: [&str; 3] = [
    "scripts/desktop-files.ts",
    "scripts/falsify-read.ts",
    "tests/install/try.ts",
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
fn read_the_shadow_where_falsify_finds_it() -> Result<()> {
    let reader = reader()?;
    let mut reading = Vec::new();
    for (path, text) in &files()? {
        if reader
            .refs(path, text)?
            .urls
            .iter()
            .any(|u| u.starts_with(SHADOW))
        {
            reading.push(path.clone());
        }
    }
    assert_eq!(reading, READS_SHADOW);
    Ok(())
}

/// The `emit_schema` example's crate.
const SCHEMA_EXAMPLE_CRATE: &str = "bazhen-protocol";

/// The folder of each workspace crate the schema example is built from, as `crates/<name>/`: its
/// crate, and the workspace crates it depends on, its dev-dependencies too, which an example may
/// use, and theirs but for their dev-dependencies, as cargo's metadata names them.
fn schema_example_crates() -> Result<BTreeSet<String>> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(root())
        .output()?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into());
    }
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let top = root().canonicalize()?;
    let folder = |path: &Path| -> Option<String> {
        let rel = path.strip_prefix(&top).ok()?.to_str()?;
        Some(format!("{rel}/"))
    };
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("no packages")?;
    let mut by_folder: BTreeMap<String, &serde_json::Value> = BTreeMap::new();
    let mut start = None;
    for package in packages {
        let manifest = Path::new(
            package
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
                .ok_or("no manifest")?,
        );
        let dir = manifest
            .parent()
            .and_then(folder)
            .ok_or("a manifest outside the repository")?;
        if package.get("name").and_then(serde_json::Value::as_str) == Some(SCHEMA_EXAMPLE_CRATE) {
            start = Some(dir.clone());
        }
        by_folder.insert(dir, package);
    }
    let start = start.ok_or("no schema example crate")?;
    let mut found = BTreeSet::new();
    let mut queue = vec![(start, true)];
    while let Some((dir, is_start)) = queue.pop() {
        if !found.insert(dir.clone()) {
            continue;
        }
        let deps = by_folder
            .get(&dir)
            .and_then(|p| p.get("dependencies"))
            .and_then(serde_json::Value::as_array)
            .ok_or("a dependency the workspace doesn't list")?;
        for dep in deps {
            let dev = dep.get("kind").and_then(serde_json::Value::as_str) == Some("dev");
            if let Some(path) = dep.get("path").and_then(serde_json::Value::as_str)
                && (is_start || !dev)
            {
                queue.push((folder(Path::new(path)).ok_or("a path outside")?, false));
            }
        }
    }
    Ok(found)
}

#[test]
fn list_each_crate_the_shadow_is_generated_from_as_its_input() -> Result<()> {
    let listed: BTreeSet<String> = SHADOW_INPUTS
        .iter()
        .filter(|i| i.starts_with("crates/") && i.matches('/').count() == 2)
        .map(|i| (*i).to_owned())
        .collect();
    assert_eq!(schema_example_crates()?, listed);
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
            mentions_target(text)
                && !RUNS_BINARIES.iter().any(|(p, _)| p == path)
                && !READS_SHADOW.contains(&path.as_str())
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(mentions, MENTIONS_TARGET);
    Ok(())
}
