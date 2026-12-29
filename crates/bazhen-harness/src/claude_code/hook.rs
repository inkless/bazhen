//! Claude Code's hooks as the daemon acts on them, whatever Claude Code calls them. The daemon
//! never sees Claude Code's formats.

use super::APPROVAL_WAIT_MS;
use crate::asked::Questions;
use crate::detail::ToolInput;
use crate::js::Js;
use crate::text::{count, iso_of_unix_seconds, utf16_len, whole};
use crate::title::{self, Title};
use crate::{
    Gate, HarnessActivity, Held, Ingested, Keyed, LimitStop, Observed, Origin, Reply, SentMessage,
    SessionRef, ToolKey,
};
use bazhen_core::cost::{Spend, Spent};
use bazhen_core::mail::mail_label;
use bazhen_protocol::agent_events::{CompactedSign, ReadySign};
use bazhen_protocol::agents::{
    ActivityValue, BACKGROUND_MAX, BackgroundItem, BackgroundKind, ExternalRefKind,
    USAGE_LIMITS_MAX, Usage, UsageLimit,
};
use bazhen_protocol::ids::AgentId;
use bazhen_protocol::mail::ApprovalDetail;
use bazhen_protocol::names::Effort;

/// One of the hooks a launch installed, read.
#[derive(Clone, PartialEq)]
pub(super) enum Hook {
    /// The waiter; `session_started` when it runs for a `SessionStart`, which may move the
    /// binding, and `compacted` when that `SessionStart` only compacted the session the agent is
    /// in.
    Wait {
        session_started: bool,
        compacted: bool,
        /// The turn whose end this waiter runs for, as the Stop or `StopFailure` report says too.
        turn_end: Option<TurnEnd>,
        /// What that end's list leaves in the background, as the Stop report says too.
        background: Option<Vec<BackgroundItem>>,
    },
    ToolStarted {
        tool: ToolKey,
        use_id: String,
    },
    Permission {
        summary: String,
        tool: ToolKey,
        detail: Option<ApprovalDetail>,
        input: Option<ToolInput>,
    },
    /// The agent asks the human a question, or several.
    Question {
        asked: Questions,
        tool: ToolKey,
    },
    PromptStarted {
        prompt: String,
        prompt_id: Option<String>,
    },
    TurnEnded {
        prompt_id: Option<String>,
        left: Option<Left>,
        background: Option<Vec<BackgroundItem>>,
    },
    TurnFailed {
        prompt_id: Option<String>,
        error: Option<String>,
        left: Option<Left>,
    },
    ToolSettled {
        use_id: String,
        /// A `PostToolUse`, whose reply can fold mail into the turn; a failed call's can't.
        fold: Option<Fold>,
    },
    /// The status line redrew, saying which model runs and how full its context is, and what it has
    /// cost.
    Statusline {
        usage: Box<Usage>,
        /// How full its context is in tokens, as [`Observed::Filled`] when it says.
        filled: Option<Observed>,
        spent: Option<Spent>,
    },
    SubagentStarted {
        id: String,
    },
    SubagentStopped {
        id: String,
    },
    Ignored,
}

