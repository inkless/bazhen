//! What the protocol means beyond what its JSON Schema can say. `cargo xtask schema` publishes it
//! as `packages/protocol/schema/semantics.json`, so it counts toward the protocol id.
//!
//! `constants` are the values a client takes from the protocol rather than from a schema: the
//! frame and history limits, the most rows, the longest name and wait, the roles Bazhen ships, the
//! colours a terminal is drawn in, the hook's version and reply type, and the holder's version,
//! frame limits and error codes. `cargo xtask schema` writes them into
//! `packages/protocol/src/gen/constants.ts` too, and changing one changes the id by itself.
//!
//! For anything else a schema can't say, such as a refinement, a route, or what the daemon does
//! with a message, bump `REVISION` and say why in `REASON`, in the change that alters it in a
//! way a client of the build before would misread.

/// How many times the protocol has changed in a way its schema doesn't show.
pub const REVISION: u32 = 4;

/// Why `REVISION` last moved.
pub const REASON: &str = "A shell this daemon was opening when its start ended without recording it running or failed is given up while the daemon runs, once past its deadline, not only after a restart: a client may see a shell it opened go to closing, and then closed, with no close asked for.";
