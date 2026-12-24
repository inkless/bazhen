//! The roles defined, and what holding one lets an agent do.

use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;

/// What holding a role on a task lets an agent do, and how much of it one agent may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleRules<'a> {
    pub grants: &'a [Role],
    pub single_per_task: bool,
    /// None for no limit.
    pub max_active_tasks: Option<u64>,
}

/// An assignment can outlive its role's file. A role no definition has any longer gives no
/// authority and no limit, so its holders keep their work and hand nothing on, unless it was
/// renamed ([`RoleBook::with_renames`]).
const UNDEFINED_RULES: RoleRules<'static> = RoleRules {
    grants: &[],
    single_per_task: false,
    max_active_tasks: None,
};

/// The roles defined now, by key, in the order they were defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleBook {
    roles: Vec<RoleDefinition>,
    /// Keys no longer in use, each with the key that took its place.
    renames: Vec<(Role, Role)>,
}

impl RoleBook {
    pub fn new(roles: Vec<RoleDefinition>) -> Self {
        Self {
            roles,
            renames: Vec::new(),
        }
    }

    /// The same roles, with keys that were renamed, each to the second of its pair. An assignment
    /// or a launch made under an old key keeps the role that took its place, but the old key is
    /// not a role to give: [`get`](Self::get) doesn't find it. A definition of the old key comes
    /// before its rename.
    #[must_use]
    pub fn with_renames(mut self, renames: Vec<(Role, Role)>) -> Self {
        self.renames = renames;
        self
    }

    pub fn roles(&self) -> &[RoleDefinition] {
        &self.roles
    }

    pub fn get(&self, key: &Role) -> Option<&RoleDefinition> {
        self.find(key.as_str())
    }

    /// The role that took the place of `key`, when nothing defines `key` and it was renamed.
    pub fn renamed(&self, key: &Role) -> Option<&RoleDefinition> {
        if self.get(key).is_some() {
            return None;
        }
        let (_, now) = self.renames.iter().find(|(old, _)| old == key)?;
        self.get(now)
    }

    /// The role someone given `key` has now: its definition, or that of the role that took its
    /// place.
    pub fn held(&self, key: &Role) -> Option<&RoleDefinition> {
        self.get(key).or_else(|| self.renamed(key))
    }

    /// The rules for someone who holds `key`.
    pub fn rules(&self, key: &Role) -> RoleRules<'_> {
        rules_in(self.held(key))
    }

    /// The rules of the role keyed `key`, for a caller that names a role rather than holds one.
    pub fn rules_of(&self, key: &str) -> RoleRules<'_> {
        rules_in(self.find(key))
    }

    /// The first thing the role `key` needs that `met` says an agent lacks.
    pub fn unmet(&self, key: &Role, met: impl Fn(&str) -> bool) -> Option<&str> {
        let needs = &self.held(key)?.needs;
        needs.iter().map(String::as_str).find(|need| !met(need))
    }

    /// Whether someone given `key` has the role `now`, under that key or one it replaced.
    pub fn holds(&self, key: &Role, now: &Role) -> bool {
        self.held(key).map_or(key, |r| &r.key) == now
    }

    fn find(&self, key: &str) -> Option<&RoleDefinition> {
        self.roles.iter().find(|r| r.key.as_str() == key)
    }
}

fn rules_in(role: Option<&RoleDefinition>) -> RoleRules<'_> {
    role.map_or(UNDEFINED_RULES, |r| RoleRules {
        grants: &r.grants,
        single_per_task: r.single_per_task,
        max_active_tasks: r.max_active_tasks,
    })
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::roles::RoleSource;

    use super::*;

    fn key(key: &str) -> Role {
        Role::parse(key).unwrap()
    }

    fn definition(name: &str, grants: &[&str]) -> RoleDefinition {
        RoleDefinition {
            key: key(name),
            title: name.to_owned(),
            description: String::new(),
            grants: grants.iter().map(|g| key(g)).collect(),
            single_per_task: true,
            max_active_tasks: Some(3),
            needs: Vec::new(),
            priority: 0,
            icon: None,
            color: None,
            prompt: name.to_owned(),
            source: RoleSource::Builtin,
        }
    }

    fn renamed(roles: Vec<RoleDefinition>) -> RoleBook {
        RoleBook::new(roles).with_renames(vec![(key("chief"), key("lead"))])
    }

    #[test]
    fn gives_a_holder_of_a_renamed_role_the_rules_of_the_role_that_took_its_place() {
        let book = renamed(vec![definition("lead", &["worker"])]);
        assert_eq!(book.rules(&key("chief")), book.rules(&key("lead")));
        assert_eq!(book.rules(&key("chief")).grants, [key("worker")]);
        assert_eq!(book.rules(&key("other")), UNDEFINED_RULES);
    }

    #[test]
    fn defines_no_role_under_a_renamed_key_and_says_which_took_its_place() {
        let book = renamed(vec![definition("lead", &[])]);
        assert_eq!(book.get(&key("chief")), None);
        assert_eq!(
            [key("chief"), key("lead"), key("other")]
                .map(|k| book.renamed(&k).map(|r| r.key.clone())),
            [Some(key("lead")), None, None]
        );
    }

    #[test]
    fn names_the_first_need_an_agent_given_a_role_lacks_by_the_roles_old_key_too() {
        let lead = RoleDefinition {
            needs: ["desk", "badge"].map(str::to_owned).to_vec(),
            ..definition("lead", &[])
        };
        let book = renamed(vec![lead, definition("worker", &[])]);
        let unmet = |k: &str, has: &[&str]| {
            let found = book.unmet(&key(k), |need| has.contains(&need));
            found.map(str::to_owned)
        };
        assert_eq!(
            [
                unmet("lead", &[]),
                unmet("lead", &["desk"]),
                unmet("chief", &["desk"]),
                unmet("lead", &["badge", "desk"]),
                unmet("worker", &[]),
                unmet("other", &[]),
            ],
            [
                Some("desk".to_owned()),
                Some("badge".to_owned()),
                Some("badge".to_owned()),
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn takes_a_definition_of_a_renamed_key_before_its_rename() {
        let book = renamed(vec![
            definition("lead", &["worker"]),
            definition("chief", &["reviewer"]),
        ]);
        assert_eq!(book.renamed(&key("chief")), None);
        assert_eq!(book.rules(&key("chief")).grants, [key("reviewer")]);
    }
}
