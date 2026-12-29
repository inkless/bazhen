import { NEEDS_BAZHEN, type Notice, link, noticePage, noticeSays, pageOf } from "./notice.ts";
import { asking, escaped } from "./own-page.ts";
import type { Name } from "./programs.ts";

/** Where Bazhen stands on this computer while its page can't be shown for want of one that answers. */
export type Stage =
  /** Nothing here, and nothing the app could put here. */
  | { readonly kind: "none" }
  /** Nothing here. `name` is what has the command's name already, `isLinked` whether it is wanted. */
  | { readonly kind: "nothing"; readonly name: Name; readonly isLinked: boolean }
  | { readonly kind: "setting-up" }
  /** It couldn't be put here, and `why`. */
  | {
      readonly kind: "not-set-up";
      readonly why: string;
      readonly name: Name;
      readonly isLinked: boolean;
    }
  /** `said` so far by the start, and `before` by the one that failed before it. */
  | { readonly kind: "starting"; readonly said: string; readonly before: string | null }
  | { readonly kind: "failed"; readonly why: string }
  /** It runs, and the person has to know something of it first. */
  | { readonly kind: "warned"; readonly warning: string }
  /** It is no longer there, or can't be reached, and the app can start one. */
  | { readonly kind: "gone" };

/** What a person can press on these pages. */
export type Press = "set-up" | "set-up-linked" | "start" | "open";

/** What the page of each stage offers. Main takes nothing else while it is shown. */
const OFFERS: Readonly<Record<Stage["kind"], readonly Press[]>> = {
  none: [],
  nothing: ["set-up", "set-up-linked"],
  "setting-up": [],
  "not-set-up": ["set-up", "set-up-linked"],
  starting: [],
  failed: ["start"],
  warned: ["open"],
  gone: ["start"],
};

/** The press that `what`, of a link, is on the page of `stage`; null where that page has no such. */
export const pressOn = ({ kind }: Stage, what: string): Press | null =>
  OFFERS[kind].find((press) => press === what) ?? null;

const SAYS: Readonly<Record<Stage["kind"], string>> = {
  none: noticeSays("absent"),
  nothing: "Bazhen isn't set up on this computer.",
  "setting-up": "Bazhen is being set up.",
  "not-set-up": "Bazhen couldn't be set up.",
  starting: "Bazhen is starting.",
  failed: "Bazhen didn't start.",
  warned: "Bazhen runs, but your login shell gave no answer.",
  gone: noticeSays("absent"),
};

/** What the menu says of each, where Bazhen's page would have had to do what was picked. */
export const stageSays = ({ kind }: Stage): string => SAYS[kind];

const STYLE = `
main { width: min(520px, 100vw - 48px); }
p + p { margin-top: 8px; }
code { font: 12px/1 ui-monospace, monospace; }
pre.said { box-sizing: border-box; width: auto; max-height: 40vh; margin: 12px 0; padding: 8px 10px;
  overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; font-size: 12px; }
.set-up { margin-top: 16px; }
label { font: var(--label); }
input { margin: 0 8px 0 0; vertical-align: -2px; accent-color: currentColor; }
.set-up p { margin: 4px 0 0; font: var(--caption); }
#where { margin-left: 21px; }
.looks { margin-top: 16px; font: var(--caption); }
#linked:checked ~ nav .bare, #linked:not(:checked) ~ nav .linked { display: none; }`;

/** What a program said, as it said it, which the keyboard can scroll. */
const said = (text: string) =>
  text.trim() === ""
    ? ""
    : `<pre class="said" tabindex="0" role="group" aria-label="What it said">${escaped(text.trim())}</pre>`;

const button = (press: Press, says: string, kinds: readonly string[]) =>
  `<a class="button ${kinds.join(" ")}" href="${asking(press)}">${says}</a>`;

/**
 * The button that sets Bazhen up, with the box for its command over it. The page has no script and
 * sends nothing, so there are two buttons of which the box shows one.
 */
function setUp(name: Name, isLinked: boolean, says: string, ...kinds: "primary"[]): string {
  if (name === "taken") {
    return `<div class="set-up"><p><code>~/.local/bin/bazhen</code> is there already and stays as it is.</p>
<nav>${button("set-up", says, kinds)}</nav></div>`;
  }
  return `<div class="set-up"><input type="checkbox" id="linked" aria-describedby="where"${isLinked ? " checked" : ""}><label for="linked">Also as <code>bazhen</code> in the terminal</label>
<p id="where">In <code>~/.local/bin</code>.</p>
<nav>${button("set-up", says, ["bare", ...kinds])}${button("set-up-linked", says, ["linked", ...kinds])}</nav></div>`;
}

function noticeOf(stage: Exclude<Stage, { kind: "none" }>): Notice {
  switch (stage.kind) {
    case "nothing":
      return {
        says: "Set up Bazhen",
        how: `<p>Bazhen goes in your own folder and needs no password.
It keeps running when this app is closed.</p>
${setUp(stage.name, stage.isLinked, "Set up", "primary")}
<p class="looks">Looks for updates once a day. Settings turns it off.</p>`,
      };
    case "setting-up":
      return { says: "Setting up Bazhen…", how: "" };
    case "not-set-up":
      return {
        says: stageSays(stage),
        how: `${said(stage.why)}\n${setUp(stage.name, stage.isLinked, "Try again")}`,
      };
    case "starting":
      return {
        says: "Starting Bazhen…",
        how:
          stage.before === null
            ? `<p>Your login shell is asked for its settings first, which may take 10 seconds.</p>
${said(stage.said)}`
            : `${said(stage.before)}\n<p>Trying once more…</p>\n${said(stage.said)}`,
      };
    case "failed":
      return { says: stageSays(stage), how: `${said(stage.why)}\n${link("start", "Try again")}` };
    case "warned":
      return {
        says: stageSays(stage),
        how: `${said(stage.warning)}
<p>After you stop it, start it again with the button in this window.</p>
${link("open", "Open Bazhen", "primary")}`,
      };
    case "gone":
    default:
      return {
        says: stageSays(stage),
        how: `<p>This window opens it once it runs.</p>\n${link("start", "Start Bazhen", "primary")}`,
      };
  }
}

/**
 * The address of the app's own page for `stage`. `isAwaited` where the person waits for Bazhen's
 * page, to add or edit a computer there.
 */
export function stagePage(stage: Stage, isAwaited = false): string {
  if (stage.kind === "none") return noticePage("absent", isAwaited);
  const { says, how } = noticeOf(stage);
  // The last stands where the notice of today does, which says the same.
  const style = stage.kind === "gone" ? "" : STYLE;
  return pageOf({ says, how: isAwaited ? `${how}\n${NEEDS_BAZHEN}` : how }, style);
}
