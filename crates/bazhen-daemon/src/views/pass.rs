//! The pass: every open view built in one read transaction, as one commit, a nudge or the tick
//! calls for, at most once every [`PASS_EVERY`].

use std::sync::Arc;

use bazhen_protocol::views::ViewBody;
use bazhen_store::Reader;
use tokio::sync::watch;
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::hub::{Job, Made};
use super::{BuildError, Inputs, PASS_EVERY, TICK, Views, build};
use crate::nudge::Nudge;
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
    use bazhen_protocol::views::{
        AGENT, AGENT_NAMES, CONFIG, JsonObject, KEYS, SHELL, THEME, UPDATES, ViewBody,
    };
    use bazhen_store::{Reads, Store, ViewerClass};
    use serde_json::json;
    use tokio::sync::watch;
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    use super::{Schedule, follow, once, pass};
    use crate::agents::tests::{Fixture, request, stubbed};
    use crate::nudge::Nudge;
    use crate::redaction::hides_the_secret;
    use crate::routes::{Shared, Stop};
    use crate::shells::tests::Said;
    use crate::testing::stub_harness::{StubHarness, pull};
    use crate::testing::{TempDir, paused, runtime};
    use crate::views::hub::Peer;
    use crate::views::{BuildError, Inputs, Spec, Views};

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
            let inputs = Arc::new(Inputs::bare(kinds));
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
    ) -> Result<Option<serde_json::Value>, bazhen_store::ViewError> {
        let notes = gated.query_map("SELECT id FROM notes ORDER BY id", (), |row| {
            Ok(json!({ "id": row.get::<_, i64>(0)?.to_string() }))
        })?;
        Ok(Some(json!({ "fields": {}, "lists": { "notes": notes } })))
    }

    /// A builder with a bug in it.
    fn broken(
        _: crate::layer::ViewReads<'_, '_>,
        _: &JsonObject,
    ) -> Result<Option<serde_json::Value>, bazhen_store::ViewError> {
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
            let inputs = Arc::new(Inputs::bare(kinds));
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
            let inputs = Arc::new(Inputs::bare(kinds));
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
    fn sends_an_open_keys_view_the_bindings_as_an_apply_changes_them_with_no_commit() {
        paused().block_on(async {
            let dir = TempDir::new("views-keys-apply");
            let path = dir.path().join("bazhen.db");
            let (store, thread) = crate::writer::start(Store::open(&path).unwrap(), &path).unwrap();
            let live = crate::in_force::Live::default();
            let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), store)
                .with_keys(crate::keys::Keys::new(live.clone(), None));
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
                shared.hooks.approvals.nudge.nudge();
                after(2_000).await;
                let opened = sent();
                let goto = bazhen_protocol::keys::AppKey {
                    action: "goto".to_owned(),
                    chords: vec!["mod+j".to_owned()],
                };
                live.replace(crate::in_force::InForce {
                    keys: Arc::new(bazhen_protocol::keys::KeysResponse {
                        app: vec![goto],
                        ..Default::default()
                    }),
                    ..Default::default()
                });
                shared.hooks.approvals.nudge.nudge();
                after(2_000).await;
                stop.cancel();
                (opened, sent())
            };
            let ((), (opened, applied)) = tokio::join!(follow(shared.clone(), stop.clone()), edits);
            assert_eq!(
                (opened.len(), applied),
                (
                    1,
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

    /// What `one`'s rows hold beside what its launch wrote, each `s3cret`: its name, project and
    /// folder, what it asks, what it said to `two`, and a shell linked to it, by name, folders,
    /// foreground and last command.
    fn secrets(one: &str, two: &str) -> String {
        format!(
            "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
               SELECT id, '2026-12-21T00:00:00.000Z', 'x', 'x', 'x', 'system', '{{}}' FROM host;
             UPDATE agent_sessions SET name = 's3cret', project = 's3cret', cwd = '/s3cret'
               WHERE id = '{one}';
             INSERT INTO attention_items (id, agent_session_id, state, summary, main_agent,
               created_event_id, updated_event_id)
               SELECT 'attn_01900000000070008000000000000001', '{one}', 'open', 's3cret', 1,
                 max(id), max(id) FROM events;
             INSERT INTO observed_messages (id, from_agent_id, to_agent_id, summary, accepted,
               tool_use_id, created_event_id)
               SELECT 'obs_01900000000070008000000000000001', '{one}', '{two}', 's3cret', 1,
                 's3cret', max(id) FROM events;
             INSERT INTO terminals (id, host_id, environment_id, state, generation, runtime,
               locator, kind, cwd, current_cwd, name, foreground, last_command, linked_agent_id,
               created_event_id, updated_event_id)
               SELECT 'term_01900000000070008000000000000001', h.id, a.environment_id, 'running',
                 0, 'tmux', '{{}}', 'shell', '/s3cret', '/s3cret/in', 's3cret',
                 '{{\"command\":\"s3cret\",\"since\":\"2026-12-21T00:00:00.000Z\"}}', 's3cret', a.id,
                 (SELECT max(id) FROM events), (SELECT max(id) FROM events)
               FROM host h JOIN agent_sessions a ON a.id = '{one}';"
        )
    }

    /// A program and a plugin confirmed on a paired device, their paths, the program's text and the
    /// device's name each `s3cret`, and another computer that is.
    fn confirm_secrets(store: &mut Store) {
        let device = store
            .pair_device(&bazhen_store::NewDevice {
                name: "s3cret".to_owned(),
                public_key: crate::testing::a_key(),
                origin: "https://h".to_owned(),
            })
            .unwrap()
            .device_id;
        let program = bazhen_store::Confirmation {
            name: "notify".to_owned(),
            file: "/s3cret".to_owned(),
            time_limit_seconds: 10,
            sha256: "hash".to_owned(),
            text: "#!s3cret".to_owned(),
        };
        store.confirm_program(&program, &device).unwrap();
        let plugin = bazhen_store::ConfirmedPlugin {
            plugin: bazhen_store::WholePlugin {
                name: "tickets".to_owned(),
                folder: "/s3cret".to_owned(),
                leads_to: None,
                files: std::collections::BTreeMap::new(),
                pages: Vec::new(),
            },
            fingerprint: "hash".to_owned(),
        };
        store.confirm_plugin(&plugin, &device).unwrap();
        let computer = bazhen_store::OtherComputer {
            id: bazhen_protocol::ids::HostId::mint(1, [1; 16]),
            name: None,
            host: "s3cret".to_owned(),
        };
        store.write(|w| w.computer_greeted(&computer)).unwrap();
    }

    /// Two agents launched on `f`'s stub, the first's rows holding `s3cret`, and what
    /// `confirm_secrets` seeds; the inputs a pass reads them through, and the first agent.
    async fn secret_agents(f: &Fixture) -> (Arc<Inputs>, String) {
        let one = f.launch(request("k-1")).await.unwrap().agent_id;
        let two = f.launch(request("k-2")).await.unwrap().agent_id;
        let sql = secrets(one.as_str(), two.as_str());
        f.store
            .run(move |store| {
                store.write(|w| w.connection().execute_batch(&sql)).unwrap();
                confirm_secrets(store);
            })
            .await
            .unwrap();
        let shared = Shared::new("f".repeat(64).as_str(), Stop::default(), f.store.clone())
            .with_hooks(Arc::clone(f.agents.hooks()))
            .with_agents(Arc::clone(&f.agents));
        (Arc::new(Inputs::of(&shared)), one.as_str().to_owned())
    }

    /// The shell `secrets` seeds, linked to the first agent.
    const SHELL_ID: &str = "term_01900000000070008000000000000001";

    /// The views that show no row `secret_agents` seeds, so hold no secret.
    const ROWLESS: [&str; 4] = [KEYS, CONFIG, THEME, UPDATES];

    /// Each view `views` serves, opened by the owner as `peer` from sub 1 in the order
    /// `Views::names` gives, `agent`'s or the seeded shell's for the views that name one:
    /// the names, each opened on the sub of its place.
    fn open_all(views: &Views, peer: &Peer, agent: &str) -> Vec<&'static str> {
        let names = views.names();
        for (sub, name) in (1..).zip(&names) {
            let arg = match *name {
                AGENT => Some(("id", json!(agent))),
                AGENT_NAMES => Some(("ids", json!([agent]))),
                SHELL => Some(("id", json!(SHELL_ID))),
                _ => None,
            };
            let args = JsonObject::from_iter(arg.map(|(name, arg)| (name.to_owned(), arg)));
            views.open(peer, ViewerClass::Owner, (sub, 7), name, &args);
        }
        names
    }

    /// Whether each frame `peer` was sent holds `s3cret`, by its sub and its type.
    fn holding(frames: &[crate::views::hub::Frame]) -> Vec<(u64, String, bool)> {
        let mut held: Vec<(u64, String, bool)> = frames
            .iter()
            .map(|frame| {
                let Message::Text(text) = &frame.message else {
                    panic!("not a view's frame: {frame:?}")
                };
                let read: serde_json::Value = serde_json::from_str(text).unwrap();
                (
                    read["sub"].as_u64().unwrap(),
                    read["type"].as_str().unwrap().to_owned(),
                    text.contains("s3cret"),
                )
            })
            .collect();
        held.sort();
        held
    }

    #[test]
    fn no_view_shows_what_its_rows_hold() {
        let f = stubbed(&StubHarness::new(pull()));
        runtime().block_on(async {
            let (inputs, one) = secret_agents(&f).await;
            let views = Views::default();
            let peer = views.join();
            let names = open_all(&views, &peer, &one);
            let reader = f.store.reader().unwrap();
            let (_, built) = pass(&reader, &inputs, views.jobs()).unwrap();
            let bodies: Vec<ViewBody> = built
                .iter()
                .filter_map(|(_, _, body)| body.as_ref().ok().cloned())
                .collect();
            let renamed = bodies
                .iter()
                .map(|body| {
                    let text = serde_json::to_string(body).unwrap();
                    serde_json::from_str(&text.replace("s3cret", "s3cret again")).unwrap()
                })
                .collect::<Vec<ViewBody>>();
            let ops: Vec<_> = bodies
                .iter()
                .zip(&renamed)
                .map(|(old, new)| bazhen_protocol::views::diff(old, new))
                .collect();
            hides_the_secret(
                &built,
                &["shellCount", "observedCount", "\"live\": 1", "\"shell\""],
            );
            hides_the_secret(&ops, &["Put"]);
            let mut kept = None;
            once(&views, views.jobs(), &f.store, &inputs, &mut kept).await;
            f.store
                .run(|store| {
                    store.write(|w| {
                        w.connection().execute_batch(
                            "UPDATE terminals SET name = 's3cret again'
                               WHERE id = 'term_01900000000070008000000000000001';
                             UPDATE attention_items SET summary = 's3cret again';
                             UPDATE program_confirmations SET file = '/s3cret again';
                             UPDATE plugin_confirmations SET folder = '/s3cret again';
                             UPDATE computers SET host = 's3cret again';
                             UPDATE agent_sessions SET name = 's3cret again', cwd = '/s3cret again'
                               WHERE name = 's3cret';",
                        )
                    })
                })
                .await
                .unwrap()
                .unwrap();
            once(&views, views.jobs(), &f.store, &inputs, &mut kept).await;
            hides_the_secret(&peer, &["queued: "]);
            hides_the_secret(&views, &["agents", "shells", "built: true"]);
            let frames = peer.outbox.drain();
            hides_the_secret(&frames, &["Text("]);
            let expected: Vec<(u64, String, bool)> = (1..)
                .zip(&names)
                .flat_map(|(sub, name)| {
                    let rowless = ROWLESS.contains(name);
                    let sent: &[&str] = if rowless {
                        &["view"]
                    } else {
                        &["changes", "view"]
                    };
                    sent.iter()
                        .map(move |sent| (sub, (*sent).to_owned(), !rowless))
                })
                .collect();
            assert_eq!(
                (bodies.len(), holding(&frames)),
                (names.len(), expected),
                "{names:?}"
            );
        });
    }

    #[test]
    fn a_pass_of_every_view_logs_nothing_its_rows_hold() {
        let said = Said::default();
        let _logging = said.logging_everything();
        let f = stubbed(&StubHarness::new(pull()));
        runtime().block_on(async {
            let (inputs, one) = secret_agents(&f).await;
            let views = Views::default();
            let peer = views.join();
            let names = open_all(&views, &peer, &one);
            let unknown = JsonObject::from_iter([(
                "id".to_owned(),
                json!("agent_0190a1b2c3d47abc8def0123456789a1"),
            )]);
            let past = u32::try_from(names.len()).unwrap() + 1;
            views.open(&peer, ViewerClass::Owner, (past, 7), AGENT, &unknown);
            // The log hears only this thread, and `once` builds on a thread of its own: this
            // pass is what hears what the builders log, so it must stay.
            let reader = f.store.reader().unwrap();
            let (_, built) = pass(&reader, &inputs, views.jobs()).unwrap();
            let refused = built
                .iter()
                .filter(|(_, _, body)| matches!(body, Err(BuildError::NotFound)))
                .count();
            for made in built {
                let (at, job, body) = made;
                views.offer(job.made(at, body));
            }
            once(&views, views.jobs(), &f.store, &inputs, &mut None).await;
            let shown = holding(&peer.outbox.drain());
            let said = said.text();
            assert_eq!(
                (
                    refused,
                    shown.iter().filter(|(_, _, held)| *held).count(),
                    said.contains("views passed"),
                    said.contains("s3cret"),
                ),
                (
                    1,
                    names.iter().filter(|name| !ROWLESS.contains(name)).count(),
                    true,
                    false
                ),
                "{said}"
            );
        });
    }
}
