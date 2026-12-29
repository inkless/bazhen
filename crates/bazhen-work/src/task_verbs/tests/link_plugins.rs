//! The plugins that say how links stand: which of them reads which link and when, and what one that
//! fails, hangs or goes leaves to the others and to the human's script.

use std::sync::Mutex;
use std::time::Duration;

use bazhen_daemon::layer::{HookError, Printed, WorkCore};
use bazhen_protocol::ids::LinkId;
use bazhen_protocol::tasks::Link;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::link::says;
use super::*;
use crate::link_script::{LinksPlugin, Script, keep_asking};
use crate::plugin_parts::Links;
use crate::store::task_reads::LINK;
use crate::store::task_verbs::link_task;
use crate::testing::system;

/// What a run of a plugin comes to.
#[derive(Clone)]
enum Does {
    /// It prints this, and ends well.
    Prints(String),
    /// It fails with nothing printed.
    Fails,
    /// It never ends.
    Hangs,
    /// It prints this once it is let.
    Waits(String),
    /// It is no longer confirmed.
    IsGone,
}

fn nothing() -> Does {
    Does::Prints(String::new())
}

/// A plugin that reads the links that fit `pattern` every `minutes`.
#[derive(Clone)]
struct Plugin {
    name: &'static str,
    fingerprint: &'static str,
    minutes: u32,
    pattern: &'static str,
    does: Does,
}

impl Plugin {
    fn read(&self) -> LinksPlugin {
        let table = format!(
            "every_minutes = {}\npatterns = [\"{}\"]",
            self.minutes, self.pattern
        );
        LinksPlugin {
            name: self.name.to_owned(),
            fingerprint: self.fingerprint.to_owned(),
            links: Links::of(&table.parse().unwrap()).unwrap(),
        }
    }
}

fn plugin(name: &'static str, minutes: u32, pattern: &'static str, does: Does) -> Plugin {
    Plugin {
        name,
        fingerprint: "1",
        minutes,
        pattern,
        does,
    }
}

/// The plugins confirmed now, beside a script that prints nothing, and what each was given, when.
struct Stub {
    /// None while it isn't known which are.
    plugins: Mutex<Option<Vec<Plugin>>>,
    given: Mutex<Vec<(Instant, String, Vec<String>)>>,
    let_go: Notify,
}

impl Stub {
    fn new(plugins: &[Plugin]) -> Self {
        Self {
            plugins: Mutex::new(Some(plugins.to_vec())),
            given: Mutex::default(),
            let_go: Notify::new(),
        }
    }

    fn confirm(&self, plugins: &[Plugin]) {
        *self.plugins.lock().unwrap() = Some(plugins.to_vec());
    }

    fn gives(&self, who: &str, words: &str) {
        let address = |line: &str| {
            let link: Link = serde_json::from_str(line).unwrap();
            link.address.trim_start_matches("https://").to_owned()
        };
        let addresses = words.lines().map(address).collect();
        let run = (Instant::now(), who.to_owned(), addresses);
        self.given.lock().unwrap().push(run);
    }

    /// The seconds after the first run at which `who` was given links, and which.
    fn given(&self, who: &str) -> Vec<(u64, Vec<String>)> {
        let given = self.given.lock().unwrap();
        let began = given.first().map(|(at, ..)| *at);
        let runs = given.iter().filter(|(_, name, _)| name == who);
        runs.map(|(at, _, links)| (at.duration_since(began.unwrap()).as_secs(), links.clone()))
            .collect()
    }

    fn times(&self, who: &str) -> Vec<u64> {
        self.given(who).into_iter().map(|(at, _)| at).collect()
    }
}

fn printed(stdout: String) -> Printed {
    Printed {
        stdout,
        failure: None,
    }
}

impl Script for Stub {
    fn run(&self, words: &str) -> impl Future<Output = Option<Printed>> + Send {
        self.gives("the script", words);
        std::future::ready(Some(printed(String::new())))
    }

    fn plugins(&self) -> impl Future<Output = Result<Vec<LinksPlugin>, HookError>> + Send {
        let plugins = self.plugins.lock().unwrap().clone();
        let read = plugins.map(|plugins| plugins.iter().map(Plugin::read).collect());
        std::future::ready(read.ok_or_else(|| "the store is closed".into()))
    }