/// A prompt is what the human typed, and a summary quotes a tool call or a question: each shows
/// only how long it is.
impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Wait {
                session_started,
                compacted,
                turn_end,
                background,
            } => f
                .debug_struct("Wait")
                .field("session_started", session_started)
                .field("compacted", compacted)
                .field("turn_end", turn_end)
                .field("background", background)
                .finish(),
            Self::ToolStarted { tool, use_id } => f
                .debug_struct("ToolStarted")
                .field("tool", tool)
                .field("use_id", use_id)
                .finish(),
            Self::Permission {
                summary,
                tool,
                detail,
                input,
            } => f
                .debug_struct("Permission")
                .field("summary", &summary.len())
                .field("tool", tool)
                .field("detail", detail)
                .field("input", input)
                .finish(),
            Self::Question { asked, tool } => f
                .debug_struct("Question")
                .field("asked", asked)
                .field("tool", tool)
                .finish(),
            Self::PromptStarted { prompt, prompt_id } => f
                .debug_struct("PromptStarted")
                .field("prompt", &prompt.len())
                .field("prompt_id", prompt_id)
                .finish(),
            Self::TurnEnded {
                prompt_id,
                left,
                background,
            } => f
                .debug_struct("TurnEnded")
                .field("prompt_id", prompt_id)
                .field("left", left)
                .field("background", background)
                .finish(),
            Self::TurnFailed {
                prompt_id,
                error,
                left,
            } => f
                .debug_struct("TurnFailed")
                .field("prompt_id", prompt_id)
                .field("error", error)
                .field("left", left)
                .finish(),
            Self::ToolSettled { use_id, fold } => f
                .debug_struct("ToolSettled")
                .field("use_id", use_id)
                .field("fold", fold)
                .finish(),
            Self::Statusline {
                usage,
                filled,
                spent,
            } => f
                .debug_struct("Statusline")
                .field("usage", usage)
                .field("filled", filled)
                .field("spent", spent)
                .finish(),
            Self::SubagentStarted { id } => {
                f.debug_struct("SubagentStarted").field("id", id).finish()
            }
            Self::SubagentStopped { id } => {
                f.debug_struct("SubagentStopped").field("id", id).finish()
            }
            Self::Ignored => f.write_str("Ignored"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TurnEnd {
    prompt_id: Option<String>,
    failed: bool,
    error: Option<String>,
}

/// The subagents still at work as a turn of the agent's own ended, as
/// [`Observed::SubagentsLeft`] has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Left {
    running: Vec<String>,
    others: bool,
}

