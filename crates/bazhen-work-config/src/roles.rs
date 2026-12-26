//! The roles in force, from the built-ins and the user's role files.

use std::collections::HashMap;

use bazhen_core::roles::RoleBook;
use bazhen_protocol::names::Role;
use bazhen_protocol::roles::RoleDefinition;

use crate::builtin;

/// A user's role file, read and parsed, named from the config directory (`roles/lead.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRole {
    pub file: String,
    pub role: RoleDefinition,
}

/// The roles in force: the built-ins, each replaced whole by a user file of its key, and the user
/// files of new keys.
pub fn resolve_roles(builtins: &[RoleDefinition], user: &[UserRole]) -> RoleBook {
    // The last file of a key replaces its built-in, as a map built from them in order would.
    let replaced: HashMap<&Role, &RoleDefinition> =
        user.iter().map(|u| (&u.role.key, &u.role)).collect();
    let shipped = |key: &Role| builtins.iter().any(|b| b.key == *key);
    let roles = builtins
        .iter()
        .map(|b| replaced.get(&b.key).copied().unwrap_or(b).clone())
        .chain(
            user.iter()
                .map(|u| u.role.clone())
                .filter(|r| !shipped(&r.key)),
        )
        .collect();
    RoleBook::new(roles).with_renames(builtin::renames())
}
