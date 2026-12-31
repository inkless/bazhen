//! What this computer dials, with a program of the test's own in the place of `ssh`.

use crate::testing::Made as _;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

use bazhen_protocol::ids::DeviceId;

use super::*;
use crate::away::dial::EnvNow;
use crate::away::tries::{Ask, How};
use crate::paired::{NotPaired, PairedDevice};
use crate::testing::TempDir;

/// Notes where it is sent, then does what the test says.
const SSH: &str = r#"#!/bin/sh
while [ "$1" != -- ]; do shift; done
echo "$2" >> "$HOME/ran"
echo "$SSH_AUTH_SOCK" >> "$HOME/agent"
. "$HOME/does"
"#;

/// A daemon that dials `mac`, by a program in the place of `ssh`.
struct Dialler {
    f: Fixture,
    dir: TempDir,
    runtime: crate::testing::Runtime,
    /// Where the environment in force says ssh's agent is.
    agent: Arc<Mutex<&'static str>>,
}

/// Greets as the computer `id`, says that `bob` is open there, and reads until its input ends.
fn stands(id: &HostId) -> String {
    let greeting = json!({ "v": 1, "greeting": {
        "daemonId": id, "host": "mac.local", "version": "1",
    }});
    let agents = json!({ "v": 1, "agents": [bob()] });
    format!(
        "printf '%s\\n' 'Welcome' 'bazhen-remote {greeting}' 'bazhen-remote {agents}'\n\
         cat >> \"$HOME/heard\"\necho over >> \"$HOME/over\"\n"
    )
}

const NOT_LET_IN: &str = "echo 'me@mac: Permission denied (publickey).' >&2; exit 255";
const UNREACHABLE: &str = "echo 'ssh: connect to host mac: timed out' >&2; exit 255";

impl Dialler {
    /// One whose `ssh` does `does`, with `mac`, the computer 1, connected at `my-host`.
    fn new(does: &str) -> Self {
        let dialler = Self {
            f: daemon("pc"),
            dir: TempDir::new("away-dials"),
            runtime: crate::testing::runtime(),
            agent: Arc::default(),
        };
        let ssh = dialler.dir.path().join("ssh");
        std::fs::write(&ssh, SSH).unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        dialler.does(does);
        connect(&dialler.f, "mac", &host(1));
        dialler
    }

    fn does(&self, does: &str) {
        std::fs::write(self.dir.path().join("does"), does).unwrap();
    }

