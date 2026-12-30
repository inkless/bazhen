use std::os::unix::fs::symlink;
use std::sync::mpsc;
use std::time::Duration;

use super::confirm::tests::Fixture;
use super::folder::tests::fill;
use super::toml::tests::KNOWN;
use super::*;
use crate::config::NamedPlugin;
use crate::testing::{TempDir, runtime};

impl Plugins {
    /// Whether they were asked to be read again since this was last asked.
    pub(crate) async fn were_asked_for(&self) -> bool {
        tokio::time::timeout(Duration::ZERO, self.again.notified())
            .await
            .is_ok()
    }
}

/// A home whose `plugins` holds a plugin for each of `names`.
fn home(name: &str, names: &[&str]) -> TempDir {
    let home = TempDir::new(name);
    for name in names {
        fill(&home.path().join(FOLDER).join(name));
    }
    home
}

fn found(home: &TempDir, named: &NamedPlugins) -> Found {
    decided(home, named, &[])
}

/// The same, where a device confirmed or stopped each of `kept`.
fn decided(home: &TempDir, named: &NamedPlugins, kept: &[(&str, bool)]) -> Found {
    let kept = kept.iter();
    Places {
        dir: &home.path().join(FOLDER),
        home: home.path(),
        named,
        parts: &KNOWN,
    }
    .find(
        &kept
            .map(|&(name, stopped)| (name.to_owned(), stopped))
            .collect(),
    )
}

fn unnamed(home: &TempDir) -> Found {
    found(home, &NamedPlugins::default())
}

/// `[plugins.p]`, kept in `folder`.
fn kept_in(folder: Option<&str>) -> NamedPlugins {
    let plugin = NamedPlugin {
        folder: folder.map(str::to_owned),
        pages: Vec::new(),
    };
    NamedPlugins {
        named: [("p".to_owned(), Ok(plugin))].into(),
        ..NamedPlugins::default()
    }
}

/// The names `found`, each with whether it can be used.
fn usable(found: &Found) -> Vec<(&str, bool)> {
    let plugins = found.plugins.iter();
    plugins
        .map(|(name, entry)| (name.as_str(), entry.read.is_ok()))
        .collect()
}

#[test]
fn with_no_folder_of_plugins_or_an_empty_one_there_are_none_and_nothing_is_wrong() {
    let home = TempDir::new("plugins-none");
    assert_eq!(unnamed(&home), Found::default());
    std::fs::create_dir(home.path().join(FOLDER)).unwrap();
    assert_eq!(unnamed(&home), Found::default());
}

#[test]
fn reads_each_folder_there_a_broken_one_beside_a_good_one_and_passes_over_files() {
    let home = home("plugins-each", &["good", "bad", ".hidden"]);
    let dir = home.path().join(FOLDER);
    std::fs::write(dir.join("bad/plugin.toml"), "api = \"0.1\"\n").unwrap();
    std::fs::write(dir.join("readme"), "").unwrap();
    symlink("/nowhere/at/all", dir.join("gone")).unwrap();
    let found = unnamed(&home);
    assert_eq!(
        usable(&found),
        [("bad", false), ("gone", false), ("good", true)]
    );
    assert_eq!((found.more, found.problems), (0, Vec::new()));
}

#[test]
fn counts_the_folders_whose_names_cant_be_used() {
    let longest = "x".repeat(32);
    let home = home(
        "plugins-names",
        &[&longest, &"x".repeat(33), "Upper", "a_b"],
    );
    let found = unnamed(&home);
    assert_eq!(usable(&found), [(longest.as_str(), true)]);
    assert_eq!(
        found.problems,
        [
            "3 of the folders in plugins/ can't be used for their names: a name is 1 to 32 of a-z, 0-9 and -"
        ]
    );
}

