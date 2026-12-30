//! A starting Codex agent's terminal title, read as its start is timed and each time the runtime
//! tells it changed or that events were missed, records the agent up once it names the agent's
//! thread, from the process that starts and no other, and pushes the mail queued for it.

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use bazhen_harness::{
    BoxFuture, ChannelPort, HarnessDeps, Output, PushPort, RunError, RunPort, compiled,
};
use bazhen_protocol::agent_events::{AgentExited, AgentProcessAdopted};
use bazhen_protocol::agents::{ExitStatus, LaunchAgentRequest};
use bazhen_protocol::events::RuntimeRefPayload;
use bazhen_store::{AgentChange, AppendError, NewEvent, StoredEvent, Waiting};

use super::*;
use crate::agents::{AgentsDeps, prompts};
use crate::budget::Budget;
use crate::budget::{Machine, roomy};
use crate::hooks::Hooks;
use crate::mail::PushTo;
use crate::readiness::{Source, StoreSource, follow};
use crate::routes::{Shared, Stop};
use crate::terminals::fake::Fake;
use crate::testing::fake::Acts as _;
use crate::testing::fake::recorded_at;
use crate::testing::stub_harness::{StubHarness, pull};
use crate::testing::{TempDir, runtime, within};
use crate::tokens::AgentTokens;
use crate::writer::{Thread, Writer};
use tokio_util::task::TaskTracker;

/// Long enough for any step here, which comes at once or never.
const LIMIT: Duration = Duration::from_secs(10);
/// A deadline no test waits out.
const LATER: Duration = Duration::from_secs(600);
/// The agent's thread, as Codex titles its terminal with it.
const THREAD: &str = "0190a1b2-c3d4-7abc-8def-0123456789ab";

/// What the daemon ran to push mail, each command's argv in order; each run succeeds.
#[derive(Debug, Default)]
struct Ran(StdMutex<Vec<Vec<String>>>);

impl RunPort for Ran {
    fn run<'a>(
        &'a self,
        argv: &'a [String],
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Output, RunError>> {
        self.0.lock().unwrap().push(argv.to_vec());
        Box::pin(std::future::ready(Ok(Output {
            code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
        })))
    }
}

impl PushPort for Ran {
    fn channel(&self) -> Option<&dyn ChannelPort> {
        None
    }
}

