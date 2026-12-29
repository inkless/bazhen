use super::*;

impl Repo {
    fn place(&self) -> Place {
        Place {
            root: self.at("trees"),
            name: "LK-1".to_owned(),
            folder: "app".to_owned(),
        }
    }

    fn owner(&self) -> Owner {
        Owner::of(&self.dir.join(TREE)).unwrap()
    }

    /// Why the worktree can't go.
    fn keeps(&self) -> Vec<String> {
        let owner = self.owner();
        let main = at_once(self.git.main_branch(&owner)).unwrap();
        at_once(self.git.standing(&self.place(), &owner, &main))
            .unwrap()
            .keeps
    }

    pub(super) fn remove(&self, forced: bool) -> Result<String, Error> {
        self.remove_as(forced, || Ok(()))
    }

    fn remove_as(
        &self,
        forced: bool,
        free: impl FnOnce() -> Result<(), String> + Send,
    ) -> Result<String, Error> {
        let free = async { free() };
        at_once(self.git.remove(&self.place(), &self.owner(), forced, free))
    }

    /// Takes the branch LK-1 into origin's trunk as `how` says.
    fn take_in(&self, how: &[&str]) {
        let from = self.at("app");
        self.git("origin", &["fetch", "--quiet", &from, "LK-1"]);
        self.git(
            "origin",
            &[&["merge", "--quiet"], how, &["FETCH_HEAD"]].concat(),
        );
    }

    /// The same as one commit, as a pull request is squashed.
    fn squash(&self) {
        self.take_in(&["--squash"]);
        self.git("origin", &["commit", "--quiet", "-m", "squashed"]);
    }

    fn there(&self) -> bool {
        self.dir.join(TREE).exists()
    }

    fn branches(&self) -> String {
        self.git("app", &["for-each-ref", "--format=%(refname)"])
    }
}

const TREE: &str = "trees/LK-1/app";

#[test]
fn a_worktree_with_nothing_of_its_own_goes_with_its_branch_and_leaves_nothing() {
    let repo = Repo::new();
    let before = repo.holds();
    repo.first();
    assert_eq!(repo.keeps(), [] as [&str; 0]);
    assert_eq!(
        repo.remove(false).unwrap(),
        format!("Removed {} and its branch LK-1.", repo.at(TREE))
    );
    assert_eq!(repo.holds(), before);
    assert!(!repo.dir.join("trees/LK-1").exists());
}

#[test]
fn a_worktree_goes_once_origins_main_branch_has_its_commits_however_they_were_taken_in() {
    let ways: [fn(&Repo); 4] = [
        |repo| repo.take_in(&["--ff-only"]),
        |repo| {
            repo.commit("origin", "other", b"other");
            repo.take_in(&["--no-ff", "--no-edit"]);
        },
        |repo| {
            repo.commit("origin", "other", b"other");
            repo.squash();
        },
        // The same lines are changed again after.
        |repo| {
            repo.squash();
            repo.commit("origin", "two", b"another");
            repo.commit("origin", "three", b"another");
        },
    ];
    let went = ways.map(|taken_in| {
        let repo = Repo::new();
        repo.first();
        repo.commit(TREE, "two", b"two");
        repo.commit(TREE, "three", b"three");
        let before = repo.keeps();
        taken_in(&repo);
        (
            before,
            repo.keeps(),
            repo.remove(false).is_ok(),
            repo.there(),
        )
    });
    let kept = vec!["trunk doesn't have 2 commits of LK-1".to_owned()];
    assert_eq!(went, [(); 4].map(|()| (kept.clone(), vec![], true, false)));
}

#[test]
fn a_worktree_stays_while_main_has_only_some_of_it() {
    let repo = Repo::new();
    repo.first();
    repo.commit(TREE, "two", b"two");
    repo.squash();
    repo.commit(TREE, "two", b"two and more");
    assert_eq!(repo.keeps(), ["trunk doesn't have 2 commits of LK-1"]);
    let refused = repo.remove(false).unwrap_err().to_string();
    assert_eq!(
        refused,
        format!(
            "{} stays: trunk doesn't have 2 commits of LK-1",
            repo.at(TREE)
        )
    );
    assert!(repo.there());
}

