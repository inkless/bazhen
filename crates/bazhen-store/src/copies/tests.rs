use std::os::unix::fs::symlink;

use super::*;
use crate::testing::TempDir;
use crate::{Migration, Store};

const fn migration(name: &'static str, sql: &'static str) -> Migration {
    Migration {
        name,
        sql,
        run: None,
    }
}

/// Five upgrades in a row, the first making the table the rest are told apart by.
const STEPS: [Migration; 5] = [
    migration(
        "2026-01-01-a",
        "CREATE TABLE a (word TEXT) STRICT; INSERT INTO a VALUES ('first');",
    ),
    migration("2026-01-02-b", "CREATE TABLE b (id INTEGER) STRICT;"),
    migration("2026-01-03-c", "CREATE TABLE c (id INTEGER) STRICT;"),
    migration("2026-01-04-d", "CREATE TABLE d (id INTEGER) STRICT;"),
    migration("2026-01-05-e", "CREATE TABLE e (id INTEGER) STRICT;"),
];

const FAILS: Migration = migration("2026-01-09-fails", "SELECT * FROM nowhere;");

fn ran_by(path: &Path) -> Result<BTreeSet<String>, OpenError> {
    held_by(path).map(|(_, ran)| ran)
}

fn made(path: &Path) -> Vec<PathBuf> {
    Copies::of(path).unwrap().made().unwrap()
}

fn upgrade(path: &Path, steps: usize) {
    drop(Store::open_with(path, &STEPS[..steps]).unwrap());
}

fn names_of(steps: usize) -> BTreeSet<String> {
    STEPS[..steps].iter().map(|m| m.name.to_owned()).collect()
}

/// What each copy of the database at `path` held, newest first: how many migrations it had run,
/// and its words.
fn held(path: &Path) -> Vec<(usize, Vec<String>)> {
    made(path)
        .iter()
        .map(|copy| (ran_by(copy).unwrap().len(), words(copy)))
        .collect()
}

fn write_word(path: &Path, word: &str) {
    Connection::open(path)
        .unwrap()
        .execute("INSERT INTO a VALUES (?1)", [word])
        .unwrap();
}

