/** Where an address opens: in the window, in the person's browser, or not at all. */
export type Place = "window" | "browser" | "nowhere";

/** Where the daemon serves the notebook's files, whose pages would take Bazhen's place. */
const FILES = "/v1/files/";

/** Where `url` opens while the window is pinned to `origin`. */
export function whereTo(url: string, origin: string): Place {
  const to = URL.parse(url);
  // By its protocol first: a blob: address has the origin of the page that made it.
  if (to?.protocol !== "http:" && to?.protocol !== "https:") return "nowhere";
  return to.origin === origin && !to.pathname.startsWith(FILES) ? "window" : "browser";
}