/// A Codex agent starting on thread [`THREAD`] in a terminal of the fake runtime, its start
/// recorded, and the daemon serving it with the Codex adapter.
struct Fixture {
    shared: Shared,
    agent: AgentId,
    terminal: TerminalId,
    fake: Arc<Fake>,
    ran: Arc<Ran>,
    stop: CancellationToken,
    _dir: TempDir,
    thread: Option<Thread>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

fn agents_over(
    store: &Writer,
    dir: &TempDir,
    harnesses: bazhen_harness::Harnesses,
    hooks: &Arc<Hooks>,
    fake: &Arc<Fake>,
) -> Agents {
    let run = dir.path().join("run");
    let uid = rustix::process::getuid().as_raw();
    Agents::new(AgentsDeps {
        store: store.clone(),
        terminals: Arc::clone(fake) as Arc<dyn crate::terminals::Terminals>,
        budget: Arc::new(Budget::new(
            100,
            Arc::new(Machine(StdMutex::new(roomy()))),
            Box::new(|_| {}),
        )),
        home: dir.path().join("home").to_string_lossy().into_owned(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        told: crate::testing::told(),
        folders: bazhen_folders::Folders::default(),
        also_told: crate::promised::AlsoTold::default(),
        places: crate::promised::Places::default(),
        harnesses: Arc::new(harnesses),
        run: Arc::new(crate::commands::Commands::new(crate::env::Env::default())),
        worktrees: crate::worktrees::Worktrees::for_test(
            &dir.path().join("home").to_string_lossy(),
        ),
        live: crate::in_force::Live::default(),
        no_hook: None,
        turns: Arc::default(),
        tokens: AgentTokens::new(run.join("agents"), uid, store.clone()),
        prompts: prompts::daemon_prompts(&run, uid),
        login_shell: None,
        hooks: Arc::clone(hooks),
        handing: tokio::sync::mpsc::unbounded_channel().0,
        on_close: crate::promised::OnCloses::default(),
    })
}

fn fixture() -> Fixture {
    let dir = TempDir::new("titles");
    let path = dir.path().join("bazhen.db");
    let (store, thread) =
        crate::writer::start(bazhen_store::Store::open(&path).unwrap(), &path).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join("repo")).unwrap();
    let hooks = Arc::new(Hooks::default());
    let fake = Arc::new(Fake::default());
    // Launched by a harness of the test's under Codex's id, as Codex launches only over its server.
    let launcher = agents_over(
        &store,
        &dir,
        StubHarness::new(pull()).served_as(HarnessId::Codex),
        &hooks,
        &fake,
    );
    let agent = runtime()
        .block_on(launcher.launch(&LaunchAgentRequest {
            idempotency_key: "k-1".to_owned(),
            harness: HarnessId::Codex,
            cwd: "~/repo".to_owned(),
            project: None,
            cols: None,
            rows: None,
            name: None,
            compact_window_tokens: None,
            model: None,
            effort: None,
            permission_mode: None,
            session: None,
            instructions: None,
            launcher: None,
            launcher_digest: None,
            remote: None,
        }))
        .unwrap()
        .agent_id;
    let served = compiled(HarnessDeps {
        new_session_id: Box::new(|| "session-1".to_owned()),
        hook_command: "exec '/state/hook/bazhen-hook'".to_owned(),
        daemon_env: Box::new(|_| None),
        user_env: Box::new(|_| None),
        home: home.to_string_lossy().into_owned(),
        read_file: Box::new(|_| None),
        scan_transcript: Box::new(|_, _| false),
        scan_transcript_back: Box::new(|_, _| false),
        list_dir: Box::new(|_| Vec::new()),
        now_ms: Box::new(|| 0),
        daemon_socket: "/run/b.sock".to_owned(),
        real_path: Arc::new(|path| Some(path.to_owned())),
        agent_cli: None,
    });
    let agents = Arc::new(agents_over(&store, &dir, served, &hooks, &fake));
    let ran = Arc::new(Ran::default());
    let mut shared = Shared::new(&"f".repeat(64), Stop::default(), store)
        .with_hooks(hooks)
        .with_agents(agents);
    shared.push = Some(PushTo(Arc::clone(&ran) as Arc<dyn PushPort>));
    let terminal = shared
        .store
        .reader()
        .unwrap()
        .reads()
        .agent_terminal(agent.as_str())
        .unwrap()
        .unwrap()
        .terminal_id
        .unwrap();
    let f = Fixture {
        shared,
        agent,
        terminal,
        fake,
        ran,
        stop: CancellationToken::new(),
        _dir: dir,
        thread: Some(thread),
    };
    f.write(&format!(
        "UPDATE agent_sessions SET state = 'starting', \
         external_ref = json_set(external_ref, '$.kind', 'codex-thread', '$.id', '{THREAD}') \
         WHERE id = ?"
    ));
    f
}

impl Fixture {
    /// Runs `sql` on the store, its one parameter the agent's id.
    fn write(&self, sql: &str) {
        let (agent, sql) = (self.agent.clone(), sql.to_owned());
        runtime()
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| {
                    w.connection().execute(&sql, [agent.as_str()])?;
                    Ok::<_, AppendError>(())
                })
            }))
            .unwrap()
            .unwrap();
    }

    fn state(&self) -> String {
        let reader = self.shared.store.reader().unwrap();
        reader
            .reads()
            .agent_state(self.agent.as_str())
            .unwrap()
            .unwrap()
    }

    fn reads(&self) -> usize {
        self.fake.state.lock().unwrap().titles_read.len()
    }

    /// Times the agent's start, and reads the titles of the terminals it watches, until the
    /// fixture drops.
    fn follow(&self) {
        self.follow_by(StoreSource::new(self.shared.store.clone()));
    }

    /// The same, the starts it times read through `source`.
    fn follow_by(&self, source: impl Source + 'static) {
        let tracker = TaskTracker::new();
        tracker.spawn(follow(
            self.shared.for_agents.clone(),
            source,
            LATER,
            self.stop.clone(),
        ));
        tracker.spawn(super::follow(
            self.shared.for_agents.clone(),
            self.stop.clone(),
        ));
    }

    fn record(&self, change: AgentChange) {
        let event = NewEvent::Agent {
            agent: self.agent.clone(),
            actor: "system".to_owned(),
            change,
        };
        let recorded = self
            .shared
            .store
            .run(move |store| store.write(|w| w.append(&event)));
        runtime().block_on(recorded).unwrap().unwrap();
    }

    fn queue_mail(&self, body: &str) {
        let (agent, body) = (self.agent.clone(), body.to_owned());
        runtime()
            .block_on(self.shared.store.run(move |store| {
                store.write(|w| w.queue_mail(&agent, bazhen_store::NewMail::human(&body)))
            }))
            .unwrap()
            .unwrap();
    }
}

