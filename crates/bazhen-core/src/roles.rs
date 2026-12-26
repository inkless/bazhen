//! The roles defined.

use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;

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

    fn find(&self, key: &str) -> Option<&RoleDefinition> {
        self.roles.iter().find(|r| r.key.as_str() == key)
    }
}

#[cfg(test)]
mod tests {
    use bazhen_protocol::roles::RoleSource;

    use super::*;

    fn key(key: &str) -> Role {
        Role::parse(key).unwrap()
    }

    fn definition(name: &str) -> RoleDefinition {
        RoleDefinition {
            key: key(name),
            title: name.to_owned(),
            description: String::new(),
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
    fn gives_a_holder_of_a_renamed_role_the_role_that_took_its_place() {
        let book = renamed(vec![definition("lead")]);
        assert_eq!(book.held(&key("chief")), Some(&definition("lead")));
        assert_eq!(book.held(&key("other")), None);
    }

    #[test]
    fn defines_no_role_under_a_renamed_key_and_says_which_took_its_place() {
        let book = renamed(vec![definition("lead")]);
        assert_eq!(book.get(&key("chief")), None);
        assert_eq!(
            [key("chief"), key("lead"), key("other")]
                .map(|k| book.renamed(&k).map(|r| r.key.clone())),
            [Some(key("lead")), None, None]
        );
    }

    #[test]
    fn takes_a_definition_of_a_renamed_key_before_its_rename() {
        let book = renamed(vec![definition("lead"), definition("chief")]);
        assert_eq!(book.renamed(&key("chief")), None);
        assert_eq!(book.held(&key("chief")), Some(&definition("chief")));
    }
}
