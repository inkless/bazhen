use crate::testing::Made as _;
use std::sync::atomic::{AtomicU32, Ordering};

use bazhen_install::stand_in::StandIn as StandInInstall;
use bazhen_store::Store;
use futures_util::FutureExt as _;

use super::ask::tests::{StandIn, commands, file};
use super::*;
use crate::routes::Stop;
use crate::testing::{TempDir, paused, runtime};
use crate::writer;

/// A daemon of an install `0.2.0` that asks a stand-in.
struct Daemon {
    shared: Shared,
    install: Install,
    thread: Option<writer::Thread>,
    _dir: TempDir,
}

impl Daemon {
    fn asking(stand_in: &StandIn) -> Self {
        let dir = TempDir::new("updates");
        let path = dir.path().join("bazhen.db");
        let (store, thread) = writer::start(Store::open(&path).unwrap(), &path).unwrap();
        let install = Install::asking("0.2.0", None, stand_in.source());
        let shared = Shared::new(&"f".repeat(64), Stop::default(), store)
            .with_updates(Updates::of(Some(install.clone())));
        Self {
            shared,
            install,
            thread: Some(thread),
            _dir: dir,
        }
    }

    fn look(&self, now: &str) {
        let commands = commands();
        let looked = look(&self.shared, &self.install, &commands, at(now));
        runtime().block_on(looked).unwrap();
    }

    fn kept(&self) -> Kept {
        kept(&self.shared.store)
    }