#[test]
fn a_worktree_whose_work_the_local_main_branch_has_goes() {
    let repo = Repo::new();
    repo.first();
    repo.commit(TREE, "two", b"two");
    repo.git("app", &["merge", "--quiet", "--ff-only", "LK-1"]);
    assert_eq!(repo.keeps(), [] as [&str; 0]);
}

#[test]
fn says_everything_a_worktree_holds_that_is_nowhere_else() {
    let repo = Repo::new();
    repo.write("app/.worktreeinclude", b".env\n.other\n");
    repo.write("app/.git/info/exclude", b".env\n.other\nbuilt\n");
    repo.write("app/.env", b"a=1");
    repo.write("app/.other", b"b=1");
    repo.first();
    assert_eq!(repo.keeps(), [] as [&str; 0]);
    repo.write(&format!("{TREE}/.env"), b"a=2");
    repo.write(&format!("{TREE}/built"), b"again any time");
    repo.write(&format!("{TREE}/one"), b"changed");
    repo.write(&format!("{TREE}/new"), b"new");
    repo.git(TREE, &["switch", "--quiet", "--detach"]);
    repo.git(TREE, &["commit", "--quiet", "--allow-empty", "-m", "loose"]);
    repo.git("app", &["worktree", "lock", &repo.at(TREE)]);
    assert_eq!(
        repo.keeps(),
        [
            "git has it locked".to_owned(),
            "2 changes in it aren't committed".to_owned(),
            format!(
                "not the same as in {}, and ignored by git: .env",
                repo.at("app")
            ),
            "trunk doesn't have 1 commit of what is checked out".to_owned(),
        ]
    );
}

#[test]
fn a_worktree_with_a_submodule_checked_out_stays_and_is_asked_nothing_of_it() {
    let repo = Repo::new();
    repo.first();
    let head = repo.head("origin");
    let link = format!("160000,{head},part");
    repo.git(TREE, &["update-index", "--add", "--cacheinfo", &link]);
    repo.git(TREE, &["commit", "--quiet", "-m", "part"]);
    repo.git("app", &["merge", "--quiet", "--ff-only", "LK-1"]);
    std::fs::create_dir_all(repo.dir.join(TREE).join("part")).unwrap();
    assert_eq!(repo.keeps(), [] as [&str; 0]);
    let origin = repo.at("origin");
    repo.git(TREE, &["clone", "--quiet", &origin, "part"]);
    assert_eq!(repo.keeps(), ["a submodule is checked out in it"]);
}

#[test]
fn a_forced_removal_takes_what_is_in_it_and_leaves_a_branch_with_commits_of_its_own() {
    let repo = Repo::new();
    repo.first();
    repo.commit(TREE, "two", b"two");
    repo.write(&format!("{TREE}/one"), b"changed");
    repo.write(&format!("{TREE}/new"), b"new");
    let said = repo.remove(true).unwrap();
    assert!(
        said.contains("Its branch LK-1 stays: trunk doesn't have 1 commit of LK-1."),
        "{said}"
    );
    assert!(!repo.there());
    assert!(repo.branches().contains("refs/heads/LK-1\n"));
}

#[test]
fn a_worktree_somebody_is_in_stays_even_when_forced() {
    let repo = Repo::new();
    repo.first();
    let refused = [false, true].map(|forced| {
        let refused = repo.remove_as(forced, || Err("an agent is in it".to_owned()));
        refused.unwrap_err().to_string()
    });
    let said = format!("{} stays: an agent is in it", repo.at(TREE));
    assert_eq!(refused, [said.clone(), said]);
    assert!(repo.there());
}

#[test]
fn nothing_starts_in_a_worktree_from_when_it_is_asked_who_is_in_it() {
    let repo = Repo::new();
    repo.first();
    let mut starts = Vec::new();
    repo.remove_as(false, || {
        let root = repo.at("trees");
        starts.push(repo.ready(&repo.again()).unwrap_err().to_string());
        let joined = at_once(repo.git.joined(&root, &repo.at(TREE)));
        starts.push(joined.unwrap_err().to_string());
        Ok(())
    })
    .unwrap();
    let said = format!(
        "{} is being made or removed now: try again once that is done",
        repo.at(TREE)
    );
    assert_eq!(starts, [said.clone(), said]);
}

