//! What a press in Settings does, on daemons that dial with a program in the place of `ssh`.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::response::Response;
use bazhen_away::line::{Ended, Side};
use bazhen_away::testing::{NOT_LET_IN, UNREACHABLE, stands};
use bazhen_protocol::ids::{DeviceId, HostId};
use bazhen_protocol::mail::AwayHeld;
use bazhen_protocol::mail_events::AwayState;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::paired::{NotPaired, PairedDevice};
use crate::routes::PathId;
use crate::testing::away::*;

/// The status a press answers with.
async fn pressed(answer: impl Future<Output = Response>) -> u16 {
    answer.await.status().as_u16()
}

fn phone() -> PairedDevice {
    let id = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    PairedDevice(DeviceId::parse(id).unwrap())
}

impl Dialler {
    async fn presses_with(
        &self,
        device: Result<PairedDevice, NotPaired>,
        what: &str,
        id: &HostId,
        asked: Value,
    ) -> u16 {
        let (state, path) = (State(self.f.shared.clone()), PathId(id.to_string()));
        let asked = Bytes::from(asked.to_string());
        match what {
            "connect" => {
                pressed(crate::computer_settings::connect(
                    state, path, device, asked,
                ))
                .await
            }
            "change" => pressed(crate::computer_settings::change(state, path, device, asked)).await,
            other => panic!("no press with a body is called {other}"),
        }
    }

    async fn names(&self, device: Result<PairedDevice, NotPaired>, to: &Value) -> u16 {
        let asked = Bytes::from(json!({ "name": to }).to_string());
        pressed(crate::computer_settings::name(
            State(self.f.shared.clone()),
            device,
            asked,
        ))
        .await
    }

    async fn presses(&self, what: &str, id: &HostId) -> u16 {
        self.presses_from(Ok(phone()), what, id.as_str()).await
    }

    async fn presses_from(
        &self,
        device: Result<PairedDevice, NotPaired>,
        what: &str,
        id: &str,
    ) -> u16 {
        let (state, path) = (State(self.f.shared.clone()), PathId(id.to_owned()));
        let answer = async {
            match what {
                "disconnect" => crate::computer_settings::disconnect(state, path, device).await,
                "retry" => crate::computer_settings::retry(state, path, device).await,
                other => panic!("no press is called {other}"),
            }
        };
        pressed(answer).await
    }
}

#[test]
fn a_new_ssh_is_dialled_at_once_in_place_of_the_line_by_the_old_one_and_a_new_name_dials_nothing() {
    let dialler = Dialler::new(&stands(&host(1)));
    let press = async |asked| {
        dialler
            .presses_with(Ok(phone()), "change", &host(1), asked)
            .await
    };
    dialler.while_it_dials(async {
        dialler.is_up().await;
        assert_eq!(press(json!({ "name": "Work Mac" })).await, 204);
        assert_eq!(press(json!({ "ssh": "new-host" })).await, 204);
        eventually(|| dialler.ran() == 2 && dialler.lines("over").len() == 1).await;
        dialler.is_up().await;
    });
    assert_eq!(dialler.lines("ran"), ["my-host", "new-host"]);
}

#[test]
fn a_new_ssh_is_tried_at_once_where_the_old_one_led_to_another_bazhen() {
    let dialler = Dialler::new(&stands(&host(2)));
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::AnotherComputer).await;
        dialler.does(&stands(&host(1)));
        let (new, asked) = (host(1), json!({ "ssh": "new-host" }));
        let changed = dialler.presses_with(Ok(phone()), "change", &new, asked);
        assert_eq!(changed.await, 204);
        dialler.is_up().await;
    });
    assert_eq!(dialler.lines("ran"), ["my-host", "new-host"]);
}

#[test]
fn turning_messages_off_ends_the_line_and_its_ssh_with_it_and_gives_up_what_waits() {
    // One that reads and never answers, so the message goes on waiting.
    let dialler = known(&stands(&host(1)));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        let id = dialler.writes("hello").await;
        assert_eq!(dialler.presses("disconnect", &host(1)).await, 204);
        eventually(|| dialler.lines("over").len() == 2).await;
        eventually(|| dialler.held().is_none()).await;
        assert_eq!(sent_state(&dialler.f, &id), AwayState::Refused);
        let [told] = dialler.told().try_into().unwrap();
        let words = format!(
            "Your message {id} to bob on the computer mac was given up: the human turned messages \
             with mac off."
        );
        assert!(told.contains(&words), "{told}");
        assert_eq!(dialler.presses("disconnect", &host(1)).await, 404);
        assert_eq!(dialler.presses("retry", &host(1)).await, 409);
    });
    assert_eq!(dialler.ran(), 1);
}

