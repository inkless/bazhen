//! The daemon on a database another build left: an older one's, which it copies and upgrades, and a
//! newer one's, which it refuses, saying how to go back.

use bazhen_store::{MIGRATIONS, Store};
use bazhen_test_signal::Signal;

use crate::support::Daemon;

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn upgrades_an_older_builds_database_and_names_its_copy_when_a_newer_build_has_upgraded_it() {
    bazhen_test_signal::require_sandbox().unwrap();
    let mut daemon = Daemon::unstarted().unwrap();
    let data = daemon.home.join("data");
    let db = data.join("bazhen.db");
    std::fs::create_dir(&data).unwrap();
    let (last, older) = MIGRATIONS.split_last().unwrap();
    let host = Store::open_with(&db, older).unwrap().host_id().cloned();

    daemon.restart().unwrap();
    let health = daemon.call("GET", "/v1/health", None::<&()>).unwrap();
    assert_eq!(health.status, 200, "{}", health.text());
    daemon.signal(Signal::TERM).unwrap();
    daemon.ended().unwrap();
    let copies: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("bazhen-before-upgrade-"))
        .collect();
    let [copy] = copies.as_slice() else {
        panic!("{copies:?}");
    };
    let before = Store::open_with(copy, older).unwrap();
    assert_eq!(before.host_id().cloned(), host);
    drop(before);

    let upgraded = rusqlite::Connection::open(&db).unwrap();
    let ran: bool = upgraded
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM migrations WHERE name = ?1)",
            [last.name],
            |row| row.get(0),
        )
        .unwrap();
    assert!(ran, "{} didn't run", last.name);
    upgraded
        .execute(
            "INSERT INTO migrations (name, applied_at) VALUES ('2999-01-01-newer', 'x')",
            (),
        )
        .unwrap();
    drop(upgraded);
    let refused = daemon.start_another().unwrap();
    let said = format!("{}{}", refused.stdout, refused.stderr);
    assert_eq!(refused.code, Some(1), "{said}");
    assert!(
        said.contains("2999-01-01-newer")
            && said.contains(&format!("copy {} to {}", copy.display(), db.display()))
            && said.contains("revoke again each device"),
        "{said}"
    );
}
