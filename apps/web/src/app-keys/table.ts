import type { AppKey } from "@bazhen/protocol/web";
import type { AppAction } from "./actions.ts";

/** The shortcut list's groups, in the order it shows them. */
export const KEY_GROUPS = ["Go", "Agent", "Shells", "Lists", "Needs you"] as const;

export type KeyGroup = (typeof KEY_GROUPS)[number];

/** One action the app can do from a key: what the shortcut list calls it, and its default keys. */
export interface AppKeyRow {
  readonly action: AppAction;
  readonly label: string;
  readonly group: KeyGroup;
  /** As key maps write chords: `mod+k`, `?`. */
  readonly chords: readonly string[];
  /** Whether a held key does it again, as a step through a list does; a toggle does it once. */
  readonly repeats?: true;
  /** When its key is bound, as "while …", for one bound only while there is something to act on. */
  readonly boundWhile?: string;
}

/**
 * The keys of every action this app can do. An action of `APP_ACTIONS` missing here has nothing to
 * act on yet, so it is neither bound nor listed.
 */
export const APP_KEY_TABLE: readonly AppKeyRow[] = [
  { action: "needs-you", label: "Needs you", group: "Go", chords: ["mod+i"] },
  { action: "tasks", label: "Tasks", group: "Go", chords: ["mod+o"] },
  {
    action: "fleet.focus",
    label: "Move focus to the fleet",
    group: "Go",
    chords: ["mod+e"],
    boundWhile: "while the fleet's list is drawn",
  },
  { action: "shortcuts", label: "Keyboard shortcuts", group: "Go", chords: ["mod+/", "?"] },
  {
    action: "agent.previous",
    label: "Previous agent",
    group: "Agent",
    chords: ["mod+arrowup"],
    repeats: true,
    boundWhile: "while agents are listed",
  },
  {
    action: "agent.next",
    label: "Next agent",
    group: "Agent",
    chords: ["mod+arrowdown"],
    repeats: true,
    boundWhile: "while agents are listed",
  },
  {
    action: "agent.last",
    label: "Back to the last agent",
    group: "Agent",
    chords: ["mod+;"],
    boundWhile: "once another agent has been shown",
  },
  {
    action: "shell.previous",
    label: "Previous shell",
    group: "Shells",
    chords: ["mod+["],
    repeats: true,
    boundWhile: "while an agent shows more than one shell",
  },
  {
    action: "shell.next",
    label: "Next shell",
    group: "Shells",
    chords: ["mod+]"],
    repeats: true,
    boundWhile: "while an agent shows more than one shell",
  },
  {
    action: "shell.new",
    label: "New shell beside this agent",
    group: "Shells",
    chords: ["mod+\\"],
    boundWhile: "while the agent shown can open a shell",
  },
  {
    action: "dock.toggle",
    label: "Show or hide the shells",
    group: "Shells",
    chords: ["mod+j"],
    boundWhile: "while an agent's shells sit beside it",
  },
];

/** The table's keys, as the daemon serves keys.toml's, so its keys can be laid over them. */
export const DEFAULT_BINDINGS: readonly AppKey[] = APP_KEY_TABLE.map(({ action, chords }) => ({
  action,
  chords: [...chords],
}));

/** The first of `action`'s keys in `bindings`, as a button shows it; none when it has no key. */
export function chordFor(
  action: AppAction,
  bindings: readonly AppKey[] = DEFAULT_BINDINGS,
): string | undefined {
  return bindings.find((b) => b.action === action)?.chords[0];
}

/** The actions in the table whose keys repeat while held. */
export const REPEATING: ReadonlySet<string> = new Set(
  APP_KEY_TABLE.filter((row) => row.repeats === true).map((row) => row.action),
);
