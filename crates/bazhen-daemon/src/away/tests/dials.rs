//! What this computer dials, with a program of the test's own in the place of `ssh`.

use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};

use bazhen_protocol::ids::DeviceId;
use bazhen_protocol::mail_events::AwayRefused;

use super::*;
use crate::away::dial::EnvNow;
use crate::away::tries::{Ask, How};
use crate::config::{NamedComputer, NamedComputers};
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
    runtime: tokio::runtime::Runtime,
    /// Where the environment in force says ssh's agent is.
    agent: Arc<Mutex<&'static str>>,
}

/// The computer `mac` as `config.toml` names it, to be reached at `ssh`.
fn entry(called: &str, ssh: &str) -> (String, Result<NamedComputer, String>) {
    let entry = NamedComputer {
        name: name(called),
        ssh: ssh.to_owned(),
    };
    (called.to_owned(), Ok(entry))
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
    /// One whose `ssh` does `does`, with `mac` named and connected at `my-host`.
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
        dialler.names([entry("mac", "my-host")]);
        connect(&dialler.f, "mac");
        dialler
    }

    fn does(&self, does: &str) {
        std::fs::write(self.dir.path().join("does"), does).unwrap();
    }

    fn names<const N: usize>(&self, named: [(String, Result<NamedComputer, String>); N]) {
        let named = named.into();
        self.in_force(
            true,
            NamedComputers {
                named,
                problem: None,
            },
            None,
        );
    }

    /// Applies a config, as a reload does: whether its file was found, the computers it names, and
    /// what it calls this one.
    fn in_force(&self, found: bool, computers: NamedComputers, called: Option<&str>) {
        self.f.shared.live.replace(InForce {
            found,
            computers,
            computer_name: called.map(str::to_owned),
            ..InForce::default()
        });
        self.f.shared.lines.settle();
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
                () = follow(self.f.shared.clone(), self.env(), stop.clone()) => panic!("it ended"),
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
        let shown = self.f.shared.lines.shown(&name("mac"));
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
fn dials_only_what_the_human_connected_to_the_letter() {
    let dialler = Dialler::new(UNREACHABLE);
    for link in ["changed", "Case", "broken"] {
        connect(&dialler.f, link);
    }
    let broken = ("broken".to_owned(), Err("its ssh is missing".to_owned()));
    dialler.names([
        entry("mac", "my-host"),
        entry("new", "never-connected"),
        entry("changed", "elsewhere"),
        entry("case", "my-host"),
        broken,
    ]);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::Unreachable).await;
        // Whatever else is asked: a press of Try again, or this computer waking.
        for link in ["new", "changed", "case", "broken"] {
            assert!(
                !dialler.f.shared.lines.ask(&name(link), Ask::Again),
                "{link}"
            );
        }
        dialler.f.shared.lines.woke();
        eventually(|| dialler.ran() == 2).await;
    });
    assert_eq!(dialler.lines("ran"), ["my-host"; 2]);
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
        let due = dialler.f.shared.lines.due(&name("mac"), false).unwrap();
        assert!(due < Instant::now() + Duration::from_secs(5), "{due:?}");
    });
}

/// What is known of a computer that is dialled, on a clock that stands still but for what a test
/// lets pass.
struct Known(Lines);

impl Known {
    fn new() -> Self {
        let lines = Lines::default();
        lines.dials_these(&[(name("mac"), Some(host(1)), true)]);
        Self(lines)
    }

    /// A try that came to nothing, or whose line stood for `stood` seconds, ends as `how`.
    async fn tries(&self, stood: Option<u64>, how: How) {
        self.0.tries(&name("mac"));
        if let Some(stood) = stood {
            self.0.stood(&name("mac"), &host(1));
            passes(stood).await;
        }
        self.0.tried(&name("mac"), (how, None));
    }

    /// In how many seconds the next is due, with nobody needing it.
    fn due(&self) -> f64 {
        let due = self.0.due(&name("mac"), false).unwrap();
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
        for (after, at_once) in [(119, true), (120, false)] {
            known.0.tries(&name("mac"));
            known.0.stood(&name("mac"), &host(1));
            known.0.woke();
            passes(after).await;
            known.0.tried(&name("mac"), (lost, None));
            let is_due = known.due() < 0.1;
            let held = known.0.shown(&name("mac")).unwrap().held;
            assert_eq!(
                (is_due, held == AwayHeld::Connecting),
                (at_once, at_once),
                "{after}"
            );
        }
        known.0.woke();
        known.tries(None, lost).await;
        assert!((known.due() - QUARTER).abs() < 1.0, "{}", known.due());
        // Only the human has it go on there, whatever wakes.
        known
            .tries(None, How::Held(AwayHeld::AnotherComputer))
            .await;
        known.0.woke();
        assert_eq!(known.0.due(&name("mac"), true), None);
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
        dialler.f.shared.lines.ask(&name("mac"), Ask::Again);
        eventually(|| dialler.ran() == 2).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
    });
    assert_eq!(dialler.lines("agent"), ["", "/new/agent"]);
}