/// Waits until `done`, for no longer than [`LIMIT`], failing the test if it never is.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + LIMIT;
    while !done() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(done(), "{what}");
}

#[test]
fn records_a_starting_codex_agent_up_once_its_terminal_is_titled_with_its_thread() {
    let f = fixture();
    let state = runtime().block_on(async {
        f.follow();
        until("the title was never read as the start was timed", || {
            f.reads() == 1
        })
        .await;
        f.fake.title(f.terminal.as_str(), THREAD);
        f.shared.hooks.titles.told(&f.terminal);
        until("the agent never came up", || f.state() == "running").await;
        f.state()
    });
    assert_eq!(state, "running");
}

#[test]
fn records_a_codex_agent_up_on_a_title_its_tui_set_before_its_start_was_timed() {
    let f = fixture();
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    let state = runtime().block_on(async {
        f.follow();
        until("the agent never came up", || f.state() == "running").await;
        f.state()
    });
    assert_eq!(state, "running");
}

#[test]
fn reads_a_title_again_that_could_not_be_read_while_its_terminal_still_ran() {
    let f = fixture();
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    f.fake.set(|state| {
        state
            .titles_refused
            .push_back(TerminalError::Unreachable("its holder refused".to_owned()));
    });
    let state = runtime().block_on(async {
        f.follow();
        until("the agent never came up", || f.state() == "running").await;
        f.state()
    });
    assert_eq!((state, f.reads()), ("running".to_owned(), 2));
}

#[test]
fn reads_every_watched_title_again_once_events_were_missed() {
    let f = fixture();
    let state = runtime().block_on(async {
        f.follow();
        until("the title was never read as the start was timed", || {
            f.reads() == 1
        })
        .await;
        f.fake.title_unseen(f.terminal.as_str(), THREAD);
        f.shared.hooks.titles.missed();
        until("the agent never came up", || f.state() == "running").await;
        f.state()
    });
    assert_eq!(state, "running");
}

#[test]
fn records_no_codex_agent_up_on_a_title_another_process_in_its_terminal_set() {
    let f = fixture();
    f.fake.respawn_unseen(f.terminal.as_str());
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    let agents = Arc::clone(f.shared.agents.as_ref().unwrap());
    let watch = Watch {
        agent: f.agent.clone(),
        server: ServerId::own(HarnessId::Codex),
        generation: 0,
        running: false,
    };
    runtime()
        .block_on(read_one(&f.shared, &agents, &f.terminal, &watch))
        .unwrap();
    assert_eq!((f.reads(), f.state()), (1, "starting".to_owned()));
}

#[test]
fn pushes_the_mail_held_for_an_exited_agent_once_its_process_is_found_and_says_it_is_up() {
    let f = fixture();
    let ran = || f.ran.0.lock().unwrap().len();
    let runtime_on = {
        let reader = f.shared.store.reader().unwrap();
        let now = reader.reads().agent_terminal(f.agent.as_str()).unwrap();
        now.unwrap().runtime.unwrap()
    };
    // Found as a respawn the daemon died in left it.
    let again = recorded_at(f.terminal.as_str(), 1);
    let runs_at = RuntimeRefPayload {
        runtime: runtime_on,
        locator: serde_json::from_str(&again.locator).unwrap(),
    };
    f.record(AgentChange::Exited(AgentExited {
        exit: ExitStatus::Unknown,
    }));
    f.queue_mail("hello");
    let held = runtime().block_on(async {
        crate::mail::push_queued(&f.shared, &f.agent);
        until("its pusher never ended", || f.shared.hooks.pushers.idle()).await;
        ran()
    });
    f.record(AgentChange::ProcessAdopted(AgentProcessAdopted {
        runtime_ref: runs_at,
    }));
    let found = f.state();
    f.fake.start_unseen(f.terminal.as_str(), &f.agent, 1);
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    runtime().block_on(async {
        f.follow();
        until("its mail was never pushed", || ran() > 0).await;
    });
    assert_eq!(
        (held, found, f.state(), ran()),
        (0, "starting".to_owned(), "running".to_owned(), 1)
    );
}