impl From<Left> for Observed {
    fn from(Left { running, others }: Left) -> Self {
        Self::SubagentsLeft { running, others }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fold {
    prompt_id: Option<String>,
    /// The agent's own `SendMessage`, to the session `to` names.
    sent: Option<SentMessage>,
}

/// Reads one hook's report: the facts it gives, in the order the daemon applies them, and how
/// to answer it.
pub(super) fn ingest(event: &str, payload: &Js, agent: &AgentId, offered: &[String]) -> Ingested {
    let hook = read_hook(event, payload);
    let activity = activity_of(&hook);
    // A turn's end settles the mail it took before its activity is recorded, so the idle it
    // reports comes after every message that turn carried.
    let ends_turn = matches!(
        hook,
        Hook::Wait { .. } | Hook::TurnEnded { .. } | Hook::TurnFailed { .. }
    );
    // A turn's end closes the questions it asked, whoever's session it was.
    let turn_over = matches!(hook, Hook::TurnEnded { .. } | Hook::TurnFailed { .. });
    let (before, after) = if ends_turn {
        (None, activity)
    } else {
        (activity, None)
    };
    let read = facts_of(hook, offered);
    // A waiter's report counts only from the agent's own session, its activity with it.
    let after_gate = if read.reply_gate == Gate::Owner {
        Gate::Owner
    } else {
        Gate::InSession
    };
    let facts = before
        .map(|a| (Gate::InSession, Observed::Activity(a)))
        .into_iter()
        .chain(read.facts)
        .chain(after.map(|a| (after_gate, Observed::Activity(a))))
        .chain(turn_over.then_some((Gate::None, Observed::TurnOver)));
    Ingested {
        observed: facts
            .map(|(gate, fact)| Keyed::agent(agent, gate, fact))
            .collect(),
        origin: Some(origin_of(payload)),
        reply: read.reply,
        reply_gate: read.reply_gate,
    }
}

/// What a hook says beyond the activity it reports, each fact under its gate, and its reply.
struct Said {
    facts: Vec<(Gate, Observed)>,
    reply: Reply,
    reply_gate: Gate,
}

/// What a waiter says past the agent being ready: a session that started, and maybe compacted,
/// and the end of the turn it runs for.
fn waited(session_started: bool, compacted: bool, turn_end: Option<TurnEnd>) -> Vec<Observed> {
    let mut facts = Vec::new();
    if session_started {
        facts.push(Observed::SessionStarted { compacted });
        if compacted {
            let sign = CompactedSign::ClaudeHook;
            facts.push(Observed::Compacted { sign });
        }
    }
    facts.extend(turn_end.map(|end| match end {
        TurnEnd {
            prompt_id,
            failed: true,
            error,
        } => Observed::TurnFailed { prompt_id, error },
        TurnEnd { prompt_id, .. } => Observed::TurnEnded { prompt_id },
    }));
    facts
}

/// What the end of a turn says besides the activity it leaves: how the turn `ended`, and the
/// subagents still at work.
fn turn_end(ended: Observed, left: Option<Left>) -> impl Iterator<Item = (Gate, Observed)> {
    let ready = Observed::Ready {
        sign: ReadySign::ClaudeHook,
    };
    let left = left.map(|left| (Gate::InSession, left.into()));
    [(Gate::Owner, ready), (Gate::Owner, ended)]
        .into_iter()
        .chain(left)
}

/// The hook that asks the human about `tool`, held for the inbox's answer.
fn held(tool: ToolKey) -> Reply {
    Reply::Hold(Held::Approval {
        key: tool,
        wait_ms: Some(APPROVAL_WAIT_MS),
    })
}

/// What a prompt says: the background tasks that have ended, then its start, with those of the
/// `offered` wakes it carries, and its turn's.
fn prompt_started(
    prompt: &str,
    prompt_id: Option<String>,
    offered: &[String],
    ready: Observed,
) -> Vec<(Gate, Observed)> {
    let carries = offered
        .iter()
        .filter(|id| carries_wake(prompt, id))
        .cloned()
        .collect();
    let over = background_over(prompt);
    let over = (!over.is_empty()).then_some((Gate::InSession, Observed::BackgroundOver(over)));
    let started = [
        ready,
        Observed::PromptStarted { prompt_id, carries },
        Observed::TurnStarted,
    ];
    over.into_iter()
        .chain(started.map(|fact| (Gate::Owner, fact)))
        .collect()
}

fn facts_of(hook: Hook, offered: &[String]) -> Said {
    let (none, in_session, owner) = (Gate::None, Gate::InSession, Gate::Owner);
    let mut facts: Vec<(Gate, Observed)> = Vec::new();
    let ready = Observed::Ready {
        sign: ReadySign::ClaudeHook,
    };
    let (mut reply, mut reply_gate) = (Reply::Quiet, none);
    match hook {
        Hook::Wait {
            session_started,
            compacted,
            turn_end,
            background,
        } => {
            facts.push((owner, ready));
            let waited = waited(session_started, compacted, turn_end);
            facts.extend(waited.into_iter().map(|fact| (owner, fact)));
            facts.extend(background.map(|items| (owner, Observed::Background(items))));
            (reply, reply_gate) = (Reply::Hold(Held::Waiter), owner);
        }
        Hook::Permission {
            summary,
            tool,
            detail,
            input,
        } => {
            facts.push((
                none,
                Observed::ApprovalAsked {
                    key: tool.clone(),
                    summary,
                    detail,
                    input,
                },
            ));
            reply = held(tool);
        }
        Hook::Question { asked, tool } => {
            if asked.here {
                reply = held(tool.clone());
            }
            facts.push((none, asked.fact(tool)));
        }
        Hook::PromptStarted { prompt, prompt_id } => {
            facts.extend(prompt_started(&prompt, prompt_id, offered, ready));
        }
        Hook::TurnEnded {
            prompt_id,
            left,
            background,
        } => {
            facts.extend(turn_end(Observed::TurnEnded { prompt_id }, left));
            facts.extend(background.map(|items| (in_session, Observed::Background(items))));
        }
        Hook::TurnFailed {
            prompt_id,
            error,
            left,
        } => facts.extend(turn_end(Observed::TurnFailed { prompt_id, error }, left)),
        Hook::ToolStarted { tool, use_id } => {
            facts.push((none, Observed::ToolStarted { key: tool, use_id }));
        }
        Hook::ToolSettled { use_id, fold } => {
            let settled = Observed::ToolSettled {
                use_id: use_id.clone(),
            };
            facts.push((none, settled));
            if let Some(Fold { prompt_id, sent }) = fold {
                facts.push((owner, ready));
                facts.extend(sent.map(|sent| (owner, Observed::MessageObserved { use_id, sent })));
                if let Some(prompt_id) = prompt_id {
                    (reply, reply_gate) = (Reply::Hold(Held::Fold { prompt_id }), owner);
                }
            }
        }
        Hook::Statusline {
            usage,
            filled,
            spent,
        } => {
            let usage = *usage;
            facts.push((in_session, Observed::Usage { usage, spent }));
            facts.extend(filled.map(|filled| (in_session, filled)));
        }
        // What a subagent does is the agent's activity, from its session alone; the requests a
        // stopped one made are over whoever's session it ran in.
        Hook::SubagentStarted { id } => {
            facts.push((in_session, Observed::SubagentStarted { id }));
        }
        Hook::SubagentStopped { id } => facts.extend([
            (in_session, Observed::SubagentStopped { id: id.clone() }),
            (none, Observed::SubagentOver { id }),
        ]),
        Hook::Ignored => {}
    }
    Said {
        facts,
        reply,
        reply_gate,
    }
}

/// Whether a prompt carries this message as a wake handed it over, rather than naming its id in
/// passing, as a human or a background subagent quoting it might. Claude Code wraps the wake in
/// text of its own and rewrites tags in it, so the label is looked for anywhere. Mail can't fake
/// one, since a wake marks every label a body quotes; a label a person types, or a subagent
/// repeats, into a prompt still counts.
pub(super) fn carries_wake(prompt: &str, id: &str) -> bool {
    prompt.contains(&mail_label(id))
}

pub(super) fn read_hook(event: &str, payload: &Js) -> Hook {
    match event {
        "wait" => Hook::Wait {
            session_started: str_field(payload, "hook_event_name") == Some("SessionStart"),
            compacted: str_field(payload, "source") == Some("compact"),
            turn_end: turn_end_of(payload),
            background: background_of(payload),
        },
        "PreToolUse" => match str_field(payload, "tool_use_id") {
            Some(use_id) => Hook::ToolStarted {
                tool: tool_key(payload),
                use_id: use_id.to_owned(),
            },
            None => Hook::Ignored,
        },
        "statusline" => Hook::Statusline {
            usage: Box::new(usage_of(payload)),
            filled: filled_of(payload),
            spent: spent_of(payload),
        },
        "SubagentStart" | "SubagentStop" => match str_field(payload, "agent_id") {
            Some(id) if !id.is_empty() => {
                let id = id.to_owned();
                if event == "SubagentStart" {
                    Hook::SubagentStarted { id }
                } else {
                    Hook::SubagentStopped { id }
                }
            }
            _ => Hook::Ignored,
        },
        "PermissionRequest" if str_field(payload, "tool_name") == Some("AskUserQuestion") => {
            Hook::Question {
                asked: super::asks::questions(payload),
                tool: tool_key(payload),
            }
        }
        "PermissionRequest" => {
            let (summary, detail) = approval_of(payload);
            Hook::Permission {
                summary,
                tool: tool_key(payload),
                detail,
                input: approval_input(payload),
            }
        }
        "UserPromptSubmit" => Hook::PromptStarted {
            prompt: str_field(payload, "prompt").unwrap_or_default().to_owned(),
            prompt_id: prompt_id_of(payload),
        },
        "Stop" => Hook::TurnEnded {
            prompt_id: prompt_id_of(payload),
            left: left_of(payload),
            background: background_of(payload),
        },
        "StopFailure" => Hook::TurnFailed {
            prompt_id: prompt_id_of(payload),
            error: error_of(payload),
            left: left_of(payload),
        },
        "PostToolUse" | "PostToolUseFailure" => match str_field(payload, "tool_use_id") {
            None => Hook::Ignored,
            Some(use_id) => Hook::ToolSettled {
                use_id: use_id.to_owned(),
                fold: (event == "PostToolUse").then(|| Fold {
                    prompt_id: prompt_id_of(payload),
                    sent: sent_of(payload),
                }),
            },
        },
        _ => Hook::Ignored,
    }
}

/// An API error that ends the turn. Claude Code reports a subscription's usage limit and an API
/// key's passing 429 alike as `rate_limit`, so that one may be the account's limit.
fn failure(error: Option<&str>) -> HarnessActivity {
    HarnessActivity {
        value: ActivityValue::Failed,
        detail: error.map(str::to_owned),
        limit: (error == Some("rate_limit")).then_some(LimitStop::Rate),
    }
}

/// What a hook says the agent is doing (foundation-design §4.6), or none for one that says
/// nothing: a prompt or a tool call means working, a permission request needs the human, a
/// turn's end leaves it idle, and an API error that ends the turn is a failure. A "No" at Claude
/// Code's own dialog fires no hook, so until the next turn the agent still needs approval.
pub(super) fn activity_of(hook: &Hook) -> Option<HarnessActivity> {
    let of = |value| Some(HarnessActivity::of(value));
    match hook {
        Hook::PromptStarted { .. } | Hook::ToolStarted { .. } | Hook::ToolSettled { .. } => {
            of(ActivityValue::Working)
        }
        Hook::Permission { .. } => of(ActivityValue::NeedsApproval),
        Hook::Question { .. } => of(ActivityValue::WaitingInput),
        Hook::TurnEnded { .. } => of(ActivityValue::Idle),
        Hook::TurnFailed { error, .. } => Some(failure(error.as_deref())),
        // A session that starts or starts over waits for its first prompt; a compaction is
        // mid-turn.
        Hook::Wait {
            session_started: true,
            compacted,
            ..
        } => (!compacted).then(|| HarnessActivity::of(ActivityValue::Idle)),
        Hook::Wait { turn_end, .. } => turn_end.as_ref().map(|end| {
            if end.failed {
                failure(end.error.as_deref())
            } else {
                HarnessActivity::of(ActivityValue::Idle)
            }
        }),
        Hook::SubagentStarted { .. }
        | Hook::SubagentStopped { .. }
        | Hook::Statusline { .. }
        | Hook::Ignored => None,
    }
}

/// `payload[name]` when it is a string.
fn str_field<'a>(payload: &'a Js, name: &str) -> Option<&'a str> {
    payload.field(name).and_then(Js::as_str)
}

