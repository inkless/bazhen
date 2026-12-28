import { type Destination } from "./addresses.ts";
import { parseRoute } from "./routes.ts";

/** What a path may follow: nothing, a space, or what a sentence opens before one. */
const BEFORE = /[\s"'`([{<]$/;
/** What ends a path: a space, or what a sentence closes after one. */
const PATH = /^[^\s"'`<>|)\]}]+/;
/** The line a path may name at its end, and what ends a sentence, neither of it. */
const AFTER = /(?::\d+(?::\d+)?)?[.,:;!?]*$/;

/** A path that climbs, or has in it what can't be seen or reads another way than it goes. */
const UNFIT = /(?:^|\/)\.\.(?:\/|$)|\p{C}|[\u2028\u2029]/u;

export interface PathFound {
  readonly at: number;
  readonly length: number;
  readonly to: Destination;
}

/** The page of what is at `below` in the notebook: a folder by its slash at the end, else a file. */
function pageOf(below: string): Destination | null {
  const isNamed = below.endsWith("/") || /[^/]\.[^/]+$/.test(below);
  const path = `/notebook/${below.split("/").map(encodeURIComponent).join("/")}`;
  const route = isNamed ? parseRoute(path) : undefined;
  return route?.name === "notebook-file" || route?.name === "notebook-folder"
    ? { address: path, route }
    : null;
}

/**
 * The whole paths of files and folders in the notebook at `folder` that `text` has in it. One whose
 * last name has no dot and no slash after it may be either, so it is left as words.
 */
export function pathsIn(text: string, folder: string): PathFound[] {
  const root = `${folder.replace(/\/+$/, "")}/`;
  const found: PathFound[] = [];
  for (let at = text.indexOf(root); at >= 0; at = text.indexOf(root, at + root.length)) {
    if (at > 0 && !BEFORE.test(text.slice(0, at))) continue;
    const from = at + root.length;
    const written = PATH.exec(text.slice(from))?.[0] ?? "";
    const below = written.replace(AFTER, "");
    const to = below === "" || UNFIT.test(written) ? null : pageOf(below);
    if (to !== null) found.push({ at, length: root.length + below.length, to });
  }
  return found;
}
