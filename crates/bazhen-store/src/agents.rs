//! What the daemon reads of agents to tell who called it: an agent by its token's hash, one known
//! by its id alone, a Codex agent by its thread, and the terminals whose processes a caller may
//! run under. And what a launch reads and writes beside its events: the names agents hold, and
//! each start's token. And a rename, once per key.

use std::collections::BTreeMap;

use bazhen_core::server::ServerId;
use bazhen_protocol::agent_events::AgentRenamed;
use bazhen_protocol::agents::{
    AgentCommandResponse, ExternalRef, ExternalRefKind, HarnessId, LauncherStarted, PermissionMode,
    RemoteWork,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::names::{
    Effort, LABELS_MAX_BYTES, LabelWord, LauncherName, ModelName, default_name_base,
};
use bazhen_protocol::shells::TuiTheme;
use rusqlite::OptionalExtension as _;
use serde::Serialize;

use crate::Store;
use crate::agent_events::AgentChange;
use crate::events::{AppendError, NewEvent, OnceError, Reads, Writer};
use crate::prompts::Prompt;
use crate::terminals::OPEN_STATES;

/// The states an agent has ended in, which no rename changes.
pub(crate) const ENDED: [&str; 2] = ["closed", "failed"];

/// What an agent was launched with, and the harness session it is on: what starting it again
/// starts it with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLaunch {
    pub harness: HarnessId,
    pub project: String,
    /// The directory it was launched in, as resolved.
    pub cwd: String,
    /// Its name now, which a start gives its harness; none for an agent from before names.
    pub name: Option<String>,
    /// What the layer that launched it labelled it with.
    pub labels: BTreeMap<LabelWord, LabelWord>,
    /// The hash of the prompt its last start gave it, when a start recorded one.
    pub prompt_hash: Option<String>,
    /// The compaction window every start gives it; none for the harness's own.
    pub compact_window_tokens: Option<u32>,
    /// The model every start gives it; none for the harness's own.
    pub model: Option<ModelName>,
    /// The effort every start gives it; none for the harness's own.
    pub effort: Option<Effort>,
    /// What every start lets it do unasked; none for the harness's own setting.
    pub permission_mode: Option<PermissionMode>,
    /// The launcher every start goes through; none for the harness's own command.
    pub launcher: Option<LauncherName>,
    /// Where it works, when that isn't this computer.
    pub remote: Option<RemoteWork>,
    /// The harness session it is bound to, once one is.
    pub external_ref: Option<ExternalRef>,
    /// Where that session keeps its conversation, as one of its hooks reported it.
    pub transcript: Option<String>,
    /// The theme its terminal was last drawn for, once it has a terminal that was.
    pub theme: Option<TuiTheme>,
}

impl AgentLaunch {
    /// The server every start of it goes over, for a harness that runs one.
    #[must_use]
    pub fn server(&self) -> ServerId {
        ServerId::of(self.harness, self.launcher.clone())
    }
}

/// A stored word, such as a state or an id, read as the protocol's type for it.
pub(crate) fn word<T: serde::de::DeserializeOwned>(text: String) -> Result<T, serde_json::Error> {
    serde_json::from_value(serde_json::Value::String(text))
}

/// Where `prompt`'s parts begin, as its row keeps them.
fn kept_starts(prompt: &Prompt) -> rusqlite::Result<Option<String>> {
    prompt
        .starts()
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

/// A terminal not yet ended that a runtime holds, as its row records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveTerminal {
    /// `agent` or `shell`.
    pub kind: String,
    pub agent_id: Option<String>,
    /// Where its runtime keeps it, as the JSON text the runtime recorded.
    pub locator: String,
    /// An agent's terminal whose respawn is asked for and not yet recorded: its runtime may run
    /// the new process already, while `locator` still names the one that exited.
    pub respawning: bool,
}

pub(crate) const LAST_FAILURE: &str = "SELECT payload FROM events
     WHERE entity_type = 'agent' AND entity_id = ? AND type = 'agent.failed' ORDER BY id DESC LIMIT 1";

