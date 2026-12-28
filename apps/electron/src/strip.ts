import { LOOK } from "./look.ts";
import { looksOf } from "./names.ts";
import { asking, escaped, ownPage } from "./own-page.ts";

/** How wide the strip is. */
export const STRIP_WIDTH = 66;

/** A computer in the strip. */
export interface Tile {
  /** What main knows it by. */
  readonly id: string;
  readonly name: string;
  /** What the person types after ssh to get there; null for the computer they sit at. */
  readonly destination: string | null;
  readonly isShown: boolean;
  /** It can't be reached now. */
  readonly isAway: boolean;
  /** How many things need the person there. */
  readonly count: number;
  /** The key that goes to it, where it has one. */
  readonly key: string | null;
}

/** What stands for a computer called `name`: its first letter, or the whole of a name as short as PC. */
export function letterOf(name: string): string {
  const letters = Array.from(name.trim());
  return letters.length <= 2 ? letters.join("") : (letters[0] ?? "").toUpperCase();
}

/** What a tile says of `count` things, at a glance and in full. */
const counted = (count: number) => (count > 99 ? "99+" : String(count));
const needs = (count: number) => (count === 1 ? "1 needs you" : `${count} need you`);

/** `hasTwin` where another computer's name looks like this one's, so more than that tells it apart. */
const tile = (
  { id, name, destination, isShown, isAway, count, key }: Tile,
  hasTwin: boolean,
): string => {
  const place = destination === null ? "this computer" : `ssh ${destination}`;
  const title = `${name} (${place})${isAway ? ": can't be reached" : ""}${
    count > 0 ? `, ${needs(count)}` : ""
  }${key === null ? "" : `. ${key}`}`;
  return `<a id="${escaped(id)}" href="${escaped(asking("show", id))}" title="${escaped(title)}"${
    isShown ? ' aria-current="page"' : ""
  }${isAway ? ' class="away"' : ""} draggable="false"><b>${escaped(letterOf(name))}</b><span>${escaped(name)}</span>${
    hasTwin ? `<small>${escaped(destination ?? "here")}</small>` : ""
  }${count > 0 ? `<i aria-label="${needs(count)}">${counted(count)}</i>` : ""}</a>`;
};

/** What the strip holds: a link for each computer, and one to add another. */
export function stripBody(tiles: readonly Tile[]): string {
  const looks = tiles.map(({ name }) => looksOf(name));
  const all = tiles.map((one, at) =>
    tile(
      one,
      looks.some((look, other) => other !== at && look === looks[at]),
    ),
  );
  return `<nav aria-label="Computers">${all.join("")}<a id="add" class="add" href="${asking(
    "add",
  )}" title="Add a computer" aria-label="Add a computer"><b>+</b></a></nav>`;
}

/** Whether a page on `ground`, a colour as #rrggbb, is a light or a dark one. */
export function schemeOf(ground: string): keyof typeof LOOK {
  const [red = 0, green = 0, blue = 0] = [1, 3, 5].map((at) =>
    Number.parseInt(ground.slice(at, at + 2), 16),
  );
  return 0.299 * red + 0.587 * green + 0.114 * blue > 140 ? "light" : "dark";
}

/** The rules that have the strip and the form go with the page's `ground`, a colour as #rrggbb. */
export function onGround(ground: string): string {
  const scheme = schemeOf(ground);
  return `:root { color-scheme: ${scheme}; --ground: ${ground}; --text: ${LOOK[scheme].text};
  --sunk: color-mix(in oklab, ${ground}, ${scheme === "light" ? "#000 7%" : "#fff 8%"});
  --raised: color-mix(in oklab, ${ground}, #fff ${scheme === "light" ? 60 : 14}%);
  --line: color-mix(in oklab, ${ground}, ${LOOK[scheme].text} 14%);
  --shown: color-mix(in oklab, ${ground}, ${LOOK[scheme].text} 20%);
  --attention: ${LOOK[scheme].attention}; --on-attention: ${LOOK[scheme].onAttention}; }`;
}

const STYLE = `
body { background: var(--sunk); color: var(--text); overflow: hidden auto; scrollbar-width: none;
  border-right: 1px solid var(--line); box-sizing: border-box; user-select: none; }
nav { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 10px 0; }
a { position: relative; box-sizing: border-box; width: 54px; padding: 5px 2px; border-radius: 9px; color: inherit;
  font: var(--caption); text-align: center; text-decoration: none; }
a:hover { background: color-mix(in srgb, var(--shown) 45%, transparent); }
a[aria-current] { background: var(--shown); font: var(--label-sm); }
b { display: grid; place-items: center; box-sizing: border-box; width: 32px; height: 32px;
  margin: 0 auto 3px; border: 1px solid var(--line); border-radius: 8px;
  background: var(--raised); font: var(--label); }
small { font: var(--caption); opacity: .75; }
i { position: absolute; top: -3px; right: 2px; box-sizing: border-box; min-width: 18px; padding: 0 4px;
  border-radius: 999px; background: var(--attention); color: var(--on-attention);
  font: var(--caption); font-variant-numeric: tabular-nums; }
span, small { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden;
  overflow-wrap: anywhere; }
.away:not([aria-current]) { opacity: .5; }
.away b { border-style: dashed; }
.add b { border-style: dashed; background: none; font: 400 16px/1 var(--sans); margin-bottom: 0; }`;

/** The strip's page. What it holds is put in it after, as it changes. */
export const stripPage = (): string => ownPage("", STYLE, { title: "Computers" });
