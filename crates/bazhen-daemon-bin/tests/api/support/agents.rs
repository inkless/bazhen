//! Real Claude Code agents on the daemon under test: launching one, a turn typed as a person
//! would, and what its store and debug log say of it.

use std::fs;
use std::os::unix::fs::{FileTypeExt as _, PermissionsExt as _};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bazhen_protocol::agents::{
    ActivityValue, Agent, AgentState, ExternalRef, ExternalRefKind, LaunchAgentResponse,
};
use bazhen_protocol::mail::{
    AgentMessage, AgentMessagesResponse, AnswerAttentionResponse, Attention, AttentionState,
    ListedMessage, MailboxState, SendMessageResponse,
};
use bazhen_protocol::stream::AttachmentMode;
use bazhen_protocol::tasks::{CreateTaskResponse, TaskDetail};

use super::codex::CODEX_READY;
use super::daemon::{Daemon, Ran};
use super::view::View;
use super::{Res, wait_until, wait_within};

/// Past what Claude Code takes to come up, and to answer a turn, on a loaded runner.
pub(crate) const UP: Duration = Duration::from_secs(30);

/// Past the longest a TUI was seen to take from a typed prompt to the model's request, 2.4 s on
/// an overloaded runner: a prompt still on the cursor's row this long after its Enter lost it.
const AGAIN: Duration = Duration::from_secs(3);

/// How long a launch's answer may take: as long as `bazhen agent launch` waits for it. A Codex
/// launch starts its home's app-server first, which takes seconds, tens of them when many start at
/// once.
pub(crate) const LAUNCHED: Duration = Duration::from_secs(60);

/// What Claude Code's TUI shows once it is up: its name before its version. The name alone can be in
/// what it asks before that, as whether to trust a folder.
pub(crate) const BANNER: &str = "Claude Code v";

/// How much `explanation` shows of each Claude Code debug log: its hook lines, then its end. A
/// holder's log gets as much of its end.
const EXPLAINED_HOOK_LINES: usize = 200;
const EXPLAINED_TAIL_LINES: usize = 60;

/// A task, by its short id, and the agent it was started on.
pub(crate) struct Started {
    pub(crate) task: String,
    pub(crate) agent: LaunchAgentResponse,
}

impl Started {
    /// The agent's id.
    pub(crate) fn id(&self) -> &str {
        self.agent.agent_id.as_str()
    }
}

impl Daemon {
    /// Launches Claude Code in the work directory, keyed by `key`.
    pub(crate) fn launch_agent(&self, key: &str) -> Res<LaunchAgentResponse> {
        self.launch_agent_with(serde_json::json!({ "idempotencyKey": key }))
    }

    /// Launches Claude Code with `fields` over a launch in the work directory, from the preset they
    /// name, if they name one, through the work layer's route for it.
    pub(crate) fn launch_agent_with(&self, fields: serde_json::Value) -> Res<LaunchAgentResponse> {
        let mut request = serde_json::json!({ "harness": "claude-code", "cwd": self.work() });
        if let (Some(request), serde_json::Value::Object(fields)) =
            (request.as_object_mut(), fields)
        {
            request.extend(fields);
        }
        // The daemon answers once the harness has set the agent up: for Codex, a thread on its
        // app-server, which the first launch on a home starts, so a Codex launch holds a start slot
        // until it is answered.
        let slot = match request.get("harness").and_then(serde_json::Value::as_str) {
            Some("codex") => Some(super::codex::start_slot()?),
            _ => None,
        };
        // A launch from a preset is the work layer's, on a route of its own.
        let route = match request
            .as_object_mut()
            .and_then(|request| request.remove("preset"))
        {
            Some(serde_json::Value::String(preset)) => format!("/v1/presets/{preset}/agents"),
            _ => "/v1/agents".to_owned(),
        };
        let reply = self.call_within("POST", &route, Some(&request), LAUNCHED);
        drop(slot);
        let reply = reply?;
        if reply.status != 200 {
            return Err(format!("launching answered {}: {}", reply.status, reply.text()).into());
        }
        reply.json()
    }

