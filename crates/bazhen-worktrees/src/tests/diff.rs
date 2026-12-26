use std::fs::File;
use std::time::{Duration, SystemTime};

use super::*;
use crate::diff::shown;
use crate::{Changed, How};

impl Repo {
    fn changed(&self, at: &str) -> Vec<Changed> {
        let scratch = self.dir.join("looks");
        let checkout = at_once(self.git.checkout(&self.at(at))).unwrap().unwrap();
        let changed = at_once(self.git.diff(&checkout, &scratch)).unwrap();
        let left = std::fs::read_dir(&scratch).unwrap().count();
        assert_eq!(left, 0, "a look leaves nothing behind");
        changed
    }

    fn paths(&self, at: &str) -> Vec<String> {
        let changed = self.changed(at).into_iter();
        changed.map(|file| file.path).collect()
    }

    /// A commit of somebody else's on `origin`'s main branch, fetched into `app`.
    fn others(&self, name: &str) {
        self.commit("origin", name, b"theirs");
        self.git("app", &["fetch", "--quiet"]);
    }
}

fn of<'a>(changed: &'a [Changed], path: &str) -> &'a Changed {
    changed.iter().find(|file| file.path == path).unwrap()
}

fn hex(id: &str) -> Vec<u8> {
    let digits = id.as_bytes().chunks(2);
    digits
        .map(|two| u8::from_str_radix(std::str::from_utf8(two).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn tells_each_file_that_changed_committed_or_not_with_its_lines_and_its_part_of_the_diff() {
    let repo = Repo::new();
    let long: Vec<_> = (0..40).map(|n| format!("line {n}")).collect();
    let long = long.join("\n");
    for (name, bytes) in [
        ("edited", &b"a\nb\n"[..]),
        ("gone", b"x\n"),
        ("moved", long.as_bytes()),
        ("picture", b"\0\x01"),
        ("run.sh", b"#!\n"),
        ("link", b"t\n"),
    ] {
        repo.commit("app", name, bytes);
    }
    repo.git("app", &["push", "--quiet", "origin", "HEAD:refs/heads/x"]);
    repo.git("app", &["update-ref", "refs/remotes/origin/HEAD", "HEAD"]);
    repo.git("app", &["checkout", "--quiet", "-b", "LK-1"]);
    repo.commit("app", "committed", b"c\n");
    repo.write("app/edited", b"a\nB\n");
    repo.write("app/picture", b"\0\x02");
    repo.write("app/odd \"n\t\u{e9}\".txt", b"o\n");
    repo.write("app/:(top)*", b"m\n");
    repo.write("app/latin", b"caf\xe9\n");
    let app = repo.dir.join("app");
    std::fs::remove_file(app.join("gone")).unwrap();
    std::fs::rename(app.join("moved"), app.join("there")).unwrap();
    std::fs::remove_file(app.join("link")).unwrap();
    std::os::unix::fs::symlink("edited", app.join("link")).unwrap();
    let executable = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(app.join("run.sh"), executable).unwrap();

    let changed = repo.changed("app");
    let told: Vec<_> = changed
        .iter()
        .map(|file| (file.path.as_str(), file.how.clone(), file.lines))
        .collect();
    assert_eq!(
        told,
        [
            (":(top)*", How::Added, Some((1, 0))),
            ("committed", How::Added, Some((1, 0))),
            ("edited", How::Modified, Some((1, 1))),
            ("gone", How::Deleted, Some((0, 1))),
            ("latin", How::Added, Some((1, 0))),
            ("link", How::Modified, Some((1, 1))),
            ("odd \"n\t\u{e9}\".txt", How::Added, Some((1, 0))),
            ("picture", How::Modified, None),
            ("run.sh", How::Modified, Some((0, 0))),
            ("there", How::Renamed("moved".to_owned()), Some((0, 0))),
        ]
    );
    let text = |path| of(&changed, path).text.as_deref().unwrap_or_default();
    assert!(text("edited").starts_with("diff --git a/edited b/edited\n"));
    assert!(text("edited").ends_with("@@ -1,2 +1,2 @@\n a\n-b\n+B\n"));
    assert!(text("latin").ends_with("+caf\u{fffd}\n"));
    assert_eq!(text("link").matches("diff --git ").count(), 2);
    assert!(text("run.sh").contains("new mode 100755"));
    assert_eq!(of(&changed, "picture").text, None);
}

#[test]
fn passes_over_what_is_ignored_and_other_repositories_below_and_keeps_the_index_as_it_was() {
    let repo = Repo::new();
    repo.write("app/.git/info/exclude", b"*.log\n");
    repo.write("app/.gitignore", b"/built\n");
    repo.write("home.ignore", b"*.tmp\n");
    let ignore = repo.at("home.ignore");
    repo.git("app", &["config", "core.excludesFile", &ignore]);
    for name in ["a.log", "built", "a.tmp", "kept"] {
        repo.write(&format!("app/{name}"), b"x");
    }
    repo.git("app", &["init", "--quiet", "below"]);
    repo.write("app/below/file", b"x");
    let index = std::fs::read(repo.dir.join("app/.git/index")).unwrap();
    assert_eq!(repo.paths("app"), [".gitignore", "kept"]);
    let after = std::fs::read(repo.dir.join("app/.git/index")).unwrap();
    assert_eq!(after, index);
}

#[test]
fn tells_a_file_edited_to_the_same_size_in_the_second_it_was_put_in_the_index() {
    let repo = Repo::new();
    let blob = |rev: &str| hex(&repo.git("app", &["rev-parse", rev]));
    let committed = blob("HEAD:one");
    // Not of this second, which a copy made now could have too.
    let edited_at = SystemTime::now() - Duration::from_mins(1);
    let dated = |name: &str| {
        let file = File::options().write(true).open(repo.dir.join(name));
        file.unwrap().set_modified(edited_at).unwrap();
    };
    repo.write("app/one", b"two");
    dated("app/one");
    repo.git("app", &["add", "one"]);
    let edited = blob(":one");
    // The index as such an edit leaves it: the times are the edited file's, the content the one
    // before. Only the index's own time says that it may be wrong.
    let index = repo.dir.join("app/.git/index");
    let mut held = std::fs::read(&index).unwrap();
    let mut parts = held.windows(edited.len());
    let said = parts.position(|part| part == edited).unwrap();
    held[said..said + edited.len()].copy_from_slice(&committed);
    std::fs::write(&index, held).unwrap();
    dated("app/.git/index");
    assert_eq!(repo.paths("app"), ["one"]);
    // A new file has the look's index written again.
    repo.write("app/new", b"n\n");
    assert_eq!(repo.paths("app"), ["new", "one"]);
}

#[test]
fn compares_with_where_the_branch_left_origins_main_branch_or_was_made_if_that_is_nearer() {
    let repo = Repo::new();
    repo.git("app", &["checkout", "--quiet", "-b", "LK-1"]);
    repo.commit("app", "mine", b"m");
    assert_eq!(repo.paths("app"), ["mine"]);
    // From another's work, which origin's main branch doesn't have.
    repo.git("app", &["checkout", "--quiet", "-b", "LK-2"]);
    repo.commit("app", "mine-too", b"m");
    assert_eq!(repo.paths("app"), ["mine-too"]);
    // As Bazhen makes one.
    repo.git("app", &["update-ref", "refs/heads/LK-3", "HEAD", ""]);
    repo.git("app", &["checkout", "--quiet", "LK-3"]);
    repo.commit("app", "last", b"l");
    assert_eq!(repo.paths("app"), ["last"]);
    // Onto a main branch that has moved on since the branch was made.
    repo.others("theirs");
    repo.git("app", &["checkout", "--quiet", "LK-1"]);
    repo.git("app", &["rebase", "--quiet", "origin/HEAD"]);
    assert_eq!(repo.paths("app"), ["mine"]);
}

#[test]
fn tells_what_isnt_pushed_on_the_main_branch_and_what_isnt_committed_where_there_is_no_origin() {
    let repo = Repo::new();
    assert_eq!(repo.paths("app"), [""; 0]);
    repo.commit("app", "unpushed", b"u");
    repo.write("app/new", b"n");
    assert_eq!(repo.paths("app"), ["new", "unpushed"]);
    repo.commit("origin", "two", b"2");
    repo.write("origin/new", b"n");
    assert_eq!(repo.paths("origin"), ["new"]);
    repo.git("origin", &["checkout", "--quiet", "--detach"]);
    assert_eq!(repo.paths("origin"), ["new"]);
}

#[test]
fn tells_every_file_of_a_repository_without_a_commit_and_nothing_of_a_folder_in_none() {
    let repo = Repo::new();
    repo.git(".", &["init", "--quiet", "fresh"]);
    repo.write("fresh/a", b"a\n");
    assert_eq!(repo.paths("fresh"), ["a"]);
    std::fs::create_dir(repo.dir.join("plain")).unwrap();
    assert_eq!(at_once(repo.git.checkout(&repo.at("plain"))).unwrap(), None);
}

#[test]
fn finds_the_whole_checkout_from_a_folder_in_it_a_worktrees_too() {
    let repo = Repo::new();
    let tree = repo.at("tree");
    repo.git("app", &["worktree", "add", "--quiet", "-b", "LK-1", &tree]);
    repo.write("tree/sub/new", b"n");
    let checkout = at_once(repo.git.checkout(&repo.at("tree/sub"))).unwrap();
    let checkout = checkout.unwrap();
    assert_eq!((checkout.folder, checkout.name), (tree, "app".to_owned()));
    assert_eq!(repo.paths("tree/sub"), ["sub/new"]);
}

#[test]
fn runs_git_with_the_repositorys_own_programs_off() {
    let repo = Repo::new();
    repo.commit("app", "file", b"a\n");
    let ran = repo.at("ran");
    let program = repo.at("program");
    repo.write(
        "program",
        format!("#!/bin/sh\necho ran >> {ran}\ncat\n").as_bytes(),
    );
    let executable = || std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&program, executable()).unwrap();
    for name in [
        "filter.one.clean",
        "filter.one.smudge",
        "filter.two.process",
        "diff.external",
        "diff.one.command",
        "diff.one.textconv",
        "core.fsmonitor",
        "core.pager",
    ] {
        repo.git("app", &["config", name, &program]);
    }
    repo.write(
        "app/.gitattributes",
        b"file filter=one diff=one\nnew filter=two\n",
    );
    let hook = repo.dir.join("app/.git/hooks/post-index-change");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::copy(&program, hook).unwrap();
    repo.write("app/file", b"b\n");
    repo.write("app/new", b"n\n");
    assert_eq!(repo.paths("app"), [".gitattributes", "file", "new"]);
    assert_eq!(repo.read("ran"), "");
    // The same folder has a plain git run them.
    let mut plain = Command::new("git");
    plain.args(["-C", &repo.at("app"), "diff", "HEAD"]);
    assert!(plain.output().unwrap().status.success());
    assert_ne!(repo.read("ran"), "");
}

#[test]
fn leaves_out_the_text_of_a_file_that_is_too_large_and_of_those_past_what_is_shown_in_all() {
    let repo = Repo::new();
    let of_size = |size: usize| "0123456\n".repeat(size / 8);
    repo.write("app/a-large", of_size(300 << 10).as_bytes());
    for name in ["b", "c", "d", "e", "f", "g"] {
        repo.write(&format!("app/{name}"), of_size(200 << 10).as_bytes());
    }
    let changed = repo.changed("app");
    let told: Vec<_> = changed
        .iter()
        .map(|file| (file.path.as_str(), file.text.is_some()))
        .collect();
    let shown = [("b", true), ("c", true), ("d", true), ("e", true)];
    assert_eq!(told[0], ("a-large", false));
    assert_eq!(told[1..5], shown);
    assert_eq!(told[5..], [("f", false), ("g", false)]);
    assert_eq!(changed[0].lines, Some((38_400, 0)));
}

#[test]
fn still_shows_the_small_files_beside_ones_git_has_too_much_to_say_of() {
    let repo = Repo::new();
    let huge = "0123456\n".repeat((KEEP / 8) + 1);
    repo.write("app/huge [1] \"*\"", huge.as_bytes());
    repo.write("app/huge 1", b"small\n");
    repo.write("app/one-line", "x".repeat(KEEP).as_bytes());
    let changed = repo.changed("app");
    let told: Vec<_> = changed
        .iter()
        .map(|file| (file.path.as_str(), file.lines, file.text.is_some()))
        .collect();
    let lines = (KEEP as u64 / 8) + 1;
    assert_eq!(
        told,
        [
            ("huge 1", Some((1, 0)), true),
            ("huge [1] \"*\"", Some((lines, 0)), false),
            ("one-line", Some((1, 0)), false),
        ]
    );
}

#[test]
fn reads_no_answer_of_gits_that_is_cut_off_or_has_a_part_too_few_or_too_many() {
    let part = |name: &str| format!("diff --git a/{name} b/{name}\n--- a/{name}\n");
    let states = ":100644 100644 1 2 M\0a\0:100644 100644 1 2 R100\0b\0c\0";
    let counts = "1\t2\ta\0".to_owned() + "0\t0\t\0b\0c\0";
    let files = shown(&format!("{states}{counts}\0{}{}", part("a"), part("c"))).unwrap();
    let paths: Vec<_> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["a", "c"]);
    assert_eq!(files[1].text, Some(part("c")));
    for texts in [part("a"), part("a").repeat(3), "else".to_owned()] {
        assert!(
            shown(&format!("{states}{counts}\0{texts}")).is_err(),
            "{texts}"
        );
    }
    let head = format!("{states}{counts}");
    for (end, _) in head.char_indices().skip(1) {
        let (cut, _) = head.split_at(end);
        assert!(shown(cut).is_err(), "{cut:?}");
    }
    assert_eq!(shown("").unwrap(), []);
}
