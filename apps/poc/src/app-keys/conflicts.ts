import type { AppKey, KeysProblem, KeysResponse } from "@bazhen/protocol/web";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";
import { shownKey } from "./actions.ts";
import { APP_KEY_TABLE } from "./table.ts";

const keys = (chords: readonly string[]): ReadonlySet<string> =>
  new Set(chords.map((c) => canonical(c, "terminal") ?? c));

/**
 * The chords a browser keeps for its tabs and windows while the app is in a tab, so the page never
 * sees them, as Chrome and Firefox bind them on a Mac and elsewhere. Chrome's are Chromium's
 * reserved commands (`IsReservedCommandOrKey`, in chrome/browser/ui/browser_command_controller.cc):
 * new tab and window, a private window, close tab and window, reopen the closed tab, the next and
 * previous tab, and quit. Firefox's are its keys marked `reserved` (browser/base/content/
 * browser-sets.inc): the same, with its private window on Shift+P, reopen the closed window on
 * Shift+N, and quit on Ctrl+Q off a Mac.
 */
const KEPT = {
  apple: keys([
    "meta+t",
    "meta+n",
    "meta+w",
    "meta+q",
    "meta+shift+t",
    "meta+shift+n",
    "meta+shift+w",
    "meta+shift+p",
    "meta+shift+[",
    "meta+shift+]",
    "meta+alt+arrowleft",
    "meta+alt+arrowright",
    "ctrl+tab",
    "ctrl+shift+tab",
    "ctrl+pageup",
    "ctrl+pagedown",
  ]),
  other: keys([
    "ctrl+t",
    "ctrl+n",
    "ctrl+w",
    "ctrl+f4",
    "alt+f4",
    "ctrl+shift+t",
    "ctrl+shift+n",
    "ctrl+shift+w",
    "ctrl+shift+q",
    "ctrl+shift+p",
    "ctrl+q",
    "ctrl+tab",
    "ctrl+shift+tab",
    "ctrl+pageup",
    "ctrl+pagedown",
  ]),
};

/** Whether the browser keeps app chord `chord` for its tabs on this platform, so it never fires. */
export function browserKeeps(chord: string, apple: boolean): boolean {
  const app = canonical(chord, "app");
  return app !== null && (apple ? KEPT.apple : KEPT.other).has(chordKeys(app, apple));
}

/** What a key on a US layout types with Shift, as a terminal's chord names the key by. */
const SHIFTED: Readonly<Record<string, string>> = {
  "`": "~",
  "1": "!",
  "2": "@",
  "3": "#",
  "4": "$",
  "5": "%",
  "6": "^",
  "7": "&",
  "8": "*",
  "9": "(",
  "0": ")",
  "-": "_",
  "=": "+",
  "[": "{",
  "]": "}",
  "\\": "|",
  ";": ":",
  "'": '"',
  ",": "<",
  ".": ">",
  "/": "?",
};

/**
 * The terminal chord app chord `chord` takes on this platform, as a terminal's key map writes it
 * on a US layout: there, a key matched by where it sits is named by what it types, so Ctrl+Shift+;
 * is `ctrl+shift+:`. Null for a chord a key map doesn't take.
 */
export function terminalChordOf(chord: string, apple: boolean): string | null {
  const app = canonical(chord, "app");
  if (app === null) return null;
  const parts = chordKeys(app, apple).split("+");
  const key = parts.pop() ?? "";
  const typed = parts.includes("shift") && Object.hasOwn(SHIFTED, key) ? SHIFTED[key] : key;
  return canonical([...parts, typed].join("+"), "terminal");
}

/** keys.toml's app keys the browser keeps for its tabs on this platform: they never fire. */
export function keptByBrowser(served: readonly AppKey[], apple: boolean): KeysProblem[] {
  return served.flatMap(({ action, chords }) =>
    chords
      .filter((chord) => browserKeeps(chord, apple))
      .map((chord) => ({
        key: `app.${shownKey(action)}`,
        problem: `the browser keeps ${chord} for its tabs, so the page never sees it`,
      })),
  );
}

/**
 * keys.toml's terminal keys that an app key in `bindings` takes first, in the window's capture,
 * before xterm.js, so the terminal doesn't see them: never, for a key the app always answers, and
 * at times, for one bound only while there is something to act on. A typed key, such as `?`, is
 * never the app's in a terminal, so it takes none.
 */
export function shadowedByApp(
  terminal: KeysResponse["terminal"],
  bindings: readonly AppKey[],
  apple: boolean,
): KeysProblem[] {
  const taken = new Map<string, string>();
  for (const { action, chords } of bindings) {
    for (const chord of chords) {
      const pressed = terminalChordOf(chord, apple);
      if (pressed !== null && /(^|\+)(ctrl|alt|meta)\+/.test(pressed)) taken.set(pressed, action);
    }
  }
  return terminal.flatMap(({ chord, text }) => {
    const action = text === null ? undefined : taken.get(chord);
    if (action === undefined) return [];
    const row = APP_KEY_TABLE.find((r) => r.action === action);
    const label = row?.label ?? action;
    const problem =
      row?.boundWhile === undefined
        ? `the app's ${label} key takes it first, so the terminal never sees it`
        : `the app's ${label} key takes it first ${row.boundWhile}, so the terminal may not see it`;
    return [{ key: `terminal.${shownKey(chord)}`, problem }];
  });
}