    /// Makes the work directory a project called `name`, so that what a person launches there is in
    /// it.
    pub(crate) fn make_work_project(&self, name: &str) -> Res<()> {
        let asked = serde_json::json!({
            "idempotencyKey": format!("project-{name}"), "name": name, "folder": self.work(),
        });
        let made = self.call("POST", "/v1/projects", Some(&asked))?;
        if made.status != 200 {
            return Err(format!("making it answered {}: {}", made.status, made.text()).into());
        }
        Ok(())
    }

    /// Launches Claude Code keyed by `key` and waits for its TUI.
    pub(crate) fn launch_up(&self, key: &str) -> Res<LaunchAgentResponse> {
        let launched = self.launch_agent(key)?;
        self.agent_shows(&launched, BANNER)?;
        Ok(launched)
    }

    /// Waits until another Claude Code session can reach the agent named `name` with
    /// `SendMessage`. Claude Code draws its banner before then: a send by name finds no one
    /// until the session's record, `sessions/<pid>.json` under `CLAUDE_CONFIG_DIR` as Claude Code
    /// 2.1.353 keeps it, names it and holds the path of its messaging socket, which is up.
    pub(crate) fn reachable_by_name(&self, name: &str) -> Res<()> {
        let sessions = self.home.join("claude/sessions");
        let records = || -> Vec<serde_json::Value> {
            fs::read_dir(&sessions)
                .into_iter()
                .flatten()
                .filter_map(|entry| fs::read_to_string(entry.ok()?.path()).ok())
                .filter_map(|text| serde_json::from_str(&text).ok())
                .collect()
        };
        let reachable = |record: &serde_json::Value| {
            record["name"] == name
                && record["messagingSocketPath"]
                    .as_str()
                    .and_then(|socket| fs::metadata(socket).ok())
                    .is_some_and(|socket| socket.file_type().is_socket())
        };
        wait_within(&format!("{name} reachable by name"), UP, || {
            Ok(records().iter().any(reachable))
        })
        .map_err(|e| {
            format!(
                "{e}: no record in {} names it with a messaging socket that is up. Claude Code may \
                 keep its session records in another form than 2.1.353 did. The records: {:?}",
                sessions.display(),
                records()
            )
            .into()
        })
    }

    /// The agent's name, as the state shows it.
    pub(crate) fn name_of(&self, agent: &str) -> Res<String> {
        Ok(self.shown_agent(agent)?.name)
    }

    /// `bazhen <args>` with the agent's id and token file, as its terminal would give them,
    /// given `UP` to end.
    pub(crate) fn as_agent(&self, agent: &str, args: &[&str]) -> Res<Ran> {
        let file = self.token_file(agent)?.display().to_string();
        self.bazhen_within(
            args,
            &[
                ("BAZHEN_AGENT_ID", agent),
                ("BAZHEN_AGENT_AUTH_FILE", &file),
            ],
            UP,
        )
    }

    /// Asks the daemon to `verb` the agent, keyed by `key`, with `fields`: the answer's status.
    pub(crate) fn agent_verb(
        &self,
        agent: &str,
        verb: &str,
        key: &str,
        fields: serde_json::Value,
    ) -> Res<u16> {
        let mut body = serde_json::json!({ "idempotencyKey": key });
        if let (Some(body), serde_json::Value::Object(fields)) = (body.as_object_mut(), fields) {
            body.extend(fields);
        }
        Ok(self
            .call("POST", &format!("/v1/agents/{agent}/{verb}"), Some(&body))?
            .status)
    }

