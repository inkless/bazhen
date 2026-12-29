//! The task verbs' answers as plain lines, which a model reads as easily as a person.

use bazhen_protocol::agents::{
    ActivityValue, Agent, BackgroundCount, BackgroundKind, FleetAgent, FleetAttention,
    FleetHeadline, FleetSignal, FleetTask, StateSnapshot,
};
use bazhen_protocol::computers::{Computer, ComputerAgent};
use bazhen_protocol::ids::{AgentId, TaskId};
use bazhen_protocol::mail::AttentionState;
use bazhen_protocol::names::{ComputerName, Preset};
use bazhen_protocol::presets::PresetsResponse;
use bazhen_protocol::short_ids::{ShortId, called};
use bazhen_protocol::tasks::{Assignment, AssignmentState, Task, TaskDetail, TaskNote, TaskState};
use bazhen_protocol::text::{literal, note_escaped, quote_note};

use crate::fmt::{age_seconds, ago, local, printable, seconds_until};
use crate::tasks::{Found, FoundTask, Holder};

/// An agent's active assignments, in the snapshot's order.
pub(crate) fn active_for<'a>(s: &'a StateSnapshot, agent: &str) -> Vec<&'a Assignment> {
    s.assignments
        .iter()
        .filter(|a| a.agent_id.as_str() == agent && a.state == AssignmentState::Active)
        .collect()
}

/// An agent as the CLI prints it: by its name while it is not ended, as the name then names it
/// alone; by its id once it has, since another agent may hold its name now, and from a daemon
/// that names none.
fn shown(s: &StateSnapshot, agent: &AgentId) -> String {
    match s.agents.iter().find(|a| a.id == *agent) {
        Some(a) if !a.name.is_empty() && !a.state.ended() => a.name.clone(),
        _ => agent.to_string(),
    }
}

pub(crate) fn list_agents(s: &StateSnapshot, now_ms: i64) -> String {
    let live: Vec<&Agent> = s.agents.iter().filter(|a| !a.state.ended()).collect();
    if live.is_empty() {
        return "no agents".to_owned();
    }
    let mut lines = Vec::new();
    for a in live {
        let signal = a.activity.as_ref().map_or_else(String::new, |activity| {
            let age = ago(age_seconds(&activity.observed_at, now_ms));
            let reset = activity
                .resets_at
                .as_deref()
                .map_or_else(String::new, |at| {
                    seconds_until(at, now_ms).map_or_else(
                        || ", reset passed".to_owned(),
                        |s| format!(", resets in {}", ago(s)),
                    )
                });
            let value = match activity.value {
                ActivityValue::Unknown if a.remote.is_some() => "no connection",
                value => value.as_str(),
            };
            let left = a
                .background
                .as_ref()
                .filter(|_| activity.value == ActivityValue::Idle)
                .map_or_else(String::new, |left| in_background(left, now_ms));
            format!("{value} {age}{reset}{left}")
        });
        let state = match &a.starting {
            Some(starting) => format!("{} ({})", a.state.as_str(), starting.phase.as_str()),
            None => a.state.as_str().to_owned(),
        };
        let fields = [
            a.name.as_str(),
            a.id.as_str(),
            a.harness.as_str(),
            state.as_str(),
            signal.as_str(),
            named(&a.project),
            a.remote
                .as_ref()
                .map_or(a.cwd.as_str(), |remote| remote.folder.as_str()),
            if a.remote.is_some() { "remote" } else { "" },
        ];
        let given: Vec<&str> = fields.into_iter().filter(|f| !f.is_empty()).collect();
        lines.push(given.join("  "));
        if let Some(headline) = &a.headline {
            lines.push(format!("  > {}", headline.text));
        }
    }
    lines.join("\n")
}

/// What an idle agent has in the background, to follow the word for what it is doing: what runs by
/// its count and kind, then its jobs and when the first is due.
fn in_background(left: &BackgroundCount, now_ms: i64) -> String {
    let some = |n: u32, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let running = match (left.running, left.kind) {
        (0, _) => None,
        (n, None | Some(BackgroundKind::Other)) => Some(format!("{n} running")),
        (n, Some(kind)) => Some(format!("{} running", some(n, kind.as_str()))),
    };
    let due = left.next_job_at.as_deref().map(|at| {
        seconds_until(at, now_ms).map_or_else(|| "due now".to_owned(), |s| format!("in {}", ago(s)))
    });
    let jobs = match (left.jobs, due) {
        (0, _) => None,
        (_, Some(due)) if running.is_some() => Some(format!("next job {due}")),
        (1, Some(due)) => Some(format!("1 job, {due}")),
        (n, Some(due)) => Some(format!("{}, next {due}", some(n, "job"))),
        (n, None) => Some(some(n, "job")),
    };
    let parts = running.into_iter().chain(jobs);
    parts.fold(String::new(), |said, part| said + ", " + &part)
}

