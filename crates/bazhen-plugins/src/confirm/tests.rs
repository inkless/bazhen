use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use bazhen_protocol::views::{PluginChanged, PluginRow, PluginState, PluginsView};
use bazhen_store::{NewDevice, Segment, Store};
use tokio_util::sync::CancellationToken;

use super::super::folder::tests::{also_links, fill};
use super::super::toml::tests::KNOWN;
use super::super::{Asked, Decided, FOLDER, Found, Placing, World, fingerprint, follow};
use super::*;
use crate::config::{NamedPlugin, NamedPlugins};
use crate::in_force::{InForce, Live};
use crate::own_copy::clear;
use crate::testing::{TempDir, runtime};

/// A daemon's plugins over a store of their own, with a phone paired.
pub(crate) struct Fixture {
    pub(crate) plugins: Arc<Plugins>,
    pub(crate) store: Writer,
    pub(crate) rt: crate::testing::Runtime,
    phone: DeviceId,
    /// The home, which on a Mac is behind a link that would count as where a plugin leads.
    pub(crate) home: PathBuf,
    _dir: TempDir,
}

/// `TempDir` can't remove what is in a folder that is closed.
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = clear(&self.home);
    }
}

impl Fixture {
    /// One whose folder of plugins has each of `names`, each a plugin with `[alerts]`.
    pub(crate) fn new(test: &str, names: &[&str]) -> Self {
        let dir = TempDir::new(test);
        let home = dir.path().canonicalize().unwrap();
        let path = home.join("a.db");
        let layer = Segment {
            name: "links",
            owns: &[],
            adopts: &[],
            migrations: &[],
            events: &[],
            attention: &[],
        };
        let opened = Store::open_layered(&path, &[layer]).unwrap();
        let (store, _thread) = crate::writer::start(opened, &path).unwrap();
        let rt = runtime();
        let device = NewDevice {
            name: "Phone".to_owned(),
            public_key: crate::testing::a_key(),
            origin: "https://h".to_owned(),
        };
        let paired = rt.block_on(store.run(move |store| store.pair_device(&device)));
        let phone = paired.unwrap().unwrap().device_id;
        let plugins = Plugins::new(World {
            dir: home.join(FOLDER),
            home: home.clone(),
            live: Live::default(),
            parts: KNOWN.to_vec(),
            placing: Some(Placing {
                store: store.clone(),
                owners: [("links", store.owner("links").unwrap())].into(),
                served: home.clone(),
            }),
            folder: home.join("copies"),
            uid: rustix::process::getuid().as_raw(),
            env: [("PATH".into(), "/usr/bin:/bin".into())].into(),
            socket: "/run/this.sock".to_owned(),
            nudge: crate::nudge::Nudge::default(),
        });
        let made = Self {
            plugins: Arc::new(plugins),
            store,
            rt,
            phone,
            home,
            _dir: dir,
        };
        for name in names {
            fill(&made.folder(name));
        }
        made
    }

    /// Has `config.toml` say `[plugins.p]` with `folder` and `pages`.
    pub(crate) fn name_p(&self, folder: Option<&str>, pages: &[&str]) {
        self.name_each(&[("p", folder, pages)]);
    }

    /// Has `config.toml` say `[plugins.<name>]` for each, with its folder and its pages.
    pub(crate) fn name_each(&self, plugins: &[(&str, Option<&str>, &[&str])]) {
        let named = plugins.iter().map(|(name, folder, pages)| {
            let plugin = NamedPlugin {
                folder: folder.map(str::to_owned),
                pages: pages.iter().map(|&page| page.to_owned()).collect(),
            };
            ((*name).to_owned(), Ok(plugin))
        });
        self.plugins.world.live.replace(InForce {
            plugins: NamedPlugins {
                named: named.collect(),
                ..NamedPlugins::default()
            },
            ..InForce::default()
        });
    }