    /// A task the human makes, keyed by `key`, started on a new agent on `harness` as `preset`, its
    /// TUI up. A lead's is in the project `lark`, made of the work directory.
    pub(crate) fn started(&self, key: &str, harness: &str, preset: &str) -> Res<Started> {
        if preset == "lead" {
            self.make_work_project("lark")?;
        }
        let slot = match harness {
            "codex" => Some(super::codex::start_slot()?),
            _ => None,
        };
        let request = serde_json::json!({
            "idempotencyKey": key,
            "title": format!("task {key}"),
            "brief": "The brief.",
            "launch": { "harness": harness, "preset": preset, "cwd": self.work() },
        });
        let reply = self.call_within("POST", "/v1/tasks", Some(&request), LAUNCHED);
        drop(slot);
        let reply = reply?;
        if reply.status != 200 {
            return Err(format!("starting answered {}: {}", reply.status, reply.text()).into());
        }
        let created: CreateTaskResponse = reply.json()?;
        let task = created.short_id.ok_or("no short id")?.to_string();
        self.on_its_agent(&task, harness)
    }

    /// "Pin Node", which `lead` makes as part of `parent` and starts on a new agent on `harness` as
    /// a worker, its TUI up.
    pub(crate) fn part(&self, lead: &str, parent: &str, harness: &str) -> Res<Started> {
        let ran = self.as_agent(
            lead,
            &[
                "tasks",
                "create",
                "--parent",
                parent,
                "--title",
                "Pin Node",
                "--brief",
                "Pin Node 24 in CI.",
                "--launch",
                harness,
                "--as",
                "worker",
            ],
        )?;
        if ran.code != Some(0) {
            return Err(ran.out().into());
        }
        self.on_its_agent(&printed_after(&ran.out(), "created ")?, harness)
    }

    /// `task`, a short id, with the agent on it, once that agent's TUI, `harness`'s, is up.
    pub(crate) fn on_its_agent(&self, task: &str, harness: &str) -> Res<Started> {
        let detail = self.task_detail(task)?;
        let on = detail
            .assignments
            .into_iter()
            .find(|a| a.end_reason.is_none())
            .ok_or_else(|| format!("nobody is on {task}"))?;
        let agent = LaunchAgentResponse {
            terminal_id: self.shown_agent(on.agent_id.as_str())?.terminal_id,
            agent_id: on.agent_id,
            event_ids: Vec::new(),
            model: None,
            effort: None,
        };
        let up = if harness == "codex" {
            CODEX_READY
        } else {
            BANNER
        };
        self.agent_shows(&agent, up)?;
        Ok(Started {
            task: task.to_owned(),
            agent,
        })
    }

    /// `task`, with its brief and every assignment it has had.
    pub(crate) fn task_detail(&self, task: &str) -> Res<TaskDetail> {
        self.call("GET", &format!("/v1/tasks/{task}"), None::<&()>)?
            .json()
    }

    /// Mail from the human to the agent, keyed by `key`: the message's id.
    pub(crate) fn mail(&self, agent: &str, key: &str, body: &str) -> Res<String> {
        let reply = self.call(
            "POST",
            &format!("/v1/agents/{agent}/messages"),
            Some(&serde_json::json!({ "idempotencyKey": key, "body": body })),
        )?;
        Ok(reply.json::<SendMessageResponse>()?.message_id.to_string())
    }

    /// Every message `agent` sent or was sent through Bazhen, the oldest first.
    pub(crate) fn mailed(&self, agent: &str) -> Res<Vec<AgentMessage>> {
        let mut found = Vec::new();
        let mut query = String::new();
        loop {
            let path = format!("/v1/agents/{agent}/messages{query}");
            let page: AgentMessagesResponse = self.call("GET", &path, None::<&()>)?.json()?;
            found.extend(page.messages.into_iter().filter_map(|listed| match listed {
                ListedMessage::Mailed(message) => Some(message),
                ListedMessage::Observed(_) | ListedMessage::Away(_) => None,
            }));
            let Some(next) = page.next else { break };
            query = format!("?before={next}");
        }
        found.reverse();
        Ok(found)
    }

    /// Waits within `within` until the message is in `state`.
    pub(crate) fn message_becomes(
        &self,
        id: &str,
        state: MailboxState,
        within: Duration,
    ) -> Res<()> {
        wait_within(&format!("message {id} {state:?}"), within, || {
            Ok(self
                .state()?
                .messages
                .into_iter()
                .any(|m| m.id.as_str() == id && m.state == state))
        })
    }