#[test]
fn a_new_name_of_this_computer_is_told_at_once_on_a_line_dialled_anew() {
    let dialler = known(&stands(&host(1)));
    let greets = |called: &str| {
        let name = format!("\"name\":\"{called}\"");
        dialler
            .lines("heard")
            .iter()
            .any(|line| line.contains(&name))
    };
    dialler.while_it_dials(async {
        dialler.is_up().await;
        assert_eq!(dialler.names(Ok(phone()), &json!("Desk")).await, 204);
        eventually(|| greets("Desk")).await;
        dialler.is_up().await;
        // The same again ends no line.
        assert_eq!(dialler.names(Ok(phone()), &json!("Desk")).await, 204);
        dialler.is_up().await;
    });
    assert_eq!(dialler.ran(), 2);
}

#[test]
fn only_a_paired_device_names_this_computer_or_gives_it_its_hosts_name_again() {
    let dialler = Dialler::new(UNREACHABLE);
    let f = &dialler.f;
    let called = || {
        let reader = f.shared.store.reader().unwrap();
        reader.reads().computer_name().unwrap()
    };
    let nudge = f.shared.hooks.approvals.nudge.clone();
    f.runtime.block_on(async {
        assert_eq!(dialler.names(Err(NotPaired), &json!("Desk")).await, 403);
        assert_eq!(dialler.names(Ok(phone()), &json!("a\nb")).await, 400);
        assert_eq!((called(), nudge.was_nudged()), (None, false));
        assert_eq!(dialler.names(Ok(phone()), &json!(" Desk ")).await, 204);
        assert_eq!(
            (called().as_deref(), nudge.was_nudged()),
            (Some("Desk"), true)
        );
        assert_eq!(dialler.names(Ok(phone()), &Value::Null).await, 204);
        assert_eq!((called(), nudge.was_nudged()), (None, true));
    });
}

#[test]
fn a_press_counts_only_from_a_paired_device_and_for_a_computer_that_can_be_connected() {
    let dialler = Dialler::new(&stands(&host(1)));
    let f = &dialler.f;
    assert_eq!(begins(f, Side::dialled(), &host(3), "lab"), Ok(()));
    let links = || {
        let reader = f.shared.store.reader().unwrap();
        let links = reader.reads().computer_links().unwrap();
        let link = |link: bazhen_store::ComputerLink| (link.id, link.name, link.destination);
        links.into_iter().map(link).collect::<Vec<_>>()
    };
    let mac = (host(1), name("mac"), "my-host".to_owned());
    let asks = |ssh: &str, called: &str| json!({ "ssh": ssh, "name": called });
    f.runtime.block_on(async {
        let status = async |id: &HostId, asked| {
            let press = dialler.presses_with(Ok(phone()), "connect", id, asked);
            press.await
        };
        let good = || asks("me@dev", "Dev Box");
        assert_eq!(
            dialler
                .presses_with(Err(NotPaired), "connect", &host(4), good())
                .await,
            403
        );
        for what in ["disconnect", "retry"] {
            let id = host(1);
            assert_eq!(
                dialler
                    .presses_from(Err(NotPaired), what, id.as_str())
                    .await,
                403
            );
            assert_eq!(
                dialler.presses_from(Ok(phone()), what, "mac").await,
                404,
                "{what}"
            );
        }
        for bad in [
            asks("-oX=y", "dev"),
            asks("dev", "办公室"),
            json!({ "ssh": "dev" }),
        ] {
            assert_eq!(status(&host(4), bad.clone()).await, 400, "{bad}");
        }
        // This computer itself, one that connects by itself, and names that others have.
        assert_eq!(status(&host_of(f), good()).await, 409);
        assert_eq!(status(&host(3), good()).await, 409);
        for taken in ["Mac", "lab", "PC"] {
            assert_eq!(status(&host(4), asks("dev", taken)).await, 409, "{taken}");
        }
        assert_eq!(links(), std::slice::from_ref(&mac));
        assert_eq!(status(&host(4), good()).await, 204);
        let dev = (host(4), name("dev-box"), "me@dev".to_owned());
        assert_eq!(links(), [dev, mac]);
    });
}

