//! The daemon's one connection to Codex's app-server: the handshake that checks the server is the
//! user's Codex home's, every agent's thread picked up again on each connection, and an agent
//! followed to the thread its terminal's title names (foundation-design §5.8).

use super::launch::{Starts, app_server_address, control_socket, resume_params, server_install};
use super::policy::{self, Admission};
use super::signals::{busy, result_activity, result_model, result_not_loaded};
use super::started::{EXPECTED, Started, home_of, read_refused, read_started};
use super::threads::{matching, read_thread_list, title_prefix};
use super::wire::{field, string};
use super::{AUTO_CONTINUED, INTERRUPTED, Threads, background, lock, on};
use crate::js::Js;
use crate::{
    AgentId, Bound, BoxFuture, ChannelError, ChannelErrorKind, ChannelPort, Endpoint, Followed,
    HarnessActivity, HarnessId, Keyed, LaunchError, Lookup, Observed, Reloaded, Session,
    SessionKey,
};
use bazhen_protocol::agents::{ActivityValue, ExternalRef, ExternalRefKind};
use bazhen_protocol::daemon::CommandSocket;
use bazhen_protocol::names::LauncherName;
use bazhen_protocol::text::{is_js_space, trim};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The threads `thread/list` answers with in one page.
pub(super) const LIST_PAGE: u64 = 50;
/// The most pages a move's first try reads, for a thread the TUI resumed from far back; its
/// retries read only the first, where a thread saved since sorts.
const LIST_PAGES: usize = 40;
/// Why an agent stays where it is when its title can't be followed to one thread.
pub(crate) use crate::UNTRACKED;

/// The Codex home of one app-server, which every clone of it knows as soon as one is told.
#[derive(Clone)]
pub(super) struct Home {
    at: Arc<Mutex<Option<At>>>,
    real_path: Arc<Lookup>,
    /// The launcher whose command starts the server in a home only that command knows; none for
    /// the user's own Codex home, which is known from the beginning.
    through: Option<Arc<Through>>,
}

/// A Codex home, as its clients name it and with its links resolved, which is how a server names
/// its own.
#[derive(Clone)]
struct At {
    path: String,
    real: String,
}

/// A launcher, as its config names it.
struct Through {
    name: LauncherName,
    command: Vec<String>,
    /// The user's own Codex home, which its server may not be in.
    apart_from: String,
}

/// Why the server a launcher's command started isn't used where it is in the user's own Codex home.
const SHARED: &str = "it gave Codex no home of its own, so its agents would share your other \
     Codex agents' account; it must set `CODEX_HOME` to another folder";
/// What it left there, where nothing ran there before.
const LEFT: &str = ". The server it just started in your own Codex home still runs with its \
     settings, and your other Codex agents would join it: `codex app-server daemon stop` stops it";

impl Home {
    pub(super) fn new(path: String, real_path: Arc<Lookup>) -> Self {
        let home = Self {
            at: Arc::default(),
            real_path,
            through: None,
        };
        home.is_at(path);
        home
    }

    /// The home the launcher `name`'s `command` gives Codex, not known yet, and never
    /// `apart_from`, the user's own.
    pub(super) fn through(
        name: LauncherName,
        command: Vec<String>,
        apart_from: String,
        real_path: Arc<Lookup>,
    ) -> Self {
        let through = Through {
            name,
            command,
            apart_from,
        };
        Self {
            at: Arc::default(),
            real_path,
            through: Some(Arc::new(through)),
        }
    }

    fn is_at(&self, path: String) {
        let real = resolved(&*self.real_path, &path);
        *self.known() = Some(At { path, real });
    }

    /// Whether `path` is the user's own Codex home, where a launcher's server may not be: agents
    /// started through the launcher and others would share it, and its account.
    fn shares(&self, path: &str) -> bool {
        let real = |path: &str| resolved(&*self.real_path, path);
        self.through
            .as_ref()
            .is_some_and(|through| real(path) == real(&through.apart_from))
    }

    /// Refuses what needs `cli` where that file isn't there.
    pub(super) fn there(&self, cli: &str) -> Result<(), LaunchError> {
        crate::there(&*self.real_path, cli)
    }

