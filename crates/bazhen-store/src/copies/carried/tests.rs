use bazhen_protocol::ids::{DeviceId, HostId};
use bazhen_protocol::names::ComputerName;

use super::super::{copy_to_go_back_to, make, put_back};
use super::*;
use crate::testing::TempDir;
use crate::{ComputerLink, ConfirmedPlugin, NewDevice, OtherComputer, Store, WholePlugin};

/// A database, and a copy of it as an upgrade makes one.
struct Upgraded {
    dir: TempDir,
    path: PathBuf,
    store: Store,
    copy: PathBuf,
}

impl Upgraded {
    /// One that held what `had` recorded.
    fn new<T>(name: &str, had: impl FnOnce(&mut Store) -> T) -> (Self, T) {
        let dir = TempDir::new(name);
        let path = dir.db("a.db");
        let mut store = Store::open(&path).unwrap();
        let had = had(&mut store);
        let copy = make(&store.db, &path).unwrap();
        let upgraded = Self {
            dir,
            path,
            store,
            copy,
        };
        (upgraded, had)
    }

    /// Runs `sql` as nothing in Bazhen does, such as taking a row away whole.
    fn run(&self, sql: &str) {
        let db = Connection::open(&self.path).unwrap();
        db.execute_batch(&format!("PRAGMA foreign_keys = off; {sql}"))
            .unwrap();
    }

    /// What a Bazhen has that went back to the copy.
    fn gone_back(self) -> (TempDir, Store) {
        let tried = try_carry(&self.path, &self.copy, &[]).unwrap();
        std::fs::remove_file(tried).unwrap();
        drop(self.store);
        carry(&self.path, &self.copy, &[]).unwrap();
        put_back(&self.path, &self.copy, &[]).unwrap();
        (self.dir, Store::open(&self.path).unwrap())
    }

    fn names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.dir.path()).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.filter(|name| !name.starts_with("a.db")).collect();
        names.sort();
        names
    }
}

fn paired(store: &mut Store, n: u8) -> DeviceId {
    let device = NewDevice {
        name: format!("device {n}"),
        public_key: [n; 65],
        origin: "https://h".to_owned(),
    };
    store.pair_device(&device).unwrap().device_id
}

fn gets_in(store: &Store, n: u8) -> bool {
    let device = store.reads().device_by_key(&[n; 65]).unwrap();
    device.is_some_and(|device| !device.revoked)
}

#[test]
fn a_device_revoked_or_gone_since_gets_in_no_more_and_one_paired_since_isnt_known() {
    let (mut it, had) = Upgraded::new("carry-devices", |store| {
        [1, 2, 3, 4].map(|n| paired(store, n))
    });
    it.store.revoke_device(had[0].as_str()).unwrap();
    it.run(&format!("DELETE FROM devices WHERE id = '{}'", had[1]));
    it.run(&format!(
        "UPDATE devices SET public_key = zeroblob(65) WHERE id = '{}'",
        had[2]
    ));
    paired(&mut it.store, 5);
    let (_dir, back) = it.gone_back();
    assert_eq!(
        [1, 2, 3, 4, 5].map(|n| gets_in(&back, n)),
        [false, false, false, true, false]
    );
}

#[test]
fn the_approver_stays_off_where_it_was_off_at_the_copy_or_is_off_now() {
    let on = |at_first: bool, since: &[bool], gone: bool| {
        let (mut it, device) = Upgraded::new("carry-approver", |store| {
            let device = paired(store, 1);
            store.switch_approver(at_first.then_some(&device)).unwrap();
            device
        });
        for on in since {
            it.store.switch_approver(on.then_some(&device)).unwrap();
        }
        if gone {
            it.run("DELETE FROM approver_switch");
        }
        let (_dir, back) = it.gone_back();
        back.reads().approver_on().unwrap()
    };
    assert!(on(true, &[], false));
    assert!(on(true, &[false, true], false));
    assert!(!on(true, &[false], false), "it was switched off");
    assert!(!on(false, &[true], false), "it was switched on since");
    assert!(!on(true, &[], true), "nothing says that it is on");
}

fn plugin(name: &str, text: &str) -> ConfirmedPlugin {
    ConfirmedPlugin {
        plugin: WholePlugin {
            name: name.to_owned(),
            folder: format!("/plugins/{name}"),
            leads_to: None,
            files: std::collections::BTreeMap::new(),
            pages: Vec::new(),
        },
        fingerprint: text.to_owned(),
    }
}

