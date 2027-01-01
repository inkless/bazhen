use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::time::{Duration, SystemTime};

use bazhen_daemon::layer::RouteCore;
use bazhen_daemon::testing::Daemon;

use super::asking::{asked, stands};
use super::*;
use crate::store::projects::ProjectChange;
use crate::testing::{acting, daemon, latest_event, system};

const STATUS: &str = "projects/website/status.html";

/// A daemon with the project `website`, whose folder is in the notebook, and the plugins `board` and
/// `status`, each of which has `[page]`.
struct Fixture {
    daemon: Daemon,
    routes: RouteCore,
    core: WorkCore,
    /// The id of `website`.
    website: String,
}

/// What a script printed that ended well.
fn printed(stdout: &str) -> Outcome {
    Outcome {
        exit_code: Some(0),
        problem: None,
        stdout: stdout.to_owned(),
        cut: false,
        is_text: true,
        stderr: String::new(),
    }
}

impl Fixture {
    fn new() -> Self {
        let daemon = daemon();
        let mut this = Self {
            routes: daemon.try_route_core("work").unwrap(),
            core: system(&daemon),
            daemon,
            website: String::new(),
        };
        this.website = this.create("website");
        fs::create_dir_all(this.path("projects/website")).unwrap();
        for name in ["board", "status"] {
            this.plugin(name, "echo '<p>new</p>'");
        }
        this
    }

    /// Makes the project `name`, and answers its id.
    fn create(&self, name: &str) -> String {
        self.change(ProjectChange::Create {
            name: name.to_owned(),
            folder: "/tmp".to_owned(),
            prefix: None,
            worktrees: false,
        })
    }

    /// Makes `change` to the projects, and answers the id of the one it is of.
    fn change(&self, change: ProjectChange) -> String {
        let (acting, key) = (
            acting(&self.daemon, None),
            format!("k-{}", latest_event(&self.daemon)),
        );
        let done = crate::store::projects::change(&acting, &key, &key, change);
        self.daemon.runtime.block_on(done).unwrap().project_id
    }

    /// The path of what is at `below` in the notebook.
    fn path(&self, below: &str) -> PathBuf {
        let config = self.daemon.config();
        config.parent().unwrap().join("notebook").join(below)
    }

    /// Has the plugin `name` run `script` for its page.
    fn plugin(&self, name: &str, script: &str) {
        let folder = self.daemon.config().join("plugins").join(name);
        fs::create_dir_all(&folder).unwrap();
        let about = "api = \"0.1\"\ntitle = \"T\"\n[page]\nrun = \"page.sh\"\n";
        fs::write(folder.join("plugin.toml"), about).unwrap();
        fs::write(folder.join("page.sh"), format!("#!/bin/sh\n{script}\n")).unwrap();
        let program = fs::Permissions::from_mode(0o755);
        fs::set_permissions(folder.join("page.sh"), program).unwrap();
    }

    /// Gives `plugins` those pages and confirms each.
    fn confirm(&self, plugins: &[(&str, &[&str])]) {
        self.daemon.give_pages(plugins);
        for (name, _) in plugins {
            self.daemon.try_decide(name, true).unwrap();
        }
    }

    /// Confirms `status` with its page at [`STATUS`], which isn't there, and drops the run that asks for.
    fn status(&self) -> Wanted {
        self.confirm(&[("status", &["website/status.html"])]);
        self.settle();
        let wanted = self.pages().pop().unwrap();
        self.end(&wanted, Ok(None));
        wanted
    }

    /// The runs of every page there is.
    fn pages(&self) -> Vec<Wanted> {
        let pages = self.daemon.runtime.block_on(made_now(&self.core)).unwrap();
        pages.into_iter().map(|page| page.wanted).collect()
    }

    /// What is asked for now: the pages of each plugin just confirmed that aren't there, then runs.
    fn settle(&self) -> Vec<String> {
        self.daemon.runtime.block_on(async {
            let mut runs = Vec::new();
            let next = async || {
                let next = self.core.next_asked();
                tokio::time::timeout(Duration::ZERO, next).await.ok()
            };
            while let Some(asked) = next().await {
                match asked {
                    Asked::Confirmed(name) => first(&self.core, &name).await,
                    Asked::Run(wanted) => runs.push(format!("{}: {}", wanted.plugin, wanted.of)),
                }
            }
            runs
        })
    }

    /// Has the run of `wanted` that was asked for end as it begins: by `answer`, or unsaid.
    fn end(&self, wanted: &Wanted, answer: Result<Option<String>, String>) {
        let never = async |_: &Outcome| Ok(true);
        let ran = self.core.run_asked(wanted, most(), async || answer, never);
        self.daemon.runtime.block_on(ran);
    }

