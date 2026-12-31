//! A worktree whose branch isn't called what it was made for.

use bazhen_protocol::worktrees::BranchPattern;

use super::*;

const TREE_AT: &str = "trees/LK-1/app";
const BRANCH: &str = "me/LK-1-fix-it";
const RECORD: &str = "refs/bazhen/made/LK-1";

impl Repo {
    /// LK-1's worktree, on `branch` if one is made.
    fn called(&self, branch: &str) -> Wanted {
        Wanted {
            branch: branch.to_owned(),
            ..self.wanted("app")
        }
    }

    /// The same after an agent ran in it.
    fn called_again(&self, branch: &str) -> Wanted {
        Wanted {
            branch: branch.to_owned(),
            ..self.again()
        }
    }

    fn on(&self) -> String {
        self.git(TREE_AT, &["branch", "--show-current"])
    }

    /// Every ref but origin's.
    fn refs(&self) -> Vec<String> {
        let all = self.git("app", &["for-each-ref", "--format=%(refname)"]);
        all.lines()
            .filter(|name| !name.starts_with("refs/remotes/"))
            .map(str::to_owned)
            .collect()
    }

    fn record(&self, bytes: &[u8]) {
        self.write("said", bytes);
        let blob = self.git("app", &["hash-object", "-w", "../said"]);
        self.git("app", &["update-ref", RECORD, &blob]);
    }
}

#[test]
fn a_worktrees_branch_is_called_as_asked_in_its_task_s_folder_and_all_of_it_goes() {
    let repo = Repo::new();
    let before = repo.holds();
    let said = repo.ready(&repo.called(BRANCH)).unwrap();
    assert!(
        said.contains(&format!("on the new branch {BRANCH}, from ")),
        "{said}"
    );
    assert_eq!(repo.on(), BRANCH);
    assert_eq!(
        repo.remove(false).unwrap(),
        format!("Removed {} and its branch {BRANCH}.", repo.at(TREE_AT))
    );
    assert_eq!(repo.holds(), before);
}

#[test]
fn a_worktree_keeps_its_branch_whatever_a_new_one_would_be_called() {
    let repo = Repo::new();
    repo.ready(&repo.called(BRANCH)).unwrap();
    repo.commit(TREE_AT, "work", b"work");
    let said = repo.ready(&repo.called("other/LK-1")).unwrap();
    assert!(said.contains("was there before"), "{said}");
    // Its folder is gone, and git was told of it or not.
    for told in [true, false] {
        if told {
            repo.git("app", &["worktree", "remove", TREE]);
        } else {
            std::fs::remove_dir_all(repo.at(TREE_AT)).unwrap();
            repo.git("app", &["worktree", "prune"]);
        }
        let said = repo.ready(&repo.called_again("other/LK-1")).unwrap();
        assert!(
            said.contains(&format!("on the branch {BRANCH} as it is now.")),
            "{said}"
        );
        assert_eq!(repo.read("trees/LK-1/app/work"), "work");
    }
    let said = repo.remove(true).unwrap();
    assert!(
        said.contains(&format!("Its branch {BRANCH} stays: "))
            && said.ends_with(&format!(" branch -D {BRANCH}")),
        "{said}"
    );
    repo.ready(&repo.called_again("other/LK-1")).unwrap();
    assert_eq!((repo.on().as_str(), repo.refs().len()), (BRANCH, 3));
}

#[test]
fn a_worktree_from_before_goes_with_the_branch_of_its_own_name() {
    let repo = Repo::new();
    repo.first();
    assert_eq!(repo.refs(), ["refs/heads/LK-1", "refs/heads/trunk"]);
    repo.git("app", &["worktree", "remove", TREE]);
    repo.ready(&repo.called_again(BRANCH)).unwrap();
    assert_eq!(repo.on(), "LK-1");
    repo.remove(false).unwrap();
    assert_eq!(repo.refs(), ["refs/heads/trunk"]);
}

#[test]
fn a_branch_of_its_task_s_name_that_isnt_the_worktrees_is_never_touched() {
    let repo = Repo::new();
    repo.git("app", &["branch", "LK-1"]);
    repo.ready(&repo.called(BRANCH)).unwrap();
    repo.remove(false).unwrap();
    assert_eq!(repo.refs(), ["refs/heads/LK-1", "refs/heads/trunk"]);
}

#[test]
fn a_branch_that_was_renamed_or_deleted_stays_so_and_nothing_is_remembered_of_it() {
    let changes: [&[&str]; 2] = [&["branch", "-m", "mine"], &["switch", "-c", "mine"]];
    for change in changes {
        let repo = Repo::new();
        repo.ready(&repo.called(BRANCH)).unwrap();
        repo.git(TREE_AT, change);
        if change[0] == "switch" {
            repo.git("app", &["branch", "-D", BRANCH]);
        }
        let removed = repo.remove(false).unwrap();
        assert_eq!(removed, format!("Removed {}.", repo.at(TREE_AT)));
        assert_eq!(repo.refs(), ["refs/heads/mine", "refs/heads/trunk"]);
    }
}

