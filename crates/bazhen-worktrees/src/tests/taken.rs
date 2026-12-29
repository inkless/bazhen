use super::*;

const TREE: &str = "trees/LK-1/app";

/// Keeps the words of each git it runs, after those all of them have, and runs none whose words
/// begin with `refused`.
struct Told {
    run: Arc<dyn RunPort>,
    refused: &'static str,
    each: Mutex<Vec<String>>,
}

impl RunPort for Told {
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
        let words = argv[7..].join(" ");
        if !self.refused.is_empty() && words.starts_with(self.refused) {
            let message = "refused".to_owned();
            return Box::pin(std::future::ready(Err(RunError { message })));
        }
        self.each.lock().unwrap().push(words);
        self.run.run_fed(argv, input, keep, timeout)
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.run.run_holding(argv, held, timeout)
    }
}

impl Repo {
    /// A repository whose file `text` has 9 lines, with LK-1's worktree.
    fn with_text() -> Self {
        let repo = Self::new();
        repo.commit("origin", "text", lines(&[]).as_bytes());
        repo.first();
        // Without it the same change made in both within a second is the same commit.
        repo.all(TREE);
        repo
    }

    /// Whether origin's trunk took in all of LK-1, and how many merges it took to say so.
    fn taken(&self) -> (bool, usize) {
        self.taken_without("")
    }

    /// The same where each git whose words begin with `refused` fails.
    fn taken_without(&self, refused: &'static str) -> (bool, usize) {
        let told = Arc::new(Told {
            run: Arc::clone(&self.git.run),
            refused,
            each: Mutex::default(),
        });
        let git = Git {
            run: Arc::clone(&told) as Arc<dyn RunPort>,
            ..self.git.clone()
        };
        let (all, part) = self.both();
        let taken = at_once(git.took_in(&self.at("app/.git"), &all, &part)).unwrap();
        let told = told.each.lock().unwrap();
        let merges = told.iter().filter(|told| told.starts_with("merge-tree "));
        (taken, merges.count())
    }

    /// The same by a merge into each commit of trunk's since they parted that changes a file the
    /// branch does, with none left out.
    fn taken_by_each(&self) -> bool {
        let (all, part) = self.both();
        let base = self.git("app", &["merge-base", &all, &part]);
        let args = ["diff", "--name-only", "--no-renames", "-z", &base, &part];
        let files = self.git("app", &args);
        assert_ne!(files, "");
        let since = format!("{base}..{all}");
        let mut between = vec!["rev-list", &since, "--"];
        between.extend(files.split_terminator('\0'));
        let between = self.git("app", &between);
        between.lines().any(|commit| {
            let args = ["merge-tree", "--write-tree", commit, &part];
            let merged = at_once(self.git.output(&self.at("app"), &args, "", ASK)).unwrap();
            let tree = self.git("app", &["rev-parse", &format!("{commit}^{{tree}}")]);
            merged.code == Some(0) && merged.stdout.trim_end() == tree
        })
    }

    /// Origin's trunk and LK-1, both in `app`.
    fn both(&self) -> (String, String) {
        self.git("app", &["fetch", "--quiet"]);
        let all = self.git("app", &["rev-parse", "origin/trunk"]);
        (all, self.head(TREE))
    }

    /// Commits everything there is in `at`.
    fn all(&self, at: &str) {
        self.git(at, &["add", "--all"]);
        self.git(at, &["commit", "--quiet", "--allow-empty", "-m", at]);
    }

    /// Commits what the shell's `script` does in `at`.
    fn run(&self, at: &str, script: &str) {
        let ran = Command::new("sh")
            .args(["-ec", script])
            .current_dir(self.dir.join(at))
            .status();
        assert!(ran.unwrap().success(), "{script}");
        self.all(at);
    }

    fn text(&self, at: &str, changed: &[usize]) {
        self.commit(at, "text", lines(changed).as_bytes());
    }

    fn squash_in(&self) {
        let from = self.at("app");
        self.git("origin", &["fetch", "--quiet", &from, "LK-1"]);
        self.git("origin", &["merge", "--quiet", "--squash", "FETCH_HEAD"]);
        self.git("origin", &["commit", "--quiet", "-m", "squashed"]);
    }
}

/// 9 lines far enough apart to merge, those in `changed` not as they were.
fn lines(changed: &[usize]) -> String {
    let word = |n| {
        if changed.contains(&n) {
            "changed"
        } else {
            "line"
        }
    };
    let lines = (1..10).map(|n| format!("{} {n}\n\n\n", word(n)));
    lines.collect::<Vec<_>>().join("\n")
}

