use std::path::PathBuf;

use bazhen_protocol::views::{ProgramRow, ProgramState, ProgramsView};
use bazhen_store::{Confirmation, NewDevice, Store};

use super::view;
use crate::config::{NamedProgram, NamedPrograms};
use crate::programs::{Programs, World};
use crate::testing::TempDir;

const TEXT: &str = "#!/bin/sh\n";

fn named(file: &str, time_limit_seconds: u32) -> NamedProgram {
    NamedProgram {
        file: file.to_owned(),
        time_limit_seconds,
    }
}

fn confirmation(name: &str) -> Confirmation {
    Confirmation {
        name: name.to_owned(),
        file: "~/script".to_owned(),
        time_limit_seconds: 10,
        sha256: crate::devices::sha256_hex(TEXT),
        text: TEXT.to_owned(),
    }
}

/// The view of `entries`, over a home whose `script` holds [`TEXT`] and `other` another, once
/// `done` was done to the store by a phone.
fn seen(
    test: &str,
    entries: Vec<(&str, Result<NamedProgram, String>)>,
    done: impl FnOnce(&mut Store, &bazhen_protocol::ids::DeviceId),
) -> ProgramsView {
    let dir = TempDir::new(test);
    std::fs::write(dir.path().join("script"), TEXT).unwrap();
    std::fs::write(dir.path().join("other"), "#!/bin/sh\ntrue\n").unwrap();
    let mut store = Store::open(&dir.path().join("a.db")).unwrap();
    let phone = store
        .pair_device(&NewDevice {
            name: "Phone".to_owned(),
            token_hash: "t".to_owned(),
            secure: true,
            origin: "https://h".to_owned(),
            address: None,
            forwarded: false,
        })
        .unwrap()
        .device_id;
    done(&mut store, &phone);
    let programs = Programs::new(
        NamedPrograms {
            named: entries
                .into_iter()
                .map(|(name, entry)| (name.to_owned(), entry))
                .collect(),
            problem: Some("of the table".to_owned()),
        },
        World {
            home: dir.path().to_owned(),
            folder: PathBuf::from("/nowhere"),
            ..World::default()
        },
    );
    view(store.reads(), &programs).unwrap()
}

fn states(view: &ProgramsView) -> Vec<(&str, ProgramState, bool)> {
    view.lists
        .programs
        .iter()
        .map(|row| (row.id.as_str(), row.state, row.runs))
        .collect()
}

#[test]
fn says_of_each_program_whether_it_waits_to_be_confirmed_and_whether_a_copy_runs() {
    let view = seen(
        "programs-view-states",
        vec![
            ("broken", Err("why".to_owned())),
            ("edited", Ok(named("~/other", 10))),
            ("fresh", Ok(named("~/script", 10))),
            ("limit", Ok(named("~/script", 11))),
            ("lost", Ok(named("~/gone", 10))),
            ("same", Ok(named("~/script", 10))),
            ("stopped", Ok(named("~/script", 10))),
        ],
        |store, phone| {
            for name in [
                "edited", "limit", "lost", "same", "stopped", "unnamed", "zero",
            ] {
                store.confirm_program(&confirmation(name), phone).unwrap();
            }
            store.stop_program("stopped", phone).unwrap();
            store.stop_program("zero", phone).unwrap();
        },
    );
    assert_eq!(
        states(&view),
        [
            ("broken", ProgramState::Unusable, false),
            ("edited", ProgramState::Changed, true),
            ("fresh", ProgramState::Unconfirmed, false),
            ("limit", ProgramState::Changed, true),
            ("lost", ProgramState::Unusable, true),
            ("same", ProgramState::Confirmed, true),
            ("stopped", ProgramState::Stopped, false),
            ("unnamed", ProgramState::Unnamed, true),
        ]
    );
    assert_eq!(view.fields.problem.as_deref(), Some("of the table"));
    let row = |id: &str| view.lists.programs.iter().find(|row| row.id == id).cloned();
    assert_eq!(
        [row("broken"), row("lost")],
        [
            Some(ProgramRow {
                id: "broken".to_owned(),
                state: ProgramState::Unusable,
                problem: Some("why".to_owned()),
                file: None,
                time_limit_seconds: None,
                runs: false,
            }),
            Some(ProgramRow {
                id: "lost".to_owned(),
                state: ProgramState::Unusable,
                problem: Some("can't read it: ENOENT".to_owned()),
                file: Some("~/gone".to_owned()),
                time_limit_seconds: Some(10),
                runs: true,
            }),
        ]
    );
}

#[test]
fn a_file_at_another_path_waits_though_it_holds_the_same_text() {
    let view = seen(
        "programs-view-path",
        vec![("moved", Ok(named("~/./script", 10)))],
        |store, phone| {
            store
                .confirm_program(&confirmation("moved"), phone)
                .unwrap();
        },
    );
    assert_eq!(states(&view), [("moved", ProgramState::Changed, true)]);
}

#[test]
fn lists_the_latest_twenty_changes_newest_first_with_the_device_that_made_each() {
    let view = seen("programs-view-changes", vec![], |store, phone| {
        for _ in 0..11 {
            store
                .confirm_program(&confirmation("notify"), phone)
                .unwrap();
            store.stop_program("notify", phone).unwrap();
        }
    });
    assert_eq!(states(&view), []);
    let changes: Vec<_> = view
        .lists
        .changes
        .iter()
        .map(|change| {
            (
                change.id.as_str(),
                change.stopped,
                change.device_name.as_str(),
            )
        })
        .collect();
    assert_eq!(changes.len(), 20);
    assert_eq!(
        (changes[0], changes[19]),
        (("22", true, "Phone"), ("3", false, "Phone"))
    );
}
