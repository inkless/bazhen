use std::fs;

use bazhen_protocol::views::PluginRow;

use super::super::confirm::tests::Fixture;
use super::super::folder::tests::{also_links, fill};
use super::super::{Decided, Found};
use super::*;
use crate::in_force::InForce;

fn stand(state: PluginState, names: &[&str]) -> Vec<(String, PluginState)> {
    names
        .iter()
        .map(|name| ((*name).to_owned(), state))
        .collect()
}

/// How `row` stands, whether what was confirmed of it still runs, and why it can't be confirmed.
fn how(row: &PluginRow) -> (PluginState, bool, Option<&str>) {
    let runs = row.confirmation.is_some() && row.wont_run.is_none();
    (row.state, runs, row.problem.as_deref())
}

#[test]
fn sixteen_that_wait_are_listed_and_each_that_was_confirmed_or_stopped_beside_them() {
    let waiting: Vec<_> = (0..17).map(|n| format!("p{n:02}")).collect();
    let mut names: Vec<_> = waiting.iter().map(String::as_str).collect();
    names.extend(["y", "z"]);
    let w = Fixture::new("plugins-listed", &names);
    for name in ["y", "z"] {
        w.confirm_what_is_shown(name);
    }
    w.stop("y").unwrap();
    w.read();
    let mut listed = stand(PluginState::Waiting, &names[..16]);
    listed.extend(stand(PluginState::Stopped, &["y"]));
    listed.extend(stand(PluginState::Confirmed, &["z"]));
    assert_eq!((w.states(), w.view().fields.more), (listed, 1));
}

#[test]
fn a_row_says_what_a_plugin_is_and_what_runs_of_it() {
    let w = Fixture::new("plugin-row", &["p"]);
    w.read();
    let waiting = w.row("p");
    assert_eq!(how(&waiting), (PluginState::Waiting, false, None));
    assert_eq!(waiting.title.as_deref(), Some("T"));
    assert_eq!(waiting.folder.as_deref(), w.folder("p").to_str());
    let parts = |row: &PluginRow| -> Vec<(String, String, u32)> {
        let parts = row.parts.iter();
        parts
            .map(|part| (part.name.clone(), part.run.clone(), part.time_limit_seconds))
            .collect()
    };
    let shown = [("alerts".to_owned(), "send.sh".to_owned(), 10)];
    assert_eq!(parts(&waiting), shown);
    w.confirm_what_is_shown("p");
    let limited =
        "api = \"0.1\"\ntitle = \"New\"\n[alerts]\nrun = \"send.sh\"\ntime_limit_seconds = 5\n";
    fs::write(w.folder("p").join("plugin.toml"), limited).unwrap();
    w.read();
    let changed = w.row("p");
    assert_eq!(how(&changed), (PluginState::Changed, true, None));
    assert_eq!(parts(&changed), shown, "what runs, not what waits");
    assert_eq!(changed.confirmation.unwrap().device_name, "Phone");
}

/// Something that happens to a confirmed plugin's folder, and how the plugin then stands.
type Happens = (
    &'static str,
    fn(&Fixture),
    PluginState,
    Option<&'static str>,
);

#[test]
fn what_was_confirmed_goes_on_whatever_becomes_of_the_folder() {
    let cases: [Happens; 5] = [
        (
            "deleted",
            |w| fs::remove_dir_all(w.folder("p")).unwrap(),
            PluginState::Missing,
            Some("there is no plugins/p"),
        ),
        (
            "renamed",
            |w| fs::rename(w.folder("p"), w.folder("q")).unwrap(),
            PluginState::Missing,
            Some("there is no plugins/p"),
        ),
        (
            "half merged",
            |w| fs::write(w.folder("p").join("plugin.toml"), "<<<<<<< HEAD\n").unwrap(),
            PluginState::Unusable,
            Some("plugin.toml: line 1 isn't TOML: "),
        ),
        (
            "changed by a pull",
            |w| fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap(),
            PluginState::Changed,
            None,
        ),
        (
            "with other pages",
            |w| w.name_p(None, &["a/b.html"]),
            PluginState::Changed,
            None,
        ),
    ];
    for (what, happens, state, problem) in cases {
        let w = Fixture::new("plugin-way-back", &["good", "p"]);
        also_links(&w.folder("p"));
        w.confirm_what_is_shown("good");
        w.confirm_what_is_shown("p");
        let confirmed = w.plugins.held(&w.store, "p").unwrap().unwrap().confirmed;
        happens(&w);
        w.read();
        let row = w.row("p");
        assert_eq!((row.state, how(&row).1), (state, true), "{what}: {row:?}");
        match problem {
            Some(says) => assert!(
                row.problem.as_ref().unwrap().starts_with(says),
                "{what}: {row:?}"
            ),
            None => assert_eq!(row.problem, None, "{what}"),
        }
        let held = w.plugins.held(&w.store, "p").unwrap().unwrap();
        assert_eq!(held.confirmed, confirmed, "{what}");
        assert_eq!(
            how(&w.row("good")),
            (PluginState::Confirmed, true, None),
            "{what}"
        );
        assert_eq!(w.told(), [""; 0], "{what}");
    }
}

