// What a script needs of the capped rail, `scripts/xtask.sh capped`: the names
// crates/bazhen-capped gives its flags and its variable, which these must match.

/** The rail, as a Makefile recipe or a script runs it. */
export const CAPPED_RAIL = ["scripts/xtask.sh", "capped"] as const;

/** Names the file a run with a memory kill appends its command to (`cli.rs`). */
export const KILLS_ENV = "BZ_CAPPED_KILLS";

/**
 * Keeps a memory kill from failing the run, for a command that counts its tests' kills
 * (`args.rs`). The standards check allows it only on the targets in `COUNTED_KILLS_TARGETS` in
 * standards/tests.toml.
 */
export const COUNTED_KILLS_FLAG = "--memory-kills-counted";

/** Gives a run a scope of its own even inside a capped scope (`args.rs`). */
export const OWN_SCOPE_FLAG = "--own-scope";
