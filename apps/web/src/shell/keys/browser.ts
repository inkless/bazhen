import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";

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
 *
 * Off a Mac, Firefox's private window, Ctrl+Shift+P, isn't here: Chrome prints on it, and gives it to
 * the page first, so it is an action's default, whose caveat in the table says what Firefox does.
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
