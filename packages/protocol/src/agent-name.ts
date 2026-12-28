import { z } from "zod";
import { ID_BODY } from "./ids.ts";

/**
 * The prefix of every kind of Bazhen id (foundation-design §3): no name is a whole id of any. Core
 * mints the ids, and a test there holds this list to its kinds.
 */
export const ID_PREFIXES = [
  "host",
  "env",
  "agent",
  "task",
  "asgn",
  "attn",
  "ntc",
  "msg",
  "term",
  "dev",
  "att",
  "lease",
  "obs",
] as const;

/** The most characters an agent's name has. */
export const AGENT_NAME_MAX = 40;

/**
 * An agent's name, the handle a human or another agent addresses it by (foundation-design §11.4):
 * the characters a Claude Code session name takes unquoted. It starts with a letter or digit, so
 * a command line never reads it as an option, and it is never exactly an id of any kind, so a
 * reference is always one or the other. `agent_tools` is a name; only a whole id is refused.
 */
export const AgentName = z
  .string()
  .regex(
    new RegExp(
      `^(?!(?:${ID_PREFIXES.join("|")})_${ID_BODY}$)[A-Za-z0-9][A-Za-z0-9_-]{0,${AGENT_NAME_MAX - 1}}$`,
    ),
    {
      message:
        "a name is 1 to 40 letters, digits, - or _, starts with a letter or digit, and isn't an id",
    },
  );