#[test]
fn one_whose_folder_config_toml_no_longer_names_goes_on_until_it_is_stopped() {
    let w = Fixture::new("plugin-unnamed", &[]);
    fill(&w.home.join("elsewhere"));
    w.name_p(Some("~/elsewhere"), &[]);
    w.confirm_what_is_shown("p");
    w.plugins.world.live.replace(InForce::default());
    w.read();
    let row = w.row("p");
    let why = "there is no plugins/p";
    assert_eq!(how(&row), (PluginState::Missing, true, Some(why)));
    w.stop("p").unwrap();
    w.read();
    assert_eq!(w.states(), []);
}

#[test]
fn a_renamed_folder_is_a_new_plugin_that_waits() {
    let w = Fixture::new("plugin-renamed", &["p"]);
    w.confirm_what_is_shown("p");
    fs::rename(w.folder("p"), w.folder("q")).unwrap();
    w.read();
    let stands = [("p", PluginState::Missing), ("q", PluginState::Waiting)];
    assert_eq!(
        w.states(),
        stands.map(|(name, state)| (name.to_owned(), state))
    );
}

#[test]
fn a_folder_put_back_as_it_was_confirmed_leaves_nothing_to_confirm() {
    let w = Fixture::new("plugin-put-back", &["p"]);
    w.confirm_what_is_shown("p");
    let send = w.folder("p").join("send.sh");
    let before = fs::read(&send).unwrap();
    fs::write(&send, "#!/bin/sh\ntrue\n").unwrap();
    w.read();
    let changed = w.row("p").state;
    fs::write(&send, before).unwrap();
    w.read();
    assert_eq!(
        (changed, w.row("p").state),
        (PluginState::Changed, PluginState::Confirmed)
    );
}

#[test]
fn a_stopped_plugin_stays_stopped_at_each_reading_and_goes_with_its_folder() {
    let w = Fixture::new("plugin-stopped", &["p"]);
    w.confirm_what_is_shown("p");
    w.stop("p").unwrap();
    for _ in 0..2 {
        w.read();
        assert_eq!(how(&w.row("p")), (PluginState::Stopped, false, None));
    }
    fs::remove_dir_all(w.folder("p")).unwrap();
    w.read();
    assert_eq!(w.states(), []);
    assert_eq!(w.view().lists.changes.len(), 2);
}

#[test]
fn before_the_first_reading_each_is_listed_as_it_was_left() {
    let w = Fixture::new("plugins-unread", &["p", "q", "r"]);
    w.confirm_what_is_shown("p");
    w.confirm_what_is_shown("q");
    w.stop("q").unwrap();
    let stands = [("p", PluginState::Confirmed), ("q", PluginState::Stopped)];
    assert_eq!(
        w.states(),
        stands.map(|(name, state)| (name.to_owned(), state))
    );
}

#[test]
fn one_changed_in_the_database_doesnt_run_until_it_is_confirmed_again() {
    let w = Fixture::new("plugin-altered", &["good", "p"]);
    w.confirm_what_is_shown("good");
    w.confirm_what_is_shown("p");
    w.sql(
        "UPDATE plugin_files SET text = '#!/bin/planted' WHERE path = 'send.sh'
           AND confirmation_id = (SELECT id FROM plugin_confirmations WHERE name = 'p')",
    );
    w.read();
    let row = w.row("p");
    let why = "Bazhen's record of what you confirmed was changed. Read it and confirm it again";
    assert_eq!(
        (row.wont_run.as_deref(), row.parts),
        (Some(why), Vec::new())
    );
    assert_eq!(how(&w.row("good")), (PluginState::Confirmed, true, None));
    let offer = w.offer("p").unwrap();
    assert_eq!((offer.confirmed, offer.altered), (None, true));
    w.confirm_what_is_shown("p");
    w.read();
    assert_eq!(how(&w.row("p")), (PluginState::Confirmed, true, None));
}

#[test]
fn one_for_another_api_doesnt_run_and_a_notice_says_why_once_for_each_confirmation() {
    let w = Fixture::new("plugin-old-api", &["good", "old"]);
    w.confirm_what_is_shown("good");
    let old = w.confirm_of_old_api("old");
    w.read();
    w.read();
    let why = "its plugin.toml is for api 0.0 and this Bazhen takes 0.1: see bazhen docs plugins";
    let told = format!("The plugin old no longer runs: {why}");
    assert_eq!(w.told(), [told.as_str()]);
    let row = w.row("old");
    assert_eq!(
        (row.state, row.wont_run.as_deref()),
        (PluginState::Changed, Some(why))
    );
    assert_eq!(how(&w.row("good")), (PluginState::Confirmed, true, None));
    w.stop("old").unwrap();
    w.confirm_whole(&old);
    w.read();
    assert_eq!(w.told(), [told.as_str(), told.as_str()]);
}

