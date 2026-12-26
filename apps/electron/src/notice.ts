import { LOOK } from "./look.ts";

/** Why Bazhen's page isn't shown. */
export type Says = "absent" | "older" | "stopped" | "stopping";

interface Notice {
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
    says: "Bazhen on this computer is too old for this window.",
    how: `<p>Update it, then restart it with</p>
${commands("bazhen stop", "bazhen start")}
<p>This window opens it once it runs.</p>`,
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

const PREFIX = "data:text/html;charset=utf-8,";

const colour = (name: keyof typeof LOOK.light) =>
  `light-dark(${LOOK.light[name]}, ${LOOK.dark[name]})`;

const STYLE = `
:root { color-scheme: light dark; font: 14px/1.5 system-ui, sans-serif; }
body { margin: 0; min-height: 100vh; display: grid; place-items: center;
  background: ${colour("bg")}; color: ${colour("text")}; }
main { width: min(360px, 100vw - 48px); }
h1 { margin: 0 0 16px; font-size: 18px; font-weight: 600; line-height: 1.35; text-wrap: balance; }
p { margin: 0; color: ${colour("muted")}; }
pre { width: fit-content; margin: 8px 0 16px; padding: 4px 10px; border-radius: 6px;
  background: color-mix(in srgb, currentColor 8%, transparent);
  font: 13px/1.5 ui-monospace, monospace; }`;

/** The address of the app's own page for `what`. It holds no script, no link and no form. */
export function noticePage(what: Says): string {
  const { says, how } = NOTICES[what];
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action 'none'">
<title>Bazhen</title>
<style>${STYLE}</style>
</head>
<body>
<main>
<h1>${says}</h1>
${how}
</main>
</body>
</html>`;
  return PREFIX + encodeURIComponent(html);
}

/**
 * Whether `url` is a notice of ours: main alone opens a data: address in the window, as Chromium
 * lets no page go to one.
 */
export const isNotice = (url: string): boolean => url.startsWith(PREFIX);
