//! Shells on a terminal runtime in memory, over a store of their own, for the tests of the shells
//! and of what serves them. Nothing here panics: what can fail answers why, and a test unwraps it.

use std::sync::{Arc, Mutex};

use bazhen_protocol::events::TerminalOpened;
use bazhen_protocol::ids::{AgentId, TerminalId};
use bazhen_protocol::shells::{OpenShellRequest, ShellReport, TuiTheme};
use bazhen_protocol::theme::{ChooseThemeRequest, Theme};
use bazhen_store::{Actor, NewEvent, ShellRow, TerminalChange};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::integration::Integration;
use super::{RUNTIME, ShellError, Shells, ShellsDeps};
use crate::budget::{Budget, Machine, roomy};
use crate::terminals::fake::Fake;
use crate::testing::{Failed, TempDir};
use crate::writer::Writer;

/// What new shells report their lines with in a test, where nothing is written to either.
pub fn integration() -> Integration {
    Integration {
        hook: "/state/hook/bazhen-hook".to_owned(),
        dir: "/state/shell-integration".to_owned(),
    }
}

pub fn opening(key: &str) -> OpenShellRequest {
    OpenShellRequest {
        idempotency_key: key.to_owned(),
        linked_agent_id: None,
        cwd: None,
        cols: None,
        rows: None,
    }
}

pub fn beside(key: &str, agent: &AgentId) -> OpenShellRequest {
    OpenShellRequest {
        linked_agent_id: Some(agent.clone()),
        ..opening(key)
    }
}

pub fn choosing(key: &str, look: TuiTheme) -> ChooseThemeRequest {
    ChooseThemeRequest {
        idempotency_key: key.to_owned(),
        theme: match look {
            TuiTheme::Light => Theme::Light,
            TuiTheme::Dark => Theme::Dark,
        },
    }
}

/// Shells on a fake runtime whose user's shell is zsh, over a store of their own.
pub struct Harness {
    pub shells: Arc<Shells>,
    pub fake: Fake,
    pub store: Writer,
    pub(crate) home: String,
    pub dir: TempDir,
    thread: Option<crate::writer::Thread>,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness").finish_non_exhaustive()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            thread.finish();
        }
    }
}

/// Shells of a daemon that may have `max` terminals, told to report with `integration`.
fn shells_on(
    fake: &Fake,
    store: &Writer,
    home: &str,
    max: u64,
    integration: Option<Integration>,
) -> Shells {
    Shells::new(ShellsDeps {
        reports_waiting: 16,
        turns: Arc::default(),
        store: store.clone(),
        terminals: Arc::new(fake.clone()),
        budget: Arc::new(Budget::new(
            max,
            Arc::new(Machine(Mutex::new(roomy()))),
            Box::new(|_| {}),
        )),
        home: home.to_owned(),
        shell: "/bin/zsh".to_owned(),
        socket: "/run/b.sock".to_owned(),
        tracker: TaskTracker::new(),
        stop: CancellationToken::new(),
        integration,
    })
}

impl Harness {
    /// Shells of a daemon that may have `max` terminals, new ones told to report with
    /// `integration`.
    ///
    /// # Errors
    ///
    /// Making the directory, or opening the store.
    pub fn try_new(max: u64, integration: Option<Integration>) -> Result<Self, Failed> {
        let dir = TempDir::try_new("shells")?;
        let path = dir.path().join("bazhen.db");
        let (store, thread) = crate::writer::start(bazhen_store::Store::open(&path)?, &path)?;
        let home = dir.path().join("home");
        std::fs::create_dir(&home)?;
        let home = home.to_string_lossy().into_owned();
        let fake = Fake::default();
        Ok(Self {
            shells: Arc::new(shells_on(&fake, &store, &home, max, integration)),
            fake,
            store,
            home,
            dir,
            thread: Some(thread),
        })
    }

    /// Other shells over the same store and runtime, as a daemon started again would run, with
    /// new shells told to report with `integration`.
    pub fn again(&self, integration: Option<Integration>) -> Shells {
        shells_on(&self.fake, &self.store, &self.home, 100, integration)
    }