#[test]
fn one_that_cant_be_disconnected_holds_back_no_other_and_is_disconnected_once_it_can_be() {
    let dialler = known(&stands(&host(1)));
    connect(&dialler.f, "gone");
    let is_there = || {
        let links = dialler.f.shared.store.reader().unwrap();
        let links = links.reads().computers().unwrap().links;
        links.iter().any(|link| link.name.is(&name("gone")))
    };
    sql(
        &dialler.f,
        "CREATE TRIGGER stuck BEFORE DELETE ON computer_links WHEN OLD.name = 'gone'
         BEGIN SELECT RAISE(ABORT, 'stuck'); END;",
    );
    dialler.while_it_dials(async {
        dialler.is_up().await;
        assert!(is_there());
        sql(&dialler.f, "DROP TRIGGER stuck;");
        eventually(|| !is_there()).await;
    });
}

#[test]
fn the_end_that_dials_says_nothing_before_it_was_greeted() {
    let f = daemon("pc");
    connect(&f, "mac");
    let ended = scripted(&f, dialling("mac"), |mut far| async move {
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
        dialler.f.shared.lines.ask(&name("mac"), Ask::Again);
        eventually(|| dialler.ran() == ran + 1).await;
        dialler.is_held(AwayHeld::NotLetIn).await;
        let shown = dialler.f.shared.lines.shown(&name("mac")).unwrap();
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
        let due = dialler.f.shared.lines.due(&name("mac"), true).unwrap();
        assert!(due > Instant::now() + Duration::from_mins(14), "{due:?}");
    });
}

#[test]
fn disconnecting_ends_the_line_and_its_ssh_with_it_and_gives_up_what_waits() {
    // One that reads and never answers, so the message goes on waiting.
    let dialler = known(&stands(&host(1)));
    dialler.while_it_dials(async {
        dialler.is_up().await;
        let id = dialler.writes("hello").await;
        let why = AwayRefused::Disconnected;
        let was = dial::disconnect(&dialler.f.shared, &name("mac"), why).await;
        assert_eq!(was, Ok(true));
        eventually(|| dialler.lines("over").len() == 2).await;
        eventually(|| dialler.held().is_none()).await;
        assert_eq!(sent_state(&dialler.f, &id), AwayState::Refused);
        let [told] = dialler.told().try_into().unwrap();
        let words = format!(
            "Your message {id} to bob on the computer mac was given up: the human disconnected mac."
        );
        assert!(told.contains(&words), "{told}");
        let again = dial::disconnect(&dialler.f.shared, &name("mac"), why).await;
        assert_eq!(again, Ok(false));
    });
    assert_eq!(dialler.ran(), 1);
}

#[test]
fn an_entry_taken_out_gives_up_what_waits_and_one_that_only_cant_be_read_doesnt() {
    let dialler = known(NOT_LET_IN);
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::NotLetIn).await;
        let id = dialler.writes("hello").await;
        let is_off = || dialler.held() == Some(AwayHeld::NotConnected);
        let named = dialler.f.shared.live.now().computers.clone();
        // A file that isn't there, and one with a mistake that may hide the entry.
        for (found, problem) in [(false, None), (true, Some("not a table".to_owned()))] {
            let read = NamedComputers {
                problem,
                ..NamedComputers::default()
            };
            dialler.in_force(found, read, None);
            eventually(is_off).await;
            assert_eq!(sent_state(&dialler.f, &id), AwayState::Waiting);
            dialler.in_force(true, named.clone(), None);
            eventually(|| !is_off()).await;
        }
        dialler.names([]);
        eventually(|| sent_state(&dialler.f, &id) == AwayState::Refused).await;
        let told = dialler.told().pop().unwrap();
        let why = "was given up: mac was taken out of config.toml.";
        assert!(told.contains(why), "{told}");
    });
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
        let named = dialler.f.shared.live.now().computers.clone();
        dialler.in_force(true, named, Some("Desk"));
        eventually(|| greets("Desk")).await;
        dialler.is_up().await;
    });
    assert_eq!(dialler.ran(), 2);
}