#[test]
fn what_a_folders_names_and_reasons_hold_is_made_to_show() {
    let w = Fixture::new("plugin-printable", &["p"]);
    fs::write(
        w.folder("p").join("plugin.toml"),
        format!("api = \"0.1\"\ntitle = \"T\"\n{} = 1\n", "k".repeat(900)),
    )
    .unwrap();
    w.read();
    let problem = w.row("p").problem.unwrap();
    assert!(
        problem.chars().count() <= 500 && problem.ends_with('…'),
        "{problem}"
    );
}

#[test]
fn a_notice_that_one_no_longer_runs_isnt_opened_once_another_was_confirmed() {
    let w = Fixture::new("plugin-old-api-late", &["p"]);
    w.confirm_of_old_api("p");
    let read = w.plugins.stored(&w.store).unwrap();
    w.confirm_what_is_shown("p");
    w.keep(read.held);
    assert_eq!(w.told(), [""; 0]);
}

#[test]
fn a_folder_that_never_answers_holds_up_no_notice_that_one_no_longer_runs() {
    let w = Fixture::new("plugin-old-api-hangs", &["old"]);
    w.confirm_of_old_api("old");
    let (_held, holds) = std::sync::mpsc::channel::<()>();
    let holds = std::sync::Mutex::new(holds);
    // Ends only with the test.
    let find = move |_: &Plugins, _: &Decided| {
        let _ = holds.lock().unwrap().recv();
        Found::default()
    };
    assert!(w.follows_until(find, || !w.told().is_empty()));
    let row = w.row("old");
    assert!(row.wont_run.is_some(), "{row:?}");
}

#[test]
fn a_later_row_names_each_that_runs_before_it_and_can_want_the_same() {
    let names = ["a", "b", "c", "d", "e", "f", "g"];
    let w = Fixture::new("plugins-behind", &names);
    let links = |name: &str, wants: &str| {
        let about = format!(
            "api = \"0.1\"\ntitle = \"T\"\n[links]\nrun = \"send.sh\"\nwants = \"{wants}\"\n"
        );
        fs::write(w.folder(name).join("plugin.toml"), about).unwrap();
    };
    for name in names {
        links(name, if name == "b" { "other" } else { "same" });
    }
    let confirmed = ["a", "b", "c", "d", "e", "g"];
    for name in confirmed {
        w.confirm_what_is_shown(name);
    }
    // One that is stopped, one changed in the database, and one that only its folder has otherwise.
    w.stop("c").unwrap();
    w.sql(
        "UPDATE plugin_files SET text = '#!/bin/planted' WHERE path = 'send.sh'
           AND confirmation_id = (SELECT id FROM plugin_confirmations WHERE name = 'd')",
    );
    links("a", "since");
    w.read();
    let behind = |name| -> Vec<String> {
        let parts = w.row(name).parts.into_iter();
        parts.flat_map(|part| part.behind).collect()
    };
    assert_eq!(behind("g"), ["a", "e"]);
    assert_eq!(behind("e"), ["a"]);
    // The first, one that wants another, one stopped, one that doesn't run, and one that waits.
    for name in ["a", "b", "c", "d", "f"] {
        assert_eq!(behind(name), [""; 0], "{name}");
    }
}

#[test]
fn each_page_that_another_makes_is_said_with_the_first_by_name_that_does() {
    let names = ["a", "b", "c", "d"];
    let w = Fixture::new("plugins-share-a-page", &names);
    for name in names {
        also_links(&w.folder(name));
    }
    w.name_each(&[
        ("a", None, &["x/one.html", "x/two.html"]),
        ("b", None, &["x/TWO.html", "x/four.html"]),
        ("c", None, &["x/three.html"]),
        (
            "d",
            None,
            &["x/three.html", "x/four.html", "x/Two.html", "x/five.html"],
        ),
    ]);
    for name in ["a", "b", "d"] {
        w.confirm_what_is_shown(name);
    }
    let others = |name| {
        let made = w.row(name).made_by_others.into_iter();
        let made = made.map(|made| format!("{} by {}", made.page, made.plugin));
        made.collect::<Vec<_>>()
    };
    let at_once = ["a", "b", "d"].map(others);
    // What c is given waits, so it makes none yet.
    let of_d = ["x/four.html by b", "x/Two.html by a"];
    assert_eq!(at_once[0], Vec::<String>::new());
    assert_eq!(at_once[1..], [vec!["x/TWO.html by a"], of_d.to_vec()]);
    w.stop("a").unwrap();
    w.read();
    assert_eq!(
        names.map(others)[3],
        ["x/four.html by b", "x/Two.html by b"]
    );
    let mut parts = w.row("d").parts.into_iter();
    let links = parts.find(|part| part.name == "links").unwrap();
    assert_eq!(links.behind, Vec::<String>::new());
}

