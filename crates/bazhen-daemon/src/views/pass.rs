//! The pass: every open view built in one read transaction, as one commit, a nudge or the tick
//! calls for, at most once every [`PASS_EVERY`].

use std::sync::Arc;

use bazhen_protocol::views::ViewBody;
use bazhen_store::Reader;
use tokio::sync::watch;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::hub::{Job, Made};
use super::{BuildError, Inputs, Nudge, PASS_EVERY, TICK, Views, build};
use crate::routes::Shared;
use crate::writer::Writer;

/// Keeps the open views up to date until `stop`.
pub(crate) async fn follow(shared: Shared, stop: CancellationToken) {
    let views = Arc::clone(&shared.views);
    let inputs = Arc::new(Inputs::of(&shared));
    let store = shared.store.clone();
    let nudge = shared.hooks.approvals.nudge.clone();
    let mut schedule = Schedule::new(store.committed(), nudge, stop);
    let mut kept: Option<Reader> = None;
    while schedule.next().await {
        let jobs = views.jobs();
        if !jobs.is_empty() {
            once(&views, jobs, &store, &inputs, &mut kept).await;
        }
    }
}

/// Builds `jobs` in one pass on a thread of its own, reading through `kept` or a reader of
/// `store`'s, and offers what each made. A pass whose thread ends closes the views it was
/// building as unavailable.
pub(super) async fn once(
    views: &Views,
    jobs: Vec<Job>,
    store: &Writer,
    inputs: &Arc<Inputs>,
    kept: &mut Option<Reader>,
) {
    let (count, started) = (jobs.len(), Instant::now());
    let lost: Vec<Made> = jobs.iter().map(Job::lost).collect();
    let (store, inputs) = (store.clone(), Arc::clone(inputs));
    let held = kept.take();
    let passed = tokio::task::spawn_blocking(move || {
        let reader = match held {
            Some(reader) => reader,
            None => store.reader()?,
        };
        let (at, built) = pass(&reader, &inputs, jobs)?;
        let made: Vec<Made> = built
            .into_iter()
            .map(|(at, job, body)| job.made(at, body))
            .collect();
        Ok::<_, rusqlite::Error>((reader, at, made))
    })
    .await;
    match passed {
        Ok(Ok((reader, at, made))) => {
            *kept = Some(reader);
            for made in made {
                views.offer(made);
            }
            tracing::debug!(
                views = count,
                at,
                took_us = started.elapsed().as_micros(),
                "views passed"
            );
        }
        Ok(Err(err)) => tracing::warn!(%err, "a views pass couldn't read the store"),
        Err(_) => {
            tracing::error!(views = count, "a views pass ended");
            for made in lost {
                views.offer(made);
            }
        }
    }
}

/// What a pass built, for each job, with the event it is as of.
pub(super) type Built = Vec<(u64, Job, Result<ViewBody, BuildError>)>;

/// Builds each of `jobs` through `reader`: the core's views in one transaction, as of the event
/// it reads at, which the pass answers; then each layer's view in a snapshot of its own, as of the
/// event it reads at.
pub(super) fn pass(
    reader: &Reader,
    inputs: &Inputs,
    jobs: Vec<Job>,
) -> rusqlite::Result<(u64, Built)> {
    let (core, layered): (Vec<Job>, Vec<Job>) =
        jobs.into_iter().partition(|job| job.spec.core().is_some());
    let (at, mut built) = reader.reads().as_of(|at, reads| {
        let built: Built = core
            .into_iter()
            .filter_map(|job| {
                let build = job.spec.core()?;
                let body = build(reads, inputs, &job.args, job.key.viewer);
                Some((at, job, body))
            })
            .collect();
        (at, built)
    })?;
    for job in layered {
        let (at, body) = build(reader, job.spec, inputs, &job.args, job.key.viewer)?;
        built.push((at, job, body));
    }
    Ok((at, built))
}