    fn known(&self) -> MutexGuard<'_, Option<At>> {
        self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn path(&self) -> Option<String> {
        self.known().as_ref().map(|at| at.path.clone())
    }

    /// Its server, as `--remote` reaches it, or in words why none is known.
    pub(super) fn remote(&self) -> Result<String, String> {
        self.path()
            .map(|path| app_server_address(&path))
            .ok_or_else(|| match &self.through {
                Some(through) => format!(
                    "the launcher {} hasn't started Codex's server yet",
                    through.name
                ),
                None => "Codex's server isn't known".to_owned(),
            })
    }

    /// Whether it is the home a `codex` run by the daemon itself has.
    pub(super) fn is_own(&self) -> bool {
        self.through.is_none()
    }

    /// The launcher whose command starts its server.
    pub(super) fn launcher(&self) -> Option<LauncherName> {
        self.through.as_ref().map(|through| through.name.clone())
    }

    /// The command that starts its server.
    fn start(&self) -> Vec<String> {
        let command = match &self.through {
            Some(through) => through.command.clone(),
            None => vec!["codex".to_owned()],
        };
        let start = ["app-server", "daemon", "start"].map(str::to_owned);
        command.into_iter().chain(start).collect()
    }
}

/// `path` with every link in it resolved, or as it is when it doesn't exist.
fn resolved(real_path: &Lookup, path: &str) -> String {
    real_path(path).unwrap_or_else(|| path.to_owned())
}

/// The server's version: the token after the client's name in `initialize`'s `userAgent`
/// (`bazhen/0.166.0 (Mac OS 26.7.1; arm64) …`), which has no field for it.
fn server_version(user_agent: &str) -> Option<String> {
    let (name, version) = user_agent.split_once(|c| c == '/' || is_js_space(c))?;
    // The first of them is the slash: the name is the run before it.
    let slash = user_agent.get(name.len()..)?.starts_with('/');
    let version = version
        .split(is_js_space)
        .next()
        .filter(|_| slash && !name.is_empty())?;
    (!version.is_empty()).then(|| version.to_owned())
}

/// The version in `codex --version`'s output (`codex-cli 0.166.0`).
pub(super) fn cli_version(output: &str) -> Option<String> {
    let output = trim(output);
    let (name, version) = output.split_once(is_js_space)?;
    let spaced = output.get(name.len()..)?.starts_with(' ');
    let numbered = version.starts_with(|c: char| c.is_ascii_digit());
    (spaced && numbered && !version.contains(is_js_space)).then(|| version.to_owned())
}

/// A move an agent's title asked for that has bound no thread yet: the prefix the title named,
/// and the one thread it found but couldn't resume.
#[derive(Debug)]
pub(super) struct Move {
    prefix: String,
    thread: Option<String>,
}

/// Codex's [`Session`]. It shares what Codex holds of each thread with the adapter that reads the
/// server's notifications.
pub(super) struct CodexSession {
    /// What every thread it loads is given: this daemon's socket and the `bazhen` serving tools;
    /// and the home its server is in.
    starts: Starts,
    threads: Arc<Mutex<Threads>>,
    /// What Codex's policy last said for each bound agent's work directory, kept for a read that
    /// fails, so an agent's commands keep the socket through a server that won't say.
    admissions: HashMap<String, Admission>,
}

impl CodexSession {
    pub(super) fn new(starts: Starts, threads: Arc<Mutex<Threads>>) -> Self {
        Self {
            starts,
            threads,
            admissions: HashMap::new(),
        }
    }

    /// What Codex's policy means for the socket of a thread in `cwd`, read once for all the
    /// threads in `cwd` one pickup resumes (`read`), or, where Codex won't say, what it said last.
    async fn admission(
        &mut self,
        channel: &dyn ChannelPort,
        cwd: &str,
        read: &mut HashMap<String, Admission>,
    ) -> Admission {
        if self.starts.socket.is_none() {
            return Admission::OPEN;
        }
        if let Some(admission) = read.get(cwd) {
            return admission.clone();
        }
        let admission = match policy::read(channel, Some(cwd)).await.0 {
            unread @ Admission::Withheld(CommandSocket::Unread) => {
                self.admissions.get(cwd).cloned().unwrap_or(unread)
            }
            admission => {
                self.admissions.insert(cwd.to_owned(), admission.clone());
                admission
            }
        };
        read.insert(cwd.to_owned(), admission.clone());
        admission
    }