/// The turn a Stop or `StopFailure` payload ends, for a hook that runs beside those reports.
fn turn_end_of(payload: &Js) -> Option<TurnEnd> {
    let event = str_field(payload, "hook_event_name");
    matches!(event, Some("Stop" | "StopFailure")).then(|| TurnEnd {
        prompt_id: prompt_id_of(payload),
        failed: event == Some("StopFailure"),
        error: error_of(payload),
    })
}

/// The kinds of background task that run no subagent, as Claude Code names them.
const RUNS_NO_SUBAGENT: [&str; 4] = ["shell", "monitor", "MCP task", "cloud session"];

/// The subagents a turn's end leaves at work, by its list of the session's background tasks; none
/// for a turn a subagent ended. The list names neither the agents a workflow runs nor, always,
/// those a subagent started, and a `StopFailure` has no list.
fn left_of(payload: &Js) -> Option<Left> {
    if payload.field("agent_id").is_some() {
        return None;
    }
    let Some(Js::Array(tasks)) = payload.field("background_tasks") else {
        return Some(Left {
            running: Vec::new(),
            others: true,
        });
    };
    let kind = |task| str_field(task, "type");
    Some(Left {
        running: tasks
            .iter()
            .filter(|task| kind(task) == Some("subagent"))
            .filter_map(|task| str_field(task, "id"))
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect(),
        others: tasks
            .iter()
            .any(|task| !kind(task).is_some_and(|kind| RUNS_NO_SUBAGENT.contains(&kind))),
    })
}

