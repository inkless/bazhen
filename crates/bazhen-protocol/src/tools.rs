//! The tools a Codex agent's `bazhen mcp` server offers: each one an agent verb of the CLI, and
//! the permission modes that offer it. A Codex sandbox refuses the daemon's socket, so these are
//! how a Codex agent reaches its daemon unasked. The server, the thread config that lets Codex
//! call them without asking, and their tests all read this one table.

use serde::{Deserialize, Serialize};

use crate::agents::{HarnessId, PermissionMode};
use crate::mail::MESSAGE_WAIT_MAX_MS;

/// One tool: its name, the CLI verb it runs, and whether a thread that may only read is offered
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentTool {
    pub name: &'static str,
    pub verb: &'static str,
    pub read_only: bool,
}

const fn tool(name: &'static str, verb: &'static str, read_only: bool) -> AgentTool {
    AgentTool {
        name,
        verb,
        read_only,
    }
}

/// Every tool. A read-only thread gets the verbs that only read, and `inbox_escalate` and
/// `inbox_withdraw`, so it can still ask.
pub const AGENT_TOOLS: [AgentTool; 22] = [
    tool("agents_list", "agents list", true),
    tool("agents_whoami", "agents whoami", true),
    tool("agents_rename", "agents rename", false),
    tool("agents_notes", "agents notes", false),
    tool("agents_send", "agents send", false),
    tool("agents_wait", "agents wait", true),
    tool("agents_close", "agents close", false),
    tool("tasks_list", "tasks list", true),
    tool("tasks_show", "tasks show", true),
    tool("tasks_create", "tasks create", false),
    tool("tasks_start", "tasks start", false),
    tool("tasks_done", "tasks done", false),
    tool("tasks_cancel", "tasks cancel", false),
    tool("tasks_reopen", "tasks reopen", false),
    tool("tasks_set", "tasks set", false),
    tool("tasks_link", "tasks link", false),
    tool("tasks_note", "tasks note", false),
    tool("tasks_wait", "tasks wait", true),
    tool("inbox_escalate", "inbox escalate", true),
    tool("inbox_withdraw", "inbox withdraw", true),
    tool("presets_list", "presets list", true),
    tool("terminals_screen", "terminals screen", true),
];

/// A command of the CLI that agents on a harness run without asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "UnaskedVerb", rename_all = "camelCase")]
pub struct UnaskedVerb {
    /// The command, less `bazhen`, or the first word of several, all of which they may run.
    pub verb: String,
    /// Whether an agent in a mode that only reads has it too.
    pub read_only: bool,
}

/// What Bazhen gives agents on one harness beside their text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "HarnessVerbs", rename_all = "camelCase")]
pub struct HarnessVerbs {
    pub harness: HarnessId,
    /// What an agent is told before its text; null for nothing.
    #[serde(deserialize_with = "Option::deserialize")]
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::Required<String>"))]
    pub opening: Option<String>,
    pub verbs: Vec<UnaskedVerb>,
}

crate::object::objects!(UnaskedVerb, HarnessVerbs);

/// The tools a thread in `mode` is offered. A mode that lets the agent act (ask, auto,
/// acceptEdits) gets every one. So does a launch that names no mode, even where the user's own
/// Codex setting only reads and never asks: `tasks_start` then has a new agent started unasked,
/// on its own tool's defaults, in the same directory or below. The tools themselves reach only the
/// daemon, whatever the user's own Codex setting lets the thread do. A mode that only reads
/// (readOnly, plan) gets those a read-only thread is.
pub fn tools_for(mode: Option<PermissionMode>) -> impl Iterator<Item = &'static AgentTool> {
    let reads = matches!(mode, Some(PermissionMode::ReadOnly | PermissionMode::Plan));
    AGENT_TOOLS.iter().filter(move |t| !reads || t.read_only)
}

/// The longest a tool waits, in whole seconds: as long as `agents send --wait` may.
pub const AGENT_TOOL_WAIT_MAX_S: u64 = MESSAGE_WAIT_MAX_MS / 1000;

/// How long Codex lets one tool call run, in whole seconds: past the longest wait, with the calls
/// around it, so Codex never ends a call the daemon still holds.
pub const AGENT_TOOL_TIMEOUT_S: u64 = AGENT_TOOL_WAIT_MAX_S + 60;

#[cfg(test)]
mod tests {
    use super::*;

    fn names(mode: Option<PermissionMode>) -> Vec<&'static str> {
        tools_for(mode).map(|t| t.name).collect()
    }

    #[test]
    fn ask_auto_and_a_launch_that_names_no_mode_offer_every_tool() {
        let all: Vec<&str> = AGENT_TOOLS.iter().map(|t| t.name).collect();
        assert_eq!(names(Some(PermissionMode::Ask)), all);
        assert_eq!(names(Some(PermissionMode::Auto)), all);
        assert_eq!(names(None), all);
        for mode in PermissionMode::ALL {
            // No wildcard, so a mode added later doesn't compile here until its row is picked.
            let every = match mode {
                PermissionMode::Ask | PermissionMode::AcceptEdits | PermissionMode::Auto => true,
                PermissionMode::Plan | PermissionMode::ReadOnly => false,
            };
            assert_eq!(names(Some(mode)) == all, every, "{mode:?}");
        }
    }

    #[test]
    fn read_only_offers_the_verbs_that_read_a_screen_s_too_and_asking_the_human() {
        let reads = [
            "agents_list",
            "agents_whoami",
            "agents_wait",
            "tasks_list",
            "tasks_show",
            "tasks_wait",
            "inbox_escalate",
            "inbox_withdraw",
            "presets_list",
            "terminals_screen",
        ];
        assert_eq!(names(Some(PermissionMode::ReadOnly)), reads);
    }

    #[test]
    fn each_tool_is_named_for_its_verb() {
        for t in AGENT_TOOLS {
            assert_eq!(t.name, t.verb.replace(' ', "_"), "{t:?}");
        }
    }
}