impl Reads<'_> {
    /// The agent whose current token hashes to `hash`, unless it has ended.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_by_token_hash(self, hash: &str) -> rusqlite::Result<Option<String>> {
        self.first(
            "SELECT id FROM agent_sessions WHERE token_hash = ? AND state NOT IN ('closed', 'failed')",
            hash,
        )
    }

    /// Whether the agent ran from before agents had tokens, no start has given it one since, and
    /// it hasn't ended.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_untokened(self, agent_id: &str) -> rusqlite::Result<bool> {
        let untokened: Option<i64> = self.first(
            "SELECT untokened FROM agent_sessions WHERE id = ? AND state NOT IN ('closed', 'failed')",
            agent_id,
        )?;
        Ok(untokened == Some(1))
    }

    /// The agents starting or running now, by id, oldest first, as the state lists them: those an
    /// environment refreshed now reaches only once they start again.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn live_agents(self) -> rusqlite::Result<Vec<String>> {
        let mut rows = self.0.prepare(
            "SELECT id FROM agent_sessions WHERE state IN ('starting', 'running')
             ORDER BY created_event_id, id",
        )?;
        rows.query_map((), |row| row.get(0))?.collect()
    }

    /// Whether an agent has had a session on this server, even one since closed.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn has_served(self, server: &ServerId) -> rusqlite::Result<bool> {
        let launcher = server.launcher.as_ref().map(LauncherName::as_str);
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_sessions WHERE harness = ? AND launcher IS ?
               AND external_ref IS NOT NULL)",
            (server.harness.as_str(), launcher),
            |row| row.get(0),
        )
    }

    /// The agents `server` serves, by id: each starting or running on a session of its, which it
    /// picks up on every new connection. One started through a launcher is on that one's server,
    /// never on the harness's own.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn served_agents(self, server: &ServerId) -> rusqlite::Result<Vec<String>> {
        let launcher = server.launcher.as_ref().map(LauncherName::as_str);
        let mut rows = self.0.prepare(
            "SELECT id FROM agent_sessions WHERE harness = ? AND launcher IS ?
               AND state IN ('starting', 'running') AND external_ref IS NOT NULL ORDER BY id",
        )?;
        rows.query_map((server.harness.as_str(), launcher), |row| row.get(0))?
            .collect()
    }

    /// The one agent of `harness` on the session `session` names, by id, whichever of the harness's
    /// servers it is on; none where two are, so nothing meant for one reaches the other.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn served_on(self, harness: HarnessId, session: &str) -> rusqlite::Result<Option<String>> {
        let ids = self.served_by(harness, session)?;
        Ok(<[String; 1]>::try_from(ids).ok().map(|[id]| id))
    }

    /// Every agent of `harness` on the session `session` names, by id, whichever of the harness's
    /// servers each is on: none, one, or more than one, which [`Self::served_on`] can't tell apart.
    /// A session is one of the kind the harness binds by: an agent of `harness` whose ref is of
    /// another kind is on none.
    ///
    /// `bazhen-access`'s `identity.rs` takes who a Codex tool call is from this, so
    /// a change to which rows it admits is a change to that guard.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn served_by(self, harness: HarnessId, session: &str) -> rusqlite::Result<Vec<String>> {
        let mut rows = self.0.prepare(
            "SELECT id FROM agent_sessions WHERE harness = ? AND state IN ('starting', 'running')
               AND json_extract(external_ref, '$.kind') = ?
               AND json_extract(external_ref, '$.id') = ? ORDER BY id",
        )?;
        rows.query_map(
            (harness.as_str(), harness.session_kind().as_str(), session),
            |row| row.get(0),
        )?
        .collect()
    }

    /// The agents of [`Self::served_by`] on `server`. Two servers know one session where
    /// two launchers' commands give the harness one home, and each tells the daemon of it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn served_there(self, server: &ServerId, session: &str) -> rusqlite::Result<Vec<String>> {
        let there = self.served_agents(server)?;
        let mut ids = self.served_by(server.harness, session)?;
        ids.retain(|id| there.contains(id));
        Ok(ids)
    }

    /// The agents that hold the harness session `session` names, by id: each bound to it that
    /// isn't closed or failed, since an exited or lost agent is started again on the session it
    /// is bound to. One whose launch picked a session on another computer holds that one before it
    /// is bound to any.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn session_holders(self, session: &ExternalRef) -> rusqlite::Result<Vec<String>> {
        self.holders_of(session.kind, &session.id)
    }

    /// The same, of the session of kind `kind` with id `id`, in whatever environment.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn holders_of(self, kind: ExternalRefKind, id: &str) -> rusqlite::Result<Vec<String>> {
        let kind = serde_json::to_value(kind)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        let mut rows = self.0.prepare(
            "SELECT id FROM agent_sessions WHERE state NOT IN ('closed', 'failed')
               AND ((json_extract(external_ref, '$.kind') = ?1
                   AND json_extract(external_ref, '$.id') = ?2)
                 OR (external_ref IS NULL AND json_extract(remote, '$.session') = ?2)) ORDER BY id",
        )?;
        rows.query_map((kind.as_str(), id), |row| row.get(0))?
            .collect()
    }

    /// Whether `agent` was ever bound to the harness session `id`.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn had_session(self, agent: &AgentId, id: &str) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM events WHERE entity_type = 'agent' AND entity_id = ?
               AND json_extract(payload, '$.externalRef.id') = ?)",
            [agent.as_str(), id],
            |row| row.get(0),
        )
    }

    /// The agent's state, or `None` for an agent the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_state(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.first("SELECT state FROM agent_sessions WHERE id = ?", agent_id)
    }

    /// The project the agent was launched in, or `None` for an agent the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_project(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.first("SELECT project FROM agent_sessions WHERE id = ?", agent_id)
    }

    /// What the agent was launched with and the session it is on, or `None` for an agent the
    /// store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, or a row no launch could have written.
    pub fn agent_launch(self, agent_id: &str) -> rusqlite::Result<Option<AgentLaunch>> {
        self.0
            .query_row(
                "SELECT a.harness, a.project, a.cwd, a.name,
                   (SELECT json_group_object(key, value) FROM agent_labels WHERE agent_id = a.id),
                   a.prompt_hash,
                   a.compact_window, a.external_ref, a.transcript, t.theme, a.model,
                   a.permission_mode, a.launcher, a.effort, a.remote
                 FROM agent_sessions a LEFT JOIN terminals t ON t.id = a.terminal_id
                 WHERE a.id = ?",
                [agent_id],
                |row| {
                    use rusqlite::types::Type;
                    let unreadable = |i: usize, kind: Type, what: &str| {
                        rusqlite::Error::FromSqlConversionFailure(
                            i,
                            kind,
                            format!("{what} isn't one a launch records").into(),
                        )
                    };
                    let compact: Option<i64> = row.get(6)?;
                    let external_ref: Option<String> = row.get(7)?;
                    let harness: HarnessId =
                        word(row.get(0)?).map_err(|_| unreadable(0, Type::Text, "its harness"))?;
                    Ok(AgentLaunch {
                        harness,
                        project: row.get(1)?,
                        cwd: row.get(2)?,
                        name: row.get(3)?,
                        labels: serde_json::from_str(&row.get::<_, String>(4)?)
                            .map_err(|_| unreadable(4, Type::Text, "its labels"))?,
                        prompt_hash: row.get(5)?,
                        compact_window_tokens: compact
                            .map(|n| {
                                u32::try_from(n).map_err(|_| {
                                    unreadable(6, Type::Integer, "its compaction window")
                                })
                            })
                            .transpose()?,
                        external_ref: external_ref
                            .map(|text| {
                                serde_json::from_str(&text)
                                    .map_err(|_| unreadable(7, Type::Text, "its harness session"))
                            })
                            .transpose()?,
                        transcript: row.get(8)?,
                        model: row
                            .get::<_, Option<String>>(10)?
                            .map(|m| {
                                ModelName::parse(&m)
                                    .ok_or_else(|| unreadable(10, Type::Text, "its model"))
                            })
                            .transpose()?,
                        effort: row
                            .get::<_, Option<String>>(13)?
                            .map(|e| {
                                Effort::parse(&e)
                                    .ok_or_else(|| unreadable(13, Type::Text, "its effort"))
                            })
                            .transpose()?,
                        remote: row
                            .get::<_, Option<String>>(14)?
                            .map(|text| {
                                serde_json::from_str(&text)
                                    .map_err(|_| unreadable(14, Type::Text, "where it works"))
                            })
                            .transpose()?,
                        permission_mode: row
                            .get::<_, Option<String>>(11)?
                            .map(|m| {
                                PermissionMode::parse(&m)
                                    .filter(|mode| mode.fits(harness))
                                    .ok_or_else(|| {
                                        unreadable(11, Type::Text, "its permission mode")
                                    })
                            })
                            .transpose()?,
                        launcher: row
                            .get::<_, Option<String>>(12)?
                            .map(|name| {
                                LauncherName::parse(&name)
                                    .ok_or_else(|| unreadable(12, Type::Text, "its launcher"))
                            })
                            .transpose()?,
                        theme: row
                            .get::<_, Option<String>>(9)?
                            .map(|text| {
                                TuiTheme::parse(&text).ok_or_else(|| {
                                    unreadable(9, Type::Text, "its terminal's theme")
                                })
                            })
                            .transpose()?,
                    })
                },
            )
            .optional()
    }

    /// Whether the agent works on another computer, so its folder here says nothing of its work;
    /// `false` for one the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn works_elsewhere(self, agent_id: &str) -> rusqlite::Result<bool> {
        let sql = "SELECT remote IS NOT NULL FROM agent_sessions WHERE id = ?";
        Ok(self.first(sql, agent_id)?.unwrap_or(false))
    }

    /// The directory the agent was launched in, as resolved: where a shell linked to it opens.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_cwd(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.first("SELECT cwd FROM agent_sessions WHERE id = ?", agent_id)
    }

    /// The directory the agent was launched in, and what it is named.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_place(self, agent_id: &str) -> rusqlite::Result<Option<(String, Option<String>)>> {
        let sql = "SELECT cwd, name FROM agent_sessions WHERE id = ?";
        self.0
            .query_row(sql, [agent_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
    }

    /// Whether an agent was ever launched in `folder` or below it, and whether one ever ran there.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn used_folder(self, folder: &str) -> rusqlite::Result<UsedFolder> {
        // A terminal has a locator once its runtime said it runs, and keeps it.
        self.0.query_row(
            "SELECT count(*) > 0, coalesce(max(EXISTS (
                 SELECT 1 FROM terminals
                  WHERE agent_session_id = a.id AND locator IS NOT NULL)), 0)
               FROM agent_sessions a
              WHERE cwd = ?1 OR substr(cwd, 1, length(?1) + 1) = ?1 || '/'",
            [folder],
            |row| {
                Ok(UsedFolder {
                    known: row.get(0)?,
                    ran: row.get(1)?,
                })
            },
        )
    }

    /// Who is in `folder` or below it, that of the agents named `name`: each agent launched there or
    /// of that name that isn't closed or failed, by name, as it can be resumed, then each open shell
    /// that opened there or was last seen there.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn who_is_in(self, folder: &str, name: &str) -> rusqlite::Result<InFolder> {
        let below =
            |cwd: &str| format!("({cwd} = ?1 OR substr({cwd}, 1, length(?1) + 1) = ?1 || '/')");
        let listed = |sql: &str, of: &[&str]| -> rusqlite::Result<Vec<String>> {
            let mut found = self.0.prepare(sql)?;
            let found = found.query_map(rusqlite::params_from_iter(of), |row| row.get(0))?;
            found.collect()
        };
        Ok(InFolder {
            agents: listed(
                &format!(
                    "SELECT coalesce(name, id) FROM agent_sessions
                      WHERE ({} OR name = ?2) AND state NOT IN ('closed', 'failed')
                      ORDER BY created_event_id",
                    below("cwd")
                ),
                &[folder, name],
            )?,
            shells: listed(
                &format!(
                    "SELECT coalesce(name, id) FROM terminals
                      WHERE kind = 'shell' AND state IN {OPEN_STATES} AND ({} OR {})
                      ORDER BY created_event_id",
                    below("cwd"),
                    below("current_cwd")
                ),
                &[folder],
            )?,
        })
    }

    /// The folder below `folder` that an agent was last launched in.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn last_cwd_below(self, folder: &str) -> rusqlite::Result<Option<String>> {
        self.first(
            "SELECT cwd FROM agent_sessions WHERE substr(cwd, 1, length(?1) + 1) = ?1 || '/'
              ORDER BY created_event_id DESC LIMIT 1",
            folder,
        )
    }

    /// Whether `agent_id` was told Bazhen's words for agents at work: all but a Minimal one, which is
    /// told a few others at most, and one on another computer.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn told_words(self, agent_id: &str) -> rusqlite::Result<bool> {
        let told = self
            .0
            .query_row(
                "SELECT told FROM agent_prompts WHERE agent_id = ?",
                [agent_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(told.unwrap_or(true))
    }

    /// The prompt `agent_id` was given at its launch, in its parts; `None` for an agent launched
    /// before prompts were kept, or that the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn kept_prompt(self, agent_id: &str) -> rusqlite::Result<Option<Prompt>> {
        self.0
            .query_row(
                "SELECT text, parts FROM agent_prompts WHERE agent_id = ?",
                [agent_id],
                |row| {
                    // Parts that aren't text are as unreadable as any other.
                    let starts = row.get::<_, Option<String>>(1).ok().flatten();
                    Ok(Prompt::kept(row.get(0)?, starts.as_deref()))
                },
            )
            .optional()
    }

    /// The prompt `agent_id` was given at its launch, when the core didn't compose it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn given_prompt(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        self.first(
            "SELECT text FROM agent_prompts WHERE agent_id = ?",
            agent_id,
        )
    }

    /// Whether a person started an agent through the launcher `digest` is of, the last time a
    /// person started that agent.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn person_started_launcher(self, digest: &str) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_sessions WHERE launcher_digest = ?)",
            [digest],
            |row| row.get(0),
        )
    }

    /// Whether a person started an agent through the launcher `name` as `digest` has it, or only
    /// as it was before.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn launcher_started(
        self,
        name: &LauncherName,
        digest: &str,
    ) -> rusqlite::Result<LauncherStarted> {
        if self.person_started_launcher(digest)? {
            return Ok(LauncherStarted::Yes);
        }
        let before: bool = self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM agent_sessions
             WHERE launcher = ? AND launcher_digest IS NOT NULL)",
            [name.as_str()],
            |row| row.get(0),
        )?;
        Ok(if before {
            LauncherStarted::Changed
        } else {
            LauncherStarted::No
        })
    }

    /// Whether agent `by` closed `agent`: it asked for the close, or finished one asked for before
    /// it. The asking counts by itself, since a close whose terminal ends first is recorded done by
    /// the daemon, whoever asked for it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn closed_by(self, agent: &AgentId, by: &AgentId) -> rusqlite::Result<bool> {
        self.0.query_row(
            "SELECT EXISTS (SELECT 1 FROM events
               WHERE entity_type = 'agent' AND entity_id = ? AND actor = ?
                 AND type IN ('agent.closing', 'agent.closed'))",
            [agent.as_str(), by.as_str()],
            |row| row.get(0),
        )
    }

    /// The agent `reference` names: by its id, any agent the store knows; by its name, the one
    /// not ended that holds it. `None` for one it names no agent by.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn resolve_agent(self, reference: &str) -> rusqlite::Result<Option<String>> {
        if AgentId::parse(reference).is_some() {
            return Ok(self.agent_state(reference)?.map(|_| reference.to_owned()));
        }
        self.live_agent_named(reference)
    }

    /// The agent's name, if it has one, and its state; `None` for an agent the store doesn't know.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_name_and_state(
        self,
        agent_id: &str,
    ) -> rusqlite::Result<Option<(Option<String>, String)>> {
        let mut rows = self
            .0
            .prepare("SELECT name, state FROM agent_sessions WHERE id = ?")?;
        let mut found = rows.query([agent_id])?;
        found
            .next()?
            .map(|row| Ok((row.get(0)?, row.get(1)?)))
            .transpose()
    }

    /// The name the agent was launched with, whatever it was renamed to since; `None` for one that
    /// had none, or that the store doesn't know. Its launch's event stays for as long as it does.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn launched_name(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        let name: Option<Option<String>> = self.first(
            "SELECT json_extract(e.payload, '$.name')
             FROM agent_sessions a JOIN events e ON e.id = a.created_event_id WHERE a.id = ?",
            agent_id,
        )?;
        Ok(name.flatten())
    }

    /// The agent not ended that holds `name`, ignoring case.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn live_agent_named(self, name: &str) -> rusqlite::Result<Option<String>> {
        self.first(
            "SELECT id FROM agent_sessions
             WHERE name = ? COLLATE NOCASE AND state NOT IN ('closed', 'failed')",
            name,
        )
    }

    /// The default name a new agent takes in `project`, or in `cwd` where that is empty, and its
    /// number: the first after the last one given under its base that no agent not ended holds.
    /// Read and recorded in one transaction, by the launch that records it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn next_default_name(self, project: &str, cwd: &str) -> rusqlite::Result<(String, u64)> {
        let base = default_name_base(project, cwd);
        let last: Option<i64> =
            self.first("SELECT last FROM agent_name_counters WHERE base = ?", &base)?;
        let mut ordinal = last.map_or(0, |last| u64::try_from(last).unwrap_or(0));
        loop {
            ordinal = ordinal.saturating_add(1);
            let name = format!("{base}-{ordinal}");
            if self.live_agent_named(&name)?.is_none() {
                return Ok((name, ordinal));
            }
        }
    }

    /// The hash of the agent's current token, or `None` for one that has none.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_token_hash(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        let hash: Option<Option<String>> = self.first(
            "SELECT token_hash FROM agent_sessions WHERE id = ?",
            agent_id,
        )?;
        Ok(hash.flatten())
    }

    /// Why the agent's last failure says it failed, when its event is kept and says why.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn agent_failure_detail(self, agent_id: &str) -> rusqlite::Result<Option<String>> {
        let payload: Option<String> = self.first(LAST_FAILURE, agent_id)?;
        Ok(payload
            .and_then(|payload| bazhen_json::from_slice(payload.as_bytes()).ok())
            .and_then(|payload| payload.get("detail")?.as_str().map(str::to_owned)))
    }

    /// Every terminal not yet ended that a runtime holds, a lost one included: what ran it isn't
    /// proved gone. A respawn leaves its agent starting on its exited terminal from when it is
    /// asked for until its new process is recorded, rejected or settled, and nothing else does.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn live_terminals(self) -> rusqlite::Result<Vec<LiveTerminal>> {
        let mut rows = self.0.prepare(
            "SELECT t.kind, t.agent_session_id, t.locator,
               COALESCE(t.state = 'exited' AND a.state = 'starting' AND a.terminal_id = t.id, 0)
             FROM terminals t LEFT JOIN agent_sessions a ON a.id = t.agent_session_id
             WHERE t.state NOT IN ('closed', 'failed') AND t.locator IS NOT NULL",
        )?;
        rows.query_map((), |row| {
            Ok(LiveTerminal {
                kind: row.get(0)?,
                agent_id: row.get(1)?,
                locator: row.get(2)?,
                respawning: row.get(3)?,
            })
        })?
        .collect()
    }

    fn first<T: rusqlite::types::FromSql>(
        self,
        sql: &str,
        key: &str,
    ) -> rusqlite::Result<Option<T>> {
        let mut rows = self.0.prepare(sql)?;
        let mut found = rows.query([key])?;
        found.next()?.map(|row| row.get(0)).transpose()
    }
}