    fn switch(&self, on: bool) {
        let switched = self
            .shared
            .store
            .run(move |store| store.write(|w| Ok::<_, AppendError>(w.switch_look(on)?)));
        runtime().block_on(switched).unwrap().unwrap();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

fn kept(store: &writer::Writer) -> Kept {
    store.reader().unwrap().reads().updates().unwrap()
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn heard(kept: &Kept) -> Option<String> {
    kept.heard.as_ref().map(|(version, _)| version.to_string())
}

#[test]
fn asks_once_a_day_and_again_after_a_clock_that_was_wrong() {
    let stand_in = StandIn::answering(200, "", &file("0.3.0"));
    let daemon = Daemon::asking(&stand_in);
    let asked = [
        "2027-02-15T09:12:00Z",
        // As after a restart, which knows only what is kept.
        "2027-02-15T09:13:00Z",
        "2027-02-16T09:11:59Z",
        "2027-02-16T09:12:00Z",
        "2027-02-16T03:00:00Z",
        // The clock was years ahead, and is right again.
        "2031-01-01T00:00:00Z",
        "2027-02-16T12:00:00Z",
    ]
    .map(|now| {
        daemon.look(now);
        stand_in.got().len()
    });
    assert_eq!(asked, [1, 1, 1, 2, 2, 3, 4]);
    let kept = daemon.kept();
    assert_eq!(
        (heard(&kept), kept.failed, kept.looked_at),
        (
            Some("0.3.0".to_owned()),
            None,
            Some(at("2027-02-16T12:00:00Z"))
        )
    );
}

#[test]
fn counts_a_look_that_failed_and_says_why() {
    let stand_in = StandIn::answering(404, "", "");
    let daemon = Daemon::asking(&stand_in);
    let nudge = daemon.shared.hooks.approvals.nudge.clone();
    daemon.look("2027-02-15T09:12:00Z");
    daemon.look("2027-02-15T19:12:00Z");
    assert_eq!(
        (stand_in.got().len(), nudge.was_nudged()),
        (1, true),
        "and the open pages read it"
    );
    assert_eq!(
        daemon.kept().failed.as_deref(),
        Some("GitHub doesn't have the file")
    );
}

#[test]
fn asks_nothing_while_the_switch_is_off() {
    let stand_in = StandIn::answering(200, "", &file("0.3.0"));
    let daemon = Daemon::asking(&stand_in);
    daemon.switch(false);
    daemon.look("2027-02-15T09:12:00Z");
    assert_eq!(
        (stand_in.got(), daemon.kept().looked_at),
        (Vec::new(), None)
    );
    daemon.switch(true);
    daemon.look("2027-02-15T09:12:00Z");
    assert_eq!(stand_in.got().len(), 1);
}

#[test]
fn has_kept_that_it_looks_before_it_is_answered() {
    let (tell, told) = std::sync::mpsc::channel();
    let store = Arc::new(std::sync::OnceLock::<writer::Writer>::new());
    let read = Arc::clone(&store);
    let stand_in = StandIn::with(move |_, _| {
        tell.send(kept(read.get().unwrap()).looked_at).unwrap();
    });
    let daemon = Daemon::asking(&stand_in);
    store.set(daemon.shared.store.clone()).unwrap();
    daemon.look("2027-02-15T09:12:00Z");
    assert_eq!(told.recv().unwrap(), Some(at("2027-02-15T09:12:00Z")));
}

#[test]
fn never_looks_from_a_checkout_nor_as_a_build_that_isnt_a_release() {
    let dir = TempDir::new("updates-install");
    let [install, checkout] = ["bazhen", "target/release"].map(|folder| {
        let folder = dir.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder.join("bazhen-daemon")
    });
    let looks = |program: &std::path::Path, version| {
        Install::of(&bazhen_install::who::this(program, version)).is_some()
    };
    assert_eq!(
        [
            looks(&install, "0.2.0"),
            looks(&install, "0.2.0-beta.1"),
            looks(&install, "0.2.0-dev"),
            looks(&install, "0.2.0-dev+abc"),
            looks(&checkout, "0.2.0"),
        ],
        [true, true, false, false, false]
    );
}

#[test]
fn sees_a_minute_after_the_start_then_hourly_and_as_it_is_told_until_the_stop() {
    let seen = AtomicU32::new(0);
    let (changed, stop) = (Notify::new(), CancellationToken::new());
    paused().block_on(async {
        let looping = each_hour(&changed, &stop, || {
            seen.fetch_add(1, Ordering::Relaxed);
            std::future::ready(())
        });
        let mut looping = std::pin::pin!(looping);
        let mut after = async |wait: Duration| {
            tokio::select! {
                () = &mut looping => panic!("stopped unasked"),
                () = tokio::time::sleep(wait) => {}
            }
            seen.load(Ordering::Relaxed)
        };
        let second = Duration::from_secs(1);
        assert_eq!(after(FIRST.checked_sub(second).unwrap()).await, 0);
        assert_eq!(after(second * 2).await, 1);
        assert_eq!(after(EVERY.checked_sub(second * 2).unwrap()).await, 1);
        assert_eq!(after(second * 2).await, 2);
        changed.notify_one();
        assert_eq!(after(second).await, 3);
        stop.cancel();
        looping.await;
    });
    assert_eq!(seen.load(Ordering::Relaxed), 3);
}

#[test]
fn follows_a_switch_turned_on_with_a_look_at_once() {
    let stand_in = StandIn::answering(200, "", &file("0.3.0"));
    let daemon = Daemon::asking(&stand_in);
    let stop = CancellationToken::new();
    daemon.shared.updates.see();
    runtime().block_on(async {
        let following = follow(daemon.shared.clone(), Arc::new(commands()), stop.clone());
        let mut following = std::pin::pin!(following);
        tokio::select! {
            () = &mut following => panic!("stopped unasked"),
            () = daemon.shared.hooks.approvals.nudge.nudged() => {}
        }
        stop.cancel();
        following.await;
    });
    assert_eq!(heard(&daemon.kept()).as_deref(), Some("0.3.0"));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn gives_up_a_look_under_way_at_the_stop() {
    bazhen_test_signal::require_sandbox().unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    let stand_in = StandIn::with(move |_, connection| {
        tell.send(()).unwrap();
        // Until curl is gone.
        let _ = std::io::Read::read(connection, &mut [0]);
        tell.send(()).unwrap();
    });
    let mut daemon = Daemon::asking(&stand_in);
    // Longer than the test may take.
    daemon.install.source = stand_in.patient();
    let updates = Updates::of(Some(daemon.install.clone()));
    daemon.shared = daemon.shared.clone().with_updates(updates);
    let stop = CancellationToken::new();
    daemon.shared.updates.see();
    let within = Duration::from_secs(5);
    let following = follow(daemon.shared.clone(), Arc::new(commands()), stop.clone());
    let ended = runtime().block_on(async {
        let stopping = tokio::task::spawn_blocking(move || {
            told.recv_timeout(within).unwrap();
            stop.cancel();
            told
        });
        let ended = tokio::time::timeout(within, following).await;
        (ended, stopping.await.unwrap().recv_timeout(within))
    });
    assert_eq!(ended, (Ok(()), Ok(())), "it ended, and so did its curl");
    assert_eq!(daemon.kept().failed.as_deref(), Some("it didn't finish"));
}

fn looks(version: Option<&str>, by: Option<InstalledBy>) -> Updates {
    let stand_in = StandIn::with(|_, _| ());
    Updates::of(version.map(|version| Install::asking(version, by, stand_in.source())))
}

#[test]
fn says_whether_it_looks_by_what_keeps_it_from_it() {
    let kept = |look| Kept {
        look,
        ..Kept::default()
    };
    let install = looks(Some("0.2.0"), None);
    assert_eq!(
        [
            looks(None, None).looking(&kept(true)),
            install.looking(&kept(false)),
            install.looking(&kept(true)),
        ],
        [Looking::Never, Looking::Off, Looking::On]
    );
}

#[test]
fn tells_doctor_of_the_last_look_and_of_a_newer_version_and_nothing_where_it_never_looks() {
    let latest = Latest::read(file("0.3.0").as_bytes()).unwrap();
    let kept = Kept {
        looked_at: Some(at("2027-02-15T09:12:00Z")),
        failed: Some("it took too long".to_owned()),
        heard: Some((latest.checked().unwrap(), latest)),
        ..Kept::default()
    };
    let install = looks(Some("0.2.0"), Some(InstalledBy::Npm));
    assert_eq!(
        install.doctor(&kept),
        Some(Doctor {
            looking: Looking::On,
            looked_at: Some("2027-02-15T09:12:00.000Z".to_owned()),
            failed: Some("it took too long".to_owned()),
            newer: Some(NewerVersion {
                version: "0.3.0".to_owned(),
                command: Some("npm install -g bazhen@latest".to_owned()),
                page: "https://github.com/inkless/bazhen/releases/tag/v0.3.0".to_owned(),
            }),
        })
    );
    assert_eq!(looks(None, None).doctor(&kept), None);
}

#[test]
fn tells_of_a_beta_only_who_has_one() {
    let latest = Latest::read(file("0.3.0-beta.1").as_bytes()).unwrap();
    let kept = Kept {
        heard: Some((latest.checked().unwrap(), latest)),
        look: true,
        ..Kept::default()
    };
    let told = ["0.2.0", "0.2.0-beta.1"].map(|own| {
        let (_, newer) = looks(Some(own), None).state(&kept);
        newer.map(|(newer, _)| newer.version)
    });
    assert_eq!(told, [None, Some("0.3.0-beta.1".to_owned())]);
}

#[test]
fn sees_that_another_version_is_installed_as_a_page_comes_in_sight() {
    let dir = TempDir::new("updates-watch");
    let install = StandInInstall::that("echo bazhen 0.2.0", dir.path()).unwrap();
    let path = dir.path().join("bazhen.db");
    let (store, thread) = writer::start(Store::open(&path).unwrap(), &path).unwrap();
    let shared = Shared::new(&"f".repeat(64), Stop::default(), store)
        .with_updates(Updates::by(Some(install.this())));
    let stop = CancellationToken::new();
    runtime().block_on(async {
        let watching = watch(shared.clone(), stop.clone());
        let using = async {
            let nudged = || shared.hooks.approvals.nudge.nudged();
            install.put("echo bazhen 0.3.0").unwrap();
            let view = shared.presence.view();
            view.report(true, tokio::time::Instant::now());
            nudged().await;
            let newer = shared.updates.installed();
            install.put("echo bazhen 0.2.0").unwrap();
            view.report(false, tokio::time::Instant::now());
            view.report(true, tokio::time::Instant::now());
            nudged().await;
            assert_eq!(
                [newer.as_deref(), shared.updates.installed().as_deref()],
                [Some("0.3.0"), None]
            );
            stop.cancel();
        };
        let both = async { tokio::join!(watching, using) };
        tokio::time::timeout(Duration::from_secs(5), both)
            .await
            .unwrap();
    });
    thread.finish();
}

#[test]
fn has_what_is_installed_looked_at_too_each_day() {
    let stand_in = StandIn::answering(200, "", &file("0.3.0"));
    let daemon = Daemon::asking(&stand_in);
    let is_told = || {
        daemon
            .shared
            .presence
            .came
            .notified()
            .now_or_never()
            .is_some()
    };
    let told = ["2027-02-15T09:12:00Z", "2027-02-15T19:12:00Z"].map(|now| {
        daemon.look(now);
        is_told()
    });
    assert_eq!(told, [true, false]);
}

#[test]
fn takes_over_what_the_last_update_left_as_it_starts() {
    let dir = TempDir::new("updates-left");
    let places = bazhen_install::places::Places::of_home(dir.path());
    let folder = places.root.join("0.2.0");
    std::fs::create_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink("0.2.0", places.root.join("current")).unwrap();
    let left = r#"{"update":{"from":"0.2.0","to":"0.3.0","ended":"wentBack"}}"#;
    std::fs::write(places.root.join("turned.json"), left).unwrap();
    let this = ThisBazhen {
        version: "0.2.0".to_owned(),
        folder: folder.to_str().unwrap().to_owned(),
        by: Some(InstalledBy::Bazhen),
        checkout: false,
    };
    let path = dir.path().join("bazhen.db");
    let (store, thread) = writer::start(Store::open(&path).unwrap(), &path).unwrap();
    let shared =
        Shared::new(&"f".repeat(64), Stop::default(), store).with_updates(Updates::by(Some(this)));
    let stopped = CancellationToken::new();
    stopped.cancel();
    runtime().block_on(watch(shared.clone(), stopped));
    let failed = UpdateFailure {
        to: Some("0.3.0".to_owned()),
        went_back: true,
        why: None,
    };
    assert_eq!(shared.updates.state_of_runs(), (None, Some(failed)));
    thread.finish();
}