#[test]
fn a_change_does_only_what_it_names_and_turns_nothing_on() {
    let dialler = Dialler::new(UNREACHABLE);
    let f = &dialler.f;
    assert_eq!(begins(f, Side::dialled(), &host(3), "lab"), Ok(()));
    let links = || {
        let reader = f.shared.store.reader().unwrap();
        let links = reader.reads().computer_links().unwrap();
        let link = |link: bazhen_store::ComputerLink| (link.name.to_string(), link.destination);
        links.into_iter().map(link).collect::<Vec<_>>()
    };
    let is = |called: &str, ssh: &str| vec![(called.to_owned(), ssh.to_owned())];
    f.runtime.block_on(async {
        let status = async |device, id: &HostId, asked: &Value| {
            let press = dialler.presses_with(device, "change", id, asked.clone());
            press.await
        };
        let (new_ssh, new_name) = (json!({ "ssh": "me@new" }), json!({ "name": "Work Mac" }));
        assert_eq!(status(Err(NotPaired), &host(1), &new_ssh).await, 403);
        for (asked, answer) in [
            (json!({ "ssh": "-oX=y" }), 400),
            (json!({ "ssh": "new", "name": "办公室" }), 400),
            (json!({ "ssh": "new", "name": "lab" }), 409),
        ] {
            assert_eq!(status(Ok(phone()), &host(1), &asked).await, answer);
        }
        assert_eq!(links(), is("mac", "my-host"));
        assert_eq!(status(Ok(phone()), &host(1), &new_name).await, 204);
        assert_eq!(links(), is("work-mac", "my-host"));
        assert_eq!(status(Ok(phone()), &host(1), &new_ssh).await, 204);
        assert_eq!(links(), is("work-mac", "me@new"));
        // Turned off, one that connects by itself, and one nobody knows.
        assert_eq!(dialler.presses("disconnect", &host(1)).await, 204);
        for id in [host(1), host(3), host(4)] {
            for asked in [&new_ssh, &new_name] {
                assert_eq!(status(Ok(phone()), &id, asked).await, 409, "{id}");
            }
        }
        assert_eq!(links(), []);
    });
}

#[test]
fn another_bazhen_there_is_tried_again_in_15_minutes_and_whoever_wrote_is_told_once() {
    let dialler = known(&stands(&host(2)));
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::AnotherComputer).await;
        let id = dialler.writes("for the right one").await;
        let due = dialler.f.shared.lines.due(&host(1), true).unwrap();
        let minutes = |of| Instant::now() + Duration::from_mins(of);
        assert!(due > minutes(14) && due <= minutes(15), "{due:?}");
        dialler.an_hour_later();
        for ran in [2, 3] {
            assert_eq!(dialler.presses("retry", &host(1)).await, 204);
            eventually(|| dialler.ran() == ran).await;
            dialler.is_held(AwayHeld::AnotherComputer).await;
            eventually(|| !dialler.told().is_empty()).await;
        }
        dialler.does(&stands(&host(1)));
        assert_eq!(dialler.presses("retry", &host(1)).await, 204);
        dialler.is_up().await;
        let heard = || dialler.lines("heard").join("\n");
        eventually(|| heard().contains("for the right one")).await;
        assert_eq!(goes_to(&dialler.f, &id), host(1));
        let [told] = dialler.told().try_into().unwrap();
        let why = AwayHeld::AnotherComputer.why(&name("mac"));
        assert!(told.contains(&format!("still waits here: {why}")), "{told}");
    });
}

#[test]
fn one_that_connects_by_itself_is_forgotten_only_while_it_isnt_connected() {
    let dialler = known(NOT_LET_IN);
    let f = &dialler.f;
    let ended = scripted(f, Side::dialled(), |mut far| {
        let dialler = &dialler;
        async move {
            far.greet(&host(3), Some("lab"));
            far.next(|line| line.agents).await;
            assert_eq!(dialler.presses("disconnect", &host(3)).await, 409);
            assert_eq!(dialler.presses("retry", &host(3)).await, 409);
        }
    });
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
    dialler.runtime.block_on(async {
        let id = kept(send_on(f, "hello", "bob", "lab", "hello").await);
        assert_eq!(dialler.presses("disconnect", &host(3)).await, 204);
        assert_eq!(sent_state(f, &id), AwayState::Refused);
        assert_eq!(dialler.told().len(), 1);
        assert_eq!(dialler.presses("disconnect", &host(3)).await, 404);
    });
}

#[test]
fn a_computer_both_ends_turned_on_is_turned_off_here_though_its_line_stands() {
    let f = daemon("pc");
    connect(&f, "mac", &host(1));
    let ended = scripted(&f, Side::dialled(), |mut far| {
        let shared = f.shared.clone();
        async move {
            far.greet(&host(1), Some("Mac"));
            far.next(|line| line.agents).await;
            let path = PathId(host(1).to_string());
            let off = crate::computer_settings::disconnect(State(shared), path, Ok(phone()));
            assert_eq!(pressed(off).await, 204);
            while far.hears.recv().await.is_some() {}
        }
    });
    assert!(!matches!(ended, Ended::Gone), "{ended:?}");
}
