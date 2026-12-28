import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

/** The web client's text face, as its file is called wherever it is. */
export const FONT = "Geist-Variable.woff2";

/** Where the installer puts it, and where it is in the repository. */
const PLACES = [`../${FONT}`, `../../../design/fonts/geist/${FONT}`].map((place) =>
  fileURLToPath(new URL(place, import.meta.url)),
);

/**
 * The rule that gives a page of the app's own that face, from the first of `places` that has it.
 * Such a page may load nothing, so the face is in the rule. With none, the page has the system's.
 */
export function fontRule(places: readonly string[] = PLACES): string {
  for (const place of places) {
    try {
      const face = readFileSync(place).toString("base64");
      return `@font-face { font-family: Geist; font-weight: 100 900; src: url("data:font/woff2;base64,${face}") format("woff2"); }`;
    } catch {
      // The next place, or none.
    }
  }
  return "";
}
