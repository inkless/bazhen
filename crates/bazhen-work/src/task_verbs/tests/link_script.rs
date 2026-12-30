//! A plugin's links script: what it is asked, and what becomes of its answers.

use std::sync::Mutex;
use std::time::Duration;

use bazhen_daemon::layer::{HookError, Printed};
use bazhen_protocol::ids::LinkId;
use bazhen_protocol::tasks::Link;
use bazhen_protocol::views::Tone;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::link::{OTHER, PULL, label, link_as, says};
use super::*;
use crate::link_script::{
    ANSWERS_MAX_BYTES, ASKED_MAX, LinksPlugin, Script, ask, keep_asking, shown_links,
};
use crate::plugin_parts::Links;
use crate::store::task_verbs::link_task;
use crate::testing::{latest_event, system};
use crate::{LINK_LABELS_MAX, LINK_WORDS_MAX_CHARS};

/// The plugin `p`, whose script prints `prints` each time, or that is confirmed no longer, and what it
/// was given, when.
struct Stub {
    prints: Option<String>,
    given: Mutex<Vec<(Instant, String)>>,
}

impl Stub {
    fn new(prints: Option<&str>) -> Self {
        Self {
            prints: prints.map(str::to_owned),
            given: Mutex::default(),
        }
    }

    /// The words of each run, in order.
    fn given(&self) -> Vec<String> {
        let given = self.given.lock().unwrap();
        given.iter().map(|(_, words)| words.clone()).collect()
    }
}

impl Script for Stub {
    fn plugins(&self) -> impl Future<Output = Result<Vec<LinksPlugin>, HookError>> + Send {
        let table = "patterns = [\"https://code.example/**\"]";
        std::future::ready(Ok(vec![LinksPlugin {
            name: "p".to_owned(),
            fingerprint: String::new(),
            links: Links::of(&table.parse().unwrap()).unwrap(),
        }]))
    }

    fn run_plugin(&self, _: &str, words: &str) -> impl Future<Output = Option<Printed>> + Send {
        let run = (Instant::now(), words.to_owned());
        self.given.lock().unwrap().push(run);
        std::future::ready(self.prints.clone().map(|stdout| Printed {
            stdout,
            failure: None,
        }))
    }
}

/// Asks `script` once of the links there are.
fn asks(f: &Fixture, script: &impl Script) {
    let core = system(f);
    f.runtime.block_on(async {
        let links = shown_links(&core).await.unwrap();
        ask(&core, script, links).await;
    });
}

/// Asks once a script that prints `printed`.
fn answered(f: &Fixture, printed: &str) {
    asks(f, &Stub::new(Some(printed)));
}

/// The line in which the script puts the one label `label` on the first link of `task`.
fn line(f: &Fixture, task: &str, label: &str) -> String {
    let id = &f.detail(task).links[0].id;
    json!({ "id": id, "labels": [{ "text": label, "tone": "danger" }] }).to_string() + "\n"
}

/// How often something was said of a link.
fn linked(f: &Fixture) -> usize {
    on_store(f, |store| {
        let events = store.reads().events(0, 1000).unwrap();
        events.iter().filter(|e| e.kind == "task.linked").count()
    })
}

fn sql(f: &Fixture, sql: &'static str) {
    let core = system(f);
    f.runtime
        .block_on(core.write(move |tx| tx.execute(sql, ()).map(|_| ())))
        .unwrap()
        .unwrap();
}

#[test]
fn gives_each_link_as_it_stands_a_line_of_json_the_newest_first_but_none_finished_long_ago() {
    let f = fixture();
    let [a, b, old] = ["a", "b", "old"].map(|key| made(&f, key, "b"));
    let body = json!({ "address": PULL, "name": "#431",
        "labels": [{ "text": "CI failing", "tone": "danger" }] });
    assert_eq!(link_as(&f, None, &a, "1", &body).0, 200);
    let bare = json!({ "address": PULL });
    assert_eq!(link_as(&f, None, &b, "2", &bare).0, 200);
    says(&f, &old, "3", "https://code.example/lark/pull/434", "x");
    sql(
        &f,
        "UPDATE tasks SET state = 'done', finished_at = '2020-01-01T00:00:00.000Z'
          WHERE id IN (SELECT task_id FROM task_links WHERE address LIKE '%434')",
    );
    let script = Stub::new(Some(""));
    asks(&f, &script);
    let given: Vec<Vec<Value>> = script
        .given()
        .iter()
        .map(|words| {
            let lines = words.lines();
            lines.map(|l| serde_json::from_str(l).unwrap()).collect()
        })
        .collect();
    let id = |task: &str| f.detail(task).links[0].id.clone();
    assert_eq!(
        given,
        [[
            json!({ "id": id(&b), "address": PULL, "name": null, "labels": [] }),
            json!({ "id": id(&a), "address": PULL, "name": "#431",
                "labels": [{ "text": "CI failing", "tone": "danger" }] }),
        ]]
    );
}