#[test]
fn one_with_thousands_of_pages_can_t_be_confirmed_and_the_others_still_show() {
    let w = Fixture::new("plugin-many-pages", &["p", "q"]);
    also_links(&w.folder("p"));
    let pages: Vec<_> = (0..5000).map(|n| format!("x/{n}.html")).collect();
    let pages: Vec<_> = pages.iter().map(String::as_str).collect();
    w.name_p(None, &pages);
    w.read();
    let (many, other) = (w.row("p"), w.row("q"));
    let why = "config.toml gives it 5000 pages, and a plugin makes at most 16";
    assert_eq!(
        (how(&many), many.pages.len(), how(&other)),
        (
            (PluginState::Unusable, false, Some(why)),
            0,
            (PluginState::Waiting, false, None)
        )
    );
    assert!(serde_json::to_string(&many).unwrap().len() < 1000);
}

#[test]
fn a_later_plugin_with_alerts_names_the_first_that_sends_them() {
    let names = ["pager", "phone"];
    let w = Fixture::new("plugins-both-alert", &names);
    for name in names {
        w.confirm_what_is_shown(name);
    }
    let behind = |name| w.row(name).parts[0].behind.clone();
    let both = names.map(behind);
    w.stop("pager").unwrap();
    assert_eq!(both, [vec![], vec!["pager".to_owned()]]);
    assert_eq!(behind("phone"), [""; 0]);
}

#[test]
fn a_row_names_what_runs_and_never_what_the_folder_holds_since() {
    let w = Fixture::new("plugin-row-in-force", &["p"]);
    w.confirm_what_is_shown("p");
    let about = "api = \"0.1\"\ntitle = \"Never confirmed\"\n[links]\nrun = \"send.sh\"\n";
    fs::write(w.folder("p").join("plugin.toml"), about).unwrap();
    fs::rename(w.folder("p"), w.home.join("led")).unwrap();
    w.name_p(Some("~/led"), &["never/confirmed.html"]);
    w.read();
    let shown = |row: PluginRow| (row.title, row.folder, row.leads_to, row.pages);
    let at = |path: std::path::PathBuf| path.to_str().map(str::to_owned);
    let runs = (Some("T".to_owned()), at(w.folder("p")), None, Vec::new());
    assert_eq!(shown(w.row("p")), runs);
    w.stop("p").unwrap();
    w.read();
    let now = (
        Some("Never confirmed".to_owned()),
        at(w.home.join("led")),
        None,
        vec!["never/confirmed.html".to_owned()],
    );
    assert_eq!(shown(w.row("p")), now, "nothing is in force any more");
}

#[test]
fn a_stopped_plugin_whose_folder_has_a_mistake_is_stopped_and_says_the_mistake() {
    let w = Fixture::new("plugin-stopped-broken", &["p"]);
    w.confirm_what_is_shown("p");
    w.stop("p").unwrap();
    fs::remove_file(w.folder("p").join("plugin.toml")).unwrap();
    w.read();
    let why = Some("it has no plugin.toml");
    assert_eq!(how(&w.row("p")), (PluginState::Stopped, false, why));
}

#[test]
fn what_was_just_confirmed_is_listed_with_its_parts_before_any_reading() {
    let w = Fixture::new("plugin-row-at-once", &["p"]);
    w.confirm_what_is_shown("p");
    let row = w.row("p");
    let parts: Vec<_> = row.parts.iter().map(|part| part.name.as_str()).collect();
    assert_eq!((row.title.as_deref(), parts), (Some("T"), vec!["alerts"]));
}

#[test]
fn one_that_is_confirmed_or_stopped_has_the_plugins_read_again() {
    let names: Vec<_> = (0..17).map(|n| format!("p{n:02}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let w = Fixture::new("plugins-read-again", &names);
    let find = |plugins: &Plugins, decided: &Decided| plugins.find(decided);
    let more = |w: &Fixture| w.view().fields.more;
    assert!(w.follows_until(find, || more(&w) == 1));
    let asked = || w.rt.block_on(w.plugins.were_asked_for());
    w.confirm_what_is_shown("p00");
    assert!(asked(), "confirmed");
    assert!(w.follows_until(find, || more(&w) == 0));
    w.stop("p00").unwrap();
    assert!(asked(), "stopped");
}