#[test]
fn as_the_daemon_stops_it_waits_for_no_ssh_and_leaves_none_behind() {
    let dialler = known(&stands(&host(1)));
    let stop = CancellationToken::new();
    let took = dialler.runtime.block_on(async {
        let follow = follow(dialler.f.shared.clone(), dialler.env(), stop.clone());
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

/// What a press answers.
async fn pressed(answer: impl Future<Output = Response>) -> (u16, String) {
    let answer = answer.await;
    let status = answer.status().as_u16();
    let body = axum::body::to_bytes(answer.into_body(), 1 << 20).await;
    let body = String::from_utf8(body.unwrap().to_vec()).unwrap();
    (status, body)
}

fn phone() -> PairedDevice {
    let id = "dev_0190c3b2a1d47a3b8c1d2e3f4a5b6c7d";
    PairedDevice(DeviceId::parse(id).unwrap())
}

impl Dialler {
    async fn presses_connect(
        &self,
        device: Result<PairedDevice, NotPaired>,
        called: &str,
        asked: Value,
    ) -> (u16, String) {
        let (state, path) = (State(self.f.shared.clone()), PathId(called.to_owned()));
        pressed(settings::connect(
            state,
            path,
            device,
            Bytes::from(asked.to_string()),
        ))
        .await
    }

    async fn presses(&self, what: &str, called: &str) -> u16 {
        let (state, path) = (State(self.f.shared.clone()), PathId(called.to_owned()));
        let answer = async {
            match what {
                "disconnect" => settings::disconnect(state, path, Ok(phone())).await,
                "retry" => settings::retry(state, path, Ok(phone())).await,
                "forget" => settings::forget(state, path, Ok(phone())).await,
                other => panic!("no press is called {other}"),
            }
        };
        pressed(answer).await.0
    }
}

#[test]
fn connect_counts_from_a_paired_device_for_the_very_entry_it_showed() {
    let dialler = Dialler::new(&stands(&host(1)));
    dialler.names([entry("mac", "my-host"), entry("lab", "me@lab")]);
    let connected = || {
        let reader = dialler.f.shared.store.reader().unwrap();
        let links = reader.reads().computers().unwrap().links;
        links.iter().any(|link| link.name.is(&name("lab")))
    };
    let shown = || json!({ "ssh": "me@lab" });
    dialler.runtime.block_on(async {
        let status =
            async |device, called, asked| dialler.presses_connect(device, called, asked).await.0;
        assert_eq!(status(Err(NotPaired), "lab", shown()).await, 403);
        assert_eq!(
            status(Ok(phone()), "lab", json!({ "ssh": "lab" })).await,
            409
        );
        assert_eq!(
            status(Ok(phone()), "lab", json!({ "ssh": "-oX=y" })).await,
            400
        );
        assert_eq!(status(Ok(phone()), "other", shown()).await, 404);
        assert_eq!(status(Ok(phone()), "../lab", shown()).await, 404);
        // One nobody was shown.
        let accepts = json!({ "ssh": "me@lab", "accepts": host(4) });
        assert_eq!(status(Ok(phone()), "lab", accepts).await, 409);
        assert!(!connected());
        assert_eq!(status(Ok(phone()), "lab", shown()).await, 204);
        assert!(connected());
        for what in ["disconnect", "retry", "forget"] {
            assert_ne!(dialler.presses(what, "none").await, 204, "{what}");
        }
    });
}

#[test]
fn another_bazhen_there_is_dialled_no_more_until_the_human_accepts_that_one() {
    let dialler = known(&stands(&host(2)));
    dialler.while_it_dials(async {
        dialler.is_held(AwayHeld::AnotherComputer).await;
        let id = dialler.writes("for the one before").await;
        dialler.f.shared.lines.woke();
        let asks = |accepts| json!({ "ssh": "my-host", "accepts": accepts });
        let (status, _) = dialler
            .presses_connect(Ok(phone()), "mac", asks(host(3)))
            .await;
        assert_eq!((status, dialler.ran()), (409, 1));
        let (status, why) = dialler
            .presses_connect(Ok(phone()), "mac", asks(host(2)))
            .await;
        assert_eq!(status, 204, "{why}");
        eventually(|| dialler.f.shared.lines.connected().has(&host(2))).await;
        assert_eq!(sent_state(&dialler.f, &id), AwayState::Refused);
        let [told] = dialler.told().try_into().unwrap();
        let why = "was given up: the human connected another Bazhen in the place of mac.";
        assert!(told.contains(why), "{told}");
    });
}

#[test]
fn forgets_only_a_computer_that_connected_by_itself_and_isnt_connected_now() {
    let dialler = known(NOT_LET_IN);
    let f = &dialler.f;
    let lab = host(3);
    let ended = scripted(f, Side::dialled(), |mut far| {
        let (dialler, lab) = (&dialler, lab.clone());
        async move {
            far.greet(&lab, Some("lab"));
            far.next(|line| line.agents).await;
            assert_eq!(dialler.presses("forget", lab.as_str()).await, 409);
        }
    });
    assert!(matches!(ended, Ended::Gone), "{ended:?}");
    dialler.runtime.block_on(async {
        let id = kept(send_on(f, "hello", "bob", "lab", "hello").await);
        assert_eq!(dialler.presses("forget", host(1).as_str()).await, 404);
        assert_eq!(dialler.presses("forget", lab.as_str()).await, 204);
        assert_eq!(sent_state(f, &id), AwayState::Refused);
        assert_eq!(dialler.told().len(), 1);
        assert_eq!(dialler.presses("forget", lab.as_str()).await, 404);
    });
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