    pub(crate) fn folder(&self, name: &str) -> PathBuf {
        self.home.join(FOLDER).join(name)
    }

    pub(crate) fn offer(&self, name: &str) -> Result<PluginOffer, PluginError> {
        self.rt
            .block_on(self.plugins.offer(&self.store, name.to_owned()))
    }

    fn confirm(&self, name: &str, fingerprint: &str) -> Result<(), PluginError> {
        self.rt.block_on(self.plugins.confirm(
            &self.store,
            name.to_owned(),
            fingerprint.to_owned(),
            self.phone.clone(),
        ))
    }

    pub(crate) fn confirm_what_is_shown(&self, name: &str) {
        self.confirm(name, &self.offer(name).unwrap().fingerprint)
            .unwrap();
    }

    /// The same, within a future.
    pub(crate) async fn confirm_now(&self, name: &str) {
        let offer = self.plugins.offer(&self.store, name.to_owned()).await;
        let (shown, phone) = (offer.unwrap().fingerprint, self.phone.clone());
        let confirmed = self
            .plugins
            .confirm(&self.store, name.to_owned(), shown, phone);
        confirmed.await.unwrap();
    }

    pub(crate) fn stop(&self, name: &str) -> Result<(), PluginError> {
        self.rt.block_on(self.stop_now(name))
    }

    pub(crate) async fn stop_now(&self, name: &str) -> Result<(), PluginError> {
        let phone = self.phone.clone();
        self.plugins.stop(&self.store, name.to_owned(), phone).await
    }

    /// The plugin `name` as its folder has it, with nothing of it kept.
    pub(crate) fn offer_whole(&self, name: &str) -> WholePlugin {
        self.plugins.now(&self.store, name).unwrap().0.whole
    }

    /// Records `confirmed` as it is, whether or not this Bazhen takes it.
    pub(crate) fn confirm_whole(&self, confirmed: &ConfirmedPlugin) {
        let (confirmed, phone) = (confirmed.clone(), self.phone.clone());
        let done = self
            .store
            .run(move |store| store.confirm_plugin(&confirmed, &phone));
        self.rt.block_on(done).unwrap().unwrap();
    }

    /// Reads every plugin, as a start and a Reload do, and tells of those that no longer run.
    pub(crate) fn read(&self) {
        let stored = self.plugins.stored(&self.store).unwrap();
        self.keep(stored.held);
        self.plugins.keep_found(self.plugins.find(&stored.decided));
    }

    /// Keeps what a reading had of what is confirmed, and tells of what no longer runs.
    pub(crate) fn keep(&self, held: Vec<Held>) {
        let unfit = self.plugins.keep_held(held);
        self.rt.block_on(Plugins::tell(&self.store, unfit));
    }

    /// Confirms `name` as one is that was confirmed before an update raised the number.
    pub(crate) fn confirm_of_old_api(&self, name: &str) -> ConfirmedPlugin {
        let mut plugin = self.offer_whole(name);
        let about = plugin.files.get_mut("plugin.toml").unwrap();
        about.text = about.text.replace("0.1", "0.0");
        let old = ConfirmedPlugin {
            fingerprint: fingerprint(&plugin),
            plugin,
        };
        self.confirm_whole(&old);
        old
    }

    /// Follows the plugins as a daemon does, their folders read by `find`, until `done` holds or
    /// five seconds have gone; whether it held.
    pub(crate) fn follows_until(
        &self,
        find: impl Fn(&Plugins, &Decided) -> Found + Send + Sync + 'static,
        done: impl Fn() -> bool,
    ) -> bool {
        let (looks, finds) = (Arc::clone(&self.plugins), Arc::clone(&self.plugins));
        let (reads, tells) = (self.store.clone(), self.store.clone());
        let following = follow(
            Arc::clone(&self.plugins),
            move || looks.stored(&reads),
            move |decided| find(&finds, decided),
            async move |unfit| Plugins::tell(&tells, unfit).await,
            CancellationToken::new(),
        );
        self.rt.block_on(async {
            tokio::select! {
                () = following => false,
                () = tokio::time::sleep(Duration::from_secs(5)) => false,
                () = async {
                    while !done() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                } => true,
            }
        })
    }

