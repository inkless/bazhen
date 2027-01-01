use super::*;
use crate::testing::TempDir;
use crate::{Dismissal, NewDevice, Viewer};

/// A store of its own with a phone paired.
struct Fixture {
    store: Store,
    phone: DeviceId,
    _dir: TempDir,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = TempDir::new(name);
        let mut store = Store::open(&dir.db("a.db")).unwrap();
        let phone = NewDevice {
            name: "Phone".to_owned(),
            public_key: [7; 65],
            origin: "https://h".to_owned(),
        };
        let phone = store.pair_device(&phone).unwrap().device_id;
        Self {
            store,
            phone,
            _dir: dir,
        }
    }

    fn confirm(&mut self, confirmed: &ConfirmedPlugin) {
        self.store.confirm_plugin(confirmed, &self.phone).unwrap();
    }

    fn in_force(&self) -> Option<ConfirmedPlugin> {
        self.store.reads().plugin_in_force("tickets").unwrap()
    }

    /// The notices about plugins, oldest first: each one's kind and summary.
    fn notices(&self) -> Vec<(String, String)> {
        self.store
            .db
            .prepare(
                "SELECT kind, summary FROM notices WHERE kind LIKE 'plugin%'
                 ORDER BY created_event_id",
            )
            .unwrap()
            .query_map((), |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn dismiss_all(&mut self) {
        let open: Vec<String> = self
            .store
            .db
            .prepare("SELECT id FROM notices WHERE state = 'open'")
            .unwrap()
            .query_map((), |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for notice in open {
            self.store
                .dismiss_notice(&Dismissal {
                    key: notice.clone(),
                    notice,
                    by: Viewer::Device(self.phone.clone()),
                    from_device: None,
                })
                .unwrap();
        }
    }
}

fn file(text: &str, is_program: bool) -> PluginFile {
    PluginFile {
        text: text.to_owned(),
        is_program,
    }
}

/// The plugin `tickets`, whose script holds `text`, in a folder behind a link.
fn tickets(text: &str) -> ConfirmedPlugin {
    ConfirmedPlugin {
        plugin: WholePlugin {
            name: "tickets".to_owned(),
            folder: "/config/plugins/tickets".to_owned(),
            leads_to: Some("/work/tickets".to_owned()),
            files: [
                ("lib/words.txt".to_owned(), file("é\n", false)),
                ("links.sh".to_owned(), file(text, true)),
            ]
            .into(),
            pages: vec![PluginPage {
                page: "website/status.html".to_owned(),
                leads_to: "projects/website/status.html".to_owned(),
            }],
        },
        fingerprint: format!("fingerprint of {text}"),
    }
}

#[test]
fn what_was_confirmed_last_is_in_force_whole_until_it_is_stopped() {
    let mut w = Fixture::new("plugins-in-force");
    assert_eq!(w.in_force(), None);
    for text in ["one", "two"] {
        w.confirm(&tickets(text));
        assert_eq!(w.in_force(), Some(tickets(text)));
    }
    w.store.stop_plugin("tickets", &w.phone).unwrap();
    assert_eq!(w.in_force(), None);
    let again = w.store.stop_plugin("tickets", &w.phone);
    assert!(
        matches!(&again, Err(PluginError::NotConfirmed(name)) if name == "tickets"),
        "{again:?}"
    );
    w.confirm(&tickets("two"));
    assert_eq!(w.in_force(), Some(tickets("two")));
    let reads = w.store.reads();
    let stops = |changes: Vec<PluginChange>| -> Vec<bool> {
        changes.iter().map(|change| change.stopped).collect()
    };
    assert_eq!(
        stops(reads.latest_plugin_changes(20).unwrap()),
        [false, true, false, false]
    );
    assert_eq!(stops(reads.newest_plugin_changes().unwrap()), [false]);
}

#[test]
fn a_plugin_is_recorded_again_only_where_something_of_it_differs() {
    let mut w = Fixture::new("plugins-repeat");
    w.confirm(&tickets("one"));
    w.confirm(&tickets("one"));
    let kept = |w: &Fixture| w.store.reads().latest_plugin_changes(20).unwrap().len();
    assert_eq!((kept(&w), w.notices().len()), (1, 1));
    let mut differs = tickets("one");
    differs.plugin.leads_to = None;
    w.confirm(&differs);
    assert_eq!((kept(&w), w.notices().len()), (2, 2));
}

#[test]
fn a_change_of_a_plugin_opens_a_notice_that_names_its_device() {
    let mut w = Fixture::new("plugins-notice");
    w.confirm(&tickets("one"));
    w.store.stop_plugin("tickets", &w.phone).unwrap();
    let on = "on a device paired less than a minute ago: Phone";
    assert_eq!(
        w.notices(),
        [
            (
                "plugin_confirmed".to_owned(),
                format!("The plugin tickets was confirmed {on}")
            ),
            (
                "plugin_stopped".to_owned(),
                format!("The plugin tickets was stopped {on}")
            ),
        ]
    );
}

#[test]
fn a_revoked_device_neither_confirms_nor_stops_a_plugin() {
    let mut w = Fixture::new("plugins-revoked");
    w.confirm(&tickets("one"));
    w.store.revoke_device(w.phone.as_str()).unwrap();
    for refused in [
        w.store.confirm_plugin(&tickets("two"), &w.phone),
        w.store.stop_plugin("tickets", &w.phone),
    ] {
        assert!(
            matches!(&refused, Err(PluginError::NotPaired(id)) if *id == w.phone),
            "{refused:?}"
        );
    }
    assert_eq!(w.in_force(), Some(tickets("one")));
    assert_eq!(w.notices().len(), 1);
}

#[test]
fn a_plugin_that_no_longer_runs_is_told_once_for_each_confirmation_and_reason() {
    let mut w = Fixture::new("plugins-unfit");
    let tell = |w: &mut Fixture, of: &str, why| {
        let of = tickets(of).fingerprint;
        w.store.plugin_no_longer_runs("tickets", &of, why).unwrap()
    };
    assert!(!tell(&mut w, "one", "old"), "none is confirmed");
    w.confirm(&tickets("one"));
    let first = [tell(&mut w, "one", "old"), tell(&mut w, "one", "old")];
    w.dismiss_all();
    let dismissed = [tell(&mut w, "one", "old"), tell(&mut w, "one", "older")];
    w.confirm(&tickets("two"));
    let late = tell(&mut w, "one", "oldest");
    let anew = [tell(&mut w, "two", "old"), tell(&mut w, "two", "old")];
    w.store.stop_plugin("tickets", &w.phone).unwrap();
    let stopped = tell(&mut w, "two", "oldest");
    assert_eq!(
        (first, dismissed, late, anew, stopped),
        ([true, false], [false, true], false, [true, false], false)
    );
    let told = w.notices().into_iter().filter(|n| n.0 == "plugin_failed");
    let told: Vec<_> = told.map(|(_, summary)| summary).collect();
    let says = |why: &str| format!("The plugin tickets no longer runs: {why}");
    assert_eq!(told, [says("old"), says("older"), says("old")]);
}

#[test]
fn a_plugin_that_fails_opens_one_notice_until_it_is_dismissed() {
    let mut w = Fixture::new("plugins-fail");
    let fails = |w: &mut Fixture, name: &str, how: &str| w.store.plugin_failed(name, how).unwrap();
    // Another's failure is another notice.
    w.store.approver_failed("it hung").unwrap();
    let first = fails(&mut w, "phone", "it exited with 7");
    let again = fails(&mut w, "phone", "it exited with 8");
    let other = fails(&mut w, "pager", "it hung");
    w.dismiss_all();
    let later = fails(&mut w, "phone", "it exited with 9");
    assert_eq!((first, again, other, later), (true, false, true, true));
    let told = w.notices().into_iter().filter(|n| n.0 == "plugin_failed");
    let told: Vec<_> = told.map(|(_, summary)| summary).collect();
    assert_eq!(
        told,
        [
            "The plugin phone fails: it exited with 7",
            "The plugin pager fails: it hung",
            "The plugin phone fails: it exited with 9",
        ]
    );
}

#[test]
fn a_plugin_shows_how_long_its_texts_are_but_never_a_text() {
    let shown = format!("{:?}", tickets("s3cret"));
    assert!(!shown.contains("text: \"s3cret"), "{shown}");
    assert!(shown.contains("text: 6"), "{shown}");
}
