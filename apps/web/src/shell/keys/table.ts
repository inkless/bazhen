import type { AppKey } from "@bazhen/protocol/web";

/** What the app does on a key, by the name keys.toml's `[app]` binds it by: those this app has. */
export type AppAction =
  | "goto"
  | "needs-you"
  | "tasks"
  | "settings"
  | "fleet.focus"
  | "fleet.toggle"
  | "details.toggle"
  | "shortcuts"
  | "agent.start"
  | "agent.previous"
  | "agent.next"
  | "agent.last"
  | "shell.previous"
  | "shell.next"
  | "shell.new"
  | "dock.toggle";

/** The shortcut list's groups, in the order it shows them. */
export const KEY_GROUPS = [
  "Go",
  "Agent",
  "Shells",
  "View",
  "In a terminal",
  "Outside a terminal: lists and views",
  "In Needs you",
] as const;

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
  /** Why its default may not reach the page on Apple's keyboards or the others', to be tried there. */
  readonly caveats?: readonly KeyCaveat[];
}

/** A default key something before the page may take on one platform: a browser or an extension. */
export interface KeyCaveat {
  readonly apple: boolean;
  readonly reason: string;
}

/** The keys of every action this app can do. */
export const APP_KEY_TABLE: readonly AppKeyRow[] = [
  {
    action: "goto",
    label: "Go to",
    group: "Go",
    chords: ["mod+k"],
    caveats: [
      { apple: false, reason: "Firefox opens its web console on Ctrl+Shift+K." },
      { apple: true, reason: "Firefox puts focus in its search bar on ⌘K." },
    ],
  },
  {
    action: "needs-you",
    label: "Needs you",
    group: "Go",
    chords: ["mod+i"],
    caveats: [
      { apple: false, reason: "Chrome and Firefox open their developer tools on Ctrl+Shift+I." },
    ],
  },
  {
    action: "tasks",
    label: "Tasks",
    group: "Go",
    chords: ["mod+o"],
    caveats: [
      {
        apple: false,
        reason: "Chrome opens its bookmarks on Ctrl+Shift+O, and Firefox its library.",
      },
    ],
  },
  {
    action: "fleet.focus",
    label: "Move focus to the fleet",
    group: "Go",
    chords: ["mod+e"],
    boundWhile: "while the fleet's list is drawn",
    caveats: [{ apple: false, reason: "Firefox opens its network monitor on Ctrl+Shift+E." }],
  },
  { action: "shortcuts", label: "Keyboard shortcuts", group: "Go", chords: ["mod+/", "?"] },
  // No default: browsers keep Mod+N for a new window, so keys.toml may give it one.
  { action: "agent.start", label: "Start an agent", group: "Agent", chords: [] },
  {
    action: "agent.previous",
    label: "Previous agent",
    group: "Agent",
    chords: ["mod+arrowup"],
    repeats: true,
    boundWhile: "while the current project has live agents and focus isn't in a text field",
  },
  {
    action: "agent.next",
    label: "Next agent",
    group: "Agent",
    chords: ["mod+arrowdown"],
    repeats: true,
    boundWhile: "while the current project has live agents and focus isn't in a text field",
  },
  {
    action: "agent.last",
    label: "Back to the last agent",
    group: "Agent",
    chords: ["mod+;"],
    boundWhile: "once another agent has been shown, while it is live",
  },
  {
    action: "shell.previous",
    label: "Previous shell",
    group: "Shells",
    chords: ["mod+["],
    repeats: true,
    boundWhile: "while an agent has another shell to show",
    caveats: [{ apple: true, reason: "Every browser goes back a page on ⌘[." }],
  },
  {
    action: "shell.next",
    label: "Next shell",
    group: "Shells",
    chords: ["mod+]"],
    repeats: true,
    boundWhile: "while an agent has another shell to show",
    caveats: [{ apple: true, reason: "Every browser goes forward a page on ⌘]." }],
  },
  {
    action: "shell.new",
    label: "New shell in this agent's worktree",
    group: "Shells",
    chords: ["mod+\\"],
    boundWhile: "while the agent shown can open a shell",
    caveats: [{ apple: true, reason: "1Password fills a form on ⌘\\ while it is installed." }],
  },
  {
    action: "dock.toggle",
    label: "Show or hide the shell dock",
    group: "Shells",
    chords: ["mod+j"],
    boundWhile: "while an agent's shells sit beside it",
    caveats: [
      {
        apple: false,
        reason: "Chrome opens its console on Ctrl+Shift+J, and Firefox its browser console.",
      },
    ],
  },
  {
    action: "fleet.toggle",
    label: "Show or hide the fleet",
    group: "View",
    chords: ["mod+b"],
    caveats: [
      {
        apple: false,
        reason: "Chrome and Firefox show or hide their bookmarks bar on Ctrl+Shift+B.",
      },
    ],
  },
  {
    action: "details.toggle",
    label: "Show or hide Details",
    group: "View",
    chords: ["mod+alt+b"],
    caveats: [{ apple: true, reason: "Chrome opens its bookmark manager on ⌘⌥B." }],
  },
  // Last, as Go to lists only the first few until something is typed. No default: browsers keep
  // Mod+, for their own settings.
  { action: "settings", label: "Settings", group: "Go", chords: [] },
];