/// `words`, as [`held`] gives them.
fn all(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

fn words(path: &Path) -> Vec<String> {
    Connection::open(path)
        .unwrap()
        .prepare("SELECT word FROM a ORDER BY word")
        .unwrap()
        .query_map((), |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn copies_all_the_database_held_its_write_ahead_log_included_before_a_migration_runs() {
    let dir = TempDir::new("copy-whole");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    // Left open, so what it wrote stays in the log alone.
    let writer = Connection::open(&path).unwrap();
    writer
        .execute_batch("PRAGMA wal_autocheckpoint = 0; INSERT INTO a VALUES ('logged');")
        .unwrap();
    let logged = std::fs::metadata(dir.db("a.db-wal")).unwrap().len();
    upgrade(&path, 2);
    let copies = made(&path);
    assert_eq!((logged > 0, copies.len()), (true, 1));
    assert_eq!(
        (ran_by(&copies[0]).unwrap(), words(&copies[0])),
        (names_of(1), vec!["first".to_owned(), "logged".to_owned()])
    );
}

#[test]
fn makes_a_copy_only_its_user_can_read_and_leaves_no_partial_one() {
    let dir = TempDir::new("copy-private");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    std::fs::write(dir.db("a-before-upgrade.partial"), "a killed start's").unwrap();
    upgrade(&path, 2);
    let mode = std::fs::metadata(&made(&path)[0])
        .unwrap()
        .permissions()
        .mode();
    let mut left: Vec<_> = std::fs::read_dir(dir.db(""))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    left.sort();
    assert_eq!(
        (mode & 0o777, left),
        (0o600, vec![made(&path)[0].clone(), path])
    );
}

#[test]
fn an_ordinary_start_removes_the_partial_copy_a_killed_one_left() {
    let dir = TempDir::new("copy-partial");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    let left = [
        "a-before-upgrade.partial",
        "a-before-upgrade.partial-journal",
    ];
    for name in left {
        std::fs::write(dir.db(name), "a killed start's").unwrap();
    }
    upgrade(&path, 1);
    assert_eq!(left.map(|name| dir.db(name).exists()), [false, false]);
}

#[test]
fn runs_no_migration_on_a_database_another_process_upgraded_after_it_was_read() {
    let dir = TempDir::new("copy-raced");
    let path = dir.db("a.db");
    let mut store = Store::open_with(&path, &STEPS[..2]).unwrap();
    let raced = store.ready(&STEPS[..3], &names_of(1));
    assert!(
        matches!(raced, Err(OpenError::UpgradedMeanwhile)),
        "{raced:?}"
    );
    drop(store);
    assert_eq!(ran_by(&path).unwrap(), names_of(2));
}

#[test]
fn keeps_the_copy_from_before_an_upgrade_that_took_four_starts() {
    let dir = TempDir::new("copy-four-starts");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    // Each start gets one migration further than the last.
    for steps in 2..=4 {
        let mut reached = STEPS[..steps].to_vec();
        reached.push(FAILS);
        assert!(Store::open_with(&path, &reached).is_err());
        assert_eq!(ran_by(&path).unwrap(), names_of(1));
    }
    upgrade(&path, 5);
    assert_eq!(held(&path), [(1, all(&["first"]))]);
}

#[test]
fn makes_no_copy_of_a_new_database_an_upgraded_one_or_a_newer_builds() {
    let dir = TempDir::new("copy-none");
    let path = dir.db("a.db");
    upgrade(&path, 2);
    upgrade(&path, 2);
    let refused = Store::open_with(&path, &[STEPS[0], STEPS[2]]);
    assert!(
        matches!(&refused, Err(OpenError::SchemaTooNew(_))),
        "{refused:?}"
    );
    assert_eq!(made(&path), [] as [PathBuf; 0]);
}

#[test]
fn runs_no_migration_when_the_copy_cant_be_made() {
    let dir = TempDir::new("copy-fails");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    let partial = dir.db("a-before-upgrade.partial");
    std::fs::create_dir(&partial).unwrap();
    let refused = Store::open_with(&path, &STEPS[..2]);
    assert!(
        matches!(&refused, Err(OpenError::NotCopied { path: at, reason })
            if *at == path && reason.contains("a-before-upgrade.partial")),
        "{refused:?}"
    );
    assert_eq!(
        (ran_by(&path).unwrap(), partial.is_dir()),
        (names_of(1), true)
    );
}

#[test]
fn keeps_the_last_three_copies_and_every_file_that_only_looks_like_one() {
    let dir = TempDir::new("copy-three");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    let others = [
        "a-before-upgrade-20200101T000000000Z.db.bak",
        "a-before-upgrade-mine.db",
        "a-before-upgrade-20200101T00000000xZ.db",
        "b-before-upgrade-20200101T000000000Z.db",
    ]
    .map(|name| dir.db(name));
    for other in &others {
        std::fs::write(other, "").unwrap();
    }
    let link = dir.db("a-before-upgrade-20200101T000000001Z.db");
    symlink(&others[0], &link).unwrap();
    let folder = dir.db("a-before-upgrade-20200101T000000002Z.db");
    std::fs::create_dir(&folder).unwrap();
    for steps in 2..=5 {
        write_word(&path, &format!("on {}", steps - 1));
        upgrade(&path, steps);
    }
    assert_eq!(
        held(&path),
        [
            (4, all(&["first", "on 1", "on 2", "on 3", "on 4"])),
            (3, all(&["first", "on 1", "on 2", "on 3"])),
            (2, all(&["first", "on 1", "on 2"])),
        ]
    );
    assert!(others.iter().all(|other| other.exists()));
    assert!(link.is_symlink() && folder.is_dir());
}

#[test]
fn removes_no_older_copy_when_a_migration_fails_and_leaves_one_however_often_it_does() {
    let dir = TempDir::new("copy-failing");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    for steps in 2..=4 {
        write_word(&path, &format!("on {}", steps - 1));
        upgrade(&path, steps);
    }
    let failing = [STEPS[0], STEPS[1], STEPS[2], STEPS[3], FAILS];
    for word in ["once", "then again"] {
        write_word(&path, word);
        let failed = Store::open_with(&path, &failing);
        assert!(
            matches!(&failed, Err(OpenError::NotUpgraded { copy, .. }) if *copy == made(&path)[0]),
            "{failed:?}"
        );
    }
    assert_eq!(
        held(&path),
        [
            (
                4,
                all(&["first", "on 1", "on 2", "on 3", "once", "then again"])
            ),
            (3, all(&["first", "on 1", "on 2", "on 3"])),
            (2, all(&["first", "on 1", "on 2"])),
            (1, all(&["first", "on 1"])),
        ]
    );
}

#[test]
fn keeps_and_goes_back_to_this_hosts_copy_when_another_hosts_ran_the_same_migrations() {
    const NEWER: Migration = migration(
        "2999-01-01-newer",
        "CREATE TABLE newer (id INTEGER) STRICT;",
    );
    let dir = TempDir::new("copy-hosts");
    let path = dir.db("a.db");
    let newer: Vec<_> = MIGRATIONS.iter().copied().chain([NEWER]).collect();
    let upgraded = || {
        let host = Store::open(&path).unwrap().host_id().cloned();
        drop(Store::open_with(&path, &newer).unwrap());
        host.map(|id| id.as_str().to_owned())
    };
    let ours = upgraded();
    let copy = made(&path);
    // The database aside, and a build started before the copy was put in its place.
    std::fs::rename(&path, dir.db("aside.db")).unwrap();
    let empty = upgraded();
    let hosts = || -> Vec<_> {
        made(&path)
            .iter()
            .map(|copy| held_by(copy).unwrap().0)
            .collect()
    };
    assert_eq!(hosts(), [empty.clone(), ours.clone()]);
    // Three more upgrades of the other host's: its copies alone make room for one another.
    let mut later = newer.clone();
    for name in ["2999-01-02-x", "2999-01-03-y", "2999-01-04-z"] {
        later.push(migration(name, "SELECT 1;"));
        drop(Store::open_with(&path, &later).unwrap());
    }
    assert_eq!(hosts(), [empty.clone(), empty.clone(), empty, ours]);
    std::fs::rename(dir.db("aside.db"), &path).unwrap();
    assert_eq!(copy_to_go_back_to(&path, &[]).as_ref(), copy.first());
}

#[test]
fn makes_the_copy_where_the_folder_cant_be_flushed() {
    let dir = TempDir::new("copy-unflushed");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    let copy = dir.db("copy.db");
    let written = write(
        &Connection::open(&path).unwrap(),
        &dir.db("partial"),
        &copy,
        &dir.db("no-such-folder"),
    );
    assert_eq!((written, words(&copy)), (Ok(()), all(&["first"])));
}

#[test]
fn follows_no_link_at_the_partial_copys_name() {
    let dir = TempDir::new("copy-link");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    let theirs = dir.db("theirs");
    std::fs::write(&theirs, "theirs").unwrap();
    let partial = dir.db("a-before-upgrade.partial");
    symlink(&theirs, &partial).unwrap();
    let refused = Store::open_with(&path, &STEPS[..2]);
    assert!(
        matches!(&refused, Err(OpenError::NotCopied { .. })),
        "{refused:?}"
    );
    assert_eq!(
        (
            std::fs::read_to_string(&theirs).unwrap(),
            partial.is_symlink(),
            made(&path)
        ),
        ("theirs".to_owned(), true, vec![])
    );
}

#[test]
fn keeps_the_copy_just_made_when_the_clock_was_set_back() {
    let dir = TempDir::new("copy-clock");
    let path = dir.db("a.db");
    upgrade(&path, 1);
    for n in 0..3 {
        std::fs::copy(
            &path,
            dir.db(&format!("a-before-upgrade-2999010{n}T000000000Z.db")),
        )
        .unwrap();
    }
    // Upgraded unseen, so the three stay copies of another version.
    let aside = dir.db("aside.db");
    std::fs::rename(&path, &aside).unwrap();
    upgrade(&aside, 2);
    std::fs::rename(&aside, &path).unwrap();
    upgrade(&path, 3);
    let steps: Vec<_> = held(&path).into_iter().map(|(steps, _)| steps).collect();
    assert_eq!(steps, [1, 1, 2]);
}

#[test]
fn goes_back_to_the_newest_copy_this_build_can_open() {
    const NEWER: Migration = migration(
        "2999-01-01-newer",
        "CREATE TABLE newer (id INTEGER) STRICT;",
    );
    const NEWEST: Migration = migration(
        "2999-01-02-newest",
        "CREATE TABLE newest (id INTEGER) STRICT;",
    );
    let dir = TempDir::new("copy-back");
    let path = dir.db("a.db");
    let before = Store::open(&path).unwrap();
    let host = before.host_id().cloned();
    drop(before);
    assert_eq!(copy_to_go_back_to(&path, &[]), None);
    let mut later = MIGRATIONS.to_vec();
    for newer in [NEWER, NEWEST] {
        later.push(newer);
        drop(Store::open_with(&path, &later).unwrap());
    }
    std::fs::write(
        dir.db("a-before-upgrade-29990101T000000000Z.db"),
        "no database",
    )
    .unwrap();
    assert!(matches!(
        Store::open(&path),
        Err(OpenError::SchemaTooNew(_))
    ));

    let copy = copy_to_go_back_to(&path, &[]).unwrap();
    assert_eq!(made(&path).iter().position(|c| *c == copy), Some(2));
    // As the message says to: the database aside, the copy in its place.
    std::fs::rename(&path, dir.db("aside.db")).unwrap();
    std::fs::copy(&copy, &path).unwrap();
    let back = Store::open(&path).unwrap();
    assert_eq!(back.host_id().cloned(), host);
}

#[test]
fn says_what_a_start_would_make_of_a_database_that_another_has_open() {
    let dir = TempDir::new("copy-fit");
    let path = dir.db("a.db");
    assert_eq!(fit(&path, &[]).unwrap(), Fit::New);
    // As a first start leaves it that ended before it made anything.
    std::fs::write(&path, "").unwrap();
    assert_eq!(fit(&path, &[]).unwrap(), Fit::New);
    let (last, before) = MIGRATIONS.split_last().unwrap();
    drop(Store::open_with(&path, before).unwrap());
    let changes = fit(&path, &[]).unwrap();
    let open = Store::open(&path).unwrap();
    let opens = fit(&path, &[]).unwrap();
    drop(open);
    let newer: Vec<_> = MIGRATIONS
        .iter()
        .copied()
        .chain([migration("2999-01-01-newer", "SELECT 1;")])
        .collect();
    drop(Store::open_with(&path, &newer).unwrap());
    assert_eq!(
        (changes, opens, fit(&path, &[]).unwrap()),
        (Fit::Changes, Fit::Opens, Fit::TooNew),
        "{}",
        last.name
    );
    std::fs::write(&path, "no database").unwrap();
    assert!(fit(&path, &[]).is_err());
}

const NEWER: Migration = migration(
    "2999-01-01-newer",
    "CREATE TABLE newer (word TEXT) STRICT; INSERT INTO newer VALUES ('first');",
);

/// A database that a newer build changed, after a copy, and left as by a crash: what it wrote last,
/// `last`, is in the log alone. The database, and the copy.
fn crashed(dir: &TempDir) -> (PathBuf, PathBuf) {
    let path = dir.db("a.db");
    drop(Store::open(&path).unwrap());
    let later = [MIGRATIONS, &[NEWER]].concat();
    drop(Store::open_with(&path, &later).unwrap());
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    db.execute("INSERT INTO newer VALUES ('last')", ()).unwrap();
    // The files as they are now, put back once SQLite has closed them its own way.
    let left = ["a.db", "a.db-wal", "a.db-shm"].map(|name| dir.db(name));
    let held = left.each_ref().map(|file| std::fs::read(file).unwrap());
    drop(db);
    for (file, held) in left.iter().zip(held) {
        std::fs::write(file, held).unwrap();
    }
    let copy = made(&path).remove(0);
    (path, copy)
}

fn newer_words(path: &Path) -> Vec<String> {
    let db = Connection::open(path).unwrap();
    let mut read = db.prepare("SELECT word FROM newer ORDER BY word").unwrap();
    let words = read.query_map((), |row| row.get(0)).unwrap();
    words.collect::<Result<_, _>>().unwrap()
}

fn files(dir: &TempDir) -> Vec<String> {
    let folder = dir.db("a.db").parent().unwrap().to_owned();
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn puts_a_copy_back_and_keeps_all_the_newer_database_held_its_log_included() {
    let dir = TempDir::new("back-whole");
    let (path, copy) = crashed(&dir);
    assert!(matches!(
        Store::open(&path),
        Err(OpenError::SchemaTooNew(_))
    ));
    let aside = put_back(&path, &copy, &[]).unwrap();
    let name = aside.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(name.starts_with("a-set-aside-"), "{name}");
    assert_eq!(files(&dir), [name, "a.db".to_owned()]);
    drop(Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    assert!(db.prepare("SELECT word FROM newer").is_err());
    assert_eq!(newer_words(&aside), all(&["first", "last"]));
}

#[test]
fn a_database_already_set_aside_under_the_name_is_never_written_over() {
    let link = |path: &Path, aside: &Path| std::fs::hard_link(path, aside);
    let none = |_: &Path, _: &Path| Err(ErrorKind::Unsupported.into());
    let ways: [fn(&Path, &Path) -> std::io::Result<()>; 2] = [link, none];
    for link in ways {
        let dir = TempDir::new("aside-taken");
        let [path, copy, aside] = ["a.db", "copy.db", "aside.db"].map(|name| dir.db(name));
        for (file, words) in [(&path, "newer"), (&copy, "older"), (&aside, "from before")] {
            std::fs::write(file, words).unwrap();
        }
        let put = in_its_place(&path, &copy, &aside, link, || Ok(()));
        let says =
            [&path, &copy, &aside].map(|file| std::fs::read_to_string(file).unwrap_or_default());
        assert_eq!(says, ["newer", "older", "from before"]);
        assert_eq!(put.unwrap_err().kind(), ErrorKind::AlreadyExists);
    }
}

#[test]
fn puts_a_copy_back_where_the_file_system_has_no_second_name_for_a_file() {
    let dir = TempDir::new("back-exchanged");
    let [path, copy, aside] = ["a.db", "copy.db", "aside.db"].map(|name| dir.db(name));
    std::fs::write(&path, "newer").unwrap();
    std::fs::write(&copy, "older").unwrap();
    let none = |_: &Path, _: &Path| Err(ErrorKind::Unsupported.into());
    in_its_place(&path, &copy, &aside, none, || Ok(())).unwrap();
    assert_eq!(files(&dir), all(&["a.db", "aside.db"]));
    let says = |path: &Path| std::fs::read_to_string(path).unwrap();
    assert_eq!([says(&path), says(&aside)], ["older", "newer"]);

    // Nor a copy to change names with: all stays as it is, and the first reason is given.
    let why = in_its_place(&path, &copy, &dir.db("other.db"), none, || Ok(())).unwrap_err();
    assert_eq!(why.kind(), ErrorKind::Unsupported);
    assert_eq!([says(&path), says(&aside)], ["older", "newer"]);
}

#[test]
fn puts_no_copy_back_before_the_newer_databases_second_name_is_on_the_disk() {
    let dir = TempDir::new("back-unflushed");
    let [path, copy, aside] = ["a.db", "copy.db", "aside.db"].map(|name| dir.db(name));
    let put_back = |flushes: [Result<(), Errno>; 2]| {
        std::fs::write(&path, "newer").unwrap();
        std::fs::write(&copy, "older").unwrap();
        let nth = std::cell::Cell::new(0);
        let flush = || Ok(flushes[nth.replace(nth.get() + 1)]?);
        let link = |path: &Path, aside: &Path| std::fs::hard_link(path, aside);
        let put = in_its_place(&path, &copy, &aside, link, flush);
        let put = put.map_err(|why| Errno::from_io_error(&why).unwrap());
        let left = files(&dir);
        let _ = std::fs::remove_file(&aside);
        (put, left)
    };
    let back = || (Ok(()), all(&["a.db", "aside.db"]));
    let failed = (Err(Errno::IO), all(&["a.db", "copy.db"]));
    assert_eq!(put_back([Err(Errno::IO), Ok(())]), failed);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer");
    for cant in [Errno::INVAL, Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOSYS] {
        assert_eq!(put_back([Err(cant); 2]), back(), "{cant}");
    }
    assert_eq!(
        put_back([Ok(()), Err(Errno::IO)]),
        back(),
        "it is in its place"
    );
}

#[test]
fn a_database_whose_log_was_emptied_is_whole_where_the_putting_back_was_cut_short() {
    let dir = TempDir::new("back-cut");
    let (path, copy) = crashed(&dir);
    emptied_log(&path).unwrap();
    let copy = copy.file_name().unwrap().to_str().unwrap().to_owned();
    assert_eq!(files(&dir), [copy, "a.db".to_owned()]);
    assert_eq!(newer_words(&path), all(&["first", "last"]));
}

#[test]
fn puts_nothing_back_while_another_reads_the_database_or_only_has_it_open() {
    let dir = TempDir::new("back-busy");
    let (path, copy) = crashed(&dir);
    let other = Connection::open(&path).unwrap();
    let mut read = other.prepare("SELECT word FROM newer").unwrap();
    let mut rows = read.query(()).unwrap();
    rows.next().unwrap();
    let before = files(&dir);
    let is_in_use = || matches!(put_back(&path, &copy, &[]), Err(NotPutBack::InUse));
    assert!(is_in_use(), "it is read");
    drop(rows);
    assert!(is_in_use(), "it is open");
    assert_eq!(files(&dir), before);
    drop(read);
    drop(other);
    put_back(&path, &copy, &[]).unwrap();
}

#[test]
fn puts_back_no_copy_that_was_opened_since_or_isnt_one_of_this_database() {
    let dir = TempDir::new("back-refused");
    let (path, copy) = crashed(&dir);
    let refused = |copy: &Path| match put_back(&path, copy, &[]) {
        Err(NotPutBack::Copy { why, .. }) => why,
        other => panic!("{other:?}"),
    };
    let elsewhere = dir.db("another.db");
    std::fs::copy(&copy, &elsewhere).unwrap();
    assert_eq!(refused(&elsewhere), "it isn't a copy of this database");
    let log = dir.db("log");
    std::fs::write(&log, "").unwrap();
    for end in ["-wal", "-shm", "-journal"] {
        let mut beside = copy.clone().into_os_string();
        beside.push(end);
        std::fs::rename(&log, &beside).unwrap();
        assert_eq!(refused(&copy), "it was opened since it was made", "{end}");
        std::fs::rename(&beside, &log).unwrap();
    }
    drop(Store::open(&copy).unwrap());
    assert_eq!(refused(&copy), "it was opened since it was made");
    let other = dir.db("a-before-upgrade-29990101T000000000Z.db");
    let db = Connection::open(&path).unwrap();
    db.execute("VACUUM INTO ?1", [other.to_str().unwrap()])
        .unwrap();
    drop(db);
    assert_eq!(refused(&other), "a newer build made it too");
    assert_eq!(newer_words(&path), all(&["first", "last"]));
}

#[test]
fn tells_a_full_disk_from_a_database_in_use() {
    let why = |code| {
        let err = rusqlite::Error::SqliteFailure(ffi::Error::new(code), None);
        NotPutBack::from(err)
    };
    for full in [ffi::SQLITE_FULL, ffi::SQLITE_IOERR_SHMSIZE] {
        assert!(matches!(why(full), NotPutBack::Full), "{full}");
    }
    assert!(matches!(why(ffi::SQLITE_BUSY), NotPutBack::InUse));
    assert!(matches!(why(ffi::SQLITE_IOERR), NotPutBack::Kept(_)));
}
