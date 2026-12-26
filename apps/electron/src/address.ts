/** Where Bazhen's daemon serves its page unless it was told another port. */
export const DEFAULT_ORIGIN = "http://127.0.0.1:7900";

const LOOPBACK: ReadonlySet<string> = new Set(["127.0.0.1", "localhost", "[::1]"]);

/**
 * The origin of the address a person typed, or null unless it is a plain http one on this
 * computer: the daemon serves no other, and a page from elsewhere has no place in the window.
 */
export function originAt(typed: string): string | null {
  const text = typed.trim();
  const url = URL.parse(text.includes("://") ? text : `http://${text}`);
  if (url === null || url.protocol !== "http:" || !LOOPBACK.has(url.hostname)) return null;
  return url.username === "" && url.password === "" ? url.origin : null;
}
