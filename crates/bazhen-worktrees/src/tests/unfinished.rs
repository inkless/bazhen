//! A worktree that isn't finished before the files git ignores are in it: what one is told of it, and
//! what becomes of one that was cut off.

use std::cell::RefCell;

use super::*;

type Ran = BoxFuture<'static, Result<Output, RunError>>;
type Work = Box<dyn FnOnce() + Send>;
/// What somebody did in a worktree, why it stays for that, and the doing of it.
type Someones = (&'static str, &'static str, fn(&Repo));

/// Answers a git whose words have `word` among them with `answers`, and runs every other.
struct Instead {
    run: Arc<dyn RunPort>,
    word: &'static str,
    answers: fn() -> Ran,
}

impl RunPort for Instead {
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
        if argv.iter().any(|word| word == self.word) {
            return (self.answers)();
        }
        self.run.run_holding(argv, held, timeout)
    }
}

fn fails(code: i32, why: &str) -> Ran {
    Box::pin(std::future::ready(Ok(Output {
        code: Some(code),
        stdout: String::new(),
        stderr: why.to_owned(),
    })))
}

fn at_hand(work: Work) -> BoxFuture<'static, ()> {
    work();
    Box::pin(std::future::ready(()))
}

impl Repo {
    /// One whose main worktree has a file `.env` that git ignores and a new worktree gets.
    fn with_env() -> Self {
        let repo = Self::new();
        repo.commit("origin", ".gitignore", b".env\n");
        repo.git("app", &["pull", "--quiet"]);
        repo.write("app/.worktreeinclude", b".env\n");
        repo.write("app/.env", b"whole");
        repo
    }

    fn instead(&self, word: &'static str, answers: fn() -> Ran, aside: Aside) -> Git {
        let run = Arc::clone(&self.git.run);
        Git::new(Arc::new(Instead { run, word, answers }), aside)
    }

    /// Leaves LK-1's worktree as a daemon does that ends as it copies `.env` there.
    fn cut_off_copying(&self) {
        let git = self.instead("unlock", || Box::pin(std::future::pending()), at_hand);
        let wanted = self.wanted("app");
        let mut start = Box::pin(git.ready(&wanted));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(start.as_mut().poll(&mut context).is_pending());
        self.write(ENV, b"who");
    }
}

const TREE_AT: &str = "trees/LK-1/app";
const ENV: &str = "trees/LK-1/app/.env";

#[test]
fn a_worktree_cut_off_as_the_files_were_copied_is_made_anew_with_all_of_them() {
    let repo = Repo::with_env();
    repo.cut_off_copying();
    let said = repo.first();
    assert_eq!(repo.read(ENV), "whole");
    assert!(said.contains(" Copied into it: .env."), "{said}");
    assert_eq!(repo.beside_it(), ["app"]);
}

/// Why a start was refused, and the two commands it names: what keeps the worktree, what removes it.
fn stays(refused: Result<String, Error>) -> (String, String, String) {
    match refused {
        Err(Error::Unfinished {
            why, keep, remove, ..
        }) => (why, keep, remove),
        other => (format!("{other:?}"), String::new(), String::new()),
    }
}

#[test]
fn one_an_agent_had_run_in_is_left_as_it_was_cut_off_and_what_to_run_is_said() {
    let repo = Repo::with_env();
    repo.cut_off_copying();
    let (why, _, remove) = stays(repo.ready(&repo.again()));
    assert_eq!(why, "an agent ran in it");
    assert_eq!(repo.read(ENV), "who");
    assert!(runs(&remove), "{remove}");
    repo.ready(&repo.again()).unwrap();
    assert_eq!(repo.read(ENV), "whole");
}

#[test]
fn one_that_may_hold_work_stays_and_what_it_says_to_run_keeps_it() {
    let change = "1 change in it isn't committed";
    let commits = "it has commits that aren't in what it would be made from";
    let works: [Someones; 6] = [
        ("a new file", change, |repo| {
            repo.write("trees/LK-1/app/new", b"work");
        }),
        ("a changed file", change, |repo| {
            repo.write("trees/LK-1/app/one", b"work");
        }),
        ("a deleted file", change, |repo| {
            std::fs::remove_file(repo.at("trees/LK-1/app/one")).unwrap();
        }),
        ("a commit", commits, |repo| {
            repo.commit(TREE_AT, "new", b"work");
        }),
        ("a commit on no branch", commits, |repo| {
            repo.git(TREE_AT, &["checkout", "--quiet", "--detach"]);
            repo.commit(TREE_AT, "new", b"work");
        }),
        ("a commit it went back from", commits, |repo| {
            repo.commit(TREE_AT, "new", b"work");
            repo.git(TREE_AT, &["checkout", "--quiet", "--detach", "HEAD~"]);
        }),
    ];
    for (work, expected, does) in works {
        let repo = Repo::with_env();
        repo.cut_off_copying();
        does(&repo);
        let before = (repo.holds(), repo.git(TREE_AT, &["status", "--porcelain"]));
        let trees = repo.at("trees");
        let second = at_once(repo.git.beside(&trees, "LK-1", "LK-1", &repo.at("app")));
        let (why, keep, _) = stays(second.map(|(_, said)| said));
        assert_eq!(why, expected, "{work}");
        assert_eq!(stays(repo.ready(&repo.wanted("app"))).0, expected, "{work}");
        let after = (repo.holds(), repo.git(TREE_AT, &["status", "--porcelain"]));
        assert_eq!(after, before, "{work}");
        assert!(runs(&keep), "{work}: {keep}");
        let said = repo.ready(&repo.again()).unwrap();
        assert!(said.contains("was there before"), "{work}: {said}");
        assert_eq!(
            repo.git(TREE_AT, &["status", "--porcelain"]),
            before.1,
            "{work}"
        );
    }
}