    fn take(&self, wanted: &Wanted, ran: &Outcome) -> Result<bool, String> {
        self.daemon.runtime.block_on(take(&self.core, wanted, ran))
    }

    /// What asking for the page at `at` answers, by the button where it is `pressed`.
    fn ask(&self, at: &str, pressed: bool) -> Option<MadePage> {
        let asked = asked(&self.routes, at.into(), pressed);
        self.daemon.runtime.block_on(asked).unwrap()
    }

    fn stands(&self, at: &str) -> MadePage {
        let stands = stands(&self.routes, at.into());
        self.daemon.runtime.block_on(stands).unwrap()
    }

    /// The page at `at` in the notebook, if one is there.
    fn read(&self, at: &str) -> Option<String> {
        fs::read_to_string(self.path(at)).ok()
    }
}

#[test]
fn takes_ten_mebibytes_and_not_a_byte_more() {
    let f = Fixture::new();
    let wanted = f.status();
    let whole = "x".repeat(10 << 20);
    assert_eq!(f.take(&wanted, &printed(&whole)), Ok(true));
    assert_eq!(f.read(STATUS).unwrap().len(), whole.len());
    let why = Err("it printed more than 10 MiB, the most a page may have".to_owned());
    let cut = Outcome {
        cut: true,
        ..printed(&whole)
    };
    assert_eq!(f.take(&wanted, &cut), why);
    assert_eq!(f.read(STATUS).unwrap().len(), whole.len());
}

#[test]
fn an_empty_answer_leaves_the_page_from_before() {
    let f = Fixture::new();
    let wanted = f.status();
    assert_eq!(f.take(&wanted, &printed("<p>before</p>")), Ok(true));
    for empty in ["", " \n\t\n"] {
        let why = Err("it printed no page".to_owned());
        assert_eq!(f.take(&wanted, &printed(empty)), why);
    }
    assert_eq!(f.read(STATUS).as_deref(), Some("<p>before</p>"));
}

#[test]
fn what_isn_t_utf_8_leaves_the_page_from_before() {
    let f = Fixture::new();
    let wanted = f.status();
    fs::write(f.path(STATUS), "before").unwrap();
    let latin = Outcome {
        is_text: false,
        ..printed("<p>caf\u{fffd}</p>")
    };
    let why = Err("what it printed isn't UTF-8".to_owned());
    assert_eq!(f.take(&wanted, &latin), why);
    assert_eq!(f.read(STATUS).as_deref(), Some("before"));
}

