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
pub const REVISION: u32 = 9;

/// Why `REVISION` last moved.
pub const REASON: &str = "An escalation is asked first of the agent that gave its asker the task, and raises no item in the human's inbox until that agent's time is over or it closes; one over 500 characters is refused, where a build before cut it.";
