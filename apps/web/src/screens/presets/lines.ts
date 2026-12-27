/** How wide a file wrapped by hand or by an editor is, at the least and at the most. */
const WRAPPED = { least: 60, most: 120 } as const;

/** How far past its width a wrapped file's longest lines may run. */
const OVER = 2;

/** How many lines must look wrapped for a text to count as wrapped at all. */
const ENOUGH = 3;

/** Whether the break after `line` could be there only because the first word of `next` didn't fit. */
const isFull = (line: string, next: string, width: number) => {
  const [word = ""] = next.trimStart().split(/\s/, 1);
  return line !== "" && word !== "" && line.length + 1 + word.length > width;
};

/** A line that opens a block of code or closes it. */
const FENCE = /^\s*(?:```|~~~)/;

/**
 * `text` as Markdown in which each line stays one, but for those that only wrapping broke. Markdown
 * runs every line into the next, and an agent is given each command or path on a line of its own.
 * Each break kept is written as Markdown's own, two spaces.
 */
export function withBreaks(text: string): string {
  const lines = text.split("\n");
  const longest = Math.max(...lines.map((line) => line.length));
  const width = longest - OVER;
  const full = lines.map((line, i) => isFull(line, lines[i + 1] ?? "", width));
  const isWrapped =
    longest >= WRAPPED.least && longest <= WRAPPED.most && full.filter(Boolean).length >= ENOUGH;
  let isCode = false;
  return lines
    .map((line, i) => {
      if (FENCE.test(line)) isCode = !isCode;
      const isLast = (lines[i + 1] ?? "").trim() === "";
      const runsOn = isLast || line.trim() === "" || (isWrapped && full[i] === true);
      return isCode || FENCE.test(line) || runsOn ? line : `${line}  `;
    })
    .join("\n");
}
