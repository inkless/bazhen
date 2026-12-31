use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use super::super::confirm::tests::Fixture;
use super::*;

/// The most a run of these tests keeps of what it prints.
const KEPT: usize = 4096;

/// A limit that a script of these tests never comes near, however busy the computer is.
const AMPLE: u32 = 60;

/// Makes the plugin `name` run `send` for `[alerts]` and `links` for `[links]`, and confirms it.
fn confirmed(w: &Fixture, name: &str, send: &str, links: &str) {
    confirmed_within(w, name, send, links, AMPLE);
}

/// The same, with `send` for at most `limit` seconds.
fn confirmed_within(w: &Fixture, name: &str, send: &str, links: &str, limit: u32) {
    let part = |part: &str, run: &str, limit: u32| {
        format!("[{part}]\nrun = \"{run}\"\ntime_limit_seconds = {limit}\n")
    };
    let about = format!(
        "api = \"0.1\"\ntitle = \"T\"\n{}{}",
        part("alerts", "send.sh", limit),
        part("links", "links.sh", AMPLE)
    );
    fs::write(w.folder(name).join("plugin.toml"), about).unwrap();
    for (file, text) in [("send.sh", send), ("links.sh", links)] {
        let file = w.folder(name).join(file);
        fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    w.confirm_what_is_shown(name);
}

async fn run(
    w: &Fixture,
    name: &str,
    part: &'static str,
    words: &str,
) -> Result<Outcome, PluginError> {
    let turn = w.plugins.next_turn(name, part).await;
    w.plugins
        .run_in_turn(&w.store, name, part, words.as_bytes(), KEPT, turn)
        .await
}

/// How `part` of `name` last ended: "never", "well", or why it failed.
fn last(w: &Fixture, name: &str, part: &str) -> String {
    let parts = w.row(name).parts;
    let row = parts.into_iter().find(|row| row.name == part).unwrap();
    row.last_run.map_or_else(
        || "never".to_owned(),
        |run| run.problem.unwrap_or_else(|| "well".to_owned()),
    )
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_part_runs_from_its_closed_copy_with_its_words_in_the_root_folder_and_with_the_daemons_socket()
{
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-runs", &["p"]);
    let send = "read -r word\necho \"$word $PWD $BAZHEN_SOCKET\"\ncat \"${0%/*}/words\"\n\
                touch \"${0%/*}/left\" 2>/dev/null || echo closed";
    fs::write(w.folder("p").join("words"), "beside\n").unwrap();
    confirmed(&w, "p", send, "true");
    let ended = w.rt.block_on(run(&w, "p", "alerts", "hello\n")).unwrap();
    assert_eq!(ended.stdout, "hello / /run/this.sock\nbeside\nclosed\n");
    assert_eq!(
        (ended.exit_code, last(&w, "p", "alerts")),
        (Some(0), "well".to_owned())
    );
    assert_eq!(last(&w, "p", "links"), "never");
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn one_that_fails_says_what_it_said_and_a_good_one_beside_it_goes_on() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-fails", &["bad", "good"]);
    // The script itself holds no such character, or it couldn't be confirmed.
    let send = "printf 'no \\033[31manswer\\n' >&2\nexit 3";
    confirmed(&w, "bad", send, "true");
    confirmed(&w, "good", "echo fine", "true");
    let bad = w.rt.block_on(run(&w, "bad", "alerts", "")).unwrap();
    let good = w.rt.block_on(run(&w, "good", "alerts", "")).unwrap();
    assert_eq!((bad.exit_code, good.stdout.as_str()), (Some(3), "fine\n"));
    assert_eq!(
        last(&w, "bad", "alerts"),
        "it exited with 3\nno  [31manswer"
    );
    assert_eq!(last(&w, "good", "alerts"), "well");
}

#[test]
fn one_run_in_a_turn_got_before_shows_in_settings_how_it_ended() {
    let w = Fixture::new("plugin-in-turn", &["p"]);
    confirmed(&w, "p", "true", "true");
    // Other than it was confirmed, so that it fails before a process starts.
    w.sql("UPDATE plugin_files SET is_program = 0");
    let ran = w.rt.block_on(async {
        let turn = w.plugins.next_turn("p", "alerts").await;
        w.plugins
            .run_in_turn(&w.store, "p", "alerts", b"", KEPT, turn)
            .await
    });
    let why = ran.unwrap_err().to_string();
    assert_eq!(
        (last(&w, "p", "alerts"), last(&w, "p", "links")),
        (why, "never".to_owned())
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn one_that_hangs_is_ended_at_its_limit_and_holds_up_no_other_and_no_other_part() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-hangs", &["bad", "good"]);
    // Long enough that the two beside it end first on a busy computer too.
    confirmed_within(&w, "bad", "sleep 60", "echo links", 5);
    confirmed(&w, "good", "echo fine", "true");
    w.rt.block_on(async {
        let mut hangs = std::pin::pin!(run(&w, "bad", "alerts", ""));
        let beside = async {
            let links = run(&w, "bad", "links", "").await.unwrap().stdout;
            let good = run(&w, "good", "alerts", "").await.unwrap().stdout;
            (links, good)
        };
        let beside = tokio::select! {
            biased;
            ended = &mut hangs => panic!("the one that hangs ended first: {ended:?}"),
            beside = beside => beside,
        };
        assert_eq!(beside, ("links\n".to_owned(), "fine\n".to_owned()));
        let why = "it didn't end within 5 seconds";
        assert_eq!(hangs.await.unwrap().problem.as_deref(), Some(why));
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn one_part_runs_once_at_a_time() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-turns", &["p"]);
    let send = format!(
        "mkdir '{0}' || exit 9\nsleep 0.3\nrmdir '{0}'",
        w.home.join("running").display()
    );
    confirmed(&w, "p", &send, "true");
    let codes = w.rt.block_on(async {
        let (one, two) = tokio::join!(run(&w, "p", "alerts", ""), run(&w, "p", "alerts", ""));
        [one, two].map(|ran| ran.unwrap().exit_code)
    });
    assert_eq!(codes, [Some(0), Some(0)]);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_stop_lets_a_run_under_way_end_and_starts_no_other() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-stop-running", &["p"]);
    let began = w.home.join("began");
    confirmed(
        &w,
        "p",
        &format!("touch '{}'\nsleep 0.5\necho ended", began.display()),
        "true",
    );
    let under_way = w.rt.block_on(async {
        let (ran, ()) = tokio::join!(run(&w, "p", "alerts", ""), async {
            while !began.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            w.stop_now("p").await.unwrap();
        });
        ran.unwrap().stdout
    });
    assert_eq!(under_way, "ended\n");
    let after = w.rt.block_on(run(&w, "p", "alerts", ""));
    assert!(
        matches!(after, Err(PluginError::NotConfirmed(_))),
        "{after:?}"
    );
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_run_keeps_no_more_of_what_it_prints_than_it_is_asked_to() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-kept", &["p"]);
    confirmed(&w, "p", "echo 12345678", "true");
    let ran = w.rt.block_on(async {
        let turn = w.plugins.next_turn("p", "alerts").await;
        let ran = w.plugins.run_in_turn(&w.store, "p", "alerts", b"", 4, turn);
        ran.await
    });
    assert_eq!(ran.unwrap().stdout, "1234");
}

#[test]
fn one_that_isnt_confirmed_was_altered_or_has_no_such_part_starts_nothing() {
    let w = Fixture::new("plugin-starts-nothing", &["p"]);
    let ask = |part| {
        w.rt.block_on(run(&w, "p", part, ""))
            .map(|_| "ran")
            .map_err(|err| err.to_string())
    };
    assert_eq!(ask("alerts"), Err("no plugin p is confirmed".to_owned()));
    w.confirm_what_is_shown("p");
    assert_eq!(ask("links"), Err("the plugin p has no [links]".to_owned()));
    w.read();
    assert_eq!(last(&w, "p", "alerts"), "never");
    w.sql("UPDATE plugin_files SET is_program = 0");
    let why = "the plugin p doesn't run: Bazhen's record of what you confirmed was changed. \
               Read it and confirm it again";
    assert_eq!(ask("alerts"), Err(why.to_owned()));
    // The parts of what was confirmed can't be told from it any more.
    let known = w.plugins.known();
    let run = &known.runs[&("p".to_owned(), "alerts")];
    assert_eq!(run.problem.as_deref(), Some(why));
}

#[test]
fn one_confirmed_anew_before_a_run_starts_runs_as_it_is_confirmed_now() {
    let w = Fixture::new("plugin-run-anew", &["p"]);
    w.confirm_what_is_shown("p");
    let begun = RefCell::new(Vec::new());
    let folder = w.rt.block_on(
        w.plugins
            .with_what_is_in_force(&w.store, "p", async |held| {
                let confirmed = Arc::new(held.confirmed);
                begun.borrow_mut().push(confirmed.fingerprint.clone());
                if begun.borrow().len() == 1 {
                    fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap();
                    w.confirm_now("p").await;
                }
                w.plugins.ready(&w.store, confirmed).await
            }),
    );
    let begun = begun.into_inner();
    let now = w.plugins.held(&w.store, "p").unwrap().unwrap().confirmed;
    let copy = w.home.join("copies").join(&now.fingerprint);
    assert_eq!(folder.map_err(|err| err.to_string()), Ok(copy));
    assert_eq!((begun.len(), &begun[1]), (2, &now.fingerprint));
}

#[test]
fn the_open_views_are_built_again_after_each_reading_and_each_run() {
    let w = Fixture::new("plugin-nudges", &["p"]);
    let nudged = || w.plugins.world.nudge.was_nudged();
    w.confirm_what_is_shown("p");
    let stored = w.plugins.stored(&w.store).unwrap();
    let mut seen = vec![("nothing was read", nudged())];
    w.keep(stored.held);
    seen.push(("what is confirmed", nudged()));
    w.plugins.keep_found(w.plugins.find(&stored.decided));
    seen.push(("the folders", nudged()));
    w.offer("p").unwrap();
    seen.push(("the same folder", nudged()));
    fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap();
    w.offer("p").unwrap();
    seen.push(("a changed folder", nudged()));
    w.sql("UPDATE plugin_files SET is_program = 0");
    w.rt.block_on(run(&w, "p", "alerts", "")).unwrap_err();
    seen.push(("a run", nudged()));
    let builds = |what| !matches!(what, "nothing was read" | "the same folder");
    for (what, nudged) in seen {
        assert_eq!(nudged, builds(what), "{what}");
    }
}

/// What `[links]` of the confirmed plugin `p` is to make.
fn asked_of_p(w: &Fixture, of: &str) -> Wanted {
    let parts = w.rt.block_on(w.plugins.with_part(&w.store, "links"));
    let part = parts.unwrap().into_iter().find(|part| part.plugin == "p");
    let wanted = Wanted {
        plugin: "p".to_owned(),
        fingerprint: part.unwrap().fingerprint,
        part: "links",
        of: of.to_owned(),
    };
    w.plugins.ask(&wanted, |_| true);
    wanted
}

/// How the last run of `wanted` failed, if one ended and it did.
fn failed(w: &Fixture, wanted: &Wanted) -> Option<String> {
    w.plugins.stands(wanted).last?.run.problem
}

#[test]
fn one_asked_for_that_can_t_begin_runs_nothing_and_says_why() {
    let w = Fixture::new("plugin-asked-refused", &["p"]);
    confirmed(&w, "p", "true", "touch \"$HOME\"");
    let (gone, unwanted) = (asked_of_p(&w, "gone"), asked_of_p(&w, "unwanted"));
    w.rt.block_on(async {
        let never = async |_: &Outcome| panic!("nothing ran");
        let plugins = &w.plugins;
        let begin = async || Ok(None);
        plugins
            .run_asked(&w.store, &unwanted, KEPT, begin, never)
            .await;
    });
    let unsaid = (last(&w, "p", "links"), failed(&w, &unwanted));
    w.rt.block_on(async {
        let never = async |_: &Outcome| panic!("nothing ran");
        let begin = async || Err("there is no folder x".to_owned());
        w.plugins
            .run_asked(&w.store, &gone, KEPT, begin, never)
            .await;
    });
    assert_eq!(unsaid, ("never".to_owned(), None));
    assert_eq!(failed(&w, &gone).as_deref(), Some("there is no folder x"));
    assert_eq!(last(&w, "p", "links"), "gone: there is no folder x");
    let under_way = [&gone, &unwanted].map(|wanted| w.plugins.stands(wanted).is_under_way);
    assert_eq!(under_way, [false, false]);
}

/// The first is stopped, and the second mended, while its run is under way, and the third between that
/// and the start of its script.
#[test]
fn a_run_of_what_is_no_longer_confirmed_ends_unsaid() {
    let w = Fixture::new("plugin-asked-outrun", &["p"]);
    let said = |page: &Wanted| {
        w.read();
        (failed(&w, page), last(&w, "p", "links"))
    };
    let failed_as = |happens: &dyn Fn()| {
        confirmed(&w, "p", "true", "true");
        let page = asked_of_p(&w, "page");
        happens();
        let begin = async || Err("it exited with 1".to_owned());
        let never = async |_: &Outcome| panic!("nothing ran");
        let ran = w.plugins.run_asked(&w.store, &page, KEPT, begin, never);
        w.rt.block_on(ran);
        said(&page)
    };
    let unsaid = || (None, "never".to_owned());
    assert_eq!(failed_as(&|| w.stop("p").unwrap()), unsaid(), "stopped");
    let mended = failed_as(&|| confirmed(&w, "p", "true", "echo mended"));
    assert_eq!(mended, unsaid(), "mended");
    confirmed(&w, "p", "true", "true");
    let page = asked_of_p(&w, "page");
    let begin = async || {
        w.stop_now("p").await.unwrap();
        Ok(Some(String::new()))
    };
    let never = async |_: &Outcome| panic!("nothing ran");
    let ran = w.plugins.run_asked(&w.store, &page, KEPT, begin, never);
    w.rt.block_on(ran);
    assert_eq!(said(&page), unsaid(), "stopped before it starts");
    assert!(!w.plugins.stands(&page).is_under_way);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn what_takes_an_asked_run_s_words_sees_if_they_were_cut_and_can_say_it_failed() {
    bazhen_test_signal::require_sandbox().unwrap();
    let w = Fixture::new("plugin-asked-taken", &["p"]);
    confirmed(
        &w,
        "p",
        "true",
        "read -r word; printf %s \"$word\"; echo why >&2",
    );
    let taken = |of: &str, kept: usize, answer: Result<bool, String>| {
        let wanted = asked_of_p(&w, of);
        let seen = RefCell::new(None);
        w.rt.block_on(async {
            let begin = async || Ok(Some("wordé\n".to_owned()));
            let take = async |ran: &Outcome| {
                *seen.borrow_mut() = Some((ran.stdout.clone(), ran.cut, ran.is_text));
                answer
            };
            let plugins = &w.plugins;
            plugins
                .run_asked(&w.store, &wanted, kept, begin, take)
                .await;
        });
        (seen.into_inner().unwrap(), failed(&w, &wanted))
    };
    assert_eq!(
        [
            taken("whole", 6, Ok(true)),
            taken("cut", 4, Ok(true)),
            taken("cut in a letter", 5, Ok(true)),
            taken("refused", 6, Err("it printed nothing".to_owned())),
        ],
        [
            (("wordé".to_owned(), false, true), None),
            (("word".to_owned(), true, true), None),
            (("word\u{fffd}".to_owned(), true, false), None),
            (
                ("wordé".to_owned(), false, true),
                Some("it printed nothing\nwhy".to_owned())
            ),
        ]
    );
}
