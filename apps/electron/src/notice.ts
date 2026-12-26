import { LOOK } from "./look.ts";

/** What the notice says, and the address it offers to try. */
export interface Notice {
  readonly says: string;
  readonly address: string;
  /** Why the address typed before wasn't taken. */
  readonly refused?: string;
}

// The form's address: main reads what is sent there and stops the navigation, and no computer can
// have a name under .invalid, so nothing else could ever be sent it.
const SENT_TO = "http://notice.invalid";
const PREFIX = "data:text/html;charset=utf-8,";

const ESCAPES: Readonly<Record<string, string>> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};
const escaped = (text: string) => text.replace(/[&<>"']/g, (char) => ESCAPES[char] ?? "");

const colour = (name: keyof typeof LOOK.light) =>
  `light-dark(${LOOK.light[name]}, ${LOOK.dark[name]})`;

const STYLE = `
:root { color-scheme: light dark; font: 14px/1.5 system-ui, sans-serif; }
body { margin: 0; min-height: 100vh; display: grid; place-items: center;
  background: ${colour("bg")}; color: ${colour("text")}; }
main { width: min(360px, 100vw - 48px); }
h1 { margin: 0 0 24px; font-size: 18px; font-weight: 600; line-height: 1.35; text-wrap: balance; }
label { display: block; margin-bottom: 6px; color: ${colour("muted")}; font-size: 13px; }
div { display: flex; gap: 8px; }
input, button { box-sizing: border-box; height: 36px; border-radius: 8px; font: inherit; }
input { flex: 1; min-width: 0; padding: 0 12px; border: 1px solid ${colour("border")};
  background: ${colour("field")}; color: inherit; }
button { padding: 0 16px; border: 1px solid transparent; background: ${colour("text")};
  color: ${colour("bg")}; font-weight: 500; }
:focus-visible { outline: 2px solid ${colour("text")}; outline-offset: 2px; }
p { margin: 8px 0 0; color: ${colour("danger")}; font-size: 13px; }`;

/**
 * The address of the app's own page for when Bazhen's can't be shown: one line, and a plain form
 * with the address to try. It holds no script, so all it can do is send that form.
 */
export function noticePage({ says, address, refused }: Notice): string {
  const why = refused === undefined ? "" : `<p id="why" role="alert">${escaped(refused)}</p>`;
  const invalid = refused === undefined ? "" : ` aria-invalid="true" aria-describedby="why"`;
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action ${SENT_TO}">
<title>Bazhen</title>
<style>${STYLE}</style>
</head>
<body>
<main>
<h1>${escaped(says)}</h1>
<form action="${SENT_TO}/">
<label for="address">Address</label>
<div>
<input id="address" name="address" value="${escaped(address)}" autocomplete="off" spellcheck="false"${invalid}>
<button autofocus>Try again</button>
</div>
${why}
</form>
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

/** The address the notice's form sent by going to `url`, or null when that isn't what it is. */
export function addressSent(url: string): string | null {
  const sent = URL.parse(url);
  return sent?.origin === SENT_TO ? sent.searchParams.get("address") : null;
}