#[test]
fn asks_of_at_most_a_hundred_links_a_run() {
    let f = fixture();
    for task in 0..11 {
        let id = made(&f, &format!("t{task}"), "b");
        for link in 0..10 {
            let address = format!("https://code.example/{task}/{link}");
            says(&f, &id, &format!("{task}-{link}"), &address, "x");
        }
    }
    let script = Stub::new(Some(""));
    asks(&f, &script);
    let lines: Vec<_> = script.given().iter().map(|w| w.lines().count()).collect();
    assert_eq!(lines, [100, 10]);
}

#[test]
fn keeps_what_a_run_prints_of_the_most_links_with_the_most_and_longest_labels() {
    let words = "\u{1f600}".repeat(LINK_WORDS_MAX_CHARS);
    let label = json!({ "text": words, "tone": "attention" });
    let line = json!({
        "id": LinkId::mint(1, [9; 16]), "name": words, "labels": vec![label; LINK_LABELS_MAX],
    });
    let printed = (line.to_string().len() + 1) * ASKED_MAX;
    assert!(printed <= ANSWERS_MAX_BYTES, "{printed} bytes");
}

/// What `write` answers, the paused clock held until it does: tokio holds it while a blocking task
/// runs, as each of the store's reads is, but lets it run on while a write waits on the store's
/// own thread.
pub(super) async fn clock_held<T: Send + 'static>(
    write: impl Future<Output = T> + Send + 'static,
) -> T {
    let runtime = tokio::runtime::Handle::current();
    let held = tokio::task::spawn_blocking(move || runtime.block_on(write));
    held.await.unwrap()
}

#[test]
fn asks_at_once_then_every_five_minutes_and_sooner_of_a_link_added() {
    let f = fixture();
    let task = made(&f, "a", "b");
    says(&f, &task, "1", PULL, "x");
    let core = system(&f);
    let script = Stub::new(Some(""));
    let stop = CancellationToken::new();
    let began = f.runtime.block_on(async {
        let began = Instant::now();
        let adding = async {
            tokio::time::sleep(Duration::from_secs(390)).await;
            let id = TaskId::parse(&task).unwrap();
            let link = Link {
                id: LinkId::mint(1, [9; 16]),
                address: OTHER.to_owned(),
                name: None,
                labels: Vec::new(),
                not_read_since: None,
            };
            let core = core.clone();
            clock_held(async move {
                core.write(move |tx| link_task(tx, &id, link).map(|_| ()))
                    .await
            })
            .await
            .unwrap()
            .unwrap();
            tokio::time::sleep(Duration::from_secs(200)).await;
            stop.cancel();
        };
        tokio::join!(keep_asking(&core, &script, &stop), adding);
        began
    });
    let given = script.given.lock().unwrap();
    let after: Vec<_> = given
        .iter()
        .map(|(at, words)| (at.duration_since(began).as_secs(), words.lines().count()))
        .collect();
    // The link added at 390 s is seen at the next look, and asked of alone.
    assert_eq!(after, [(0, 1), (300, 1), (420, 1)]);
}

#[test]
fn keeps_what_the_script_says_over_what_a_hand_said_and_records_nothing_it_repeats() {
    let f = fixture();
    let task = made(&f, "a", "b");
    let body = json!({ "address": PULL, "name": "#431", "labels": [{ "text": "on hold" }] });
    assert_eq!(link_as(&f, None, &task, "1", &body).0, 200);
    let failing = line(&f, &task, "CI failing");
    answered(&f, &failing);
    let events = latest_event(&f);
    answered(&f, &failing);
    let link = f.detail(&task).links.remove(0);
    assert_eq!(
        (link.name.as_deref(), link.labels),
        (Some("#431"), vec![label("CI failing", Tone::Danger)])
    );
    assert_eq!(latest_event(&f), events);
}