    /// The open attention items that name `text`, in their summaries or in the commands they ask to
    /// run: a title is cut where its command is long.
    pub(crate) fn open_naming(&self, text: &str) -> Res<Vec<Attention>> {
        let names = |item: &Attention| {
            let command = item.detail.as_ref().and_then(|d| d.command.as_ref());
            item.summary.contains(text) || command.is_some_and(|command| command.contains(text))
        };
        Ok(self
            .state()?
            .attention
            .into_iter()
            .filter(|item| item.state == AttentionState::Open && names(item))
            .collect())
    }

    /// Answers the attention item with `decision`, as the human would.
    pub(crate) fn answer(&self, item: &Attention, key: &str, decision: &str) -> Res<()> {
        let reply = self.call(
            "POST",
            &format!("/v1/attention/{}/answer", item.id),
            Some(&serde_json::json!({ "idempotencyKey": key, "decision": decision })),
        )?;
        if reply.status == 200 {
            Ok(())
        } else {
            Err(format!(
                "answering {} answered {}: {}",
                item.id,
                reply.status,
                reply.text()
            )
            .into())
        }
    }

    /// Denies the attention item for `reason`, as the human would: whether the daemon says the
    /// agent was given it.
    pub(crate) fn deny_for(&self, item: &Attention, reason: &str) -> Res<Option<bool>> {
        let reply = self.call(
            "POST",
            &format!("/v1/attention/{}/answer", item.id),
            Some(&serde_json::json!({
                "idempotencyKey": "deny", "decision": "deny", "reason": reason,
            })),
        )?;
        if reply.status != 200 {
            return Err(format!("denying answered {}: {}", reply.status, reply.text()).into());
        }
        let answer: AnswerAttentionResponse = serde_json::from_str(&reply.text())?;
        Ok(answer.reason_given)
    }

    /// The agent as `/v1/state` shows it now, which must be there.
    pub(crate) fn shown_agent(&self, agent: &str) -> Res<Agent> {
        self.agent(agent)?
            .ok_or_else(|| format!("no agent {agent} in the state").into())
    }

    /// The effort the agent is shown to run at, once it is another than `before`, within `UP`.
    pub(crate) fn runs_at_after(&self, agent: &str, before: Option<&str>) -> Res<Option<String>> {
        let mut now = None;
        wait_within(
            &format!("{agent} to run at another effort than {before:?}"),
            UP,
            || {
                let usage = self.shown_agent(agent)?.usage;
                now = usage.and_then(|usage| usage.effort.map(|effort| effort.as_str().to_owned()));
                Ok(now.as_deref() != before)
            },
        )?;
        Ok(now)
    }

    /// Waits until the agent is in `state`, within `UP`.
    pub(crate) fn agent_becomes(&self, agent: &str, state: AgentState) -> Res<()> {
        wait_within(&format!("{agent} to be {state:?}"), UP, || {
            Ok(self.shown_agent(agent)?.state == state)
        })
    }

    /// Waits until the agent's harness has shown its first sign of life, which makes it running.
    pub(crate) fn agent_running(&self, agent: &str) -> Res<()> {
        self.agent_becomes(agent, AgentState::Running)
    }

    /// What the agent's harness last said it is doing.
    pub(crate) fn doing(&self, agent: &str) -> Res<Option<ActivityValue>> {
        Ok(self.shown_agent(agent)?.activity.map(|a| a.value))
    }

    /// Waits within `within` until the agent's harness says it is doing `value`.
    pub(crate) fn doing_becomes(
        &self,
        agent: &str,
        value: ActivityValue,
        within: Duration,
    ) -> Res<()> {
        wait_within(&format!("{agent} {value:?}"), within, || {
            Ok(self.doing(agent)? == Some(value))
        })
    }

    /// Waits until the agent's terminal shows `text`, within `UP`. One that never does fails
    /// with the screen it showed last.
    pub(crate) fn agent_shows(&self, launched: &LaunchAgentResponse, text: &str) -> Res<String> {
        let terminal = terminal(launched)?;
        let mut screen = String::new();
        wait_within(&format!("{text:?} on {terminal}"), UP, || {
            screen = self.screen(&terminal)?;
            Ok(screen.contains(text))
        })
        .map_err(|e| format!("{e}, showing:\n{screen}"))?;
        Ok(screen)
    }