    fn env(&self) -> EnvNow {
        let home = self.dir.path().display().to_string();
        let agent = Arc::clone(&self.agent);
        Arc::new(move || {
            [
                ("HOME", home.clone()),
                ("PATH", format!("{home}:/usr/bin:/bin")),
                ("SSH_AUTH_SOCK", (*agent.lock().unwrap()).to_owned()),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .into()
        })
    }

    /// Dials while `script` runs.
    fn while_it_dials(&self, script: impl Future<Output = ()>) {
        let stop = CancellationToken::new();
        self.runtime.block_on(async {
            tokio::select! {
                () = follow(self.f.shared.for_away.clone(), self.env(), Arc::new(|_| false), stop.clone()) => panic!("it ended"),
                () = script => {}
            }
            // What it left running is gone only once the runtime has gone on.
            eventually(|| self.f.shared.lines.standing().lines.is_empty()).await;
        });
    }

    /// The lines the file `file` has so far.
    fn lines(&self, file: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.path().join(file)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn ran(&self) -> usize {
        self.lines("ran").len()
    }

    fn held(&self) -> Option<AwayHeld> {
        let shown = self.f.shared.lines.shown(&host(1));
        shown.map(|shown| shown.held)
    }

    async fn is_held(&self, held: AwayHeld) {
        eventually(|| self.held() == Some(held)).await;
    }

    async fn is_up(&self) {
        eventually(|| self.f.shared.lines.connected().has(&host(1))).await;
    }

    async fn writes(&self, text: &str) -> MessageId {
        kept(send_on(&self.f, text, "bob", "mac", text).await)
    }

    /// The words Bazhen wrote the sender.
    fn told(&self) -> Vec<String> {
        words(&self.f, &self.f.peer)
    }

    /// As though everything written so far was written an hour ago.
    fn an_hour_later(&self) {
        let ago = written(jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1));
        sql(&self.f, &format!("UPDATE events SET ts = '{ago}'"));
    }
}

/// Stands as [`stands`] does, until the file `dies` is there, then ends as `end` says.
fn stands_until_told(end: &str) -> String {
    let stood = stands(&host(1));
    let (greets, _) = stood.split_once("cat ").unwrap();
    format!("{greets}while [ ! -e \"$HOME/dies\" ]; do sleep 0.05; done\n{end}")
}

/// Has `mac` answered once, so that agents can write to it.
fn known(does: &str) -> Dialler {
    let dialler = Dialler::new(&stands(&host(1)));
    dialler.while_it_dials(dialler.is_up());
    std::fs::remove_file(dialler.dir.path().join("ran")).unwrap();
    dialler.does(does);
    dialler
}

#[test]
fn dials_only_what_the_human_connected() {
    let dialler = Dialler::new(UNREACHABLE);
    // One that connects by itself, which this computer has no way to reach.
    assert_eq!(begins(&dialler.f, Side::dialled(), &host(3), "lab"), Ok(()));
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        assert!(!dialler.f.shared.lines.ask(&host(3), Ask::Again));
        dialler.f.shared.lines.woke();
        eventually(|| dialler.ran() == 2).await;
    });
    assert_eq!(dialler.lines("ran"), ["my-host"; 2]);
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
fn a_line_it_dialled_carries_what_waits_and_is_dialled_again_soon_after_the_other_side_ended_it() {
    let dialler = known(UNREACHABLE);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        dialler.does(&stands(&host(1)));
        dialler.writes("hello").await;
        eventually(|| {
            dialler
                .lines("heard")
                .iter()
                .any(|line| line.contains("hello"))
        })
        .await;
        dialler.is_up().await;
    });
    // As a Bazhen that starts again does: it goes, and ssh with it, with no complaint.
    let ends = stands(&host(1)).replace("cat ", "head -n 1 ");
    let dialler = known(&ends);
    dialler.while_it_dials(eventually(|| dialler.ran() == 2));
}

#[test]
fn a_line_that_was_dead_as_this_computer_woke_is_dialled_anew_as_soon_as_ssh_sees_it() {
    let dialler = known(&stands_until_told(UNREACHABLE));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        dialler.f.shared.lines.woke();
        dialler.does(&stands(&host(1)));
        std::fs::write(dialler.dir.path().join("dies"), "").unwrap();
        eventually(|| dialler.ran() == 2).await;
        dialler.is_up().await;
    });
}

#[test]
fn a_bazhen_that_takes_a_while_to_start_again_is_tried_soon_though_nobody_needs_it() {
    let dialler = known(&stands_until_told("exit 0"));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        let refused = json!({ "v": 1, "refused": { "code": "not_running", "message": "m" } });
        dialler.does(&format!("echo 'bazhen-remote {refused}'; exit 3"));
        std::fs::write(dialler.dir.path().join("dies"), "").unwrap();
        eventually(|| dialler.ran() == 2).await;
        dialler.is_held(AwayHeld::NotRunning).await;
        let due = dialler.f.shared.lines.due(&host(1), false).unwrap();
        assert!(due < Instant::now() + Duration::from_secs(5), "{due:?}");
    });
}

/// What is known of a computer that is dialled, on a clock that stands still but for what a test
/// lets pass.
struct Known(Lines);

impl Known {
    fn new() -> Self {
        let lines = Lines::default();
        lines.dials_these(&[host(1)]);
        Self(lines)
    }

    /// A try that came to nothing, or whose line stood for `stood` seconds, ends as `how`.
    async fn tries(&self, stood: Option<u64>, how: How) {
        let over = CancellationToken::new();
        assert!(self.0.tries(&host(1), &over));
        if let Some(stood) = stood {
            self.0.stood(&host(1));
            passes(stood).await;
        }
        self.0.tried(&host(1), (how, None), &over);
    }

    /// In how many seconds the next is due, with nobody needing it.
    fn due(&self) -> f64 {
        let due = self.0.due(&host(1), false).unwrap();
        due.saturating_duration_since(Instant::now()).as_secs_f64()
    }
}

