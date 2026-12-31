//! What `tasks list`, `tasks show`, `agents list`, `projects list` and `inbox list` print with
//! `--json`: answers for a script, each with few fields, as whoever writes one is told they stay. So
//! none is the daemon's own answer or a screen's row, which change with the daemon and the app. Every
//! field is always there, null or empty for none. What a links script says of a link is left out: a
//! reader could take a label for the task's state.

use bazhen_protocol::agents::{ActivityValue, Agent, AgentState, StateSnapshot};
use bazhen_protocol::computers::ComputerAgent;
use bazhen_protocol::ids::TaskId;
use bazhen_protocol::names::AgentName;
use bazhen_protocol::short_ids::called;
use bazhen_protocol::tasks::{Assignment, Task, TaskDetail, TaskState};
use bazhen_protocol::views::JsonObject;
use serde::Serialize;

use crate::printers::{active_for, is_active, open_tasks, task_shown};

/// `tasks list --json`.
#[derive(Serialize)]
pub(crate) struct Tasks<'a> {
    tasks: Vec<ListedTask<'a>>,
}

#[derive(Serialize)]
struct ListedTask<'a> {
    /// The short id, or the long one of a task without.
    id: String,
    title: &'a str,
    agents: Vec<Named<'a>>,
}

/// An agent by its id, and its name, null for one that has none.
#[derive(Serialize)]
struct Named<'a> {
    id: &'a str,
    name: Option<&'a str>,
}

/// `tasks show --json`.
#[derive(Serialize)]
pub(crate) struct ShownTask<'a> {
    id: String,
    title: &'a str,
    /// Null for a task in none.
    project: Option<&'a str>,
    state: TaskState,
    agents: Vec<Named<'a>>,
    parts: Vec<Part<'a>>,
    links: Vec<Address<'a>>,
}

#[derive(Serialize)]
struct Part<'a> {
    id: String,
    title: &'a str,
    state: TaskState,
}

#[derive(Serialize)]
struct Address<'a> {
    address: &'a str,
}

/// `agents list --json`.
#[derive(Serialize)]
pub(crate) struct Agents<'a> {
    agents: Vec<ListedAgent<'a>>,
}

#[derive(Serialize)]
struct ListedAgent<'a> {
    #[serde(flatten)]
    named: Named<'a>,
    /// Null for an agent in none.
    project: Option<&'a str>,
    state: AgentState,
    /// What it last reported doing; null before its first report.
    activity: Option<ActivityValue>,
    tasks: Vec<OnTask>,
}

#[derive(Serialize)]
struct OnTask {
    id: String,
}

/// `agents list --on <computer> --json`.
#[derive(Serialize)]
pub(crate) struct AgentsThere<'a> {
    agents: Vec<Named<'a>>,
}

/// `projects list --json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Projects<'a> {
    projects: Vec<ListedProject<'a>>,
    /// How many there are, of which `projects` has as many as the daemon gives at once.
    project_count: Option<u64>,
}

#[derive(Serialize)]
struct ListedProject<'a> {
    name: Option<&'a str>,
    folder: Option<&'a str>,
    prefix: Option<&'a str>,
}

/// `inbox list --json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Waiting<'a> {
    /// The address of Needs you; null where the daemon says none for its app.
    needs_you: Option<String>,
    /// How many are open, of which `open` has as many as the daemon gives at once.
    open_count: Option<u64>,
    open: Vec<Need<'a>>,
}

#[derive(Serialize)]
struct Need<'a> {
    /// Null for a notice, which is of no agent.
    agent: Option<Named<'a>>,
    project: Option<&'a str>,
    kind: Option<&'a str>,
    /// Only the start of a long one, as in the view.
    question: Option<&'a str>,
    since: Option<&'a str>,
}

/// The tasks `list_tasks` lists.
pub(crate) fn tasks<'a>(s: &'a StateSnapshot, agent: Option<&str>) -> Tasks<'a> {
    let listed = |t: &'a Task| ListedTask {
        id: called(t.short_id.as_ref(), &t.id),
        title: &t.title,
        agents: on_it(s, &s.assignments, &t.id),
    };
    Tasks {
        tasks: open_tasks(s, agent).into_iter().map(listed).collect(),
    }
}

