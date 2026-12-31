import type { AppKey } from "@bazhen/protocol/web";

/** The places in the person's order of projects that have a key. */
export const PROJECT_PLACES = [1, 2, 3, 4, 5, 6, 7, 8, 9] as const;

export type ProjectAction = `project.${(typeof PROJECT_PLACES)[number]}`;

/** The action that shows them all, which stand at place 0. */
export const ALL_ACTION = "project.all";

/** What the app does on a key, by the name `[keys.app]` binds it by: those this app has. */
export type AppAction =
  | "goto"
  | "needs-you"
  | "tasks"
  | "notebook"
  | typeof ALL_ACTION
  | ProjectAction
  | "back"
  | "forward"
  | "settings"
  | "spending"
  | "fleet.toggle"
  | "details.toggle"
  | "shortcuts"
  | "agent.start"
  | "agent.previous"
  | "agent.next"
  | "agent.last"
  | "agent.pin"
  | "shell.previous"
  | "shell.next"
  | "shell.new"
  | "shell.standalone"
  | "shell.close"
  | "dock.toggle"
  | "changes.toggle"
  | "page.focus"
  | "page.find"
  | "page.reload"
  | "config.reload";

/** The shortcut list's groups, in the order it shows them. */
export const KEY_GROUPS = [
  "Go",
  "Agent",
  "Shells",
  "View",
  "In a terminal",
  "In lists",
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
  /** Its default keys on Apple's platforms, in place of `chords`. */
  readonly appleChords?: readonly string[];
  /** Its default keys in the desktop window alone, before the others: a browser has its own on them. */
  readonly desktopChords?: readonly string[];
  /** As `desktopChords`, off Apple's platforms alone, before them: a Mac's Option types with them. */
  readonly offAppleDesktopChords?: readonly string[];
  /** Whether a held key does it again, as a step through a list does; a toggle does it once. */
  readonly repeats?: true;
  /** When its key is bound, as "while …", for one bound only while there is something to act on. */
  readonly boundWhile?: string;
  /** Why a default may not reach the page on Apple's keyboards or the others', to be tried there. */
  readonly caveats?: readonly KeyCaveat[];
}