/// Each happens after the script has ended and before its page is written.
#[test]
fn a_plugin_stopped_or_confirmed_with_other_pages_since_its_run_writes_nothing() {
    type Happens = (&'static str, fn(&Fixture));
    let cases: [Happens; 5] = [
        ("stopped", |f| f.daemon.try_decide("status", false).unwrap()),
        ("other pages", |f| {
            f.confirm(&[("status", &["website/other.html"])]);
        }),
        ("another script", |f| {
            f.plugin("status", "echo '<p>mended</p>'");
            f.confirm(&[("status", &["website/status.html"])]);
        }),
        ("another first", |f| {
            f.confirm(&[
                ("board", &["website/Status.html"]),
                ("status", &["website/status.html"]),
            ]);
        }),
        ("the project is gone", |f| {
            f.change(ProjectChange::Forget {
                project: f.website.clone(),
            });
        }),
    ];
    for (what, happens) in cases {
        let f = Fixture::new();
        let wanted = f.status();
        fs::write(f.path(STATUS), "before").unwrap();
        happens(&f);
        let begun = f.daemon.runtime.block_on(begin(&f.core, &wanted));
        assert_eq!(begun, Ok(None), "{what}");
        assert_eq!(
            f.take(&wanted, &printed("<p>late</p>")),
            Ok(false),
            "{what}"
        );
        assert_eq!(f.read(STATUS).as_deref(), Some("before"), "{what}");
    }
}

#[test]
fn a_page_that_leads_elsewhere_than_was_confirmed_is_made_once_that_is_confirmed() {
    type Happens = (&'static str, fn(&Fixture));
    let cases: [Happens; 2] = [
        ("website/tasks/WEB-1/status.html", |f| {
            f.create("website/tasks");
        }),
        ("website/status.html", |f| {
            f.change(ProjectChange::Forget {
                project: f.website.clone(),
            });
            f.create("Website");
        }),
    ];
    for (page, happens) in cases {
        let f = Fixture::new();
        f.confirm(&[("status", &[page])]);
        f.settle();
        let before = f.pages().pop().unwrap();
        f.end(&before, Ok(None));
        happens(&f);
        assert_eq!(f.pages(), [], "{page}");
        let begun = f.daemon.runtime.block_on(begin(&f.core, &before));
        let took = f.take(&before, &printed("<p>late</p>"));
        assert_eq!((begun, took), (Ok(None), Ok(false)), "{page}");
        assert_eq!(f.stands(&before.of), MadePage::default(), "{page}");
        f.confirm(&[("status", &[page])]);
        let after = f.pages().pop().unwrap();
        assert_ne!(after.of, before.of, "{page}");
        assert_eq!(f.settle(), [format!("status: {}", after.of)], "{page}");
    }
}

#[test]
fn two_devices_at_once_make_one_run() {
    let f = Fixture::new();
    f.status();
    fs::write(f.path(STATUS), "old").unwrap();
    let old = SystemTime::now() - Duration::from_hours(1);
    let file = fs::File::options().write(true).open(f.path(STATUS));
    file.unwrap().set_modified(old).unwrap();
    let both = [false, true].map(|pressed| f.ask(STATUS, pressed).unwrap().making);
    assert_eq!(
        (both, f.settle()),
        ([true; 2], vec![format!("status: {STATUS}")])
    );
}

#[test]
fn two_plugins_with_one_page_in_two_spellings_the_first_makes_it() {
    let f = Fixture::new();
    f.confirm(&[
        ("status", &["website/status.html", "website/mine.html"]),
        ("board", &["Website/STATUS.html", "website/status.html"]),
    ]);
    let upper = "projects/website/STATUS.html";
    let mine = "projects/website/mine.html";
    let of: Vec<_> = f
        .pages()
        .into_iter()
        .map(|page| (page.plugin, page.of))
        .collect();
    let page = |plugin: &str, of: &str| (plugin.to_owned(), of.to_owned());
    assert_eq!(of, [page("board", upper), page("status", mine)]);
    // Only the spelling that is written is a page.
    assert_eq!(f.stands(upper).plugin.as_deref(), Some("board"));
    assert_eq!(f.stands(STATUS), MadePage::default());
    assert_eq!(f.ask(STATUS, true), None);
}

#[test]
fn confirming_asks_for_each_page_that_isn_t_there_and_that_no_other_plugin_makes() {
    let f = Fixture::new();
    fs::write(f.path("projects/website/there.html"), "mine").unwrap();
    f.confirm(&[("board", &["website/shared.html"])]);
    let board = f.settle();
    f.confirm(&[
        ("board", &["website/shared.html"]),
        (
            "status",
            &[
                "website/there.html",
                "website/shared.html",
                "website/one.html",
                "website/two.html",
            ],
        ),
    ]);
    let run = |plugin: &str, page: &str| format!("{plugin}: projects/website/{page}.html");
    assert_eq!(board, [run("board", "shared")]);
    assert_eq!(f.settle(), [run("status", "one"), run("status", "two")]);
}

/// Confirming asks for a page only for there to be one: a file that comes before it is written stays,
/// unless a new page was asked for since.
#[test]
fn a_first_page_replaces_no_file_that_came_meanwhile() {
    for (pressed, begins, left) in [(false, false, "mine"), (true, true, "<p>page</p>")] {
        let f = Fixture::new();
        f.confirm(&[("status", &["website/status.html"])]);
        f.settle();
        let wanted = f.pages().pop().unwrap();
        let begun = || f.daemon.runtime.block_on(begin(&f.core, &wanted)).unwrap();
        assert!(begun().is_some());
        fs::write(f.path(STATUS), "mine").unwrap();
        if pressed {
            assert!(f.ask(STATUS, true).unwrap().making);
        }
        assert_eq!(begun().is_some(), begins);
        assert_eq!(f.take(&wanted, &printed("<p>page</p>")), Ok(pressed));
        assert_eq!(f.read(STATUS).as_deref(), Some(left));
    }
}

#[test]
fn a_file_that_can_t_be_read_isn_t_replaced_by_a_first_page_which_says_so() {
    let f = Fixture::new();
    fs::write(f.path(STATUS), "mine").unwrap();
    let mode = |mode| fs::set_permissions(f.path(STATUS), fs::Permissions::from_mode(mode));
    mode(0o200).unwrap();
    f.confirm(&[("status", &["website/status.html"])]);
    assert_eq!(f.settle(), [format!("status: {STATUS}")]);
    let wanted = f.pages().pop().unwrap();
    let why = f.daemon.runtime.block_on(begin(&f.core, &wanted));
    let why = why.unwrap_err();
    let is = format!("\"{STATUS}\" is there and can't be read: ");
    assert!(why.starts_with(&is), "{why}");
    assert!(f.take(&wanted, &printed("<p>page</p>")).is_err());
    f.end(&wanted, Err(why));
    assert!(!f.ask(STATUS, false).unwrap().making);
    mode(0o600).unwrap();
    assert_eq!(f.read(STATUS).as_deref(), Some("mine"));
}

#[test]
fn a_page_whose_way_can_t_be_used_since_it_was_confirmed_is_asked_for_and_says_why() {
    let f = Fixture::new();
    f.confirm(&[("status", &["website/status.html"])]);
    fs::rename(f.path("projects/website"), f.path("projects/moved")).unwrap();
    symlink(f.path("projects/moved"), f.path("projects/website")).unwrap();
    assert_eq!(f.settle(), [format!("status: {STATUS}")]);
    let wanted = f.pages().pop().unwrap();
    let why = f.daemon.runtime.block_on(begin(&f.core, &wanted));
    let is = format!("a part of the path of \"{STATUS}\" is a link or a file: name another");
    assert_eq!(why, Err(is));
}

#[test]
fn confirming_a_plugin_that_makes_no_page_starts_nothing() {
    let f = Fixture::new();
    f.status();
    let folder = f.daemon.config().join("plugins/alerts");
    fs::create_dir_all(&folder).unwrap();
    let about = "api = \"0.1\"\ntitle = \"T\"\n[alerts]\nrun = \"page.sh\"\n";
    fs::write(folder.join("plugin.toml"), about).unwrap();
    let script = f.daemon.config().join("plugins/status/page.sh");
    fs::copy(script, folder.join("page.sh")).unwrap();
    // The page of `status` isn't there either, and stays unasked for.
    f.daemon.try_decide("alerts", true).unwrap();
    assert_eq!(f.settle(), Vec::<String>::new());
}

#[test]
fn after_a_start_it_says_that_none_was_tried_also_of_a_page_that_isn_t_there() {
    let f = Fixture::new();
    f.confirm(&[("status", &["website/status.html"])]);
    let none = MadePage {
        plugin: Some("status".to_owned()),
        made_at: None,
        making: false,
        last_run: Some(MadePageRun {
            how: MadePageRunEnd::NoneSinceStart,
            at: None,
            why: None,
        }),
    };
    assert_eq!(f.stands(STATUS), none);
    fs::write(f.path(STATUS), "before").unwrap();
    let there = f.stands(STATUS);
    assert!(there.made_at.is_some());
    assert_eq!(
        MadePage {
            made_at: None,
            ..there
        },
        none
    );
}

#[test]
fn a_page_whose_folder_isn_t_there_fails_and_only_the_button_asks_again() {
    let f = Fixture::new();
    let wanted = f.status();
    fs::rename(f.path("projects/website"), f.path("projects/moved")).unwrap();
    let begun = f.daemon.runtime.block_on(begin(&f.core, &wanted));
    let why = "the notebook has no folder \"projects/website\": make it first";
    assert_eq!(begun, Err(why.to_owned()));
    f.ask(STATUS, true);
    f.settle();
    f.end(&wanted, begun);
    let failed = f.stands(STATUS).last_run.unwrap();
    assert_eq!(
        (failed.how, failed.why.as_deref(), failed.at.is_some()),
        (MadePageRunEnd::Failed, Some(why), true)
    );
    let opened = f.ask(STATUS, false).unwrap().making;
    let pressed = f.ask(STATUS, true).unwrap().making;
    assert_eq!((opened, pressed), (false, true));
}

#[test]
fn a_script_is_given_its_project_and_the_whole_path_of_its_page() {
    let f = Fixture::new();
    let wanted = f.status();
    // Behind a link, as a Mac's temporary folder is: the path is the one that is written to.
    let notebook = f.daemon.config().with_file_name("notebook");
    let kept = notebook.with_file_name("kept");
    fs::rename(&notebook, &kept).unwrap();
    symlink(&kept, &notebook).unwrap();
    let begun = f.daemon.runtime.block_on(begin(&f.core, &wanted));
    let given = begun.unwrap().unwrap();
    let whole = fs::canonicalize(&kept).unwrap().join(STATUS);
    let expected = serde_json::json!({ "project": "website", "page": whole });
    assert!(
        given.ends_with('\n') && given.lines().count() == 1,
        "{given}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&given).unwrap(),
        expected
    );
}

#[test]
fn a_changed_page_that_isn_t_confirmed_isn_t_made() {
    let f = Fixture::new();
    f.status();
    f.daemon.give_pages(&[("status", &["website/other.html"])]);
    let other = f.ask("projects/website/other.html", true);
    let plugin = f.stands(STATUS).plugin;
    assert_eq!((other, plugin.as_deref()), (None, Some("status")));
}

/// Does the work beside `f`'s daemon, until `is_done` says so, by a clock that runs, as its own doesn't.
fn works_until(f: &Fixture, is_done: impl AsyncFn() -> bool) {
    let (stop, tracker) = (CancellationToken::new(), TaskTracker::new());
    let running = bazhen_daemon::testing::try_runtime().unwrap();
    running.block_on(async {
        start(f.core.clone(), stop.clone(), &tracker);
        tracker.close();
        let done = async {
            while !is_done().await {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let in_time = tokio::time::timeout(Duration::from_secs(20), done).await;
        stop.cancel();
        tracker.wait().await;
        in_time.unwrap();
    });
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_failure_a_hang_and_a_stop_each_leave_the_page_from_before() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = Fixture::new();
    let page = |script: &str| {
        f.plugin("status", script);
        let about = f.daemon.config().join("plugins/status/plugin.toml");
        let limited = fs::read_to_string(&about).unwrap() + "time_limit_seconds = 1\n";
        fs::write(about, limited).unwrap();
        f.confirm(&[("status", &["website/status.html"])]);
    };
    let settled = async || {
        let page = stands(&f.routes, STATUS.into()).await.unwrap();
        !page.making && page.last_run.is_some_and(|run| run.at.is_some())
    };
    page("echo '<p>one</p>'");
    works_until(&f, settled);
    assert_eq!(f.stands(STATUS).last_run.unwrap().how, MadePageRunEnd::Made);
    assert_eq!(f.read(STATUS).as_deref(), Some("<p>one</p>\n"));
    for (script, why) in [
        (
            "echo '<p>half'; echo why >&2; exit 3",
            "it exited with 3\nwhy",
        ),
        ("echo '<p>half'; sleep 60", "it didn't end within 1 seconds"),
    ] {
        page(script);
        f.ask(STATUS, true).unwrap();
        works_until(&f, settled);
        let said = f.stands(STATUS).last_run.unwrap().why.unwrap();
        assert!(said.contains(why), "{said}");
        assert_eq!(f.read(STATUS).as_deref(), Some("<p>one</p>\n"), "{script}");
    }
    let begun = f.path("begun");
    page(&format!(
        "touch '{}'; echo '<p>half'; sleep 60",
        begun.display()
    ));
    f.ask(STATUS, true).unwrap();
    works_until(&f, async || begun.exists());
    assert_eq!(f.read(STATUS).as_deref(), Some("<p>one</p>\n"));
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_page_that_hangs_holds_up_no_other_plugin_s() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = Fixture::new();
    f.plugin("board", "sleep 60");
    let about = f.daemon.config().join("plugins/board/plugin.toml");
    let limited = fs::read_to_string(&about).unwrap() + "time_limit_seconds = 6\n";
    fs::write(about, limited).unwrap();
    f.confirm(&[
        ("board", &["website/board.html"]),
        ("status", &["website/status.html"]),
    ]);
    let made = f.path(STATUS);
    works_until(&f, async || made.exists());
    assert!(f.stands("projects/website/board.html").making);
}

#[test]
#[ignore = "signals processes; runs in make test-real ARGS=rust"]
fn a_script_prints_ten_mebibytes_and_not_a_byte_more() {
    bazhen_test_signal::require_sandbox().unwrap();
    let f = Fixture::new();
    let most = 10 << 20;
    let prints = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' x");
    f.plugin("board", &prints(most));
    f.plugin("status", &prints(most + 1));
    f.confirm(&[
        ("board", &["website/board.html"]),
        ("status", &["website/status.html"]),
    ]);
    let board = "projects/website/board.html";
    let ended = async |at: &str| {
        let page = stands(&f.routes, at.into()).await.unwrap();
        page.last_run.is_some_and(|run| run.at.is_some())
    };
    works_until(&f, async || ended(board).await && ended(STATUS).await);
    assert_eq!(f.read(board).map(|page| page.len()), Some(most));
    let why = "it printed more than 10 MiB, the most a page may have";
    let said = f.stands(STATUS).last_run.unwrap().why.unwrap();
    assert!(said.starts_with(why), "{said}");
    assert_eq!(f.read(STATUS), None);
}