#[test]
fn a_merge_that_fails_spares_those_of_mains_commits_with_the_same_file() {
    let repo = Repo::with_text();
    repo.text(TREE, &[1]);
    repo.commit(TREE, "one", b"one of the branch");
    // Main has `one` as it was, then twice in another way, each time with `text` changed after.
    repo.text("origin", &[2]);
    repo.text("origin", &[2, 3]);
    for (one, more) in [("a", [4, 5, 6]), ("b", [7, 8, 9])] {
        repo.commit("origin", "one", one.as_bytes());
        for n in more {
            repo.text("origin", &[2, 3, n]);
        }
    }
    assert_eq!(repo.taken(), (false, 2));
}

#[test]
fn merges_into_every_commit_where_git_doesnt_say_what_would_spare_one() {
    let repo = Repo::with_text();
    repo.text(TREE, &[1]);
    repo.commit(TREE, "one", b"two");
    repo.squash_in();
    repo.commit("origin", "one", b"other");
    repo.text("origin", &[1, 9]);
    let refused = [
        "nothing",
        "config ",
        "diff-tree -r --raw ",
        "rev-list --ancestry-path ",
        "cat-file ",
    ];
    let taken = refused.map(|refused| repo.taken_without(refused));
    assert_eq!(
        taken,
        [(true, 2), (true, 3), (true, 3), (true, 3), (true, 3)]
    );
}