/// When a pass runs: on a commit, a nudge or the tick, each start at least [`PASS_EVERY`] after
/// the last. What calls for one while one waits or runs folds into it or into one after it.
pub(super) struct Schedule {
    committed: watch::Receiver<u64>,
    nudge: Nudge,
    tick: Interval,
    stop: CancellationToken,
    last: Option<Instant>,
}

impl std::fmt::Debug for Schedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schedule")
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

impl Schedule {
    pub(super) fn new(
        mut committed: watch::Receiver<u64>,
        nudge: Nudge,
        stop: CancellationToken,
    ) -> Self {
        committed.mark_unchanged();
        let mut tick = tokio::time::interval_at(Instant::now() + TICK, TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        Self {
            committed,
            nudge,
            tick,
            stop,
            last: None,
        }
    }

    /// Resolves when the next pass is to start; false once the daemon stops.
    pub(super) async fn next(&mut self) -> bool {
        tokio::select! {
            biased;
            () = self.stop.cancelled() => return false,
            changed = self.committed.changed() => {
                if changed.is_err() {
                    return false;
                }
            }
            () = self.nudge.nudged() => {}
            _ = self.tick.tick() => {}
        }
        if let Some(last) = self.last {
            tokio::select! {
                () = self.stop.cancelled() => return false,
                () = tokio::time::sleep_until(last + PASS_EVERY) => {}
            }
        }
        // The pass reads after this, so it takes in every commit until now.
        self.committed.mark_unchanged();
        self.last = Some(Instant::now());
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::extract::ws::Message;
    use bazhen_protocol::views::{JsonObject, ViewBody};
    use bazhen_store::{Reads, Store, ViewerClass};
    use serde_json::json;
    use tokio::sync::watch;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    use super::{Schedule, follow, once};
    use crate::attention::Inbox;
    use crate::routes::{Shared, Stop};
    use crate::testing::{TempDir, paused, runtime};
    use crate::views::{BuildError, Inputs, Nudge, Spec, Views};

    /// A builder whose thread ends as it builds.
    fn ends(
        _: Reads<'_>,
        _: &Inputs,
        _: &JsonObject,
        _: ViewerClass,
    ) -> Result<ViewBody, BuildError> {
        panic!("a builder that ends its thread")
    }

    const ENDS: Spec = Spec {
        name: "needs_you",
        args: |_| None,
        build: super::super::Build::Core(ends),
    };

    #[test]
    fn closes_as_unavailable_the_views_a_pass_was_building_as_its_thread_ends() {
        runtime().block_on(async {
            let dir = TempDir::new("views-pass");
            let path = dir.path().join("bazhen.db");
            let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
            let kinds = store.kinds();
            let inputs = Arc::new(Inputs {
                inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
                kinds,
                keys: Arc::new(crate::keys::Keys::new(None)),
            });
            let views = Views::default();
            let peer = views.join();
            let args = JsonObject::new();
            let mut job = views
                .open(&peer, ViewerClass::Owner, (1, 7), "needs_you", &args)
                .unwrap();
            job.spec = ENDS;
            let open = views.jobs().len();
            once(&views, vec![job], &store, &inputs, &mut None).await;
            assert_eq!(
                (open, views.jobs().len(), peer.outbox.unsent().frames),
                (1, 0, 1)
            );
            thread.finish();
        });
    }

    /// Every note, by id.
    fn notes(
        gated: crate::layer::ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<serde_json::Value, bazhen_store::ViewError> {
        let notes = gated.query_map("SELECT id FROM notes ORDER BY id", (), |row| {
            Ok(json!({ "id": row.get::<_, i64>(0)?.to_string() }))
        })?;
        Ok(json!({ "fields": {}, "lists": { "notes": notes } }))
    }

    /// A builder with a bug in it.
    fn broken(
        _: crate::layer::ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<serde_json::Value, bazhen_store::ViewError> {
        panic!("a layer's view with a bug in it")
    }

    /// A layer serving a view of the notes it owns.
    const NOTES: crate::layer::Layer = crate::layer::Layer {
        owns: &["notes"],
        migrations: &[bazhen_store::Migration {
            name: "2026-12-21-notes",
            sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY)",
            run: None,
        }],
        views: &[
            crate::layer::LayerView {
                name: "notes.all",
                args: |args| args.is_empty().then(JsonObject::new),
                build: notes,
            },
            crate::layer::LayerView {
                name: "notes.broken",
                args: |args| args.is_empty().then(JsonObject::new),
                build: broken,
            },
        ],
        ..crate::layer::Layer::named("notes")
    };

    #[test]
    fn sends_an_open_layers_view_what_a_pass_reads_of_it_after_a_write() {
        runtime().block_on(async {
            let dir = TempDir::new("views-pass-layer");
            let path = dir.path().join("bazhen.db");
            let opened = Store::open_layered(&path, &[NOTES.segment()]).unwrap();
            let (store, thread) = crate::writer::start(opened, &path).unwrap();
            let views = Views::of(&store, &[NOTES]).unwrap();
            let kinds = store.kinds();
            let inputs = Arc::new(Inputs {
                inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
                kinds,
                keys: Arc::new(crate::keys::Keys::new(None)),
            });
            let peer = views.join();
            let sent = || -> Vec<serde_json::Value> {
                let texts = peer
                    .outbox
                    .drain()
                    .into_iter()
                    .map(|frame| match frame.message {
                        Message::Text(text) => serde_json::from_str(&text).unwrap(),
                        other => panic!("not a view's frame: {other:?}"),
                    });
                texts.collect()
            };
            let opened = views.open(
                &peer,
                ViewerClass::Owner,
                (1, 7),
                "notes.all",
                &JsonObject::new(),
            );
            let mut kept = None;
            once(
                &views,
                opened.into_iter().collect(),
                &store,
                &inputs,
                &mut kept,
            )
            .await;
            let first = sent();
            store
                .run(|store| {
                    store.write(|w| {
                        w.connection()
                            .execute("INSERT INTO notes (id) VALUES (4)", ())
                    })
                })
                .await
                .unwrap()
                .unwrap();
            once(&views, views.jobs(), &store, &inputs, &mut kept).await;
            assert_eq!(
                (first, sent()),
                (
                    vec![json!({
                        "type": "view", "sub": 1, "gen": 7, "at": 0,
                        "body": { "fields": {}, "lists": { "notes": [] } },
                    })],
                    vec![json!({
                        "type": "changes", "sub": 1, "gen": 7, "at": 0,
                        "ops": [{ "op": "put", "list": "notes", "row": { "id": "4" } }],
                    })]
                )
            );
            thread.finish();
        });
    }

    #[test]
    fn closes_as_unavailable_only_the_layers_view_whose_builder_panics_and_sends_the_rest() {
        runtime().block_on(async {
            let dir = TempDir::new("views-pass-panic");
            let path = dir.path().join("bazhen.db");
            let opened = Store::open_layered(&path, &[NOTES.segment()]).unwrap();
            let (store, thread) = crate::writer::start(opened, &path).unwrap();
            let views = Views::of(&store, &[NOTES]).unwrap();
            let kinds = store.kinds();
            let inputs = Arc::new(Inputs {
                inbox: Inbox(Arc::default(), Arc::clone(&kinds)),
                kinds,
                keys: Arc::new(crate::keys::Keys::new(None)),
            });
            let peer = views.join();
            let args = JsonObject::new();
            let jobs: Vec<_> = [(1, "notes.broken"), (2, "notes.all"), (3, "needs_you")]
                .into_iter()
                .filter_map(|(sub, name)| {
                    views.open(&peer, ViewerClass::Owner, (sub, 7), name, &args)
                })
                .collect();
            let opened = jobs.len();
            once(&views, jobs, &store, &inputs, &mut None).await;
            let mut sent: Vec<(u64, String, String)> = peer
                .outbox
                .drain()
                .into_iter()
                .map(|frame| match frame.message {
                    Message::Text(text) => {
                        let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
                        (
                            frame["sub"].as_u64().unwrap_or_default(),
                            frame["type"].as_str().unwrap_or_default().to_owned(),
                            frame["reason"].as_str().unwrap_or_default().to_owned(),
                        )
                    }
                    other => panic!("not a view's frame: {other:?}"),
                })
                .collect();
            sent.sort_unstable();
            assert_eq!(
                (opened, sent),
                (
                    3,
                    vec![
                        (1, "gone".to_owned(), "unavailable".to_owned()),
                        (2, "view".to_owned(), String::new()),
                        (3, "view".to_owned(), String::new()),
                    ]
                )
            );
            thread.finish();
        });
    }

    #[test]
    fn sends_an_open_keys_view_an_edit_of_keys_toml_on_the_tick_with_no_commit() {
        paused().block_on(async {
            let dir = TempDir::new("views-keys-tick");
            let path = dir.path().join("bazhen.db");
            let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
            let file = dir.path().join(crate::keys::KEYS_FILE);
            let mut shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store);
            shared.keys = Arc::new(crate::keys::Keys::new(Some(file.clone())));
            let peer = shared.views.join();
            let args = JsonObject::new();
            shared
                .views
                .open(&peer, ViewerClass::Owner, (1, 7), "keys", &args)
                .unwrap();
            let sent = || -> Vec<serde_json::Value> {
                let texts = peer
                    .outbox
                    .drain()
                    .into_iter()
                    .map(|frame| match frame.message {
                        Message::Text(text) => serde_json::from_str(&text).unwrap(),
                        other => panic!("not a view's frame: {other:?}"),
                    });
                texts.collect()
            };
            let stop = CancellationToken::new();
            let edits = async {
                after(31_000).await;
                let opened = sent();
                std::fs::write(&file, "[app]\ngoto = \"mod+j\"\n").unwrap();
                after(28_000).await;
                let before = sent();
                after(2_000).await;
                stop.cancel();
                (opened, before, sent())
            };
            let ((), (opened, before, edited)) =
                tokio::join!(follow(shared.clone(), stop.clone()), edits);
            assert_eq!(
                (opened.len(), before, edited),
                (
                    1,
                    vec![],
                    vec![json!({
                        "type": "changes", "sub": 1, "gen": 7, "at": 0,
                        "ops": [{
                            "op": "put", "list": "app",
                            "row": { "id": "goto", "chords": ["mod+j"] },
                        }],
                    })]
                )
            );
            thread.finish();
        });
    }

    /// When each of the first `passes` passes starts, in ms from the schedule's making, with
    /// `calls` run alongside to call for them.
    async fn passes_at(
        passes: usize,
        calls: impl AsyncFnOnce(watch::Sender<u64>, Nudge),
    ) -> Vec<u128> {
        let (commit, committed) = watch::channel(0);
        let nudge = Nudge::default();
        let stop = CancellationToken::new();
        let mut schedule = Schedule::new(committed, nudge.clone(), stop.clone());
        let start = Instant::now();
        let counting = async {
            let mut at = Vec::new();
            while at.len() < passes && schedule.next().await {
                at.push(start.elapsed().as_millis());
            }
            at
        };
        let calling = async {
            // Held to the end: the schedule ends once its sender goes, as the store's does when
            // the daemon stops.
            calls(commit.clone(), nudge).await;
            std::future::pending::<()>().await;
            drop(commit);
        };
        tokio::select! {
            at = counting => at,
            () = calling => Vec::new(),
        }
    }

    async fn after(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    #[test]
    fn passes_at_most_once_every_50ms_however_fast_commits_come() {
        let at = paused().block_on(passes_at(3, async |commit, _| {
            for id in 1..=12 {
                commit.send_replace(id);
                after(10).await;
            }
        }));
        assert_eq!(at, [0, 50, 100]);
    }

    #[test]
    fn passes_on_a_nudge_and_every_30s_with_nothing_else() {
        let at = paused().block_on(passes_at(3, async |_, nudge| {
            after(1_000).await;
            nudge.nudge();
        }));
        assert_eq!(at, [1_000, 30_000, 60_000]);
    }
}
