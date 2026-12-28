use bazhen_protocol::names::ComputerName;
use bazhen_protocol::views::{ComputerInstead, ComputerRow, ComputerState, ComputersView};
use bazhen_store::{ComputerLink, Computers, OtherComputer};

use super::*;
use crate::config::NamedComputers;

fn id(n: u8) -> HostId {
    HostId::parse(&format!("host_019000000000700080000000000000{n:02}")).unwrap()
}

fn name(text: &str) -> ComputerName {
    ComputerName::parse(text).unwrap()
}

fn entry(called: &str) -> (String, Result<NamedComputer, String>) {
    let entry = NamedComputer {
        name: name(called),
        ssh: format!("my-{called}"),
    };
    (called.to_owned(), Ok(entry))
}

fn link(called: &str, computer: Option<u8>) -> ComputerLink {
    ComputerLink {
        name: name(called),
        destination: format!("my-{called}"),
        computer: computer.map(id),
        before: None,
        instead: None,
    }
}

fn computer(n: u8, called: Option<&str>, host: &str) -> OtherComputer {
    OtherComputer {
        id: id(n),
        name: called.map(str::to_owned),
        host: host.to_owned(),
    }
}

fn seen(
    entries: Vec<(String, Result<NamedComputer, String>)>,
    (links, known): (Vec<ComputerLink>, Vec<OtherComputer>),
    connected: Connected,
    waits: &[(u8, u64)],
) -> ComputersView {
    let now = InForce {
        computers: NamedComputers {
            named: entries.into_iter().collect(),
            problem: Some("of the table".to_owned()),
        },
        ..InForce::default()
    };
    let known = Known {
        connected,
        lines: &Lines::default(),
        computers: Computers {
            here: called_here(&now, "desk.home"),
            known,
            links,
        },
        waits: waits.iter().map(|(n, count)| (id(*n), *count)).collect(),
    };
    view(&known, &now, ViewerClass::Device)
}

fn row<'a>(view: &'a ComputersView, id: &str) -> &'a ComputerRow {
    let rows = &view.lists.computers;
    rows.iter().find(|row| row.id == id).unwrap()
}

#[test]
fn shows_each_entry_by_what_the_human_connected_it_as_and_whether_a_line_stands() {
    let mut changed = link("changed", Some(3));
    changed.destination = "elsewhere".to_owned();
    let mut again = link("again", Some(4));
    again.instead = Some(computer(5, Some("again"), "new.local"));
    let bad = ("bad".to_owned(), Err("its ssh is missing".to_owned()));
    let view = seen(
        vec![
            entry("mac"),
            entry("new"),
            entry("changed"),
            entry("again"),
            bad,
        ],
        (
            vec![link("mac", Some(1)), changed, again, link("gone", None)],
            vec![
                computer(1, Some("Work Mac"), "work.local"),
                computer(3, None, "three"),
                computer(4, None, "four"),
            ],
        ),
        Connected::one(&id(1), None),
        &[(3, 2)],
    );
    let states: Vec<_> = view
        .lists
        .computers
        .iter()
        .map(|row| (row.id.as_str(), row.state, row.is_connected_to))
        .collect();
    assert_eq!(
        states,
        [
            ("entry:again", ComputerState::Connecting, true),
            ("entry:bad", ComputerState::Unusable, false),
            ("entry:changed", ComputerState::Changed, true),
            ("entry:gone", ComputerState::Unusable, true),
            ("entry:mac", ComputerState::Connected, true),
            ("entry:new", ComputerState::Unconfirmed, false),
        ]
    );
    let mac = row(&view, "entry:mac");
    assert_eq!(
        (&mac.name, &mac.called, &mac.ssh, &mac.host),
        (
            &Some("mac".to_owned()),
            &Some(name("work-mac")),
            &Some("my-mac".to_owned()),
            &Some("work.local".to_owned())
        )
    );
    assert_eq!(row(&view, "entry:changed").waiting, 2);
    assert_eq!(
        row(&view, "entry:bad").problem.as_deref(),
        Some("its ssh is missing")
    );
    let instead = ComputerInstead {
        id: id(5),
        name: Some("again".to_owned()),
        host: "new.local".to_owned(),
    };
    assert_eq!(row(&view, "entry:again").instead, Some(instead));
    assert_eq!(view.fields.problem.as_deref(), Some("of the table"));
    assert_eq!(view.fields.called_there, Some(name("desk")));
}

#[test]
fn shows_after_them_each_that_connects_by_itself_and_what_it_says_only_as_text() {
    let host = format!("lab\u{1b}[2J\n{}", "x".repeat(1000));
    let view = seen(
        vec![entry("mac")],
        (
            Vec::new(),
            vec![
                computer(2, Some("lab"), &host),
                computer(3, Some("..."), "..."),
            ],
        ),
        Connected::one(&id(2), None),
        &[(3, 1)],
    );
    let rows = &view.lists.computers;
    let shown: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.name.as_deref(),
                row.state,
                row.waiting,
                row.ssh.is_some(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (Some("mac"), ComputerState::Unconfirmed, 0, true),
            (Some("lab"), ComputerState::Connected, 0, false),
            (None, ComputerState::Away, 1, false),
        ]
    );
    let host = rows[1].host.as_ref().unwrap();
    assert!(
        host.starts_with("lab [2J xxx") && host.len() <= COMPUTER_TEXT_MAX_BYTES,
        "{host}"
    );
}