    async fn run_plugin(&self, name: &str, words: &str) -> Option<Printed> {
        self.gives(name, words);
        let plugins = self.plugins.lock().unwrap().clone().unwrap();
        let does = plugins.into_iter().find(|plugin| plugin.name == name)?.does;
        match does {
            Does::Prints(text) => Some(printed(text)),
            Does::Fails => Some(Printed {
                stdout: String::new(),
                failure: Some("it exited with 1".to_owned()),
            }),
            Does::Hangs => std::future::pending().await,
            Does::Waits(text) => {
                self.let_go.notified().await;
                Some(printed(text))
            }
            Does::IsGone => None,
        }
    }
}

const A: &str = "https://a.example/*";
const B: &str = "https://b.example/*";
const BOTH: &str = "https://*.example/*";

/// A task with a link to each of `addresses`, in their order.
fn linked(f: &Fixture, addresses: &[&str]) -> String {
    let task = made(f, "a", "b");
    for (n, address) in addresses.iter().enumerate() {
        says(f, &task, &n.to_string(), &format!("https://{address}"), "x");
    }
    task
}

/// Has the plugins and the script of `stub` read the links for `seconds`, while `during` goes on.
fn for_seconds(f: &Fixture, stub: &Stub, seconds: u64, during: impl Future<Output = ()>) {
    let (core, stop) = (system(f), CancellationToken::new());
    f.runtime.block_on(async {
        let stopping = async {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            stop.cancel();
        };
        tokio::join!(keep_asking(&core, stub, &stop), stopping, during);
    });
}

async fn after(seconds: u64, does: impl FnOnce()) {
    tokio::time::sleep(Duration::from_secs(seconds)).await;
    does();
}

/// Each link by its place, with its first label and whether it is marked as not read.
type Stands = Vec<(String, String, bool)>;

async fn stand(core: &WorkCore) -> Stands {
    let read = core.read(|gated| {
        let links = format!("SELECT {LINK} FROM task_links ORDER BY address");
        gated.query_map(&links, (), |row| row.get::<_, String>(0))
    });
    let links = read.await.unwrap().unwrap().into_iter();
    let read = links.map(|link| {
        let link: Link = serde_json::from_str(&link).unwrap();
        (
            link.address.trim_start_matches("https://").to_owned(),
            link.labels[0].text.clone(),
            link.not_read_since.is_some(),
        )
    });
    read.collect()
}

/// How the links stand once `done` holds of that, or after five seconds.
async fn once(core: &WorkCore, done: impl Fn(&Stands) -> bool) -> Stands {
    let began = std::time::Instant::now();
    loop {
        let stand = stand(core).await;
        if done(&stand) || began.elapsed() > Duration::from_secs(5) {
            return stand;
        }
    }
}

/// Has them read the links while `during` goes on, with the clock standing still but for what that
/// moves it by: otherwise tokio lets it run on while a write waits on the store's own thread.
fn while_it_stands<T>(f: &Fixture, stub: &Stub, during: impl AsyncFnOnce(WorkCore) -> T) -> T {
    let (core, stop) = (system(f), CancellationToken::new());
    f.runtime.block_on(async {
        let (ends, ended) = std::sync::mpsc::channel::<()>();
        let holds = tokio::task::spawn_blocking(move || ended.recv());
        let during = async {
            let gave = during(core.clone()).await;
            stop.cancel();
            drop(ends);
            gave
        };
        let ((), gave, _) = tokio::join!(keep_asking(&core, stub, &stop), during, holds);
        gave
    })
}

/// The line that puts `label` on the link of `task` to `address`.
fn line(f: &Fixture, task: &str, address: &str, label: &str) -> String {
    let links = f.detail(task).links;
    let link = links.iter().find(|link| link.address.ends_with(address));
    let id = &link.unwrap().id;
    json!({ "id": id, "labels": [{ "text": label }] }).to_string() + "\n"
}

/// Has every link be as one a script last answered for `minutes` ago.
async fn read_ago(core: &WorkCore, minutes: i64) {
    let at = jiff::Timestamp::now().as_millisecond() - minutes * 60_000;
    let set = core.write(move |tx| {
        tx.execute("UPDATE task_links SET read_ms = ?", [at])
            .map(|_| ())
    });
    set.await.unwrap().unwrap();
}

fn stands(all: &[(&str, &str, bool)]) -> Stands {
    all.iter()
        .map(|&(at, label, marked)| (at.to_owned(), label.to_owned(), marked))
        .collect()
}

