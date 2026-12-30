import { NEEDS_BAZHEN, type Notice, link, noticePage, noticeSays, pageOf } from "./notice.ts";
import { asking, escaped } from "./own-page.ts";

/** How it is with the name of Bazhen's command, `~/.local/bin/bazhen`. */
export type Command =
  /** It is the app's to give. `isOnPath` whether the person's terminals look there, if that is known. */
  | { readonly is: "ours"; readonly isOnPath: boolean | null }
  /** Something else has it: a link that leads to `leads`, or none. */
  | { readonly is: "taken"; readonly leads: string | null };

/** An install of the app's own that a file is missing of, or was changed in. */
export interface Damage {
  readonly version: string;
  /** Whether the app brings an older one, which may not open what this one kept. */
  readonly isNewer: boolean;
}

/** Where Bazhen stands on this computer while its page can't be shown for want of one that answers. */
export type Stage =
  /** Nothing here, and nothing the app could put here. */
  | { readonly kind: "none" }
  /** The login shell is asked for a Bazhen that somebody else put here. */
  | { readonly kind: "looking" }
  /** None found here: `isSilent` where the login shell didn't say, `isLinked` whether the command is wanted. */
  | {
      readonly kind: "nothing";
      readonly command: Command;
      readonly isLinked: boolean;
      readonly isSilent: boolean;
    }
  | { readonly kind: "setting-up" }
  /** It couldn't be put here, and `why`. */
  | {
      readonly kind: "not-set-up";
      readonly why: string;
      readonly command: Command;
      readonly isLinked: boolean;
    }
  /** `said` so far by the start, and `before` by the one that failed before it. */
  | { readonly kind: "starting"; readonly said: string; readonly before: string | null }
  /** `found` is the `bazhen` that failed, where it isn't the app's own. */
  | { readonly kind: "failed"; readonly why: string; readonly found: string | null }
  /** The app's own install is damaged, and `why` its start says that it failed, where one was tried. */
  | { readonly kind: "damaged"; readonly why: string }
  /** The same where the app brings an older one than that `version`. */
  | { readonly kind: "damaged-newer"; readonly why: string; readonly version: string }
  /** It runs, and the person has to know something of it first. */
  | { readonly kind: "warned"; readonly warning: string }
  /** It is no longer there, or can't be reached, and the app can start one. */
  | { readonly kind: "gone" };

/** What a person can press on these pages. */
export type Press = "set-up" | "set-up-linked" | "start" | "open";

/** What the page of each stage offers. Main takes nothing else while it is shown. */
const OFFERS: Readonly<Record<Stage["kind"], readonly Press[]>> = {
  none: [],
  looking: [],
  nothing: ["set-up", "set-up-linked"],
  "setting-up": [],
  "not-set-up": ["set-up", "set-up-linked"],
  starting: [],
  failed: ["start"],
  damaged: ["set-up"],
  "damaged-newer": [],
  warned: ["open"],
  gone: ["start"],
};

/** The press that `what`, of a link, is on the page of `stage`; null where that page has no such. */
export const pressOn = ({ kind }: Stage, what: string): Press | null =>
  OFFERS[kind].find((press) => press === what) ?? null;

const DAMAGED = "Bazhen on this computer is damaged.";
const SAYS: Readonly<Record<Stage["kind"], string>> = {
  none: noticeSays("absent"),
  looking: "Bazhen is looked for on this computer.",
  nothing: "Bazhen isn't set up on this computer.",
  "setting-up": "Bazhen is being set up.",
  "not-set-up": "Bazhen couldn't be set up.",
  starting: "Bazhen is starting.",
  failed: "Bazhen didn't start.",
  damaged: DAMAGED,
  "damaged-newer": DAMAGED,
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

/** Where a release's files are, by its version. */
const RELEASES = "https://github.com/inkless/bazhen/releases/tag/v";

/** What a program said, as it said it, which the keyboard can scroll. */
const said = (text: string) =>
  text.trim() === ""
    ? ""
    : `<pre class="said" tabindex="0" role="group" aria-label="What it said">${escaped(text.trim())}</pre>`;

const button = (press: Press, says: string, kinds: readonly string[]) =>
  `<a class="button ${kinds.join(" ")}" href="${asking(press)}">${says}</a>`;

/** A new `~/.local/bin` is on some systems' PATH by itself from the next sign-in on. */
const OFF_PATH = ` Your terminals may not look there yet.
If they don't find <code>bazhen</code>, add that folder to your PATH.`;

/**
 * The button that sets Bazhen up, with the box for its command over it. The page has no script and
 * sends nothing, so there are two buttons of which the box shows one.
 */
function setUp(command: Command, isLinked: boolean, says: string, ...kinds: "primary"[]): string {
  if (command.is === "taken") {
    const { leads } = command;
    const what = leads === null ? "there already" : `a link to <code>${escaped(leads)}</code>`;
    return `<div class="set-up"><p><code>~/.local/bin/bazhen</code> is ${what} and stays as it is.</p>
<nav>${button("set-up", says, kinds)}</nav></div>`;
  }
  return `<div class="set-up"><input type="checkbox" id="linked" aria-describedby="where"${isLinked ? " checked" : ""}><label for="linked">Also as <code>bazhen</code> in the terminal</label>
<p id="where">In <code>~/.local/bin</code>.${command.isOnPath === false ? OFF_PATH : ""}</p>
<nav>${button("set-up", says, ["bare", ...kinds])}${button("set-up-linked", says, ["linked", ...kinds])}</nav></div>`;
}

const SILENT = `<p>Your login shell gave no answer, so there may be a Bazhen this app can't see.</p>
`;

function noticeOf(stage: Exclude<Stage, { kind: "none" }>): Notice {
  switch (stage.kind) {
    case "looking":
      return {
        says: "Looking for Bazhen…",
        how: "<p>Your login shell is asked where it is, which may take 10 seconds.</p>",
      };
    case "nothing":
      return {
        says: "Set up Bazhen",
        how: `<p>Bazhen goes in your own folder and needs no password.
It keeps running when this app is closed.</p>
${stage.isSilent ? SILENT : ""}${setUp(stage.command, stage.isLinked, "Set up", "primary")}
<p class="looks">Looks for updates once a day. Settings turns it off.</p>`,
      };
    case "setting-up":
      return { says: "Setting up Bazhen…", how: "" };
    case "not-set-up":
      return {
        says: stageSays(stage),
        how: `${said(stage.why)}\n${setUp(stage.command, stage.isLinked, "Try again")}`,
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
      return {
        says: stageSays(stage),
        how: `${said(stage.why)}
${stage.found === null ? "" : `<p>The app tried to start <code>${escaped(stage.found)}</code>.</p>\n`}${link("start", "Try again")}`,
      };
    case "damaged":
      return {
        says: stageSays(stage),
        how: `<p>One of its files is missing or was changed. This app can put it right.
Your projects, tasks and settings stay as they are.</p>
${said(stage.why)}<nav>${button("set-up", "Set up again", ["primary"])}</nav>`,
      };
    case "damaged-newer": {
      const version = escaped(stage.version);
      return {
        says: stageSays(stage),
        how: `<p>One of its files is missing or was changed. This app is older than ${version}, so it can't
put it right. Version ${version} of the app can.</p>
${said(stage.why)}<nav><a class="button primary" href="${RELEASES}${version}">Get ${version}</a></nav>`,
      };
    }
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