    /// Submits a prompt in the agent's TUI through a view, as a person would. Until a TUI draws
    /// the text it may still hold it as a paste and take an Enter for a newline in it, so Enter
    /// waits for one more copy of `text` on the cursor's row, where the TUI takes input; a copy
    /// on another row, such as a startup tip, never counts. `text` must fit on one row.
    ///
    /// A drawn prompt can still lose its Enter: Claude Code, booting, holds a Return back while it
    /// settles a paste and can drop it. So Enter goes again every `AGAIN` until the copy leaves
    /// the cursor's row, which the TUI empties on a submit. Another Enter goes only while the
    /// text is unsent, so it can't submit it twice: a held Return is one flag, and an empty
    /// composer, Claude Code's or Codex's, ignores an Enter. A prompt that ends the TUI, which
    /// leaves no row to read, goes through `prompt_in`.
    pub(crate) fn prompt(&self, launched: &LaunchAgentResponse, text: &str) -> Res<()> {
        let terminal = terminal(launched)?;
        let view = self.view(&terminal, AttachmentMode::Interactive)?;
        view.drive()?;
        let before = self.typed(&view, &terminal, text)?;
        let mut pressed: Option<Instant> = None;
        wait_until("the typed prompt submitted", || {
            if self.at_cursor(&terminal, text)? <= before {
                return Ok(true);
            }
            if pressed.is_none_or(|at| at.elapsed() >= AGAIN) {
                view.type_text("\r")?;
                pressed = Some(Instant::now());
            }
            Ok(false)
        })
        .map_err(|e| self.with_cursor(&terminal, &e))?;
        view.close();
        Ok(())
    }

    /// As `prompt`, in `terminal`, whatever program runs there, with one Enter and no check that
    /// it was taken.
    pub(crate) fn prompt_in(&self, terminal: &str, text: &str) -> Res<()> {
        let view = self.view(terminal, AttachmentMode::Interactive)?;
        view.drive()?;
        self.typed(&view, terminal, text)?;
        view.type_text("\r")?;
        view.close();
        Ok(())
    }

    /// Waits until the agent's TUI, its banner shown, takes typing: it draws `text`, which stays
    /// unsent. Claude Code misses a change of theme in the moment after it first asks for the
    /// terminal's colours, and it reads what it is sent in order, so by then that is behind it.
    #[cfg(target_os = "linux")]
    pub(crate) fn takes_typing(&self, launched: &LaunchAgentResponse, text: &str) -> Res<()> {
        let terminal = terminal(launched)?;
        self.agent_shows(launched, BANNER)?;
        let view = self.view(&terminal, AttachmentMode::Interactive)?;
        view.drive()?;
        self.typed(&view, &terminal, text)?;
        view.close();
        Ok(())
    }

    /// Types `text` through `view` and waits until one more copy of it is on `terminal`'s
    /// cursor's row: how many were there before.
    fn typed(&self, view: &View, terminal: &str, text: &str) -> Res<usize> {
        let before = self.at_cursor(terminal, text)?;
        view.type_text(text)?;
        wait_until("the typed prompt on the cursor's row", || {
            Ok(self.at_cursor(terminal, text)? > before)
        })
        .map_err(|e| self.with_cursor(terminal, &e))?;
        Ok(before)
    }

    /// As `prompt_in`, typed straight at the terminal's holder over a writer connection of its own:
    /// for while no daemon holds the writer slot.
    pub(crate) fn prompt_on_holder(&self, terminal: &str, text: &str) -> Res<()> {
        let before = self.at_cursor(terminal, text)?;
        self.type_on_holder(terminal, text)?;
        wait_until("the typed prompt on the cursor's row", || {
            Ok(self.at_cursor(terminal, text)? > before)
        })
        .map_err(|e| self.with_cursor(terminal, &e))?;
        self.type_on_holder(terminal, "\r")
    }