#[test]
fn pushes_the_mail_queued_for_a_codex_agent_once_its_title_says_it_is_up() {
    let f = fixture();
    f.queue_mail("hello");
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    let pushed = runtime().block_on(async {
        f.follow();
        until("the agent never came up", || f.state() == "running").await;
        until("its mail was never pushed", || {
            !f.ran.0.lock().unwrap().is_empty()
        })
        .await;
        f.ran.0.lock().unwrap()[0].clone()
    });
    assert_eq!(
        pushed[..4],
        ["codex", "queue", "--thread", THREAD].map(str::to_owned)
    );
}

/// The store, whose starts waiting at boot are read, and no event after them.
struct Unheard(StoreSource);

impl Source for Unheard {
    fn boot(&mut self) -> Result<(u64, Vec<Waiting>), String> {
        self.0.boot()
    }

    fn events(&mut self, _after: u64, _limit: u32) -> Result<Vec<StoredEvent>, String> {
        Err("lost".to_owned())
    }
}

#[test]
fn pushes_the_mail_queued_for_a_codex_agent_though_the_event_that_says_it_is_up_is_lost() {
    let f = fixture();
    f.queue_mail("hello");
    f.fake.title_unseen(f.terminal.as_str(), THREAD);
    let ran = || f.ran.0.lock().unwrap().len();
    // Short, as the push comes at once or never.
    let pushed = runtime().block_on(async {
        f.follow_by(Unheard(StoreSource::new(f.shared.store.clone())));
        until("the agent never came up", || f.state() == "running").await;
        let pushed = until("its mail was never pushed", || ran() > 0);
        tokio::time::timeout(Duration::from_secs(3), pushed).await
    });
    assert_eq!((pushed.is_ok(), ran()), (true, 1));
}

