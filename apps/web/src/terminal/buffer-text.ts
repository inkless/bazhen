import { MAX_ROWS } from "@bazhen/protocol/web";
import { scrollbackFor } from "./snapshot.ts";

/** A terminal's text, as it was when it was taken. */
export interface BufferText {
  readonly text: string;
  /** It is a full-screen program's screen, whose history only the program has. */
  readonly fullScreen: boolean;
  /** Older rows were left out. */
  readonly isCut: boolean;
}

/** What is used here of a buffer of xterm.js, which its headless one has too. */
interface TextBuffer {
  readonly type: "normal" | "alternate";
  readonly length: number;
  getLine(y: number): Row | undefined;
}

interface Row {
  /** It goes on from the row before. */
  readonly isWrapped: boolean;
  translateToString(trimRight?: boolean): string;
}

/** The most a terminal that keeps the default history can have, so one's text is never cut. */
const TEXT_ROWS = scrollbackFor(null) + MAX_ROWS;

/**
 * The text in `buffer`, a line for each line written: rows the terminal wrapped are one again. A
 * row a program ended itself ends its line. It is at most the last `maxRows` rows, from the first
 * line that starts in them.
 */
export function bufferText(buffer: TextBuffer, maxRows = TEXT_ROWS): BufferText {
  const first = Math.max(0, buffer.length - maxRows);
  const from = first > 0 ? lineStart(buffer, first) : 0;
  const lines: string[] = [];
  let line = "";
  for (let y = from; y < buffer.length; y++) {
    // It trims empty cells alone, such as the one a wide character didn't fit in before it wrapped.
    line += buffer.getLine(y)?.translateToString(true) ?? "";
    if (buffer.getLine(y + 1)?.isWrapped === true) continue;
    lines.push(line.trimEnd());
    line = "";
  }
  while (lines.at(-1) === "") lines.pop();
  return { text: lines.join("\n"), fullScreen: buffer.type === "alternate", isCut: first > 0 };
}

/** The first row from `first` on that starts a line, or `first` where one line fills them all. */
function lineStart(buffer: TextBuffer, first: number): number {
  for (let y = first; y < buffer.length; y++) {
    if (buffer.getLine(y)?.isWrapped === false) return y;
  }
  return first;
}
