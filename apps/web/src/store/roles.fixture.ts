import { AgentColor, type RoleDefinition } from "@bazhen/protocol/web";

/** The role of `key`, titled by it and listed by nothing, or what `over` makes of it. */
export const roleDefinition = (
  key: string,
  over: Partial<RoleDefinition> = {},
): RoleDefinition => ({
  key,
  title: key.charAt(0).toUpperCase() + key.slice(1),
  description: `What a ${key} does.`,
  grants: [],
  singlePerTask: false,
  maxActiveTasks: null,
  needs: [],
  priority: 0,
  icon: null,
  color: null,
  prompt: "Work.",
  source: "builtin",
  ...over,
});

/** The lead as it ships: first in a list, with a purple flag. */
export const LEAD = roleDefinition("lead", {
  priority: 100,
  icon: "flag",
  color: AgentColor.enum.purple,
});

/** What the daemon answers the read of `roles` with. */
export const rolesAnswer = (roles: readonly RoleDefinition[]) => ({
  roles,
  problems: [],
  notices: [],
});