#[test]
fn watches_no_terminal_of_a_start_once_its_agent_has_exited() {
    let f = fixture();
    let titles = Arc::clone(&f.shared.hooks.titles);
    let other = TerminalId::parse("term_0190a1b2c3d47abc8def0123456789ff").unwrap();
    let watch = Watch {
        agent: AgentId::parse("agent_0190a1b2c3d47abc8def0123456789ff").unwrap(),
        server: ServerId::own(HarnessId::Codex),
        generation: 0,
        running: false,
    };
    let due = runtime().block_on(async {
        // Times the start alone, so nothing but the test takes what is due.
        TaskTracker::new().spawn(follow(
            f.shared.for_agents.clone(),
            StoreSource::new(f.shared.store.clone()),
            LATER,
            f.stop.clone(),
        ));
        within(LIMIT, async {
            while titles.next().await.iter().all(|(t, _)| t != &f.terminal) {}
        })
        .await;
        let agent = f.agent.clone();
        f.shared
            .store
            .run(move |store| {
                store.write(|w| {
                    w.append(&NewEvent::Agent {
                        agent,
                        actor: "system".to_owned(),
                        change: AgentChange::Exited(AgentExited {
                            exit: ExitStatus::Exited { code: 0 },
                        }),
                    })
                })
            })
            .await
            .unwrap()
            .unwrap();
        let deadline = tokio::time::Instant::now() + LIMIT;
        loop {
            titles.told(&f.terminal);
            titles.watch(other.clone(), watch.clone());
            let due = within(LIMIT, titles.next()).await;
            if due.iter().all(|(t, _)| t != &f.terminal) || tokio::time::Instant::now() >= deadline
            {
                return due;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert_eq!(due, [(other, watch)]);
}

#[test]
fn keeps_the_terminal_of_an_agent_up_watched_for_its_follow_clock() {
    let f = fixture();
    let titles = Arc::clone(&f.shared.hooks.titles);
    let due = runtime().block_on(async {
        // Times the start alone, so nothing but the test takes what is due.
        TaskTracker::new().spawn(follow(
            f.shared.for_agents.clone(),
            StoreSource::new(f.shared.store.clone()),
            LATER,
            f.stop.clone(),
        ));
        within(LIMIT, async {
            while titles.next().await.iter().all(|(t, _)| t != &f.terminal) {}
        })
        .await;
        let agent = f.agent.clone();
        f.shared
            .store
            .run(move |store| store.write(|w| w.record_ready(&agent, ReadySign::CodexTitle)))
            .await
            .unwrap()
            .unwrap();
        let deadline = tokio::time::Instant::now() + LIMIT;
        loop {
            titles.told(&f.terminal);
            let due = tokio::time::timeout(Duration::from_millis(100), titles.next()).await;
            let due = due.unwrap_or_default();
            let running = due.iter().any(|(t, w)| t == &f.terminal && w.running);
            if running || tokio::time::Instant::now() >= deadline {
                return due;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let watch = Watch {
        agent: f.agent.clone(),
        server: ServerId::own(HarnessId::Codex),
        generation: 0,
        running: true,
    };
    assert_eq!(due, [(f.terminal.clone(), watch)]);
}

#[test]
fn reads_no_title_of_a_running_agents_terminal_and_hands_its_change_to_the_follow_clock() {
    let f = fixture();
    let titles = Arc::clone(&f.shared.hooks.titles);
    let watch = Watch {
        agent: f.agent.clone(),
        server: ServerId::own(HarnessId::Codex),
        generation: 0,
        running: true,
    };
    let reads = runtime().block_on(async {
        // The title reader alone: no start is timed, so nothing else is watched.
        TaskTracker::new().spawn(super::follow(f.shared.for_agents.clone(), f.stop.clone()));
        titles.watch(f.terminal.clone(), watch);
        titles.told(&f.terminal);
        tokio::time::sleep(Duration::from_millis(300)).await;
        f.reads()
    });
    assert_eq!(reads, 0);
}

#[test]
fn reads_again_once_its_agent_is_rebound_the_title_of_a_start_and_not_of_an_agent_up() {
    let f = fixture();
    let due_once_rebound = |running: bool| {
        let titles = Titles::default();
        let watch = Watch {
            agent: f.agent.clone(),
            server: ServerId::own(HarnessId::Codex),
            generation: 0,
            running,
        };
        runtime().block_on(async {
            titles.watch(f.terminal.clone(), watch);
            // What watching it made due.
            within(LIMIT, titles.next()).await;
            titles.rebound(&f.terminal);
            let due = tokio::time::timeout(Duration::from_millis(100), titles.next()).await;
            due.unwrap_or_default()
        })
    };
    let starting = Watch {
        agent: f.agent.clone(),
        server: ServerId::own(HarnessId::Codex),
        generation: 0,
        running: false,
    };
    assert_eq!(
        (due_once_rebound(false), due_once_rebound(true)),
        (vec![(f.terminal.clone(), starting)], vec![])
    );
}

#[test]
fn lets_the_mail_held_at_start_go_once_its_agent_has_exited() {
    let f = fixture();
    let follows = Arc::clone(&f.shared.hooks.follows);
    let titles = Arc::clone(&f.shared.hooks.titles);
    follows.boot(&f.agent);
    let held = runtime().block_on(async {
        TaskTracker::new().spawn(follow(
            f.shared.for_agents.clone(),
            StoreSource::new(f.shared.store.clone()),
            LATER,
            f.stop.clone(),
        ));
        // Readiness is up once it times the agent's start.
        within(LIMIT, async {
            while titles.next().await.iter().all(|(t, _)| t != &f.terminal) {}
        })
        .await;
        let agent = f.agent.clone();
        f.shared
            .store
            .run(move |store| {
                store.write(|w| {
                    w.append(&NewEvent::Agent {
                        agent,
                        actor: "system".to_owned(),
                        change: AgentChange::Exited(AgentExited {
                            exit: ExitStatus::Exited { code: 0 },
                        }),
                    })
                })
            })
            .await
            .unwrap()
            .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while follows.held(&f.agent) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        follows.held(&f.agent)
    });
    assert!(!held);
}