#[test]
fn a_plugin_runs_again_only_where_the_very_same_one_still_does() {
    let names = ["same", "stopped", "gone", "other", "again", "off"];
    let (mut it, device) = Upgraded::new("carry-plugins", |store| {
        let device = paired(store, 1);
        for name in names {
            store.confirm_plugin(&plugin(name, "one"), &device).unwrap();
        }
        store.stop_plugin("off", &device).unwrap();
        device
    });
    for name in ["stopped", "other", "again"] {
        it.store.stop_plugin(name, &device).unwrap();
    }
    let since = [
        ("other", "two"),
        ("again", "one"),
        ("off", "one"),
        ("new", "one"),
    ];
    for (name, text) in since {
        it.store
            .confirm_plugin(&plugin(name, text), &device)
            .unwrap();
    }
    it.run("DELETE FROM plugin_confirmations WHERE name = 'gone'");
    let (_dir, back) = it.gone_back();
    let runs = |name: &&str| back.reads().plugin_in_force(name).unwrap().is_some();
    let all = names.iter().copied().chain(["new"]);
    assert_eq!(all.filter(runs).collect::<Vec<_>>(), ["same", "again"]);
}

fn host(n: u8) -> HostId {
    HostId::parse(&format!("host_019000000000700080000000000000{n:02}")).unwrap()
}

/// Has the computer `n` be one that messages are turned on for, and greet.
fn connected(store: &mut Store, n: u8) {
    let link = ComputerLink {
        id: host(n),
        name: ComputerName::parse(&format!("pc{n}")).unwrap(),
        destination: "me@there".to_owned(),
    };
    store
        .write_durable(|w| w.connect_computer(&link, "here"))
        .unwrap();
    let greets = OtherComputer {
        id: host(n),
        name: None,
        host: format!("pc{n}"),
    };
    store.write(|w| w.computer_greeted(&greets)).unwrap();
}

#[test]
fn a_computer_that_messages_were_turned_off_for_since_is_forgotten_there_too() {
    let (mut it, ()) = Upgraded::new("carry-computers", |store| {
        for n in 1..=4 {
            connected(store, n);
        }
    });
    let off = |store: &mut Store, n| {
        store
            .write_durable(|w| w.disconnect_computer(&host(n)))
            .unwrap();
    };
    off(&mut it.store, 1);
    off(&mut it.store, 2);
    connected(&mut it.store, 2);
    it.run(&format!(
        "DELETE FROM computer_links WHERE id = '{0}'; DELETE FROM computers WHERE id = '{0}'",
        host(3)
    ));
    connected(&mut it.store, 5);
    let (_dir, back) = it.gone_back();
    let links = back.reads().computer_links().unwrap();
    let links: Vec<_> = links.into_iter().map(|link| link.id).collect();
    assert_eq!(links, [host(2), host(4)]);
    let names = back.reads().computers().unwrap().all();
    let known: Vec<_> = names.into_iter().map(|(_, id)| id).collect();
    assert_eq!(known, [host(2), host(4)]);
}

#[test]
fn the_daily_look_stays_off_where_it_was_off_at_the_copy_or_is_off_now() {
    let looks = |at_first: bool, since: bool, gone: bool| {
        let switch = |store: &mut Store, on| store.write(|w| w.switch_look(on)).unwrap();
        let (mut it, ()) = Upgraded::new("carry-look", |store| switch(store, at_first));
        switch(&mut it.store, since);
        if gone {
            it.run("DELETE FROM updates");
        }
        let (_dir, back) = it.gone_back();
        back.reads().updates().unwrap().look
    };
    assert!(looks(true, true, false));
    assert!(!looks(true, false, false), "it was switched off");
    assert!(!looks(false, true, false), "it was switched on since");
    assert!(!looks(true, true, true), "nothing says that it is on");
    let (mut it, ()) = Upgraded::new("carry-look-anew", |store| {
        store.db.execute_batch("DELETE FROM updates").unwrap();
    });
    it.run("INSERT INTO updates (id) VALUES (1)");
    it.store.write(|w| w.switch_look(false)).unwrap();
    let (_dir, back) = it.gone_back();
    assert!(!back.reads().updates().unwrap().look, "the copy has no row");
}

