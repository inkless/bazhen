import type { AppKey, KeysProblem } from "@bazhen/protocol/web";

/** What the app does on a key, by the name keys.toml's `[app]` binds it by. */
export const APP_ACTIONS = [
  "goto",
  "needs-you",
  "tasks",
  "agent.previous",
  "agent.next",
  "agent.last",
  "shell.previous",
  "shell.next",
  "shell.new",
  "dock.toggle",
  "fleet.toggle",
  "details.toggle",
  "fleet.focus",
  "shortcuts",
] as const;

export type AppAction = (typeof APP_ACTIONS)[number];

const known: ReadonlySet<string> = new Set(APP_ACTIONS);

/**
 * keys.toml's app keys for the actions this app has, and one problem naming each it hasn't: the
 * daemon serves any name of an action's form, and only the app knows its actions.
 */
export function appKeys(served: readonly AppKey[]): { keys: AppKey[]; problems: KeysProblem[] } {
  const keys: AppKey[] = [];
  const problems: KeysProblem[] = [];
  for (const key of served) {
    if (known.has(key.action)) keys.push(key);
    else problems.push({ key: `app.${shownKey(key.action)}`, problem: "there is no such action" });
  }
  return { keys, problems };
}

/** A key as keys.toml would write it: bare when TOML takes it bare, as the daemon names keys. */
export function shownKey(name: string): string {
  return /^[A-Za-z0-9_-]+$/.test(name) ? name : JSON.stringify(name);
}