    pub(crate) fn sql(&self, sql: &'static str) {
        let ran = self
            .store
            .run(move |store| store.write(|w| w.connection().execute_batch(sql)));
        self.rt.block_on(ran).unwrap().unwrap();
    }

    pub(crate) fn view(&self) -> PluginsView {
        let reader = self.store.reader().unwrap();
        crate::view(reader.reads(), &self.plugins).unwrap()
    }

    pub(crate) fn row(&self, name: &str) -> PluginRow {
        let rows = self.view().lists.plugins;
        rows.into_iter().find(|row| row.id == name).unwrap()
    }

    /// Each plugin that is listed, and how it stands.
    pub(crate) fn states(&self) -> Vec<(String, PluginState)> {
        let rows = self.view().lists.plugins.into_iter();
        rows.map(|row| (row.id, row.state)).collect()
    }

    /// What the notices say of plugins that don't run any more, oldest first.
    pub(crate) fn told(&self) -> Vec<String> {
        let reader = self.store.reader().unwrap();
        let events = reader.reads().events(0, 500).unwrap().into_iter();
        events
            .filter(|event| event.kind == "notice.opened")
            .filter_map(|event| {
                let notice: serde_json::Value = serde_json::from_str(&event.payload).unwrap();
                let says = notice["summary"].as_str().unwrap().to_owned();
                (notice["kind"] == "plugin_failed").then_some(says)
            })
            .collect()
    }
}

