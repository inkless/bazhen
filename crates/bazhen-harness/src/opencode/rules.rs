//! What an opencode agent may do unasked, as rules on its session. The last that matches decides.

use bazhen_opencode::{Effect, Rule};
use bazhen_protocol::agents::PermissionMode;

use crate::claude_code::AGENT_VERBS;

/// What a mode that asks lets through: reading, and what hands work on to tools that ask in turn.
const UNASKED: [&str; 7] = [
    "read", "glob", "grep", "question", "skill", "subagent", "execute",
];

/// The files a read of asks, since they hold secrets.
const SECRETS: [&str; 2] = ["*.env", "*.env.*"];

fn rule(action: &str, resource: &str, effect: Effect) -> Rule {
    Rule {
        action: action.to_owned(),
        resource: resource.to_owned(),
        effect,
    }
}

/// The rules of an agent in `mode`: which of its tools ask, then, in every mode, that it may use
/// `folder` beyond its own and runs Bazhen's own commands, which ask where one holds a `>`. With no
/// mode the last are the only ones, over the person's own settings.
pub(super) fn of(mode: Option<PermissionMode>, folder: Option<&str>) -> Vec<Rule> {
    let mut rules = mode.map_or_else(Vec::new, |mode| {
        let mut rules = vec![rule("*", "*", Effect::Ask)];
        rules.extend(UNASKED.map(|action| rule(action, "*", Effect::Allow)));
        rules.extend(SECRETS.map(|file| rule("read", file, Effect::Ask)));
        match mode {
            PermissionMode::AcceptEdits => rules.push(rule("edit", "*", Effect::Allow)),
            PermissionMode::Plan => rules.push(rule("edit", "*", Effect::Deny)),
            // The last two don't fit opencode, and are refused before this.
            PermissionMode::Ask | PermissionMode::Auto | PermissionMode::ReadOnly => {}
        }
        rules
    });
    // Only that it is outside the agent's own: a change in it asks as any other. A rule for one
    // whose path holds a wildcard would name other folders too.
    if let Some(folder) = folder.filter(|folder| !folder.contains(['*', '?'])) {
        rules.push(rule(
            "external_directory",
            &format!("{folder}/*"),
            Effect::Allow,
        ));
    }
    rules.extend(AGENT_VERBS.iter().flat_map(|verb| {
        [format!("bazhen {verb}"), format!("bazhen {verb} *")]
            .map(|command| rule("shell", &command, Effect::Allow))
    }));
    // opencode takes a command and the file its output goes to as one text.
    rules.push(rule("shell", "bazhen *>*", Effect::Ask));
    rules
}

/// The agent of opencode's own that `mode` needs: its `plan` tells the model that it only plans.
pub(super) fn agent(mode: Option<PermissionMode>) -> Option<String> {
    (mode == Some(PermissionMode::Plan)).then(|| "plan".to_owned())
}
