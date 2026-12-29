//! Which repository a folder is in, as its worktrees' own files name it.

use super::*;

#[test]
fn a_repository_is_the_same_from_its_folder_one_within_and_its_worktrees_bare_or_by_a_link() {
    let repo = Repo::new();
    repo.write("app/deep/within/file", b"");
    repo.git(".", &["clone", "--quiet", "--bare", "app", "bare"]);
    std::os::unix::fs::symlink(".", repo.dir.join("link")).unwrap();
    for (of, shared, within) in [
        ("app", "app/.git", "app/deep/within"),
        ("bare", "bare", "bare/refs"),
    ] {
        let tree = format!("trees/LK-1/{of}");
        // Made by a path with a link in it, which git may keep.
        let by_link = repo.at(&format!("link/{tree}"));
        let add = ["worktree", "add", "--quiet", "-b", "LK-1", &by_link];
        repo.git(&format!("link/{of}"), &add);
        let shared = repo.at(shared);
        for at in [of, within, tree.as_str()] {
            for at in [repo.at(at), repo.at(&format!("link/{at}"))] {
                let found = at_once(repo.git.shared_by(&at)).unwrap();
                assert_eq!(found.as_ref(), Some(&shared), "{at}");
            }
        }
        for tree in [repo.dir.join(&tree), by_link.into()] {
            assert_eq!(Owner::of(&tree).unwrap().shared, shared);
        }
    }
}

#[test]
fn a_folder_in_no_repository_has_none_and_one_that_isnt_there_is_an_error() {
    let repo = Repo::new();
    let of = |at: &str| at_once(repo.git.shared_by(&repo.at(at)));
    assert_eq!(
        [of("."), of("app")].map(Result::unwrap),
        [None, Some(repo.at("app/.git"))]
    );
    assert!(of("nowhere").is_err());
}