/// The agents open on another computer, a line each, led by the name to write to it by.
pub(crate) fn list_agents_on(on: &ComputerName, agents: &[ComputerAgent]) -> String {
    if agents.is_empty() {
        return format!("no agents on {}", on.as_str());
    }
    let line = |agent: &ComputerAgent| match &agent.name {
        Some(name) => format!("{}  {}", name.as_str(), agent.id),
        None => agent.id.to_string(),
    };
    agents.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The line under the agents here that names the other computers; none where there is none.
pub(crate) fn other_computers(computers: &[Computer]) -> Option<String> {
    if computers.is_empty() {
        return None;
    }
    let each = |c: &Computer| {
        let now = if c.connected {
            "connected"
        } else {
            "not connected"
        };
        format!("{} ({now})", c.name.as_str())
    };
    let named: Vec<String> = computers.iter().map(each).collect();
    let how = computers.iter().find(|c| c.connected).map(|c| {
        format!(
            " bazhen agents --on {} names the agents there.",
            c.name.as_str()
        )
    });
    Some(format!(
        "Other computers: {}.{}",
        named.join(", "),
        how.unwrap_or_default()
    ))
}

/// `project` as a line shows it: `-` for an agent in none, so the fields after it keep their place.
fn named(project: &str) -> &str {
    if project.is_empty() { "-" } else { project }
}

/// The fleet for a program to read: each agent not ended, with its latest signal and its age,
/// whether mail reaches it now, its headline, its tasks, and the items it has open for the human.
pub(crate) fn fleet(s: &StateSnapshot, now_ms: i64) -> Vec<FleetAgent> {
    s.agents
        .iter()
        .filter(|a| !a.state.ended())
        .map(|a| FleetAgent {
            id: a.id.clone(),
            name: a.name.clone(),
            harness: a.harness,
            state: a.state,
            project: a.project.clone(),
            cwd: a.cwd.clone(),
            remote: a.remote.clone(),
            launched_by: a.launched_by.clone(),
            signal: a.activity.as_ref().map(|activity| FleetSignal {
                value: activity.value,
                source: activity.source,
                age_seconds: age_seconds(&activity.observed_at, now_ms),
                resets_at: activity.resets_at.clone(),
            }),
            listening: a.listening,
            background: a.background.clone(),
            headline: a.headline.as_ref().map(|h| FleetHeadline {
                text: h.text.clone(),
                task_id: h.task_id.clone(),
                short_id: short_id(s, &h.task_id),
                age_seconds: age_seconds(&h.at, now_ms),
            }),
            tasks: active_for(s, a.id.as_str())
                .into_iter()
                .map(|t| FleetTask {
                    task_id: t.task_id.clone(),
                    short_id: short_id(s, &t.task_id),
                    assignment_id: t.id.clone(),
                    preset: t.preset.clone(),
                })
                .collect(),
            attention: s
                .attention
                .iter()
                .filter(|i| i.agent_id == a.id && i.state == AttentionState::Open)
                .map(|i| FleetAttention {
                    id: i.id.clone(),
                    kind: i.kind.clone(),
                })
                .collect(),
        })
        .collect()
}

/// Each preset with what it says of itself, then each file that was skipped and why, then each
/// taken with a notice.
pub(crate) fn list_presets(r: &PresetsResponse) -> String {
    let mut lines: Vec<String> = r
        .presets
        .iter()
        .map(|preset| {
            let mut parts = vec![format!("{}  {}", preset.key, preset.title)];
            if !preset.description.is_empty() {
                parts.push(preset.description.clone());
            }
            parts.join("  ")
        })
        .collect();
    lines.extend(
        r.problems
            .iter()
            .map(|p| format!("skipped {}: {}", p.file, p.problem)),
    );
    lines.extend(
        r.notices
            .iter()
            .map(|p| format!("note {}: {}", p.file, p.problem)),
    );
    lines.join("\n")
}

/// Why `agents whoami` couldn't say: the daemon knows no such agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoSuchAgent(pub(crate) String);

/// The asking agent: its name and where it runs, each task it is on with its preset, and whom it
/// reports to there ([`told_of`]).
pub(crate) fn whoami(s: &StateSnapshot, agent: &str) -> Result<String, NoSuchAgent> {
    let me = s
        .agents
        .iter()
        .find(|a| a.id.as_str() == agent)
        .ok_or_else(|| NoSuchAgent(agent.to_owned()))?;
    let launcher = me
        .launched_by
        .as_ref()
        .map_or_else(|| "the human".to_owned(), |by| shown(s, by));
    let preset = me
        .labels
        .iter()
        .find(|(key, _)| key.as_str() == "role")
        .map_or_else(String::new, |(_, preset)| {
            format!(", as a {}", preset.as_str())
        });
    let tasks: Vec<String> = active_for(s, agent)
        .into_iter()
        .map(|a| {
            let task = s.tasks.iter().find(|t| t.id == a.task_id);
            let to = who(s, task.and_then(|t| told_of(s, t)));
            let title = task.map_or_else(String::new, |t| literal(&t.title));
            let held = a
                .preset
                .as_ref()
                .map_or_else(String::new, |preset| format!("as {preset}, "));
            format!(
                "  {}  {title}  {held}reporting to {to}",
                task_shown(s, &a.task_id)
            )
        })
        .collect();
    let mut lines = vec![
        format!("{}  {}", me.name, me.id),
        format!(
            "{}  {}  {}  {}",
            me.harness.as_str(),
            me.state.as_str(),
            named(&me.project),
            me.cwd
        ),
        format!("launched by {launcher}{preset}"),
    ];
    if tasks.is_empty() {
        lines.push("no tasks".to_owned());
    } else {
        lines.push("tasks:".to_owned());
        lines.extend(tasks);
    }
    Ok(lines.join("\n"))
}

/// An agent as it is printed, or the human as `None`.
fn who(s: &StateSnapshot, agent: Option<&AgentId>) -> String {
    agent.map_or_else(|| "the human".to_owned(), |agent| shown(s, agent))
}

/// Who is told how `task` goes: the agent on the task it is part of, or, where no one is on one, the
/// agent that made it; `None` for the human.
fn told_of<'s>(s: &'s StateSnapshot, task: &'s Task) -> Option<&'s AgentId> {
    s.assignments
        .iter()
        .find(|a| Some(&a.task_id) == task.parent_task_id.as_ref() && is_active(a))
        .map(|a| &a.agent_id)
        .or(task.created_by.as_ref())
}

fn is_active(assignment: &Assignment) -> bool {
    assignment.state == AssignmentState::Active
}

/// A task's id as a person says it: the short one, or the long one of a task without.
fn id_shown(task: &Task) -> String {
    called(task.short_id.as_ref(), &task.id)
}

/// The short id of the task `id`; none for a task without, or one `s` doesn't have.
fn short_id(s: &StateSnapshot, id: &TaskId) -> Option<ShortId> {
    s.tasks.iter().find(|t| t.id == *id)?.short_id.clone()
}

/// The id of the task `id` as [`id_shown`] gives it, the long one for a task `s` doesn't have.
pub(crate) fn task_shown(s: &StateSnapshot, id: &TaskId) -> String {
    (s.tasks.iter().find(|t| t.id == *id)).map_or_else(|| id.to_string(), id_shown)
}

/// Open tasks, each with its assignees. Given an agent, only the tasks it is on or made.
pub(crate) fn list_tasks(s: &StateSnapshot, agent: Option<&str>) -> String {
    let active: Vec<&Assignment> = s.assignments.iter().filter(|a| is_active(a)).collect();
    let tasks: Vec<&Task> = s
        .tasks
        .iter()
        .filter(|t| {
            t.state == TaskState::Open
                && agent.is_none_or(|me| {
                    t.created_by.as_ref().is_some_and(|o| o.as_str() == me)
                        || active
                            .iter()
                            .any(|a| a.task_id == t.id && a.agent_id.as_str() == me)
                })
        })
        .collect();
    if tasks.is_empty() {
        return if agent.is_none() {
            "no open tasks".to_owned()
        } else {
            "you have no open tasks".to_owned()
        };
    }
    let lines: Vec<String> = tasks
        .into_iter()
        .map(|t| {
            let who: Vec<String> = active
                .iter()
                .filter(|a| a.task_id == t.id)
                .map(|a| held_by(a.preset.as_ref(), &shown(s, &a.agent_id)))
                .collect();
            let who = if who.is_empty() {
                "unassigned".to_owned()
            } else {
                who.join(", ")
            };
            let parent = t
                .parent_task_id
                .as_ref()
                .map_or_else(String::new, |p| format!("  (part of {})", task_shown(s, p)));
            format!("{}  {}  [{who}]{parent}", id_shown(t), literal(&t.title))
        })
        .collect();
    lines.join("\n")
}

/// The tasks some words found, each with who has it or how it ended. `s` names the agents, and is
/// there where any is on one of them.
pub(crate) fn found_tasks(found: &Found, s: Option<&StateSnapshot>) -> String {
    if found.tasks.is_empty() {
        return "no task has those words".to_owned();
    }
    let mut lines: Vec<String> = found
        .tasks
        .iter()
        .map(|task| {
            let (named, stands) = match task {
                FoundTask::Held {
                    named,
                    holders,
                    holder_count,
                } => (named, held_by_all(holders, *holder_count, s)),
                FoundTask::Available(named) => (named, "unassigned".to_owned()),
                FoundTask::PutOff(named) => (named, "put off".to_owned()),
                FoundTask::Finished {
                    named,
                    outcome,
                    finished_at,
                } => {
                    let at = finished_at
                        .as_ref()
                        .map_or_else(String::new, |at| format!(" {}", local(at, "%Y-%m-%d")));
                    (named, format!("{}{at}", outcome.as_str()))
                }
            };
            format!(
                "{}  {}  [{stands}]",
                called(named.short_id.as_ref(), &named.id),
                literal(&named.title)
            )
        })
        .collect();
    let shown = lines.len();
    if u64::try_from(shown).is_ok_and(|shown| shown < found.count) {
        lines.push(format!(
            "the first {shown} of {}: more words find fewer",
            found.count
        ));
    }
    lines.join("\n")
}

fn held_by_all(holders: &[Holder], count: u64, s: Option<&StateSnapshot>) -> String {
    let who: Vec<String> = holders
        .iter()
        .map(|holder| {
            let agent = s.map_or_else(
                || holder.agent_id.to_string(),
                |s| shown(s, &holder.agent_id),
            );
            held_by(holder.preset.as_ref(), &agent)
        })
        .collect();
    let rest = count.saturating_sub(u64::try_from(who.len()).unwrap_or(u64::MAX));
    let more = if rest > 0 {
        format!(" and {rest} more")
    } else {
        String::new()
    };
    format!("{}{more}", who.join(", "))
}

/// An agent on a task, after the preset it holds the task under, if it has one.
fn held_by(preset: Option<&Preset>, agent: &str) -> String {
    preset.map_or_else(|| agent.to_owned(), |preset| format!("{preset} {agent}"))
}

fn note_writer(s: &StateSnapshot, n: &TaskNote) -> String {
    let by = who(s, n.agent_id.as_ref());
    match &n.preset {
        Some(preset) => format!("{by}, its {}", preset.as_str()),
        None => by,
    }
}

pub(crate) fn show_task(d: &TaskDetail, s: &StateSnapshot) -> String {
    let finisher = d.finished_by.as_ref().map_or_else(String::new, |by| {
        format!(" by {}", who(s, by.agent_id.as_ref()))
    });
    let parent = d.parent_task_id.as_ref().map_or_else(String::new, |p| {
        format!("; part of {}", called(d.parent_short_id.as_ref(), p))
    });
    let project = d
        .project
        .as_ref()
        .map_or_else(String::new, |p| format!("; project: {}", printable(p)));
    let put_off = if d.put_off { "; put off" } else { "" };
    let mut lines = vec![
        format!(
            "{}  {}",
            called(d.short_id.as_ref(), &d.id),
            literal(&d.title)
        ),
        format!(
            "state: {}{finisher}; made by {}{parent}{project}{put_off}",
            d.state.as_str(),
            who(s, d.created_by.as_ref())
        ),
    ];
    if let Some(folder) = &d.folder {
        lines.push(format!("folder: {}", printable(folder)));
    }
    for t in &d.waits_on {
        lines.push(format!(
            "  waits for {}  {}  {}",
            id_shown(t),
            literal(&t.title),
            t.state.as_str()
        ));
    }
    for l in &d.links {
        let mut line = format!("  link {}", printable(&l.address));
        if let Some(name) = &l.name {
            line.push_str("  ");
            line.push_str(&literal(name));
        }
        for label in &l.labels {
            line.push_str("  [");
            line.push_str(&literal(&label.text));
            line.push(']');
        }
        if let Some(since) = &l.not_read_since {
            line.push_str("  not read since ");
            line.push_str(&printable(since));
        }
        lines.push(line);
    }
    for a in &d.assignments {
        let state = if a.state == AssignmentState::Active {
            "active".to_owned()
        } else {
            let reason = a.end_reason.map_or("?", |r| r.as_str());
            format!("ended ({reason})")
        };
        let holder = held_by(a.preset.as_ref(), &shown(s, &a.agent_id));
        lines.push(format!("  {holder}  {state}"));
    }
    for t in &d.subtasks {
        lines.push(format!(
            "  subtask {}  {}  {}",
            id_shown(t),
            literal(&t.title),
            t.state.as_str()
        ));
    }
    lines.push(String::new());
    lines.push("brief:".to_owned());
    lines.push(quote_note(&note_escaped(&d.brief)));
    for n in &d.notes {
        lines.push(String::new());
        lines.push(format!("note from {}, {}:", note_writer(s, n), n.at));
        lines.push(quote_note(&n.text));
    }
    if let Some(note) = &d.note {
        lines.push(String::new());
        lines.push("note:".to_owned());
        lines.push(quote_note(note));
    }
    lines.join("\n")
}