pub(crate) fn shown_task<'a>(d: &'a TaskDetail, s: &'a StateSnapshot) -> ShownTask<'a> {
    let part = |t: &'a Task| Part {
        id: called(t.short_id.as_ref(), &t.id),
        title: &t.title,
        state: t.state,
    };
    let links = d.links.iter().map(|l| Address {
        address: &l.address,
    });
    ShownTask {
        id: called(d.short_id.as_ref(), &d.id),
        title: &d.title,
        project: d.project.as_deref().and_then(filled),
        state: d.state,
        agents: on_it(s, &d.assignments, &d.id),
        parts: d.subtasks.iter().map(part).collect(),
        links: links.collect(),
    }
}

/// The agents not ended.
pub(crate) fn agents(s: &StateSnapshot) -> Agents<'_> {
    let listed = |a| ListedAgent {
        named: named(a),
        project: filled(&a.project),
        state: a.state,
        activity: a.activity.as_ref().map(|activity| activity.value),
        tasks: active_for(s, a.id.as_str())
            .into_iter()
            .map(|on| OnTask {
                id: task_shown(s, &on.task_id),
            })
            .collect(),
    };
    let live = s.agents.iter().filter(|a| !a.state.ended());
    Agents {
        agents: live.map(listed).collect(),
    }
}

pub(crate) fn agents_there(agents: &[ComputerAgent]) -> AgentsThere<'_> {
    let listed = agents.iter().map(|a| Named {
        id: a.id.as_str(),
        name: a.name.as_ref().map(AgentName::as_str),
    });
    AgentsThere {
        agents: listed.collect(),
    }
}

pub(crate) fn projects(rows: &[JsonObject], count: Option<u64>) -> Projects<'_> {
    let listed = rows.iter().map(|row| {
        let text = |field| row.get(field).and_then(|value| value.as_str());
        ListedProject {
            name: text("name"),
            folder: text("folder"),
            prefix: text("prefix"),
        }
    });
    Projects {
        projects: listed.collect(),
        project_count: count,
    }
}

/// The open `rows` of the view of Needs you, their agents named as `s` has them now; `page` is where
/// the daemon says its app is.
pub(crate) fn needs<'a>(
    rows: &'a [JsonObject],
    count: Option<u64>,
    s: &'a StateSnapshot,
    page: Option<&str>,
) -> Waiting<'a> {
    let listed = rows.iter().map(|row| {
        let text = |field| row.get(field).and_then(|value| value.as_str());
        let agent = text("agentId").map(|id| {
            let known = s.agents.iter().find(|agent| agent.id.as_str() == id);
            known.map_or(Named { id, name: None }, named)
        });
        Need {
            agent,
            project: text("project"),
            kind: text("kind"),
            question: text("summary"),
            since: text("openedAt"),
        }
    });
    Waiting {
        needs_you: page.map(|page| format!("{page}/needs-you")),
        open_count: count,
        open: listed.collect(),
    }
}

/// The agents on `task` now, as `assignments` says.
fn on_it<'a>(s: &'a StateSnapshot, assignments: &'a [Assignment], task: &TaskId) -> Vec<Named<'a>> {
    let on = assignments
        .iter()
        .filter(|a| is_active(a) && a.task_id == *task);
    on.map(|a| {
        let agent = s.agents.iter().find(|agent| agent.id == a.agent_id);
        agent.map_or(
            Named {
                id: a.agent_id.as_str(),
                name: None,
            },
            named,
        )
    })
    .collect()
}

fn named(agent: &Agent) -> Named<'_> {
    Named {
        id: agent.id.as_str(),
        name: filled(&agent.name),
    }
}

/// `text`, or none where it is empty, as the daemon says that an agent has no name or project.
fn filled(text: &str) -> Option<&str> {
    Some(text).filter(|text| !text.is_empty())
}