    /// `e`, with the screen `terminal` shows and the row its cursor is on.
    fn with_cursor(&self, terminal: &str, e: &dyn std::fmt::Display) -> String {
        match self.cursor_and_screen(terminal) {
            Ok(shown) => format!("{e}, {shown}"),
            Err(read) => format!("{e}, and the screen unread: {read}"),
        }
    }

    /// The row `terminal`'s cursor is on and the screen it shows.
    fn cursor_and_screen(&self, terminal: &str) -> Res<String> {
        let shown = self.holder_shows(terminal)?;
        Ok(format!(
            "the cursor on row {} of:\n{}",
            shown.cursor.1,
            shown.screen().join("\n")
        ))
    }

    /// How many copies of `text` the row `terminal`'s cursor is on holds.
    fn at_cursor(&self, terminal: &str, text: &str) -> Res<usize> {
        let shown = self.holder_shows(terminal)?;
        Ok(shown
            .screen()
            .get(usize::from(shown.cursor.1))
            .map_or(0, |row| row.matches(text).count()))
    }

    /// What the transcript the agent's Claude Code hooks last named holds, as the daemon
    /// recorded its path: nothing while there is no path or no file.
    pub(crate) fn transcript(&self, agent: &str) -> Res<String> {
        Ok(self
            .transcript_path(agent)?
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default())
    }

    /// Replaces what the agent's recorded transcript holds, as Claude Code would write it.
    pub(crate) fn rewrite_transcript(&self, agent: &str, text: &str) -> Res<()> {
        let path = self
            .transcript_path(agent)?
            .ok_or_else(|| format!("no transcript recorded for {agent}"))?;
        Ok(fs::write(path, text)?)
    }

    fn transcript_path(&self, agent: &str) -> Res<Option<PathBuf>> {
        let path: Option<String> =
            self.store_row("SELECT transcript FROM agent_sessions WHERE id = ?1", agent)?;
        Ok(path.map(PathBuf::from))
    }

    /// The daemon's log, then for each Claude Code agent its screen, with the row its cursor is
    /// on, and from its debug log, written when the daemon runs with `DEBUG=1`, the hooks it ran
    /// and its last lines. A hook missing from the debug log never ran; for one there that the
    /// daemon didn't act on, its log says why. The screen says what the TUI held: a prompt still
    /// on the cursor's row was typed but never submitted.
    pub(crate) fn explanation(&self) -> String {
        let mut parts = vec![format!("---- the daemon's log\n{}", self.log())];
        parts.extend(self.holder_logs());
        let sessions = self.claude_sessions().unwrap_or_else(|e| {
            parts.push(format!("---- no sessions read from the store: {e}"));
            Vec::new()
        });
        for (agent, session) in sessions {
            let screen = self
                .terminal_of(&agent)
                .and_then(|terminal| self.cursor_and_screen(&terminal));
            parts.push(match screen {
                Ok(shown) => format!("---- agent {agent}, its screen, {shown}"),
                Err(e) => format!("---- agent {agent}, its screen unread: {e}"),
            });
            let file = self.home.join(format!("claude/debug/{session}.txt"));
            let Ok(log) = fs::read_to_string(&file) else {
                parts.push(format!(
                    "---- agent {agent} (session {session}) wrote no debug log"
                ));
                continue;
            };
            let lines: Vec<&str> = log.lines().collect();
            let hooks: Vec<&str> = lines
                .iter()
                .copied()
                .filter(|l| l.to_lowercase().contains("hook"))
                .collect();
            parts.push(format!(
                "---- agent {agent} (session {session}), the hooks in its debug log\n{}",
                last(&hooks, EXPLAINED_HOOK_LINES).join("\n")
            ));
            parts.push(format!(
                "---- agent {agent}, the end of its debug log\n{}",
                last(&lines, EXPLAINED_TAIL_LINES).join("\n")
            ));
        }
        parts.join("\n")
    }

