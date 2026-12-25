use std::path::PathBuf;

use bazhen_protocol::views::{
    ProgramConfirmation, ProgramPart, ProgramRow, ProgramState, ProgramsFields, ProgramsView,
};
use bazhen_store::{Confirmation, NewDevice, Store, ViewerClass};

use super::view;
use crate::answers::ANSWERS_FILE;
use crate::config::{NamedProgram, NamedPrograms};
use crate::in_force::{InForce, Live};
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
    seen_beside(test, None, entries, done)
}

/// The same, beside an `answers.toml` that holds `list`, where there is one.
fn seen_beside(
    test: &str,
    list: Option<&str>,
    entries: Vec<(&str, Result<NamedProgram, String>)>,
    done: impl FnOnce(&mut Store, &bazhen_protocol::ids::DeviceId),
) -> ProgramsView {
    let dir = TempDir::new(test);
    if let Some(list) = list {
        std::fs::write(dir.path().join(ANSWERS_FILE), list).unwrap();
    }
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
        Live::new(InForce {
            programs: NamedPrograms {
                named: entries
                    .into_iter()
                    .map(|(name, entry)| (name.to_owned(), entry))
                    .collect(),
                problem: Some("of the table".to_owned()),
            },
            ..InForce::default()
        }),
        World {
            home: dir.path().to_owned(),
            config: Some(dir.path().to_owned()),
            folder: PathBuf::from("/nowhere"),
            ..World::default()
        },
    );
    view(store.reads(), &programs, ViewerClass::Device).unwrap()
}