#[test]
fn where_what_is_remembered_names_no_branch_none_is_deleted() {
    let said: [&[u8]; 4] = [b"", b"LK-1", b"refs/tags/LK-1", b"\xff\xfe"];
    for said in said {
        let repo = Repo::new();
        repo.ready(&repo.called(BRANCH)).unwrap();
        repo.git("app", &["branch", "LK-1"]);
        repo.git("app", &["tag", "LK-1"]);
        repo.record(said);
        let before = repo.refs();
        let removed = repo.remove(false).unwrap();
        assert!(removed.ends_with("so none is deleted."), "{removed}");
        assert_eq!(repo.refs(), before, "{said:?}");
        repo.ready(&repo.called_again("other/LK-1")).unwrap();
        assert_eq!(repo.on(), "other/LK-1", "{said:?}");
    }
}

#[test]
fn a_ref_in_the_place_of_what_is_remembered_has_nothing_it_leads_to_deleted() {
    let repo = Repo::new();
    repo.git("app", &["branch", "theirs"]);
    repo.git("app", &["symbolic-ref", RECORD, "refs/heads/theirs"]);
    let theirs = ["refs/heads/theirs", "refs/heads/trunk"];
    repo.first();
    repo.remove(false).unwrap();
    assert_eq!(repo.refs(), theirs);
    repo.git("app", &["symbolic-ref", RECORD, "refs/heads/theirs"]);
    repo.ready(&repo.called(BRANCH)).unwrap();
    repo.remove(false).unwrap();
    assert_eq!(repo.refs(), theirs);
}

#[test]
fn a_start_cut_off_is_made_anew_on_the_branch_it_would_be_called_now() {
    let repo = Repo::new();
    repo.cut_off();
    repo.git("app", &["branch", "-m", "LK-1", BRANCH]);
    repo.record(format!("refs/heads/{BRANCH}").as_bytes());
    // Below the one that goes first.
    let now = format!("{BRANCH}/now");
    repo.ready(&repo.called(&now)).unwrap();
    assert_eq!(repo.on(), now);
    let refs = [RECORD, &format!("refs/heads/{now}"), "refs/heads/trunk"];
    assert_eq!(repo.refs(), refs);
}

#[test]
fn a_branch_in_the_way_is_named_before_anything_is_made() {
    for (there, says) in [
        (BRANCH, format!("a branch {BRANCH} is there already")),
        (
            "me",
            format!(
                "the branch {BRANCH} can't be made, as there is a branch me: rename that one, or \
                 change [worktrees] branch in config.toml"
            ),
        ),
        (
            "me/LK-1-fix-it/more",
            format!("the branch {BRANCH} can't be made, as there is a branch {BRANCH}/more: "),
        ),
    ] {
        let repo = Repo::new();
        repo.git("app", &["branch", there]);
        repo.git("app", &["branch", "me-too"]);
        // A fetch would leave a trace of its own.
        repo.git("app", &["remote", "set-url", "origin", "/nonexistent/app"]);
        let before = repo.holds();
        let refused = repo.ready(&repo.called(BRANCH)).unwrap_err().to_string();
        assert!(refused.starts_with(&says), "{refused}");
        assert_eq!(repo.holds(), before);
        assert!(!repo.dir.join("trees/LK-1").exists());
    }
}

#[test]
fn a_worktree_that_cant_be_checked_out_leaves_no_branch_and_nothing_remembered() {
    let repo = Repo::new();
    let before = repo.holds();
    let object = repo.git("app", &["rev-parse", "origin/trunk:one"]);
    let (folder, name) = object.split_at(2);
    let object = repo.dir.join(format!("app/.git/objects/{folder}/{name}"));
    std::fs::rename(&object, repo.dir.join("kept")).unwrap();
    let refused = repo.ready(&repo.called(BRANCH));
    assert!(matches!(refused, Err(Error::Git { .. })), "{refused:?}");
    assert_eq!(repo.holds(), before);
}

#[test]
fn a_pattern_is_refused_just_where_git_takes_no_branch_named_by_it() {
    let repo = Repo::new();
    let patterns = [
        "{task}",
        "me/{task}-{slug}",
        "{slug}/{task}",
        "m\u{fc}/{task}",
        "@{task}",
        "me@/{task}",
        "{task}@",
        "{task}!$&'()+,;<=>|\"`%#",
        "refs/{task}",
        "-{task}",
        "a/-{task}",
        ".{task}",
        "a/.b/{task}",
        "{task}.",
        "{task}./b",
        "{task}.lock",
        "a.lock/{task}",
        "a.lockb/{task}",
        "a..b/{task}",
        "/{task}",
        "{task}/",
        "a//{task}",
        "a b{task}",
        "a~{task}",
        "a^{task}",
        "a:{task}",
        "a?{task}",
        "a*{task}",
        "a[{task}",
        "a]{task}",
        "a\\{task}",
        "a\t{task}",
        "a\u{7f}{task}",
    ];
    let differ: Vec<_> = patterns
        .into_iter()
        .filter(|pattern| {
            let name = pattern.replace("{task}", "LK-1").replace("{slug}", "title");
            let args = ["check-ref-format", "--branch", &name];
            let git = at_once(repo.git.git(&repo.at("app"), &args, ASK)).is_ok();
            BranchPattern::parse(pattern).is_ok() != git
        })
        .collect();
    assert_eq!(differ, [] as [&str; 0]);
}
