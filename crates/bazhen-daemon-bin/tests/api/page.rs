//! The release daemon that carries its page, with no checkout around it: it runs from a folder that
//! holds the programs and nothing else, once the person's own and once root's, which
//! tests/page/owned-by-root.sh makes. What it serves is held against the web build in this checkout,
//! which its page was packed from. `make test-real ARGS=page` builds both.

mod install;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use bazhen_protocol::daemon::HealthResponse;

use crate::support::{Daemon, Reply, Res};

/// The headers of every answer of the page's.
const ALWAYS: [(&str, &str); 3] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
    ("content-security-policy", "frame-ancestors 'none'"),
];

/// The web build of this checkout, and beside it as `dist.pack` the same in one file, which
/// `make build-daemon-packed` checked and built the daemon with.
fn dist() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web/dist")
}

/// Each file of the web build, by its path from the build's root.
fn built() -> Res<BTreeMap<String, Vec<u8>>> {
    let root = dist();
    let (mut folders, mut files) = (vec![root.clone()], BTreeMap::new());
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(&root)?.display().to_string();
                files.insert(name, fs::read(&path)?);
            }
        }
    }
    Ok(files)
}

fn get(daemon: &Daemon, method: &str, path: &str) -> Res<Reply> {
    daemon.browser(method, path, &[], None::<&()>)
}

/// What the page answers with at `path`: its status, type and caching, and whether it carries the
/// headers every answer does.
fn head(reply: &Reply) -> (u16, Option<&str>, Option<&str>, bool) {
    (
        reply.status,
        reply.header("content-type"),
        reply.header("cache-control"),
        ALWAYS
            .iter()
            .all(|(name, value)| reply.header(name) == Some(value)),
    )
}

const HTML: (u16, Option<&str>, Option<&str>, bool) = (
    200,
    Some("text/html; charset=utf-8"),
    Some("no-cache"),
    true,
);

/// That `daemon` serves the web build of this checkout, and says where from.
fn serves_the_build(daemon: &Daemon, program: &Path) -> Res<()> {
    let files = built()?;
    let index = files.get("index.html").ok_or("the build has no page")?;
    for (name, file) in &files {
        let reply = get(daemon, "GET", &format!("/{name}"))?;
        assert_eq!((reply.status, reply.body == *file), (200, true), "{name}");
    }
    let script = files
        .keys()
        .find(|name| {
            name.starts_with("assets/") && Path::new(name).extension() == Some("js".as_ref())
        })
        .ok_or("the build has no script")?;
    let zipped = daemon.browser(
        "GET",
        &format!("/{script}"),
        &[("Accept-Encoding", "gzip")],
        None::<&()>,
    )?;
    assert_eq!(zipped.header("content-encoding"), Some("gzip"));
    assert!(zipped.body.starts_with(&[31, 139]));
    let asset = get(daemon, "GET", &format!("/{script}"))?;
    assert_eq!(
        head(&asset),
        (
            200,
            Some("text/javascript; charset=utf-8"),
            Some("public, max-age=31536000, immutable"),
            true
        )
    );
    for path in ["/", "/agents/agent_1", "/notebook/notes/plan.md"] {
        let page = get(daemon, "GET", path)?;
        assert_eq!((head(&page), page.body == *index), (HTML, true), "{path}");
        let asked = get(daemon, "HEAD", path)?;
        assert_eq!((head(&asked), asked.body.len()), (HTML, 0), "{path}");
        assert_eq!(
            asked.header("content-length"),
            Some(index.len().to_string().as_str())
        );
    }
    let gone = get(daemon, "GET", "/assets/index-gone.js")?;
    assert_eq!((gone.status, gone.body == *index), (404, false));

    let health = daemon.call("GET", "/v1/health", None::<&()>)?;
    let health: HealthResponse = health.json()?;
    let build = String::from_utf8(
        files
            .get("build-id")
            .ok_or("the build has no name")?
            .clone(),
    )?;
    assert_eq!(health.build.as_deref(), Some(build.trim()));
    let from = format!("web app: served from {}", program.display());
    let doctor = daemon.bazhen(&["doctor"])?;
    assert!(doctor.stdout.contains(&from), "{doctor:?}");
    Ok(())
}

/// Whether `program` holds the pack that was checked, whole and byte for byte.
fn holds_the_checked_pack(program: &Path) -> Res<bool> {
    let pack = fs::read(dist().with_extension("pack"))?;
    let held = fs::read(program)?;
    Ok(!pack.is_empty() && held.windows(pack.len()).any(|bytes| bytes == pack))
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_daemon_that_carries_its_page_serves_it_from_a_folder_of_programs_alone() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::installed(Some(r#"{"by":"archive"}"#)).unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{started:?}");
    let program = daemon.binary().to_path_buf();
    assert!(!daemon.home.join("apps").exists());
    assert!(holds_the_checked_pack(&program).unwrap());
    serves_the_build(&daemon, &program).unwrap();
}

/// Programs that belong to root in a folder of root's, as a package puts them there.
#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn it_serves_its_page_as_well_where_root_owns_the_programs_and_their_folder() {
    bazhen_test_signal::require_sandbox().unwrap();
    let folder = install::roots().unwrap();
    let program = folder.join("bazhen-daemon");
    assert!(holds_the_checked_pack(&program).unwrap());
    let mut daemon = Daemon::installed_at(&folder).unwrap();
    let started = daemon.cli_start(&[]).unwrap();
    assert_eq!(started.code, Some(0), "{started:?}");
    serves_the_build(&daemon, &program).unwrap();
}