#[test]
fn goes_by_what_holds_after_the_stop_whatever_was_tried_or_cut_short_before() {
    let (mut it, device) = Upgraded::new("carry-twice", |store| {
        let device = paired(store, 1);
        store.switch_approver(Some(&device)).unwrap();
        store.confirm_plugin(&plugin("p", "one"), &device).unwrap();
        device
    });
    let untouched = std::fs::read(&it.copy).unwrap();
    let name = |path: &Path| path.file_name().unwrap().to_str().unwrap().to_owned();
    it.store.switch_approver(None).unwrap();
    it.store.stop_plugin("p", &device).unwrap();
    let second = try_carry(&it.path, &it.copy, &[]).unwrap();
    assert_eq!(it.names(), [name(&it.copy), name(&second)]);
    assert_eq!(std::fs::read(&it.copy).unwrap(), untouched);
    // As where another was cut short as it wrote: its journal would undo what is in a new file.
    let cut_short = Copies::of(&it.path).unwrap().carrying();
    std::fs::rename(&second, &cut_short).unwrap();
    let mut journal = cut_short.clone().into_os_string();
    journal.push("-journal");
    let db = Connection::open(&cut_short).unwrap();
    db.execute_batch("BEGIN; UPDATE approver_switch SET at = 'cut'")
        .unwrap();
    db.cache_flush().unwrap();
    let cut = std::fs::read(&journal).unwrap();
    drop(db);
    std::fs::write(&journal, cut).unwrap();

    it.store.switch_approver(Some(&device)).unwrap();
    it.store
        .confirm_plugin(&plugin("p", "one"), &device)
        .unwrap();
    it.store.revoke_device(device.as_str()).unwrap();
    let aside = carry(&it.path, &it.copy, &[]).unwrap();
    assert_eq!(std::fs::read(&aside).unwrap(), untouched);
    assert_eq!(it.names(), [name(&it.copy), name(&aside)]);
    let back = Store::open(&it.copy).unwrap();
    assert!(back.reads().approver_on().unwrap());
    assert!(back.reads().plugin_in_force("p").unwrap().is_some());
    assert!(!gets_in(&back, 1));
}

#[test]
fn a_try_beside_it_never_puts_the_untouched_copy_in_place() {
    let (mut it, device) = Upgraded::new("carry-beside", |store| paired(store, 1));
    it.store.revoke_device(device.as_str()).unwrap();
    let mut tried = Vec::new();
    carry_by(&it.path, &it.copy, &[], |copy, aside| {
        // A whole one, and one that has only begun: it has the bytes of the untouched copy.
        tried.push(try_carry(&it.path, copy, &[]).unwrap());
        tried.push(Copies::of(&it.path).unwrap().tried());
        made_anew(&tried[1], copy)?;
        std::fs::hard_link(copy, aside)
    })
    .unwrap();
    assert!(!gets_in(&Store::open(&it.copy).unwrap(), 1));
    assert_ne!(tried[0], tried[1]);
    assert!(tried.iter().all(|tried| tried.exists()));
}

#[test]
fn a_try_fails_where_no_file_could_take_the_copys_place() {
    let dir = TempDir::new("carry-place");
    let second = dir.path().join("second.db");
    takes_a_place(&second).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    std::fs::create_dir(second.with_extension("aside")).unwrap();
    let why = takes_a_place(&second).unwrap_err();
    assert_eq!(why.kind(), ErrorKind::AlreadyExists);
}

#[test]
fn nothing_takes_the_second_or_the_untouched_copy_for_one_to_go_back_to() {
    let (it, ()) = Upgraded::new("carry-named", |_| ());
    let copies = Copies::of(&it.path).unwrap();
    for other in [copies.tried(), copies.carrying(), copies.untouched()] {
        assert_eq!(copy_to_go_back_to(&it.path, &[]).as_ref(), Some(&it.copy));
        std::fs::rename(&it.copy, &other).unwrap();
        assert_eq!(copy_to_go_back_to(&it.path, &[]), None, "{other:?}");
        let refused = put_back(&it.path, &other, &[]).unwrap_err().to_string();
        assert!(refused.contains("isn't a copy"), "{refused}");
        make(&it.store.db, &it.path).unwrap();
        assert!(other.exists(), "a start clears it");
        std::fs::remove_file(copies.made().unwrap().first().unwrap()).unwrap();
        std::fs::rename(&other, &it.copy).unwrap();
    }
}