    /// One resume of `thread` for `agent`, with the config the agent was started with.
    async fn resume(
        &mut self,
        channel: &dyn ChannelPort,
        agent: &Bound,
        thread: &str,
        read: &mut HashMap<String, Admission>,
    ) -> Result<Js, ChannelError> {
        agent
            .launch
            .fitting(HarnessId::Codex)
            .map_err(|err| ChannelError {
                kind: ChannelErrorKind::Refused,
                message: err.to_string(),
            })?;
        let admission = self.admission(channel, &agent.launch.cwd, read).await;
        let params = resume_params(&self.starts, thread, &agent.launch, &admission);
        let result = channel.request("thread/resume", params).await?;
        Ok(Js::parse(result.to_string().as_bytes()).unwrap_or(Js::Null))
    }

    /// What a resume of a bound thread says of it now: a turn the last connection cut off was
    /// continued by the new server if the thread is busy again, and interrupted otherwise. And the
    /// model it is on.
    fn resumed(&self, thread: &str, result: &Js) -> Vec<Keyed> {
        let value = result_activity(result);
        let mut t = lock(&self.threads);
        if t.cut_off.remove(thread) {
            let label = if value.is_some_and(busy) {
                AUTO_CONTINUED
            } else {
                INTERRUPTED
            };
            t.labels.insert(thread.to_owned(), label);
        }
        let activity = value
            .filter(|value| *value != ActivityValue::Idle || !t.failed.contains(thread))
            .map(|value| t.signal(thread, value, None));
        let model = result_model(result).map(|model| on(thread, Observed::Model(model)));
        activity.into_iter().chain(model).collect()
    }

    /// What a thread just resumed has in the background, as its server lists it, for an agent that
    /// may have `moved` there from another thread.
    async fn left(
        &self,
        channel: &dyn ChannelPort,
        thread: &str,
        moved: Option<&str>,
    ) -> Option<Keyed> {
        lock(&self.threads).commands.asked(thread);
        let listed = background::list(thread, channel).await;
        lock(&self.threads).picked_up(thread, listed, moved)
    }

    /// The threads the server lists in up to `pages` pages, newest first; those it listed before
    /// a request failed, if one does.
    async fn listed(channel: &dyn ChannelPort, pages: usize) -> Vec<String> {
        let mut threads = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..pages {
            let params = match cursor.take() {
                None => json!({ "limit": LIST_PAGE }),
                Some(cursor) => json!({ "limit": LIST_PAGE, "cursor": cursor }),
            };
            let Ok(answer) = channel.request("thread/list", params).await else {
                break;
            };
            let page = Js::parse(answer.to_string().as_bytes())
                .map_or_else(Default::default, |answer| read_thread_list(&answer));
            threads.extend(page.threads);
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        threads
    }
}

fn untracked() -> Followed {
    Followed::Untracked {
        detail: UNTRACKED.to_owned(),
    }
}

fn owned(found: Vec<&str>) -> Vec<String> {
    found.into_iter().map(str::to_owned).collect()
}

impl Session for CodexSession {
    fn endpoint(&self) -> Endpoint {
        let home = self.starts.home.path();
        Endpoint {
            address: home.as_deref().map(control_socket),
            start: self.starts.home.start(),
            through: self.starts.home.launcher(),
            install: Some(server_install(&self.starts.home)),
        }
    }

    fn started(&mut self, stdout: &str) -> Result<(), String> {
        if self.starts.home.is_own() {
            return Ok(());
        }
        let Started { home, new } = read_started(stdout).ok_or_else(|| EXPECTED.to_owned())?;
        if self.starts.home.shares(&home) {
            let left = if new { LEFT } else { "" };
            return Err(format!("{SHARED}{left}"));
        }
        self.starts.home.is_at(home);
        Ok(())
    }

    fn refused(&self, stderr: &str) -> Option<String> {
        read_refused(stderr)
    }

