use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::to_its_end as at_once;

mod beside;
mod diff;
mod gone;
mod leftover;
mod named;
mod shared;
mod taken;
mod unfinished;

/// A repository `app` and the `origin` it was cloned from, in a home with no git config.
struct Repo {
    dir: PathBuf,
    git: Git,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Repo {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let dir = dir.join(format!("bz-worktrees-{}-{n}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let env = [
            ("PATH", OsString::from("/usr/local/bin:/usr/bin:/bin")),
            ("HOME", dir.clone().into()),
            ("GIT_CEILING_DIRECTORIES", dir.clone().into()),
            ("GIT_AUTHOR_NAME", "t".into()),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid".into()),
            ("GIT_COMMITTER_NAME", "t".into()),
            ("GIT_COMMITTER_EMAIL", "t@example.invalid".into()),
            ("GIT_DIR", "/nonexistent".into()),
            ("GIT_OBJECT_DIRECTORY", "/nonexistent".into()),
            ("GIT_NAMESPACE", "theirs".into()),
        ];
        let run = Plain::new(env.map(|(name, value)| (name.into(), value)));
        let git = Git::new(Arc::new(run), |work| {
            work();
            Box::pin(std::future::ready(()))
        });
        let repo = Self { dir, git };
        std::fs::create_dir(repo.dir.join("origin")).unwrap();
        repo.git("origin", &["init", "--quiet", "-b", "trunk"]);
        repo.commit("origin", "one", b"one");
        std::os::unix::fs::symlink("origin", repo.dir.join("app.git")).unwrap();
        let url = repo.at("app.git");
        repo.git(".", &["clone", "--quiet", &url, "app"]);
        repo
    }

    fn at(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_owned()
    }

    fn git(&self, at: &str, args: &[&str]) -> String {
        at_once(self.git.git(&self.at(at), args, ASK)).unwrap()
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn commit(&self, at: &str, name: &str, bytes: &[u8]) {
        self.write(&format!("{at}/{name}"), bytes);
        self.git(at, &["add", "-f", name]);
        self.git(at, &["commit", "--quiet", "-m", name]);
    }

    fn head(&self, at: &str) -> String {
        self.git(at, &["rev-parse", "HEAD"])
    }

    fn source(&self, at: &str) -> Option<Source> {
        at_once(self.git.source(&self.at(at))).unwrap()
    }

    /// The worktree for LK-1, never made before, as asked for in `at`.
    fn wanted(&self, at: &str) -> Wanted {
        Wanted {
            source: self.source(at).unwrap(),
            root: self.at("trees"),
            name: "LK-1".to_owned(),
            branch: "LK-1".to_owned(),
            from: None,
            known: false,
            ran: false,
        }
    }

    /// The same after an agent ran in it.
    fn again(&self) -> Wanted {
        Wanted {
            known: true,
            ran: true,
            ..self.wanted("app")
        }
    }

    fn ready(&self, wanted: &Wanted) -> Result<String, Error> {
        at_once(self.git.ready(wanted))
    }

    fn first(&self) -> String {
        self.ready(&self.wanted("app")).unwrap()
    }

    /// What the repository holds that a start could leave behind.
    fn holds(&self) -> [String; 2] {
        [
            self.git("app", &["for-each-ref"]),
            self.git("app", &["worktree", "list", "--porcelain"]),
        ]
    }

    /// Leaves LK-1's worktree as a `worktree add` cut off does: git writes its index last.
    fn cut_off(&self) {
        self.git("app", &["branch", "LK-1"]);
        self.git("app", &["worktree", "add", "--quiet", TREE, "LK-1"]);
        std::fs::remove_file(self.at("trees/LK-1/app/one")).unwrap();
        std::fs::remove_file(self.at("app/.git/worktrees/app/index")).unwrap();
        self.git(
            "app",
            &["worktree", "lock", "--reason", "initializing", TREE],
        );
    }
}

const TREE: &str = "../trees/LK-1/app";

fn runs(told: &str) -> bool {
    let ran = Command::new("sh").args(["-c", told]).output().unwrap();
    !told.is_empty() && ran.status.success()
}

#[test]
fn finds_the_repository_and_the_folder_within_from_a_worktree_too_and_none_elsewhere() {
    let repo = Repo::new();
    repo.commit("app", "web/page", b"page");
    repo.first();
    repo.git("trees/LK-1/app", &["merge", "--quiet", "trunk"]);
    std::fs::create_dir(repo.at("app/ignored")).unwrap();
    std::fs::create_dir(repo.at("new")).unwrap();
    repo.git("new", &["init", "--quiet"]);
    let within = |at: &str| repo.source(at).map(|source| (source.main, source.within));
    let app = |within: &str| Some((repo.at("app"), within.to_owned()));
    assert_eq!(
        [
            "app",
            "app/web",
            "trees/LK-1/app/web",
            ".",
            "new",
            "app/ignored"
        ]
        .map(within),
        [app(""), app("web"), app("web"), None, None, None]
    );
}

#[test]
fn a_repository_is_called_what_its_origin_is_else_what_its_folder_is() {
    let called = |url: &str| called(url, "/src/folder");
    assert_eq!(
        [
            "git@example.invalid:team/app.git\n",
            "https://example.invalid/team/app/",
            "host:app",
            "",
            "../..",
        ]
        .map(called),
        ["app", "app", "app", "folder", "folder"]
    );
}

#[test]
fn a_new_worktree_starts_from_origins_branch_as_it_is_now_and_moves_nothing_of_the_users() {
    let repo = Repo::new();
    repo.commit("origin", "two", b"two");
    let (head, tracked) = (repo.head("app"), "refs/remotes/origin/trunk");
    let before = repo.git("app", &["rev-parse", tracked]);
    assert_eq!(
        repo.first(),
        format!(
            "The folder {} is a git worktree of {}, on the new branch LK-1, from \
             origin's trunk as it is now.",
            repo.at("trees/LK-1/app"),
            repo.at("app")
        )
    );
    assert_eq!(repo.head("trees/LK-1/app"), repo.head("origin"));
    let on = repo.git("trees/LK-1/app", &["branch", "--show-current"]);
    assert_eq!(on, "LK-1");
    assert_eq!(
        [repo.head("app"), repo.git("app", &["rev-parse", tracked])],
        [head, before]
    );
    assert_eq!(repo.git("app", &["for-each-ref", "refs/bazhen"]), "");
}

#[test]
fn a_new_worktree_starts_from_the_local_branch_that_has_all_of_origins_and_more() {
    let repo = Repo::new();
    repo.commit("app", "mine", b"mine");
    let said = repo.first();
    assert_eq!(repo.head("trees/LK-1/app"), repo.head("app"));
    assert!(
        said.contains("from the local trunk, which has all of origin's trunk")
            && said.ends_with("It has 1 commit beside."),
        "{said}"
    );
}

#[test]
fn a_new_worktree_leaves_out_the_local_commits_of_a_branch_that_parted_and_says_so() {
    let repo = Repo::new();
    repo.commit("app", "mine", b"mine");
    repo.commit("origin", "two", b"two");
    let said = repo.first();
    assert_eq!(repo.head("trees/LK-1/app"), repo.head("origin"));
    let told = "Not in it: 1 commit of the local trunk that origin doesn't have.";
    assert!(said.contains(told), "{said}");
}

#[test]
fn a_worktree_made_without_origins_answer_says_so_and_how_old_the_last_one_is() {
    let repo = Repo::new();
    let last = repo.head("app");
    repo.git("app", &["remote", "set-url", "origin", "/nonexistent/app"]);
    let said = repo.first();
    assert!(
        said.contains("from origin's trunk as it was last fetched, its newest commit from ")
            && said.contains(" ago, as origin couldn't be reached: git fetch failed: "),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
    assert_eq!(repo.head("trees/LK-1/app"), last);
}

#[test]
fn with_no_origin_or_one_never_fetched_a_worktree_starts_from_the_commit_checked_out() {
    let repo = Repo::new();
    repo.commit("app", "mine", b"mine");
    repo.git("app", &["remote", "set-url", "origin", "/nonexistent/app"]);
    repo.git("app", &["remote", "set-head", "origin", "--delete"]);
    let said = repo.first();
    assert!(said.contains(", as origin couldn't be reached: "), "{said}");
    assert_eq!(repo.head("trees/LK-1/app"), repo.head("app"));

    repo.git("app", &["remote", "remove", "origin"]);
    let second = Wanted {
        name: "LK-2".to_owned(),
        branch: "LK-2".to_owned(),
        ..repo.wanted("app")
    };
    let said = repo.ready(&second).unwrap();
    assert!(said.ends_with(", as there is no origin."), "{said}");
    assert_eq!(repo.head("trees/LK-2/app"), repo.head("app"));
}

#[test]
fn a_worktree_from_anothers_starts_at_its_commit_and_only_when_it_is_new() {
    let repo = Repo::new();
    repo.first();
    repo.commit("trees/LK-1/app", "work", b"work");
    let from = |from: &str| Wanted {
        name: "LK-2".to_owned(),
        branch: "LK-2".to_owned(),
        from: Some(from.to_owned()),
        ..repo.wanted("app")
    };
    let none = repo.ready(&from("LK-9"));
    assert!(matches!(none, Err(Error::Elsewhere(..))), "{none:?}");
    let said = none.unwrap_err().to_string();
    assert!(said.contains("leave --from out"), "{said}");
    let said = repo.ready(&from("LK-1")).unwrap();
    let other = repo.at("trees/LK-1/app");
    assert!(
        said.contains(&format!("from what is committed in {other}.")),
        "{said}"
    );
    assert_eq!(repo.head("trees/LK-2/app"), repo.head("trees/LK-1/app"));

    repo.commit("trees/LK-1/app", "more", b"more");
    let again = Wanted {
        known: true,
        ..from("LK-1")
    };
    let said = repo.ready(&again).unwrap();
    assert!(said.ends_with("It isn't started from LK-1 anew."), "{said}");
    assert_ne!(repo.head("trees/LK-2/app"), repo.head("trees/LK-1/app"));
}

#[test]
fn the_next_start_gets_the_worktree_with_its_work_whatever_its_branch_is_called_now() {
    let repo = Repo::new();
    repo.first();
    repo.git("trees/LK-1/app", &["branch", "-m", "renamed"]);
    repo.write("trees/LK-1/app/one", b"changed");
    let said = repo.ready(&repo.again()).unwrap();
    assert!(
        said.ends_with("that was there before, on the branch renamed."),
        "{said}"
    );
    assert_eq!(repo.read("trees/LK-1/app/one"), "changed");
}

#[test]
fn a_worktree_taken_away_is_made_again_on_its_branch_with_its_commits() {
    let repo = Repo::new();
    repo.first();
    repo.commit("trees/LK-1/app", "work", b"work");
    repo.git("app", &["worktree", "remove", TREE]);
    let said = repo.ready(&repo.again()).unwrap();
    assert!(said.ends_with("on the branch LK-1 as it is now."), "{said}");
    assert_eq!(repo.read("trees/LK-1/app/work"), "work");
}

#[test]
fn a_worktree_asked_for_in_a_folder_of_the_repository_starts_in_that_folder_or_is_refused() {
    let repo = Repo::new();
    repo.commit("app", "web/page", b"page");
    let wanted = repo.wanted("app/web");
    assert_eq!(wanted.cwd(), repo.at("trees/LK-1/app/web"));
    repo.commit("origin", "two", b"two");
    let before = repo.holds();
    let refused = repo.ready(&wanted);
    assert!(matches!(refused, Err(Error::NoSubfolder(_))), "{refused:?}");
    assert_eq!(repo.holds(), before);
    assert!(!repo.dir.join("trees/LK-1").exists());

    repo.git("app", &["push", "--quiet", "origin", "trunk:web"]);
    repo.git("origin", &["merge", "--quiet", "--no-edit", "web"]);
    repo.ready(&wanted).unwrap();
    assert_eq!(repo.read("trees/LK-1/app/web/page"), "page");
}

#[test]
fn a_branch_that_was_there_before_is_refused_and_left_as_it_was() {
    let repo = Repo::new();
    repo.git("app", &["branch", "LK-1"]);
    let before = repo.holds();
    let refused = repo.ready(&repo.wanted("app"));
    assert!(matches!(refused, Err(Error::BranchThere(_))), "{refused:?}");
    assert_eq!(repo.holds(), before);
    assert!(!repo.dir.join("trees/LK-1").exists());
}

#[test]
fn a_name_that_git_gives_no_branch_is_refused_making_nothing() {
    let repo = Repo::new();
    let before = repo.holds();
    let refused = repo.ready(&Wanted {
        branch: "HEAD".to_owned(),
        ..repo.wanted("app")
    });
    assert!(matches!(refused, Err(Error::Git { .. })), "{refused:?}");
    assert_eq!(repo.holds(), before);
}

#[test]
fn what_is_in_a_worktrees_place_and_isnt_known_for_it_is_refused_and_left_as_it_was() {
    let repo = Repo::new();
    repo.write("trees/LK-1/app/theirs", b"theirs");
    let folder = repo.ready(&repo.again());
    assert!(matches!(folder, Err(Error::NotAWorktree(..))), "{folder:?}");
    assert_eq!(repo.read("trees/LK-1/app/theirs"), "theirs");

    std::fs::remove_dir_all(repo.at("trees")).unwrap();
    repo.git(".", &["clone", "--quiet", "origin", "trees/LK-1/app"]);
    let clone = repo.ready(&repo.again());
    assert!(matches!(clone, Err(Error::NotAWorktree(..))), "{clone:?}");

    std::fs::remove_dir_all(repo.at("trees")).unwrap();
    repo.git("app", &["worktree", "add", "--quiet", "--detach", TREE]);
    let theirs = repo.ready(&repo.wanted("app"));
    assert!(matches!(theirs, Err(Error::NotKnown(_))), "{theirs:?}");
    repo.ready(&repo.again()).unwrap();

    std::fs::rename(repo.at("trees/LK-1/app"), repo.at("moved")).unwrap();
    std::os::unix::fs::symlink(repo.at("moved"), repo.at("trees/LK-1/app")).unwrap();
    let link = repo.ready(&repo.again());
    assert!(matches!(link, Err(Error::NotAWorktree(..))), "{link:?}");
}

#[test]
fn a_worktree_whose_folder_was_moved_is_refused_until_what_it_says_is_run_on_it_alone() {
    let repo = Repo::new();
    repo.first();
    let detached = ["worktree", "add", "--quiet", "--detach", "../theirs"];
    repo.git("app", &detached);
    for (from, to) in [("trees/LK-1/app", "moved"), ("theirs", "away")] {
        std::fs::rename(repo.at(from), repo.at(to)).unwrap();
    }
    let before = repo.holds();
    let refused = repo.ready(&repo.again());
    assert_eq!(repo.holds(), before);
    let Err(Error::Missing(_, run)) = refused else {
        panic!("{refused:?}");
    };
    assert!(runs(&run), "{run}");
    repo.ready(&repo.again()).unwrap();
    std::fs::rename(repo.at("away"), repo.at("theirs")).unwrap();
    assert_eq!(repo.head("theirs"), repo.head("app"));
}

/// Keeps each command given something to hold, with the inode of that.
struct Holding {
    run: Arc<dyn RunPort>,
    held: Mutex<Vec<(String, u64)>>,
}

impl RunPort for Holding {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run.run(argv, timeout)
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        keep: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run.run_fed(argv, input, keep, timeout)
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        let verb = argv[argv.len().min(7)..].iter().take(2);
        let verb = verb.map(String::as_str).collect::<Vec<_>>().join(" ");
        let inode = held.metadata().unwrap().ino();
        self.held.lock().unwrap().push((verb, inode));
        self.run.run_holding(argv, held, timeout)
    }
}

#[test]
fn each_git_that_clears_or_makes_a_worktree_holds_its_task_s_claim() {
    let mut repo = Repo::new();
    repo.cut_off();
    let holding = Arc::new(Holding {
        run: Arc::clone(&repo.git.run),
        held: Mutex::default(),
    });
    repo.git.run = Arc::clone(&holding) as Arc<dyn RunPort>;
    repo.first();
    let claimed = std::fs::metadata(repo.dir.join("trees/LK-1"))
        .unwrap()
        .ino();
    let expected = ["worktree remove", "worktree add", "worktree unlock"];
    let expected = expected.map(|verb| (verb.to_owned(), claimed));
    assert_eq!(*holding.held.lock().unwrap(), expected);
}

#[test]
fn a_half_made_worktree_that_nothing_makes_any_more_is_cleared_and_made_anew() {
    let repo = Repo::new();
    repo.cut_off();
    let before = repo.holds();
    let making = Claim::of(&repo.dir.join("trees/LK-1")).unwrap();
    let refused = repo.ready(&repo.wanted("app"));
    assert!(matches!(refused, Err(Error::Making(_))), "{refused:?}");
    assert_eq!(repo.holds(), before);
    drop(making);
    repo.commit("origin", "two", b"two");
    let said = repo.first();
    assert!(said.contains("on the new branch LK-1"), "{said}");
    assert_eq!(repo.head("trees/LK-1/app"), repo.head("origin"));
    assert_eq!(repo.read("trees/LK-1/app/one"), "one");
}

#[test]
fn a_half_made_worktree_an_agent_ran_in_is_never_cleared_and_what_it_says_to_run_keeps_the_work() {
    let repo = Repo::new();
    repo.cut_off();
    let before = repo.holds();
    let refused = repo.ready(&repo.again());
    assert_eq!(repo.holds(), before);
    let Err(Error::HalfMadeAgain(_, run)) = refused else {
        panic!("{refused:?}");
    };
    assert!(runs(&run), "{run}");
    repo.ready(&repo.again()).unwrap();
    assert_eq!(repo.read("trees/LK-1/app/one"), "one");
}

#[test]
fn a_cleared_worktrees_branch_stays_where_it_has_a_commit_of_its_own() {
    let repo = Repo::new();
    repo.cut_off();
    let work = ["commit-tree", "-p", "LK-1", "-m", "work", "LK-1^{tree}"];
    let work = repo.git("app", &work);
    repo.git("app", &["update-ref", "refs/heads/LK-1", &work]);
    let refused = repo.ready(&repo.wanted("app"));
    assert!(matches!(refused, Err(Error::BranchThere(_))), "{refused:?}");
    assert_eq!(repo.git("app", &["rev-parse", "LK-1"]), work);
}

#[test]
fn a_checkout_that_is_there_is_never_taken_away_by_another_that_cant_be_made() {
    let repo = Repo::new();
    repo.first();
    repo.write("trees/LK-1/app/draft", b"half");
    let before = repo.holds();
    let claim = Claim::of(&repo.dir.join("trees/LK-1")).unwrap().unwrap();
    let second = at_once(repo.git.check_out(&repo.again(), "LK-1", &claim));
    assert!(matches!(second, Err(Error::Making(_))), "{second:?}");
    assert_eq!(repo.holds(), before);
    assert_eq!(repo.read("trees/LK-1/app/draft"), "half");
    assert_eq!(repo.read("trees/LK-1/app/one"), "one");
}

#[test]
fn only_one_start_at_a_time_makes_a_worktree_and_the_next_can_once_it_ended() {
    let repo = Repo::new();
    let before = repo.holds();
    let folder = repo.dir.join("trees/LK-1");
    let first = Claim::of(&folder).unwrap();
    assert!(first.is_some());
    let second = repo.ready(&repo.wanted("app"));
    assert!(matches!(second, Err(Error::Making(_))), "{second:?}");
    assert_eq!(repo.holds(), before);
    drop(first);
    assert!(!folder.exists());
    repo.first();
    let _making = Claim::of(&folder).unwrap().unwrap();
    let joined = repo.ready(&repo.again()).unwrap();
    assert!(joined.contains("was there before"), "{joined}");
}

#[test]
fn an_empty_folder_a_start_left_holds_up_no_later_one() {
    let repo = Repo::new();
    std::fs::create_dir_all(repo.dir.join("trees/LK-1/app")).unwrap();
    repo.first();
    assert_eq!(repo.read("trees/LK-1/app/one"), "one");
}

#[test]
fn a_checkout_that_fails_leaves_nothing_and_can_be_made_again() {
    let repo = Repo::new();
    let before = repo.holds();
    let object = repo.git("app", &["rev-parse", "origin/trunk:one"]);
    let (folder, name) = object.split_at(2);
    let object = repo.dir.join(format!("app/.git/objects/{folder}/{name}"));
    std::fs::rename(&object, repo.dir.join("kept")).unwrap();
    let refused = repo.ready(&repo.wanted("app"));
    assert!(matches!(refused, Err(Error::Git { .. })), "{refused:?}");
    assert_eq!(repo.holds(), before);
    assert!(!repo.dir.join("trees/LK-1").exists());
    std::fs::rename(repo.dir.join("kept"), &object).unwrap();
    repo.first();
}

#[test]
fn a_worktree_is_made_by_git_alone() {
    let repo = Repo::new();
    let hook = repo.dir.join("app/.git/hooks/post-checkout");
    let ran = repo.at("ran");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{ran}'\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    repo.first();
    assert!(!repo.dir.join("ran").exists());
}

#[test]
fn files_git_ignores_that_worktreeinclude_names_are_copied_and_no_others() {
    let repo = Repo::new();
    repo.commit("origin", ".gitignore", b".env\nsecret/\nbuild\n");
    repo.git("app", &["pull", "--quiet"]);
    repo.write("app/.worktreeinclude", b".env\nsecret/key\nnotes\n");
    repo.write("app/.env", b"env");
    repo.write("app/secret/key", b"key");
    repo.write("app/build", b"build");
    repo.write("app/notes", b"notes");
    let private = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(repo.at("app/.env"), private).unwrap();
    let said = repo.first();
    assert!(
        said.contains(" Copied into it: .env, secret/key."),
        "{said}"
    );
    let there = |name: &str| repo.read(&format!("trees/LK-1/app/{name}"));
    assert_eq!(
        [".env", "secret/key", "build", "notes"].map(there),
        ["env", "key", "", ""]
    );
    let copied = std::fs::metadata(repo.at("trees/LK-1/app/.env")).unwrap();
    assert_eq!(copied.permissions().mode() & 0o777, 0o600);
    // `.worktreeinclude` and `notes`.
    let left = format!("Not in it: 2 uncommitted changes in {}.", repo.at("app"));
    assert!(said.ends_with(&left), "{said}");
}

#[test]
fn a_link_is_followed_neither_to_what_is_copied_nor_to_where_it_goes() {
    let repo = Repo::new();
    repo.write("outside/key", b"key");
    std::os::unix::fs::symlink("../outside", repo.dir.join("origin/linked")).unwrap();
    repo.git("origin", &["add", "linked"]);
    repo.commit("origin", ".gitignore", b".env\nlinked/new\n");
    repo.git("app", &["pull", "--quiet"]);
    repo.write("app/.worktreeinclude", b".env\nlinked\n");
    std::os::unix::fs::symlink("../outside/key", repo.dir.join("app/.env")).unwrap();
    std::fs::remove_file(repo.at("app/linked")).unwrap();
    repo.write("app/linked/new", b"new");
    let said = repo.first();
    assert!(said.contains("Not copied into it: .env ("), "{said}");
    assert!(said.contains("linked/new ("), "{said}");
    assert!(!repo.dir.join("trees/LK-1/app/.env").exists());
    assert!(!repo.dir.join("outside/new").exists());
}

#[test]
fn worktrees_go_where_git_will_list_them_through_a_link_though_nothing_is_there_yet() {
    let repo = Repo::new();
    std::fs::create_dir(repo.at("disk")).unwrap();
    std::os::unix::fs::symlink(repo.at("disk"), repo.at("link")).unwrap();
    assert_eq!(real(&repo.at("link/trees")), repo.at("disk/trees"));
    assert_eq!(real(&repo.at("link")), repo.at("disk"));
    assert_eq!(real(&repo.at("disk/a/b")), repo.at("disk/a/b"));
}