#[test]
fn leaves_a_link_somebody_said_something_of_while_the_script_ran() {
    /// Has the human say something of the link while the script runs.
    struct Overtaken<'a>(&'a Fixture, TaskId, Link, String);
    impl Script for Overtaken<'_> {
        fn plugins(&self) -> impl Future<Output = Result<Vec<LinksPlugin>, HookError>> + Send {
            std::future::ready(Ok(Vec::new()))
        }

        async fn run_plugin(&self, _: &str, _: &str) -> Option<Printed> {
            let (task, link) = (self.1.clone(), self.2.clone());
            let core = system(self.0);
            let said = core.write(move |tx| link_task(tx, &task, link).map(|_| ()));
            said.await.unwrap().unwrap();
            Some(Printed {
                stdout: self.3.clone(),
                failure: None,
            })
        }
    }
    let f = fixture();
    let task = made(&f, "a", "b");
    says(&f, &task, "1", PULL, "CI running");
    let ready = line(&f, &task, "ready to merge");
    let mut link = f.detail(&task).links.remove(0);
    link.labels = vec![label("on hold", Tone::Neutral)];
    asks(
        &f,
        &Overtaken(&f, TaskId::parse(&task).unwrap(), link.clone(), ready),
    );
    assert_eq!(f.detail(&task).links, [link]);
}

/// The address of each of `task`'s links, in order.
fn addresses(f: &Fixture, task: &str) -> Vec<String> {
    let links = f.detail(task).links.into_iter();
    links.map(|link| link.address).collect()
}

#[test]
fn puts_the_links_a_run_changed_first_as_they_stood_among_each_other() {
    let f = fixture();
    let task = made(&f, "a", "b");
    for n in 1..=4 {
        let address = format!("https://code.example/{n}");
        says(&f, &task, &n.to_string(), &address, "CI running");
    }
    let links = f.detail(&task).links;
    // The run changes the newest and the oldest, repeats what is said of one, and leaves one out.
    let says = |n: usize, label: &str| {
        json!({ "id": links[n].id, "labels": [{ "text": label }] }).to_string() + "\n"
    };
    answered(
        &f,
        &[says(3, "merged"), says(1, "CI running"), says(0, "merged")].concat(),
    );
    let ends: Vec<_> = addresses(&f, &task)
        .iter()
        .map(|address| address.rsplit('/').next().unwrap().to_owned())
        .collect();
    assert_eq!(ends, ["4", "1", "3", "2"]);
}

#[test]
fn leaves_a_link_in_its_place_when_it_was_last_read_is_marked_or_that_is_taken_off() {
    let f = fixture();
    let task = made(&f, "a", "b");
    says(&f, &task, "1", PULL, "ready to merge");
    let line = line(&f, &task, "ready to merge");
    answered(&f, &line);
    says(&f, &task, "2", OTHER, "draft");
    let stood = addresses(&f, &task);
    sql(
        &f,
        "UPDATE task_links SET read_ms = 1000 WHERE read_ms IS NOT NULL",
    );
    answered(&f, "");
    let marked = f.detail(&task).links[1].not_read_since.is_some();
    let after = addresses(&f, &task);
    answered(&f, &line);
    let taken_off = f.detail(&task).links[1].not_read_since.is_none();
    assert_eq!((marked, taken_off), (true, true));
    assert_eq!([&after, &addresses(&f, &task)], [&stood, &stood]);
    assert_eq!(stood, [OTHER, PULL]);
}

#[test]
fn marks_a_link_the_script_answered_for_and_no_longer_does_once_until_it_does_again() {
    let f = fixture();
    let task = made(&f, "a", "b");
    says(&f, &task, "1", OTHER, "never answered for");
    says(&f, &task, "2", PULL, "x");
    let line = line(&f, &task, "ready to merge");
    answered(&f, &line);
    let since = |f: &Fixture| f.detail(&task).links[0].not_read_since.clone();
    sql(&f, "UPDATE task_links SET read_ms = read_ms - 899000");
    answered(&f, "");
    assert_eq!(since(&f), None);
    sql(
        &f,
        "UPDATE task_links SET read_ms = 1000 WHERE read_ms IS NOT NULL",
    );
    let before = linked(&f);
    for _ in 0..2 {
        asks(&f, &Stub::new(None));
    }
    assert_eq!(since(&f).as_deref(), Some("1970-01-01T00:00:01.000Z"));
    assert_eq!(f.detail(&task).links[1].not_read_since, None);
    answered(&f, &line);
    assert_eq!((since(&f), linked(&f) - before), (None, 2));
}