    /// The token the shell `id` names was told to report with, if any.
    ///
    /// # Errors
    ///
    /// The runtime runs no such terminal.
    pub fn try_token_of(&self, id: &str) -> Result<Option<String>, Failed> {
        let spec = self.fake.try_spec_of(id)?;
        Ok(spec.env.get("BAZHEN_SHELL_TOKEN").cloned())
    }

    /// # Errors
    ///
    /// What the shells refuse an opening with.
    pub async fn open(&self, key: &str) -> Result<String, ShellError> {
        self.shells
            .open(&opening(key), None)
            .await
            .map(|opened| opened.terminal_id.as_str().to_owned())
    }

    /// # Errors
    ///
    /// The store can't be read.
    pub fn try_shell(&self, id: &str) -> Result<Option<ShellRow>, Failed> {
        Ok(self.store.reader()?.reads().shell(id)?)
    }

    /// The last line the shell `id` names reported.
    ///
    /// # Errors
    ///
    /// The store can't be read.
    pub fn try_last_command(&self, id: &str) -> Result<Option<String>, Failed> {
        Ok(self.store.reader()?.reads().last_shell_command(id)?)
    }

    /// Records `change` of the shell `id` names, as the system would.
    pub(crate) async fn try_mark(&self, id: &str, change: TerminalChange) -> Result<(), Failed> {
        let id = TerminalId::parse(id).ok_or_else(|| format!("{id} isn't a terminal's id"))?;
        self.shells.record(&id, Actor::System, change).await?;
        Ok(())
    }

    /// Has shells opened from now on look as `look`, and none that runs.
    pub(crate) async fn try_looks(&self, look: TuiTheme) -> Result<(), Failed> {
        self.shells
            .write(move |w| Ok(w.use_page_look(look)?))
            .await?;
        Ok(())
    }

    /// The holder of the shell `id` names has gone, as reconciliation records it.
    async fn lose(&self, id: &str) -> Result<(), Failed> {
        self.fake.set(|state| {
            state.running.remove(id);
        });
        self.try_mark(id, TerminalChange::Lost).await
    }

    /// A shell opened in `theme` whose holder has gone, as reconciliation records it.
    ///
    /// # Errors
    ///
    /// The shell refused, or the store.
    pub async fn try_lost(&self, theme: TuiTheme) -> Result<String, Failed> {
        self.try_looks(theme).await?;
        let id = self.open("lost").await?;
        self.lose(&id).await?;
        Ok(id)
    }

    /// A lost shell, opened with the integration on, whose integration reported `line` first, and
    /// the token it reported with.
    ///
    /// # Errors
    ///
    /// The shell refused, one opened with no integration, or its report refused.
    pub async fn try_lost_reporting(&self, line: Option<&str>) -> Result<(String, String), Failed> {
        let id = self.open("lost").await?;
        let token = self.try_token_of(&id)?.ok_or("the shell has no token")?;
        if let Some(line) = line {
            let report = ShellReport {
                token: token.clone(),
                at: 1,
                command: Some(line.to_owned()),
            };
            self.shells.report(&id, report).await?;
        }
        self.lose(&id).await?;
        Ok((id, token))
    }

    /// A shell the store records opening on the holder runtime, which the runtime started
    /// nothing for.
    ///
    /// # Errors
    ///
    /// The store can't be written.
    pub async fn try_opening_unanswered(&self) -> Result<String, Failed> {
        let opened = self.store.run(|store| {
            store.write(|w| {
                let terminal = w.mint_terminal()?;
                w.append(&NewEvent::Terminal {
                    terminal: terminal.clone(),
                    actor: Actor::User,
                    change: TerminalChange::Opened(TerminalOpened {
                        environment_id: w.local_environment()?,
                        cwd: "/".to_owned(),
                        linked_agent_id: None,
                        theme: None,
                        restart_of: None,
                        runtime: Some(RUNTIME.to_owned()),
                    }),
                })?;
                Ok::<_, bazhen_store::AppendError>(terminal.as_str().to_owned())
            })
        });
        Ok(opened.await??)
    }
}