/// The most UTF-16 units kept of a background task's words, or of its command.
const BACKGROUND_TEXT_MAX: usize = 1_000;

/// All a turn's end leaves in the background: its session's background tasks, then its scheduled
/// jobs. None for a turn a subagent ended, or an end that lists no tasks, as a `StopFailure`.
fn background_of(payload: &Js) -> Option<Vec<BackgroundItem>> {
    let Some(Js::Array(tasks)) = payload.field("background_tasks") else {
        return None;
    };
    if payload.field("agent_id").is_some() {
        return None;
    }
    let jobs = match payload.field("session_crons") {
        Some(Js::Array(jobs)) => jobs.as_slice(),
        _ => &[],
    };
    let items = tasks
        .iter()
        .filter_map(task_of)
        .chain(jobs.iter().filter_map(job_of));
    Some(items.take(BACKGROUND_MAX).collect())
}

fn task_of(task: &Js) -> Option<BackgroundItem> {
    let kind = match str_field(task, "type")? {
        "shell" => BackgroundKind::Shell,
        "monitor" => BackgroundKind::Monitor,
        "subagent" => BackgroundKind::Subagent,
        "workflow" => BackgroundKind::Workflow,
        _ => BackgroundKind::Other,
    };
    Some(BackgroundItem {
        id: str_field(task, "id")?.to_owned(),
        kind,
        title: background_text(task, "description"),
        command: background_text(task, "command"),
        next_at: None,
        repeats: false,
    })
}

