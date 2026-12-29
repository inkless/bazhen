import { asking, escaped, isOwn, ownPage } from "./own-page.ts";

/** Why Bazhen's page isn't shown. */
export type Says = "absent" | "older" | "newer" | "stopped" | "stopping";

export interface Notice {
  readonly says: string;
  /** What to do, a command each on a line of its own. */
  readonly how: string;
}

const commands = (...lines: string[]) => `<pre>${lines.join("\n")}</pre>`;

const NOTICES: Readonly<Record<Says, Notice>> = {
  absent: {
    says: "Bazhen isn't running on this computer.",
    how: `<p>Start it in a terminal with</p>
${commands("bazhen start")}
<p>This window opens it once it runs.</p>`,
  },
  older: {
    says: "Bazhen on this computer is older than this app.",
    how: `<p>Update it, then restart it with</p>
${commands("bazhen stop", "bazhen start")}
<p>This window opens it once it runs.</p>`,
  },
  newer: {
    says: "This app is older than Bazhen on this computer.",
    how: "<p>Update the app.</p>",
  },
  stopped: {
    says: "Bazhen's page stopped working.",
    how: "<p>This window opens it again.</p>",
  },
  stopping: {
    says: "Bazhen's page keeps stopping.",
    how: "<p>Quit this window's app and start it again to try once more.</p>",
  },
};

/** What the notice for `what` says first. */
export const noticeSays = (what: Says): string => NOTICES[what].says;

const STYLE = `
body { display: grid; place-items: center; }
main { width: min(360px, 100vw - 48px); }
h1 { text-wrap: balance; overflow-wrap: anywhere; }
p { overflow-wrap: anywhere; }
pre { width: fit-content; margin: 8px 0 16px; padding: 4px 10px; border-radius: 6px;
  background: color-mix(in srgb, currentColor 8%, transparent);
  font: 13px/1.5 ui-monospace, monospace; }
nav { margin-top: 16px; }`;

/** The address of a page of the app's own that says `notice`, drawn as all are, with `style` over it. */
export const pageOf = ({ says, how }: Notice, style = ""): string =>
  ownPage(`<main>\n<h1>${says}</h1>\n${how}\n</main>`, STYLE + style);

/** What the person who asked to add or edit a computer finds in the notice in that dialog's place. */
export const NEEDS_BAZHEN = "<p>Computers are added and edited in its Settings.</p>";

/**
 * The address of the app's own page for `what`, which holds no script. `isAwaited` where the person
 * waits for Bazhen's page, to add or edit a computer there.
 */
export function noticePage(what: Says, isAwaited = false): string {
  const { says, how } = NOTICES[what];
  return pageOf({ says, how: isAwaited ? `${how}\n${NEEDS_BAZHEN}` : how });
}

/** Why the page of another computer isn't shown. */
export type OtherSays =
  | { readonly kind: "connecting" }
  /** `why` is told in part by the other computer. */
  | { readonly kind: "away"; readonly why: string }
  | { readonly kind: "stopped"; readonly why: string; readonly isRemoved: boolean }
  | { readonly kind: "page"; readonly what: "stopped" | "stopping" };

/** A button that asks the app to do `to`, filled where it is its page's `primary` one. */
export const link = (to: string, says: string, kind: "" | "primary" = ""): string =>
  `<nav><a class="button ${kind}" href="${asking(to)}">${says}</a></nav>`;

/** The address of the app's own page for the computer called `name`. */
export function otherNoticePage(name: string, what: OtherSays): string {
  const called = escaped(name);
  if (what.kind === "page") return pageOf(NOTICES[what.what]);
  if (what.kind === "connecting") return pageOf({ says: `Connecting to ${called}…`, how: "" });
  const why = `<p>${escaped(what.why)}</p>`;
  if (what.kind === "away") {
    return pageOf({
      says: `${called} can't be reached.`,
      how: `${why}\n<p>It is tried again by itself.</p>\n${link("again", "Try now")}`,
    });
  }
  return what.isRemoved
    ? pageOf({
        says: `This app was removed on ${called}.`,
        how: `${why}\n${link("renew", "Add it again")}`,
      })
    : pageOf({ says: `${called} can't be opened.`, how: `${why}\n${link("again", "Try again")}` });
}

/** Whether `url` is a notice of ours. */
export const isNotice = isOwn;