/// Who is in a folder, by name, or by id where one has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InFolder {
    pub agents: Vec<String>,
    pub shells: Vec<String>,
}

/// How agents used a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedFolder {
    /// Whether one was ever launched there, started or not.
    pub known: bool,
    pub ran: bool,
}

impl Writer<'_> {
    /// Makes `hash` the agent's token's, which takes the place of the last at once: the start it
    /// was minted for may call before that start returns.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn note_agent_token(&self, agent_id: &str, hash: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE agent_sessions SET token_hash = ? WHERE id = ?",
            (hash, agent_id),
        )?;
        Ok(())
    }

    /// A start of the agent's own went ahead on a token: its bare id no longer names it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn kept_agent_token(&self, agent_id: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE agent_sessions SET untokened = 0 WHERE id = ?",
            [agent_id],
        )?;
        Ok(())
    }

    /// Keeps `prompt` as the one `agent_id` was given at its launch, for its restarts.
    ///
    /// # Errors
    ///
    /// `SQLite`'s, a foreign key's for an agent not recorded among them.
    pub fn give_prompt(&self, agent_id: &str, prompt: impl Into<Prompt>) -> rusqlite::Result<()> {
        let prompt = prompt.into();
        let starts = kept_starts(&prompt)?;
        self.connection().execute(
            "INSERT INTO agent_prompts (agent_id, text, parts) VALUES (?, ?, ?)",
            (agent_id, prompt.text(), starts),
        )?;
        Ok(())
    }

    /// Records that `agent_id`, its prompt kept, was told none of Bazhen's words for agents at work
    /// at its launch.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn told_no_words(&self, agent_id: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE agent_prompts SET told = 0 WHERE agent_id = ?",
            [agent_id],
        )?;
        Ok(())
    }

    /// Has `agent_id`, launched and not started yet, start on `prompt`, whose hash is `hash`,
    /// in place of the one its launch gave it.
    ///
    /// # Errors
    ///
    /// `SQLite`'s.
    pub fn replace_prompt(
        &self,
        agent_id: &str,
        prompt: &Prompt,
        hash: &str,
    ) -> rusqlite::Result<()> {
        let starts = kept_starts(prompt)?;
        self.connection().execute(
            "UPDATE agent_prompts SET text = ?, parts = ? WHERE agent_id = ?",
            (prompt.text(), starts, agent_id),
        )?;
        self.connection().execute(
            "UPDATE agent_sessions SET prompt_hash = ? WHERE id = ?",
            (hash, agent_id),
        )?;
        Ok(())
    }

    /// Labels `agent_id`, which this write launches, with each of `labels`, its value by its key.
    ///
    /// # Errors
    ///
    /// [`LabelRefused`]: past [`LABELS_MAX_BYTES`] in all, writing none, or `SQLite`'s, a foreign
    /// key's for an agent not recorded among them, and a key's for one it is already labelled with.
    pub fn label_launched(
        &self,
        agent_id: &str,
        labels: &BTreeMap<LabelWord, LabelWord>,
    ) -> Result<(), LabelRefused> {
        let has: u32 = self.connection().query_row(
            "SELECT coalesce(sum(length(key) + length(value)), 0) + 6 * count(*)
               FROM agent_labels WHERE agent_id = ?",
            [agent_id],
            |row| row.get(0),
        )?;
        let has = usize::try_from(has).unwrap_or(usize::MAX);
        // Beside its two words, a label is four quotes, a colon, and a comma or a brace.
        let more: usize = labels
            .iter()
            .map(|(key, value)| key.as_str().len() + value.as_str().len() + 6)
            .sum();
        if has.saturating_add(more + 1) > LABELS_MAX_BYTES {
            return Err(LabelRefused::TooLong);
        }
        self.label(agent_id, labels)?;
        Ok(())
    }

    /// Labels `agent_id` with each of `labels`, however much they take.
    pub(crate) fn label(
        &self,
        agent_id: &str,
        labels: &BTreeMap<LabelWord, LabelWord>,
    ) -> rusqlite::Result<()> {
        let mut insert = self
            .connection()
            .prepare("INSERT INTO agent_labels (agent_id, key, value) VALUES (?, ?, ?)")?;
        for (key, value) in labels {
            insert.execute((agent_id, key.as_str(), value.as_str()))?;
        }
        Ok(())
    }
}

/// Why [`Writer::label_launched`] labelled nothing.
#[derive(Debug, thiserror::Error)]
pub enum LabelRefused {
    #[error("an agent's labels take at most {LABELS_MAX_BYTES} bytes")]
    TooLong,
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// A rename of an agent, as `POST /v1/agents/:id/rename` asks for it, its agent already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub key: String,
    /// The agent asking, or `None` for the human.
    pub caller: Option<String>,
    pub agent: AgentId,
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KeptRename<'a> {
    caller: Option<&'a str>,
    agent_id: &'a str,
    name: &'a str,
}

impl Rename {
    /// The text a repeat of this request must match, as the TypeScript daemon wrote it.
    ///
    /// # Errors
    ///
    /// `serde_json`'s, which a struct of strings never meets.
    pub fn request_text(&self) -> serde_json::Result<String> {
        serde_json::to_string(&KeptRename {
            caller: self.caller.as_deref(),
            agent_id: self.agent.as_str(),
            name: &self.name,
        })
    }
}

/// Why an agent wasn't renamed.
#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    #[error("no agent {0}")]
    Unknown(String),
    #[error("agent {agent} is {state}; only an agent not ended can be renamed")]
    Ended { agent: String, state: String },
    #[error("another agent is named {0}; close it or pick another name")]
    NameTaken(String),
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Json(#[from] bazhen_json::Unquoted),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl From<serde_json::Error> for RenameError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.into())
    }
}

impl Store {
    /// Renames an agent, or answers what its key was first answered. A name another agent not
    /// ended holds, in any case, is refused, and the name it already has is no change.
    ///
    /// # Errors
    ///
    /// [`RenameError`]; nothing is recorded then.
    pub fn rename_agent(&mut self, rename: &Rename) -> Result<AgentCommandResponse, RenameError> {
        self.once(&rename.key, &rename.request_text()?, |w| {
            let agent = rename.agent.as_str();
            let reads = w.reads();
            let Some((previous, state)) = reads.agent_name_and_state(agent)? else {
                return Err(RenameError::Unknown(agent.to_owned()));
            };
            if ENDED.contains(&state.as_str()) {
                return Err(RenameError::Ended {
                    agent: agent.to_owned(),
                    state,
                });
            }
            let answer = |event_ids| AgentCommandResponse {
                agent_id: rename.agent.clone(),
                event_ids,
            };
            if previous.as_deref() == Some(rename.name.as_str()) {
                return Ok(answer(Vec::new()));
            }
            if reads
                .live_agent_named(&rename.name)?
                .is_some_and(|holder| holder != agent)
            {
                return Err(RenameError::NameTaken(rename.name.clone()));
            }
            let id = w.append(&NewEvent::Agent {
                agent: rename.agent.clone(),
                actor: rename.caller.clone().unwrap_or_else(|| "user".to_owned()),
                change: AgentChange::Renamed(AgentRenamed {
                    name: rename.name.clone(),
                    // An agent from before agents had names has none, which the TypeScript store
                    // read with String(), as "null".
                    previous: previous.unwrap_or_else(|| "null".to_owned()),
                }),
            })?;
            Ok(answer(vec![id]))
        })
    }
}

