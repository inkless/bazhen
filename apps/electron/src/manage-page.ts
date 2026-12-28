import { FIELDS } from "./add-form.ts";
import { asking, escaped, ownPage } from "./own-page.ts";

/** Another computer the person added, as the page to manage them shows it. */
export interface Managed {
  /** What main knows it by. */
  readonly id: string;
  readonly name: string;
  /** What the person types after ssh to get there. */
  readonly destination: string;
  /** It can't be reached now. */
  readonly isAway: boolean;
}

type Way = "up" | "down";

/** Lucide's chevrons, as the web client draws them (`design/icons/`). */
const CHEVRONS = { up: "m18 15-6-6-6 6", down: "m6 9 6 6 6-6" };

const mover = (way: Way, { id, name }: Managed, at: number, count: number) =>
  `<button id="${way}-${escaped(id)}" class="button icon" formaction="${asking(way)}" name="whom" value="${escaped(id)}" title="Move ${way}" aria-label="Move ${escaped(name)} ${way}, place ${at + 1} of ${count}"${
    at === (way === "up" ? 0 : count - 1) ? " disabled" : ""
  }><svg viewBox="0 0 24 24" aria-hidden="true"><path d="${CHEVRONS[way]}"/></svg></button>`;

const asks = (what: string, { id }: Managed, called: string, says: string) =>
  `<button id="${what}-${escaped(id)}" class="button" formaction="${asking(what)}" name="whom" value="${escaped(id)}" aria-label="${escaped(called)}">${says}</button>`;

const row = (one: Managed, at: number, { length }: readonly Managed[]) =>
  `<li><div><h2>${escaped(one.name)}</h2><p>ssh ${escaped(one.destination)}</p>${
    one.isAway ? '<p class="problem">Can\'t be reached now</p>' : ""
  }</div><div class="ways">${mover("up", one, at, length)}${mover("down", one, at, length)}${asks("edit", one, `Edit ${one.name}`, "Edit")}${asks("remove", one, `Remove, ${one.name}`, "Remove…")}</div></li>`;

/**
 * What the page holds: the computer the person sits at, called `name`, which is its own name where
 * `isNamed`, and `computers`, in the strip's order. Each button of its form names what is asked, and
 * of which computer.
 */
export function listBody(
  { name, isNamed }: { readonly name: string; readonly isNamed: boolean },
  computers: readonly Managed[],
): string {
  return `<main><h1 id="top" tabindex="-1">Manage computers</h1>
<p>${computers.length === 0 ? "You have added no other computer yet." : "In the order of the strip."}</p>
<form action="${asking("done")}"><ol>
<li><div><h2>${escaped(name)}</h2><p>This computer. ${
    isNamed
      ? "Its name is set in its config.toml."
      : "This is its host name, as its config.toml gives it none."
  }</p></div></li>
${computers.map(row).join("\n")}</ol>
<div class="end"><button id="add" class="button" formaction="${asking("add")}">Add a computer</button><button id="done" class="button main">Done</button></div>
</form></main>`;
}

/** What gets the focus once the computer `id` was moved `way`, to the place `to` of `count`. */
export function focusAfter(way: Way, id: string, to: number, count: number): string {
  if (to === 0) return `down-${id}`;
  if (to === count - 1) return `up-${id}`;
  return `${way}-${id}`;
}

const STYLE = `${FIELDS}
body { background: var(--ground); color: var(--text); }
main { box-sizing: border-box; width: min(600px, 100vw); margin: 0 auto; padding: 48px 24px; }
.narrow { width: min(428px, 100vw); }
.narrow h1 { margin-bottom: 12px; overflow-wrap: anywhere; }
h1 { margin-bottom: 4px; }
h1:focus { outline: none; }
h2 { margin: 0; font: var(--label); overflow-wrap: anywhere; }
p { margin: 0; overflow-wrap: anywhere; }
p:not(.problem) { color: color-mix(in oklab, var(--text), var(--ground) 32%); }
ol { margin: 20px 0; padding: 0; border-bottom: 1px solid var(--line); list-style: none; }
li { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 12px 0;
  border-top: 1px solid var(--line); }
li > div:first-child { flex: 1 1 200px; min-width: 0; }
.ways, .end { display: flex; gap: 8px; }
.end { justify-content: space-between; }
.icon { width: 36px; padding: 0; justify-content: center; border-color: transparent; }
svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 2;
  stroke-linecap: round; stroke-linejoin: round; }`;

/** The page to manage the computers. What it holds is put in it after, as it changes. */
export const managePage = (): string =>
  ownPage("", STYLE, { title: "Manage computers", hasForm: true });