    /// The end of each holder's log, under its file's name.
    fn holder_logs(&self) -> Vec<String> {
        let mut files: Vec<PathBuf> = fs::read_dir(self.holders())
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "log"))
            .collect();
        files.sort();
        files
            .iter()
            .map(|file| {
                let log = fs::read_to_string(file).unwrap_or_else(|e| format!("unread: {e}"));
                let lines: Vec<&str> = log.lines().collect();
                format!(
                    "---- the end of the holder's log {}\n{}",
                    file.display(),
                    last(&lines, EXPLAINED_TAIL_LINES).join("\n")
                )
            })
            .collect()
    }

    /// `done`'s value, or a failure that carries `explanation` after its own.
    pub(crate) fn explained<T>(&self, done: Res<T>) -> Res<T> {
        done.map_err(|e| format!("{e}\n{}", self.explanation()).into())
    }

    /// Each Claude Code agent's id and the session it is bound to, as the store has them.
    fn claude_sessions(&self) -> Res<Vec<(String, String)>> {
        let refs: Vec<(String, String)> = self.store_rows(
            "SELECT id, external_ref FROM agent_sessions WHERE external_ref IS NOT NULL",
        )?;
        Ok(refs
            .into_iter()
            .filter_map(|(agent, external)| {
                let external: ExternalRef = serde_json::from_str(&external).ok()?;
                (external.kind == ExternalRefKind::ClaudeSession).then_some((agent, external.id))
            })
            .collect())
    }

    /// The file the hook link runs, every link resolved: the one copy under the hook directory
    /// that is the link's file.
    #[cfg(target_os = "linux")]
    pub(crate) fn hook_client(&self) -> Res<PathBuf> {
        let dir = self.home.join("state/hook");
        let link = dir.join("bazhen-hook");
        let copies: Vec<PathBuf> = fs::read_dir(&dir)?
            .filter_map(|entry| Some(entry.ok()?.path().join("bazhen-hook")))
            .filter(|copy| same_file(copy, &link))
            .collect();
        match copies.as_slice() {
            [copy] => Ok(fs::canonicalize(copy)?),
            _ => Err(format!(
                "the hook link is {} copies under {}",
                copies.len(),
                dir.display()
            )
            .into()),
        }
    }

    /// The command line of the agent's process.
    #[cfg(target_os = "linux")]
    pub(crate) fn agent_command(&self, agent: &str) -> Res<Vec<String>> {
        let cmdline = fs::read(format!("/proc/{}/cmdline", self.agent_pid(agent)?))?;
        Ok(cmdline
            .split(|b| *b == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect())
    }

    /// The pid of the `bazhen mcp` that Codex runs for the agent's thread.
    #[cfg(target_os = "linux")]
    pub(crate) fn mcp_helper(&self, agent: &str) -> Res<String> {
        match self.mcp_helpers(agent)?.as_slice() {
            [pid] => Ok(pid.clone()),
            found => Err(format!("expected one bazhen mcp for {agent}, found {found:?}").into()),
        }
    }

    /// The pids of every `bazhen mcp` that runs for the agent: one for each thread the daemon
    /// loaded for it that Codex still has loaded.
    #[cfg(target_os = "linux")]
    pub(crate) fn mcp_helpers(&self, agent: &str) -> Res<Vec<String>> {
        self.helpers(agent, &["mcp"])
    }

    /// The pids of every program that runs as the agent with `first` as its first arguments.
    #[cfg(target_os = "linux")]
    pub(crate) fn helpers(&self, agent: &str, first: &[&str]) -> Res<Vec<String>> {
        let socket = format!("BAZHEN_SOCKET={}", self.socket().display());
        let agent_id = format!("BAZHEN_AGENT_ID={agent}");
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc")?.flatten() {
            let read = |name| fs::read(entry.path().join(name)).unwrap_or_default();
            let (args, env) = (read("cmdline"), read("environ"));
            let has = |var: &String| env.split(|b| *b == 0).any(|v| v == var.as_bytes());
            let mut args = args.split(|b| *b == 0).skip(1);
            let runs = first.iter().all(|arg| args.next() == Some(arg.as_bytes()));
            if runs && has(&socket) && has(&agent_id) {
                found.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(found)
    }

    /// The environment the agent's process runs with, as its own tools see it.
    #[cfg(target_os = "linux")]
    pub(crate) fn agent_env(&self, agent: &str) -> Res<std::collections::BTreeMap<String, String>> {
        self.terminal_env(&self.terminal_of(agent)?)
    }

    /// Makes the holder running `terminal` unreachable, as a socket this user may not connect to
    /// would, until the guard drops. The holder and its terminal keep running.
    pub(crate) fn block_holder(&self, terminal: &str) -> Res<Blocked> {
        let socket = self.holder_at(terminal);
        let mode = fs::metadata(&socket)?.permissions().mode();
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o000))?;
        Ok(Blocked { socket, mode })
    }

    /// The working directory of the daemon serving this home.
    #[cfg(target_os = "linux")]
    pub(crate) fn daemon_cwd(&self) -> Res<PathBuf> {
        Ok(fs::read_link(self.daemon_proc()?.join("cwd"))?)
    }

    /// Its process.
    #[cfg(target_os = "linux")]
    pub(crate) fn daemon_pid(&self) -> Res<u32> {
        let proc = self.daemon_proc()?;
        let pid = proc.file_name().and_then(|name| name.to_str());
        Ok(pid.ok_or("no pid")?.parse()?)
    }

    /// The environment that daemon was started with, but for the record of it that `bazhen start`
    /// hands it.
    #[cfg(target_os = "linux")]
    pub(crate) fn own_env(&self) -> Res<std::collections::BTreeMap<String, String>> {
        let environ = fs::read(self.daemon_proc()?.join("environ"))?;
        Ok(environ
            .split(|b| *b == 0)
            .filter_map(|var| {
                let var = String::from_utf8_lossy(var);
                let (name, value) = var.split_once('=')?;
                (name != "BAZHEN_CAPTURE").then(|| (name.to_owned(), value.to_owned()))
            })
            .collect())
    }

    /// Where `/proc` has the daemon serving this home, found by its environment rather than as a
    /// child, since `bazhen start` detaches it.
    #[cfg(target_os = "linux")]
    fn daemon_proc(&self) -> Res<PathBuf> {
        let home = format!("BAZHEN_HOME={}", self.home.display());
        let binary = self.home.join("target/release/bazhen-daemon");
        for entry in fs::read_dir("/proc")?.flatten() {
            let proc = entry.path();
            // A process that ended, or isn't this user's to read, is no daemon of this home.
            let (Ok(exe), Ok(environ)) = (
                fs::read_link(proc.join("exe")),
                fs::read(proc.join("environ")),
            ) else {
                continue;
            };
            if exe == binary && environ.split(|b| *b == 0).any(|var| var == home.as_bytes()) {
                return Ok(proc);
            }
        }
        Err(format!("no daemon for {}", self.home.display()).into())
    }
}

/// The terminal a launch started.
pub(crate) fn terminal(launched: &LaunchAgentResponse) -> Res<String> {
    Ok(launched
        .terminal_id
        .as_ref()
        .ok_or("a launch with no terminal")?
        .to_string())
}

fn last<'a>(lines: &'a [&'a str], most: usize) -> &'a [&'a str] {
    lines
        .get(lines.len().saturating_sub(most)..)
        .unwrap_or_default()
}

/// Whether `a` and `b` are one file, either a link to it or a hard link of it.
#[cfg(target_os = "linux")]
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

/// A holder socket made unreachable, put back when this drops.
#[derive(Debug)]
pub(crate) struct Blocked {
    socket: PathBuf,
    mode: u32,
}

impl Drop for Blocked {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.socket, fs::Permissions::from_mode(self.mode));
    }
}

/// The word `out` has right after `lead`, such as the id in "sent msg_…".
pub(crate) fn printed_after(out: &str, lead: &str) -> Res<String> {
    out.split(lead)
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .map(str::to_owned)
        .ok_or_else(|| format!("no {lead:?} in {out:?}").into())
}
