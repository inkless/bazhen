import type { Input, Rectangle } from "electron";
import { LOOK } from "./look.ts";
import { asking, ownPage } from "./own-page.ts";
import { onGround } from "./strip.ts";

/** How the bar that finds words in a page looks, where it stands, and what its keys do. */

/** What a press in the bar, or on one of its buttons, asks for. */
export type BarAsk = "next" | "previous" | "close";

/** How high its view is, with room for its shadow; the page leaves as much where it needs a line. */
const HEIGHT = 56;
const HEX = /^#[0-9a-f]{6}$/i;

/** An icon of `design/icons`, by what is drawn in it. */
const icon = (drawn: string) =>
  `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${drawn}</svg>`;

/** Reached by the pointer alone, as each has a key in the field, which keeps the keyboard. */
const button = (ask: BarAsk, label: string, drawn: string) =>
  `<a href="${asking(ask)}" role="button" tabindex="-1" draggable="false" aria-label="${label}" title="${label}">${icon(drawn)}</a>`;

const BODY = `<div class="bar" role="search">
<label>${icon('<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>')}
<input id="words" aria-label="Find in this page" placeholder="Find in this page" autocomplete="off"></label>
<output id="count" for="words"></output>
${button("previous", "Previous match (Shift+Enter)", '<path d="m18 15-6-6-6 6"/>')}
${button("next", "Next match (Enter)", '<path d="m6 9 6 6 6-6"/>')}
${button("close", "Close (Esc)", '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>')}
</div>`;

const STYLE = `
body { background: none; color: var(--text); overflow: hidden; user-select: none; }
.bar { display: flex; align-items: center; gap: 2px; box-sizing: border-box; height: 40px; margin: 8px;
  padding: 5px; border: 1px solid var(--line); border-radius: 8px; background: var(--ground);
  box-shadow: 0 1px 6px rgb(0 0 0 / .18); }
label { flex: 1; display: flex; align-items: center; gap: 6px; box-sizing: border-box; min-width: 0;
  height: 28px; padding: 0 8px; border: 1px solid var(--line); border-radius: 4px; }
label:focus-within { border-color: color-mix(in oklab, var(--ground), var(--text) 45%); }
svg { flex: none; opacity: .75; }
input { flex: 1; min-width: 0; padding: 0; border: 0; background: none; color: inherit;
  font: var(--body-sm); }
/* The frame around it says that it has the focus. */
input:focus-visible { outline: none; }
input::placeholder { color: inherit; opacity: .65; }
output { min-width: 58px; padding: 0 6px; box-sizing: border-box; text-align: right; white-space: nowrap;
  opacity: .75; font-variant-numeric: tabular-nums; }
a { display: grid; place-items: center; width: 28px; height: 28px; border-radius: 4px; color: inherit;
  outline: 0; }
a:hover { background: color-mix(in srgb, currentColor 8%, transparent); }
.bar:not(:has(output[data-found])) a:not([href$="close"]) { opacity: .4; }`;

/** The bar's page. It has no script, as no page of the app's own: main asks it what is typed. */
export const barPage = (): string => ownPage(BODY, STYLE, "Find in this page");

/**
 * The rules that have the bar go with its page: with `colour`, its ground as it says, and with its
 * zoom. By a rule, as Chromium's own zoom would be the strip's too.
 */
export function barRules(colour: string | null, scheme: keyof typeof LOOK, zoom: number): string {
  const ground = colour !== null && HEX.test(colour) ? colour : LOOK[scheme].bg;
  return `${onGround(ground)} body { zoom: ${zoom}; }`;
}

/** Puts `count` in the bar. */
export const counts = (count: string): string => `{
  const says = document.getElementById("count");
  says.textContent = ${JSON.stringify(count)};
  says.toggleAttribute("data-found", ${/^\d/.test(count)});
}`;

/** Gives the field the keyboard, with what is in it selected where the bar is asked for anew. */
export const focuses = (isAsked: boolean): string => `{
  const words = document.getElementById("words");
  words.focus();
  if (${isAsked}) words.select();
}`;

/** Answers what is in the field once that isn't `known` any more. */
export const typedAfter = (known: string): string => `new Promise((resolve) => {
  const words = document.getElementById("words");
  if (words.value !== ${JSON.stringify(known)}) resolve(words.value);
  else words.addEventListener("input", () => resolve(words.value), { once: true });
})`;

type Press = Pick<Input, "key" | "shift" | "control" | "alt" | "meta" | "isComposing">;

/** Whether `press` goes to an end of what is in the field, as ⌘ with an arrow does on a Mac. */
export const isFields = ({ key, control, alt, meta }: Press): boolean =>
  meta && !control && !alt && key.startsWith("Arrow");

/** What `press` in the bar asks for; null for one that is the field's, or the page's. */
export function askedByKey({ key, shift, control, alt, meta, isComposing }: Press): BarAsk | null {
  // While a word is put together from several presses, they are the input method's.
  if (control || alt || meta || isComposing) return null;
  if (key === "Enter") return shift ? "previous" : "next";
  return key === "Escape" ? "close" : null;
}

/** What a link in the bar asks for; null for any other. */
export const askedByLink = (what: string): BarAsk | null =>
  what === "next" || what === "previous" || what === "close" ? what : null;

const within = (value: number, most: number) => Math.round(Math.min(Math.max(value, 0), most));

/**
 * Where the bar goes in a `view` of that size: where its page says, in px of its own, which `zoom`
 * makes larger. The page may be another computer's, so it has no say beyond its own view. Null for
 * what is no place.
 */
export function placeIn(
  said: object,
  view: Pick<Rectangle, "width" | "height">,
  zoom: number,
): Rectangle | null {
  const [x, y, width] = ["x", "y", "width"].map((side): unknown => Reflect.get(said, side));
  const isPlace = [x, y, width].every((side) => Number.isFinite(side));
  if (!isPlace) return null;
  const size = {
    width: within(Number(width) * zoom, view.width),
    height: within(HEIGHT * zoom, view.height),
  };
  return {
    ...size,
    x: within(Number(x) * zoom, view.width - size.width),
    y: within(Number(y) * zoom, view.height - size.height),
  };
}
