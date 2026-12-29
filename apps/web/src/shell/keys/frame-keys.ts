import type { AppKey } from "@bazhen/protocol/web";
import { canonical, chordKeys } from "@bazhen/web-ui/keys.ts";
import type { AppKeyHandlers } from "./listen.ts";
import { PRESS_CODES } from "./match.ts";

/**
 * What the desktop app asks the page by, as `apps/electron/src/frame-keys.ts` has it: which presses
 * it would take now. A key pressed in a notebook's HTML page goes to that page's frame, which is
 * closed to the app, so the desktop app gives those presses to the page in the frame's place. A
 * press is its modifiers and where its key sits, as `ctrl+shift+BracketLeft`, or the key's name in
 * small letters where that is no place, as `meta+arrowup`.
 */
export const ASKED_EVENT = "bazhen-presses";

/** The presses with Ctrl, Alt or Meta that do something now. */
export function pressesOf(
  handlers: AppKeyHandlers,
  bindings: readonly AppKey[],
  apple: boolean,
): readonly string[] {
  return bindings
    .filter(({ action }) => handlers.handler(action) !== undefined)
    .flatMap(({ chords }) =>
      chords.flatMap((chord) => {
        const taken = canonical(chord, "app");
        if (taken === null) return [];
        const parts = chordKeys(taken, apple).split("+");
        const key = parts.pop() ?? "";
        if (!parts.some((held) => held !== "shift")) return [];
        return [...parts, Object.hasOwn(PRESS_CODES, key) ? PRESS_CODES[key] : key].join("+");
      }),
    );
}

/** Adds `presses` to what the page answers the desktop app, until the returned stop. */
export function answerAsked(page: EventTarget, presses: () => readonly string[]): () => void {
  const answer = (event: Event) => {
    if (!(event instanceof CustomEvent) || !Array.isArray(event.detail)) return;
    const asked: unknown[] = event.detail;
    asked.push(...presses());
  };
  page.addEventListener(ASKED_EVENT, answer);
  return () => page.removeEventListener(ASKED_EVENT, answer);
}