    fn kept(&mut self, address: &str) {
        if !self.starts.home.is_own()
            && let Some(home) = home_of(address)
            && !self.starts.home.shares(home)
        {
            self.starts.home.is_at(home.to_owned());
        }
    }

    /// `initialize`, failing on a server for any Codex home but the agents', which the daemon backs
    /// off from and tries again, as the TypeScript daemon did. Each names the version doctor
    /// reports, none included.
    fn handshake<'a>(
        &'a mut self,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Option<String>, ChannelError>> {
        Box::pin(async move {
            let params = json!({
                "clientInfo": { "name": "bazhen", "version": "0" },
                "capabilities": { "experimentalApi": true },
            });
            let answer = channel.request("initialize", params).await?;
            let answer = Js::parse(answer.to_string().as_bytes()).unwrap_or(Js::Null);
            let (Some(found), Some(user_agent)) =
                (string(&answer, "codexHome"), string(&answer, "userAgent"))
            else {
                return Err(ChannelError {
                    kind: ChannelErrorKind::Failed,
                    message: "initialize answered with no codexHome and userAgent".to_owned(),
                });
            };
            let home = &self.starts.home;
            let real = home.known().as_ref().map(|at| at.real.clone());
            if Some(resolved(&*home.real_path, found)) != real {
                let expected = real.unwrap_or_else(|| "one that is known".to_owned());
                return Err(ChannelError {
                    kind: ChannelErrorKind::Failed,
                    message: format!("the app-server belongs to {found}, not {expected}"),
                });
            }
            let version = server_version(user_agent);
            channel.notify("initialized", Value::Null).await?;
            lock(&self.threads).version.clone_from(&version);
            Ok(version)
        })
    }