#[test]
fn a_link_goes_to_the_first_plugin_by_name_that_wants_it_and_the_rest_to_the_script() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2", "c.test/3"]);
    let stub = Stub::new(&[
        plugin("one", 5, A, nothing()),
        plugin("two", 5, BOTH, nothing()),
    ]);
    for_seconds(&f, &stub, 30, async {});
    let of = |link: &str| vec![(0, vec![link.to_owned()])];
    assert_eq!(stub.given("one"), of("a.example/1"));
    assert_eq!(stub.given("two"), of("b.example/2"));
    assert_eq!(stub.given("the script"), of("c.test/3"));
}

#[test]
fn a_new_link_is_read_alone_within_a_minute() {
    let f = fixture();
    let task = linked(&f, &["a.example/1", "b.example/2"]);
    let stub = Stub::new(&[
        plugin("one", 60, A, nothing()),
        plugin("two", 60, B, nothing()),
    ]);
    let core = system(&f);
    let adding = async {
        tokio::time::sleep(Duration::from_secs(90)).await;
        let link = Link {
            id: LinkId::mint(1, [9; 16]),
            address: "https://a.example/3".to_owned(),
            name: None,
            labels: Vec::new(),
            not_read_since: None,
        };
        let task = TaskId::parse(&task).unwrap();
        let core = core.clone();
        super::link_script::clock_held(async move {
            core.write(move |tx| link_task(tx, &task, link).map(|_| ()))
                .await
        })
        .await
        .unwrap()
        .unwrap();
    };
    for_seconds(&f, &stub, 200, adding);
    let of = |at, link: &str| (at, vec![link.to_owned()]);
    assert_eq!(
        stub.given("one"),
        [of(0, "a.example/1"), of(120, "a.example/3")]
    );
    assert_eq!(stub.times("two"), [0]);
}

#[test]
fn each_plugin_is_run_by_its_own_minutes() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2"]);
    let stub = Stub::new(&[
        plugin("one", 1, A, nothing()),
        plugin("two", 3, B, nothing()),
    ]);
    for_seconds(&f, &stub, 200, async {});
    assert_eq!(stub.times("one"), [0, 60, 120, 180]);
    assert_eq!(stub.times("two"), [0, 180]);
}

#[test]
fn one_that_fails_is_tried_again_after_five_minutes_or_its_interval_if_that_is_shorter() {
    for (minutes, tried) in [(60, &[0, 300, 600][..]), (3, &[0, 180, 360, 540])] {
        let f = fixture();
        linked(&f, &["a.example/1", "b.example/2"]);
        let stub = Stub::new(&[
            plugin("one", minutes, A, Does::Fails),
            plugin("two", 60, B, nothing()),
        ]);
        for_seconds(&f, &stub, 630, async {});
        assert_eq!(stub.times("one"), tried, "{minutes}");
        assert_eq!(stub.times("two"), [0], "{minutes}");
    }
}

#[test]
fn one_that_hangs_holds_up_no_other_and_not_the_script() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2", "c.test/3"]);
    let stub = Stub::new(&[
        plugin("one", 1, A, Does::Hangs),
        plugin("two", 2, B, nothing()),
    ]);
    for_seconds(&f, &stub, 330, async {});
    assert_eq!(stub.times("one"), [0]);
    assert_eq!(stub.times("two"), [0, 120, 240]);
    assert_eq!(stub.times("the script"), [0, 300]);
}

#[test]
fn what_a_stopped_one_read_goes_within_a_minute_to_who_wants_it_next_or_to_the_script() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2"]);
    let (one, two) = (
        plugin("one", 60, BOTH, nothing()),
        plugin("two", 60, B, nothing()),
    );
    let stub = Stub::new(&[one, two.clone()]);
    for_seconds(&f, &stub, 150, after(90, || stub.confirm(&[two])));
    let of = |at, link: &str| vec![(at, vec![link.to_owned()])];
    assert_eq!(stub.times("one"), [0]);
    assert_eq!(stub.given("two"), of(120, "b.example/2"));
    assert_eq!(stub.given("the script"), of(120, "a.example/1"));
}

#[test]
fn a_confirmed_change_reads_all_its_links_at_once_and_no_other_does() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2"]);
    let (one, two) = (
        plugin("one", 60, A, nothing()),
        plugin("two", 60, B, nothing()),
    );
    let stub = Stub::new(&[one.clone(), two.clone()]);
    let changed = Plugin {
        fingerprint: "2",
        ..one
    };
    for_seconds(&f, &stub, 150, after(90, || stub.confirm(&[changed, two])));
    assert_eq!(stub.times("one"), [0, 120]);
    assert_eq!(stub.times("two"), [0]);
}

