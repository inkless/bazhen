//! Git that never ends, cut off at its limit.

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use super::held::{git, repository};
use super::*;
use crate::testing::TempDir;

/// Longer than git takes to get to where a test holds it up.
const CUT: Duration = Duration::from_secs(3);
const LONG: Duration = Duration::from_secs(30);
/// What `ssh` does with what it is to run on the host.
const RUN: &str = r#"eval "$last""#;

/// A repository `app` cloned from `origin`, which it reaches by the program `bin/ssh`.
struct Repo {
    dir: TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            dir: TempDir::new("cut"),
        };
        std::fs::create_dir(repo.at("bin")).unwrap();
        std::fs::create_dir(repo.at("origin")).unwrap();
        repository(&repo.at("origin"));
        repo.commit("one", b"one");
        let origin = repo.at("origin").to_string_lossy().into_owned();
        git(repo.dir.path(), &["clone", "--quiet", &origin, "app"]);
        let url = format!("ssh://host{origin}");
        git(&repo.at("app"), &["remote", "set-url", "origin", &url]);
        repo.ssh(RUN);
        repo
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn commit(&self, name: &str, bytes: &[u8]) {
        let origin = self.at("origin");
        std::fs::write(origin.join(name), bytes).unwrap();
        git(&origin, &["add", name]);
        git(&origin, &["commit", "--quiet", "-m", name]);
    }

    /// Has `ssh` run `script`, in which `$last` is what it is to run on the host.
    fn ssh(&self, script: &str) {
        let path = self.at("bin/ssh");
        let program = format!("#!/bin/sh\nfor last; do :; done\n{script}\n");
        std::fs::write(&path, program).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// What a script runs to say it was reached and then never end.
    fn hangs(&self) -> String {
        format!("echo >> '{}'; exec sleep 60", self.at("reached").display())
    }

    /// How many times one was.
    fn reached(&self) -> usize {
        let reached = std::fs::read_to_string(self.at("reached"));
        reached.unwrap_or_default().lines().count()
    }

    /// Has LK-1's worktree there, made by a git that gets `limit`.
    fn ready(&self, limit: Duration) -> Result<String, String> {
        let home = self.dir.path().to_string_lossy();
        let path = format!("{home}/bin:/usr/local/bin:/usr/bin:/bin");
        let env = test_env(&home).chain([("PATH".into(), path.into())]);
        let run = Commands::new(bazhen_worktrees::env(env).collect());
        let made = Git::new(Arc::new(run), aside).within(limit);
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let app = self.at("app");
                let source = made.source(&app.to_string_lossy()).await.unwrap().unwrap();
                let wanted = Wanted {
                    source,
                    root: format!("{home}/worktrees"),
                    name: "LK-1".to_owned(),
                    from: None,
                    known: false,
                    ran: false,
                };
                made.ready(&wanted).await.map_err(|err| err.to_string())
            })
    }

    /// The refs and the worktrees of `app`.
    fn holds(&self) -> [String; 2] {
        let app = self.at("app");
        [
            git(&app, &["for-each-ref"]),
            git(&app, &["worktree", "list", "--porcelain"]),
        ]
    }

    fn made(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.at("worktrees/LK-1/origin").join(name)).ok()
    }
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_worktree_whose_checkout_is_cut_off_leaves_nothing_and_can_be_made_again() {
    bazhen_test_signal::require_sandbox().unwrap();
    let repo = Repo::new();
    let app = repo.at("app");
    let before = repo.holds();
    // As a partial clone has it: git fetches what is in the file `one` as it checks it out.
    git(&app, &["config", "remote.origin.promisor", "true"]);
    let object = git(&app, &["rev-parse", "origin/trunk:one"]);
    let (folder, name) = object.split_at(2);
    std::fs::remove_file(app.join(format!(".git/objects/{folder}/{name}"))).unwrap();
    repo.ssh(&repo.hangs());
    let made = repo.ready(CUT);
    // The start's own fetch, then the checkout's.
    assert_eq!((made.is_err(), repo.reached()), (true, 2), "{made:?}");
    assert_eq!(repo.holds(), before);
    assert!(!repo.at("worktrees/LK-1/origin").exists());
    repo.ssh(RUN);
    repo.ready(LONG).unwrap();
    assert_eq!(repo.made("one").as_deref(), Some(&b"one"[..]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn an_origin_that_never_answers_holds_a_worktree_up_no_longer_than_its_limit() {
    bazhen_test_signal::require_sandbox().unwrap();
    let repo = Repo::new();
    repo.ssh(&repo.hangs());
    let said = repo.ready(CUT).unwrap();
    assert_eq!(repo.reached(), 1);
    assert!(
        said.contains("as it was last fetched") && said.contains("origin couldn't be reached"),
        "{said}"
    );
    assert_eq!(repo.made("one").as_deref(), Some(&b"one"[..]));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_fetch_cut_off_as_it_writes_moves_no_ref_of_the_users_and_the_worktree_is_made_without_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let repo = Repo::new();
    let mut state = 1_u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()
    })
    .take(500_000)
    .flatten()
    .collect();
    repo.commit("noise", &noise);
    let app = repo.at("app");
    let trunk = git(&app, &["rev-parse", "origin/trunk"]);
    git(&app, &["config", "fetch.unpackLimit", "1"]);
    repo.ssh(&format!(
        r#"eval "$last" | {{ dd bs=1024 count=1000 2>/dev/null; {}; }}"#,
        repo.hangs()
    ));
    let said = repo.ready(CUT).unwrap();
    let half_written = std::fs::read_dir(app.join(".git/objects/pack"))
        .unwrap()
        .any(|entry| {
            let name = entry.unwrap().file_name();
            name.to_string_lossy().starts_with("tmp_pack_")
        });
    assert!(half_written && repo.reached() == 1, "it was cut off before");
    assert!(said.contains("origin couldn't be reached"), "{said}");
    assert_eq!(git(&app, &["rev-parse", "origin/trunk"]), trunk);
    assert_eq!(
        (repo.made("one").is_some(), repo.made("noise")),
        (true, None)
    );
}

/// Milliseconds since 1970, in a shell.
const NOW: &str = "perl -MTime::HiRes=time -e 'printf \"%d\", time * 1000'";

fn now() -> u128 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_millis()
}

