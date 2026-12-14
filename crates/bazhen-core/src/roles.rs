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
/// authority and no limit, so its holders keep their work and hand nothing on.
const UNDEFINED_RULES: RoleRules<'static> = RoleRules {
    grants: &[],
    single_per_task: false,
    max_active_tasks: None,
};

/// The roles defined now, by key, in the order they were defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleBook {
    roles: Vec<RoleDefinition>,
}

impl RoleBook {
    pub fn new(roles: Vec<RoleDefinition>) -> Self {
        Self { roles }
    }

    pub fn roles(&self) -> &[RoleDefinition] {
        &self.roles
    }

    pub fn get(&self, key: &Role) -> Option<&RoleDefinition> {
        self.find(key.as_str())
    }

    pub fn rules(&self, key: &Role) -> RoleRules<'_> {
        self.rules_of(key.as_str())
    }

    /// The rules of the role keyed `key`, for a caller that names a role rather than holds one.
    pub fn rules_of(&self, key: &str) -> RoleRules<'_> {
        self.find(key).map_or(UNDEFINED_RULES, |r| RoleRules {
            grants: &r.grants,
            single_per_task: r.single_per_task,
            max_active_tasks: r.max_active_tasks,
        })
    }

    fn find(&self, key: &str) -> Option<&RoleDefinition> {
        self.roles.iter().find(|r| r.key.as_str() == key)
    }
}