/** A key a list handles itself, on its own lines: listed with the app's, and bound nowhere else. */
export interface ListKeyRow {
  readonly id:
    | "fleet.rename"
    | "list.move"
    | "list.open"
    | "page.terminal"
    | "page.needs-you"
    | "page.tasks"
    | "need.allow"
    | "need.deny"
    | "need.reply";
  readonly label: string;
  readonly group: KeyGroup;
  readonly chords: readonly string[];
  /** Its keys are pressed one after the other, as G then N, rather than either one. */
  readonly inTurn?: true;
}

/**
 * The keys of the fleet's list (`screens/fleet/line-keys.ts`), of it, Needs you and Tasks
 * (`screens/row-keys.ts`), and of a card in Needs you (`screens/needs-you/NeedRowView.tsx`), and
 * the page's own outside a terminal (`page-keys.ts`), which keys.toml doesn't move.
 */
export const LIST_KEY_TABLE: readonly ListKeyRow[] = [
  {
    id: "fleet.rename",
    label: "Rename the selected agent (in the fleet list)",
    group: "Agent",
    chords: ["f2"],
  },
  {
    id: "list.move",
    label: "Move down or up (or ↓ ↑)",
    group: "Outside a terminal: lists and views",
    chords: ["j", "k"],
  },
  {
    id: "list.open",
    label: "Open",
    group: "Outside a terminal: lists and views",
    chords: ["enter"],
  },
  {
    id: "page.terminal",
    label: "Back to the terminal",
    group: "Outside a terminal: lists and views",
    chords: ["escape"],
  },
  {
    id: "page.needs-you",
    label: "Go to Needs you",
    group: "Outside a terminal: lists and views",
    chords: ["g", "n"],
    inTurn: true,
  },
  {
    id: "page.tasks",
    label: "Go to Tasks",
    group: "Outside a terminal: lists and views",
    chords: ["g", "t"],
    inTurn: true,
  },
  {
    id: "need.allow",
    label: "Allow, or approve, the selected card",
    group: "In Needs you",
    chords: ["a"],
  },
  { id: "need.deny", label: "Deny", group: "In Needs you", chords: ["d"] },
  { id: "need.reply", label: "Reply, or ask for changes", group: "In Needs you", chords: ["r"] },
];

/** The table's keys, as the daemon serves keys.toml's, so its keys can be laid over them. */
export const DEFAULT_BINDINGS: readonly AppKey[] = APP_KEY_TABLE.map(({ action, chords }) => ({
  action,
  chords: [...chords],
}));

/** The first of `action`'s keys in `bindings`, as a button shows it; none when it has no key. */
export function chordFor(action: AppAction, bindings: readonly AppKey[]): string | undefined {
  return bindings.find((b) => b.action === action)?.chords[0];
}

/** The actions in the table whose keys repeat while held. */
export const REPEATING: ReadonlySet<string> = new Set(
  APP_KEY_TABLE.filter((row) => row.repeats === true).map((row) => row.action),
);
