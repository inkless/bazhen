//! Bazhen's own roles and prompts: the same files a user writes, shipped in the binary. A user's
//! file of the same name replaces one whole.

use crate::role_file::{RoleSource, parse_role};
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;

use crate::template::{Kind, Template};

/// Bazhen's roles, by key, as [`bazhen_protocol::roles::BUILTIN_ROLES`] orders them.
const ROLES: [(&str, &str); 3] = [
    ("lead", include_str!("../config/roles/lead.md")),
    ("worker", include_str!("../config/roles/worker.md")),
    ("reviewer", include_str!("../config/roles/reviewer.md")),
];

/// The roles Bazhen shipped once under another key, each with its key now: whoever was given one
/// then holds the role it became.
const RENAMES: [(&str, &str); 1] = [("coordinator", "lead")];

const PROMPTS: [(Kind, &str); 4] = [
    (Kind::Fleet, include_str!("../config/prompts/fleet.md")),
    (Kind::Role, include_str!("../config/prompts/role.md")),
    (
        Kind::RoleMail,
        include_str!("../config/prompts/role-mail.md"),
    ),
    (
        Kind::AgentMail,
        include_str!("../config/prompts/agent-mail.md"),
    ),
];

/// Bazhen's roles. One that doesn't parse is a bug in Bazhen, which a test here catches: at run
/// time it is logged and left out.
pub(crate) fn roles() -> Vec<RoleDefinition> {
    ROLES
        .iter()
        .filter_map(|(key, text)| {
            parse_role(key, text.as_bytes(), RoleSource::Builtin)
                .map_err(|_| tracing::error!(role = key, "bazhen: a built-in role is broken"))
                .ok()
                .map(|file| file.role)
        })
        .collect()
}

/// Bazhen's renamed roles, as a role book takes them.
pub(crate) fn renames() -> Vec<(Role, Role)> {
    RENAMES
        .iter()
        .filter_map(|(old, now)| Some((Role::parse(old)?, Role::parse(now)?)))
        .collect()
}

/// Bazhen's prompt of `kind`. One that doesn't parse is a bug in Bazhen, which a test here
/// catches: at run time it is logged and says nothing.
pub(crate) fn prompt(kind: Kind) -> Template {
    PROMPTS
        .iter()
        .find(|(k, _)| *k == kind)
        .and_then(|(_, text)| Template::parse(kind, text.as_bytes()).ok())
        .unwrap_or_else(|| {
            tracing::error!(prompt = kind.name(), "bazhen: a built-in prompt is broken");
            Template::empty(kind)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ships_every_built_in_role_parsed_in_the_protocol_s_order() {
        let keys: Vec<String> = roles().iter().map(|r| r.key.as_str().to_owned()).collect();
        assert_eq!(keys, bazhen_protocol::roles::BUILTIN_ROLES);
    }

    #[test]
    fn ships_no_role_file_with_a_line_the_role_goes_without() {
        for (key, text) in ROLES {
            let file = parse_role(key, text.as_bytes(), RoleSource::Builtin).unwrap();
            assert_eq!(file.notices, Vec::<String>::new(), "{key}");
        }
    }

    #[test]
    fn renames_only_keys_it_no_longer_ships_each_to_a_role_it_does() {
        let shipped = bazhen_protocol::roles::BUILTIN_ROLES;
        let renames = renames();
        assert_eq!(renames.len(), RENAMES.len());
        for (old, now) in renames {
            assert_eq!(
                [&old, &now].map(|key| shipped.contains(&key.as_str())),
                [false, true],
                "{old} to {now}"
            );
        }
    }

    #[test]
    fn ships_every_prompt_parsed_using_every_placeholder_its_kind_fills_in() {
        for (kind, text) in PROMPTS {
            let template = Template::parse(kind, text.as_bytes()).unwrap();
            assert_eq!(template.omits(), Vec::<&str>::new(), "{}", kind.name());
        }
        assert_eq!(
            PROMPTS.map(|(kind, _)| kind),
            Kind::ALL,
            "one shipped prompt for each kind"
        );
    }
}
