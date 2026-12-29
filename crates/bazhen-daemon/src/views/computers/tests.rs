use bazhen_protocol::names::ComputerName;
use bazhen_protocol::views::{ComputerRow, ComputerState, ComputersView};
use bazhen_store::{ComputerLink, Computers, OtherComputer};

use super::*;

fn id(n: u8) -> HostId {
    HostId::parse(&format!("host_019000000000700080000000000000{n:02}")).unwrap()
}

fn name(text: &str) -> ComputerName {
    ComputerName::parse(text).unwrap()
}

fn link(called: &str, n: u8) -> ComputerLink {
    ComputerLink {
        id: id(n),
        name: name(called),
        destination: format!("my-{called}"),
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
    (links, known): (Vec<ComputerLink>, Vec<OtherComputer>),
    connected: Connected,
    waits: &[(u8, u64)],
) -> ComputersView {
    let known = Known {
        name: Some("Desk".to_owned()),
        host: "desk\u{1b}.local",
        connected,
        lines: &Lines::default(),
        computers: Computers {
            here: Some(name("desk")),
            known,
            links,
        },
        waits: waits.iter().map(|(n, count)| (id(*n), *count)).collect(),
    };
    view(&known, ViewerClass::Device)
}

#[test]
fn shows_each_the_human_connected_by_what_they_called_it_and_whether_a_line_stands() {
    let view = seen(
        (
            vec![link("mac", 1), link("new", 2)],
            vec![computer(1, Some("Work Mac"), "work.local")],
        ),
        Connected::one(&id(1), None),
        &[(2, 2)],
    );
    let row = |n: u8, called: &str| ComputerRow {
        id: id(n),
        name: Some(called.to_owned()),
        called: None,
        ssh: Some(format!("my-{called}")),
        state: ComputerState::Connecting,
        host: None,
        held: None,
        said: None,
        since: None,
        waiting: 0,
    };
    assert_eq!(
        view.lists.computers,
        [
            ComputerRow {
                called: Some(name("work-mac")),
                state: ComputerState::Connected,
                host: Some("work.local".to_owned()),
                ..row(1, "mac")
            },
            ComputerRow {
                waiting: 2,
                ..row(2, "new")
            },
        ]
    );
}

#[test]
fn says_what_this_computer_is_called_and_its_host_and_what_others_call_it() {
    let fields = seen((vec![], vec![]), Connected::default(), &[]).fields;
    assert_eq!(
        fields,
        ComputersFields {
            may_act: true,
            name: Some("Desk".to_owned()),
            host: "desk .local".to_owned(),
            called_there: Some(name("desk")),
        }
    );
}

#[test]
fn shows_after_them_each_that_connects_by_itself_and_what_it_says_only_as_text() {
    let host = format!("lab\u{1b}[2J\n{}", "x".repeat(1000));
    let view = seen(
        (
            vec![link("mac", 1)],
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
            (Some("mac"), ComputerState::Connecting, 0, true),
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