/// A scheduled job. Claude Code says when it is next due from 2.1.356 on, in milliseconds.
fn job_of(job: &Js) -> Option<BackgroundItem> {
    let due = job.field("next_fire_at").and_then(Js::as_number);
    Some(BackgroundItem {
        id: str_field(job, "id")?.to_owned(),
        kind: BackgroundKind::Job,
        title: background_text(job, "prompt"),
        command: None,
        next_at: due.and_then(|ms| iso_of_unix_seconds((ms / 1000.0).floor())),
        repeats: matches!(job.field("recurring"), Some(Js::Bool(true))),
    })
}

fn background_text(of: &Js, name: &str) -> Option<String> {
    str_field(of, name)
        .filter(|text| !text.is_empty())
        .map(|text| whole(text, BACKGROUND_TEXT_MAX).to_owned())
}

/// The background tasks `prompt` says have ended: Claude Code starts a turn as one does, whose
/// prompt names it and its status. One that only tells of a monitor's event has no status.
fn background_over(prompt: &str) -> Vec<String> {
    let told = prompt.split("<task-notification>").skip(1);
    told.filter_map(|told| {
        // The task's own words come after its summary's tag, and may hold any tag.
        let (about, _) = told.split_once("<summary>").unwrap_or((told, ""));
        let (_, id) = about.split_once("<task-id>")?;
        let (id, rest) = id.split_once("</task-id>")?;
        rest.contains("<status>").then(|| id.to_owned())
    })
    .collect()
}

/// Claude Code's name for the API error a `StopFailure` reports, such as `server_error`.
fn error_of(payload: &Js) -> Option<String> {
    str_field(payload, "error").map(|e| whole(e, 200).to_owned())
}

/// The prompt id on every hook but `SessionStart`, which ties a Stop to the prompt it ends.
fn prompt_id_of(payload: &Js) -> Option<String> {
    str_field(payload, "prompt_id").map(str::to_owned)
}

/// Which Claude Code session ran a hook, and which of its subagents did, if one did: compaction
/// runs as one (§3.1).
pub(super) fn origin_of(payload: &Js) -> Origin {
    Origin {
        session: str_field(payload, "session_id")
            .filter(|id| !id.is_empty())
            .map(|id| SessionRef {
                kind: ExternalRefKind::ClaudeSession,
                id: id.to_owned(),
            }),
        transcript: str_field(payload, "transcript_path")
            .filter(|path| path.starts_with('/'))
            .map(str::to_owned),
        subagent: str_field(payload, "agent_id").map(str::to_owned),
    }
}

/// Which tool call a `PermissionRequest` is about, as far as its payload says. It carries no
/// `tool_use_id`, so it is matched to a `PreToolUse` with the same caller (the agent or one of its
/// subagents), prompt, tool and exact input, whose `tool_use_id` the call's result then carries
/// (foundation-design §5.6).
fn tool_key(payload: &Js) -> ToolKey {
    let caller = str_field(payload, "agent_id").unwrap_or("main");
    let prompt_id = prompt_id_of(payload);
    let given = |name| match payload.field(name) {
        None | Some(Js::Null) => Js::Null,
        Some(value) => value.clone(),
    };
    let key = Js::Array(vec![
        Js::String(caller.to_owned()),
        prompt_id.clone().map_or(Js::Null, Js::String),
        given("tool_name"),
        given("tool_input"),
    ])
    .stringify();
    ToolKey {
        key,
        caller: (caller != "main").then(|| caller.to_owned()),
        prompt_id,
    }
}

/// Claude Code's tools that run a shell's line, and what stands before it in a title.
const RUNS: [(&str, &str); 3] = [
    ("Bash", ""),
    ("Monitor", "Monitor: "),
    ("PowerShell", "PowerShell: "),
];

/// What names the file or folder a tool acts on.
const PATHS: [&str; 3] = ["file_path", "notebook_path", "path"];