fn states(view: &ProgramsView) -> Vec<(&str, ProgramState, bool)> {
    view.lists
        .programs
        .iter()
        .map(|row| (row.id.as_str(), row.state, row.confirmation.is_some()))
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
    let confirmed = |name: &str| {
        let change = view
            .lists
            .changes
            .iter()
            .find(|change| change.name == name)?;
        Some(ProgramConfirmation {
            at: change.at.clone(),
            device_id: change.device_id.clone(),
            device_name: "Phone".to_owned(),
            device_paired_at: change.device_paired_at.clone(),
        })
    };
    let row = |id: &str| view.lists.programs.iter().find(|row| row.id == id).cloned();
    assert_eq!(
        [row("broken"), row("lost")],
        [
            Some(ProgramRow {
                id: "broken".to_owned(),
                state: ProgramState::Unusable,
                changed: Vec::new(),
                problem: Some("why".to_owned()),
                file: None,
                time_limit_seconds: None,
                confirmation: None,
                altered: false,
            }),
            Some(ProgramRow {
                id: "lost".to_owned(),
                state: ProgramState::Unusable,
                changed: Vec::new(),
                problem: Some("can't read it: ENOENT".to_owned()),
                file: Some("~/gone".to_owned()),
                time_limit_seconds: Some(10),
                confirmation: confirmed("lost"),
                altered: false,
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

#[test]
fn a_running_program_says_who_confirmed_it_though_later_changes_push_that_off_the_list() {
    let view = seen(
        "programs-view-who",
        vec![("old", Ok(named("~/script", 10)))],
        |store, phone| {
            store.confirm_program(&confirmation("old"), phone).unwrap();
            for _ in 0..10 {
                store
                    .confirm_program(&confirmation("notify"), phone)
                    .unwrap();
                store.stop_program("notify", phone).unwrap();
            }
        },
    );
    let listed = view.lists.changes.iter().any(|change| change.name == "old");
    let by: Vec<_> = view
        .lists
        .programs
        .iter()
        .map(|row| {
            let confirmed = row.confirmation.as_ref();
            (
                row.id.as_str(),
                confirmed.map(|confirmed| confirmed.device_name.as_str()),
            )
        })
        .collect();
    assert_eq!((listed, by), (false, vec![("old", Some("Phone"))]));
}

#[test]
fn says_which_of_its_text_path_and_time_limit_changed_since_it_was_confirmed() {
    let view = seen(
        "programs-view-changed",
        vec![
            ("all", Ok(named("~/other", 11))),
            ("limit", Ok(named("~/script", 11))),
            ("path", Ok(named("~/./script", 10))),
            ("same", Ok(named("~/script", 10))),
            ("stopped", Ok(named("~/other", 11))),
        ],
        |store, phone| {
            for name in ["all", "limit", "path", "same", "stopped"] {
                store.confirm_program(&confirmation(name), phone).unwrap();
            }
            store.stop_program("stopped", phone).unwrap();
        },
    );
    let changed: Vec<_> = view
        .lists
        .programs
        .iter()
        .map(|row| (row.id.as_str(), row.changed.as_slice()))
        .collect();
    assert_eq!(
        changed,
        [
            (
                "all",
                &[ProgramPart::Text, ProgramPart::Path, ProgramPart::TimeLimit][..]
            ),
            ("limit", &[ProgramPart::TimeLimit]),
            ("path", &[ProgramPart::Path]),
            ("same", &[]),
            ("stopped", &[]),
        ]
    );
}

#[test]
fn says_which_programs_confirmed_text_isnt_the_one_its_hash_was_recorded_of() {
    let view = seen(
        "programs-view-altered",
        vec![
            ("held", Ok(named("~/script", 10))),
            ("planted", Ok(named("~/script", 10))),
            ("stopped", Ok(named("~/script", 10))),
        ],
        |store, phone| {
            store.confirm_program(&confirmation("held"), phone).unwrap();
            for name in ["gone", "planted", "stopped"] {
                let odd = Confirmation {
                    text: "#!/bin/planted\n".to_owned(),
                    ..confirmation(name)
                };
                store.confirm_program(&odd, phone).unwrap();
            }
            store.stop_program("stopped", phone).unwrap();
        },
    );
    let altered: Vec<_> = view
        .lists
        .programs
        .iter()
        .map(|row| (row.id.as_str(), row.altered))
        .collect();
    assert_eq!(
        altered,
        [
            ("gone", true),
            ("held", false),
            ("planted", true),
            ("stopped", false)
        ]
    );
}

#[test]
fn says_who_is_asked_now_and_where_to_change_it_with_a_list_and_with_none() {
    const LIST: &str = "[permissions]\nask = [\"me\"]\n";
    let confirmed = Confirmation {
        name: ANSWERS_FILE.to_owned(),
        file: "~/answers.toml".to_owned(),
        time_limit_seconds: 0,
        sha256: crate::devices::sha256_hex(LIST),
        text: LIST.to_owned(),
    };
    let row = |list: Option<&str>, confirms: bool| {
        let view = seen_beside("programs-view-list", list, vec![], |store, phone| {
            if confirms {
                store.confirm_program(&confirmed, phone).unwrap();
            }
        });
        let row = view.lists.programs.into_iter().next().map(|row| {
            assert_eq!(
                (row.id.as_str(), row.time_limit_seconds),
                (ANSWERS_FILE, None)
            );
            (row.state, row.problem)
        });
        let ProgramsFields {
            asked, asked_file, ..
        } = view.fields;
        assert_eq!(asked_file.as_deref(), Some("~/answers.toml"));
        (asked.unwrap_or_default(), row)
    };
    let [default, no_limit] = [
        "A permission request is asked of you. After 30 minutes the answer is no.",
        "A permission request is asked of you until you answer.",
    ]
    .map(str::to_owned);
    let wrong = Some("permissions.ask: it asks nobody".to_owned());
    assert_eq!(
        [
            row(None, false),
            row(Some(LIST), false),
            row(Some(LIST), true),
            row(Some(""), true),
            row(Some("[permissions]\nask = []\n"), true),
            row(None, true),
        ],
        [
            (default.clone(), None),
            (default, Some((ProgramState::Unconfirmed, None))),
            (no_limit.clone(), Some((ProgramState::Confirmed, None))),
            (no_limit.clone(), Some((ProgramState::Changed, None))),
            (no_limit.clone(), Some((ProgramState::Unusable, wrong))),
            (no_limit, Some((ProgramState::Unnamed, None))),
        ]
    );
}

#[test]
fn only_a_paired_device_is_told_that_it_may_act() {
    let dir = TempDir::new("programs-view-may-act");
    let store = Store::open(&dir.path().join("a.db")).unwrap();
    let may_act = |viewer| {
        view(store.reads(), &Programs::default(), viewer)
            .unwrap()
            .fields
            .may_act
    };
    assert_eq!(
        (may_act(ViewerClass::Device), may_act(ViewerClass::Owner)),
        (true, false)
    );
}
