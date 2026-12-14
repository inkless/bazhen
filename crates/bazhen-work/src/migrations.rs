//! The work layer's migrations, in the order a database runs them, after the core's. One is never
//! edited, renamed or removed: it has run on users' databases, and the binary's `shipped.jsonl`
//! holds it there.

use bazhen_store::Migration;

pub(crate) const MIGRATIONS: &[Migration] = &[];
