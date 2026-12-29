//! What a checkout that failed leaves, and what of it is deleted.

use super::*;

/// Has each `worktree add` fail with a part of the checkout made that git doesn't list.
struct Fails(Arc<dyn RunPort>);

impl RunPort for Fails {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.0.run(argv, timeout)
    }

    fn run_fed<'a>(
        &'a self,
        argv: &'a [String],
        input: &'a str,
        keep: usize,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.0.run_fed(argv, input, keep, timeout)
    }

    fn run_holding<'a>(
        &'a self,
        argv: &'a [String],
        held: std::fs::File,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        if !argv.contains(&"add".to_owned()) {
            return self.0.run_holding(argv, held, timeout);
        }
        let checkout = &argv[argv.len() - 2];
        std::fs::write(format!("{checkout}/one"), "half").unwrap();
        let message = "the disk is full".to_owned();
        Box::pin(std::future::ready(Err(RunError { message })))
    }
}

impl Repo {
    /// A start in LK-1's worktree whose checkout fails.
    fn fail(&self, aside: Aside) {
        let git = Git::new(Arc::new(Fails(Arc::clone(&self.git.run))), aside);
        let refused = at_once(git.ready(&self.wanted("app")));
        let Err(Error::Git { why, .. }) = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(why, "the disk is full");
    }

    /// The names of what is in the folder of LK-1's worktrees, sorted.
    pub(super) fn beside_it(&self) -> Vec<String> {
        let held = std::fs::read_dir(self.dir.join("trees/LK-1"));
        let mut names: Vec<_> = held
            .into_iter()
            .flatten()
            .map(|held| held.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

/// Never runs the work, as a daemon that ends before it does.
fn cut_off(_work: Box<dyn FnOnce() + Send>) -> BoxFuture<'static, ()> {
    Box::pin(std::future::ready(()))
}

fn named(tag: &str) -> String {
    format!(".bazhen-failed-checkout-{tag}")
}

#[test]
fn a_failed_checkout_whose_deletion_is_cut_off_holds_up_no_later_start_which_deletes_it() {
    let repo = Repo::new();
    repo.fail(cut_off);
    let left = repo.beside_it();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(crate::leftover::is_name(&left[0]), "{left:?}");
    assert_eq!(Place::all(&repo.at("trees")), []);
    repo.first();
    assert_eq!(repo.beside_it(), ["app"]);
    assert_eq!(repo.read("trees/LK-1/app/one"), "one");
}

#[test]
fn a_leftover_goes_with_the_worktree_that_is_removed_beside_it() {
    let repo = Repo::new();
    repo.first();
    let [ours, theirs] = ["0123456789abcdef", "0123"].map(named);
    for name in [&ours, &theirs] {
        repo.write(&format!("trees/LK-1/{name}/one"), b"half");
    }
    repo.remove(false).unwrap();
    assert_eq!(repo.beside_it(), [theirs]);
}

#[test]
fn deletes_only_a_folder_of_exactly_the_name_a_failed_checkout_is_given_and_through_no_link() {
    let repo = Repo::new();
    let mut theirs = [
        ".bazhen-failed-checkout".to_owned(),
        named(""),
        named("0123"),
        named("0123456789abcdeF"),
        named("0123456789abcdeg"),
        named("0123456789abcdef0"),
        named("0123456789abcdef.old"),
        format!("my{}", named("0123456789abcdef")),
    ];
    for name in &theirs {
        repo.write(&format!("trees/LK-1/{name}/notes"), b"theirs");
    }
    theirs.sort();
    let [ours, link, file] = ["a", "b", "c"].map(|digit| named(&digit.repeat(16)));
    repo.write(&format!("trees/LK-1/{ours}/one"), b"half");
    repo.write("mine/notes", b"theirs");
    std::os::unix::fs::symlink(repo.at("mine"), repo.at(&format!("trees/LK-1/{link}"))).unwrap();
    repo.write(&format!("trees/LK-1/{file}"), b"theirs");
    let places = Place::all(&repo.at("trees"));
    repo.first();
    let mut stay = [&theirs[..], &[link, file, "app".to_owned()]].concat();
    stay.sort();
    assert_eq!(repo.beside_it(), stay);
    let read = |name: &String| repo.read(&format!("trees/LK-1/{name}/notes"));
    assert!(theirs.iter().all(|name| read(name) == "theirs"));
    assert_eq!(repo.read("mine/notes"), "theirs");
    let listed: Vec<_> = places.into_iter().map(|place| place.folder).collect();
    assert_eq!(listed, theirs);
}

#[test]
fn a_failed_checkout_that_cant_be_moved_is_deleted_where_it_is() {
    let repo = Repo::new();
    // Nothing is moved through a link.
    std::fs::create_dir_all(repo.at("disk")).unwrap();
    std::fs::create_dir_all(repo.at("trees")).unwrap();
    std::os::unix::fs::symlink(repo.at("disk"), repo.at("trees/LK-1")).unwrap();
    repo.fail(|work| {
        work();
        Box::pin(std::future::ready(()))
    });
    assert_eq!(repo.beside_it(), Vec::<String>::new());
    assert!(repo.dir.join("trees/LK-1").is_symlink());
}