/// What a permission request asks, as the inbox shows it: its title, and none of the rest without
/// a tool name to say whose it is.
fn approval_of(payload: &Js) -> (String, Option<ApprovalDetail>) {
    let Some(tool) = str_field(payload, "tool_name") else {
        return ("Use a tool".to_owned(), None);
    };
    let given = payload.field("tool_input");
    let input = |name| given.and_then(|given| str_field(given, name));
    let cwd = str_field(payload, "cwd");
    let command = input("command");
    let path = PATHS
        .into_iter()
        .find_map(|name| Some((name, input(name)?)));
    let before = RUNS.iter().find(|(name, _)| *name == tool);
    let title = match (before, command, path) {
        (Some((_, before)), Some(line), _) => title::command(before, line),
        (None, None, Some((_, path))) if mcp_words(tool).is_none() => {
            title::on_path(verb(tool), path, cwd)
        }
        _ => titled(tool, input("url")),
    };
    // Only of a tool that runs a line is its description about the request, not a part of it.
    let says = before
        .and_then(|_| input("description"))
        .and_then(crate::detail::says);
    let path_name = path.map(|(name, _)| name);
    let shown = |name: &str, value: &Js| {
        let is_shown = name == "command"
            || Some(name) == path_name
            || (name == "description" && before.is_some());
        is_shown && matches!(value, Js::String(_))
    };
    let mut detail = crate::detail::approval(tool, command, path.map(|(_, path)| path), cwd);
    detail.says = says;
    detail.titled = title.whole;
    let detail = match given {
        None | Some(Js::Null) => detail,
        Some(Js::Object(fields)) => {
            let rest = fields.iter().filter(|(name, value)| !shown(name, value));
            crate::detail::with_input(detail, rest.map(|(name, value)| (name.as_str(), value)))
        }
        Some(other) => crate::detail::with_input(detail, [("tool_input", other)]),
    };
    (title.text, Some(detail))
}

/// The title of a request for `tool`, which neither runs a line nor acts on a file.
fn titled(tool: &str, url: Option<&str>) -> Title {
    match (tool, url) {
        ("WebFetch", Some(url)) => title::fetch(url),
        ("WebSearch", _) => Title::words("Search the web"),
        ("ExitPlanMode", _) => Title::words("Go ahead with its plan"),
        _ => Title::words(mcp_words(tool).as_deref().unwrap_or(tool)),
    }
}

/// What a tool does to a file, as a title says it.
fn verb(tool: &str) -> &str {
    match tool {
        "MultiEdit" | "NotebookEdit" => "Edit",
        _ => tool,
    }
}

/// An MCP server's tool in words, `linear: create issue`; none for any other.
fn mcp_words(tool: &str) -> Option<String> {
    let (server, name) = tool.strip_prefix("mcp__")?.split_once("__")?;
    let words = |name: &str| name.replace('_', " ").trim().to_owned();
    let (server, name) = (words(server), words(name));
    (!server.is_empty() && !name.is_empty()).then(|| format!("{server}: {name}"))
}

/// What the tool is called with but for the command the detail has; none where that is all.
fn approval_input(payload: &Js) -> Option<ToolInput> {
    crate::detail::rest(payload.field("tool_input")?, |name, value| {
        name == "command" && matches!(value, Js::String(_))
    })
}

/// A `SendMessage` the agent itself made, not one of its subagents. A structured message is a
/// teammate protocol request, not words for a peer.
fn sent_of(payload: &Js) -> Option<SentMessage> {
    if str_field(payload, "tool_name") != Some("SendMessage") || payload.field("agent_id").is_some()
    {
        return None;
    }
    let input = payload.field("tool_input")?;
    let to = str_field(input, "to").filter(|to| !to.is_empty())?;
    let text = str_field(input, "message")?;
    Some(SentMessage {
        to: to.to_owned(),
        text: text.to_owned(),
        summary: str_field(input, "summary")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        accepted: payload
            .field("tool_response")
            .and_then(|r| r.field("success"))
            == Some(&Js::Bool(true)),
    })
}

/// The model, its effort and the context use a status line's input gives, as far as it gives them.
fn usage_of(payload: &Js) -> Usage {
    let model = payload
        .field("model")
        .and_then(|m| m.field("display_name"))
        .and_then(Js::as_str)
        .filter(|name| !name.is_empty())
        .map(|name| whole(name, 200).to_owned());
    // Absent on a model that takes none.
    let effort = payload
        .field("effort")
        .and_then(|e| e.field("level"))
        .and_then(Js::as_str)
        .and_then(Effort::parse);
    let window = payload.field("context_window");
    let number = |name| window.and_then(|w| w.field(name)).and_then(Js::as_number);
    let limits = limits_of(payload.field("rate_limits"));
    Usage {
        model,
        effort,
        // Whole percent: a finer change isn't worth an event.
        context_used_percent: number("used_percentage")
            .filter(|used| (0.0..=100.0).contains(used))
            .map(f64::round),
        // Zero before the first response, when nothing is known of a session picked up again.
        context_used_tokens: number("total_input_tokens")
            .and_then(count)
            .filter(|tokens| *tokens > 0),
        context_window_tokens: number("context_window_size")
            .filter(|size| size.fract() == 0.0 && *size > 0.0)
            .and_then(|size| format!("{size:.0}").parse().ok()),
        limits: (!limits.is_empty()).then_some(limits),
    }
}