fn noise() -> Vec<u8> {
    let mut state = 1_u32;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()
    })
    .take(500_000)
    .flatten()
    .collect()
}

/// One cut-off fetch, told step by step: by the start of a worktree, whose git is ended at `CUT`,
/// or where `alone` by a git that is left to end by itself.
fn told(alone: bool) -> String {
    use std::fmt::Write as _;

    let repo = Repo::new();
    repo.commit("noise", &noise());
    let app = repo.at("app");
    git(&app, &["config", "fetch.unpackLimit", "1"]);
    let dir = repo.dir.path().to_string_lossy().into_owned();
    let last = if alone { "sleep 2" } else { "exec sleep 60" };
    repo.ssh(&format!(
        r#"say() {{ echo "$({NOW}) $1" >> '{dir}/steps'; }}
say 'ssh starts'
{{ eval "$last" 2>'{dir}/server-err'; say "the server's git ends with $?"; }} | {{
dd bs=1024 count=1000 2>'{dir}/dd'
say "dd ends with $?"
echo >> '{dir}/reached'
{last}
}}"#
    ));
    let pack = app.join(".git/objects/pack");
    let names = |pack: &std::path::Path| {
        let mut names: Vec<_> = std::fs::read_dir(pack)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| {
                let size = entry.metadata().map_or(0, |meta| meta.len());
                format!("{} {size}", entry.file_name().to_string_lossy())
            })
            .collect();
        names.sort();
        names
    };
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch = {
        let (pack, done) = (pack.clone(), Arc::clone(&done));
        std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut last = None;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                let held = names(&pack);
                let count = Some(held.len());
                if last != count {
                    seen.push(format!("{} the pack folder has {held:?}", now()));
                    last = count;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            seen
        })
    };
    let begins = now();
    let ended = if alone {
        let path = format!("{dir}/bin:/usr/local/bin:/usr/bin:/bin");
        let env = test_env(&dir).chain([
            ("PATH".into(), path.into()),
            ("GIT_TRACE".into(), format!("{dir}/trace").into()),
        ]);
        let run = Commands::new(env.collect());
        let argv = ["git", "-C", &app.to_string_lossy(), "fetch", "origin"].map(str::to_owned);
        let ran = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(bazhen_harness::RunPort::run(&run, &argv, LONG));
        match ran {
            Ok(ran) => format!("exit {:?}, stderr {:?}", ran.code, ran.stderr),
            Err(err) => format!("{err:?}"),
        }
    } else {
        format!("{:?}", repo.ready(CUT))
    };
    let ends = now();
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut steps = watch.join().unwrap();
    let read = |name: &str| std::fs::read_to_string(repo.at(name)).unwrap_or_default();
    steps.extend(read("steps").lines().map(str::to_owned));
    steps.sort();
    let held = names(&pack);
    let half_written = held.iter().any(|name| name.starts_with("tmp_pack_"));
    let mut told = format!(
        "half written: {half_written}, reached: {}, {} ms in all\nsaid: {ended}\n",
        repo.reached(),
        ends - begins
    );
    for step in steps {
        let (at, what) = step.split_once(' ').unwrap();
        let at = at
            .parse::<u128>()
            .unwrap_or_default()
            .saturating_sub(begins);
        writeln!(told, "  +{at} ms {what}").unwrap();
    }
    writeln!(told, "the pack folder after: {held:?}").unwrap();
    writeln!(told, "dd: {}", read("dd")).unwrap();
    writeln!(told, "the server's git said: {}", read("server-err")).unwrap();
    for line in read("trace").lines().take(30) {
        writeln!(told, "  trace {line}").unwrap();
    }
    told.replace(&dir, "DIR")
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn says_how_a_cut_off_fetch_went() {
    bazhen_test_signal::require_sandbox().unwrap();
    let version = std::process::Command::new("/usr/bin/git")
        .arg("--version")
        .output()
        .unwrap();
    let mut all = String::from_utf8_lossy(&version.stdout).into_owned();
    for alone in [true, false, false, false, true, false, false] {
        all.push_str(if alone {
            "\n== alone\n"
        } else {
            "\n== cut off\n"
        });
        all.push_str(&told(alone));
    }
    panic!("{all}");
}
