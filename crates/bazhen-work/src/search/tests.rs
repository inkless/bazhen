//! What a search does at its bounds, and once no one waits for it.

use std::sync::mpsc;

use bazhen_daemon::testing::{Daemon, pull};

use super::*;

const LONG: Duration = Duration::from_mins(10);

fn daemon() -> (Daemon, RouteCore) {
    let daemon = Daemon::try_layered(pull(), 100, &[crate::layer()]).unwrap();
    let core = daemon.try_route_core("work").unwrap();
    (daemon, core)
}

/// What a search for `find` answers within `bounds`, told to stop once `goes_on` has said so.
fn found(
    daemon: &Daemon,
    core: &RouteCore,
    find: &str,
    bounds: Bounds,
    goes_on: &(dyn Fn() -> bool + Sync),
) -> Search {
    let known = daemon
        .runtime
        .block_on(core.read(store::known))
        .unwrap()
        .unwrap();
    let asked = Asked {
        find: find.to_owned(),
        ..Asked::default()
    };
    let (wanted, now) = (Wanted::of(asked).unwrap(), crate::config::at(core.config()));
    files::found(
        &core.folders(),
        &now.current(),
        known,
        &wanted,
        bounds,
        goes_on,
    )
    .unwrap()
}

/// Has `count` folders of the notebook with a page each that says `reload`.
fn written(daemon: &Daemon, count: usize) {
    let home = daemon.config().parent().unwrap().canonicalize().unwrap();
    for n in 0..count {
        let folder = home.join(format!("notebook/projects/atlas/tasks/X-{n}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plan.md"), "reload it").unwrap();
    }
}

#[test]
fn says_what_it_left_out_at_each_bound() {
    let (daemon, core) = daemon();
    written(&daemon, 5);
    let within = |bounds| {
        let found = found(&daemon, &core, "reload", bounds, &|| true);
        let results = found.results.len();
        (results, found.left_out, found.more, found.out_of_time)
    };
    assert_eq!(within(BOUNDS), (5, 0, false, false));
    let small = Bounds { file: 8, ..BOUNDS };
    assert_eq!(within(small), (0, 5, false, false));
    let listed = Most {
        files: 3,
        ..BOUNDS.listed
    };
    assert_eq!(within(Bounds { listed, ..BOUNDS }), (3, 0, true, false));
}

#[test]
fn out_of_time_it_answers_what_it_has_and_says_so() {
    let (daemon, core) = daemon();
    written(&daemon, 40);
    let alone = Bounds {
        readers: 1,
        ..BOUNDS
    };
    let after = |asks: usize| {
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let goes_on = || asked.fetch_add(1, Ordering::Relaxed) < asks;
        let found = found(&daemon, &core, "reload", alone, &goes_on);
        (found, asked.into_inner())
    };
    let (whole, asks) = after(usize::MAX);
    assert_eq!((whole.counts.text, whole.out_of_time), (40, false));
    // It asks before each of the forty pages and once at their end, then as often for their titles.
    let (cut, _) = after(asks - 41 - 21);
    assert!(cut.out_of_time && !cut.more);
    assert_eq!((cut.counts.text, cut.left_out), (20, 20));
    let (unlisted, _) = after(0);
    assert!(unlisted.out_of_time && unlisted.more);
    assert_eq!(unlisted.results, []);
}

#[test]
fn a_search_given_up_stops_and_has_the_turn_until_it_has() {
    static TURNS: Semaphore = Semaphore::const_new(1);
    let (daemon, core) = daemon();
    let (say, said) = mpsc::channel();
    let (end, ends) = mpsc::channel::<()>();
    let over = Arc::new(AtomicBool::new(false));
    let is_over = Arc::clone(&over);
    let job = move |goes_on: &(dyn Fn() -> bool + Sync)| {
        say.send("started").unwrap();
        while goes_on() && !is_over.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        say.send("stopped").unwrap();
        ends.recv().unwrap();
    };
    daemon.runtime.block_on(async {
        let turn = TURNS.acquire().await.unwrap();
        let mut search = Box::pin(while_waited(&core, turn, LONG, job));
        let polled = std::future::poll_fn(|cx| std::task::Poll::Ready(search.as_mut().poll(cx)));
        assert!(polled.await.is_pending());
        let within = Duration::from_secs(5);
        assert_eq!(said.recv_timeout(within), Ok("started"));
        drop(search);
        let stopped = said.recv_timeout(within);
        let held = TURNS.available_permits() == 0;
        over.store(true, Ordering::Relaxed);
        end.send(()).unwrap();
        assert_eq!((stopped, held), (Ok("stopped"), true));
        assert!(tokio::time::timeout(within, TURNS.acquire()).await.is_ok());
    });
}

#[test]
fn a_search_is_told_to_stop_once_its_time_is_over() {
    static TURNS: Semaphore = Semaphore::const_new(1);
    let (daemon, core) = daemon();
    let went_on = |time| {
        let turn = TURNS.try_acquire().unwrap();
        let job = |goes_on: &(dyn Fn() -> bool + Sync)| goes_on();
        let search = while_waited(&core, turn, time, job);
        daemon.runtime.block_on(search).unwrap()
    };
    assert_eq!([LONG, Duration::ZERO].map(went_on), [true, false]);
}