#[test]
fn a_worktree_is_judged_by_what_was_last_fetched_where_origin_cant_be_asked() {
    let repo = Repo::new();
    repo.first();
    repo.commit(TREE, "two", b"two");
    repo.squash();
    repo.git("app", &["fetch", "--quiet"]);
    std::fs::rename(repo.dir.join("origin"), repo.dir.join("away")).unwrap();
    assert_eq!(repo.keeps(), [] as [&str; 0]);
    repo.commit(TREE, "three", b"three");
    let keeps = repo.keeps().join("; ");
    assert!(
        keeps.starts_with(
            "trunk doesn't have 2 commits of LK-1, as far as is known: origin couldn't be asked: "
        ),
        "{keeps}"
    );
}

#[test]
fn a_worktree_of_a_repository_without_an_origin_goes_once_its_main_folder_has_its_work() {
    let repo = Repo::new();
    repo.git("app", &["remote", "remove", "origin"]);
    repo.first();
    repo.commit(TREE, "two", b"two");
    assert_eq!(
        repo.keeps(),
        ["the repository's main folder doesn't have 1 commit of LK-1"]
    );
    repo.git("app", &["merge", "--quiet", "--ff-only", "LK-1"]);
    assert_eq!(repo.keeps(), [] as [&str; 0]);
}

#[test]
fn a_look_leaves_the_repository_as_it_was() {
    let repo = Repo::new();
    repo.first();
    repo.commit("origin", "two", b"two");
    let before = repo.holds();
    repo.keeps();
    assert_eq!(repo.holds(), before);
}

#[test]
fn finds_each_worktree_there_is_below_the_root_and_nothing_else() {
    let repo = Repo::new();
    repo.first();
    repo.write("trees/LK-2/notes", b"");
    repo.write("trees/file", b"");
    std::fs::create_dir_all(repo.dir.join("trees/LK-0/other")).unwrap();
    let other = Place {
        name: "LK-0".to_owned(),
        folder: "other".to_owned(),
        ..repo.place()
    };
    assert_eq!(Place::all(&repo.at("trees")), [other, repo.place()]);
    assert_eq!(Place::all(&repo.at("nowhere")), []);
}

#[test]
fn a_folder_that_is_no_worktree_has_no_owner() {
    let repo = Repo::new();
    repo.write("trees/LK-1/plain/file", b"");
    let of = |at: &str| Owner::of(&repo.dir.join(at)).is_ok();
    repo.first();
    assert_eq!(
        ["trees/LK-1/plain", "app", TREE].map(of),
        [false, false, true]
    );
}

#[test]
fn names_the_first_setting_it_doesnt_know_in_each_file_the_repository_has() {
    let repo = Repo::new();
    repo.first();
    let url = "https://git.example.invalid/app";
    repo.git("app", &["remote", "set-url", "origin", url]);
    let unknown = || at_once(repo.git.unknown_setting(&repo.owner())).unwrap();
    assert_eq!(unknown(), None);
    let files = [
        "app/.git/config",
        "app/.git/config.worktree",
        "app/.git/worktrees/app/config.worktree",
    ];
    let found = files.map(|file| {
        let before = repo.read(file);
        repo.write(
            file,
            format!("{before}[lark \"A.b\"]\n\tSong = 1\n").as_bytes(),
        );
        let found = unknown();
        if before.is_empty() {
            std::fs::remove_file(repo.dir.join(file)).unwrap();
        } else {
            repo.write(file, before.as_bytes());
        }
        found
    });
    assert_eq!(found, [(); 3].map(|()| Some("lark.A.b.song".to_owned())));
    assert_eq!(unknown(), None);
    repo.write(files[0], b"[not a setting");
    assert!(at_once(repo.git.unknown_setting(&repo.owner())).is_err());
}

#[test]
fn a_git_that_takes_a_worktree_away_holds_it_so_nothing_starts_there_though_the_daemon_ended() {
    let repo = Repo::new();
    repo.first();
    let checkout = repo.dir.join(TREE);
    let held = claim::going(&checkout).unwrap().unwrap();
    // It ends once nobody reads what it prints.
    let mut git = Command::new("yes")
        .stdin(held.try_clone().unwrap())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(held);
    let during = repo.ready(&repo.again());
    drop(git.stdout.take());
    git.wait().unwrap();
    assert!(matches!(during, Err(Error::Busy(_))), "{during:?}");
    assert!(repo.ready(&repo.again()).is_ok());
}
