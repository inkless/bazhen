import { LOOK } from "./look.ts";
import { fontRule } from "./own-font.ts";

/**
 * The app's own pages: the strip, the form and the notices. They hold no script and get none of the
 * app's own: what a person presses there is a link of the app's scheme, which main alone follows.
 */

/** The scheme of what the app is asked for by a link. No system knows it: main never lets one go. */
const ASKS = "bazhen-app:";
const PREFIX = "data:text/html;charset=utf-8,";

/** The address of a link that asks the app to do `what`, about `whom` where it is about one. */
export const asking = (what: string, whom?: string): string =>
  whom === undefined ? `${ASKS}${what}` : `${ASKS}${what}?whom=${encodeURIComponent(whom)}`;

/** What a link asks the app for; null for any other address. */
export interface Asked {
  readonly what: string;
  /** What came with it, as a form's fields. */
  readonly fields: URLSearchParams;
}

export function askedBy(url: string): Asked | null {
  if (!url.startsWith(ASKS)) return null;
  const to = URL.parse(url);
  return to === null ? null : { what: to.pathname, fields: to.searchParams };
}

/** `text`, which may come from another computer, as a page may hold it. */
export const escaped = (text: string): string =>
  text.replaceAll(/[&<>"']/g, (character) => `&#${String(character.codePointAt(0))};`);

const colour = (name: keyof typeof LOOK.light) =>
  `light-dark(${LOOK.light[name]}, ${LOOK.dark[name]})`;

/** The web client's type roles these pages use (`design/tokens/`), and its controls, by its sizes. */
const STYLE = `
:root { color-scheme: light dark; --sans: Geist, system-ui, sans-serif;
  --heading: 750 18px/24px var(--sans); --label: 650 13px/18px var(--sans);
  --body-sm: 400 13px/18px var(--sans); --field: 400 14px/20px var(--sans);
  --label-sm: 650 12px/16px var(--sans); --caption: 400 12px/16px var(--sans);
  font: var(--body-sm); }
body { margin: 0; min-height: 100vh; background: ${colour("bg")}; color: ${colour("text")}; }
h1 { margin: 0 0 16px; font: var(--heading); letter-spacing: -0.18px; }
p { margin: 0; color: ${colour("muted")}; }
.button { display: inline-flex; align-items: center; box-sizing: border-box; min-height: 36px;
  padding: 0 12px; border: 1px solid var(--line, color-mix(in srgb, currentColor 16%, transparent));
  border-radius: 8px; background: none; color: inherit; font: var(--label); text-decoration: none; }
.button:hover { background: color-mix(in srgb, currentColor 8%, transparent); }
.main { border-color: var(--text); background: var(--text); color: var(--ground); }
.main:hover { background: color-mix(in oklab, var(--text), var(--ground) 16%); }
button:disabled { opacity: .5; }
.problem { color: light-dark(oklch(0.534 0.181 32.8), oklch(0.719 0.177 35)); }
:focus-visible { outline: 1.5px solid light-dark(oklch(0.6 0.01 118), oklch(0.56 0.012 250));
  outline-offset: 1px; }`;

let font: string | null = null;

/** The address of a page of the app's own, of `body` and the `style` it adds, which may send a form to the app. */
export function ownPage(
  body: string,
  style: string,
  { title = "Bazhen", hasForm = false }: { title?: string; hasForm?: boolean } = {},
): string {
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; font-src data:; form-action ${hasForm ? ASKS : "'none'"}">
<title>${title}</title>
<style>${(font ??= fontRule())}${STYLE}${style}</style>
</head>
<body>${body}</body>
</html>`;
  return PREFIX + encodeURIComponent(html);
}

/**
 * Whether `url` is a page of the app's own: main alone opens a data: address, as Chromium lets no
 * page go to one.
 */
export const isOwn = (url: string): boolean => url.startsWith(PREFIX);