    /// Only a client that started or resumed a thread hears its events and requests, and a thread
    /// with no client unloads, so every bound thread is resumed, one after another. Each says how
    /// it is as its resume answers, and those picked up say so last of all.
    fn connected<'a>(
        &'a mut self,
        channel: &'a dyn ChannelPort,
        bound: &'a [Bound],
        found: &'a (dyn Fn(Vec<Keyed>) + Sync),
    ) -> BoxFuture<'a, Vec<Keyed>> {
        Box::pin(async move {
            // An agent not bound any more isn't moving either.
            lock(&self.threads)
                .moves
                .retain(|moving, _| bound.iter().any(|b| &b.agent == moving));
            self.admissions
                .retain(|cwd, _| bound.iter().any(|b| &b.launch.cwd == cwd));
            let mut resumed = Vec::new();
            let mut read = HashMap::new();
            for agent in bound {
                let thread = &agent.session.id;
                if let Ok(result) = self.resume(channel, agent, thread, &mut read).await {
                    found(self.resumed(thread, &result));
                    if let Some(left) = self.left(channel, thread, None).await {
                        found(vec![left]);
                    }
                    resumed.push(on(thread, Observed::Resumed));
                }
            }
            resumed
        })
    }

    fn reload<'a>(
        &'a mut self,
        agent: &'a Bound,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Reloaded> {
        Box::pin(async move {
            let thread = &agent.session.id;
            let Ok(result) = self
                .resume(channel, agent, thread, &mut HashMap::new())
                .await
            else {
                return Reloaded::NotYet;
            };
            let mut facts = self.resumed(thread, &result);
            if result_not_loaded(&result) {
                return Reloaded::NotYet;
            }
            facts.extend(self.left(channel, thread, None).await);
            Reloaded::Loaded(facts)
        })
    }

    fn release<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<String, ChannelError>> {
        Box::pin(async move { super::launch::unsubscribe(&session.0, channel).await })
    }

    fn stop<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<(), ChannelError>> {
        Box::pin(async move { super::launch::stop(&session.0, channel).await })
    }

    fn subagents<'a>(
        &'a mut self,
        session: &'a SessionKey,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Result<Vec<SessionKey>, ChannelError>> {
        Box::pin(async move {
            let mut threads = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..LIST_PAGES {
                let page =
                    super::launch::descendants(&session.0, cursor.as_deref(), channel).await?;
                threads.extend(page.threads.into_iter().map(SessionKey));
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            threads.reverse();
            Ok(threads)
        })
    }

    /// A connection ends only when its server exits, and a turn running then ends with it. What
    /// the server held for the connection, its requests and each thread's state, went with it.
    fn disconnected(&mut self) -> Vec<Keyed> {
        let mut t = lock(&self.threads);
        let busy_then: Vec<String> = t
            .activity
            .iter()
            .filter(|(_, activity)| busy(**activity))
            .map(|(thread, _)| thread.clone())
            .collect();
        t.cut_off.extend(busy_then);
        t.activity.clear();
        t.failed.clear();
        t.first_item.clear();
        t.requests.clear();
        t.questions.clear();
        t.asking.clear();
        t.files.clear();
        t.commands.gone()
    }

    fn unserved(&self, bound: &[Bound]) -> Vec<Keyed> {
        let Some(launcher) = self.starts.home.launcher() else {
            return Vec::new();
        };
        let gone = HarnessActivity {
            value: ActivityValue::Unknown,
            detail: Some(format!(
                "the Codex server it was on is gone; respawn it, or launch another agent through \
                 {launcher}, to start the server again"
            )),
            limit: None,
        };
        bound
            .iter()
            .map(|agent| on(&agent.session.id, Observed::Activity(gone.clone())))
            .collect()
    }

    /// The thread a title names: one the server announced, the one an earlier try found, or one
    /// the server lists. Its first try reads many pages, for a thread resumed from far back, and a
    /// retry of the same title only the first, where a thread saved since sorts. The agent is
    /// bound once its new thread is resumed, so nothing the thread says after the move is missed.
    /// A blank title never comes here: ingest reads one as [`Observed::Release`].
    fn follow<'a>(
        &'a mut self,
        agent: &'a Bound,
        candidate: &'a str,
        channel: &'a dyn ChannelPort,
    ) -> BoxFuture<'a, Followed> {
        Box::pin(async move {
            let waited = lock(&self.threads).moves.remove(&agent.agent);
            let Some(prefix) = title_prefix(candidate) else {
                return untracked();
            };
            // Still the same thread, as after `/compact`, or back on it.
            if agent.session.id.starts_with(prefix) {
                return Followed::Bound {
                    session: agent.session.clone(),
                    forked_from: None,
                    facts: Vec::new(),
                };
            }
            let waited = waited.filter(|m| m.prefix == prefix);
            let mut found = owned(matching(
                prefix,
                lock(&self.threads).seen.iter().map(String::as_str),
            ));
            if found.is_empty() {
                found.extend(waited.as_ref().and_then(|m| m.thread.clone()));
            }
            if found.is_empty() {
                let pages = if waited.is_none() { LIST_PAGES } else { 1 };
                let listed = Self::listed(channel, pages).await;
                found = owned(matching(prefix, listed.iter().map(String::as_str)));
            }
            let thread = match found.as_slice() {
                [] => None,
                [thread] => Some(thread.clone()),
                _ => return untracked(),
            };
            if let Some(thread) = &thread
                && let Ok(result) = self
                    .resume(channel, agent, thread, &mut HashMap::new())
                    .await
            {
                let reference = ExternalRef {
                    environment_id: agent.session.environment_id.clone(),
                    kind: ExternalRefKind::CodexThread,
                    id: thread.clone(),
                };
                let mut facts = self.resumed(thread, &result);
                facts.extend(self.left(channel, thread, Some(&agent.session.id)).await);
                return Followed::Bound {
                    session: reference,
                    forked_from: field(&result, "thread")
                        .and_then(|thread| string(thread, "forkedFromId"))
                        .map(str::to_owned),
                    facts,
                };
            }
            let prefix = prefix.to_owned();
            lock(&self.threads)
                .moves
                .insert(agent.agent.clone(), Move { prefix, thread });
            Followed::Pending
        })
    }

    fn may_follow_to(&self, candidate: &str, announced: &SessionKey) -> bool {
        title_prefix(candidate).is_some_and(|prefix| announced.0.starts_with(prefix))
    }

    fn settled(&mut self, agent: &AgentId) {
        lock(&self.threads).moves.remove(agent);
    }
}

#[cfg(test)]
mod tests;