/** A default key something before the page may take on one platform: a browser or an extension. */
export interface KeyCaveat {
  /** Which of the action's default keys, as `chords` has it. */
  readonly chord: string;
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
    offAppleDesktopChords: ["alt+k"],
    caveats: [
      { chord: "mod+k", apple: false, reason: "Firefox opens its web console on Ctrl+Shift+K." },
      { chord: "mod+k", apple: true, reason: "Firefox puts focus in its search bar on ⌘K." },
    ],
  },
  {
    action: "needs-you",
    label: "Needs you",
    group: "Go",
    chords: ["mod+i"],
    caveats: [
      {
        chord: "mod+i",
        apple: false,
        reason: "Chrome and Firefox open their developer tools on Ctrl+Shift+I.",
      },
    ],
  },
  {
    action: "tasks",
    label: "Tasks",
    group: "Go",
    chords: ["mod+o"],
    caveats: [
      {
        chord: "mod+o",
        apple: false,
        reason: "Chrome opens its bookmarks on Ctrl+Shift+O, and Firefox its library.",
      },
    ],
  },
  {
    action: "notebook",
    label: "Find a file in the Notebook",
    group: "Go",
    chords: ["mod+p"],
    caveats: [
      {
        chord: "mod+p",
        apple: false,
        reason: "Firefox opens a private window on Ctrl+Shift+P, and the page never gets it.",
      },
    ],
  },
  {
    action: ALL_ACTION,
    label: "All projects",
    group: "Go",
    chords: ["mod+0"],
    // ⌘0 puts the page's zoom back, in every browser and in the desktop window.
    appleChords: [],
    offAppleDesktopChords: ["alt+0"],
  },
  ...PROJECT_PLACES.map((place): AppKeyRow => ({
    action: `project.${place}`,
    label: `Switch to project ${place}`,
    group: "Go",
    chords: [`mod+${place}`],
    offAppleDesktopChords: [`alt+${place}`],
    caveats: [
      {
        chord: `mod+${place}`,
        apple: true,
        reason: "In a tab, a browser may go to another of its tabs on ⌘1 to ⌘9.",
      },
    ],
  })),
  { action: "shortcuts", label: "Keyboard shortcuts", group: "Go", chords: ["mod+/", "?"] },
  {
    action: "agent.start",
    label: "Start an agent",
    group: "Agent",
    chords: [],
    desktopChords: ["mod+n"],
  },
  {
    action: "agent.previous",
    label: "Previous agent",
    group: "Agent",
    chords: ["mod+arrowup"],
    repeats: true,
    boundWhile: "while the fleet lists live agents and focus isn't in a text field",
  },
  {
    action: "agent.next",
    label: "Next agent",
    group: "Agent",
    chords: ["mod+arrowdown"],
    repeats: true,
    boundWhile: "while the fleet lists live agents and focus isn't in a text field",
  },
  {
    action: "agent.last",
    label: "Back to the last agent",
    group: "Agent",
    chords: ["mod+;"],
    boundWhile: "once another agent has been shown, while it is live",
  },
  {
    action: "agent.pin",
    label: "Pin or unpin this agent",
    group: "Agent",
    chords: [],
    boundWhile: "while a live agent is shown",
  },
  {
    action: "shell.previous",
    label: "Previous shell",
    group: "Shells",
    chords: [],
    repeats: true,
    boundWhile: "while there is another shell to step to",
  },
  {
    action: "shell.next",
    label: "Next shell",
    group: "Shells",
    chords: [],
    repeats: true,
    boundWhile: "while there is another shell to step to",
  },
  {
    action: "shell.new",
    label: "New shell, beside the agent shown if there is one",
    group: "Shells",
    chords: ["mod+\\"],
    desktopChords: ["mod+t"],
    boundWhile: "while no agent is shown, or one that can open a shell",
    caveats: [
      {
        chord: "mod+\\",
        apple: true,
        reason: "1Password fills a form on ⌘\\ while it is installed.",
      },
    ],
  },
  {
    action: "shell.standalone",
    label: "New standalone shell",
    group: "Shells",
    chords: ["mod+alt+t"],
    caveats: [
      {
        chord: "mod+alt+t",
        apple: true,
        reason: "Safari may show or hide its toolbar on ⌘⌥T, as many Mac apps do.",
      },
    ],
  },
  {
    action: "shell.close",
    label: "Close the shell you're in",
    group: "Shells",
    chords: [],
    desktopChords: ["mod+w"],
    boundWhile: "while a shell is shown",
  },
  {
    action: "dock.toggle",
    label: "Show or hide the shell dock",
    group: "Shells",
    chords: ["ctrl+`", "mod+j"],
    boundWhile: "while an agent's shells sit beside it",
    caveats: [
      {
        chord: "mod+j",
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
        chord: "mod+b",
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
    caveats: [
      { chord: "mod+alt+b", apple: true, reason: "Chrome opens its bookmark manager on ⌘⌥B." },
    ],
  },
  {
    action: "changes.toggle",
    label: "Show or hide what an agent changed",
    group: "View",
    chords: [],
    boundWhile: "while an agent is shown",
  },
  {
    action: "page.focus",
    label: "Focus on the page, or bring back what was around it",
    group: "View",
    chords: [],
    boundWhile: "while a page of the Notebook is shown",
  },
  {
    action: "page.find",
    label: "Find in this page",
    group: "View",
    chords: [],
    desktopChords: ["mod+f"],
    boundWhile: "while a file is open, in the Notebook or in Details",
  },
  // Last, as Go to lists only the first few until something is typed.
  {
    action: "settings",
    label: "Settings",
    group: "Go",
    chords: ["mod+,"],
    caveats: [
      { chord: "mod+,", apple: true, reason: "Chrome and Firefox open their own settings on ⌘,." },
    ],
  },
  {
    action: "spending",
    label: "Spending",
    group: "Go",
    chords: [],
  },
  { action: "back", label: "Back", group: "Go", chords: ["mod+["] },
  { action: "forward", label: "Forward", group: "Go", chords: ["mod+]"] },
  // Called as the desktop app's menu on a Mac calls them (apps/electron, platform.ts).
  { action: "page.reload", label: "Reload Page", group: "View", chords: [] },
  { action: "config.reload", label: "Reload config.toml", group: "View", chords: [] },
];

/** A key of a part of a page, which the part takes itself while focus is in it (`part.ts`). */
export interface PartKeyRow<Id extends string = string> {
  readonly id: Id;
  readonly chords: readonly string[];
  /** Its keys on Apple's platforms, in place of `chords`. */
  readonly appleChords?: readonly string[];
  /** Its key is the digit 1, and stands for each up to this one. */
  readonly upTo?: number;
  /** A held key does it again, as a step does. */
  readonly repeats?: true;
  /** It works in a text field too: always, or, of an arrow, where the caret has no line to go to. */
  readonly inText?: true | "edge";
  /** It answers something, so it waits a moment on what has just come under it. */
  readonly waits?: true;
}

/** A part's key as the shortcut list shows it, with the app's; config.toml doesn't move it. */
export interface ListKeyRow extends PartKeyRow<
  | "list.move"
  | "list.open"
  | "page.terminal"
  | "page.region"
  | "cursor.move"
  | "cursor.step"
  | "cursor.next"
  | "cursor.previous"
  | "cursor.take"
  | "answer.pick"
  | "answer.write"
  | "answer.send"
  | "answer.leave"
  | "need.allow"
  | "need.deny"
  | "need.asked-page"
  | "need.terminal"
  | "need.page"
> {
  readonly label: string;
  readonly group: KeyGroup;
}

/**
 * The keys inside pages, which config.toml doesn't move, in the order the list of keys shows them: a
 * part of a page says what each does there (`usePart` in `part.ts`). `page.terminal` is the page's
 * own (`page-keys.ts`), `page.region` its landmarks' (React Aria), and `list.*` are the lists'
 * (`screens/row-keys.ts`). The fleet's list (`screens/fleet/line-keys.ts`) has keys too, for someone
 * without a mouse, which this leaves out.
 */
export const LIST_KEY_TABLE: readonly ListKeyRow[] = [
  { id: "page.terminal", label: "Back to the terminal", group: "Go", chords: ["escape"] },
  {
    id: "page.region",
    label: "Next part of the page, or the one before",
    group: "Go",
    chords: ["f6", "shift+f6"],
  },
  { id: "list.move", label: "Move down or up (or ↓ ↑)", group: "In lists", chords: ["j", "k"] },
  { id: "list.open", label: "Open", group: "In lists", chords: ["enter"] },
  {
    id: "cursor.move",
    label: "Move down or up, and on to the next card",
    group: "In Needs you",
    chords: ["arrowdown", "arrowup"],
    repeats: true,
    inText: "edge",
  },
  {
    id: "cursor.step",
    label: "The same, but past a box for words (or → ←)",
    group: "In Needs you",
    chords: ["j", "k", "arrowright", "arrowleft"],
    repeats: true,
  },
  {
    id: "cursor.next",
    label: "Next card, and from the last the first",
    group: "In Needs you",
    chords: ["tab"],
    repeats: true,
    inText: true,
  },
  {
    id: "cursor.previous",
    label: "Card before, and from the first the last",
    group: "In Needs you",
    chords: ["shift+tab"],
    repeats: true,
    inText: true,
  },
  {
    id: "cursor.take",
    label: "Do what the cursor is on",
    group: "In Needs you",
    chords: ["enter"],
    waits: true,
  },
  {
    id: "answer.pick",
    label: "Pick that answer, or tick it",
    group: "In Needs you",
    chords: ["1"],
    upTo: 9,
  },
  {
    id: "answer.write",
    label: "Write an answer, or why you deny",
    group: "In Needs you",
    chords: ["r"],
    waits: true,
  },
  {
    id: "answer.send",
    label: "Send what is picked and written, beside a page too",
    group: "In Needs you",
    chords: ["ctrl+enter"],
    appleChords: ["meta+enter"],
    waits: true,
  },
  {
    id: "answer.leave",
    label: "Stop writing",
    group: "In Needs you",
    chords: ["escape"],
    inText: true,
  },
  {
    id: "need.allow",
    label: "Allow, or approve",
    group: "In Needs you",
    chords: ["a"],
    waits: true,
  },
  { id: "need.deny", label: "Deny, or dismiss", group: "In Needs you", chords: ["d"], waits: true },
  {
    id: "need.asked-page",
    label: "Open the page it asks about",
    group: "In Needs you",
    chords: ["o"],
    waits: true,
  },
  {
    id: "need.terminal",
    label: "Open the agent's terminal",
    group: "In Needs you",
    chords: ["t"],
    waits: true,
  },
  {
    id: "need.page",
    label: "A page down, or up with Shift",
    group: "In Needs you",
    chords: ["space", "shift+space"],
    repeats: true,
  },
];

export const isProjectAction = (action: string): action is ProjectAction =>
  PROJECT_PLACES.some((place) => action === `project.${place}`);

/**
 * The action that switches to the project at `place`, or at 0 shows them all; undefined for one past
 * those with a key.
 */
export function projectActionAt(
  place: number | undefined,
): ProjectAction | typeof ALL_ACTION | undefined {
  if (place === 0) return ALL_ACTION;
  const keyed = PROJECT_PLACES.find((one) => one === place);
  return keyed && `project.${keyed}`;
}

const defaults = (desktop: boolean, apple: boolean): readonly AppKey[] =>
  APP_KEY_TABLE.map(({ action, desktopChords = [], offAppleDesktopChords = [], ...row }) => {
    const chords = (apple ? row.appleChords : undefined) ?? row.chords;
    return {
      action,
      chords: desktop
        ? [...(apple ? [] : offAppleDesktopChords), ...desktopChords, ...chords]
        : [...chords],
    };
  });

/**
 * The table's keys off Apple's platforms, as the daemon serves config.toml's, so its keys can be laid
 * over them.
 */
export const DEFAULT_BINDINGS = defaults(false, false);

const APPLE_BINDINGS = defaults(false, true);
const APPLE_DESKTOP_BINDINGS = defaults(true, true);
const OFF_APPLE_DESKTOP_BINDINGS = defaults(true, false);

/** The table's keys on one platform: in the desktop window, with those a browser keeps too. */
export function defaultBindings(apple: boolean, desktop: boolean): readonly AppKey[] {
  if (!desktop) return apple ? APPLE_BINDINGS : DEFAULT_BINDINGS;
  return apple ? APPLE_DESKTOP_BINDINGS : OFF_APPLE_DESKTOP_BINDINGS;
}

/** The first of `action`'s keys in `bindings`, as a button shows it; none when it has no key. */
export function chordFor(action: AppAction, bindings: readonly AppKey[]): string | undefined {
  return bindings.find((b) => b.action === action)?.chords[0];
}

/** The actions in the table whose keys repeat while held. */
export const REPEATING: ReadonlySet<string> = new Set(
  APP_KEY_TABLE.filter((row) => row.repeats === true).map((row) => row.action),
);
