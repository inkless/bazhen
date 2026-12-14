//! The work layer's migrations, in the order a database runs them, after the core's. One is never
//! edited, renamed or removed: it has run on users' databases.

use bazhen_store::Migration;

pub(crate) const MIGRATIONS: &[Migration] = &[];
