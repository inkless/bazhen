import { useEffect, useState } from "react";
import {
  type InPage,
  type InPages,
  type Marked,
  dataOf,
  filled,
  useLessMotion,
} from "./pictures.ts";

export type FrameProps = {
  page: Marked;
  /** The file it is, which names it. */
  path: string;
  /** Its pictures, once all of them are read. */
  pictures: InPages | undefined;
};

/** What is drawn of the file at `path`, with its pictures in it, and what is said of the others. */
type Ready = { readonly path: string; readonly html: string; readonly without: string | null };

/**
 * An HTML file in a frame closed off, its pictures of the same folder written into it. It is drawn
 * once they are, so that it doesn't move under the reader, and what was drawn stands meanwhile.
 */
export function Frame({ page, path, pictures }: FrameProps) {
  const [drawn, setDrawn] = useState<Ready | null>(null);
  const isStill = useLessMotion();
  useEffect(() => {
    if (pictures === undefined) return undefined;
    let isGone = false;
    const run = async () => {
      const data = new Map<string, string>();
      const without: (InPage["is"] | undefined)[] = [];
      for (const one of page.wanted.keys()) {
        const picture = pictures.get(one);
        const written = picture?.is === "shown" ? await dataOf(picture, isStill) : undefined;
        if (isGone) return;
        if (written === undefined) without.push(picture?.is);
        else data.set(one, written);
      }
      setDrawn({ path, html: filled(page, data), without: missing(without) });
    };
    void run();
    return () => {
      isGone = true;
    };
  }, [page, path, pictures, isStill]);
  const hasNone = page.wanted.size === 0;
  const ready =
    drawn?.path === path ? drawn : hasNone ? { html: page.html, without: null } : undefined;
  if (ready === undefined) return <p className="reader-said reader-waits">Reading its pictures…</p>;
  const { html, without } = ready;
  return (
    <>
      {without !== null && <p className="reader-said reader-waits">{without}</p>}
      {/* A frame given another page in place adds a step to the way back; a new one doesn't. */}
      <iframe
        key={html}
        className="reader-frame"
        title={`${path}, as a page`}
        sandbox=""
        srcDoc={html}
      />
    </>
  );
}

/** What is said of the pictures a page is without, each by why; the reason only if it is all's. */
function missing(why: readonly (InPage["is"] | undefined)[]): string | null {
  const isSaid = why.every((is) => is === "too-large" || is === "damaged");
  if (why.length === 0) return null;
  if (why.length === 1) {
    return `1 picture isn't shown${isSaid ? ": it is too large or damaged" : ""}. It is in the list of files.`;
  }
  return `${why.length} pictures aren't shown${isSaid ? ": they are too large or damaged" : ""}. They are in the list of files.`;
}