#[test]
fn one_that_cant_be_looked_at_stays() {
    let repo = Repo::with_env();
    repo.cut_off_copying();
    repo.write("app/.git/worktrees/app/index", b"no index");
    let (why, ..) = stays(repo.ready(&repo.wanted("app")));
    let looked = "what is in it couldn't be looked at: git status failed: ";
    assert!(why.starts_with(looked), "{why}");
    assert_eq!(repo.read(ENV), "who");
}

#[test]
fn no_agent_joins_one_before_it_is_finished() {
    let repo = Repo::with_env();
    repo.cut_off_copying();
    let root = repo.at("trees");
    let joined = || at_once(repo.git.joined(&root, &repo.at(TREE_AT)));
    let making = Claim::of(&repo.dir.join("trees/LK-1")).unwrap();
    let during = joined();
    drop(making);
    let (why, keep, _) = stays(joined());
    assert!(matches!(during, Err(Error::Making(_))), "{during:?}");
    assert_eq!(why, "no agent starts in it before that is settled");
    assert!(runs(&keep), "{keep}");
    assert!(joined().is_ok());
}

#[test]
fn nothing_is_copied_into_a_finished_worktree() {
    let repo = Repo::with_env();
    repo.first();
    std::fs::remove_file(repo.at(ENV)).unwrap();
    let said = repo.first();
    assert!(!repo.dir.join(ENV).exists());
    assert!(!said.contains("Copied"), "{said}");
}

#[test]
fn a_worktree_that_cant_be_marked_finished_is_never_said_to_be_ready() {
    let repo = Repo::with_env();
    let before = repo.holds();
    let git = repo.instead("unlock", || fails(128, "fatal: no space left"), at_hand);
    let refused = at_once(git.ready(&repo.wanted("app")));
    let said = refused.map_err(|err| err.to_string());
    let failed = "git worktree failed: fatal: no space left".to_owned();
    assert_eq!(said, Err(failed));
    assert_eq!(repo.holds(), before);
    assert!(!repo.dir.join("trees/LK-1").exists());
}

#[test]
fn a_worktree_a_person_locked_stays_whatever_the_reason() {
    for reason in ["", "initializing it by hand", "Initializing"] {
        let repo = Repo::new();
        repo.first();
        repo.write("trees/LK-1/app/draft", b"theirs");
        let lock = ["worktree", "lock", "--reason", reason, TREE];
        repo.git("app", &lock);
        let before = repo.holds();
        let said = repo.ready(&repo.wanted("app"));
        let there = |said: &String| said.contains("was there before");
        assert!(said.as_ref().is_ok_and(there), "{reason}: {said:?}");
        assert_eq!(repo.holds(), before, "{reason}");
        assert_eq!(repo.read("trees/LK-1/app/draft"), "theirs", "{reason}");
    }
}

#[test]
fn a_git_that_cant_keep_the_mark_makes_a_whole_worktree_all_the_same() {
    let repo = Repo::with_env();
    let old = || {
        fails(
            129,
            "error: unknown option `reason'\nusage: git worktree add",
        )
    };
    let git = repo.instead("--reason", old, at_hand);
    let made = at_once(git.ready(&repo.wanted("app")));
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(repo.read(ENV), "whole");
    let [_, listed] = repo.holds();
    assert!(!listed.contains("locked"), "{listed}");
}

thread_local! {
    /// The worktree whose copying is kept from ending, and that copying.
    static COPYING: RefCell<(PathBuf, Vec<Work>)> = RefCell::default();
}

#[test]
fn no_other_start_goes_there_while_files_are_still_copied_for_one_that_is_gone() {
    let mut repo = Repo::with_env();
    COPYING.with_borrow_mut(|(checkout, _)| *checkout = repo.dir.join(TREE_AT));
    let aside = repo.git.aside;
    repo.git.aside = |work| {
        COPYING.with_borrow_mut(|(checkout, copying)| {
            if checkout.join(".git").exists() {
                copying.push(work);
                return Box::pin(std::future::pending()) as BoxFuture<'static, ()>;
            }
            at_hand(work)
        })
    };
    {
        let wanted = repo.wanted("app");
        let mut start = Box::pin(repo.git.ready(&wanted));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(start.as_mut().poll(&mut context).is_pending());
    }
    repo.git.aside = aside;
    let during = repo.ready(&repo.wanted("app"));
    for work in COPYING.take().1 {
        work();
    }
    let after = repo.ready(&repo.wanted("app"));
    assert!(matches!(during, Err(Error::Making(_))), "{during:?}");
    assert!(after.is_ok_and(|said| said.contains("Copied into it: .env.")));
    assert_eq!(repo.read(ENV), "whole");
}

#[test]
fn a_worktree_whose_files_were_never_copied_is_not_said_to_be_ready() {
    let mut repo = Repo::with_env();
    let before = repo.holds();
    repo.git.aside = |work| {
        drop(work);
        Box::pin(std::future::ready(()))
    };
    let refused = repo.ready(&repo.wanted("app"));
    assert!(matches!(refused, Err(Error::Uncopied(_))), "{refused:?}");
    assert_eq!(repo.holds(), before);
}