/// Why an agent was neither pinned nor unpinned.
#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error("agent {agent} is {state}; only an agent not ended can be pinned")]
    Ended { agent: String, state: String },
    #[error(transparent)]
    Once(#[from] OnceError),
    #[error(transparent)]
    Append(#[from] AppendError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

impl Store {
    /// Pins an agent, or unpins it, or answers what `key` was first answered. The human pins any
    /// agent, asked for by no `caller`, and so does an agent. One that is so already is no change.
    ///
    /// # Errors
    ///
    /// [`PinError`]; nothing is recorded then.
    pub fn pin_agent(
        &mut self,
        key: &str,
        caller: Option<&AgentId>,
        agent: &AgentId,
        pinned: bool,
    ) -> Result<AgentCommandResponse, PinError> {
        let by = caller.map_or("user", AgentId::as_str);
        let request = format!("{by} {} {pinned}", agent.as_str());
        self.once(key, &request, |w| {
            let (is_pinned, state): (bool, String) = w.connection().query_row(
                "SELECT pinned, state FROM agent_sessions WHERE id = ?",
                [agent.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if ENDED.contains(&state.as_str()) {
                return Err(PinError::Ended {
                    agent: agent.as_str().to_owned(),
                    state,
                });
            }
            let mut event_ids = Vec::new();
            if is_pinned != pinned {
                event_ids.push(w.append(&NewEvent::Agent {
                    agent: agent.clone(),
                    actor: by.to_owned(),
                    change: if pinned {
                        AgentChange::Pinned
                    } else {
                        AgentChange::Unpinned
                    },
                })?);
            }
            Ok(AgentCommandResponse {
                agent_id: agent.clone(),
                event_ids,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::TempDir;
    use bazhen_core::server::ServerId;
    use bazhen_protocol::agents::{AgentState, HarnessId, PermissionMode};
    use bazhen_protocol::ids::{AgentId, TerminalId};
    use bazhen_protocol::names::{Effort, LauncherName, ModelName};
    use bazhen_protocol::shells::TerminalState;

    use crate::{AgentTerminal, LiveTerminal, Store};

    /// A store with one environment and one event every row below can point at.
    fn store(dir: &TempDir) -> Store {
        let store = Store::open(&dir.db("agents.db")).unwrap();
        store
            .db
            .execute_batch(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 INSERT INTO environments (id, kind, created_event_id) VALUES ('env_local', 'local', 1);",
            )
            .unwrap();
        store
    }

    struct Agent<'a> {
        id: &'a str,
        harness: &'a str,
        state: &'a str,
        token_hash: Option<&'a str>,
        untokened: bool,
        external_ref: Option<&'a str>,
    }

    const AGENT: Agent<'static> = Agent {
        id: "agent_01",
        harness: "claude-code",
        state: "running",
        token_hash: None,
        untokened: false,
        external_ref: None,
    };

    fn seed(store: &Store, agent: &Agent<'_>) {
        store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   external_ref, token_hash, untokened, created_event_id, updated_event_id)
                 VALUES (?, 'env_local', ?, 'p', '/', ?, ?, ?, ?, 1, 1)",
                (
                    agent.id,
                    agent.harness,
                    agent.state,
                    agent.external_ref,
                    agent.token_hash,
                    i64::from(agent.untokened),
                ),
            )
            .unwrap();
    }

    #[test]
    fn reads_the_project_an_agent_was_launched_in_and_none_for_one_it_doesnt_know() {
        let dir = TempDir::new("project");
        let store = store(&dir);
        seed(&store, &AGENT);
        let reads = store.reads();
        assert_eq!(
            [
                reads.agent_project("agent_01").unwrap(),
                reads.agent_project("agent_09").unwrap()
            ],
            [Some("p".to_owned()), None]
        );
    }

    #[test]
    fn lists_the_agents_starting_or_running_oldest_first_and_none_other() {
        let dir = TempDir::new("live");
        let store = store(&dir);
        for (id, state) in [
            ("agent_05", "running"),
            ("agent_01", "exited"),
            ("agent_02", "starting"),
            ("agent_03", "unknown"),
            ("agent_04", "lost"),
            ("agent_06", "closing"),
            ("agent_07", "closed"),
            ("agent_08", "failed"),
        ] {
            seed(&store, &Agent { id, state, ..AGENT });
        }
        store
            .db
            .execute_batch(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:01.000Z', 'x', 'x', 'x', 'system', '{}' FROM host;
                 UPDATE agent_sessions SET created_event_id = 2 WHERE id = 'agent_02';",
            )
            .unwrap();
        assert_eq!(
            store.reads().live_agents().unwrap(),
            ["agent_05", "agent_02"]
        );
    }

    fn terminal(
        store: &Store,
        id: &str,
        kind: &str,
        state: &str,
        agent: Option<&str>,
        locator: Option<&str>,
    ) {
        store
            .db
            .execute(
                "INSERT INTO terminals (id, host_id, state, generation, locator, kind,
                   agent_session_id, created_event_id, updated_event_id)
                 SELECT ?, id, ?, 0, ?, ?, ?, 1, 1 FROM host",
                (id, state, locator, kind, agent),
            )
            .unwrap();
    }

    #[test]
    fn a_change_of_theme_reaches_running_shells_and_agents_and_those_starting() {
        let dir = TempDir::new("themed-terminals");
        let store = store(&dir);
        for id in ["agent_01", "agent_02", "agent_03", "agent_04"] {
            seed(&store, &Agent { id, ..AGENT });
        }
        for (id, kind, state, agent) in [
            ("term_1", "agent", "running", Some("agent_01")),
            ("term_2", "agent", "running", Some("agent_02")),
            ("term_3", "agent", "exited", Some("agent_03")),
            ("term_6", "agent", "creating", Some("agent_04")),
            ("term_4", "shell", "running", None),
            ("term_5", "shell", "closed", None),
        ] {
            terminal(&store, id, kind, state, agent, None);
        }
        store
            .db
            .execute_batch("UPDATE terminals SET theme = 'dark' WHERE id IN ('term_1', 'term_3')")
            .unwrap();
        let mut reached = store.reads().themed_terminals().unwrap();
        reached.sort();
        assert_eq!(
            reached,
            [
                ("term_1", "agent_01"),
                ("term_2", "agent_02"),
                ("term_4", "term_4"),
                ("term_6", "agent_04")
            ]
            .map(|(id, turn)| (id.to_owned(), turn.to_owned()))
        );
    }

    #[test]
    fn reads_what_an_agent_was_launched_with_and_the_session_its_on_and_none_for_an_unknown_one() {
        use std::collections::BTreeMap;

        use bazhen_protocol::agents::{ExternalRef, HarnessId};
        use bazhen_protocol::names::LabelWord;
        use bazhen_protocol::shells::TuiTheme;
        let dir = TempDir::new("agents");
        let store = store(&dir);
        let session = r#"{"environmentId":"env_01900000000070008000000000000001","kind":"claude-session","id":"s-1"}"#;
        seed(
            &store,
            &Agent {
                external_ref: Some(session),
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_02",
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_04",
                ..AGENT
            },
        );
        store
            .db
            .execute_batch(
                "UPDATE agent_sessions SET name = 'lead', prompt_hash = 'h1',
                   compact_window = 120000, transcript = '/c/s-1.jsonl', model = 'opus',
                   effort = 'high',
                   permission_mode = 'plan', launcher = 'gateway' WHERE id = 'agent_01';
                 UPDATE agent_sessions SET harness = 'emacs' WHERE id = 'agent_02';
                 INSERT INTO agent_labels (agent_id, key, value)
                   VALUES ('agent_01', 'role', 'reviewer'), ('agent_02', 'role', 'lead');",
            )
            .unwrap();
        terminal(&store, "term_1", "agent", "exited", Some("agent_01"), None);
        store
            .db
            .execute_batch(
                "UPDATE terminals SET theme = 'light' WHERE id = 'term_1';
                 UPDATE agent_sessions SET terminal_id = 'term_1' WHERE id = 'agent_01';",
            )
            .unwrap();
        let reads = store.reads();
        assert_eq!(
            (
                reads.agent_launch("agent_01").ok(),
                reads.agent_launch("agent_02").is_err(),
                reads.agent_launch("agent_03").ok(),
                reads.agent_launch("agent_04").ok(),
            ),
            (
                Some(Some(crate::AgentLaunch {
                    harness: HarnessId::ClaudeCode,
                    project: "p".to_owned(),
                    cwd: "/".to_owned(),
                    name: Some("lead".to_owned()),
                    labels: [(
                        LabelWord::parse("role").unwrap(),
                        LabelWord::parse("reviewer").unwrap(),
                    )]
                    .into(),
                    prompt_hash: Some("h1".to_owned()),
                    compact_window_tokens: Some(120_000),
                    external_ref: Some(serde_json::from_str::<ExternalRef>(session).unwrap()),
                    transcript: Some("/c/s-1.jsonl".to_owned()),
                    theme: Some(TuiTheme::Light),
                    model: ModelName::parse("opus"),
                    effort: Effort::parse("high"),
                    permission_mode: Some(PermissionMode::Plan),
                    launcher: bazhen_protocol::names::LauncherName::parse("gateway"),
                    remote: None,
                })),
                true,
                Some(None),
                Some(Some(crate::AgentLaunch {
                    harness: HarnessId::ClaudeCode,
                    project: "p".to_owned(),
                    cwd: "/".to_owned(),
                    name: None,
                    labels: BTreeMap::new(),
                    prompt_hash: None,
                    compact_window_tokens: None,
                    external_ref: None,
                    transcript: None,
                    theme: None,
                    model: None,
                    effort: None,
                    permission_mode: None,
                    launcher: None,
                    remote: None,
                })),
            )
        );
    }

    #[test]
    fn reads_where_an_agent_works_that_is_not_on_this_computer() {
        let dir = TempDir::new("agents-remote");
        let store = store(&dir);
        seed(&store, &AGENT);
        store
            .db
            .execute(
                r#"UPDATE agent_sessions SET remote = '{"folder":"/work/app","box":"a","session":"ses_1"}'"#,
                (),
            )
            .unwrap();
        let launch = store.reads().agent_launch(AGENT.id).unwrap().unwrap();
        assert_eq!(
            launch.remote,
            Some(bazhen_protocol::agents::RemoteWork {
                folder: "/work/app".to_owned(),
                on: Some("a".to_owned()),
                session: Some("ses_1".to_owned()),
            })
        );
    }

    #[test]
    fn says_who_is_in_a_folder_or_named_for_it() {
        let dir = TempDir::new("agents-in");
        let store = store(&dir);
        for (id, cwd, state, name) in [
            ("agent_01", "/w/LK-1/app", "running", None),
            ("agent_02", "/w/LK-1/app/web", "exited", None),
            ("agent_03", "/w/LK-1/app", "closed", None),
            ("agent_04", "/w/LK-1/app", "failed", None),
            ("agent_05", "/w/LK-1/apple", "running", None),
            ("agent_06", "/src", "running", Some("LK-1")),
            ("agent_07", "/src", "closed", Some("LK-1")),
        ] {
            seed(&store, &Agent { id, ..AGENT });
            store
                .db
                .execute(
                    "UPDATE agent_sessions SET cwd = ?, state = ?, name = ? WHERE id = ?",
                    rusqlite::params![cwd, state, name, id],
                )
                .unwrap();
        }
        for (id, state, cwd, current) in [
            ("term_1", "running", "/w/LK-1/app", Some("/w")),
            ("term_2", "exited", "/w", Some("/w/LK-1/app/web")),
            ("term_3", "closed", "/w/LK-1/app", None),
            ("term_4", "running", "/w", None),
        ] {
            terminal(&store, id, "shell", state, None, None);
            store
                .db
                .execute(
                    "UPDATE terminals SET cwd = ?, current_cwd = ?, name = NULL WHERE id = ?",
                    rusqlite::params![cwd, current, id],
                )
                .unwrap();
        }
        let reads = store.reads();
        let there = reads.who_is_in("/w/LK-1/app", "LK-1").unwrap();
        assert_eq!(there.agents, ["agent_01", "agent_02", "LK-1"]);
        assert_eq!(there.shells, ["term_1", "term_2"]);
        assert_eq!(
            reads.who_is_in("/w/LK-1/ap", "LK-10").unwrap(),
            crate::InFolder::default()
        );
    }

    #[test]
    fn knows_a_folder_agents_were_launched_in_or_below_and_whether_one_ever_ran_there() {
        let dir = TempDir::new("agent-folders");
        let store = store(&dir);
        for (id, cwd) in [
            ("agent_01", "/w/LK-1/app"),
            ("agent_02", "/w/LK-1/app/web"),
            ("agent_03", "/w/LK-10/app"),
            ("agent_04", "/w/LK_1/app"),
        ] {
            seed(&store, &Agent { id, ..AGENT });
            store
                .db
                .execute("UPDATE agent_sessions SET cwd = ? WHERE id = ?", [cwd, id])
                .unwrap();
        }
        store
            .db
            .execute_batch(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '', 'x', 'x', 'x', 'system', '{}' FROM host;
                 UPDATE agent_sessions SET created_event_id = (SELECT max(id) FROM events)
                   WHERE id = 'agent_02';",
            )
            .unwrap();
        terminal(&store, "term_1", "agent", "lost", Some("agent_03"), None);
        terminal(
            &store,
            "term_2",
            "agent",
            "exited",
            Some("agent_02"),
            Some("{}"),
        );
        let reads = store.reads();
        let used = |folder: &str| {
            let used = reads.used_folder(folder).unwrap();
            (used.known, used.ran)
        };
        assert_eq!(
            [
                used("/w/LK-1/app"),
                used("/w/LK-1/app/web"),
                used("/w/LK-10/app"),
                used("/w/LK-1/ap"),
            ],
            [(true, true), (true, true), (true, false), (false, false)]
        );
        let last = |folder: &str| reads.last_cwd_below(folder).unwrap();
        assert_eq!(
            [last("/w/LK-1"), last("/w/LK-10"), last("/w/LK-2")],
            [
                Some("/w/LK-1/app/web".to_owned()),
                Some("/w/LK-10/app".to_owned()),
                None
            ]
        );
    }

    #[test]
    fn refuses_to_read_a_launch_whose_model_mode_launcher_or_place_no_launch_could_record() {
        for broken in [
            "model = '-x'",
            "effort = '-x'",
            "permission_mode = 'bypassPermissions'",
            "launcher = '-x'",
            "remote = '{}'",
        ] {
            let dir = TempDir::new("agent-launch-broken");
            let store = store(&dir);
            seed(&store, &AGENT);
            store
                .db
                .execute(
                    &format!(
                        "UPDATE agent_sessions SET {broken} WHERE id = '{}'",
                        AGENT.id
                    ),
                    (),
                )
                .unwrap();
            assert!(store.reads().agent_launch(AGENT.id).is_err(), "{broken}");
        }
    }

    #[test]
    fn refuses_to_read_a_launch_in_a_mode_its_harness_doesnt_take() {
        let dir = TempDir::new("agent-launch-misfit");
        let store = store(&dir);
        seed(&store, &AGENT);
        let set = |mode: &str| {
            store
                .db
                .execute(
                    "UPDATE agent_sessions SET permission_mode = ? WHERE id = ?",
                    [mode, AGENT.id],
                )
                .unwrap();
        };
        set("plan");
        assert!(store.reads().agent_launch(AGENT.id).is_ok());
        set("readOnly");
        assert!(store.reads().agent_launch(AGENT.id).is_err());
    }

    #[test]
    fn knows_a_live_agent_by_its_tokens_hash_and_an_ended_one_by_none() {
        let dir = TempDir::new("by-hash");
        let store = store(&dir);
        seed(
            &store,
            &Agent {
                token_hash: Some("aa"),
                ..AGENT
            },
        );
        for (id, state, hash) in [("agent_02", "closed", "bb"), ("agent_03", "failed", "cc")] {
            seed(
                &store,
                &Agent {
                    id,
                    state,
                    token_hash: Some(hash),
                    ..AGENT
                },
            );
        }
        let reads = store.reads();
        assert_eq!(
            ["aa", "bb", "cc", "dd"].map(|hash| reads.agent_by_token_hash(hash).unwrap()),
            [Some("agent_01".to_owned()), None, None, None]
        );
    }

    #[test]
    fn knows_an_agent_by_its_id_alone_only_while_it_is_untokened_and_live() {
        let dir = TempDir::new("untokened");
        let store = store(&dir);
        seed(
            &store,
            &Agent {
                untokened: true,
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_02",
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_03",
                state: "closed",
                untokened: true,
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_04",
                state: "failed",
                untokened: true,
                ..AGENT
            },
        );
        let reads = store.reads();
        assert_eq!(
            ["agent_01", "agent_02", "agent_03", "agent_04", "agent_05"]
                .map(|id| reads.agent_untokened(id).unwrap()),
            [true, false, false, false, false]
        );
    }

    #[test]
    fn serves_a_codex_thread_only_to_the_one_live_codex_agent_bound_to_it_by_a_codex_thread_ref() {
        let dir = TempDir::new("codex");
        let store = store(&dir);
        let bound = |id, state, thread: &'static str| Agent {
            id,
            harness: "codex",
            state,
            external_ref: Some(thread),
            ..AGENT
        };
        seed(
            &store,
            &bound(
                "agent_01",
                "running",
                r#"{"kind":"codex-thread","id":"t-1"}"#,
            ),
        );
        seed(
            &store,
            &bound(
                "agent_02",
                "starting",
                r#"{"kind":"codex-thread","id":"t-2"}"#,
            ),
        );
        seed(
            &store,
            &bound(
                "agent_03",
                "running",
                r#"{"kind":"codex-thread","id":"t-3"}"#,
            ),
        );
        seed(
            &store,
            &bound(
                "agent_04",
                "starting",
                r#"{"kind":"codex-thread","id":"t-3"}"#,
            ),
        );
        seed(
            &store,
            &bound(
                "agent_05",
                "closed",
                r#"{"kind":"codex-thread","id":"t-5"}"#,
            ),
        );
        seed(
            &store,
            &bound(
                "agent_06",
                "running",
                r#"{"kind":"claude-session","id":"t-6"}"#,
            ),
        );
        seed(
            &store,
            &Agent {
                id: "agent_07",
                external_ref: Some(r#"{"kind":"codex-thread","id":"t-7"}"#),
                ..AGENT
            },
        );
        let reads = store.reads();
        assert_eq!(
            ["t-1", "t-2", "t-3", "t-5", "t-6", "t-7", "t-8"]
                .map(|t| reads.served_on(HarnessId::Codex, t).unwrap()),
            [
                Some("agent_01".to_owned()),
                Some("agent_02".to_owned()),
                None,
                None,
                None,
                None,
                None
            ]
        );
    }

    #[test]
    fn serves_a_harness_s_live_agents_on_a_session_and_finds_one_by_it_where_it_is_alone_or_all() {
        let dir = TempDir::new("served");
        let store = store(&dir);
        let on = |id, harness, state, session: Option<&'static str>| Agent {
            id,
            harness,
            state,
            external_ref: session,
            ..AGENT
        };
        for agent in [
            on(
                "agent_01",
                "codex",
                "running",
                Some(r#"{"kind":"codex-thread","id":"t-1"}"#),
            ),
            on(
                "agent_02",
                "codex",
                "starting",
                Some(r#"{"kind":"codex-thread","id":"t-2"}"#),
            ),
            on(
                "agent_03",
                "codex",
                "exited",
                Some(r#"{"kind":"codex-thread","id":"t-3"}"#),
            ),
            on("agent_04", "codex", "running", None),
            on(
                "agent_05",
                "claude-code",
                "running",
                Some(r#"{"kind":"claude-session","id":"t-5"}"#),
            ),
            on(
                "agent_06",
                "codex",
                "running",
                Some(r#"{"kind":"codex-thread","id":"t-6"}"#),
            ),
            on(
                "agent_07",
                "codex",
                "starting",
                Some(r#"{"kind":"codex-thread","id":"t-6"}"#),
            ),
        ] {
            seed(&store, &agent);
        }
        let reads = store.reads();
        assert_eq!(
            reads
                .served_agents(&ServerId::own(HarnessId::Codex))
                .unwrap(),
            ["agent_01", "agent_02", "agent_06", "agent_07"]
        );
        assert_eq!(
            ["t-1", "t-2", "t-3", "t-5", "t-6", "t-9"]
                .map(|t| reads.served_on(HarnessId::Codex, t).unwrap()),
            [
                Some("agent_01".to_owned()),
                Some("agent_02".to_owned()),
                None,
                None,
                None,
                None
            ]
        );
        assert_eq!(
            ["t-1", "t-3", "t-5", "t-6", "t-9"]
                .map(|t| reads.served_by(HarnessId::Codex, t).unwrap()),
            [
                vec!["agent_01".to_owned()],
                Vec::new(),
                Vec::new(),
                vec!["agent_06".to_owned(), "agent_07".to_owned()],
                Vec::new()
            ]
        );
    }

    #[test]
    fn serves_an_agent_started_through_a_launcher_on_that_ones_server_and_no_other() {
        let dir = TempDir::new("served-launcher");
        let store = store(&dir);
        for (id, launcher) in [
            ("agent_01", None),
            ("agent_02", Some("gateway")),
            ("agent_03", Some("other")),
        ] {
            let agent = Agent {
                id,
                harness: "codex",
                external_ref: Some(r#"{"kind":"codex-thread","id":"t-1"}"#),
                ..AGENT
            };
            seed(&store, &agent);
            store
                .db
                .execute(
                    "UPDATE agent_sessions SET launcher = ? WHERE id = ?",
                    (launcher, id),
                )
                .unwrap();
        }
        let served = |launcher: Option<&str>| {
            let launcher = launcher.and_then(LauncherName::parse);
            let server = ServerId::of(HarnessId::Codex, launcher);
            store.reads().served_agents(&server).unwrap()
        };
        assert_eq!(
            [
                served(None),
                served(Some("gateway")),
                served(Some("other")),
                served(Some("gone")),
            ],
            [vec!["agent_01"], vec!["agent_02"], vec!["agent_03"], vec![]]
        );
        let there = |launcher, session| {
            let through = ServerId::of(HarnessId::Codex, LauncherName::parse(launcher));
            store.reads().served_there(&through, session).unwrap()
        };
        assert_eq!(
            [there("gateway", "t-1"), there("gateway", "t-2")],
            [vec!["agent_02"], vec![]]
        );
    }

    /// Seeds agent `id` in `state`, launched by `by` when it names one.
    fn launched(store: &Store, id: &str, state: &str, by: Option<&str>) {
        store
            .db
            .execute(
                "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                   launched_by, created_event_id, updated_event_id)
                 VALUES (?, 'env_local', 'claude-code', 'p', '/', ?, ?, 1, 1)",
                (id, state, by),
            )
            .unwrap();
    }

    #[test]
    fn takes_an_agent_that_asked_for_a_close_or_finished_one_as_having_closed_it_and_no_other() {
        let dir = TempDir::new("closed-by");
        let mut store = store(&dir);
        let id = |n: u8| AgentId::parse(&format!("agent_0190000000007000800000000000000{n}"));
        let by = id(1).unwrap();
        // Who asked for each close, and who finished it.
        let closes = [
            (by.as_str(), "system"),
            ("user", by.as_str()),
            ("user", "user"),
            ("user", "system"),
        ];
        let mut answers = Vec::new();
        for (n, (asked, finished)) in (2..).zip(closes) {
            let agent = id(n).unwrap();
            launched(&store, agent.as_str(), "running", None);
            answers.push(store.reads().closed_by(&agent, &by).unwrap());
            for (actor, change) in [
                (asked, crate::AgentChange::Closing),
                (finished, crate::AgentChange::Closed),
            ] {
                let event = crate::NewEvent::Agent {
                    agent: agent.clone(),
                    actor: actor.to_owned(),
                    change,
                };
                store.write(|w| w.append(&event)).unwrap();
            }
            answers.push(store.reads().closed_by(&agent, &by).unwrap());
        }
        assert_eq!(
            answers,
            [false, true, false, true, false, false, false, false]
        );
    }

    #[test]
    fn names_every_agent_holding_a_session_but_those_closed_or_failed() {
        let dir = TempDir::new("holders");
        let store = store(&dir);
        let on = |id, state, kind: &str| {
            let external_ref = format!(r#"{{"kind":"{kind}","id":"t-1"}}"#);
            store
                .db
                .execute(
                    "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       external_ref, untokened, created_event_id, updated_event_id)
                     VALUES (?, 'env_local', 'codex', 'p', '/', ?, ?, 0, 1, 1)",
                    (id, state, external_ref),
                )
                .unwrap();
        };
        on("agent_01", "exited", "codex-thread");
        on("agent_02", "lost", "codex-thread");
        on("agent_03", "closed", "codex-thread");
        on("agent_04", "failed", "codex-thread");
        on("agent_05", "running", "claude-session");
        on("agent_06", "running", "codex-thread");
        let reads = store.reads();
        let session = |id: &str| {
            serde_json::from_value::<bazhen_protocol::agents::ExternalRef>(serde_json::json!({
                "environmentId": "env_01900000000070008000000000000001",
                "kind": "codex-thread",
                "id": id,
            }))
            .unwrap()
        };
        assert_eq!(
            (
                reads.session_holders(&session("t-1")).unwrap(),
                reads.session_holders(&session("t-2")).unwrap(),
            ),
            (
                vec![
                    "agent_01".to_owned(),
                    "agent_02".to_owned(),
                    "agent_06".to_owned()
                ],
                Vec::<String>::new(),
            )
        );
    }

    /// Until its harness says which session it is on, the one its launch goes on with is its own.
    #[test]
    fn names_the_agent_whose_launch_goes_on_with_a_session_elsewhere_before_it_is_on_it() {
        let dir = TempDir::new("holders-elsewhere");
        let store = store(&dir);
        for (id, state, session) in [
            ("agent_01", "starting", "ses_1"),
            ("agent_02", "failed", "ses_1"),
            ("agent_03", "starting", "ses_2"),
        ] {
            let remote = format!(r#"{{"folder":"/w","session":"{session}"}}"#);
            store
                .db
                .execute(
                    "INSERT INTO agent_sessions (id, environment_id, harness, project, cwd, state,
                       remote, untokened, created_event_id, updated_event_id)
                     VALUES (?, 'env_local', 'opencode', 'p', '/', ?, ?, 0, 1, 1)",
                    (id, state, remote),
                )
                .unwrap();
        }
        let holders = store
            .reads()
            .holders_of(
                bazhen_protocol::agents::ExternalRefKind::OpencodeSession,
                "ses_1",
            )
            .unwrap();
        assert_eq!(holders, ["agent_01"]);
    }

    #[test]
    fn reads_an_agent_with_its_current_terminal_and_none_for_one_it_doesnt_know() {
        let dir = TempDir::new("agent-terminal");
        let store = store(&dir);
        let [with, without] = [
            "agent_0190a1b2c3d47abc8def0123456789a1",
            "agent_0190a1b2c3d47abc8def0123456789a2",
        ];
        let [current, left] = [
            "term_0190a1b2c3d47abc8def0123456789a1",
            "term_0190a1b2c3d47abc8def0123456789a2",
        ];
        for id in [with, without] {
            seed(&store, &Agent { id, ..AGENT });
        }
        terminal(&store, left, "agent", "closed", Some(with), Some("{}"));
        terminal(
            &store,
            current,
            "agent",
            "running",
            Some(with),
            Some(r#"{"childPid":"7"}"#),
        );
        store
            .db
            .execute_batch(&format!(
                "UPDATE terminals SET runtime = 'holder', runtime_kind = 'holder', generation = 3
                   WHERE id = '{current}';
                 UPDATE agent_sessions SET terminal_id = '{current}' WHERE id = '{with}';"
            ))
            .unwrap();
        let reads = store.reads();
        let found = |id: &str| reads.agent_terminal(id).unwrap();
        assert_eq!(
            [
                found(with),
                found(without),
                found("agent_0190a1b2c3d47abc8def0123456789a3")
            ],
            [
                Some(AgentTerminal {
                    agent_id: AgentId::parse(with).unwrap(),
                    state: AgentState::Running,
                    terminal_id: TerminalId::parse(current),
                    terminal_state: Some(TerminalState::Running),
                    generation: Some(3),
                    runtime: Some("holder".to_owned()),
                    locator: Some(r#"{"childPid":"7"}"#.to_owned()),
                    runtime_kind: Some("holder".to_owned()),
                }),
                Some(AgentTerminal {
                    agent_id: AgentId::parse(without).unwrap(),
                    state: AgentState::Running,
                    terminal_id: None,
                    terminal_state: None,
                    generation: None,
                    runtime: None,
                    locator: None,
                    runtime_kind: None,
                }),
                None
            ]
        );
    }

    #[test]
    fn finds_the_agent_a_terminal_is_current_for_and_none_for_one_left_behind() {
        let dir = TempDir::new("agent-of-terminal");
        let store = store(&dir);
        let agent = "agent_0190a1b2c3d47abc8def0123456789a1";
        let [current, left] = [
            "term_0190a1b2c3d47abc8def0123456789a1",
            "term_0190a1b2c3d47abc8def0123456789a2",
        ];
        seed(&store, &Agent { id: agent, ..AGENT });
        terminal(&store, left, "agent", "exited", Some(agent), None);
        terminal(&store, current, "agent", "running", Some(agent), None);
        store
            .db
            .execute(
                "UPDATE agent_sessions SET terminal_id = ? WHERE id = ?",
                (current, agent),
            )
            .unwrap();
        let reads = store.reads();
        let found = |id: &str| {
            reads.agent_of_terminal(id).unwrap().map(|t| {
                (
                    t.agent_id.as_str().to_owned(),
                    t.terminal_id,
                    t.terminal_state,
                )
            })
        };
        assert_eq!(
            [
                found(current),
                found(left),
                found("term_0190a1b2c3d47abc8def0123456789a3")
            ],
            [
                Some((
                    agent.to_owned(),
                    TerminalId::parse(current),
                    Some(TerminalState::Running)
                )),
                None,
                None
            ]
        );
    }

    #[test]
    fn reads_an_agents_state_and_none_for_one_it_doesnt_know() {
        let dir = TempDir::new("state");
        let store = store(&dir);
        seed(
            &store,
            &Agent {
                state: "closed",
                ..AGENT
            },
        );
        let reads = store.reads();
        assert_eq!(
            [
                reads.agent_state("agent_01").unwrap(),
                reads.agent_state("agent_02").unwrap()
            ],
            [Some("closed".to_owned()), None]
        );
    }

    #[test]
    fn lists_the_terminals_not_yet_ended_that_a_runtime_holds() {
        let dir = TempDir::new("terminals");
        let store = store(&dir);
        seed(&store, &AGENT);
        terminal(
            &store,
            "term_1",
            "agent",
            "running",
            Some("agent_01"),
            Some(r#"{"panePid":10}"#),
        );
        terminal(
            &store,
            "term_2",
            "shell",
            "starting",
            None,
            Some(r#"{"childPid":11}"#),
        );
        terminal(
            &store,
            "term_3",
            "agent",
            "closed",
            Some("agent_01"),
            Some(r#"{"panePid":12}"#),
        );
        terminal(
            &store,
            "term_4",
            "shell",
            "failed",
            None,
            Some(r#"{"childPid":13}"#),
        );
        terminal(&store, "term_5", "shell", "creating", None, None);
        assert_eq!(
            store.reads().live_terminals().unwrap(),
            [
                LiveTerminal {
                    kind: "agent".into(),
                    agent_id: Some("agent_01".into()),
                    locator: r#"{"panePid":10}"#.into(),
                    respawning: false,
                },
                LiveTerminal {
                    kind: "shell".into(),
                    agent_id: None,
                    locator: r#"{"childPid":11}"#.into(),
                    respawning: false,
                }
            ]
        );
    }

    /// Whether `live_terminals` reads the one agent's terminal as respawning after each of
    /// `changes` of the agent, appended in turn to a running agent on its terminal.
    fn respawning_after(changes: Vec<crate::AgentChange>) -> Vec<bool> {
        let dir = TempDir::new("respawning");
        let mut store = store(&dir);
        let agent = "agent_01900000000070008000000000000001";
        terminal(
            &store,
            "term_1",
            "agent",
            "running",
            None,
            Some(r#"{"childPid":40,"holderPid":30}"#),
        );
        seed(&store, &Agent { id: agent, ..AGENT });
        store
            .db
            .execute_batch(&format!(
                "UPDATE agent_sessions SET terminal_id = 'term_1' WHERE id = '{agent}';
                 UPDATE terminals SET agent_session_id = '{agent}' WHERE id = 'term_1';"
            ))
            .unwrap();
        changes
            .into_iter()
            .map(|change| {
                let event = crate::NewEvent::Agent {
                    agent: AgentId::parse(agent).unwrap(),
                    actor: "system".to_owned(),
                    change,
                };
                store.write(|w| w.append(&event)).unwrap();
                let live = store.reads().live_terminals().unwrap();
                assert_eq!(live.len(), 1);
                live[0].respawning
            })
            .collect()
    }

    #[test]
    fn reads_an_agents_terminal_as_respawning_from_its_respawns_ask_until_it_is_recorded_or_rejected()
     {
        use crate::AgentChange::{Exited, RespawnRejected, RespawnRequested, Respawned};
        use bazhen_protocol::agent_events::{
            AgentExited, AgentRespawnRejected, AgentRestarted, RespawnRejectedReason,
        };
        use bazhen_protocol::agents::ExitStatus;
        use bazhen_protocol::events::RuntimeRefPayload;
        let rejected = AgentRespawnRejected {
            reason: RespawnRejectedReason::TerminalChanged,
            detail: None,
        };
        let respawned = AgentRestarted {
            external_ref: None,
            runtime_ref: RuntimeRefPayload {
                runtime: "holder".to_owned(),
                locator: serde_json::from_str(r#"{"childPid":"41","holderPid":"30"}"#).unwrap(),
            },
            theme: None,
            harness_name: None,
            prompt_hash: None,
            launcher_digest: None,
        };
        let exited = || {
            Exited(AgentExited {
                exit: ExitStatus::Unknown,
            })
        };
        assert_eq!(
            respawning_after(vec![
                exited(),
                RespawnRequested,
                RespawnRejected(rejected),
                RespawnRequested,
                Respawned(respawned),
            ]),
            [false, true, false, true, false]
        );
    }

    /// An agent `id` in `state` holding `name`.
    fn named(store: &Store, id: &str, name: &str, state: &str) {
        seed(store, &Agent { id, state, ..AGENT });
        store
            .db
            .execute(
                "UPDATE agent_sessions SET name = ? WHERE id = ?",
                (name, id),
            )
            .unwrap();
    }

    #[test]
    fn gives_a_default_name_no_live_agent_holds_and_never_a_number_given_before() {
        let dir = TempDir::new("default-name");
        let store = store(&dir);
        named(&store, "agent_01", "pulse-1", "failed");
        store
            .db
            .execute(
                "INSERT INTO agent_name_counters (base, last) VALUES ('pulse', 1)",
                (),
            )
            .unwrap();
        named(&store, "agent_02", "Pulse-2", "running");
        assert_eq!(
            [
                store.reads().next_default_name("pulse", "/w").unwrap(),
                store
                    .reads()
                    .next_default_name("other project", "/w")
                    .unwrap(),
            ],
            [("pulse-3".to_owned(), 3), ("other-project-1".to_owned(), 1)]
        );
    }

    #[test]
    fn finds_the_agent_not_ended_that_holds_a_name_in_any_case() {
        let dir = TempDir::new("live-name");
        let store = store(&dir);
        named(&store, "agent_01", "lead", "closed");
        named(&store, "agent_02", "Lead", "running");
        named(&store, "agent_03", "gone", "failed");
        let reads = store.reads();
        assert_eq!(
            [
                reads.live_agent_named("LEAD").unwrap(),
                reads.live_agent_named("gone").unwrap(),
                reads.live_agent_named("lea").unwrap(),
            ],
            [Some("agent_02".to_owned()), None, None]
        );
    }

    #[test]
    fn takes_a_new_tokens_hash_in_place_of_the_last_and_keeps_the_start_that_went_ahead_on_it() {
        let dir = TempDir::new("token-hash");
        let mut store = store(&dir);
        seed(
            &store,
            &Agent {
                token_hash: Some("old"),
                untokened: true,
                ..AGENT
            },
        );
        seed(
            &store,
            &Agent {
                id: "agent_02",
                ..AGENT
            },
        );
        let before = store.reads().agent_untokened("agent_01").unwrap();
        store
            .write(|w| {
                w.note_agent_token("agent_01", "new")?;
                w.kept_agent_token("agent_01")
            })
            .unwrap();
        let reads = store.reads();
        assert_eq!(
            [
                reads.agent_token_hash("agent_01").unwrap(),
                reads.agent_token_hash("agent_02").unwrap(),
                reads.agent_token_hash("agent_09").unwrap(),
            ],
            [Some("new".to_owned()), None, None]
        );
        assert_eq!(
            (before, reads.agent_untokened("agent_01").unwrap()),
            (true, false)
        );
    }

    #[test]
    fn says_why_the_agents_last_failure_said_it_failed_when_it_said() {
        let dir = TempDir::new("failure-detail");
        let store = store(&dir);
        store
            .db
            .execute_batch(
                "INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.failed', 'agent', 'agent_01',
                     'system', '{\"reason\":\"launch_rejected\",\"detail\":\"first\"}' FROM host;
                 INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.failed', 'agent', 'agent_01',
                     'system', '{\"reason\":\"launch_rejected\",\"detail\":\"last\"}' FROM host;
                 INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.failed', 'agent', 'agent_02',
                     'system', '{\"reason\":\"launch_rejected\"}' FROM host;
                 INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.running', 'agent', 'agent_03',
                     'system', '{\"detail\":\"not a failure\"}' FROM host;",
            )
            .unwrap();
        let reads = store.reads();
        assert_eq!(
            ["agent_01", "agent_02", "agent_03"].map(|id| reads.agent_failure_detail(id).unwrap()),
            [Some("last".to_owned()), None, None]
        );
    }

    #[test]
    fn recalls_what_a_key_recorded_as_it_was_recorded_and_nothing_for_a_key_never_used() {
        let dir = TempDir::new("recall");
        let mut store = store(&dir);
        let record = serde_json::json!({"request": {"cwd": "/w"}, "response": {}, "failed": true});
        let recalled = store
            .write(|w| -> Result<_, crate::OnceError> {
                w.remember("launch", &serde_json::json!({"failed": false}))?;
                w.remember("launch", &record)?;
                Ok([w.recall("launch")?, w.recall("never")?])
            })
            .unwrap();
        assert_eq!(recalled, [Some(record), None]);
    }

    /// Two agents, `lead` and `peer`, named as such, with ids a rename can name.
    struct Named {
        _dir: TempDir,
        store: Store,
        lead: bazhen_protocol::ids::AgentId,
        peer: bazhen_protocol::ids::AgentId,
    }

    fn two_named() -> Named {
        let dir = TempDir::new("rename");
        let store = store(&dir);
        let [lead, peer] =
            [1_u8, 2].map(|n| bazhen_protocol::ids::AgentId::mint(u64::from(n), [n; 16]));
        for (agent, name) in [(&lead, "lead"), (&peer, "peer")] {
            seed(
                &store,
                &Agent {
                    id: agent.as_str(),
                    ..AGENT
                },
            );
            store
                .db
                .execute(
                    "UPDATE agent_sessions SET name = ? WHERE id = ?",
                    (name, agent.as_str()),
                )
                .unwrap();
        }
        Named {
            _dir: dir,
            store,
            lead,
            peer,
        }
    }

    impl Named {
        fn rename(
            &mut self,
            key: &str,
            caller: Option<&bazhen_protocol::ids::AgentId>,
            name: &str,
        ) -> Result<bazhen_protocol::agents::AgentCommandResponse, crate::RenameError> {
            self.store.rename_agent(&crate::Rename {
                key: key.to_owned(),
                caller: caller.map(|c| c.as_str().to_owned()),
                agent: self.lead.clone(),
                name: name.to_owned(),
            })
        }

        fn name(&self) -> Option<String> {
            self.store
                .reads()
                .agent_name_and_state(self.lead.as_str())
                .unwrap()
                .and_then(|(name, _)| name)
        }

        fn renamed(&self) -> Vec<(String, serde_json::Value)> {
            self.store
                .reads()
                .events(0, 100)
                .unwrap()
                .into_iter()
                .filter(|e| e.kind == "agent.renamed")
                .map(|e| (e.actor, serde_json::from_str(&e.payload).unwrap()))
                .collect()
        }
    }

    #[test]
    fn renames_an_agent_for_the_human_recording_the_name_it_had() {
        let mut n = two_named();
        let answer = n.rename("r", None, "reviewer").unwrap();
        assert_eq!(
            (n.name(), n.renamed(), answer.event_ids.len()),
            (
                Some("reviewer".to_owned()),
                vec![(
                    "user".to_owned(),
                    serde_json::json!({"name": "reviewer", "previous": "lead"})
                )],
                1
            )
        );
    }

    #[test]
    fn renames_any_agent_for_an_agent_recording_which_did() {
        let mut n = two_named();
        let (lead, peer) = (n.lead.clone(), n.peer.clone());
        n.rename("self", Some(&lead), "me").unwrap();
        n.rename("o", Some(&peer), "you").unwrap();
        assert_eq!(n.name(), Some("you".to_owned()));
        let by: Vec<_> = n.renamed().into_iter().map(|(by, _)| by).collect();
        assert_eq!(by, [lead.as_str(), peer.as_str()]);
    }

    #[test]
    fn refuses_a_name_another_live_agent_holds_in_any_case() {
        let mut n = two_named();
        let taken = n.rename("r", None, "PEER");
        assert!(
            matches!(&taken, Err(crate::RenameError::NameTaken(name)) if name == "PEER"),
            "{taken:?}"
        );
        assert_eq!(n.renamed(), Vec::new());
    }

    #[test]
    fn takes_a_name_only_an_ended_agent_held() {
        let mut n = two_named();
        n.store
            .db
            .execute(
                "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
                [n.peer.as_str()],
            )
            .unwrap();
        n.rename("r", None, "peer").unwrap();
        assert_eq!(n.name(), Some("peer".to_owned()));
    }

    #[test]
    fn changes_only_the_case_of_its_own_name() {
        let mut n = two_named();
        n.rename("b", None, "Lead").unwrap();
        assert_eq!(n.name(), Some("Lead".to_owned()));
    }

    #[test]
    fn records_nothing_for_the_name_it_already_has() {
        let mut n = two_named();
        let again = n.rename("b", None, "lead").unwrap();
        assert_eq!((again.event_ids, n.renamed()), (Vec::new(), Vec::new()));
    }

    #[test]
    fn answers_a_repeat_with_the_first_answer_and_the_key_reused_for_another_name_as_a_conflict() {
        let mut n = two_named();
        let first = n.rename("r", None, "reviewer").unwrap();
        // The repeat would be no change now, but answers what the first did.
        let repeat = n.rename("r", None, "reviewer").unwrap();
        let other = n.rename("r", None, "x");
        assert_eq!(repeat, first);
        assert!(
            matches!(
                other,
                Err(crate::RenameError::Once(crate::OnceError::Conflict(_)))
            ),
            "{other:?}"
        );
    }

    #[test]
    fn refuses_to_rename_an_agent_that_has_ended_or_whose_launch_failed() {
        let refused = |state: &str| {
            let mut n = two_named();
            n.store
                .db
                .execute(
                    "UPDATE agent_sessions SET state = ? WHERE id = ?",
                    (state, n.lead.as_str()),
                )
                .unwrap();
            n.rename("r", None, "x").map_err(|e| e.to_string())
        };
        let lead = bazhen_protocol::ids::AgentId::mint(1, [1; 16]);
        assert_eq!(
            [refused("closed"), refused("failed")],
            ["closed", "failed"].map(|state| Err(format!(
                "agent {} is {state}; only an agent not ended can be renamed",
                lead.as_str()
            )))
        );
    }

    impl Named {
        fn pin(
            &mut self,
            key: &str,
            caller: Option<&AgentId>,
            pinned: bool,
        ) -> Result<bazhen_protocol::agents::AgentCommandResponse, crate::PinError> {
            self.store.pin_agent(key, caller, &self.lead, pinned)
        }

        /// Each pin and unpin recorded, as its actor and kind, oldest first.
        fn pins(&self) -> Vec<(String, String)> {
            let events = self.store.reads().events(0, 100).unwrap();
            events
                .into_iter()
                .filter(|e| ["agent.pinned", "agent.unpinned"].contains(&e.kind.as_str()))
                .map(|e| (e.actor, e.kind))
                .collect()
        }
    }

    #[test]
    fn pins_and_unpins_for_the_human_and_any_agent_recording_who_and_only_a_change() {
        let mut n = two_named();
        let (lead, peer) = (n.lead.clone(), n.peer.clone());
        let recorded = [
            n.pin("a", None, false),
            n.pin("b", None, true),
            n.pin("c", Some(&lead), true),
            n.pin("d", Some(&lead), false),
            n.pin("e", Some(&peer), true),
        ]
        .map(|answer| answer.unwrap().event_ids.len());
        assert_eq!(recorded, [0, 1, 0, 1, 1]);
        assert_eq!(
            n.pins(),
            [
                ("user".to_owned(), "agent.pinned".to_owned()),
                (lead.to_string(), "agent.unpinned".to_owned()),
                (peer.to_string(), "agent.pinned".to_owned()),
            ]
        );
    }

    #[test]
    fn answers_a_repeated_pin_as_the_first_and_its_key_for_an_unpin_as_a_conflict() {
        let mut n = two_named();
        let first = n.pin("p", None, true).unwrap();
        // The repeat would be no change now, but answers what the first did.
        let repeat = n.pin("p", None, true).unwrap();
        let other = n.pin("p", None, false);
        assert_eq!(repeat, first);
        assert!(
            matches!(
                other,
                Err(crate::PinError::Once(crate::OnceError::Conflict(_)))
            ),
            "{other:?}"
        );
    }

    #[test]
    fn refuses_to_pin_an_agent_that_has_ended() {
        let mut n = two_named();
        n.store
            .db
            .execute(
                "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
                [n.lead.as_str()],
            )
            .unwrap();
        let refused = n.pin("p", None, true).map_err(|e| e.to_string());
        assert_eq!(
            refused,
            Err(format!(
                "agent {} is closed; only an agent not ended can be pinned",
                n.lead
            ))
        );
    }

    #[test]
    fn keeps_each_rename_as_the_typescript_daemon_does_for_its_key() {
        let lead = bazhen_protocol::ids::AgentId::mint(1, [1; 16]);
        let rename = |caller: Option<&str>| crate::Rename {
            key: "r".to_owned(),
            caller: caller.map(str::to_owned),
            agent: lead.clone(),
            name: "x".to_owned(),
        };
        assert_eq!(
            [rename(None), rename(Some("agent_y"))].map(|r| r.request_text().unwrap()),
            [
                format!(
                    r#"{{"caller":null,"agentId":"{}","name":"x"}}"#,
                    lead.as_str()
                ),
                format!(
                    r#"{{"caller":"agent_y","agentId":"{}","name":"x"}}"#,
                    lead.as_str()
                ),
            ]
        );
    }

    #[test]
    fn resolves_an_agent_by_its_id_whatever_its_state_and_by_its_name_only_while_it_is_live() {
        let n = two_named();
        n.store
            .db
            .execute(
                "UPDATE agent_sessions SET state = 'closed' WHERE id = ?",
                [n.peer.as_str()],
            )
            .unwrap();
        let unknown = bazhen_protocol::ids::AgentId::mint(9, [9; 16]);
        let reads = n.store.reads();
        assert_eq!(
            ["LEAD", "peer", n.peer.as_str(), unknown.as_str(), "nobody"]
                .map(|r| reads.resolve_agent(r).unwrap()),
            [
                Some(n.lead.as_str().to_owned()),
                None,
                Some(n.peer.as_str().to_owned()),
                None,
                None
            ]
        );
    }

    #[test]
    fn reads_a_failure_and_a_record_past_a_key_named_like_serde_json_raw_value() {
        let dir = TempDir::new("raw-value-key");
        let mut store = store(&dir);
        store
            .db
            .execute_batch(
                r#"INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.failed', 'agent', 'agent_01',
                     'system', '{"$serde_json::private::RawValue":"[","detail":"why"}' FROM host;
                 INSERT INTO events (host_id, ts, type, entity_type, entity_id, actor, payload)
                   SELECT id, '2026-11-20T00:00:00.000Z', 'agent.failed', 'agent', 'agent_02',
                     'system', '{"$serde_json::private::RawValue":"{\"detail\":\"forged\"}"}'
                     FROM host;"#,
            )
            .unwrap();
        let reads = store.reads();
        assert_eq!(
            ["agent_01", "agent_02"].map(|id| reads.agent_failure_detail(id).unwrap()),
            [Some("why".to_owned()), None]
        );
        let record = serde_json::json!({
            "request": { "env": { "$serde_json::private::RawValue": "[1]", "A": "1" } },
        });
        let recalled = store
            .write(|w| -> Result<_, crate::OnceError> {
                w.remember("launch", &record)?;
                w.recall("launch")
            })
            .unwrap();
        assert_eq!(recalled, Some(record));
    }
}