async fn passes(seconds: u64) {
    tokio::time::advance(Duration::from_secs(seconds)).await;
}

const QUARTER: f64 = 900.0;

#[test]
fn a_wake_counts_once_and_only_for_a_line_that_ends_within_two_minutes_of_it() {
    crate::testing::paused().block_on(async {
        let (lost, known) = (How::Held(AwayHeld::Unreachable), Known::new());
        let over = CancellationToken::new();
        for (after, at_once) in [(119, true), (120, false)] {
            known.0.tries(&host(1), &over);
            known.0.stood(&host(1));
            known.0.woke();
            passes(after).await;
            known.0.tried(&host(1), (lost, None), &over);
            let is_due = known.due() < 0.1;
            let held = known.0.shown(&host(1)).unwrap().held;
            assert_eq!(
                (is_due, held == AwayHeld::Connecting),
                (at_once, at_once),
                "{after}"
            );
        }
        known.0.woke();
        known.tries(None, lost).await;
        assert!((known.due() - QUARTER).abs() < 1.0, "{}", known.due());
    });
}

#[test]
fn what_an_ssh_came_to_that_another_took_the_place_of_says_nothing_of_the_new_one() {
    crate::testing::paused().block_on(async {
        let (known, over) = (Known::new(), CancellationToken::new());
        assert!(known.0.tries(&host(1), &over));
        over.cancel();
        known.0.dials_anew(&host(1));
        let new = known.0.shown(&host(1));
        let refused = How::Held(AwayHeld::AnotherComputer);
        known.0.tried(&host(1), (refused, None), &over);
        assert!(!known.0.tries(&host(1), &over));
        assert_eq!((known.0.shown(&host(1)), known.due()), (new, 0.0));
        // Nor is one tried that this computer connects to no more.
        known.0.dials_these(&[]);
        assert!(!known.0.tries(&host(1), &CancellationToken::new()));
    });
}

#[test]
fn a_bazhen_that_ended_a_line_is_tried_soon_for_ten_minutes_while_none_runs_there() {
    crate::testing::paused().block_on(async {
        let (stopped, known) = (How::Held(AwayHeld::NotRunning), Known::new());
        known.tries(None, stopped).await;
        assert!(known.due() > 60.0, "one that never ended a line");
        known.tries(Some(60), How::Ended).await;
        for passed in [0, 300, 299] {
            passes(passed).await;
            known.tries(None, stopped).await;
            assert!(known.due() <= 60.0, "{passed}: {}", known.due());
        }
        passes(1).await;
        assert!(known.due() > 60.0, "{}", known.due());
        // One that can't be reached since is no Bazhen that starts again.
        known.tries(Some(60), How::Ended).await;
        known.tries(None, How::Held(AwayHeld::Unreachable)).await;
        known.tries(None, stopped).await;
        assert!(known.due() > 60.0, "{}", known.due());
    });
}

#[test]
fn a_line_that_ends_as_soon_as_it_stands_is_dialled_ever_later_until_one_stood_a_minute() {
    crate::testing::paused().block_on(async {
        let known = Known::new();
        let mut most = Vec::new();
        for stood in [0, 0, 0, 59, 60, 0] {
            known.tries(Some(stood), How::Ended).await;
            // Chance takes a quarter off at most.
            most.push(known.due());
        }
        let expected = [1.0, 2.0, 4.0, 8.0, 1.0, 2.0];
        for (due, most) in most.iter().zip(expected) {
            assert!((most * 0.75..=most).contains(due), "{due} of {most}");
        }
    });
}

#[test]
fn each_ssh_is_given_the_environment_as_it_is_then() {
    let dialler = known(NOT_LET_IN);
    *dialler.agent.lock().unwrap() = "";
    std::fs::remove_file(dialler.dir.path().join("agent")).unwrap();
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::NotLetIn).await;
        *dialler.agent.lock().unwrap() = "/new/agent";
        dialler.f.shared.lines.ask(&host(1), Ask::Again);
        eventually(|| dialler.ran() == 2).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
    });
    assert_eq!(dialler.lines("agent"), ["", "/new/agent"]);
}