#[test]
fn carries_nothing_into_a_copy_that_was_opened_or_is_of_another_database_and_leaves_no_second() {
    let refused = |it: &Upgraded| {
        let why = try_carry(&it.path, &it.copy, &[]).unwrap_err().to_string();
        assert!(why.contains("isn't an untouched copy"), "{why}");
        let second = ["-tried-", "-carrying"];
        assert!(
            !it.names()
                .iter()
                .any(|name| second.iter().any(|of| name.contains(of)))
        );
    };
    let (it, ()) = Upgraded::new("carry-opened", |_| ());
    let broken = [("approver_switch", "SELECT * FROM nowhere")];
    for carry in [try_carry, carry] {
        assert!(carry(&it.path, &it.copy, &broken).is_err());
        assert_eq!(it.names().len(), 1, "the copy alone");
    }
    drop(Store::open(&it.copy).unwrap());
    refused(&it);
    let (it, ()) = Upgraded::new("carry-another", |_| ());
    it.run("UPDATE host SET id = 'host_01900000000070008000000000000077'");
    refused(&it);
}

#[test]
fn reads_what_the_copy_doesnt_hold_and_each_terminal_with_another_process() {
    let opened = |id: &str, kind: &str, of: &str, pid: u32| {
        format!(
            "INSERT INTO terminals (id, host_id, state, generation, kind, name, locator,
               created_event_id, updated_event_id) VALUES ('{id}', 'h', 'running', 1, '{kind}', {of},
               '{{\"holderPid\":\"{pid}\",\"holderStart\":\"5\",\"generation\":\"1\"}}', {pid}, 1);"
        )
    };
    let agent = |id: &str, terminal: &str| {
        format!(
            "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state, name,
               terminal_id, created_event_id, updated_event_id)
             VALUES ('{id}', 'e', 'codex', 'p', '/', 'running', '{id}', '{terminal}', 1, 1);"
        )
    };
    let dir = TempDir::new("since ?#%41");
    let path = dir.db("a ?#%41.db");
    let mut store = Store::open(&path).unwrap();
    let device = paired(&mut store, 1);
    let run = |sql: &str| {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&format!("PRAGMA foreign_keys = off; {sql}"))
            .unwrap();
    };
    run(&(opened("t1", "shell", "'logs'", 11)
        + &opened("t2", "agent", "NULL", 12)
        + &agent("old", "t2")));
    let copy = make(&store.db, &path).unwrap();
    assert_eq!(
        since(&path, &copy, |_| Ok(())).unwrap().0,
        Since {
            agents: 0,
            messages: 0,
            devices: 0,
            opened: Vec::new()
        }
    );
    // The mark of its holder, which a later version may add, is no other process.
    run("UPDATE terminals SET locator = json_insert(locator, '$.holderMark', '9')");
    paired(&mut store, 2);
    store.revoke_device(device.as_str()).unwrap();
    let gone = paired(&mut store, 3);
    store.revoke_device(gone.as_str()).unwrap();
    run(&(opened("t3", "shell", "NULL", 13)
        + &opened("t4", "agent", "NULL", 14)
        + &agent("new", "t4")
        + &opened("t5", "shell", "'ended'", 15)
        + "UPDATE terminals SET state = 'closed' WHERE id = 't5';
           UPDATE terminals SET locator = json_set(locator, '$.holderPid', '22') WHERE id = 't2';
           INSERT INTO mailbox (id, agent_session_id, body, state, created_event_id, updated_event_id)
             VALUES ('m', 'old', 'b', 'accepted', 1, 1);"));
    let of = |id: &str, agent: Option<&str>, pid: &str| Opened {
        id: id.to_owned(),
        agent: agent.map(str::to_owned),
        name: agent.map(str::to_owned),
        pid: Some(pid.to_owned()),
    };
    let more = "SELECT count(*) FROM main.devices n JOIN untouched.devices u ON n.id = u.id";
    let (found, known) = since(&path, &copy, |db| {
        db.query_row(more, (), |row| row.get::<_, i64>(0))
    })
    .unwrap();
    assert_eq!(known, 1);
    assert_eq!(
        found,
        Since {
            agents: 1,
            messages: 1,
            devices: 1,
            opened: vec![
                of("t2", Some("old"), "22"),
                of("t3", None, "13"),
                of("t4", Some("new"), "14"),
            ]
        }
    );
}