#[test]
fn reads_16_by_name_and_counts_those_after() {
    let names: Vec<_> = (0..17).map(|n| format!("p{n:02}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let sixteen = home("plugins-16", &names[..16]);
    let found = unnamed(&sixteen);
    assert_eq!((found.plugins.len(), found.more), (16, 0));
    let seventeen = home("plugins-17", &names);
    let found = unnamed(&seventeen);
    assert_eq!((found.plugins.len(), found.more), (16, 1));
    assert!(!found.plugins.contains_key("p16"));
}

#[test]
fn the_folder_config_toml_names_counts_over_the_one_among_the_plugins() {
    let home = home("plugins-named", &["p"]);
    fill(&home.path().join("work/mine"));
    let read = |named: &NamedPlugins| found(&home, named).plugins["p"].clone();
    let there = read(&kept_in(None));
    let elsewhere = read(&kept_in(Some("~/work/mine")));
    assert_eq!((there.beside, elsewhere.beside), (false, true));
    let folder = |entry: &Entry| entry.read.as_ref().unwrap().to_string();
    assert!(folder(&there).contains("/plugins/p"), "{there:?}");
    assert!(folder(&elsewhere).contains("/work/mine"), "{elsewhere:?}");
}

#[test]
fn an_entry_of_config_toml_that_cant_be_used_says_so_and_the_folder_isnt_read_in_its_place() {
    let home = home("plugins-entry", &["p"]);
    let wrong = NamedPlugins {
        named: [("p".to_owned(), Err("it is odd".to_owned()))].into(),
        problem: Some("so is this".to_owned()),
        ..NamedPlugins::default()
    };
    let read = found(&home, &wrong);
    assert_eq!(
        read.plugins["p"].read,
        Err("[plugins.p] in config.toml: it is odd".to_owned())
    );
    assert_eq!(read.problems, ["so is this"]);
    std::fs::remove_dir_all(home.path().join(FOLDER)).unwrap();
    assert_eq!(
        found(&home, &kept_in(None)).plugins["p"].read,
        Err("there is no plugins/p, and [plugins.p] in config.toml names no folder".to_owned())
    );
}

#[test]
fn a_programs_table_in_config_toml_is_one_line_said_once() {
    let home = home("plugins-programs", &[]);
    let named = NamedPlugins {
        has_programs: true,
        ..NamedPlugins::default()
    };
    let first = found(&home, &named);
    let says = "[programs] in config.toml: it does nothing now: plugins took its place, for alerts \
                and for labels on links. Delete these lines.";
    assert_eq!(first.news(&Found::default()), [(true, says.to_owned())]);
    assert_eq!(found(&home, &named).news(&first), []);
}

#[test]
fn says_only_what_is_new_since_the_reading_before() {
    let home = home("plugins-news", &["good", "bad"]);
    let bad = home.path().join(FOLDER).join("bad/plugin.toml");
    std::fs::write(&bad, "").unwrap();
    let first = unnamed(&home);
    let news = first.news(&Found::default());
    assert_eq!(news.len(), 2, "{news:?}");
    let said = "the plugin bad can't be used: plugin.toml: it has no api: write api = \"0.1\"";
    assert_eq!(news[0], (true, said.to_owned()));
    assert!(!news[1].0 && news[1].1.starts_with("the plugin good: \"T\", 2 files in "));
    assert_eq!(unnamed(&home).news(&first), []);
    std::fs::remove_dir_all(bad.parent().unwrap()).unwrap();
    let gone = (false, "the plugin bad is no longer read".to_owned());
    assert_eq!(unnamed(&home).news(&first), [gone]);
}

/// How long a test waits for what must come.
const SOON: Duration = Duration::from_secs(5);

#[test]
fn a_read_that_never_ends_holds_up_neither_a_reload_nor_the_stop() {
    let (began, begins) = mpsc::channel();
    let (_held, holds) = mpsc::channel::<()>();
    let holds = Mutex::new(holds);
    let read = move |_: &Decided| {
        began.send(()).unwrap();
        // Ends only with the test.
        let _ = holds.lock().unwrap().recv();
        Found::default()
    };
    let (plugins, stop) = (Arc::new(Plugins::default()), CancellationToken::new());
    let runtime = runtime();
    let following = runtime.spawn(follow(
        Arc::clone(&plugins),
        || Ok::<_, String>(Stored::default()),
        read,
        async |_| {},
        stop.clone(),
    ));
    runtime.block_on(async {
        // Without blocking, as what is confirmed is read first on this same runtime.
        let has_started = async {
            while begins.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(SOON, has_started).await.unwrap();
        plugins.read_again();
        stop.cancel();
        let ended = tokio::time::timeout(SOON, following).await;
        assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    });
}

#[test]
fn reads_again_when_asked_and_once_for_all_that_asked_meanwhile() {
    let (began, begins) = mpsc::channel();
    let (go, goes) = mpsc::channel::<()>();
    let goes = Mutex::new(goes);
    let read = move |_: &Decided| {
        began.send(()).unwrap();
        let _ = goes.lock().unwrap().recv();
        Found::default()
    };
    let (plugins, stop) = (Arc::new(Plugins::default()), CancellationToken::new());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .map(crate::testing::Runtime::from)
        .unwrap();
    let following = runtime.spawn(follow(
        Arc::clone(&plugins),
        || Ok::<_, String>(Stored::default()),
        read,
        async |_| {},
        stop.clone(),
    ));
    begins.recv_timeout(SOON).unwrap();
    plugins.read_again();
    plugins.read_again();
    go.send(()).unwrap();
    begins.recv_timeout(SOON).unwrap();
    go.send(()).unwrap();
    let third = begins.recv_timeout(Duration::from_millis(200));
    assert_eq!(third, Err(mpsc::RecvTimeoutError::Timeout));
    stop.cancel();
    runtime.block_on(following).unwrap();
}

#[test]
fn names_each_plugin_in_force_with_its_part_as_it_was_confirmed() {
    let names = [
        "altered", "both", "changed", "old", "stopped", "waiting", "without",
    ];
    let w = Fixture::new("plugins-with-part", &names);
    let alerts = "api = \"0.1\"\ntitle = \"T\"\n[alerts]\nrun = \"send.sh\"\n";
    let links = format!("{alerts}[links]\nrun = \"send.sh\"\n");
    let about = |name: &str, text: &str| {
        std::fs::write(w.folder(name).join("plugin.toml"), text).unwrap();
    };
    for name in names {
        about(name, &links);
    }
    about("without", alerts);
    for name in ["altered", "both", "changed", "stopped", "without"] {
        w.confirm_what_is_shown(name);
    }
    w.confirm_of_old_api("old");
    w.stop("stopped").unwrap();
    about("changed", &format!("{links}good = true\n"));
    w.sql(
        "UPDATE plugin_files SET is_program = 0
          WHERE confirmation_id = (SELECT id FROM plugin_confirmations WHERE name = 'altered')",
    );
    let read = || w.rt.block_on(w.plugins.with_part(&w.store, "links"));
    // Each with the keys of its `[links]`, and of no other part.
    let read_as = |parts: &[ConfirmedPart]| -> Vec<(String, Vec<String>)> {
        let keys = |part: &ConfirmedPart| part.table.keys().cloned().collect();
        let parts = parts.iter();
        parts
            .map(|part| (part.plugin.clone(), keys(part)))
            .collect()
    };
    let of = |name: &str, keys: &[&str]| {
        let keys = keys.iter().map(|&key| key.to_owned());
        (name.to_owned(), keys.collect::<Vec<_>>())
    };
    let first = read().unwrap();
    assert_eq!(
        read_as(&first),
        [of("both", &["run"]), of("changed", &["run"])]
    );
    w.confirm_what_is_shown("changed");
    let second = read().unwrap();
    assert_eq!(
        read_as(&second),
        [of("both", &["run"]), of("changed", &["good", "run"])]
    );
    let same = |at: usize| first[at].fingerprint == second[at].fingerprint;
    assert_eq!((same(0), same(1)), (true, false));
}