#[test]
fn the_end_that_dials_says_nothing_before_it_was_greeted() {
    let f = daemon("pc");
    connect(&f, "mac", &host(1));
    let ended = scripted(&f, dialling(&host(1)), |mut far| async move {
        let early = tokio::time::timeout(Duration::from_millis(100), far.hear()).await;
        assert!(early.is_err(), "{early:?}");
        far.greet(&host(1), None);
        assert!(far.hear().await.greeting.is_some());
    });
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
}

#[test]
fn a_sender_is_told_once_that_its_message_waits_as_ssh_isnt_let_in_and_never_in_ssh_s_own_words() {
    let dialler = known(UNREACHABLE);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        let id = dialler.writes("hello").await;
        eventually(|| dialler.ran() >= 2).await;
        dialler.is_held(AwayHeld::Unreachable).await;
        assert_eq!(dialler.told(), Vec::<String>::new());
        dialler.an_hour_later();
        dialler.does(NOT_LET_IN);
        dialler.is_held(AwayHeld::NotLetIn).await;
        eventually(|| !dialler.told().is_empty()).await;
        let ran = dialler.ran();
        dialler.f.shared.lines.ask(&host(1), Ask::Again);
        eventually(|| dialler.ran() == ran + 1).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
        let shown = dialler.f.shared.lines.shown(&host(1)).unwrap();
        let said = "me@mac: Permission denied (publickey).";
        assert_eq!(shown.said.as_deref(), Some(said));
        let why = AwayHeld::NotLetIn.why(&name("mac"));
        assert!(!why.contains("publickey") && !why.contains("me@"), "{why}");
        let [told] = dialler.told().try_into().unwrap();
        let words = format!("Your message {id} to bob on the computer mac still waits here: {why}");
        assert!(told.contains(&words), "{told}");
    });
}

#[test]
fn a_new_message_has_no_ssh_tried_again_that_wasnt_let_in_within_the_minute() {
    let dialler = known(NOT_LET_IN);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::NotLetIn).await;
        dialler.writes("hello").await;
        assert_eq!(dialler.held(), Some(AwayHeld::NotLetIn));
        let due = dialler.f.shared.lines.due(&host(1), true).unwrap();
        assert!(due > Instant::now() + Duration::from_mins(14), "{due:?}");
    });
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
fn as_the_daemon_stops_it_waits_for_no_ssh_and_leaves_none_behind() {
    let dialler = known(&stands(&host(1)));
    let stop = CancellationToken::new();
    let took = dialler.runtime.block_on(async {
        let follow = follow(
            dialler.f.shared.for_away.clone(),
            dialler.env(),
            Arc::new(|_| false),
            stop.clone(),
        );
        let stops = async {
            dialler.is_up().await;
            stop.cancel();
            Instant::now()
        };
        let ((), at) = tokio::join!(follow, stops);
        at.elapsed()
    });
    assert!(took < Duration::from_secs(1), "{took:?}");
    dialler
        .runtime
        .block_on(eventually(|| dialler.lines("over").len() == 2));
}

#[test]
fn tells_that_this_computer_slept_by_the_wall_s_clock_alone() {
    let clocks = [(5, 5), (5, 34), (5, 36), (3600, 3600), (5, 0)];
    assert_eq!(
        clocks.map(|(ours, walls)| dial::slept_for(ours, walls)),
        [false, false, true, false, false]
    );
}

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

#[test]
fn keeps_each_computer_it_didnt_let_in_once_until_it_is_let_in() {
    let f = daemon("pc");
    let turned = |id: u8, called: &str| begins(&f, Side::dialled(), &host(id), called);
    assert_eq!(turned(1, "mac"), Ok(()));
    for _ in 0..2 {
        assert_eq!(turned(2, "mac"), Err("name_taken".to_owned()));
    }
    let kept = || {
        let rows = f.shared.lines.turned_away();
        let row = |row: &TurnedAwayRow| (row.id.clone(), row.name.clone(), row.why);
        rows.iter().map(row).collect::<Vec<_>>()
    };
    let taken = bazhen_protocol::views::TurnedAway::NameTaken;
    assert_eq!(kept(), [(host(2), Some("mac".to_owned()), taken)]);
    assert_eq!(turned(2, "lab"), Ok(()));
    assert_eq!(kept(), []);
}