/// How a history is called, whether trunk took in all of LK-1 in it, and what makes it.
type Way = (bool, &'static str, fn(&Repo));

/// What is said of each of `ways`, by the look and by a merge into every commit, and what is right.
fn said<const N: usize>(ways: [Way; N]) -> [[(bool, bool, &'static str); N]; 2] {
    let told = ways.map(|(_, how, make)| {
        let repo = Repo::with_text();
        make(&repo);
        (repo.taken().0, repo.taken_by_each(), how)
    });
    [told, ways.map(|(taken, how, _)| (taken, taken, how))]
}

#[test]
fn says_what_a_merge_into_every_commit_would_of_lines_changed_in_both() {
    let [told, right] = said([
        (true, "squashed, and the same lines changed after", |r| {
            r.text(TREE, &[1, 5]);
            r.text("origin", &[9]);
            r.squash_in();
            r.text("origin", &[2, 9]);
            r.text("origin", &[]);
        }),
        (true, "taken in by two commits", |r| {
            r.text(TREE, &[1, 5]);
            r.text("origin", &[1]);
            r.text("origin", &[1, 5, 9]);
            r.text("origin", &[5]);
        }),
        (false, "taken in by two commits, never both at once", |r| {
            r.text(TREE, &[1, 5]);
            r.text("origin", &[1]);
            r.text("origin", &[5]);
        }),
        (false, "one file of two", |r| {
            r.text(TREE, &[1]);
            r.commit(TREE, "one", b"two");
            r.text("origin", &[1]);
            r.text("origin", &[1, 9]);
        }),
        (true, "one file, then the other", |r| {
            r.text(TREE, &[1]);
            r.commit(TREE, "one", b"two");
            r.text("origin", &[1]);
            r.commit("origin", "one", b"two");
            r.text("origin", &[]);
        }),
    ]);
    assert_eq!(told, right);
}

#[test]
fn says_what_a_merge_into_every_commit_would_of_files_moved_added_deleted_and_of_another_kind() {
    let [told, right] = said([
        (true, "a file main renamed after", |r| {
            r.text(TREE, &[1]);
            r.squash_in();
            r.run("origin", "git mv text moved");
        }),
        (false, "a file main renamed before", |r| {
            r.text(TREE, &[1]);
            r.run("origin", "git mv text moved");
            r.commit("origin", "moved", lines(&[1]).as_bytes());
        }),
        (true, "a file the branch renamed", |r| {
            r.run(TREE, "git mv text moved");
            r.commit(TREE, "moved", lines(&[1]).as_bytes());
            r.text("origin", &[9]);
            r.squash_in();
            r.commit("origin", "moved", b"other");
        }),
        (true, "a file added and one deleted", |r| {
            r.run(TREE, "git rm -q one; echo new >new");
            r.text("origin", &[9]);
            r.squash_in();
            r.run("origin", "git rm -q new; echo one >one");
        }),
        (false, "a file added and one deleted, half of it", |r| {
            r.run(TREE, "git rm -q one; echo new >new");
            r.run("origin", "echo new >new");
            r.run("origin", "git rm -q new one");
        }),
        (true, "a mode, after its content", |r| {
            r.text(TREE, &[1]);
            r.run(TREE, "chmod +x text");
            r.text("origin", &[1]);
            r.run("origin", "chmod +x text");
            r.run("origin", "chmod -x text");
        }),
        (true, "a file made a link", |r| {
            r.run(TREE, "ln -sf text one");
            r.text("origin", &[1]);
            r.run("origin", "ln -sf text one");
            r.commit("origin", "text", b"other");
        }),
        // Git keeps main's own, so the tree is as it was, but says that they conflict.
        (false, "a file that isn't text, changed in both", |r| {
            r.commit("origin", "one", b"a\0b");
            r.git(TREE, &["fetch", "--quiet"]);
            r.git(TREE, &["merge", "--quiet", "--no-edit", "origin/trunk"]);
            r.commit(TREE, "one", b"a\0branch");
            r.commit("origin", "one", b"a\0main");
        }),
        (true, "a name that ends as another line would", |r| {
            r.commit("origin", "one\r", b"base");
            r.git(TREE, &["fetch", "--quiet"]);
            r.git(TREE, &["merge", "--quiet", "--no-edit", "origin/trunk"]);
            r.commit(TREE, "one\r", b"two");
            r.write("origin/one", b"base");
            r.write("origin/one\r", b"two");
            r.all("origin");
        }),
        (true, "line ends that a file of the commit's sets", |r| {
            r.git("app", &["config", "merge.renormalize", "true"]);
            r.run(
                "origin",
                "printf 'a\\nb\\n' >ends; echo '# none' >.gitattributes",
            );
            r.git(TREE, &["fetch", "--quiet"]);
            r.git(TREE, &["merge", "--quiet", "--no-edit", "origin/trunk"]);
            r.run(TREE, "printf 'a\\r\\nb\\r\\n' >ends; echo two >one");
            r.run(
                "origin",
                "printf 'a\\nb\\nc\\n' >ends; echo two >one; echo '* text' >.gitattributes",
            );
            r.run("origin", "echo z >one; echo '# none' >.gitattributes");
        }),
        (true, "a folder in a file's place after", |r| {
            r.commit(TREE, "one", b"two");
            r.commit("origin", "one", b"two");
            r.run("origin", "rm one; mkdir one; echo a >one/a");
        }),
    ]);
    assert_eq!(told, right);
}

#[test]
fn says_what_a_merge_into_every_commit_would_where_main_and_the_branch_met_before() {
    let [told, right] = said([
        (true, "main merged into the branch", |r| {
            r.text(TREE, &[1]);
            r.text("origin", &[9]);
            r.git(TREE, &["fetch", "--quiet"]);
            r.git(TREE, &["merge", "--quiet", "--no-edit", "origin/trunk"]);
            r.text(TREE, &[1, 5, 9]);
            r.text("origin", &[1, 5, 9]);
            r.text("origin", &[]);
        }),
        // Only the side's first commit has it, and that isn't after where the branch left main.
        (true, "undone, but on a side of main's", |r| {
            r.git("origin", &["switch", "--quiet", "-c", "side"]);
            r.all("origin");
            r.text("origin", &[1, 3]);
            r.text("origin", &[5]);
            r.git("origin", &["switch", "--quiet", "trunk"]);
            r.text("origin", &[1, 3]);
            r.git(TREE, &["fetch", "--quiet"]);
            r.git(TREE, &["merge", "--quiet", "--no-edit", "origin/trunk"]);
            r.text(TREE, &[3]);
            r.text("origin", &[1, 3, 9]);
            r.git("origin", &["merge", "--quiet", "--no-edit", "side"]);
        }),
        // Main has undone what each base had of its own, though the branch has both.
        (true, "with two bases", |r| {
            r.text(TREE, &[1]);
            r.commit("origin", "one", b"two");
            let (all, part) = r.both();
            r.git(TREE, &["merge", "--quiet", "--no-edit", &all]);
            let app = r.at("app");
            r.git("origin", &["fetch", "--quiet", &app, "LK-1"]);
            r.git("origin", &["merge", "--quiet", "--no-edit", &part]);
            r.commit("origin", "one", b"one");
            r.text("origin", &[]);
        }),
    ]);
    assert_eq!(told, right);
}

#[test]
fn a_branch_is_judged_once_where_the_local_main_branch_is_at_origins() {
    let repo = Repo::with_text();
    let owner = Owner::of(&repo.dir.join(TREE)).unwrap();
    let mains = || at_once(repo.git.main_branch(&owner)).unwrap().commits;
    repo.git("app", &["pull", "--quiet", "--ff-only"]);
    let origins = repo.head("origin");
    assert_eq!(mains(), std::slice::from_ref(&origins));
    repo.commit("app", "two", b"two");
    assert_eq!(mains(), [origins, repo.head("app")]);
}