/// How many tokens a status line's input says the context holds, of its model's window, and the
/// share it gives: since 2.1.336 of the size Claude Code compacts at, before that of the window.
/// Zero is what it gives before the first response, and tells nothing of a session picked up again.
fn filled_of(payload: &Js) -> Option<Observed> {
    let context = payload.field("context_window")?;
    let number = |name| context.field(name).and_then(Js::as_number).and_then(count);
    Some(Observed::Filled {
        tokens: number("total_input_tokens").filter(|tokens| *tokens > 0)?,
        window: number("context_window_size").filter(|size| *size > 0),
        share: context
            .field("used_percentage")
            .and_then(Js::as_number)
            .filter(|share| (0.0..=100.0).contains(share))
            .and_then(|share| format!("{:.0}", share.floor()).parse().ok()),
    })
}

/// What a status line's input says its session has cost, which Claude Code estimates.
fn spent_of(payload: &Js) -> Option<Spent> {
    let dollars = payload
        .field("cost")?
        .field("total_cost_usd")?
        .as_number()?;
    let total = Spend {
        usd_micros: count(dollars * 1e6)?,
        ..Spend::default()
    };
    let model = payload
        .field("model")
        .and_then(|m| m.field("id"))
        .and_then(Js::as_str)
        .filter(|id| !id.is_empty())
        .map(|id| whole(id, 200).to_owned());
    Some(Spent {
        model,
        total,
        // A session's first status line comes before it spends anything, or carries what the
        // session it resumes or copies spent.
        fresh: Spend::default(),
    })
}

/// Each usage limit a status line's `rate_limits` gives with its share used, by Claude Code's
/// name for its window, such as `five_hour`: its reset is Unix seconds. A list there is a group
/// of limits, not one, and is left out. An array of them is read as JavaScript's
/// `Object.entries` reads one, by index.
fn limits_of(rate_limits: Option<&Js>) -> Vec<UsageLimit> {
    let entries: Vec<(String, &Js)> = match rate_limits {
        Some(Js::Object(entries)) => entries.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Some(Js::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => Vec::new(),
    };
    let mut limits = Vec::new();
    for (window, limit) in entries {
        let used = limit.field("used_percentage").and_then(Js::as_number);
        let Some(used) = used.filter(|used| *used >= 0.0) else {
            continue;
        };
        if matches!(limit, Js::Array(_)) || utf16_len(&window) > 60 {
            continue;
        }
        let resets_at = limit
            .field("resets_at")
            .and_then(Js::as_number)
            .and_then(iso_of_unix_seconds);
        limits.push(UsageLimit {
            window,
            used_percent: used,
            resets_at,
        });
    }
    limits.truncate(USAGE_LIMITS_MAX);
    limits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redaction::hides_the_secret;

    #[test]
    fn a_hook_shows_how_long_a_prompt_or_summary_is_but_never_the_text() {
        let prompt = Hook::PromptStarted {
            prompt: "export TOKEN=s3cret".to_owned(),
            prompt_id: Some("p1".to_owned()),
        };
        hides_the_secret(&prompt, &["prompt: 19", "\"p1\""]);
        let tool = ToolKey {
            key: "Bash".to_owned(),
            caller: None,
            prompt_id: None,
        };
        let permission = Hook::Permission {
            summary: "export TOKEN=s3cret".to_owned(),
            tool: tool.clone(),
            detail: None,
            input: Some(crate::detail::input("export TOKEN=s3cret")),
        };
        hides_the_secret(&permission, &["summary: 19", "Permission", "text: 19"]);
        let question = Hook::Question {
            asked: crate::asked::questions(&["export TOKEN=s3cret"], None, false),
            tool,
        };
        hides_the_secret(&question, &["summary: 19", "Question"]);
    }
}