#[test]
fn links_one_wasnt_given_after_all_are_given_at_the_next_look() {
    let f = fixture();
    linked(&f, &["a.example/1", "b.example/2"]);
    let two = plugin("two", 60, B, nothing());
    let stub = Stub::new(&[plugin("one", 60, A, Does::IsGone), two.clone()]);
    let again = plugin("one", 60, A, nothing());
    for_seconds(&f, &stub, 150, after(30, || stub.confirm(&[again, two])));
    assert_eq!(stub.times("one"), [0, 60]);
    assert_eq!(stub.times("two"), [0]);
}

#[test]
fn nothing_is_read_while_it_isnt_known_which_plugins_are_confirmed() {
    let f = fixture();
    linked(&f, &["a.example/1", "c.test/2"]);
    let one = plugin("one", 60, A, nothing());
    let stub = Stub::new(std::slice::from_ref(&one));
    *stub.plugins.lock().unwrap() = None;
    for_seconds(&f, &stub, 100, after(30, || stub.confirm(&[one])));
    let of = |link: &str| vec![(0, vec![link.to_owned()])];
    assert_eq!(stub.given("one"), of("a.example/1"));
    assert_eq!(stub.given("the script"), of("c.test/2"));
}

#[test]
fn an_answer_for_a_link_it_wasnt_given_counts_for_nobody() {
    let f = fixture();
    let task = linked(&f, &["a.example/1", "b.example/2"]);
    let says = line(&f, &task, "a.example/1", "mine") + &line(&f, &task, "b.example/2", "not mine");
    let stub = Stub::new(&[
        plugin("one", 5, A, Does::Prints(says)),
        plugin("two", 5, B, nothing()),
    ]);
    let stand = while_it_stands(&f, &stub, async |core| {
        once(&core, |stand| {
            stand.iter().any(|(_, label, _)| label != "x")
        })
        .await
    });
    assert_eq!(
        stand,
        stands(&[("a.example/1", "mine", false), ("b.example/2", "x", false)])
    );
}

#[test]
fn a_link_is_marked_three_intervals_after_its_last_answer_though_nothing_runs() {
    for (ago, one) in [(16, false), (29, false), (31, true)] {
        let f = fixture();
        linked(&f, &["a.example/1", "b.example/2", "c.test/3"]);
        let stub = Stub::new(&[
            plugin("one", 10, A, nothing()),
            plugin("two", 11, B, nothing()),
        ]);
        let (runs, seen) = while_it_stands(&f, &stub, async |core| {
            once(&core, |_| stub.given.lock().unwrap().len() == 3).await;
            read_ago(&core, ago).await;
            tokio::time::advance(Duration::from_mins(1)).await;
            // A look comes to the script's links last.
            let seen = once(&core, |stand| stand[2].2).await;
            (stub.given.lock().unwrap().len(), seen)
        });
        let marked = [
            ("a.example/1", "x", one),
            ("b.example/2", "x", false),
            ("c.test/3", "x", true),
        ];
        assert_eq!(seen, stands(&marked), "{ago}");
        // No run began since the first look.
        assert_eq!(runs, 3, "{ago}");
    }
}

#[test]
fn a_link_being_read_isnt_marked_so_its_answer_counts() {
    let f = fixture();
    let task = linked(&f, &["a.example/1", "b.example/2"]);
    let says = line(&f, &task, "a.example/1", "ready");
    let stub = Stub::new(&[
        plugin("one", 5, A, Does::Waits(says)),
        plugin("two", 5, B, nothing()),
    ]);
    let stand = while_it_stands(&f, &stub, async |core| {
        once(&core, |_| stub.given.lock().unwrap().len() == 2).await;
        read_ago(&core, 60).await;
        tokio::time::advance(Duration::from_mins(1)).await;
        // The other's, which no run holds, shows that the look was.
        once(&core, |stand| stand[1].2).await;
        stub.let_go.notify_one();
        once(&core, |stand| stand[0].1 != "x").await
    });
    assert_eq!(
        stand,
        stands(&[("a.example/1", "ready", false), ("b.example/2", "x", true)])
    );
}
