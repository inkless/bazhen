//! A task's worktrees of more than one repository.

use super::*;

impl Repo {
    /// A repository of its own at `name`, with no origin.
    fn another(&self, name: &str) {
        std::fs::create_dir_all(self.dir.join(name)).unwrap();
        self.git(name, &["init", "--quiet", "-b", "trunk"]);
        self.commit(name, "file", name.as_bytes());
    }

    /// The worktree LK-1 gets of the repository `at` is in, below this one's own folder.
    fn beside(&self, at: &str) -> Result<(String, String), Error> {
        let (trees, at) = (self.at("trees"), self.at(at));
        let made = self.git.beside(&trees, "LK-1", "LK-1", &at);
        at_once(made).map(|(folder, said)| {
            let below = format!("{}/", self.dir.display());
            (folder.replace(&below, ""), said.replace(&below, ""))
        })
    }
}

#[test]
fn a_task_gets_a_worktree_of_each_repository_and_the_same_one_when_asked_again() {
    let repo = Repo::new();
    repo.first();
    repo.another("other");
    let folder = "trees/LK-1/other".to_owned();
    let made = "The folder trees/LK-1/other is a git worktree of other, on the new branch LK-1, \
                from the commit checked out in other, as there is no origin.";
    assert_eq!(
        repo.beside("other").unwrap(),
        (folder.clone(), made.to_owned())
    );
    assert_eq!(repo.read("trees/LK-1/other/file"), "other");
    let again = "The folder trees/LK-1/other is a git worktree of other that was there before, on \
                 the branch LK-1.";
    for at in ["other", "trees/LK-1/other"] {
        assert_eq!(repo.beside(at).unwrap(), (folder.clone(), again.to_owned()));
    }
    assert_eq!(repo.beside("app").unwrap().0, "trees/LK-1/app");
}

#[test]
fn a_second_repository_of_the_same_name_gets_a_folder_with_a_number_and_keeps_it() {
    let repo = Repo::new();
    for of in ["one/shop", "two/shop"] {
        repo.another(of);
    }
    assert_eq!(repo.beside("one/shop").unwrap().0, "trees/LK-1/shop");
    assert_eq!(repo.beside("two/shop").unwrap().0, "trees/LK-1/shop-2");
    let first = repo.at("trees/LK-1/shop");
    repo.git("one/shop", &["worktree", "remove", &first]);
    assert_eq!(repo.beside("two/shop").unwrap().0, "trees/LK-1/shop-2");
    assert_eq!(repo.read("trees/LK-1/shop-2/file"), "two/shop");
}

#[test]
fn a_start_goes_on_in_the_worktree_its_task_was_given_with_no_agent_started_there() {
    let repo = Repo::new();
    repo.another("other");
    repo.beside("other").unwrap();
    repo.write("trees/LK-1/other/new", b"new");
    let said = repo.ready(&repo.wanted("other")).unwrap();
    assert!(said.contains("was there before"), "{said}");
    assert_eq!(repo.read("trees/LK-1/other/new"), "new");
}

#[test]
fn a_folder_in_no_repository_gives_no_worktree_and_leaves_nothing() {
    let repo = Repo::new();
    std::fs::create_dir(repo.dir.join("plain")).unwrap();
    let refused = repo.beside("plain");
    assert!(
        matches!(refused, Err(Error::NoRepository(_))),
        "{refused:?}"
    );
    assert!(!repo.dir.join("trees").exists());
}