fn mark(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

const SEND: &str = "#!/bin/sh\n";

#[test]
fn an_offer_shows_every_file_and_once_confirmed_what_runs_beside_what_is_there_now() {
    let w = Fixture::new("plugin-offer", &["p"]);
    let first = w.offer("p").unwrap();
    let files = |contents: &PluginContents| -> Vec<(String, String, bool)> {
        let files = contents.files.iter();
        files
            .map(|file| (file.path.clone(), file.text.clone(), file.is_program))
            .collect()
    };
    let about = first.now.files[0].text.clone();
    let holds = |send: &str| {
        [
            ("plugin.toml".to_owned(), about.clone(), false),
            ("send.sh".to_owned(), send.to_owned(), true),
        ]
    };
    assert_eq!(files(&first.now), holds(SEND));
    assert_eq!(
        (first.title.as_str(), &first.confirmed, first.altered),
        ("T", &None, false)
    );
    assert_eq!(first.now.folder, w.folder("p").to_str().unwrap());
    let part = PluginPart {
        name: "alerts".to_owned(),
        run: "send.sh".to_owned(),
        time_limit_seconds: 10,
    };
    assert_eq!(first.now.parts, std::slice::from_ref(&part));

    w.confirm("p", &first.fingerprint).unwrap();
    fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap();
    let second = w.offer("p").unwrap();
    let confirmed = second.confirmed.unwrap();
    assert_eq!(files(&confirmed), holds(SEND));
    assert_eq!(confirmed.parts, [part]);
    assert_eq!(files(&second.now), holds("#!/bin/sh\ntrue\n"));
    assert_ne!(second.fingerprint, first.fingerprint);
}

#[test]
fn an_offer_names_eight_of_what_is_left_out_and_counts_the_rest() {
    let w = Fixture::new("plugin-offer-left-out", &["p"]);
    for n in 0..11 {
        fs::write(w.folder("p").join(format!(".{n:02}")), "").unwrap();
    }
    let offer = w.offer("p").unwrap();
    let names: Vec<_> = (0..8).map(|n| format!(".{n:02}")).collect();
    assert_eq!((offer.passed_over, offer.passed_over_more), (names, 3));
}

/// The pages that count of the confirmed plugin `p`.
fn pages_in_force(w: &Fixture) -> Vec<String> {
    let parts = w.rt.block_on(w.plugins.with_part(&w.store, "links"));
    let mut parts = parts.unwrap().into_iter();
    parts.next().map_or_else(Vec::new, |part| {
        let pages = part.pages.into_iter();
        pages.map(|page| page.page).collect()
    })
}

#[test]
fn a_changed_page_counts_once_confirmed() {
    let w = Fixture::new("plugin-pages-in-force", &["p"]);
    also_links(&w.folder("p"));
    w.name_p(None, &["a.html"]);
    w.confirm_what_is_shown("p");
    w.name_p(None, &["b.html"]);
    w.read();
    let changed = pages_in_force(&w);
    w.confirm_what_is_shown("p");
    assert_eq!([changed, pages_in_force(&w)], [["a.html"], ["b.html"]]);
}

#[test]
fn one_kept_without_where_its_pages_lead_is_confirmed_again_and_the_others_run_on() {
    let w = Fixture::new("plugin-pages-unplaced", &["p", "q"]);
    also_links(&w.folder("p"));
    also_links(&w.folder("q"));
    w.name_p(None, &["a.html"]);
    for name in ["p", "q"] {
        w.confirm_what_is_shown(name);
    }
    w.sql("UPDATE plugin_confirmations SET pages = '[\"a.html\"]' WHERE name = 'p'");
    w.read();
    let runs = || {
        let parts = w.rt.block_on(w.plugins.with_part(&w.store, "links"));
        let names = parts.unwrap().into_iter().map(|part| part.plugin);
        names.collect::<Vec<_>>()
    };
    let before = (runs(), w.row("p").wont_run.is_some());
    w.confirm_what_is_shown("p");
    assert_eq!(before, (vec!["q".to_owned()], true));
    assert_eq!(runs(), ["p", "q"]);
}

#[test]
fn what_is_confirmed_says_where_each_page_leads() {
    let w = Fixture::new("plugin-pages-shown", &["p"]);
    also_links(&w.folder("p"));
    w.name_p(None, &["a.html"]);
    w.confirm_what_is_shown("p");
    let offer = w.offer("p").unwrap();
    let shown = ["a.html, which leads to a.html"];
    assert_eq!(
        [offer.now, offer.confirmed.unwrap()].map(|plugin| plugin.pages),
        [shown; 2]
    );
}

#[test]
fn a_confirming_is_told_to_who_makes_what_plugins_make_and_a_refused_one_isn_t() {
    let w = Fixture::new("plugin-confirming-told", &["p", "q"]);
    let refused = w.confirm("q", "another");
    w.confirm_what_is_shown("p");
    w.confirm_what_is_shown("p");
    let told = w.rt.block_on(async {
        let next = async || {
            let next = w.plugins.next_asked();
            tokio::time::timeout(Duration::ZERO, next).await.ok()
        };
        (next().await, next().await)
    });
    assert!(refused.is_err());
    assert_eq!(told, (Some(Asked::Confirmed("p".to_owned())), None));
}

/// What changes of the plugin, what the view calls that, and how.
type Change = (&'static str, PluginChanged, fn(&Fixture));

#[test]
fn what_changed_since_it_was_shown_is_refused_until_it_is_shown_again() {
    let changes: [Change; 5] = [
        ("a text", PluginChanged::Files, |w| {
            fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap();
        }),
        ("a mark", PluginChanged::Files, |w| {
            mark(&w.folder("p").join("words"), 0o755);
        }),
        ("the folder", PluginChanged::Folder, |w| {
            w.name_p(Some("~/elsewhere"), &[]);
        }),
        ("where it leads", PluginChanged::LeadsTo, |w| {
            let (at, to) = (w.folder("p"), w.home.join("led"));
            fs::rename(&at, &to).unwrap();
            symlink(to, at).unwrap();
        }),
        ("its pages", PluginChanged::Pages, |w| {
            w.name_p(None, &["a/b.html"]);
        }),
    ];
    for (what, is, change) in changes {
        let w = Fixture::new("plugin-changed", &["p"]);
        fs::write(w.folder("p").join("words"), "").unwrap();
        fill(&w.home.join("elsewhere"));
        for folder in [w.folder("p"), w.home.join("elsewhere")] {
            also_links(&folder);
        }
        fs::write(w.home.join("elsewhere/words"), "").unwrap();
        w.confirm_what_is_shown("p");
        w.read();
        let shown = w.offer("p").unwrap().fingerprint;
        assert_eq!(w.row("p").state, PluginState::Confirmed, "{what}");
        change(&w);
        let refused = w.confirm("p", &shown);
        assert!(
            matches!(refused, Err(PluginError::Changed(_))),
            "{what}: {refused:?}"
        );
        // What Confirm read is in the view at once.
        let row = w.row("p");
        assert_eq!(
            (row.state, row.changed),
            (PluginState::Changed, vec![is]),
            "{what}"
        );
        w.confirm_what_is_shown("p");
        w.read();
        assert_eq!(w.row("p").state, PluginState::Confirmed, "{what}");
    }
}

#[test]
fn a_name_with_no_plugin_is_unknown_and_a_broken_one_says_why_it_cant_be_confirmed() {
    let w = Fixture::new("plugin-unknown", &["p"]);
    for name in ["q", "..", "p/../p", "P", ""] {
        let unknown = w.offer(name);
        assert!(
            matches!(unknown, Err(PluginError::Unknown(_))),
            "{name}: {unknown:?}"
        );
    }
    // One that the list has too, with the same reason.
    symlink("nowhere", w.folder("led")).unwrap();
    w.read();
    let why = w.row("led").problem.unwrap();
    assert_eq!(
        w.offer("led").unwrap_err().to_string(),
        format!("led can't be confirmed: {why}")
    );
    fs::write(w.folder("p").join("plugin.toml"), "<<<<<<< HEAD\n").unwrap();
    let broken = [w.offer("p").map(drop), w.confirm("p", &"0".repeat(64))];
    for refused in broken {
        let why = refused.unwrap_err().to_string();
        assert!(
            why.starts_with("p can't be confirmed: plugin.toml: line 1 isn't TOML"),
            "{why}"
        );
    }
}

#[test]
fn a_stop_or_a_change_that_comes_while_the_copy_is_made_ready_holds() {
    let w = Fixture::new("plugin-stop-late", &["p"]);
    w.confirm_what_is_shown("p");
    let read = || Arc::new(w.plugins.held(&w.store, "p").unwrap().unwrap().confirmed);
    let ready = |confirmed| w.rt.block_on(w.plugins.ready(&w.store, confirmed));
    let first = read();
    assert_eq!(
        ready(Arc::clone(&first)).unwrap(),
        w.home.join("copies").join(&first.fingerprint)
    );
    fs::write(w.folder("p").join("send.sh"), "#!/bin/sh\ntrue\n").unwrap();
    w.confirm_what_is_shown("p");
    let changed = ready(first);
    assert!(
        matches!(changed, Err(PluginError::Changed(_))),
        "{changed:?}"
    );
    let second = read();
    w.stop("p").unwrap();
    let stopped = ready(second);
    assert!(
        matches!(stopped, Err(PluginError::NotConfirmed(_))),
        "{stopped:?}"
    );
}

#[test]
fn plugins_show_their_names_but_never_the_environment() {
    let world = World {
        env: [("TZ".into(), "s3cret".into())].into(),
        ..World::default()
    };
    let shown = format!("{:?}", Plugins::new(world));
    assert!(
        shown.contains("Plugins") && !shown.contains("s3cret"),
        "{shown}"
    );
}
