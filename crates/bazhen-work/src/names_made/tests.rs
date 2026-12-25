//! Making projects of the names kept aside, as the daemon starts.

use bazhen_daemon::testing::Daemon;

use crate::store::task_reads::tests::holding;
use crate::testing::on_store;

/// Keeps aside each name with its folder, in the order their agents started.
fn aside(daemon: &Daemon, kept: &[(&str, &str)]) {
    let kept: Vec<(i64, String, String)> = (1..)
        .zip(kept)
        .map(|(started, (name, folder))| (started, (*name).to_owned(), (*folder).to_owned()))
        .collect();
    on_store(daemon, move |store| {
        store
            .write(|w| {
                for row in &kept {
                    w.connection().execute(
                        "INSERT INTO project_names_to_make (started, name, folder)
                         VALUES (?, ?, ?)",
                        (row.0, &row.1, &row.2),
                    )?;
                }
                Ok::<_, rusqlite::Error>(())
            })
            .unwrap();
    });
}

/// Each project's name and folder in the human's order, how many events say one was made, and how
/// many names are still aside.
fn left(daemon: &Daemon) -> (Vec<(String, String)>, i64, i64) {
    on_store(daemon, |store| {
        store
            .write(|w| {
                let db = w.connection();
                let projects = db
                    .prepare("SELECT name, folder FROM projects WHERE name <> '' ORDER BY place")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let count = |sql: &str| db.query_row(sql, [], |r| r.get(0));
                Ok::<_, rusqlite::Error>((
                    projects,
                    count("SELECT count(*) FROM events WHERE type = 'project.created'")?,
                    count("SELECT count(*) FROM project_names_to_make")?,
                ))
            })
            .unwrap()
    })
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(name, folder)| ((*name).to_owned(), (*folder).to_owned()))
        .collect()
}

#[test]
fn makes_a_project_of_each_name_kept_aside_once_in_the_order_of_their_names() {
    let held = holding(&[]);
    aside(
        &held.daemon,
        &[
            ("playground", "/w/playground"),
            ("Bazhen-uat", "/bazhen-uat/"),
        ],
    );
    let start = || held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    start();
    let first = left(&held.daemon);
    start();
    let made = pairs(&[
        ("Bazhen-uat", "/bazhen-uat"),
        ("playground", "/w/playground"),
    ]);
    assert_eq!(first, (made, 2, 0));
    assert_eq!(left(&held.daemon), first);
}

#[test]
fn gives_a_name_with_several_folders_the_one_called_by_it_else_that_of_the_agent_started_first() {
    let held = holding(&[]);
    aside(
        &held.daemon,
        &[
            ("called", "/tree/x"),
            ("called", "/w/called"),
            ("neither", "/b"),
            ("neither", "/a"),
            ("twice", "/z/twice"),
            ("twice", "/a/twice"),
        ],
    );
    held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    assert_eq!(
        left(&held.daemon).0,
        pairs(&[
            ("called", "/w/called"),
            ("neither", "/b"),
            ("twice", "/z/twice")
        ])
    );
}

#[test]
fn passes_over_a_name_or_a_folder_no_project_can_have_and_one_there_is_in_other_capitals() {
    let held = holding(&[]);
    let (long, deep) = ("n".repeat(61), format!("/{}", "d".repeat(1000)));
    aside(
        &held.daemon,
        &[
            ("lark", "/second"),
            ("Lark", "/first"),
            (&long, "/long"),
            ("a\u{202e}b", "/turned"),
            ("deep", &deep),
            ("wren", "/wren"),
        ],
    );
    held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    assert_eq!(
        left(&held.daemon),
        (pairs(&[("Lark", "/first"), ("wren", "/wren")]), 2, 0)
    );
}

#[test]
fn passes_over_the_home_folder_and_each_above_it_and_takes_one_under_it() {
    let held = holding(&[]);
    let home = std::env::home_dir().unwrap();
    let home = home.to_str().unwrap();
    let under = format!("{home}/lark");
    let mut kept = vec![("lark", under.as_str()), ("both", home), ("both", "/w/x")];
    kept.extend(
        std::path::Path::new(home)
            .ancestors()
            .zip(["home", "above", "higher", "highest"])
            .map(|(folder, name)| (name, folder.to_str().unwrap())),
    );
    aside(&held.daemon, &kept);
    held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    assert_eq!(
        left(&held.daemon),
        (pairs(&[("both", "/w/x"), ("lark", &under)]), 2, 0)
    );
}

#[test]
fn keeps_the_order_and_folders_of_projects_there_are_with_no_project_after_them() {
    let held = holding(&[]);
    on_store(&held.daemon, |store| {
        store
            .write(|w| {
                w.connection().execute(
                    "INSERT INTO projects (id, name, name_key, folder, created_at, place) VALUES
                       ('proj_01900000000070008000000000000001', 'playground', 'playground',
                        '/w/playground', '2026-12-25T10:00:00.000Z', 1),
                       ('proj_01900000000070008000000000000002', 'bazhen-uat', 'bazhen-uat',
                        '/bazhen-uat', '2026-12-25T10:00:01.000Z', 2)",
                    (),
                )
            })
            .unwrap();
    });
    aside(
        &held.daemon,
        &[("bazhen-uat", "/other"), ("playground", "/w/playground")],
    );
    held.daemon.try_start_hooks(&[crate::layer()]).unwrap();
    let names: Vec<String> = on_store(&held.daemon, |store| {
        store
            .write(|w| {
                w.connection()
                    .prepare("SELECT name FROM projects ORDER BY place")?
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .unwrap()
    });
    assert_eq!(names, ["playground", "bazhen-uat", ""]);
    let kept = pairs(&[
        ("playground", "/w/playground"),
        ("bazhen-uat", "/bazhen-uat"),
    ]);
    assert_eq!(left(&held.daemon), (kept, 0, 0));
}
